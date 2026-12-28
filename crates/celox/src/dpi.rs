//! Linking the C functions a design calls through SystemVerilog DPI-C
//! imports.
//!
//! A compiled design calls each imported function through a table of
//! function addresses whose address the state header holds, so generated
//! code and native images contain no host addresses. The table is resolved
//! from [`DpiSymbols`] when a simulator is built.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: a native function unit compiled at its first call, on any thread that runs generated code, points its table slot at its code"
)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use celox_design::ExternFunction;
use thiserror::Error;

#[cfg(feature = "host-runtime")]
mod adapters;
#[cfg(feature = "host-runtime")]
mod sources;
#[cfg(feature = "host-runtime")]
pub(crate) use sources::Instance;
#[cfg(feature = "host-runtime")]
pub use sources::{DpiLogicPartSelectAbi, DpiSources};

/// Where the C functions of DPI-C imports are found.
///
/// A function registered by name is found first; otherwise each shared
/// library is searched in the order it was added.
#[derive(Clone, Default)]
pub struct DpiSymbols {
    functions: Vec<(String, usize)>,
    libraries: Vec<PathBuf>,
    #[cfg(feature = "host-runtime")]
    pub(crate) instance: Option<Arc<sources::Instance>>,
    /// An import nothing provides is not linked: its calls are a run-time
    /// error, which only an elaboration that never runs the design may
    /// accept (see
    /// [`crate::SimulatorBuilder::allow_unlinked_dpi_for_elaboration`]).
    allow_unlinked: bool,
    /// The table resolved by [`Self::resolve_ahead`], for these functions.
    resolved: Option<(Vec<ExternFunction>, ExternFunctionTable)>,
}

impl fmt::Debug for DpiSymbols {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DpiSymbols")
            .field(
                "functions",
                &self
                    .functions
                    .iter()
                    .map(|(name, _)| name)
                    .collect::<Vec<_>>(),
            )
            .field("libraries", &self.libraries)
            .finish()
    }
}

/// A failure to link the C functions of DPI-C imports.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DpiError {
    /// No registered function or library provides the C symbol.
    #[error("DPI-C import `{name}` is not provided by any registered function or library")]
    UnresolvedFunction { name: String },
    /// A shared library could not be loaded.
    #[error("cannot load DPI-C library `{}`: {reason}", path.display())]
    LibraryLoad { path: PathBuf, reason: String },
    /// An imported prototype requires a typed C calling convention.
    #[error("cannot build DPI-C call adapter: {0}")]
    Adapter(String),
    /// Compiling a model or binding its generated callbacks failed.
    #[error("cannot prepare DPI-C sources: {0}")]
    Sources(String),
    /// Shared libraries cannot be loaded on this target.
    #[error("DPI-C libraries cannot be loaded on this target")]
    LibrariesUnsupported,
}

impl DpiSymbols {
    pub(crate) fn has_imports(&self) -> bool {
        // A prepared model can provide every import itself. Its aggregate
        // adapters still require the scheduled path, even without -sv_lib.
        #[cfg(feature = "host-runtime")]
        if self.has_prepared_instance() {
            return true;
        }
        !self.functions.is_empty() || !self.libraries.is_empty() || self.allow_unlinked
    }

    /// Registers `address` for `name`, replacing an earlier registration.
    pub(crate) fn add_function(&mut self, name: String, address: usize) {
        self.resolved = None;
        match self.functions.iter_mut().find(|(known, _)| *known == name) {
            Some((_, known)) => *known = address,
            None => self.functions.push((name, address)),
        }
    }

    pub(crate) fn add_library(&mut self, path: PathBuf) {
        self.resolved = None;
        self.libraries.push(path);
    }

    #[cfg(feature = "host-runtime")]
    pub(crate) fn has_prepared_instance(&self) -> bool {
        self.instance.is_some()
    }

    /// Install a private runtime for one simulation. It owns both the C
    /// model and any suspended callback frames.
    #[cfg(feature = "host-runtime")]
    pub(crate) unsafe fn add_sources(&mut self, model: &DpiSources) -> Result<(), DpiError> {
        if self.instance.is_some() {
            return Err(DpiError::Sources("DPI-C sources already linked".to_owned()));
        }
        // SAFETY: the caller trusts this native model and its initializers.
        self.instance = unsafe { model.instance()? }.map(Arc::new);
        self.libraries
            .extend_from_slice(model.standalone_libraries());
        self.resolved = None;
        Ok(())
    }

    pub(crate) fn allow_unlinked(&mut self) {
        self.resolved = None;
        self.allow_unlinked = true;
    }

    /// The addresses of `functions`, in order.
    pub(crate) fn resolve(
        &self,
        functions: &[ExternFunction],
    ) -> Result<ExternFunctionTable, DpiError> {
        if let Some((resolved, table)) = &self.resolved
            && resolved == functions
        {
            return Ok(table.clone());
        }
        // Internal helpers precede the user table so persisted machine code
        // resolves them in the loading process instead of embedding addresses.
        let mut addresses = internal_helpers();
        addresses.extend(
            functions
                .iter()
                .map(|function| {
                    #[cfg(feature = "host-runtime")]
                    if let Some(instance) = &self.instance {
                        instance.check_layout(function)?;
                    }
                    #[cfg(feature = "host-runtime")]
                    if function.name == crate::simulator::native_io::SYMBOL
                        && function.signature != crate::simulator::native_io::signature()
                    {
                        return Err(DpiError::UnresolvedFunction {
                            name: function.name.clone(),
                        });
                    }
                    match self.address(&function.name) {
                        // Its calls were replaced by a run-time error (see
                        // `Self::unlinked`): the slot is never called.
                        Err(DpiError::UnresolvedFunction { .. }) if self.allow_unlinked => Ok(0),
                        address => address,
                    }
                })
                .collect::<Result<Vec<_>, _>>()?,
        );
        #[cfg(feature = "host-runtime")]
        let adapters = adapters::bind(functions, &mut addresses[INTERNAL_HELPERS..])
            .map_err(DpiError::Adapter)?;
        let table = ExternFunctionTable::from_addresses(addresses);
        #[cfg(feature = "host-runtime")]
        let table = ExternFunctionTable {
            _adapters: adapters.map(Arc::new),
            _instance: self.instance.clone(),
            ..table
        };
        Ok(table)
    }

    /// The indices of `functions` that nothing provides, when the design may
    /// be built without them (see [`Self::allow_unlinked`]); empty otherwise,
    /// as [`Self::resolve`] then fails for them.
    pub(crate) fn unlinked(&self, functions: &[ExternFunction]) -> Result<Vec<usize>, DpiError> {
        if !self.allow_unlinked {
            return Ok(Vec::new());
        }
        let mut unlinked = Vec::new();
        for (index, function) in functions.iter().enumerate() {
            match self.address(&function.name) {
                Ok(_) => {}
                Err(DpiError::UnresolvedFunction { .. }) => unlinked.push(index),
                Err(error) => return Err(error),
            }
        }
        Ok(unlinked)
    }

    /// Resolve `functions` now and keep the table for later [`Self::resolve`]
    /// calls with the same functions.
    pub(crate) fn resolve_ahead(&mut self, functions: &[ExternFunction]) -> Result<(), DpiError> {
        let table = self.resolve(functions)?;
        self.resolved = Some((functions.to_vec(), table));
        Ok(())
    }

    fn address(&self, name: &str) -> Result<usize, DpiError> {
        #[cfg(feature = "host-runtime")]
        if name == crate::simulator::native_io::SYMBOL {
            return Ok(crate::simulator::native_io::call as *const () as usize);
        }

        if let Some(&(_, address)) = self.functions.iter().find(|(known, _)| known == name) {
            return Ok(address);
        }
        #[cfg(feature = "host-runtime")]
        if let Some(instance) = &self.instance
            && let Some(address) = instance.address(name)
        {
            return Ok(address);
        }
        for path in &self.libraries {
            if let Some(address) = library_symbol(path, name)? {
                return Ok(address);
            }
        }
        Err(DpiError::UnresolvedFunction {
            name: name.to_string(),
        })
    }
}

/// Load the shared library at `path`, binding every symbol it refers to now:
/// one Celox does not provide, such as `svGetScope` of a context import's C
/// code (IEEE 1800-2023 35.5.3), fails the load instead of the first call.
///
/// # Safety
///
/// Loading a library runs its initializers.
#[cfg(feature = "host-runtime")]
unsafe fn open_library(path: &std::path::Path) -> Result<libloading::Library, libloading::Error> {
    #[cfg(unix)]
    {
        use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
        // SAFETY: forwarded from the caller.
        unsafe { Library::open(Some(path), RTLD_NOW | RTLD_LOCAL) }.map(Into::into)
    }
    // Windows binds a library's imports when it loads it.
    #[cfg(not(unix))]
    // SAFETY: forwarded from the caller.
    unsafe {
        libloading::Library::new(path)
    }
}

/// Bind the stateless svdpi.h utilities in the same local loader group
/// as a precompiled ELF model. Opening the wrapper with RTLD_LOCAL keeps
/// the symbols private to this model, even in a host with another simulator.
#[cfg(all(feature = "host-runtime", target_os = "linux"))]
fn with_array_api(path: &std::path::Path) -> Result<libloading::Library, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = dir.path().join("model.so");
    let source = dir.path().join("svdpi.c");
    std::fs::write(&source, include_str!("dpi/sources/svdpi.c")).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.path().join("celox_dpi_array.h"),
        include_str!("dpi/sources/celox_dpi_array.h"),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        dir.path().join("svdpi.h"),
        include_str!("dpi/sources/svdpi.h"),
    )
    .map_err(|e| e.to_string())?;
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let result = std::process::Command::new("cc")
        .args(["-std=c11", "-shared", "-fPIC", "-o"])
        .arg(&output)
        .arg(source)
        .arg("-Wl,--no-as-needed")
        .arg(&path)
        .arg("-Xlinker")
        .arg("-rpath")
        .arg("-Xlinker")
        .arg(path.parent().unwrap())
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).into_owned());
    }
    // SAFETY: the caller opted into loading this native library and its
    // initializers. The wrapper provides only the built-in array functions.
    unsafe { open_library(&output) }.map_err(|e| e.to_string())
}

/// The address of `name` in the shared library at `path`, if it defines it.
///
/// Libraries stay loaded for the life of the process: simulators may outlive
/// any scope, and unloading code that a simulator may still call is unsound.
#[cfg(feature = "host-runtime")]
fn library_symbol(path: &std::path::Path, name: &str) -> Result<Option<usize>, DpiError> {
    use crate::HashMap;
    use std::sync::LazyLock;
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: process-wide cache of leaked DPI-C libraries, loaded from whichever host thread builds a simulator"
    )]
    use std::sync::Mutex;

    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: process-wide cache of leaked DPI-C libraries, loaded from whichever host thread builds a simulator"
    )]
    static LIBRARIES: LazyLock<Mutex<HashMap<PathBuf, &'static libloading::Library>>> =
        LazyLock::new(|| Mutex::new(HashMap::default()));

    let library = {
        let mut libraries = LIBRARIES.lock().unwrap_or_else(|error| error.into_inner());
        match libraries.get(path) {
            Some(library) => *library,
            None => {
                // SAFETY: loading a library runs its initializers; the caller
                // chose to link it into the simulation.
                let library = unsafe { open_library(path) }.map_err(|error| {
                    // The loader's own reason, such as the symbol it could not
                    // bind, is the error's source.
                    let mut reason = error.to_string();
                    let mut source = std::error::Error::source(&error);
                    while let Some(cause) = source {
                        reason.push_str(&format!(": {cause}"));
                        source = cause.source();
                    }
                    reason
                });
                #[cfg(target_os = "linux")]
                let library = library.or_else(|reason| {
                    if path.is_file() && reason.contains("undefined symbol: sv") {
                        with_array_api(path).map_err(|error| format!("{reason} ({error})"))
                    } else {
                        Err(reason)
                    }
                });
                let library = library.map_err(|reason| DpiError::LibraryLoad {
                    path: path.to_path_buf(),
                    reason,
                })?;
                let library: &'static libloading::Library = Box::leak(Box::new(library));
                libraries.insert(path.to_path_buf(), library);
                library
            }
        }
    };
    // SAFETY: the symbol is only read as an address here; it is called with
    // the C signature its DPI-C import declares.
    let symbol = unsafe { library.get::<unsafe extern "C" fn()>(name.as_bytes()) };
    Ok(symbol.ok().map(|symbol| *symbol as usize))
}

#[cfg(not(feature = "host-runtime"))]
fn library_symbol(_path: &std::path::Path, _name: &str) -> Result<Option<usize>, DpiError> {
    Err(DpiError::LibrariesUnsupported)
}

/// The addresses of a design's extern functions, indexed like its
/// `ExternCall` instructions.
///
/// The slots are atomic words: the slot of a native function unit compiled
/// at its first call is pointed at its code while generated code runs.
#[derive(Clone, Debug)]
#[expect(
    clippy::disallowed_types,
    reason = "cross-thread: generated code on any thread reads the slots a function unit compiled at its first call writes"
)]
pub(crate) struct ExternFunctionTable {
    addresses: Arc<[AtomicUsize]>,
    // Keep generated wrappers loaded until the last user of any slot exits.
    #[cfg(feature = "host-runtime")]
    _adapters: Option<Arc<adapters::Library>>,
    #[cfg(feature = "host-runtime")]
    _instance: Option<Arc<sources::Instance>>,
}

impl Default for ExternFunctionTable {
    fn default() -> Self {
        Self::from_addresses(internal_helpers())
    }
}

impl ExternFunctionTable {
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: the slots of `ExternFunctionTable`"
    )]
    fn from_addresses(addresses: impl IntoIterator<Item = usize>) -> Self {
        Self {
            addresses: addresses.into_iter().map(AtomicUsize::new).collect(),
            #[cfg(feature = "host-runtime")]
            _adapters: None,
            #[cfg(feature = "host-runtime")]
            _instance: None,
        }
    }

    /// Append image-local compiled callees after the DPI imports.
    pub(crate) fn append_native_kernels(&mut self, addresses: impl IntoIterator<Item = usize>) {
        self.addresses = Self::from_addresses(
            self.addresses
                .iter()
                .map(|address| address.load(Ordering::Relaxed))
                .chain(addresses)
                .collect::<Vec<_>>(),
        )
        .addresses;
    }

    /// Clone into an independent atomic table so one simulator instance can
    /// bind a private parallel dispatch context and patch its own kernel slots
    /// without affecting other instances sharing the same compiled code.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: extern function table slots are updated atomically while JIT code or lazy compilation threads read them"
    )]
    pub(crate) fn clone_private(&self) -> Self {
        Self {
            addresses: self
                .addresses
                .iter()
                .map(|address| AtomicUsize::new(address.load(Ordering::Acquire)))
                .collect(),
            #[cfg(feature = "host-runtime")]
            _adapters: self._adapters.clone(),
            #[cfg(feature = "host-runtime")]
            _instance: self._instance.clone(),
        }
    }

    /// Store a per-instance speculative two-state dispatch context pointer in
    /// internal slot `-4` (immediately before the parallel context slot), read
    /// by speculative two-state deopt trampolines.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub(crate) fn set_speculative_context(&self, ptr: usize) {
        self.addresses[0].store(ptr, Ordering::Release);
    }

    /// Store a per-instance parallel dispatch context pointer in internal slot
    /// `-3` (immediately before `heap_helper`), read by parallel trampolines.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub(crate) fn set_parallel_context(&self, ptr: usize) {
        self.addresses[1].store(ptr, Ordering::Release);
    }

    /// Update a user/kernel table slot atomically.
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    pub(crate) fn set_slot(&self, slot: usize, address: usize) {
        if let Some(entry) = self.addresses.get(slot + INTERNAL_HELPERS) {
            entry.store(address, Ordering::Release);
        }
    }

    /// Read the per-instance speculative two-state context pointer installed
    /// in the state header's extern function table (`table[-4]`).
    ///
    /// # Safety
    ///
    /// `state` must point to a live simulation state image whose header holds
    /// an [`ExternFunctionTable::as_ptr`].
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: reads atomic extern function table slot -4 shared with generated code"
    )]
    pub(crate) unsafe fn speculative_context_from_state(state: *mut u8) -> usize {
        // SAFETY: forwarded from caller; table[-4] is `addresses[0]`.
        unsafe {
            let table = state
                .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
                .cast::<*const AtomicUsize>()
                .read_unaligned();
            (*table.sub(INTERNAL_HELPERS)).load(Ordering::Acquire)
        }
    }

    /// Read the per-instance parallel dispatch context pointer installed in
    /// the state header's extern function table (`table[-3]`).
    ///
    /// # Safety
    ///
    /// `state` must point to a live simulation state image whose header holds
    /// an [`ExternFunctionTable::as_ptr`].
    #[cfg(any(
        target_arch = "x86_64",
        feature = "arm64-codegen",
        target_arch = "aarch64"
    ))]
    #[expect(
        clippy::disallowed_types,
        reason = "cross-thread: reads atomic extern function table slot -3 shared with generated code"
    )]
    pub(crate) unsafe fn parallel_context_from_state(state: *mut u8) -> usize {
        // SAFETY: forwarded from caller; table[-3] is `addresses[1]`.
        unsafe {
            let table = state
                .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
                .cast::<*const AtomicUsize>()
                .read_unaligned();
            (*table.sub(INTERNAL_HELPERS - 1)).load(Ordering::Acquire)
        }
    }

    /// The user table's address, which the state header holds. The internal
    /// floating-point helper occupies slot `-1`, the heap helper slot `-2`,
    /// the per-instance parallel dispatch context slot `-3`, and the
    /// per-instance speculative two-state context slot `-4`.
    pub(crate) fn as_ptr(&self) -> *const usize {
        self.addresses
            .as_ptr()
            .wrapping_add(INTERNAL_HELPERS)
            .cast::<usize>()
    }

    /// Call function `func` with C integer arguments and return its C integer
    /// result.
    ///
    /// # Safety
    ///
    /// The function must take `args.len()` integer arguments and return an
    /// integer or nothing, as its DPI-C import declares.
    pub(crate) unsafe fn call(&self, func: u32, args: &[u64]) -> u64 {
        // SAFETY: forwarded from the caller.
        let address = self.addresses[func as usize + INTERNAL_HELPERS].load(Ordering::Relaxed);
        unsafe { call_c(address, args) }
    }
}

/// The number of internal helpers in front of the user extern function table.
const INTERNAL_HELPERS: usize = 4;

/// The internal helpers, in table order: the per-instance speculative
/// two-state context slot (`-4`), the per-instance parallel dispatch context
/// slot (`-3`), the heap helper (`-2`), and the floating-point helper (`-1`).
fn internal_helpers() -> Vec<usize> {
    vec![
        0,
        0,
        heap_helper as *const () as usize,
        celox_sir::float::evaluate as *const () as usize,
    ]
}

/// The heap helper that compiled code calls for
/// [`celox_sir::extern_abi::HEAP_HELPER_ID`] and
/// [`celox_sir::extern_abi::COVERAGE_HELPER_ID`], with the state pointer
/// first.
pub(crate) extern "C" fn heap_helper(state: *mut u8, code: u64, a: u64, b: u64, c: u64) -> u64 {
    // SAFETY: compiled code passes the state pointer of an image whose
    // header holds the address of its backend's live heap, and the backend
    // runs no other code on that heap during the call.
    let heap = unsafe {
        &mut *state
            .add(celox_state_layout::STATE_HEADER_HEAP_ADDR_OFFSET)
            .cast::<*mut celox_heap::Heap>()
            .read()
    };
    heap.call(code, a, b, c)
}

/// Call the C function at `address` with integer arguments.
///
/// Every argument is passed and the result read as a 64-bit integer. On the
/// supported C ABIs, an argument or result of a narrower integer type uses
/// the low bits of the same register, so this calls a function of any
/// integer signature correctly; the caller truncates the result.
///
/// # Safety
///
/// `address` must be a C function taking `args.len()` integer arguments.
unsafe fn call_c(address: usize, args: &[u64]) -> u64 {
    macro_rules! call {
        ($($arg:ident),*) => {{
            // SAFETY: forwarded from the caller.
            let function: extern "C" fn($($arg: u64),*) -> u64 =
                unsafe { std::mem::transmute(address) };
            let [$($arg),*] = args else { unreachable!() };
            function($(*$arg),*)
        }};
    }
    match args.len() {
        0 => call!(),
        1 => call!(a0),
        2 => call!(a0, a1),
        3 => call!(a0, a1, a2),
        4 => call!(a0, a1, a2, a3),
        5 => call!(a0, a1, a2, a3, a4),
        6 => call!(a0, a1, a2, a3, a4, a5),
        7 => call!(a0, a1, a2, a3, a4, a5, a6),
        8 => call!(a0, a1, a2, a3, a4, a5, a6, a7),
        9 => call!(a0, a1, a2, a3, a4, a5, a6, a7, a8),
        10 => call!(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9),
        11 => call!(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10),
        12 => call!(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11),
        13 => call!(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12),
        14 => call!(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13),
        15 => call!(
            a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14
        ),
        16 => call!(
            a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15
        ),
        count => panic!("the SIR verifier bounds extern call arguments, not {count}"),
    }
}
