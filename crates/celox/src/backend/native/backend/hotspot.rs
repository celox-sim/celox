//! Code of the hotspot scheduler tier.

use super::*;

/// Allocated scheduler MIR without a guessed native callee scratch extent.
#[cfg(hotspot_jit)]
pub(crate) struct PreparedHotspotScheduler {
    pub(super) program: Arc<LaidOutProgram>,
    /// A later stage can inline more units or optimize the initial image.
    pub(crate) budgeted: bool,
    pub(super) allocated: emit::AllocatedFunction,
    // Only the shared Comb entry is unresolved. All other outlined kernels
    // can compile independently while that entry is still on the worker.
    pub(super) callees: Vec<Option<Arc<HotspotCode>>>,
}

// Exact comparisons can introduce temporary X/Z bits into a unit whose
// storage has only a value plane. Carry the masks through optimization
// and instruction selection. The layout still determines every load and
// store, including those in a scheduler that inlined such a unit.
#[cfg(hotspot_jit)]
fn needs_operand_masks(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> bool {
    unit.blocks.values().any(|block| {
        block
            .instructions
            .iter()
            .any(|inst| matches!(inst, SIRInstruction::Imm(_, value) if value.mask.bits() != 0))
    })
}

#[cfg(hotspot_jit)]
impl PreparedHotspotScheduler {
    /// Optimize, allocate and compile independent callees while Comb compiles.
    /// Only linking and emission wait for its actual scratch extent.
    pub(crate) fn new(
        program: Arc<LaidOutProgram>,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
        inline_budget: Option<usize>,
        share_comb: bool,
    ) -> Result<Self, SimulatorError> {
        let outline_budget = crate::scheduler::scheduler_inline_budget(
            inline_budget,
            share_comb,
            program
                .sir
                .units()
                .map(|u| u.blocks.values().map(|b| b.instructions.len()).sum()),
        );
        let crate::scheduler::HotspotScheduler {
            mut unit,
            callees: outlined,
            budgeted,
        } = crate::scheduler::hotspot_scheduler(&program, outline_budget, Some(cancel)).map_err(
            |error| {
                if cancel.is_cancelled() {
                    crate::backend::compile_cancel::cancelled_error()
                } else {
                    codegen_message(error)
                }
            },
        )?;
        let base = program.runtime().runtime_schema.extern_functions.len();
        let mut shared: Vec<_> = outlined
            .iter()
            .map(|unit| {
                share_comb && matches!(&program.sir.updates.observe[..], [comb] if std::ptr::eq(unit.as_ref(),comb)||unit.as_ref()==comb)
            })
            .collect();
        // A kernel run can call an outlined scan or wait body. The generator
        // adds a caller after its children, so their scratch sizes will be
        // known when compiling it. Even a body equal to Comb must be private
        // here: the host may still be compiling its copy.
        let mut children = Vec::with_capacity(outlined.len());
        for (index, body) in outlined.iter().enumerate() {
            let mut called = Vec::new();
            for child in super::compile_program::scheduler_callees_called(body, base as u32) {
                if child >= index {
                    return Err(codegen_message("invalid hotspot scheduler callee order"));
                }
                shared[child] = false;
                called.push(child);
            }
            children.push(called);
        }
        let calls = shared
            .iter()
            .enumerate()
            .map(|(i, shared)| kernel_call(base + i, !shared))
            .collect::<Result<Vec<_>, _>>()?;
        bind_scheduler_callees(&mut unit, base as u32, &calls)?;
        HotspotCode::validate_units(std::slice::from_ref(&unit))?;
        let mut native = options.x86_options.clone();
        // Sharing Comb still leaves the whole time loop to compile. Use the
        // linear allocator for a large first image and its private callees,
        // then optimize while it runs. A shared Comb keeps its own code.
        native.baseline = cfg!(target_arch = "x86_64")
            && inline_budget.is_some()
            && unit
                .blocks
                .values()
                .map(|block| block.instructions.len())
                .sum::<usize>()
                >= 4096;
        // An optimizing pass can keep a finite inlining budget. Only
        // the initial image should request a subsequent compilation.
        let budgeted = inline_budget.is_some() && (budgeted || native.baseline);
        native.native_tick_loop = false;
        let masks = options.four_state || needs_operand_masks(&unit);
        let unit = prepare_merged_sir(
            SirSources::Scheduler(unit),
            program.layout(),
            masks,
            "hotspot",
            NativeMergeKind::Partial,
            &options.optimize_options.diagnostics,
            Some(cancel),
            native.baseline,
            native.function.is_some(),
            None,
        )?;
        #[cfg(target_arch = "x86_64")]
        let allocated = emit::allocate_owned_prepared_eu(
            unit,
            program.layout(),
            masks,
            "hotspot",
            &native,
            None,
            || cancel.is_cancelled(),
        )
        .map_err(hotspot_pipeline_error)?;
        // No tick loop and no function units: `validate_units` rejects calls.
        #[cfg(target_arch = "aarch64")]
        let allocated = emit::allocate_prepared_eu_with_functions(
            &unit,
            program.layout(),
            masks,
            "hotspot",
            native.native_tick_loop,
            None,
            None,
            || cancel.is_cancelled(),
        )
        .map_err(hotspot_pipeline_error)?;
        let mut callees: Vec<Option<Arc<HotspotCode>>> = Vec::with_capacity(outlined.len());
        for ((mut body, shared), called) in outlined.into_iter().zip(shared).zip(children) {
            if cancel.is_cancelled() {
                return Err(crate::backend::compile_cancel::cancelled_error());
            }
            let code = if shared {
                None
            } else {
                let mut nested;
                let options = if called.is_empty() {
                    options
                } else {
                    // Match the entry convention of the actual callee. A
                    // private region already has the state base installed.
                    bind_scheduler_callees(body.to_mut(), base as u32, &calls)?;
                    nested = options.clone();
                    nested.x86_options =
                        nested
                            .x86_options
                            .with_native_callees(called.iter().map(|&child| {
                                callees[child]
                                    .as_ref()
                                    .expect("private scheduler callee")
                                    .arena_end
                            }));
                    &nested
                };
                Some(Arc::new(HotspotCode::compile_entry(
                    std::slice::from_ref(body.as_ref()),
                    program.layout(),
                    options,
                    cancel,
                    NATIVE_REGIONS,
                    native.baseline,
                )?))
            };
            callees.push(code);
        }
        Ok(Self {
            program,
            budgeted,
            allocated,
            callees,
        })
    }
}

#[cfg(hotspot_jit)]
pub(super) fn hotspot_pipeline_error(source: emit::ChainedEmitError) -> SimulatorError {
    if matches!(source, emit::ChainedEmitError::Cancelled) {
        codegen_err(CodegenError::Cancelled)
    } else {
        codegen_err(CodegenError::NativePipeline { source })
    }
}

/// An independently owned complete entry using the program's existing state ABI.
#[cfg(hotspot_jit)]
pub(crate) struct HotspotCode {
    pub(super) code: jit_mem::JitCode,
    // Direct combinational and clocked entries can span multiple mappings.
    // Scheduler callees always have a single native entry point.
    following: Vec<HotspotCode>,
    // Keep every linked mapping and its immutable address table alive until
    // the caller is retired. Nested code uses a disjoint compiler arena.
    pub(super) callees: Vec<Arc<HotspotCode>>,
    pub(super) extern_functions: Option<crate::dpi::ExternFunctionTable>,
    pub(crate) required_state_size: usize,
    // In a bounded image this can precede large RAMs. A caller must
    // clear this extent, while invocation still checks the whole image.
    arena_end: usize,
    pub(crate) code_size: usize,
}

#[cfg(hotspot_jit)]
impl HotspotCode {
    /// A scalar driver only touches the direct image. It has no host
    /// callbacks, imported symbols, or out-of-line callees.
    #[cfg(target_arch = "x86_64")]
    pub(crate) fn scalar_driver(
        ops: &[celox_backend_x86::native::scalar_driver::Operation],
        output: celox_backend_x86::native::scalar_driver::Output,
        required_state_size: usize,
    ) -> Option<Self> {
        let code =
            celox_backend_x86::native::scalar_driver::compile_to(ops, output, required_state_size)?;
        Some(Self::scalar(code, required_state_size))
    }

    #[cfg(target_arch = "x86_64")]
    pub(crate) fn scalar_block(
        steps: &[celox_backend_x86::native::scalar_driver::block::Step],
        required_state_size: usize,
    ) -> Option<Self> {
        let code = celox_backend_x86::native::scalar_driver::block::compile(
            steps,
            celox_state_layout::STATE_HEADER_SIZE,
            required_state_size,
        )?;
        Some(Self::scalar(code, required_state_size))
    }

    fn append(&mut self, next: Self) {
        self.code_size += next.code_size;
        self.required_state_size = self.required_state_size.max(next.required_state_size);
        self.arena_end = self.arena_end.max(next.arena_end);
        self.following.push(next);
    }

    #[cfg(target_arch = "x86_64")]
    pub(crate) fn scalar_blocks<'a>(
        mut blocks: impl Iterator<Item = &'a [celox_backend_x86::native::scalar_driver::block::Step]>,
        size: usize,
    ) -> Option<Self> {
        let mut entry = Self::scalar_block(blocks.next()?, size)?;
        for block in blocks {
            entry.append(Self::scalar_block(block, size)?);
        }
        Some(entry)
    }

    #[cfg(target_arch = "x86_64")]
    fn scalar(code: jit_mem::JitCode, required_state_size: usize) -> Self {
        Self {
            code_size: code.image().len(),
            code,
            required_state_size,
            // Scalar entries do not allocate private state.
            arena_end: celox_state_layout::STATE_HEADER_SIZE,
            following: Vec::new(),
            callees: Vec::new(),
            extern_functions: None,
        }
    }

    pub(crate) fn compile(
        units: &[crate::ir::ExecutionUnit<RegionedAbsoluteAddr>],
        layout: &MemoryLayout,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
    ) -> Result<Self, SimulatorError> {
        Self::compile_entry(units, layout, options, cancel, false, false)
    }

    /// Direct lowering cuts observe units at statement boundaries with
    /// no live registers. Compile them separately to bound the optimizer's
    /// working set. The frame and service indices are common to every unit.
    pub(crate) fn compile_direct_comb(
        units: &[ExecutionUnit<RegionedAbsoluteAddr>],
        layout: &MemoryLayout,
        options: &SimulatorOptions,
        batch_instructions: usize,
        cancel: &CompileCancel,
        baseline: bool,
    ) -> Result<Self, SimulatorError> {
        let mut first: Option<Self> = None;
        let mut start = 0;
        let mut instructions = 0;
        for (i, unit) in units.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(crate::backend::compile_cancel::cancelled_error());
            }
            // Coalesce small gated drivers to avoid one mapping per gate.
            instructions += unit
                .blocks
                .values()
                .map(|b| b.instructions.len())
                .sum::<usize>();
            if instructions < batch_instructions && i + 1 < units.len() {
                continue;
            }
            let next =
                Self::compile_entry(&units[start..=i], layout, options, cancel, false, baseline)?;
            if let Some(entry) = &mut first {
                entry.append(next);
            } else {
                first = Some(next);
            }
            start = i + 1;
            instructions = 0;
        }
        Ok(first.expect("direct combinational group is nonempty"))
    }

    fn compile_entry(
        units: &[ExecutionUnit<RegionedAbsoluteAddr>],
        layout: &MemoryLayout,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
        region_entry: bool,
        baseline: bool,
    ) -> Result<Self, SimulatorError> {
        Self::validate_units(units)?;
        let mut native = options.x86_options.clone();
        native.baseline = baseline;
        native.native_tick_loop = false;
        let refs = units.iter().collect::<Vec<_>>();
        let compiled = compile_unit_refs_inspected(
            &refs,
            layout,
            options.four_state || units.iter().any(needs_operand_masks),
            "hotspot",
            NativeMergeKind::Partial,
            &native,
            false,
            &options.optimize_options.diagnostics,
            Some(cancel),
            region_entry,
            None,
            &mut |_| {},
        )?;
        Self::from_compiled(compiled, native.diagnostics.perf_map)
    }

    pub(super) fn validate_units(
        units: &[ExecutionUnit<RegionedAbsoluteAddr>],
    ) -> Result<(), SimulatorError> {
        // Calls need a linked function table and disjoint nested scratch. Keep
        // them interpreted until incremental linking implements that contract.
        if units
            .iter()
            .flat_map(|unit| unit.blocks.values())
            .any(|block| {
                block
                    .instructions
                    .iter()
                    .any(|inst| matches!(inst, SIRInstruction::Call { .. }))
            })
        {
            return Err(codegen_message(
                "hotspot entry requires an unlinked function",
            ));
        }
        Ok(())
    }

    pub(super) fn from_compiled(
        compiled: CompiledNativeFunction,
        perf_map: bool,
    ) -> Result<Self, SimulatorError> {
        let code_size = compiled.code.len();
        let code = jit_mem::JitCode::new_named_with_symbols_profiled(
            &compiled.code,
            "celox_hotspot",
            &compiled.symbols,
            perf_map,
        )
        .map_err(|error| codegen_message(format!("hotspot executable allocation: {error}")))?;
        Ok(Self {
            code,
            following: Vec::new(),
            callees: Vec::new(),
            extern_functions: None,
            required_state_size: compiled.required_state_size,
            arena_end: compiled.arena_end,
            code_size,
        })
    }

    pub(crate) fn compile_scheduler(
        prepared: PreparedHotspotScheduler,
        comb: Option<Arc<HotspotCode>>,
        options: &SimulatorOptions,
        cancel: &CompileCancel,
    ) -> Result<Self, SimulatorError> {
        let PreparedHotspotScheduler {
            program,
            allocated,
            callees: prepared_callees,
            ..
        } = prepared;
        let mut callees = Vec::with_capacity(prepared_callees.len());
        let mut additional_bytes = 0usize;
        for prepared in prepared_callees {
            if cancel.is_cancelled() {
                return Err(crate::backend::compile_cancel::cancelled_error());
            }
            let code = if let Some(code) = prepared {
                additional_bytes = additional_bytes.saturating_add(code.code_size);
                code
            } else {
                Arc::clone(comb.as_ref().expect("shared settle was requested"))
            };
            callees.push(code);
        }
        let mut caller_options = options.clone();
        caller_options.x86_options = caller_options
            .x86_options
            .with_native_callees(callees.iter().map(|code| code.arena_end));
        #[cfg(target_arch = "x86_64")]
        let emit::ImageEmission {
            native: emitted,
            required_state_size,
        } = allocated
            .emit_for_image(caller_options.x86_options.arena_base, None, || {
                cancel.is_cancelled()
            })
            .map_err(hotspot_pipeline_error)?;
        #[cfg(target_arch = "aarch64")]
        let emitted = allocated
            .emit(caller_options.x86_options.arena_base, None, || {
                cancel.is_cancelled()
            })
            .map_err(hotspot_pipeline_error)?;
        #[cfg(target_arch = "aarch64")]
        let required_state_size = emitted.required_state_size as usize;
        let symbols = perf_symbols_for_emit_result("hotspot", &emitted);
        let mut caller = Self::from_compiled(
            CompiledNativeFunction {
                code: emitted.code,
                symbols,
                trace: None,
                required_state_size,
                arena_end: emitted.required_state_size as usize,
                #[cfg(target_arch = "x86_64")]
                required_native_features: emitted.required_image_features,
                #[cfg(target_arch = "aarch64")]
                required_native_features: 0,
            },
            caller_options.x86_options.diagnostics.perf_map,
        )?;
        let mut table = options
            .dpi
            .resolve(&program.runtime().runtime_schema.extern_functions)?;
        table.append_native_kernels(callees.iter().map(|code| code.code.fn_ptr as usize));
        caller.code_size = caller.code_size.saturating_add(additional_bytes);
        caller.callees = callees;
        caller.extern_functions = Some(table);
        Ok(caller)
    }

    /// The entry was emitted in this process for the caller's immutable layout.
    pub(crate) fn run(&self, memory: &mut [u64]) -> Result<(), SimulatorErrorCode> {
        if memory.len().saturating_mul(8) < self.required_state_size {
            return Err(SimulatorErrorCode::InternalError);
        }
        // SAFETY: the image is exclusively borrowed and its header is live.
        unsafe { self.run_raw(memory.as_mut_ptr().cast()) }
    }

    pub(super) unsafe fn run_raw(&self, state: *mut u8) -> Result<(), SimulatorErrorCode> {
        // Detached invocations use raw state so no Rust slice remains live
        // across their host callbacks. This mapping owns the immutable table.
        let header = unsafe {
            state
                .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
                .cast::<u64>()
        };
        let previous = unsafe { header.read_unaligned() };
        if let Some(table) = &self.extern_functions {
            unsafe { header.write_unaligned(table.as_ptr() as u64) };
        }
        let result = unsafe { NativeBackend::call_raw(state, self.code.fn_ptr) };
        unsafe { header.write_unaligned(previous) };
        result?;
        for next in &self.following {
            // SAFETY: the caller retains the same exclusive image for
            // the entire group. The size check covers every mapping.
            unsafe { next.run_raw(state) }?;
        }
        Ok(())
    }
}

#[cfg(hotspot_jit)]
impl celox_runtime::backend::NativeProcessCode for HotspotCode {
    unsafe fn invoke(
        &self,
        _index: usize,
        state: *mut u8,
        size: usize,
    ) -> Result<(), SimulatorErrorCode> {
        if size < self.required_state_size {
            return Err(SimulatorErrorCode::InternalError);
        }
        // SAFETY: the caller retains the image and header buffers throughout.
        unsafe { self.run_raw(state) }
    }
}

#[cfg(all(test, hotspot_jit, target_arch = "x86_64"))]
#[test]
fn bounded_hotspot_separates_callee_scratch_from_the_live_image() {
    use crate::{backend::SimBackend, ir::STABLE_REGION};
    use celox_sir::{SIRBuilder, SIRInstruction as I, SIROffset::Static, SIRValue};
    let sim = crate::SimulatorBuilder::<crate::Simulator>::new(
        "module Top (d: input logic<8>, y: output logic<8>,) { assign y = d; }",
        "Top",
    )
    .build_interpreter()
    .unwrap();
    let mut layout = sim.backend.layout().clone();
    let object = *layout.widths.iter().find(|(_, w)| **w == 8).unwrap().0;
    let addr = RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, object);
    let mut b = SIRBuilder::new();
    let v = b.alloc_bit(8, false);
    b.emit(I::Imm(v, SIRValue::new(0xabu8)));
    b.emit(I::Store(addr, Static(0), 8, v, vec![], vec![]));
    let units = [b.flush_eu().unwrap()];
    let start = layout.merged_total_size.next_multiple_of(16);
    // Put a small arena between the known objects and a synthetic RAM.
    // Compile the large layout without allocating or touching the RAM.
    layout.scratch_base_offset = start;
    layout.scratch_size = 4096;
    layout.total_size = (1usize << 32) + start;
    layout.merged_total_size = layout.total_size;
    let compile = |layout: &MemoryLayout, floor: usize| {
        let mut options = SimulatorOptions::default();
        options.x86_options = options.x86_options.with_native_callees([floor]);
        HotspotCode::compile(&units, layout, &options, &CompileCancel::new())
    };
    let leaf = compile(&layout, start).unwrap();
    let caller = compile(&layout, leaf.arena_end).unwrap();
    assert!(start < leaf.arena_end && leaf.arena_end < caller.arena_end);
    assert!(caller.arena_end <= start + 4096);
    assert_eq!(caller.required_state_size, layout.merged_total_size);
    assert!(compile(&layout, start + 4096 - 16).is_err());
    let mut corrupt = layout.clone();
    corrupt.scratch_base_offset = 0;
    assert!(compile(&corrupt, 0).is_err());
    let mut corrupt = layout.clone();
    corrupt.scratch_size = layout.merged_total_size;
    assert!(compile(&corrupt, start).is_err());
    assert!(compile(&layout, start + 4096 + 1).is_err());
    let mut image = vec![0u64; (start + 4096 + 16) / 8];
    assert!(caller.run(&mut image).is_err());

    // Execute the identical addresses in a short image with a guard
    // immediately beyond the reservation.
    layout.total_size = image.len() * 8;
    layout.merged_total_size = layout.total_size;
    let code = compile(&layout, leaf.arena_end).unwrap();
    image[start / 8..].fill(u64::MAX);
    code.run(&mut image).unwrap();
    let offset = layout.offsets[&object];
    assert_eq!(image[offset / 8].to_le_bytes()[offset % 8], 0xab);
    assert!(
        image[start / 8..leaf.arena_end / 8]
            .iter()
            .all(|v| *v == u64::MAX)
    );
    assert!(image[(start + 4096) / 8..].iter().all(|v| *v == u64::MAX));
}
