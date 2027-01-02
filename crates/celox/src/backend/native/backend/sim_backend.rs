//! The simulation backend interface of the native backend.

use super::*;

impl super::super::super::SimBackend for NativeBackend {
    type Event = NativeEventRef;

    fn finish_background_work(&mut self) {
        self.parallel_dispatch.stop_tier3_worker();
        self.speculative.finish_run();
        // Keep the retired code alive until its extern table is replaced.
        if let Some(_retired_pgo) = self.pgo.finish_run() {
            self.install_extern_functions();
        }
        #[cfg(lazy_native_functions)]
        if let Some(functions) = self.compiled.lazy_functions() {
            functions.finish();
        }
    }

    fn layout_epoch(&self) -> u64 {
        self.speculative.layout_epoch()
    }

    fn is_speculative_two_state(&self, addr: &AbsoluteAddr) -> bool {
        self.speculative.is_known_2s(addr)
    }

    fn deopt_on_external_x(&mut self, addr: &AbsoluteAddr) {
        if self.speculative.deopt_on_external_x(addr) {
            self.install_extern_functions();
        }
    }

    fn compiled_scheduler_budget(&self) -> u64 {
        self.speculative
            .scheduler_budget()
            .min(self.pgo.scheduler_budget())
    }

    fn account_compiled_slots(&mut self, count: u64) {
        self.pgo.note_compiled_scheduler();
        self.speculative_poll_and_adopt(count);
        self.pgo_poll_and_adopt(count);
    }

    fn pgo_profile_bytes(&self) -> Option<Vec<u8>> {
        self.export_pgo_profile()
            .and_then(|profile| profile.to_bytes().ok())
    }

    fn eval_comb(&mut self) -> Result<(), SimulatorErrorCode> {
        self.sync_tier3_memory();
        self.pgo.note_comb();
        self.speculative_poll_and_adopt(1);
        self.pgo_poll_and_adopt(1);
        if let Some(entry) = self.speculative.active_comb() {
            let tier1 = self.compiled.comb_func;
            return self.call_speculative_or_tier1(entry, tier1, true);
        }
        if let Some(pgo_comb) = self.pgo.active_comb() {
            return self.call_func_timed(pgo_comb);
        }
        if self.lane_comb_kernel() && !self.compiled.layout.settle_check() {
            let compiled = Arc::clone(&self.compiled);
            let selection = compiled.options.kernel_selection;
            if let Some(dynamic) = self.parallel_dispatch.dynamic_comb.clone() {
                return super::super::super::lanes::run_selected(
                    self,
                    |backend| &mut backend.parallel_dispatch.lane_selectors,
                    super::super::super::lanes::LaneKernelSlot::Comb,
                    selection,
                    |backend| backend.run_lane_kernel(dynamic.lanes, &dynamic.kernel, false),
                    |backend| backend.call_func_timed(compiled.comb_func),
                );
            }
            let kernels = compiled
                .lane_kernels
                .as_ref()
                .expect("checked lane kernels");
            let kernel = kernels.comb.as_ref().expect("checked comb lane kernel");
            return super::super::super::lanes::run_selected(
                self,
                |backend| &mut backend.parallel_dispatch.lane_selectors,
                super::super::super::lanes::LaneKernelSlot::Comb,
                selection,
                |backend| backend.run_lane_kernel(kernels.lanes, kernel, false),
                |backend| backend.call_func_timed(compiled.comb_func),
            );
        }
        let func = self.compiled.comb_func;
        if self.parallel_dispatch.has_tier3_source() && !self.compiled.layout.settle_check() {
            let state_ptr = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
            let code = self.parallel_dispatch.observe_sequential(
                super::super::super::lanes::LaneKernelSlot::Comb,
                super::super::super::lanes::LaneKernelKind::Comb,
                state_ptr,
                || unsafe { func(state_ptr) },
            );
            return native_status(code).map_err(|error| self.compiled.lazy_error(error));
        }
        let res = self.call_func_timed(func);
        if self.speculative.take_deopt_pending() {
            self.finalize_speculative_deopt();
        }
        res
    }

    fn eval_clock_aliases(&mut self, event: NativeEventRef) -> Result<bool, SimulatorErrorCode> {
        let Some(func) = self.compiled.clock_alias_funcs[event.id] else {
            return Ok(false);
        };
        self.call_func_timed(func)?;
        Ok(true)
    }

    fn eval_apply_ff_at(&mut self, event: NativeEventRef) -> Result<(), SimulatorErrorCode> {
        self.sync_tier3_memory();
        self.pgo.note_event(event.id);
        self.speculative_poll_and_adopt(1);
        self.pgo_poll_and_adopt(1);
        if let Some(entry) = self.speculative.active_event(event.id) {
            return self.call_speculative_or_tier1(entry, event.func, false);
        }
        if let Some(pgo_ev) = self.pgo.active_event(event.id) {
            return self.call_func_timed(pgo_ev);
        }
        if self.lane_event_kernel(event) {
            let compiled = Arc::clone(&self.compiled);
            let selection = compiled.options.kernel_selection;
            if let Some(dynamic) = self
                .parallel_dispatch
                .dynamic_events
                .get(event.id)
                .and_then(Option::as_ref)
                .cloned()
            {
                return super::super::super::lanes::run_selected(
                    self,
                    |backend| &mut backend.parallel_dispatch.lane_selectors,
                    super::super::super::lanes::LaneKernelSlot::Event(event.id),
                    selection,
                    |backend| backend.run_lane_kernel(dynamic.lanes, &dynamic.kernel, true),
                    |backend| backend.call_func_timed(event.func),
                );
            }
            let kernels = compiled
                .lane_kernels
                .as_ref()
                .expect("checked lane kernels");
            let kernel = kernels.events[event.id]
                .as_ref()
                .expect("checked event lane kernel");
            return super::super::super::lanes::run_selected(
                self,
                |backend| &mut backend.parallel_dispatch.lane_selectors,
                super::super::super::lanes::LaneKernelSlot::Event(event.id),
                selection,
                |backend| backend.run_lane_kernel(kernels.lanes, kernel, true),
                |backend| backend.call_func_timed(event.func),
            );
        }
        if self.parallel_dispatch.has_tier3_source() {
            let state_ptr = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
            let code = self.parallel_dispatch.observe_sequential(
                super::super::super::lanes::LaneKernelSlot::Event(event.id),
                super::super::super::lanes::LaneKernelKind::Event(event.addr),
                state_ptr,
                || unsafe { (event.func)(state_ptr) },
            );
            return native_status(code).map_err(|error| self.compiled.lazy_error(error));
        }
        self.call_func_timed(event.func)
    }

    fn eval_comb_apply_ff_at(&mut self, event: NativeEventRef) -> Result<(), SimulatorErrorCode> {
        self.sync_tier3_memory();
        self.pgo.note_comb_apply(event.id);
        self.speculative_poll_and_adopt(1);
        self.pgo_poll_and_adopt(1);
        if self.speculative.is_active() {
            if let Some(entry) = self.speculative.active_comb_apply(event.id) {
                let tier1 = event.comb_apply_func.unwrap_or(event.func);
                return self.call_speculative_or_tier1(entry, tier1, false);
            }
            self.eval_comb()?;
            return self.eval_apply_ff_at(event);
        }
        if let Some(pgo_ca) = self.pgo.active_comb_apply(event.id) {
            return self.call_func_timed(pgo_ca);
        }
        // Partitioned fused comb+FF runs as a single cross-phase kernel,
        // competing with the sequential fused (or sequential comb+FF) path.
        if self.lane_fused_kernel(event) && !self.compiled.layout.settle_check() {
            let compiled = Arc::clone(&self.compiled);
            let selection = compiled.options.kernel_selection;
            if let Some(dynamic) = self
                .parallel_dispatch
                .dynamic_fused
                .get(event.id)
                .and_then(Option::as_ref)
                .cloned()
            {
                return super::super::super::lanes::run_selected(
                    self,
                    |backend| &mut backend.parallel_dispatch.lane_selectors,
                    super::super::super::lanes::LaneKernelSlot::Fused(event.id),
                    selection,
                    |backend| backend.run_lane_kernel(dynamic.lanes, &dynamic.kernel, true),
                    |backend| match event.comb_apply_func {
                        Some(comb_apply_func) => backend.call_func_timed(comb_apply_func),
                        None => {
                            backend.call_func_timed(compiled.comb_func)?;
                            backend.call_func_timed(event.func)
                        }
                    },
                );
            }
            let kernels = compiled
                .lane_kernels
                .as_ref()
                .expect("checked lane kernels");
            let kernel = kernels.fused[event.id]
                .as_ref()
                .expect("checked fused lane kernel");
            return super::super::super::lanes::run_selected(
                self,
                |backend| &mut backend.parallel_dispatch.lane_selectors,
                super::super::super::lanes::LaneKernelSlot::Fused(event.id),
                selection,
                |backend| backend.run_lane_kernel(kernels.lanes, kernel, true),
                |backend| match event.comb_apply_func {
                    Some(comb_apply_func) => backend.call_func_timed(comb_apply_func),
                    None => {
                        backend.call_func_timed(compiled.comb_func)?;
                        backend.call_func_timed(event.func)
                    }
                },
            );
        }
        if self.parallel_dispatch.has_tier3_source() && !self.compiled.layout.settle_check() {
            let compiled = Arc::clone(&self.compiled);
            let state_ptr = self.memory.as_mut_slice().as_mut_ptr() as *mut u8;
            let code = self.parallel_dispatch.observe_sequential(
                super::super::super::lanes::LaneKernelSlot::Fused(event.id),
                super::super::super::lanes::LaneKernelKind::Fused(event.addr),
                state_ptr,
                || match event.comb_apply_func {
                    Some(comb_apply_func) => unsafe { comb_apply_func(state_ptr) },
                    None => {
                        let c = unsafe { (compiled.comb_func)(state_ptr) };
                        if c != 0 {
                            c
                        } else {
                            unsafe { (event.func)(state_ptr) }
                        }
                    }
                },
            );
            return native_status(code).map_err(|error| self.compiled.lazy_error(error));
        }
        let Some(comb_apply_func) = event.comb_apply_func else {
            self.eval_comb()?;
            return self.eval_apply_ff_at(event);
        };
        if self.lane_comb_kernel() || self.lane_event_kernel(event) {
            let selection = self.compiled.options.kernel_selection;
            return super::super::super::lanes::run_selected(
                self,
                |backend| &mut backend.parallel_dispatch.lane_selectors,
                super::super::super::lanes::LaneKernelSlot::Fused(event.id),
                selection,
                |backend| {
                    backend.eval_comb()?;
                    backend.eval_apply_ff_at(event)
                },
                |backend| backend.call_func_timed(comb_apply_func),
            );
        }
        self.call_func_timed(comb_apply_func)
    }

    fn eval_comb_apply_ff_many_at(
        &mut self,
        event: NativeEventRef,
        count: u64,
    ) -> (u64, Result<(), SimulatorErrorCode>) {
        if count == 0 {
            return (0, Ok(()));
        }
        self.sync_tier3_memory();
        self.pgo.note_comb_apply(event.id);
        self.speculative_poll_and_adopt(0);
        self.pgo_poll_and_adopt(0);
        if self.speculative.is_active() {
            if let Some(entry) = self.speculative.active_comb_apply(event.id) {
                if self.compiled.options.native_tick_loop && !entry.has_guards {
                    return self.call_func_many_timed(entry.func, count);
                }
                return (1, self.eval_comb_apply_ff_at(event));
            }
            return (1, self.eval_comb_apply_ff_at(event));
        }
        let spec_budget = self
            .speculative
            .scheduler_budget()
            .min(self.pgo.scheduler_budget());
        if spec_budget < u64::MAX {
            let batch = count.min(spec_budget);
            let comb_apply_func = self
                .pgo
                .active_comb_apply(event.id)
                .or(event.comb_apply_func);
            let (completed, result) = if let Some(comb_apply_func) = comb_apply_func {
                if self.compiled.options.native_tick_loop {
                    self.call_func_many_timed(comb_apply_func, batch)
                } else {
                    (1, self.call_func_timed(comb_apply_func))
                }
            } else {
                (1, self.eval_comb_apply_ff_at(event))
            };
            self.speculative_poll_and_adopt(completed);
            self.pgo_poll_and_adopt(completed);
            return (completed, result);
        }
        if let Some(pgo_ca) = self.pgo.active_comb_apply(event.id) {
            return if self.compiled.options.native_tick_loop {
                self.call_func_many_timed(pgo_ca, count)
            } else {
                (1, self.call_func_timed(pgo_ca))
            };
        }
        let has_parallel = self.lane_fused_kernel(event)
            || self.lane_comb_kernel()
            || self.lane_event_kernel(event);
        if has_parallel && !self.compiled.layout.settle_check() {
            let slot = super::super::super::lanes::LaneKernelSlot::Fused(event.id);
            let selection = self.compiled.options.kernel_selection;
            match self
                .parallel_dispatch
                .lane_selectors
                .batch_choice(slot, selection)
            {
                Some((celox_runtime::parallel::KernelChoice::Parallel, budget))
                    if self.lane_fused_kernel(event) =>
                {
                    let batch = count.min(budget);
                    let (executed, result) = if let Some(dynamic) = self
                        .parallel_dispatch
                        .dynamic_fused
                        .get(event.id)
                        .and_then(Option::as_ref)
                        .cloned()
                    {
                        self.run_lane_kernel_many(dynamic.lanes, &dynamic.kernel, batch)
                    } else {
                        let compiled = Arc::clone(&self.compiled);
                        let kernels = compiled
                            .lane_kernels
                            .as_ref()
                            .expect("checked lane kernels");
                        let kernel = kernels.fused[event.id]
                            .as_ref()
                            .expect("checked fused lane kernel");
                        self.run_lane_kernel_many(kernels.lanes, kernel, batch)
                    };
                    self.parallel_dispatch
                        .lane_selectors
                        .advance(slot, executed);
                    return (executed, result);
                }
                Some((celox_runtime::parallel::KernelChoice::Sequential, budget)) => {
                    if let Some(comb_apply_func) = event.comb_apply_func {
                        let batch = count.min(budget);
                        let (executed, result) = if self.compiled.options.native_tick_loop {
                            self.call_func_many_timed(comb_apply_func, batch)
                        } else {
                            (1, self.call_func_timed(comb_apply_func))
                        };
                        self.parallel_dispatch
                            .lane_selectors
                            .advance(slot, executed);
                        return (executed, result);
                    }
                    return (1, self.eval_comb_apply_ff_at(event));
                }
                _ => return (1, self.eval_comb_apply_ff_at(event)),
            }
        }
        // While Tier 3 lazy parallel JIT is warming up or sampling this fused
        // event, run one tick so Online PGO observes per-cycle duration. Once
        // classified Cold/Compiling/Declined, run full native tick-loop batches.
        if self.parallel_dispatch.has_tier3_source() && !self.compiled.layout.settle_check() {
            let slot = super::super::super::lanes::LaneKernelSlot::Fused(event.id);
            match self.parallel_dispatch.tier3_sequential_batch_budget(slot) {
                None => return (1, self.eval_comb_apply_ff_at(event)),
                Some(budget) => {
                    if let Some(comb_apply_func) = event.comb_apply_func {
                        let batch = count.min(budget);
                        let (executed, result) = if self.compiled.options.native_tick_loop {
                            self.call_func_many_timed(comb_apply_func, batch)
                        } else {
                            (1, self.call_func_timed(comb_apply_func))
                        };
                        self.parallel_dispatch.advance_tier3_cold(slot, executed);
                        return (executed, result);
                    }
                    return (1, self.eval_comb_apply_ff_at(event));
                }
            }
        }
        let Some(comb_apply_func) = event.comb_apply_func else {
            return (1, self.eval_comb_apply_ff_at(event));
        };
        if self.compiled.options.native_tick_loop {
            self.call_func_many_timed(comb_apply_func, count)
        } else {
            (1, self.call_func_timed(comb_apply_func))
        }
    }

    fn eval_only_ff_at(&mut self, event: NativeEventRef) -> Result<(), SimulatorErrorCode> {
        self.pgo.note_eval_only(event.addr);
        self.speculative_poll_and_adopt(1);
        self.pgo_poll_and_adopt(1);
        self.pending_split_applies = self.pending_split_applies.saturating_add(1);
        if let Some(entry) = self.speculative.active_eval_only(&event.addr) {
            return self.call_speculative_or_tier1(entry, event.func, false);
        }
        let func = self.pgo.active_eval_only(&event.addr).unwrap_or(event.func);
        self.call_func_timed(func)
    }

    fn apply_ff_at(&mut self, event: NativeEventRef) -> Result<(), SimulatorErrorCode> {
        self.pgo.note_apply(event.addr);
        let res = if let Some(entry) = self.speculative.active_apply(&event.addr) {
            self.call_speculative_or_tier1(entry, event.func, false)
        } else {
            let func = self.pgo.active_apply(&event.addr).unwrap_or(event.func);
            self.call_func_timed(func)
        };
        self.pending_split_applies = self.pending_split_applies.saturating_sub(1);
        res
    }

    fn retains_call_stack(&self) -> bool {
        true
    }

    fn run_process(&mut self, index: usize) -> Result<(), SimulatorErrorCode> {
        self.sync_tier3_memory();
        self.pgo.note_process(index);
        self.speculative_poll_and_adopt(0);
        self.pgo_poll_and_adopt(0);
        let func = self
            .pgo
            .active_process(index)
            .or_else(|| self.compiled.process_funcs.get(index).copied())
            .ok_or(SimulatorErrorCode::InternalError)?;
        let res = self.call_func_timed(func);
        if self.speculative.take_deopt_pending() {
            self.finalize_speculative_deopt();
        }
        res
    }

    fn prepare_process(&mut self, index: usize) -> Option<celox_runtime::backend::PreparedProcess> {
        self.sync_tier3_memory();
        self.speculative_poll_and_adopt(0);
        self.pgo_poll_and_adopt(0);
        self.compiled.process_funcs.get(index)?;
        let code: Arc<dyn celox_runtime::backend::NativeProcessCode> = self
            .pgo
            .active_process_code()
            .unwrap_or_else(|| self.compiled.clone());
        Some(celox_runtime::backend::PreparedProcess::new(
            code,
            self.memory.owner(),
            index,
            self.memory.as_mut_ptr().cast(),
            self.memory.len_words() * 8,
            self.execution_timing.is_some(),
        ))
    }

    fn complete_process(&mut self, elapsed: Option<std::time::Duration>) {
        if self.speculative.take_deopt_pending() {
            self.finalize_speculative_deopt();
        }
        if let (Some(elapsed), Some(timing)) = (elapsed, &mut self.execution_timing) {
            timing.elapsed = timing.elapsed.saturating_add(elapsed);
            timing.calls = timing.calls.saturating_add(1);
        }
    }

    fn resolve_signal(&self, addr: &AbsoluteAddr) -> SignalSlot {
        let layout = &self.compiled.layout;
        let offset = layout.offsets.get(addr).copied().unwrap_or(0);
        let width = layout.widths.get(addr).copied().unwrap_or(0);
        let is_4state = layout.is_4states.get(addr).copied().unwrap_or(false);
        let array_layout = layout
            .unpacked_arrays
            .get(addr)
            .map(|array| SignalArrayLayout {
                element_width: array.element_width,
                element_count: array.element_count,
                element_stride: array.element_stride,
                plane_size: array.plane_size,
            });
        SignalSlot {
            offset,
            width,
            is_4state,
            array_layout,
        }
    }

    fn resolve_event(&self, addr: &AbsoluteAddr) -> NativeEventRef {
        *self
            .compiled
            .event_map
            .get(addr)
            .unwrap_or_else(|| panic!("event not found for {:?}", addr))
    }

    fn resolve_event_opt(&self, addr: &AbsoluteAddr) -> Option<NativeEventRef> {
        self.compiled.event_map.get(addr).copied()
    }

    fn resolve_eval_only_event(&self, addr: &AbsoluteAddr) -> Option<NativeEventRef> {
        self.compiled.eval_only_event_map.get(addr).copied()
    }

    fn resolve_apply_event(&self, addr: &AbsoluteAddr) -> Option<NativeEventRef> {
        self.compiled.apply_event_map.get(addr).copied()
    }

    fn set<T: Copy>(&mut self, signal: SignalSlot, val: T) {
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        self.store_scalar(signal, val);
    }

    #[inline]
    fn set_scheduler_slot<T: Copy>(&mut self, signal: SignalSlot, val: T) {
        if Self::exact_scalar::<T>(signal)
            && !(self.compiled.options.four_state && signal.is_4state)
        {
            // SAFETY: the slot is a scalar of exactly `T`'s bytes inside the
            // state image, without a mask plane to clear.
            unsafe {
                (self.memory.as_mut_ptr() as *mut u8)
                    .add(signal.offset)
                    .cast::<T>()
                    .write_unaligned(val);
            }
        } else {
            self.store_scalar(signal, val);
        }
    }

    fn set_wide(&mut self, signal: SignalSlot, val: BigUint) {
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let clear_mask = self.compiled.options.four_state && signal.is_4state;
        self.write_signal_plane(signal, false, &val);
        if clear_mask {
            self.write_signal_plane(signal, true, &BigUint::from(0u8));
        }
    }

    fn set_four_state(&mut self, signal: SignalSlot, val: BigUint, mask: BigUint) {
        if mask.bits() != 0
            && let Some(addr) = self.speculative.known_2s_at_offset(signal.offset)
        {
            self.deopt_on_external_x(&addr);
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let write_mask = self.compiled.options.four_state && signal.is_4state;
        self.write_signal_plane(signal, false, &val);
        if write_mask {
            self.write_signal_plane(signal, true, &mask);
        }
    }

    fn get(&self, signal: SignalSlot) -> BigUint {
        self.read_signal_plane(signal, false)
    }

    #[inline]
    fn get_scheduler_slot<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        if Self::exact_scalar::<T>(signal) {
            // SAFETY: the slot is a scalar of exactly `T`'s bytes inside the
            // state image.
            unsafe {
                (self.memory.as_ptr() as *const u8)
                    .add(signal.offset)
                    .cast::<T>()
                    .read_unaligned()
            }
        } else {
            self.get_as(signal)
        }
    }

    fn get_as<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        let bs = get_byte_size(signal.width);
        let provided_size = std::mem::size_of::<T>();
        if signal.array_layout.is_some() {
            let mut val = T::default();
            let value = self.read_signal_plane(signal, false).to_bytes_le();
            let val_bytes = unsafe {
                std::slice::from_raw_parts_mut(&mut val as *mut T as *mut u8, provided_size)
            };
            let copy_len = value.len().min(val_bytes.len());
            val_bytes[..copy_len].copy_from_slice(&value[..copy_len]);
            return val;
        }
        let ptr = unsafe { (self.memory.as_ptr() as *const u8).add(signal.offset) };
        if provided_size <= bs {
            return unsafe { std::ptr::read_unaligned(ptr as *const T) };
        }

        let bytes = self.mem_bytes();
        let mut val = T::default();
        let val_bytes =
            unsafe { std::slice::from_raw_parts_mut(&mut val as *mut T as *mut u8, provided_size) };
        let copy_len = val_bytes.len().min(bs);
        val_bytes[..copy_len].copy_from_slice(&bytes[signal.offset..signal.offset + copy_len]);
        val
    }

    fn get_four_state(&self, signal: SignalSlot) -> (BigUint, BigUint) {
        let val = self.read_signal_plane(signal, false);
        let mask = if self.compiled.options.four_state && signal.is_4state {
            self.read_signal_plane(signal, true)
        } else {
            BigUint::from(0u32)
        };
        (val, mask)
    }

    fn memory_as_ptr(&self) -> (*const u8, usize) {
        (self.mem_ptr(), self.memory.len_words() * 8)
    }

    fn memory_as_mut_ptr(&mut self) -> (*mut u8, usize) {
        if self.speculative.deopt_on_raw_memory_write() {
            self.install_extern_functions();
        }
        let view = (
            self.memory.expose_mut_ptr().cast(),
            self.memory.len_words() * 8,
        );
        self.mark_settle_untracked();
        view
    }

    fn memory_owner(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        Some(self.memory.owner())
    }

    fn write_memory(&mut self, offset: usize, bytes: &[u8]) {
        if self.speculative.deopt_on_raw_memory_write() {
            self.install_extern_functions();
        }
        self.memory.write_bytes(offset, bytes);
        let stable = self.compiled.layout.stable_data_range();
        if self.compiled.layout.four_state && offset == stable.start && bytes.len() == stable.len()
        {
            crate::backend::canonicalize_four_state_padding(
                self.memory.as_mut_bytes(),
                &self.compiled.layout,
            );
        }
        self.mark_settle_range(offset, bytes.len());
        if !self.memory.vcd_tracking_enabled() {
            self.mark_settle_untracked();
        }
    }

    fn vcd_tracking_enabled(&self) -> bool {
        self.memory.vcd_tracking_enabled()
    }

    fn runtime_event_buffer_as_ptr(&self) -> (*const u8, usize) {
        (
            self.runtime_event_buffer.as_ptr(),
            self.runtime_event_buffer.byte_size(),
        )
    }

    fn runtime_event_buffer(&self) -> Option<Arc<RuntimeEventBuffer>> {
        Some(Arc::clone(&self.runtime_event_buffer))
    }

    fn runtime_event_sequence(&self) -> Option<u64> {
        Some(
            self.runtime_event_buffer
                .load_atomic_u64(0, std::sync::atomic::Ordering::Acquire),
        )
    }

    fn set_comb_capture_event_enabled(&mut self, active_sites: &[bool]) {
        self.comb_capture_enabled.fill(0);
        for (idx, active) in active_sites.iter().copied().enumerate() {
            if active && idx < self.comb_capture_enabled.len() {
                self.comb_capture_enabled[idx] = 1;
            }
        }
    }

    fn comb_capture_event_enabled(&self) -> Vec<bool> {
        self.comb_capture_enabled
            .iter()
            .take(self.compiled.layout.runtime_event_site_layouts.len())
            .map(|&enabled| enabled != 0)
            .collect()
    }

    fn stable_region_size(&self) -> usize {
        self.compiled.layout.total_size
    }

    fn layout(&self) -> &MemoryLayout {
        &self.compiled.layout
    }

    fn heap(&self) -> &celox_heap::Heap {
        &self.heap
    }

    fn heap_mut(&mut self) -> &mut celox_heap::Heap {
        &mut self.heap
    }

    fn id_to_addr_slice(&self) -> &[AbsoluteAddr] {
        &self.compiled.id_to_addr
    }

    fn id_to_event_slice(&self) -> &[NativeEventRef] {
        &self.compiled.id_to_event
    }

    fn num_events(&self) -> usize {
        self.compiled.id_to_event.len()
    }

    fn clear_triggered_bits(&mut self) {
        let offset = self.compiled.layout.triggered_bits_offset;
        let size = self.compiled.layout.triggered_bits_total_size;
        let bytes = self.mem_bytes_mut();
        bytes[offset..offset + size].fill(0);
    }

    fn mark_triggered_bit(&mut self, id: usize) {
        let offset = self.compiled.layout.triggered_bits_offset;
        let byte_idx = offset + id / 8;
        let bit_idx = id % 8;
        self.mem_bytes_mut()[byte_idx] |= 1 << bit_idx;
    }

    fn get_triggered_bits(&self) -> BitSet {
        let offset = self.compiled.layout.triggered_bits_offset;
        let size = self.compiled.layout.triggered_bits_total_size;
        celox_runtime::backend::triggered_bits_from_bytes(&self.mem_bytes()[offset..offset + size])
    }
}
