//! NativeBackend: SimBackend implementation using a custom host backend.
//!
//! Mirrors the structure of JitBackend but compiles through
//! ISel → scalar MIR → regalloc → host emission instead of Cranelift.

use crate::backend::memory_image::{write_bits_to_memory, write_initial_run_to_plane};

use std::sync::Arc;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: scoped compile worker threads in compile_program claim the next FF/process task from this shared counter"
)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bit_set::BitSet;
use celox_design::{
    InitialStateData, InitialStateValue, InitialStateWriteRun, RuntimeCombObserver,
    RuntimeErrorInfo, RuntimeEventSite, RuntimeSchema,
};
use celox_runtime::DesignReflection;
use celox_runtime::backend::SimBackend;
use celox_testbench::TestbenchProgram;
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};

use crate::ir::{
    AbsoluteAddr, BlockId, ExecutionUnit, LaidOutProgram, RegionedAbsoluteAddr, RegisterId,
    SIRInstruction, SIROffset, SIRTerminator, SignalArrayLayout, SignalSlot,
};
use crate::{CodegenError, HashMap, HashSet, SimulatorError, SimulatorOptions};

use super::super::RuntimeEventBuffer;
use super::super::compile_cancel::{CompileCancel, cancelled, cancelled_error};
use super::super::traits::SimulatorErrorCode;
use super::super::{MemoryLayout, get_byte_size, memory_image::MemoryImage};
use super::code_bytes::NativeCodeBytes;
#[cfg(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
))]
use super::regalloc;
use super::{emit, jit_mem};

mod comb_split;
mod compile_program;
mod compile_units;
#[cfg(any(
    feature = "x86_64-codegen",
    all(target_arch = "x86_64", not(feature = "arm64-codegen"))
))]
mod four_state_fast_path;
#[cfg(hotspot_jit)]
mod hotspot;
#[cfg(lazy_native_functions)]
mod lazy_functions;
mod program_image;
mod sim_backend;
mod split_units;
mod trace;
use comb_split::*;
use compile_program::*;
pub(crate) use compile_units::*;
#[cfg(hotspot_jit)]
pub(crate) use hotspot::*;
#[cfg(lazy_native_functions)]
pub(crate) use lazy_functions::LazyFunctions;
pub use program_image::*;
use split_units::*;
use trace::*;

/// The kernel offset of a function unit slot whose unit compiles at its
/// first call (`LazyFunctions`): the image holds no code for it.
const LAZY_FUNCTION_OFFSET: usize = usize::MAX;

/// The status of a call whose function unit failed to compile at its first
/// call. Negative and outside the combinational fatal statuses, it is no
/// loop and no fatal.
#[cfg_attr(not(lazy_native_functions), allow(dead_code))]
const NATIVE_FUNCTION_COMPILE_FAILED: i64 = i64::MIN + 1;

/// The message of the error of [`NATIVE_FUNCTION_COMPILE_FAILED`] until
/// `SharedNativeCode::lazy_error` replaces it with the unit's error.
const LAZY_COMPILE_FAILED_MESSAGE: &str = "native code generation of a function unit failed";

/// The result a status of generated code stands for.
fn native_status(code: i64) -> Result<(), SimulatorErrorCode> {
    match code {
        0 => Ok(()),
        code if code > 0 || celox_runtime::comb_fatal_site(code).is_some() => {
            Err(SimulatorErrorCode::DetectedTrueLoopCode(code))
        }
        NATIVE_FUNCTION_COMPILE_FAILED => Err(SimulatorErrorCode::Runtime {
            message: LAZY_COMPILE_FAILED_MESSAGE.into(),
            signals: Vec::new(),
        }),
        _ => Err(SimulatorErrorCode::InternalError),
    }
}

const NATIVE_FEATURE_BMI2: u8 = 1 << 0;
const NATIVE_FEATURE_AVX: u8 = 1 << 1;
const NATIVE_FEATURE_FS_STATE_BASE: u8 = 1 << 2;
const NATIVE_FEATURE_GS_STATE_BASE: u8 = 1 << 3;
const NATIVE_FEATURE_POPCNT: u8 = 1 << 4;
const NATIVE_FEATURE_BMI1: u8 = 1 << 5;
const KNOWN_NATIVE_FEATURES: u8 = NATIVE_FEATURE_BMI2
    | NATIVE_FEATURE_AVX
    | NATIVE_FEATURE_FS_STATE_BASE
    | NATIVE_FEATURE_GS_STATE_BASE
    | NATIVE_FEATURE_POPCNT
    | NATIVE_FEATURE_BMI1;

fn current_native_feature_bits() -> u8 {
    #[cfg(any(
        feature = "x86_64-codegen",
        all(target_arch = "x86_64", not(feature = "arm64-codegen"))
    ))]
    {
        celox_backend_x86::native::features::detected_image_feature_bits()
    }
    #[cfg(any(
        feature = "arm64-codegen",
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    {
        0
    }
}

fn format_native_feature_bits(bits: u8) -> String {
    let mut names = Vec::new();
    if bits & NATIVE_FEATURE_BMI1 != 0 {
        names.push("BMI1");
    }
    if bits & NATIVE_FEATURE_BMI2 != 0 {
        names.push("BMI2");
    }
    if bits & NATIVE_FEATURE_AVX != 0 {
        names.push("AVX");
    }
    if bits & NATIVE_FEATURE_POPCNT != 0 {
        names.push("POPCNT");
    }
    if bits & NATIVE_FEATURE_FS_STATE_BASE != 0 {
        names.push("FS state base");
    }
    if bits & NATIVE_FEATURE_GS_STATE_BASE != 0 {
        names.push("GS state base");
    }
    names.join(", ")
}

// ────────────────────────────────────────────────────────────────
// Event handle
// ────────────────────────────────────────────────────────────────

/// JIT function type: `fn(state: *mut u8) -> i64`
#[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
pub type NativeSimFunc = unsafe extern "sysv64" fn(*mut u8) -> i64;
#[cfg(any(
    feature = "arm64-codegen",
    all(target_arch = "aarch64", not(feature = "x86_64-codegen")),
    all(feature = "x86_64-codegen", not(target_arch = "x86_64"))
))]
pub type NativeSimFunc = unsafe extern "C" fn(*mut u8) -> i64;

/// Time spent inside generated native simulator functions.
///
/// Timing is opt-in so normal simulation does not pay for host clock reads.
/// A call may execute many ticks when the native tick loop is enabled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeExecutionTiming {
    elapsed: Duration,
    calls: u64,
}

impl NativeExecutionTiming {
    pub fn elapsed(self) -> Duration {
        self.elapsed
    }

    pub fn calls(self) -> u64 {
        self.calls
    }
}

/// Compiled event handle for native backend.
/// Holds the function pointer directly — no indirection at call time.
#[derive(Clone, Copy)]
pub struct NativeEventRef {
    pub func: NativeSimFunc,
    /// The event's combined comb-then-FF function, or `None` when the tick
    /// runs the shared comb function and then `func`.
    pub comb_apply_func: Option<NativeSimFunc>,
    pub addr: AbsoluteAddr,
    pub id: usize,
}

impl std::fmt::Debug for NativeEventRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeEventRef")
            .field("func", &(self.func as usize))
            .field(
                "comb_apply_func",
                &self.comb_apply_func.map(|func| func as usize),
            )
            .field("addr", &self.addr)
            .field("id", &self.id)
            .finish()
    }
}

impl super::super::EventHandle for NativeEventRef {
    fn id(&self) -> usize {
        self.id
    }
    fn addr(&self) -> AbsoluteAddr {
        self.addr
    }
}

// ────────────────────────────────────────────────────────────────
// Shared compiled code
// ────────────────────────────────────────────────────────────────

/// A warning or an error of a memory file the initial state of an instance
/// loads (see [`NativeBackend::load_initial_memory_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialMemoryFileReport {
    pub severity: celox_design::Severity,
    pub message: String,
    pub location: Option<celox_design::ReportLocation>,
}

/// Shared compiled code for the native backend.
/// Can be cloned (via Arc) to create multiple simulator instances
/// that share the same compiled machine code.
pub struct SharedNativeCode {
    comb_func: NativeSimFunc,
    clock_alias_funcs: Vec<Option<NativeSimFunc>>,
    comb_unit_funcs: Vec<NativeSimFunc>,
    /// One function per process kernel.
    process_funcs: Vec<NativeSimFunc>,
    /// Lane-partitioned kernels and their task functions.
    lane_kernels: Option<super::lanes::NativeLaneKernels>,
    /// Keep the combined executable image alive so every entry pointer remains
    /// valid. The image contains all native functions and their trailing
    /// constant/literal data.
    _jit_image: jit_mem::JitCode,
    program_image: NativeProgramImage,

    event_map: HashMap<AbsoluteAddr, NativeEventRef>,
    eval_only_event_map: HashMap<AbsoluteAddr, NativeEventRef>,
    apply_event_map: HashMap<AbsoluteAddr, NativeEventRef>,
    id_to_addr: Vec<AbsoluteAddr>,
    id_to_event: Vec<NativeEventRef>,
    layout: MemoryLayout,
    /// Simulation-state bytes plus the largest native spill/scratch arena
    /// required by any compiled function.
    pub(crate) native_memory_size: usize,
    options: NativeRuntimeOptions,
    /// (offset, byte_size) pairs for 4-state variables that need X initialization.
    four_state_inits: Vec<(usize, usize)>,
    /// The extern functions the code calls.
    extern_functions: crate::dpi::ExternFunctionTable,
    /// Extern function table slots whose offset equals `comb_offset`
    /// (`NATIVE_KERNEL_CALL_TAG`), eligible for compiled-scheduler parallel
    /// dispatch.
    comb_dispatch_slots: Vec<usize>,
    /// `(event_id, extern_slot)` pairs whose offset equals an event's
    /// `func_offset`, eligible for compiled-scheduler parallel dispatch.
    event_dispatch_slots: Vec<(usize, usize)>,
    /// Byte offset of `scheduler.slots.dirty` in the state image, when a
    /// compiled scheduler exists. Used to keep dirty tracking sound after
    /// uninstrumented parallel FF kernels run alongside activity-aware settle.
    scheduler_dirty_offset: Option<usize>,
    /// Lazy Tier 3 parallel compilation inputs attached by tiered/promoted
    /// builds so hot kernels parallelize asynchronously from Online PGO.
    tier3_parallel: Option<Arc<super::parallel_jit::Tier3ParallelSource>>,
    /// Extern slots calling pure RTL kernels (`NATIVE_KERNEL_CALL_TAG`), with
    /// their semantic target and Tier 1 fallback entry point.
    rtl_dispatch_slots: Vec<(usize, RtlDispatchTarget, NativeSimFunc)>,
    /// Extern slots of `eval_comb_chunk[0..N]` when `split_comb` is active.
    comb_chunk_slots: Vec<usize>,
    /// Maximum spill-arena end allowed for Tier 2 callees before overlapping
    /// `CompiledScheduler`'s spill arena (`usize::MAX` without a scheduler).
    scheduler_callee_arena_ceiling: usize,
    /// Lazy speculative per-object two-state compilation inputs attached by
    /// in-process four-state native/tiered builds.
    speculative_source: Option<Arc<super::speculative_2s::Speculative2sSource>>,
    /// Online JIT-PGO blueprint source (in-memory for fresh compilations, or
    /// lazily decoded bytes for cached `NativeProgramImage` loads).
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pgo_source: Option<super::online_pgo::PgoSource>,
    /// Offline AOT PGO instrumentation metadata when compiled with
    /// `--pgo-profile-generate`.
    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    aot_pgo_generate: Option<super::online_pgo::aot::AotPgoGenerateImageMeta>,
    /// Counter buffer bytes required for online JIT-PGO or offline AOT PGO generation.
    pgo_counter_bytes: usize,
    /// The function units that compile at their first call, and the stubs
    /// their table slots reach until then.
    #[cfg(lazy_native_functions)]
    lazy_functions: Option<(Arc<LazyFunctions>, jit_mem::JitCode)>,
}

// Safety: JitCode contains Mmap which is Send+Sync after creation.
unsafe impl Send for SharedNativeCode {}
unsafe impl Sync for SharedNativeCode {}

impl celox_runtime::backend::NativeProcessCode for SharedNativeCode {
    unsafe fn invoke(
        &self,
        index: usize,
        state: *mut u8,
        size: usize,
    ) -> Result<(), SimulatorErrorCode> {
        if size < self.layout.total_size {
            return Err(SimulatorErrorCode::InternalError);
        }
        let func = *self
            .process_funcs
            .get(index)
            .ok_or(SimulatorErrorCode::InternalError)?;
        // SAFETY: the invocation owner retains this code and its live image.
        unsafe { NativeBackend::call_raw(state, func) }.map_err(|error| self.lazy_error(error))
    }
}

impl SharedNativeCode {
    /// Attach a compiler-produced image to the precompiled host runtime.
    ///
    /// # Safety
    ///
    /// The image's machine code must come from a trusted source. Structural
    /// validation and the container checksum detect corruption, but do not
    /// authenticate code before it is mapped executable and invoked.
    pub unsafe fn from_image(program_image: NativeProgramImage) -> Result<Self, SimulatorError> {
        // Safety: upheld by this constructor's caller.
        unsafe { Self::from_image_with_dpi(program_image, &crate::DpiSymbols::default()) }
    }

    /// Attach a compiler-produced image, linking the extern functions its
    /// code calls from `dpi`.
    ///
    /// # Safety
    ///
    /// As for [`Self::from_image`].
    pub unsafe fn from_image_with_dpi(
        program_image: NativeProgramImage,
        dpi: &crate::DpiSymbols,
    ) -> Result<Self, SimulatorError> {
        // Safety: upheld by this constructor's caller.
        unsafe { Self::from_image_parts(program_image, dpi, None) }
    }

    /// Build a native scheduler in this process. Its call stubs can
    /// compile functions as they are reached, including calls resumed
    /// from a suspended frame. The first caller waits for machine code.
    #[cfg(hotspot_jit)]
    pub(crate) fn for_promotion(
        program: LaidOutProgram,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
    ) -> Result<(Self, crate::ir::RuntimeProgram), SimulatorError> {
        let lazy_tier3 = program.sir.parallel.is_some()
            && options.optimize_options.parallel_lanes() > 1
            && options.optimize_options.parallel_partition() != crate::ParallelPartition::Always;
        let mut compile_options = options.clone();
        if lazy_tier3 {
            // Promote quickly on sequential native code and let Tier 3
            // parallelize hot phases asynchronously via Online PGO.
            compile_options.compile_lane_kernels = false;
        }
        let tier3_program = lazy_tier3.then(|| Arc::new(program.clone()));
        let wants_speculative = super::speculative_2s::supports_speculative_2s(&program, options);
        let speculative_program = wants_speculative.then(|| Arc::new(program.clone()));
        let make_tier3 = |prog: Arc<LaidOutProgram>| {
            Arc::new(super::parallel_jit::Tier3ParallelSource {
                program: prog,
                options: options.clone(),
                max_lanes: options.optimize_options.parallel_lanes(),
                trigger_min_ns: None,
            })
        };
        let make_speculative = |prog: Arc<LaidOutProgram>| {
            Arc::new(super::speculative_2s::Speculative2sSource {
                program: prog,
                options: options.clone(),
            })
        };
        #[cfg(lazy_native_functions)]
        if let Some(units) = function_options(&program, &compile_options)? {
            let image =
                compile_program_without_functions(&program, &compile_options, Some(cancel))?;
            let (functions, runtime) =
                LazyFunctions::for_promotion(program, units, image.native_memory_size, cancel)?;
            // Safety: the image and its functions came from this program.
            let mut code =
                unsafe { Self::from_image_parts(image, &options.dpi, Some(Arc::new(functions)))? };
            if let Some(prog) = tier3_program {
                code.tier3_parallel = Some(make_tier3(prog));
            }
            if let Some(prog) = speculative_program {
                code.speculative_source = Some(make_speculative(prog));
            }
            return Ok((code, runtime));
        }
        let image = NativeBackend::compile_image_with_cancel(&program, &compile_options, cancel)?;
        // Safety: the compiler in this process produced the image.
        let mut code = unsafe { Self::from_image_with_dpi(image, &options.dpi)? };
        if let Some(prog) = tier3_program {
            code.tier3_parallel = Some(make_tier3(prog));
        }
        if let Some(prog) = speculative_program {
            code.speculative_source = Some(make_speculative(prog));
        }
        Ok((code, program.into_runtime()))
    }

    /// Compile `laid_out` without its function units and load the image,
    /// which compiles each unit at its first call.
    #[cfg(lazy_native_functions)]
    pub(crate) fn with_lazy_functions(
        laid_out: &Arc<LaidOutProgram>,
        options: &SimulatorOptions,
    ) -> Result<Self, SimulatorError> {
        let (image, functions) = Self::compile_lazy(laid_out, options)?;
        // Safety: the image was produced in-process by the Celox compiler.
        unsafe { Self::from_image_parts(image, &options.dpi, Some(Arc::new(functions))) }
    }

    /// [`Self::with_lazy_functions`] whose function units fail to compile,
    /// for tests of how that failure surfaces.
    #[cfg(all(test, lazy_native_functions))]
    pub(crate) fn with_failing_lazy_functions(
        laid_out: &Arc<LaidOutProgram>,
        options: &SimulatorOptions,
    ) -> Result<Self, SimulatorError> {
        let (image, mut functions) = Self::compile_lazy(laid_out, options)?;
        functions.fail_compiles();
        // Safety: the image was produced in-process by the Celox compiler.
        unsafe { Self::from_image_parts(image, &options.dpi, Some(Arc::new(functions))) }
    }

    /// An image of `stage`, a reduced copy of `program` with its layout and
    /// function units, without the units: they compile at their first call
    /// with `unit_options`, in `functions`, the units of another image of
    /// `program`, when given and their code fits this image, else in units
    /// of its own. The image and its units.
    #[cfg(lazy_native_functions)]
    pub(crate) fn with_shared_lazy_functions(
        stage: &LaidOutProgram,
        program: &Arc<LaidOutProgram>,
        options: &SimulatorOptions,
        unit_options: &SimulatorOptions,
        functions: Option<&Arc<LazyFunctions>>,
        cancel: &CompileCancel,
    ) -> Result<(Self, Arc<LazyFunctions>), SimulatorError> {
        let image = compile_program_without_functions(stage, options, Some(cancel))?;
        let functions =
            match functions.filter(|functions| functions.attach(image.native_memory_size)) {
                Some(functions) => Arc::clone(functions),
                None => {
                    let unit_options = function_options(program, unit_options)?
                        .ok_or_else(|| codegen_message("no function units to compile lazily"))?;
                    // Unique until the image takes it, which then gives the
                    // interpreter its view of the units.
                    Arc::new(LazyFunctions::new(
                        Arc::clone(program),
                        unit_options,
                        image.native_memory_size,
                    ))
                }
            };
        // Safety: the image was produced in-process by the Celox compiler.
        let code = unsafe { Self::from_image_parts(image, &options.dpi, Some(functions))? };
        let functions = code
            .lazy_functions
            .as_ref()
            .map(|(functions, _)| Arc::clone(functions))
            .expect("the image keeps its units");
        Ok((code, functions))
    }

    /// The image of `laid_out` without its function units, and the units.
    #[cfg(lazy_native_functions)]
    fn compile_lazy(
        laid_out: &Arc<LaidOutProgram>,
        options: &SimulatorOptions,
    ) -> Result<(NativeProgramImage, LazyFunctions), SimulatorError> {
        let image = compile_program_without_functions(laid_out, options, None)?;
        let function_options = function_options(laid_out, options)?
            .ok_or_else(|| codegen_message("no function units to compile lazily"))?;
        let functions = LazyFunctions::new(
            Arc::clone(laid_out),
            function_options,
            image.native_memory_size,
        );
        Ok((image, functions))
    }

    /// Attach an image whose function units, when `lazy_functions` holds
    /// them, compile at their first call.
    ///
    /// # Safety
    ///
    /// As for [`Self::from_image`].
    unsafe fn from_image_parts(
        program_image: NativeProgramImage,
        dpi: &crate::DpiSymbols,
        #[cfg(lazy_native_functions)] lazy_functions: Option<Arc<LazyFunctions>>,
        #[cfg(not(lazy_native_functions))] lazy_functions: Option<std::convert::Infallible>,
    ) -> Result<Self, SimulatorError> {
        #[cfg(lazy_native_functions)]
        let lazy_slots = lazy_functions
            .as_ref()
            .map_or(0, |functions| functions.len());
        #[cfg(not(lazy_native_functions))]
        let lazy_slots = lazy_functions.map_or(0, |never| match never {});
        program_image.validate(lazy_slots).map_err(|message| {
            codegen_message(format!("invalid native program image: {message}"))
        })?;
        let unavailable = program_image.required_native_features & !current_native_feature_bits();
        if unavailable != 0 {
            return Err(codegen_message(format!(
                "native program image requires unavailable host features: {}",
                format_native_feature_bits(unavailable)
            )));
        }
        // Loading DPI-C libraries runs their initializers and keeps them
        // loaded, so it waits until the image is known to be usable.
        let mut extern_functions = dpi.resolve(&program_image.runtime_schema.extern_functions)?;
        let symbols = program_image
            .symbols
            .iter()
            .map(|symbol| jit_mem::JitSymbol {
                offset: symbol.offset,
                size: symbol.size,
                name: symbol.name.clone(),
            })
            .collect::<Vec<_>>();
        #[cfg(all(
            target_os = "linux",
            target_arch = "x86_64",
            not(feature = "arm64-codegen")
        ))]
        let mapped = match &program_image.code {
            NativeCodeBytes::Mapped { owner, range }
                if program_image
                    .code_image()
                    .as_ptr()
                    .addr()
                    .is_multiple_of(64) =>
            {
                // Retain the previous executable allocation as a fallback if
                // file execution is unavailable (for example a no-exec mount).
                if owner.make_executable(range.clone()).is_ok() {
                    // Safety: image validation and the caller establish trusted
                    // target code; the Arc retains its immutable executable
                    // file mapping for every entry pointer's lifetime.
                    Some(unsafe {
                        jit_mem::JitCode::from_executable_owner(
                            owner.clone(),
                            program_image.code_image().as_ptr(),
                            program_image.code_image().len(),
                            "celox_native_image",
                            &symbols,
                            program_image.options.perf_map,
                        )
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        #[cfg(not(all(
            target_os = "linux",
            target_arch = "x86_64",
            not(feature = "arm64-codegen")
        )))]
        let mapped: Option<Result<jit_mem::JitCode, std::io::Error>> = None;
        let jit_image = match mapped {
            Some(result) => result,
            None => jit_mem::JitCode::new_named_with_symbols_profiled(
                program_image.code_image(),
                "celox_native_image",
                &symbols,
                program_image.options.perf_map,
            ),
        }
        .map_err(|source| codegen_err(CodegenError::NativeMemory { source }))?;
        #[cfg(lazy_native_functions)]
        let lazy_functions = lazy_functions
            .map(|functions| {
                let stubs = functions.stubs(program_image.options.perf_map)?;
                Ok::<_, SimulatorError>((functions, stubs))
            })
            .transpose()?;
        let kernel_addresses = program_image
            .runtime_schema
            .native_kernel_offsets
            .iter()
            .enumerate()
            .map(|(slot, &offset)| {
                // `validate` admits the offset only in the lazy slots.
                #[cfg(lazy_native_functions)]
                if offset == LAZY_FUNCTION_OFFSET
                    && let Some((_, stubs)) = &lazy_functions
                {
                    return LazyFunctions::stub(stubs, slot);
                }
                let _ = slot;
                native_function_at(&jit_image, offset).map(|func| func as usize)
            })
            .collect::<Result<Vec<_>, _>>()?;
        extern_functions.append_native_kernels(kernel_addresses);
        // Units the interpreter runs call the image's extern functions. No
        // compile thread holds the functions before their first call.
        #[cfg(lazy_native_functions)]
        let mut lazy_functions = lazy_functions;
        #[cfg(lazy_native_functions)]
        if let Some((functions, _)) = &mut lazy_functions
            && let Some(functions) = Arc::get_mut(functions)
        {
            functions.set_extern_functions(&extern_functions);
        }
        let materialize = |event: NativeEventImageRef| -> Result<NativeEventRef, SimulatorError> {
            Ok(NativeEventRef {
                func: native_function_at(&jit_image, event.func_offset)?,
                comb_apply_func: event
                    .comb_apply_offset
                    .map(|offset| native_function_at(&jit_image, offset))
                    .transpose()?,
                addr: event.addr,
                id: event.id,
            })
        };
        let materialize_map = |source: &HashMap<AbsoluteAddr, NativeEventImageRef>| {
            source
                .iter()
                .map(|(&addr, &event)| Ok((addr, materialize(event)?)))
                .collect::<Result<HashMap<_, _>, SimulatorError>>()
        };
        let comb_func = native_function_at(&jit_image, program_image.comb_offset)?;
        let comb_unit_funcs = program_image
            .comb_unit_offsets
            .iter()
            .copied()
            .map(|offset| native_function_at(&jit_image, offset))
            .collect::<Result<Vec<_>, _>>()?;
        let process_funcs = program_image
            .process_offsets
            .iter()
            .copied()
            .map(|offset| native_function_at(&jit_image, offset))
            .collect::<Result<Vec<_>, _>>()?;
        let event_map = materialize_map(&program_image.event_map)?;
        let eval_only_event_map = materialize_map(&program_image.eval_only_event_map)?;
        let apply_event_map = materialize_map(&program_image.apply_event_map)?;
        let lane_kernels = program_image
            .lanes
            .as_ref()
            .map(|lanes| {
                super::lanes::NativeLaneKernels::materialize(
                    lanes,
                    &jit_image,
                    |event| program_image.event_map.get(event).map(|event| event.id),
                    program_image.id_to_event.len(),
                )
            })
            .transpose()?;
        let id_to_event = program_image
            .id_to_event
            .iter()
            .copied()
            .map(materialize)
            .collect::<Result<Vec<_>, _>>()?;

        // Optional named exports keep older images usable: absence requests a
        // full settle. Export names are part of the native runtime contract.
        let mut clock_alias_funcs = vec![None; id_to_event.len()];
        for entry in &program_image.code_entries {
            if let Some(id) = entry.name.strip_prefix(crate::clock_aliases::EXPORT_PREFIX) {
                let id = id
                    .strip_suffix(']')
                    .and_then(|id| id.parse::<usize>().ok())
                    .filter(|&id| id < clock_alias_funcs.len())
                    .ok_or_else(|| codegen_message("invalid clock alias export"))?;
                if clock_alias_funcs[id].is_some() {
                    return Err(codegen_message("duplicate clock alias export"));
                }
                clock_alias_funcs[id] = Some(native_function_at(&jit_image, entry.offset)?);
            }
        }
        let extern_base = program_image.runtime_schema.extern_functions.len();
        let mut comb_dispatch_slots = Vec::new();
        let mut event_dispatch_slots = Vec::new();
        for (kernel_index, &offset) in program_image
            .runtime_schema
            .native_kernel_offsets
            .iter()
            .enumerate()
        {
            let slot = extern_base + kernel_index;
            if offset == program_image.comb_offset {
                comb_dispatch_slots.push(slot);
            } else if let Some(ev) = program_image
                .id_to_event
                .iter()
                .find(|ev| ev.func_offset == offset)
            {
                event_dispatch_slots.push((ev.id, slot));
            }
        }
        let scheduler_dirty_offset = program_image
            .runtime_schema
            .scheduler
            .as_ref()
            .and_then(|scheduler| program_image.layout.offsets.get(&scheduler.slots.dirty))
            .copied();
        let mut rtl_dispatch_slots = Vec::with_capacity(program_image.rtl_dispatch_slots.len());
        for &(kernel_index, target) in &program_image.rtl_dispatch_slots {
            if let Some(&offset) = program_image
                .runtime_schema
                .native_kernel_offsets
                .get(kernel_index)
                && offset != LAZY_FUNCTION_OFFSET
                && let Ok(func) = native_function_at(&jit_image, offset)
            {
                rtl_dispatch_slots.push((extern_base + kernel_index, target, func));
            }
        }
        let comb_chunk_slots: Vec<usize> = program_image
            .comb_chunk_slots
            .iter()
            .map(|&kernel_index| extern_base + kernel_index)
            .collect();
        let scheduler_callee_arena_ceiling = if program_image.scheduler_callee_arena_ceiling == 0 {
            usize::MAX
        } else {
            program_image.scheduler_callee_arena_ceiling
        };
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        let aot_pgo_generate = program_image
            .aot_pgo_generate_meta
            .as_deref()
            .and_then(super::online_pgo::aot::decode_generate_meta);
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        let (pgo_source, pgo_counter_bytes) = if aot_pgo_generate.is_some() {
            (None, program_image.pgo_counter_bytes)
        } else if let Some(in_mem) = &program_image.pgo_in_memory {
            (
                Some(super::online_pgo::PgoSource::InMemory(Arc::clone(in_mem))),
                program_image.pgo_counter_bytes,
            )
        } else if let Some(archive) = &program_image.pgo_archive {
            (
                Some(super::online_pgo::PgoSource::Archive(Arc::from(
                    archive.as_slice(),
                ))),
                program_image.pgo_counter_bytes,
            )
        } else {
            (None, 0)
        };
        #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
        let pgo_counter_bytes = 0;
        Ok(Self {
            comb_func,
            clock_alias_funcs,
            comb_unit_funcs,
            process_funcs,
            lane_kernels,
            _jit_image: jit_image,
            event_map,
            eval_only_event_map,
            apply_event_map,
            id_to_addr: program_image.id_to_addr.clone(),
            id_to_event,
            layout: program_image.layout.clone(),
            native_memory_size: program_image.native_memory_size,
            options: program_image.options,
            four_state_inits: program_image.four_state_inits.clone(),
            program_image,
            extern_functions,
            comb_dispatch_slots,
            event_dispatch_slots,
            scheduler_dirty_offset,
            tier3_parallel: None,
            rtl_dispatch_slots,
            comb_chunk_slots,
            scheduler_callee_arena_ceiling,
            speculative_source: None,
            #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
            pgo_source,
            #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
            aot_pgo_generate,
            pgo_counter_bytes,
            #[cfg(lazy_native_functions)]
            lazy_functions,
        })
    }

    /// Synchronize activity-aware settle flags and (for event/fused kernels)
    /// the compiled scheduler's dirty byte after an uninstrumented parallel
    /// lane kernel executes against `state`.
    pub(super) fn mark_parallel_state_dirty(&self, state: *mut u8, mark_scheduler_dirty: bool) {
        if let Some(settle) = self.layout.settle.as_ref() {
            // SAFETY: `state` points to the live state image described by `self.layout`.
            unsafe { settle.mark_all_partitions_and_waits(state) };
        }
        if mark_scheduler_dirty && let Some(dirty_offset) = self.scheduler_dirty_offset {
            // SAFETY: `dirty_offset` is a 1-byte scheduler flag slot inside `state`.
            unsafe { *state.add(dirty_offset) = 1 };
        }
    }

    /// Attach a lazy Tier 3 parallel compilation source to this compiled image.
    pub(crate) fn with_tier3_parallel(
        mut self,
        source: Arc<super::parallel_jit::Tier3ParallelSource>,
    ) -> Self {
        self.tier3_parallel = Some(source);
        self
    }

    /// Attach a speculative per-object two-state compilation source to this
    /// compiled Tier 1 image.
    pub(crate) fn with_speculative_source(
        mut self,
        source: Arc<super::speculative_2s::Speculative2sSource>,
    ) -> Self {
        self.speculative_source = Some(source);
        self
    }

    pub(super) fn comb_func(&self) -> NativeSimFunc {
        self.comb_func
    }

    pub(in crate::backend::native) fn event_by_id(&self, id: usize) -> Option<NativeEventRef> {
        self.id_to_event.get(id).copied()
    }

    pub(in crate::backend::native) fn event_by_addr(
        &self,
        addr: &AbsoluteAddr,
    ) -> Option<NativeEventRef> {
        self.event_map.get(addr).copied()
    }

    pub(in crate::backend::native) fn event_count(&self) -> usize {
        self.id_to_event.len()
    }

    pub(in crate::backend::native) fn rtl_dispatch_slots(
        &self,
    ) -> &[(usize, RtlDispatchTarget, NativeSimFunc)] {
        &self.rtl_dispatch_slots
    }

    pub(in crate::backend::native) fn comb_chunk_slots(&self) -> &[usize] {
        &self.comb_chunk_slots
    }

    pub(in crate::backend::native) fn scheduler_callee_arena_ceiling(&self) -> usize {
        self.scheduler_callee_arena_ceiling
    }

    pub(in crate::backend::native) fn speculative_source(
        &self,
    ) -> Option<&Arc<super::speculative_2s::Speculative2sSource>> {
        self.speculative_source.as_ref()
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn pgo_source(&self) -> Option<&super::online_pgo::PgoSource> {
        self.pgo_source.as_ref()
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn pgo_counter_bytes(&self) -> usize {
        self.pgo_counter_bytes
    }

    /// Minimum live-image length in `u64` words required before executing this
    /// shared code (covers `native_memory_size` plus the upfront 64-bit AOT PGO
    /// counter tail when compiled in [`crate::NativePgoMode::Generate`] mode).
    pub(crate) fn required_image_words(&self) -> usize {
        let base_words = self.native_memory_size.div_ceil(8) + 1;
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        if self.aot_pgo_generate.is_some() && self.pgo_counter_bytes > 0 {
            let counter_base = self.native_memory_size.next_multiple_of(64);
            let aot_words = counter_base
                .saturating_add(self.pgo_counter_bytes)
                .div_ceil(8)
                .saturating_add(16);
            return base_words.max(aot_words);
        }
        base_words
    }

    /// Zero the 64-bit AOT PGO counter tail in `memory` when this code was
    /// compiled in [`crate::NativePgoMode::Generate`] mode.
    fn zero_aot_pgo_counters(&self, memory: &mut MemoryImage) {
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        if self.aot_pgo_generate.is_some() && self.pgo_counter_bytes > 0 {
            let counter_base = self.native_memory_size.next_multiple_of(64);
            let counter_end = counter_base.saturating_add(self.pgo_counter_bytes);
            if let Some(slice) = memory.as_mut_bytes().get_mut(counter_base..counter_end) {
                slice.fill(0);
            }
        }
        #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
        let _ = memory;
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn num_events(&self) -> usize {
        self.id_to_event.len()
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn process_funcs_slice(&self) -> &[NativeSimFunc] {
        &self.process_funcs
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn has_parallel_lanes(&self) -> bool {
        self.lane_kernels.is_some() || self.tier3_parallel.is_some()
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn perf_map_enabled(&self) -> bool {
        self.options.perf_map
    }

    #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(in crate::backend::native) fn tier1_code_addr(&self, offset: usize) -> Option<usize> {
        native_function_at(&self._jit_image, offset)
            .ok()
            .map(|f| f as usize)
    }

    pub(super) fn lane_kernels(&self) -> Option<&super::lanes::NativeLaneKernels> {
        self.lane_kernels.as_ref()
    }

    pub(super) fn kernel_selection(&self) -> celox_runtime::parallel::KernelSelection {
        self.options.kernel_selection
    }

    pub(super) fn extern_functions(&self) -> &crate::dpi::ExternFunctionTable {
        &self.extern_functions
    }

    pub(super) fn comb_dispatch_slots(&self) -> &[usize] {
        &self.comb_dispatch_slots
    }

    pub(super) fn event_dispatch_slots(&self) -> &[(usize, usize)] {
        &self.event_dispatch_slots
    }

    pub(super) fn tier3_parallel(&self) -> Option<&Arc<super::parallel_jit::Tier3ParallelSource>> {
        self.tier3_parallel.as_ref()
    }

    /// The function units that compile at their first call.
    #[cfg(lazy_native_functions)]
    pub(crate) fn lazy_functions(&self) -> Option<&LazyFunctions> {
        self.lazy_functions
            .as_ref()
            .map(|(functions, _)| functions.as_ref())
    }

    /// `error` of a status of this code, with the error of the function
    /// unit that failed to compile at its first call when that status says
    /// so.
    pub(in crate::backend::native) fn lazy_error(
        &self,
        error: SimulatorErrorCode,
    ) -> SimulatorErrorCode {
        #[cfg(lazy_native_functions)]
        if let SimulatorErrorCode::Runtime { message, .. } = &error
            && message == LAZY_COMPILE_FAILED_MESSAGE
            && let Some(failure) = self.lazy_functions().and_then(LazyFunctions::failure)
        {
            return SimulatorErrorCode::Runtime {
                message: failure,
                signals: Vec::new(),
            };
        }
        error
    }

    /// Returns a reference to the memory layout.
    pub fn layout(&self) -> &MemoryLayout {
        &self.layout
    }

    /// Exact relocatable native image used by this compiled design.
    ///
    /// Entry addresses are intentionally not serialized: consumers copy this
    /// image and resolve [`Self::code_entries`] relative to the new base.
    pub fn code_image(&self) -> &[u8] {
        self.program_image.code_image()
    }

    /// Named function entries inside [`Self::code_image`].
    pub fn code_entries(&self) -> &[NativeCodeEntry] {
        self.program_image.code_entries()
    }

    /// Pointer-free compiler artifact from which this runtime image was loaded.
    pub fn program_image(&self) -> &NativeProgramImage {
        &self.program_image
    }

    pub(crate) fn supports_forces(&self) -> bool {
        self.options.native_force_support
    }
}

fn codegen_err(error: CodegenError) -> SimulatorError {
    error.into()
}

pub(super) fn codegen_message(message: impl Into<String>) -> SimulatorError {
    codegen_err(CodegenError::message(message))
}

// ────────────────────────────────────────────────────────────────
// NativeBackend
// ────────────────────────────────────────────────────────────────

pub struct NativeBackend {
    compiled: Arc<SharedNativeCode>,
    memory: MemoryImage,
    runtime_event_buffer: Arc<RuntimeEventBuffer>,
    comb_capture_enabled: Vec<u8>,
    /// Boxed so the address in the state header survives moves.
    heap: Box<celox_heap::Heap>,
    execution_timing: Option<NativeExecutionTiming>,
    /// Whether generated calls go through [`Self::call_func_slow`]: timing
    /// is on, or settles are cross-checked.
    slow_calls: bool,
    /// Per-instance parallel worker pool, selectors, Tier 3 lazy parallel JIT,
    /// and compiled-scheduler dispatch trampolines. Boxed for address stability.
    parallel_dispatch: Box<super::parallel_jit::ParallelDispatchState>,
    /// Per-instance speculative per-object two-state JIT controller and deopt
    /// trampoline table. Boxed so its address in `ExternFunctionTable` slot -4
    /// survives moves.
    speculative: Box<super::speculative_2s::Speculative2sState>,
    /// Per-instance online JIT-PGO controller (warmup -> instrumented sample ->
    /// profile-guided hot/cold layout & settle-guard coalescing Tier 2).
    pgo: Box<super::online_pgo::PgoState>,
    /// Open split `eval_only_ff` / `apply_ff` pairs. Speculative Tier 2
    /// promotion is deferred while non-zero so `WORKING` mask zeroing never
    /// interferes with an already-evaluated split domain.
    pending_split_applies: usize,
}

impl NativeBackend {
    /// Whether `signal` is a scalar of exactly `T`'s bytes.
    #[inline]
    fn exact_scalar<T>(signal: SignalSlot) -> bool {
        signal.width == std::mem::size_of::<T>() * 8 && signal.array_layout.is_none()
    }

    /// Write `val` to the scalar or array `signal` without marking it for
    /// waveforms or settle partitions.
    fn store_scalar<T: Copy>(&mut self, signal: SignalSlot, val: T) {
        let allocated_size = get_byte_size(signal.width);
        let provided_size = std::mem::size_of::<T>();
        let clear_mask = self.compiled.options.four_state && signal.is_4state;

        let copy_size = provided_size.min(allocated_size);

        if signal.array_layout.is_some() {
            let value_bytes =
                unsafe { std::slice::from_raw_parts(&val as *const T as *const u8, copy_size) };
            self.write_signal_plane(signal, false, &BigUint::from_bytes_le(value_bytes));
            if clear_mask {
                self.write_signal_plane(signal, true, &BigUint::from(0u8));
            }
            return;
        }

        unsafe {
            let base_ptr = (self.memory.as_mut_ptr() as *mut u8).add(signal.offset);
            if !clear_mask && allocated_size == 1 {
                let raw = if copy_size == 0 {
                    0
                } else {
                    *(&val as *const T as *const u8)
                };
                let byte = if signal.width < 8 {
                    raw & ((1u8 << signal.width) - 1)
                } else {
                    raw
                };
                *base_ptr = byte;
                return;
            }

            if copy_size < allocated_size {
                std::ptr::write_bytes(base_ptr, 0, allocated_size);
            }
            std::ptr::copy_nonoverlapping(&val as *const T as *const u8, base_ptr, copy_size);

            if !signal.width.is_multiple_of(8) && allocated_size != 0 {
                *base_ptr.add(allocated_size - 1) &= (1u8 << (signal.width % 8)) - 1;
            }

            if clear_mask {
                let mask_ptr = base_ptr.add(allocated_size);
                std::ptr::write_bytes(mask_ptr, 0, allocated_size);
            }
        }
    }

    #[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(crate) fn compile_outlined_image_for_test(
        program: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<NativeProgramImage, SimulatorError> {
        compile_program_with_outlining_threshold(
            program,
            options,
            false,
            None,
            0,
            false,
            UNIT_SPLIT_INSTRUCTIONS,
        )
        .map(|(image, _)| image)
    }

    /// An image whose FF tasks above `limit` SIR instructions compile as
    /// chunks (`split_units`).
    #[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(crate) fn compile_split_image_for_test(
        program: &LaidOutProgram,
        options: &SimulatorOptions,
        limit: usize,
    ) -> Result<NativeProgramImage, SimulatorError> {
        compile_program_with_outlining_threshold(
            program, options, false, None, 32_768, false, limit,
        )
        .map(|(image, _)| image)
    }

    #[cfg(all(test, target_arch = "x86_64", not(feature = "arm64-codegen")))]
    pub(crate) fn split_comb_units_for_test(program: &mut LaidOutProgram) {
        program.sir.updates.observe = program
            .sir
            .updates
            .observe
            .iter()
            .flat_map(split_comb_execution_unit)
            .collect();
    }

    pub(crate) fn eval_comb_units_with(
        &mut self,
        mut after_unit: impl FnMut(&mut Self),
    ) -> Result<(), SimulatorErrorCode> {
        let funcs = self.compiled.comb_unit_funcs.clone();
        if funcs.is_empty() {
            return self.eval_comb();
        }
        for func in funcs {
            self.call_func_timed(func)?;
            after_unit(self);
        }
        Ok(())
    }

    /// Compile a pointer-free native image without attaching it to executable
    /// memory. A precompiled runtime can load the result with
    /// [`SharedNativeCode::from_image`].
    pub fn compile_image(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<NativeProgramImage, SimulatorError> {
        let (image, trace) = compile_program(laid_out, options, false, None)?;
        debug_assert!(trace.is_none());
        Ok(image)
    }

    /// Compile with cooperative cancellation observed at task and phase
    /// boundaries.
    ///
    /// When `cancel` is triggered the pipeline unwinds with
    /// [`CodegenError::Cancelled`] as soon as the unit in flight completes;
    /// an uncancelled run is unchanged apart from one flag load per
    /// boundary.
    pub(crate) fn compile_image_with_cancel(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
    ) -> Result<NativeProgramImage, SimulatorError> {
        let (image, trace) = compile_program(laid_out, options, false, Some(cancel))?;
        debug_assert!(trace.is_none());
        Ok(image)
    }

    /// Compile with cooperative cancellation plus code-generation tracing.
    pub(crate) fn compile_image_with_cancel_and_trace(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
    ) -> Result<(NativeProgramImage, NativeCodegenTrace), SimulatorError> {
        let (image, trace) = compile_program(laid_out, options, true, Some(cancel))?;
        Ok((
            image,
            trace.expect("trace-enabled native compilation must return a trace"),
        ))
    }

    pub(crate) fn compile_image_with_codegen_trace(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<(NativeProgramImage, NativeCodegenTrace), SimulatorError> {
        let (image, trace) = compile_program(laid_out, options, true, None)?;
        Ok((
            image,
            trace.expect("trace-enabled native compilation must return a trace"),
        ))
    }

    /// Load a compiler-produced image into executable memory and create a
    /// backend instance for it.
    ///
    /// # Safety
    ///
    /// The image's machine code must come from a trusted compiler or image
    /// container. Structural validation does not authenticate code before it
    /// is mapped executable and invoked.
    pub unsafe fn from_image(image: NativeProgramImage) -> Result<Self, SimulatorError> {
        // Safety: upheld by this constructor's caller.
        unsafe { Self::from_image_with_dpi(image, &crate::DpiSymbols::default()) }
    }

    /// Load a compiler-produced image, linking the extern functions its code
    /// calls from `dpi`.
    ///
    /// # Safety
    ///
    /// As for [`Self::from_image`].
    pub unsafe fn from_image_with_dpi(
        image: NativeProgramImage,
        dpi: &crate::DpiSymbols,
    ) -> Result<Self, SimulatorError> {
        // Safety: upheld by this constructor's caller.
        let shared = Arc::new(unsafe { SharedNativeCode::from_image_with_dpi(image, dpi)? });
        Ok(Self::from_shared(shared))
    }

    pub fn new(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<Self, SimulatorError> {
        let image = Self::compile_image(laid_out, options)?;
        // Safety: `image` was produced in-process by the Celox compiler above.
        let mut shared = unsafe { SharedNativeCode::from_image_with_dpi(image, &options.dpi)? };
        if super::speculative_2s::supports_speculative_2s(laid_out, options) {
            shared = shared.with_speculative_source(Arc::new(
                super::speculative_2s::Speculative2sSource {
                    program: Arc::new(laid_out.clone()),
                    options: options.clone(),
                },
            ));
        }
        Ok(Self::from_shared(Arc::new(shared)))
    }

    /// [`Self::new`] for a program the backend may keep: its function units
    /// compile at their first call, so a unit the simulation never calls is
    /// never compiled. A program without function units, or a host whose
    /// generated code cannot enter the compiler, compiles as [`Self::new`].
    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    pub(crate) fn new_shared(
        laid_out: &Arc<LaidOutProgram>,
        options: &SimulatorOptions,
    ) -> Result<Self, SimulatorError> {
        let lazy_tier3 = laid_out.sir.parallel.is_some()
            && matches!(options.native_pgo, crate::NativePgoMode::Auto)
            && options.compile_lane_kernels
            && options.optimize_options.parallel_lanes() > 1
            && options.optimize_options.parallel_partition() != crate::ParallelPartition::Always
            && !tracing::enabled!(target: "celox::parallel", tracing::Level::TRACE);
        let mut compile_options = options.clone();
        if lazy_tier3 {
            // Compile sequential native code quickly without paying upfront
            // parallel compilation across cold/unvisited phases; Tier 3
            // compiles only hot heavy kernels asynchronously via Online PGO.
            compile_options.compile_lane_kernels = false;
        }
        let make_tier3 = || {
            Arc::new(super::parallel_jit::Tier3ParallelSource {
                program: Arc::clone(laid_out),
                options: options.clone(),
                max_lanes: options.optimize_options.parallel_lanes(),
                trigger_min_ns: None,
            })
        };
        let wants_speculative = super::speculative_2s::supports_speculative_2s(laid_out, options);
        let make_speculative = || {
            Arc::new(super::speculative_2s::Speculative2sSource {
                program: Arc::clone(laid_out),
                options: options.clone(),
            })
        };
        #[cfg(lazy_native_functions)]
        if !laid_out.sir.functions.is_empty() {
            let mut shared = SharedNativeCode::with_lazy_functions(laid_out, &compile_options)?;
            if lazy_tier3 {
                shared = shared.with_tier3_parallel(make_tier3());
            }
            if wants_speculative {
                shared = shared.with_speculative_source(make_speculative());
            }
            return Ok(Self::from_shared(Arc::new(shared)));
        }
        let image = Self::compile_image(laid_out, &compile_options)?;
        // Safety: `image` was produced in-process by the Celox compiler above.
        let mut shared = unsafe { SharedNativeCode::from_image_with_dpi(image, &options.dpi)? };
        if lazy_tier3 {
            shared = shared.with_tier3_parallel(make_tier3());
        }
        if wants_speculative {
            shared = shared.with_speculative_source(make_speculative());
        }
        Ok(Self::from_shared(Arc::new(shared)))
    }

    #[cfg(any(
        all(target_arch = "x86_64", not(feature = "arm64-codegen")),
        all(target_arch = "aarch64", not(feature = "x86_64-codegen"))
    ))]
    pub(crate) fn new_with_codegen_trace(
        laid_out: &LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<(Self, NativeCodegenTrace), SimulatorError> {
        let (image, trace) = Self::compile_image_with_codegen_trace(laid_out, options)?;
        // Safety: `image` was produced in-process by the Celox compiler above.
        let shared = unsafe { SharedNativeCode::from_image_with_dpi(image, &options.dpi)? };
        let backend = Self::from_shared(Arc::new(shared));
        Ok((backend, trace))
    }

    /// Create a new backend instance from shared compiled code.
    /// Each instance gets its own simulation state memory.
    pub fn from_shared(shared: Arc<SharedNativeCode>) -> Self {
        let mut mem_size_words = shared.required_image_words();
        let pgo_needed_words = if shared.pgo_counter_bytes > 0 {
            let counter_base = shared.native_memory_size.next_multiple_of(64);
            counter_base
                .saturating_add(shared.pgo_counter_bytes)
                .div_ceil(8)
                .saturating_add(16)
        } else {
            0
        };
        // When Tier 3 lazy parallel JIT may compile per-lane spill arenas later,
        // pre-size the state image so dynamic lane kernels activate immediately
        // without reallocating or moving the live memory image.
        let reserve_words = if let Some(tier3) = &shared.tier3_parallel {
            let lanes = tier3.max_lanes as usize;
            let extra = (mem_size_words.max(1024) / 4)
                .saturating_mul(lanes)
                .max(lanes.saturating_mul(4096));
            if shared.layout.embedded_scratch().is_none() {
                mem_size_words = mem_size_words.saturating_add(extra);
            }
            mem_size_words.saturating_add(extra)
        } else if shared.speculative_source.is_some() {
            // Reserve spill-arena slack for Tier 2 callees that must re-emit
            // strictly above `tier1.native_memory_size` to avoid overlapping
            // `CompiledScheduler`'s spill arena.
            mem_size_words.saturating_add((mem_size_words / 4).max(4096))
        } else {
            mem_size_words
        }
        .max(pgo_needed_words);
        let mut memory = MemoryImage::zeroed(mem_size_words);
        if reserve_words > mem_size_words {
            memory.reserve_total(reserve_words);
        }
        let runtime_event_buffer = Arc::new(RuntimeEventBuffer::new(
            shared.layout.runtime_event_buffer_size,
        ));
        // Generated scheduler code clears these flags one complete word at a time.
        let comb_capture_enabled = vec![
            0;
            shared
                .layout
                .runtime_event_site_layouts
                .len()
                .max(1)
                .next_multiple_of(8)
        ];

        // Initialize 4-state regions to X (v=1, m=1)
        for &(offset, allocated_size) in &shared.four_state_inits {
            unsafe {
                let base_ptr = (memory.as_mut_ptr() as *mut u8).add(offset);
                std::ptr::write_bytes(base_ptr, 0xFF, allocated_size);
                let mask_ptr = base_ptr.add(allocated_size);
                std::ptr::write_bytes(mask_ptr, 0xFF, allocated_size);
            }
        }
        crate::backend::canonicalize_four_state_padding(memory.as_mut_bytes(), &shared.layout);

        let slow_calls = shared.layout.settle_check();
        let avail_bytes = memory.len_words() * 8;
        let cap_bytes = memory.capacity_words() * 8;
        let parallel_dispatch = Box::new(super::parallel_jit::ParallelDispatchState::new(
            Arc::clone(&shared),
            avail_bytes,
            cap_bytes,
        ));
        let speculative = Box::new(super::speculative_2s::Speculative2sState::new(Arc::clone(
            &shared,
        )));
        let pgo = Box::new(super::online_pgo::PgoState::new(
            Arc::clone(&shared),
            cap_bytes,
        ));
        let mut backend = Self {
            compiled: shared,
            memory,
            runtime_event_buffer,
            comb_capture_enabled,
            heap: Default::default(),
            execution_timing: None,
            slow_calls,
            parallel_dispatch,
            speculative,
            pgo,
            pending_split_applies: 0,
        };
        backend.install_event_buffers();
        let compiled = Arc::clone(&backend.compiled);
        backend.apply_initial_values(&compiled.program_image.design.initial_state);
        backend
    }

    /// Build a backend from compiled code plus an existing live simulation
    /// state, e.g. when a tiered simulation promotes from the interpreter.
    ///
    /// The caller must guarantee the state was produced against the same
    /// laid-out program (identical layout), and that the event buffer `Arc`
    /// is the one referenced by the state header so its pointer stays valid.
    pub(crate) fn adopt_shared_with_state(
        shared: Arc<SharedNativeCode>,
        mut memory: MemoryImage,
        runtime_event_buffer: Arc<RuntimeEventBuffer>,
        mut comb_capture_enabled: Vec<u8>,
        heap: Box<celox_heap::Heap>,
    ) -> Self {
        crate::backend::canonicalize_four_state_padding(memory.as_mut_bytes(), &shared.layout);
        comb_capture_enabled.resize(
            shared
                .layout
                .runtime_event_site_layouts
                .len()
                .max(1)
                .next_multiple_of(8),
            0,
        );
        let required_words = shared.required_image_words();
        if memory.len_words() < required_words {
            memory.resize_zeroed_within_capacity(required_words);
        }
        // When Tier 3 lazy parallel JIT is enabled, expand within the existing
        // reserved capacity so trampolines can activate compiled lane kernels
        // without needing a host resize.
        if shared.tier3_parallel.is_some() && memory.capacity_words() > memory.len_words() {
            let cap = memory.capacity_words();
            memory.resize_zeroed_within_capacity(cap);
        }
        shared.zero_aot_pgo_counters(&mut memory);
        let slow_calls = shared.layout.settle_check();
        let avail_bytes = memory.len_words() * 8;
        let cap_bytes = memory.capacity_words() * 8;
        let parallel_dispatch = Box::new(super::parallel_jit::ParallelDispatchState::new(
            Arc::clone(&shared),
            avail_bytes,
            cap_bytes,
        ));
        let speculative = Box::new(super::speculative_2s::Speculative2sState::new(Arc::clone(
            &shared,
        )));
        let pgo = Box::new(super::online_pgo::PgoState::new(
            Arc::clone(&shared),
            cap_bytes,
        ));
        let mut backend = Self {
            compiled: shared,
            memory,
            runtime_event_buffer,
            comb_capture_enabled,
            heap,
            execution_timing: None,
            slow_calls,
            parallel_dispatch,
            speculative,
            pgo,
            pending_split_applies: 0,
        };
        // The state names the previous tier's extern function table; point it
        // at the one this code owns.
        backend.install_extern_functions();
        backend.install_heap();
        backend
    }

    fn apply_initial_values(&mut self, initial_state: &[InitialStateValue<AbsoluteAddr>]) {
        for init in initial_state {
            self.apply_initial_value(init);
        }
    }

    /// Read memory files from the host file system (IEEE 1800-2023 21.4),
    /// for an instance that runs without a [`crate::Simulator`], which reads
    /// them through its own file system: those its code loads when the
    /// loads execute, and those the initial state loads now, applying the
    /// initial state again, in order, with their words. Returns the
    /// warnings and errors of the initial loads.
    pub fn load_initial_memory_files(&mut self) -> Vec<InitialMemoryFileReport> {
        // So do the loads its code makes when they execute.
        let compiled = Arc::clone(&self.compiled);
        self.heap.set_memory_file_reader(
            crate::HostMemoryFileReader::new(compiled.program_image.design.memory_file_bases())
                .into_heap_reader(),
        );
        let initial_state = &compiled.program_image.design.initial_state;
        if !initial_state
            .iter()
            .any(|init| matches!(init.data, InitialStateData::MemoryFile(_)))
        {
            return Vec::new();
        }
        let mut reports = Vec::new();
        for init in initial_state {
            let InitialStateData::MemoryFile(load) = &init.data else {
                self.apply_initial_value(init);
                continue;
            };
            let outcome = celox_frontend_core::memory_file::load_memory_file(load, |path| {
                std::fs::read_to_string(path)
            });
            let signal = self.resolve_signal(&init.address);
            self.apply_initial_memory_writes(signal, &outcome.runs);
            for (severity, message) in [
                (celox_design::Severity::Warning, outcome.warning),
                (celox_design::Severity::Error, outcome.error),
            ] {
                if let Some(message) = message {
                    reports.push(InitialMemoryFileReport {
                        severity,
                        message,
                        location: load.location.clone(),
                    });
                }
            }
        }
        reports
    }

    fn apply_initial_value(&mut self, init: &InitialStateValue<AbsoluteAddr>) {
        {
            let signal = self.resolve_signal(&init.address);
            match &init.data {
                InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                } if signal.array_layout.is_some() => {
                    // An unpacked array is written element by element.
                    let runs = InitialStateData::packed_write_runs(
                        value,
                        mask,
                        written_mask,
                        signal.width,
                        self.compiled.options.four_state && signal.is_4state,
                    );
                    self.apply_initial_memory_writes(signal, &runs);
                }
                InitialStateData::Packed {
                    value,
                    mask,
                    written_mask,
                } => {
                    let width_mask = if signal.width == 0 {
                        BigUint::default()
                    } else {
                        (BigUint::from(1u8) << signal.width) - BigUint::from(1u8)
                    };
                    let preserve_mask = &width_mask ^ (written_mask & &width_mask);
                    let (current_value, current_mask) = self.get_four_state(signal);
                    let value = (current_value & &preserve_mask) | (value & written_mask);
                    let mask = (current_mask & &preserve_mask) | (mask & written_mask);
                    if self.compiled.options.four_state && signal.is_4state {
                        self.set_four_state(signal, value, mask);
                    } else {
                        let known_mask = &width_mask ^ (&mask & &width_mask);
                        self.set_wide(signal, value & known_mask);
                    }
                }
                InitialStateData::Writes(runs) => self.apply_initial_memory_writes(signal, runs),
                // The simulator that runs the instance loads the file through
                // its file system, applying the initial state again.
                InitialStateData::MemoryFile(_) => {}
                InitialStateData::String(bytes) => {
                    let handle = self.heap.intern(bytes);
                    self.set(signal, u64::from(handle));
                }
            }
        }
    }

    fn apply_initial_memory_writes(&mut self, signal: SignalSlot, runs: &[InitialStateWriteRun]) {
        let value_byte_size = signal.width.div_ceil(8);
        let write_mask = self.compiled.options.four_state && signal.is_4state;
        let mem = self.mem_bytes_mut();

        for run in runs {
            if run.bit_width == 0 {
                continue;
            }
            // Two-state storage has no mask plane to hold an X or a Z.
            let run = if write_mask {
                std::borrow::Cow::Borrowed(run)
            } else {
                run.two_state()
            };
            let run = &*run;
            if signal.array_layout.is_some() {
                write_initial_run_to_plane(mem, signal, false, run, &run.value_bytes);
                if write_mask {
                    write_initial_run_to_plane(mem, signal, true, run, &run.mask_bytes);
                }
                continue;
            }
            if run.bit_offset.is_multiple_of(8) && run.bit_width.is_multiple_of(8) {
                let byte_offset = run.bit_offset / 8;
                let byte_width = run.bit_width / 8;
                let value_offset = signal.offset + byte_offset;
                mem[value_offset..value_offset + byte_width]
                    .copy_from_slice(&run.value_bytes[..byte_width]);
                if write_mask {
                    let mask_offset = signal.offset + value_byte_size + byte_offset;
                    mem[mask_offset..mask_offset + byte_width]
                        .copy_from_slice(&run.mask_bytes[..byte_width]);
                }
                continue;
            }

            write_bits_to_memory(
                mem,
                signal.offset * 8 + run.bit_offset,
                run.bit_width,
                &run.value_bytes,
            );
            if write_mask {
                write_bits_to_memory(
                    mem,
                    (signal.offset + value_byte_size) * 8 + run.bit_offset,
                    run.bit_width,
                    &run.mask_bytes,
                );
            }
        }
    }

    /// Start a fresh opt-in measurement of generated native function calls.
    pub fn start_execution_timing(&mut self) {
        self.execution_timing = Some(NativeExecutionTiming::default());
        self.slow_calls = true;
    }

    /// Total capacity of the live image in `u64` words.
    pub(crate) fn memory_word_capacity(&self) -> usize {
        self.memory.capacity_words()
    }

    /// Swap the compiled code image for a newly compiled one in place,
    /// keeping the live state, event buffers, capture flags, and timing.
    /// The caller must supply code from the same laid-out program and only
    /// replace it outside a split evaluate/apply pair: backend scratch may
    /// differ, but semantic state and trigger IDs must remain identical.
    /// The image capacity must cover the new `native_memory_size` requirement.
    pub(crate) fn replace_shared_code(&mut self, shared: Arc<SharedNativeCode>) {
        let mem_size_words = shared.required_image_words();
        if self.memory.len_words() < mem_size_words {
            self.memory.resize_zeroed_within_capacity(mem_size_words);
        }
        if shared.tier3_parallel.is_some() && self.memory.capacity_words() > self.memory.len_words()
        {
            let cap = self.memory.capacity_words();
            self.memory.resize_zeroed_within_capacity(cap);
        }
        shared.zero_aot_pgo_counters(&mut self.memory);
        self.compiled = Arc::clone(&shared);
        self.parallel_dispatch.update_code(
            Arc::clone(&shared),
            self.memory.len_words() * 8,
            self.memory.capacity_words() * 8,
        );
        let cap_bytes = self.memory.capacity_words() * 8;
        self.speculative.update_tier1(Arc::clone(&shared));
        self.pgo.update_tier1(shared, cap_bytes);
        // The helper and image-local kernel table belongs to this code image.
        // Replacement may release the previous table, so rebind before any
        // generated function can execute against the transferred live state.
        self.install_extern_functions();
        self.slow_calls = self.execution_timing.is_some() || self.compiled.layout.settle_check();
    }

    /// Diagnostics for Tier 3 lazy parallel JIT and compiled-scheduler
    /// parallel dispatches on this backend instance.
    pub fn tier3_parallel_stats(&self) -> super::parallel_jit::Tier3ParallelStats {
        self.parallel_dispatch.stats
    }

    /// Diagnostics for speculative per-object two-state JIT on this backend
    /// instance.
    pub fn speculative_2s_stats(&self) -> super::speculative_2s::Speculative2sStats {
        self.speculative.stats()
    }

    /// Advance speculative two-state warmup/cooldown and adopt any finished
    /// Tier 2 bundle when no split `eval_only`/`apply` pair is open.
    pub(super) fn speculative_poll_and_adopt(&mut self, slots: u64) {
        if self.pending_split_applies != 0 {
            return;
        }
        if self.speculative.poll_and_advance(slots, &mut self.memory) {
            self.install_extern_functions();
        }
    }

    /// Advance online JIT-PGO warmup/sampling/promotion and update the active
    /// extern function table when switching between Tier 1, instrumented, and
    /// PGO Tier 2 code.
    pub(super) fn pgo_poll_and_adopt(&mut self, slots: u64) {
        if self.pending_split_applies != 0 {
            return;
        }
        if self.pgo.poll_and_advance(slots, &mut self.memory) {
            self.install_extern_functions();
        }
    }

    /// Export the collected offline AOT PGO profile when this backend was
    /// compiled in [`crate::NativePgoMode::Generate`] mode.
    pub fn export_pgo_profile(&self) -> Option<crate::NativePgoProfile> {
        #[cfg(all(target_arch = "x86_64", not(feature = "arm64-codegen")))]
        {
            let meta = self.compiled.aot_pgo_generate.as_ref()?;
            let counter_base = self.compiled.native_memory_size.next_multiple_of(64);
            let raw = self.memory.as_bytes();
            let mut functions = Vec::with_capacity(meta.entries.len());
            for entry in &meta.entries {
                let count = entry.meta.num_counters as usize;
                let mut counters = Vec::with_capacity(count);
                for i in 0..count {
                    let byte_off = counter_base + (entry.counter_start + i) * 8;
                    let val = raw
                        .get(byte_off..byte_off + 8)
                        .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
                        .unwrap_or(0);
                    counters.push(val);
                }
                let reconstructed = entry.meta.reconstruct_function_profile(&counters);
                functions.push(crate::NativePgoFunctionProfile::from_x86(reconstructed));
            }
            Some(crate::NativePgoProfile::from_functions(functions))
        }
        #[cfg(not(all(target_arch = "x86_64", not(feature = "arm64-codegen"))))]
        {
            None
        }
    }

    /// Finalize a deoptimization triggered inside generated code and restore
    /// Tier 1's extern function table.
    pub(super) fn finalize_speculative_deopt(&mut self) {
        if self.speculative.finalize_deopt() {
            self.install_extern_functions();
        }
    }

    /// Execute a direct Tier 2 entry point, catching any deoptimization status
    /// and immediately re-executing `tier1_func` in place on the shared state
    /// image.
    pub(super) fn call_speculative_or_tier1(
        &mut self,
        entry: super::speculative_2s::specialize::Tier2Entry,
        tier1_func: NativeSimFunc,
        is_comb: bool,
    ) -> Result<(), SimulatorErrorCode> {
        if is_comb && self.compiled.layout.settle_check() {
            return self.call_speculative_comb_checked(entry, tier1_func);
        }
        let start = self.execution_timing.is_some().then(Instant::now);
        let ptr = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
        let code = unsafe { (entry.func)(ptr) };
        if let Some(site_id) = celox_runtime::decode_deopt_site(code) {
            let resume_partition = self.speculative.record_deopt_site(site_id);
            self.finalize_speculative_deopt();
            if is_comb && let Some(settle) = self.compiled.layout.settle.as_ref() {
                unsafe {
                    settle.mark_partitions_from_and_waits(ptr, resume_partition.unwrap_or(0))
                };
            }
            return self.call_func_timed(tier1_func);
        }
        if self.speculative.take_deopt_pending() {
            self.finalize_speculative_deopt();
        }
        if let (Some(start), Some(timing)) = (start, self.execution_timing.as_mut()) {
            timing.elapsed = timing.elapsed.saturating_add(start.elapsed());
            timing.calls = timing.calls.saturating_add(1);
        }
        native_status(code).map_err(|error| self.compiled.lazy_error(error))
    }

    #[cold]
    fn call_speculative_comb_checked(
        &mut self,
        entry: super::speculative_2s::specialize::Tier2Entry,
        tier1_func: NativeSimFunc,
    ) -> Result<(), SimulatorErrorCode> {
        enum Outcome {
            Deopt(u32),
            Err(SimulatorErrorCode),
        }
        let compiled = Arc::clone(&self.compiled);
        let checked = crate::settle::run_checked(
            self,
            &compiled.layout,
            |backend| backend.memory.as_mut_bytes(),
            |backend| {
                let ptr = backend.memory.as_mut_slice().as_mut_ptr() as *mut u8;
                let code = unsafe { (entry.func)(ptr) };
                if let Some(site_id) = celox_runtime::decode_deopt_site(code) {
                    return Err(Outcome::Deopt(site_id));
                }
                native_status(code).map_err(|e| Outcome::Err(compiled.lazy_error(e)))
            },
        );
        match checked {
            Ok(()) => {
                if self.speculative.take_deopt_pending() {
                    self.finalize_speculative_deopt();
                }
                Ok(())
            }
            Err(Outcome::Deopt(site_id)) => {
                let resume_partition = self.speculative.record_deopt_site(site_id);
                self.finalize_speculative_deopt();
                if let Some(settle) = self.compiled.layout.settle.as_ref() {
                    let ptr = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
                    unsafe {
                        settle.mark_partitions_from_and_waits(ptr, resume_partition.unwrap_or(0))
                    };
                }
                self.call_func_timed(tier1_func)
            }
            Err(Outcome::Err(err)) => Err(err),
        }
    }

    /// Wait for any in-flight Tier 3 parallel compilation and install it (test helper).
    #[cfg(test)]
    pub(crate) fn wait_for_tier3_parallel_for_test(&mut self) {
        self.parallel_dispatch.wait_for_tier3_for_test();
        self.sync_tier3_memory();
    }

    /// Poll completed Tier 3 kernels and expand `memory` within reserved
    /// capacity if any finished kernel needs additional per-lane arena space.
    fn sync_tier3_memory(&mut self) {
        if let Some(required) = self.parallel_dispatch.pending_required_state_bytes() {
            let words = required.div_ceil(8) + 1;
            if words <= self.memory.capacity_words() {
                if self.memory.len_words() < words {
                    self.memory.resize_zeroed_within_capacity(words);
                }
                self.parallel_dispatch.note_memory_grown(
                    self.memory.len_words() * 8,
                    self.memory.capacity_words() * 8,
                );
            }
        }
    }

    /// Stop timing and return the accumulated generated-code interval.
    pub fn finish_execution_timing(&mut self) -> Option<NativeExecutionTiming> {
        self.slow_calls = self.compiled.layout.settle_check();
        self.execution_timing.take()
    }

    fn install_event_buffers(&mut self) {
        use crate::backend::memory_layout::{
            STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET, STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET,
        };

        self.memory.write_header_word(
            STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET,
            self.runtime_event_buffer.as_mut_ptr() as u64,
        );
        self.memory.write_header_word(
            STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET,
            self.comb_capture_enabled.as_ptr() as u64,
        );
        self.install_extern_functions();
        self.install_heap();
    }

    fn install_heap(&mut self) {
        self.memory.write_header_word(
            celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET,
            std::ptr::from_mut(&mut *self.heap) as u64,
        );
    }

    fn install_extern_functions(&mut self) {
        let ptr = self
            .speculative
            .active_extern_table_ptr()
            .or_else(|| self.pgo.active_extern_table_ptr())
            .or_else(|| self.parallel_dispatch.install_private_table())
            .unwrap_or_else(|| self.compiled.extern_functions.as_ptr());
        self.memory.write_header_word(
            celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET,
            ptr as u64,
        );
    }

    /// Get the shared compiled code handle.
    pub fn shared_code(&self) -> Arc<SharedNativeCode> {
        Arc::clone(&self.compiled)
    }

    fn mem_ptr(&self) -> *const u8 {
        self.memory.as_ptr() as *const u8
    }

    fn mem_mut_ptr(&mut self) -> *mut u8 {
        self.memory.as_mut_ptr() as *mut u8
    }

    fn mem_bytes(&self) -> &[u8] {
        let ptr = self.mem_ptr();
        let len = self.memory.len_words() * 8;
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }

    fn mem_bytes_mut(&mut self) -> &mut [u8] {
        let ptr = self.mem_mut_ptr();
        let len = self.memory.len_words() * 8;
        unsafe { std::slice::from_raw_parts_mut(ptr, len) }
    }

    fn read_signal_plane(&self, signal: SignalSlot, mask_plane: bool) -> BigUint {
        let bytes = self.mem_bytes();
        let Some(array) = signal.array_layout else {
            let byte_size = get_byte_size(signal.width);
            let plane_offset = signal.offset + usize::from(mask_plane) * byte_size;
            let mut value = BigUint::from_bytes_le(&bytes[plane_offset..plane_offset + byte_size]);
            if !signal.width.is_multiple_of(8) {
                value &= (BigUint::from(1u8) << signal.width) - BigUint::from(1u8);
            }
            return value;
        };

        let plane_offset = signal.offset + usize::from(mask_plane) * array.plane_size;
        array.gather(&bytes[plane_offset..plane_offset + array.element_extent()])
    }

    fn write_signal_plane(&mut self, signal: SignalSlot, mask_plane: bool, value: &BigUint) {
        let Some(array) = signal.array_layout else {
            let byte_size = get_byte_size(signal.width);
            let plane_offset = signal.offset + usize::from(mask_plane) * byte_size;
            let bytes = self.mem_bytes_mut();
            bytes[plane_offset..plane_offset + byte_size].fill(0);
            let value_bytes = value.to_bytes_le();
            let copy_len = value_bytes.len().min(byte_size);
            bytes[plane_offset..plane_offset + copy_len].copy_from_slice(&value_bytes[..copy_len]);
            if !signal.width.is_multiple_of(8) && byte_size != 0 {
                bytes[plane_offset + byte_size - 1] &= (1u8 << (signal.width % 8)) - 1;
            }
            return;
        };

        let plane_offset = signal.offset + usize::from(mask_plane) * array.plane_size;
        // A handle on part of an array keeps the whole array's plane size,
        // which locates the mask plane: only its own elements are written.
        let plane = &mut self.mem_bytes_mut()[plane_offset..plane_offset + array.element_extent()];
        plane.fill(0);
        array.scatter(plane, value);
    }

    /// Run one lane-partitioned kernel on the lane workers.
    ///
    /// The calling thread executes lane 0. If worker threads cannot be
    /// started, the kernel runs sequentially in its listed task order.
    fn run_lane_kernel(
        &mut self,
        lanes: u32,
        kernel: &super::lanes::NativeLaneKernel,
        mark_scheduler_dirty: bool,
    ) -> Result<(), SimulatorErrorCode> {
        let start = self.execution_timing.is_some().then(Instant::now);
        let state = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
        let code = self
            .parallel_dispatch
            .run_lane_kernel_raw(state, lanes, kernel);
        self.compiled
            .mark_parallel_state_dirty(state, mark_scheduler_dirty);
        if let (Some(start), Some(timing)) = (start, self.execution_timing.as_mut()) {
            timing.elapsed = timing.elapsed.saturating_add(start.elapsed());
            timing.calls = timing.calls.saturating_add(1);
        }
        native_status(code).map_err(|error| self.compiled.lazy_error(error))
    }

    /// Execute up to `count` consecutive cycles of a lane-partitioned kernel
    /// inside a single persistent worker batch, stopping early on any runtime
    /// event or task failure.
    fn run_lane_kernel_many(
        &mut self,
        lanes: u32,
        kernel: &super::lanes::NativeLaneKernel,
        count: u64,
    ) -> (u64, Result<(), SimulatorErrorCode>) {
        if count == 0 {
            return (0, Ok(()));
        }
        if self
            .parallel_dispatch
            .lane_pool
            .as_ref()
            .is_none_or(|pool| pool.lanes() < lanes)
        {
            match celox_runtime::parallel::LanePool::new(lanes) {
                Ok(pool) => self.parallel_dispatch.lane_pool = Some(pool),
                Err(error) => {
                    tracing::warn!("lane workers unavailable, running sequentially: {error}");
                }
            }
        }
        let start = self.execution_timing.is_some().then(Instant::now);
        let start_seq = self
            .runtime_event_buffer
            .load_atomic_u64(0, Ordering::Acquire);
        let event_buf = &*self.runtime_event_buffer;
        let state = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
        let runner = super::lanes::NativeTaskRunner {
            memory: state,
            functions: &kernel.functions,
        };
        let (completed, result) = match &mut self.parallel_dispatch.lane_pool {
            Some(pool) => pool.run_many(&kernel.schedule, &runner, count, |_| {
                event_buf.load_atomic_u64(0, Ordering::Acquire) == start_seq
            }),
            None => {
                let mut completed = 0;
                let mut err = None;
                while completed < count {
                    if let Err(failure) = kernel.schedule.run_sequential(&runner) {
                        err = Some(failure);
                        break;
                    }
                    completed += 1;
                    if event_buf.load_atomic_u64(0, Ordering::Acquire) != start_seq {
                        break;
                    }
                }
                (completed, err.map_or(Ok(()), Err))
            }
        };
        if completed > 0 || result.is_err() {
            self.compiled.mark_parallel_state_dirty(state, true);
        }
        if let (Some(start), Some(timing)) = (start, self.execution_timing.as_mut()) {
            timing.elapsed = timing.elapsed.saturating_add(start.elapsed());
            timing.calls = timing.calls.saturating_add(1);
        }
        (
            completed,
            result.map_err(|failure| {
                self.compiled.lazy_error(
                    native_status(failure.code)
                        .err()
                        .unwrap_or(SimulatorErrorCode::InternalError),
                )
            }),
        )
    }

    fn lane_comb_kernel(&self) -> bool {
        self.parallel_dispatch.dynamic_comb.is_some()
            || self
                .compiled
                .lane_kernels
                .as_ref()
                .is_some_and(|kernels| kernels.comb.is_some())
    }

    fn lane_fused_kernel(&self, event: NativeEventRef) -> bool {
        self.parallel_dispatch
            .dynamic_fused
            .get(event.id)
            .is_some_and(Option::is_some)
            || self.compiled.lane_kernels.as_ref().is_some_and(|kernels| {
                kernels
                    .fused
                    .get(event.id)
                    .is_some_and(|kernel| kernel.is_some())
            })
    }

    fn lane_event_kernel(&self, event: NativeEventRef) -> bool {
        self.parallel_dispatch
            .dynamic_events
            .get(event.id)
            .is_some_and(Option::is_some)
            || self.compiled.lane_kernels.as_ref().is_some_and(|kernels| {
                kernels
                    .events
                    .get(event.id)
                    .is_some_and(|kernel| kernel.is_some())
            })
    }

    fn call_func(memory: &mut [u64], func: NativeSimFunc) -> Result<(), SimulatorErrorCode> {
        // SAFETY: this call exclusively owns the initialized image.
        unsafe { Self::call_raw(memory.as_mut_ptr().cast(), func) }
    }

    pub(in crate::backend::native) unsafe fn call_raw(
        ptr: *mut u8,
        func: NativeSimFunc,
    ) -> Result<(), SimulatorErrorCode> {
        // SAFETY: the caller supplies the native image and exclusive execution.
        native_status(unsafe { func(ptr) })
    }

    fn call_func_timed(&mut self, func: NativeSimFunc) -> Result<(), SimulatorErrorCode> {
        if !self.slow_calls {
            return Self::call_func(self.memory.as_mut_slice(), func)
                .map_err(|error| self.compiled.lazy_error(error));
        }
        self.call_func_slow(func)
            .map_err(|error| self.compiled.lazy_error(error))
    }

    #[cold]
    fn call_func_slow(&mut self, func: NativeSimFunc) -> Result<(), SimulatorErrorCode> {
        let is_comb = func as usize == self.compiled.comb_func as usize
            || self
                .pgo
                .active_comb()
                .is_some_and(|pgo_comb| func as usize == pgo_comb as usize);
        if is_comb && self.compiled.layout.settle_check() {
            let compiled = Arc::clone(&self.compiled);
            return crate::settle::run_checked(
                self,
                &compiled.layout,
                |backend| backend.memory.as_mut_bytes(),
                |backend| backend.call_func_measured(func),
            );
        }
        self.call_func_measured(func)
    }

    fn call_func_measured(&mut self, func: NativeSimFunc) -> Result<(), SimulatorErrorCode> {
        let Some(_) = self.execution_timing else {
            return Self::call_func(self.memory.as_mut_slice(), func);
        };
        let start = Instant::now();
        let result = Self::call_func(self.memory.as_mut_slice(), func);
        let elapsed = start.elapsed();
        let timing = self
            .execution_timing
            .as_mut()
            .expect("native execution timing was enabled before the call");
        timing.elapsed = timing.elapsed.saturating_add(elapsed);
        timing.calls = timing.calls.saturating_add(1);
        result
    }

    fn call_func_many(
        memory: &mut [u64],
        func: NativeSimFunc,
        count: u64,
    ) -> (u64, Result<(), SimulatorErrorCode>) {
        use crate::backend::memory_layout::STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET;

        if count == 0 {
            return (0, Ok(()));
        }
        let remaining_word = STATE_HEADER_NATIVE_LOOP_REMAINING_OFFSET / 8;
        memory[remaining_word] = count;
        let ptr = memory.as_mut_ptr() as *mut u8;
        let ret = unsafe { func(ptr) };
        let completed = count.saturating_sub(memory[remaining_word]);
        (completed, native_status(ret))
    }

    fn call_func_many_timed(
        &mut self,
        func: NativeSimFunc,
        count: u64,
    ) -> (u64, Result<(), SimulatorErrorCode>) {
        let (completed, result) = self.call_func_many_measured(func, count);
        (
            completed,
            result.map_err(|error| self.compiled.lazy_error(error)),
        )
    }

    fn call_func_many_measured(
        &mut self,
        func: NativeSimFunc,
        count: u64,
    ) -> (u64, Result<(), SimulatorErrorCode>) {
        if self.execution_timing.is_none() || count == 0 {
            return Self::call_func_many(self.memory.as_mut_slice(), func, count);
        }
        let start = Instant::now();
        let result = Self::call_func_many(self.memory.as_mut_slice(), func, count);
        let elapsed = start.elapsed();
        let timing = self
            .execution_timing
            .as_mut()
            .expect("native execution timing was enabled before the call");
        timing.elapsed = timing.elapsed.saturating_add(elapsed);
        timing.calls = timing.calls.saturating_add(1);
        result
    }
}

#[cfg(test)]
mod tests;
