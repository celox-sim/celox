//! Wasmtime-based WASM backend for simulation.
//!
//! Compiles SIRT → WASM bytecode via [`wasm_codegen`], then instantiates and
//! executes the generated modules with Wasmtime. Provides the same interface
//! as `JitBackend` so that [`crate::Simulator`] can use either backend.

use num_bigint::BigUint;
use wasmtime::{Engine, Linker, Memory, Module, Store, TypedFunc};

use crate::{
    HashMap, SimulatorOptions,
    backend::{
        MemoryLayout, SimulatorErrorCode, get_byte_size,
        memory_layout::{
            STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET, STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET,
        },
    },
    ir::{AbsoluteAddr, SignalSlot},
};

use super::wasm_codegen;

fn wasm_codegen_error(stage: &'static str, source: wasmtime::Error) -> crate::SimulatorError {
    crate::CodegenError::Wasm { stage, source }.into()
}

/// Opaque handle to a compiled WASM event (clock/async-reset) function.
#[derive(Clone, Copy)]
pub struct WasmEventRef {
    /// Index into the `event_instances` vec in `SharedWasmCode`.
    instance_idx: usize,
    pub addr: AbsoluteAddr,
    pub id: usize,
}

impl std::fmt::Debug for WasmEventRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmEventRef")
            .field("instance_idx", &self.instance_idx)
            .field("addr", &self.addr)
            .field("id", &self.id)
            .finish()
    }
}

impl super::traits::EventHandle for WasmEventRef {
    fn id(&self) -> usize {
        self.id
    }
    fn addr(&self) -> AbsoluteAddr {
        self.addr
    }
}

impl super::traits::SimBackend for WasmBackend {
    type Event = WasmEventRef;

    fn eval_comb(&mut self) -> Result<(), super::SimulatorErrorCode> {
        WasmBackend::eval_comb(self)
    }
    fn eval_apply_ff_at(&mut self, event: WasmEventRef) -> Result<(), super::SimulatorErrorCode> {
        WasmBackend::eval_apply_ff_at(self, &event)
    }
    fn eval_only_ff_at(&mut self, event: WasmEventRef) -> Result<(), super::SimulatorErrorCode> {
        WasmBackend::eval_only_ff_at(self, &event)
    }
    fn apply_ff_at(&mut self, event: WasmEventRef) -> Result<(), super::SimulatorErrorCode> {
        WasmBackend::apply_ff_at(self, &event)
    }
    fn run_process(&mut self, index: usize) -> Result<(), super::SimulatorErrorCode> {
        WasmBackend::run_process(self, index)
    }
    fn resolve_signal(&self, addr: &AbsoluteAddr) -> SignalSlot {
        WasmBackend::resolve_signal(self, addr)
    }
    fn resolve_event(&self, addr: &AbsoluteAddr) -> WasmEventRef {
        WasmBackend::resolve_event(self, addr)
    }
    fn resolve_event_opt(&self, addr: &AbsoluteAddr) -> Option<WasmEventRef> {
        WasmBackend::resolve_event_opt(self, addr)
    }
    fn resolve_eval_only_event(&self, addr: &AbsoluteAddr) -> Option<WasmEventRef> {
        WasmBackend::resolve_eval_only_event(self, addr)
    }
    fn resolve_apply_event(&self, addr: &AbsoluteAddr) -> Option<WasmEventRef> {
        WasmBackend::resolve_apply_event(self, addr)
    }
    fn set<T: Copy>(&mut self, signal: SignalSlot, value: T) {
        WasmBackend::set(self, signal, value)
    }
    fn set_wide(&mut self, signal: SignalSlot, value: BigUint) {
        WasmBackend::set_wide(self, signal, value)
    }
    fn set_four_state(&mut self, signal: SignalSlot, value: BigUint, mask: BigUint) {
        WasmBackend::set_four_state(self, signal, value, mask)
    }
    fn get(&self, signal: SignalSlot) -> BigUint {
        WasmBackend::get(self, signal)
    }
    fn get_as<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        WasmBackend::get_as(self, signal)
    }
    fn get_four_state(&self, signal: SignalSlot) -> (BigUint, BigUint) {
        WasmBackend::get_four_state(self, signal)
    }
    fn memory_as_ptr(&self) -> (*const u8, usize) {
        WasmBackend::memory_as_ptr(self)
    }
    fn memory_as_mut_ptr(&mut self) -> (*mut u8, usize) {
        WasmBackend::memory_as_mut_ptr(self)
    }
    fn write_memory(&mut self, offset: usize, bytes: &[u8]) {
        self.memory.data_mut(&mut self.store)[offset..offset + bytes.len()].copy_from_slice(bytes);
        self.mark_settle_range(offset, bytes.len());
        if self.raw_view_exposed {
            self.mark_settle_untracked();
        }
    }
    fn vcd_tracking_enabled(&self) -> bool {
        !self.raw_view_exposed
    }
    fn runtime_event_buffer_as_ptr(&self) -> (*const u8, usize) {
        WasmBackend::runtime_event_buffer_as_ptr(self)
    }
    fn set_comb_capture_event_enabled(&mut self, active_sites: &[bool]) {
        WasmBackend::set_comb_capture_event_enabled(self, active_sites)
    }
    fn comb_capture_event_enabled(&self) -> Vec<bool> {
        WasmBackend::comb_capture_event_enabled(self)
    }
    fn stable_region_size(&self) -> usize {
        WasmBackend::stable_region_size(self)
    }
    fn layout(&self) -> &super::MemoryLayout {
        WasmBackend::layout(self)
    }

    fn heap(&self) -> &celox_heap::Heap {
        self.store.data()
    }

    fn heap_mut(&mut self) -> &mut celox_heap::Heap {
        self.store.data_mut()
    }
    fn id_to_addr_slice(&self) -> &[AbsoluteAddr] {
        WasmBackend::id_to_addr_slice(self)
    }
    fn id_to_event_slice(&self) -> &[WasmEventRef] {
        WasmBackend::id_to_event_slice(self)
    }
    fn num_events(&self) -> usize {
        WasmBackend::num_events(self)
    }
    fn clear_triggered_bits(&mut self) {
        WasmBackend::clear_triggered_bits(self)
    }
    fn mark_triggered_bit(&mut self, id: usize) {
        WasmBackend::mark_triggered_bit(self, id)
    }
    fn get_triggered_bits(&self) -> bit_set::BitSet {
        WasmBackend::get_triggered_bits(self)
    }
}

/// The runtime WASM backend.
pub struct WasmBackend {
    store: Store<celox_heap::Heap>,
    memory: Memory,
    raw_view_exposed: bool,
    comb_func: TypedFunc<(), i64>,
    event_funcs: HashMap<AbsoluteAddr, Vec<TypedFunc<(), i64>>>,
    eval_only_funcs: HashMap<AbsoluteAddr, Vec<TypedFunc<(), i64>>>,
    apply_funcs: HashMap<AbsoluteAddr, Vec<TypedFunc<(), i64>>>,
    /// One function per process kernel.
    process_funcs: Vec<TypedFunc<(), i64>>,
    event_map: HashMap<AbsoluteAddr, WasmEventRef>,
    eval_only_event_map: HashMap<AbsoluteAddr, WasmEventRef>,
    apply_event_map: HashMap<AbsoluteAddr, WasmEventRef>,
    id_to_addr: Vec<AbsoluteAddr>,
    id_to_event: Vec<WasmEventRef>,
    layout: MemoryLayout,
    options: SimulatorOptions,
}

impl WasmBackend {
    pub fn new(
        laid_out: &crate::ir::LaidOutProgram,
        options: &SimulatorOptions,
    ) -> Result<Self, crate::SimulatorError> {
        laid_out.reject_unsupported_callee_stores("wasm", false)?;
        let engine = Engine::default();
        let sir = laid_out;
        let layout = laid_out.layout().clone();

        // Compile eval_comb
        let comb_wasm = wasm_codegen::compile_units_calling(
            &sir.sir.updates.observe,
            &sir.sir.functions,
            &layout,
            options.four_state,
            options.emit_triggers,
        );
        let comb_module = Module::new(&engine, &comb_wasm.bytes)
            .map_err(|source| wasm_codegen_error("eval_comb compilation", source))?;

        // Compile event functions
        let mut event_modules = Vec::new();
        let mut eval_only_modules = Vec::new();
        let mut apply_modules = Vec::new();
        let mut event_map = HashMap::default();
        let mut eval_only_event_map = HashMap::default();
        let mut apply_event_map = HashMap::default();
        let (mut addr_to_id, mut id_to_addr) = super::event_ids(sir);
        let mut next_id = id_to_addr.len();

        let compile_ffs = |entry: celox_sir::UpdateEntry,
                           modules: &mut Vec<(AbsoluteAddr, Module)>,
                           emap: &mut HashMap<AbsoluteAddr, WasmEventRef>,
                           addr_to_id: &mut HashMap<AbsoluteAddr, usize>,
                           next_id: &mut usize,
                           id_to_addr: &mut Vec<AbsoluteAddr>|
         -> Result<(), crate::SimulatorError> {
            for (clock, units) in sir.sir.updates.groups(entry) {
                let canonical = sir.design.events.canonical(*clock);
                let id = *addr_to_id.entry(canonical).or_insert_with(|| {
                    let id = *next_id;
                    *next_id += 1;
                    id_to_addr.push(canonical);
                    id
                });

                let wasm = wasm_codegen::compile_units_calling(
                    units,
                    &sir.sir.functions,
                    &layout,
                    options.four_state,
                    options.emit_triggers,
                );
                let module = Module::new(&engine, &wasm.bytes)
                    .map_err(|source| wasm_codegen_error("FF compilation", source))?;
                let idx = modules.len();
                modules.push((canonical, module));
                emap.insert(
                    canonical,
                    WasmEventRef {
                        instance_idx: idx,
                        addr: canonical,
                        id,
                    },
                );
            }
            Ok(())
        };

        compile_ffs(
            celox_sir::UpdateEntry::Transition,
            &mut event_modules,
            &mut event_map,
            &mut addr_to_id,
            &mut next_id,
            &mut id_to_addr,
        )?;
        compile_ffs(
            celox_sir::UpdateEntry::Sample,
            &mut eval_only_modules,
            &mut eval_only_event_map,
            &mut addr_to_id,
            &mut next_id,
            &mut id_to_addr,
        )?;
        compile_ffs(
            celox_sir::UpdateEntry::Publish,
            &mut apply_modules,
            &mut apply_event_map,
            &mut addr_to_id,
            &mut next_id,
            &mut id_to_addr,
        )?;

        // Insert clock domain aliases
        for (alias, canonical) in &sir.design.events.aliases {
            if let Some(ev) = event_map.get(canonical).cloned() {
                event_map.insert(*alias, ev);
            }
            if let Some(ev) = eval_only_event_map.get(canonical).cloned() {
                eval_only_event_map.insert(*alias, ev);
            }
            if let Some(ev) = apply_event_map.get(canonical).cloned() {
                apply_event_map.insert(*alias, ev);
            }
        }

        // Pre-compute 4-state init regions
        let mut four_state_inits = Vec::new();
        if options.four_state {
            for (addr, &offset) in &layout.offsets {
                let is_4state = sir
                    .design
                    .state_objects
                    .get(addr)
                    .map(|metadata| metadata.is_4state)
                    .unwrap_or(false);
                if is_4state {
                    four_state_inits.push((offset, layout.plane_size(addr)));
                }
            }
            for (addr, &rel_offset) in &layout.working_offsets {
                let offset = layout.working_base_offset + rel_offset;
                let is_4state = sir
                    .design
                    .state_objects
                    .get(addr)
                    .map(|metadata| metadata.is_4state)
                    .unwrap_or(false);
                if is_4state {
                    four_state_inits.push((offset, layout.plane_size(addr)));
                }
            }
        }

        // Create store and shared memory
        let mut store = Store::new(&engine, celox_heap::Heap::new());
        let runtime_event_base = layout.merged_total_size;
        let comb_capture_enabled_base = runtime_event_base + layout.runtime_event_buffer_size;
        let comb_capture_enabled_size = layout.runtime_event_site_layouts.len().max(1);
        let wasm_state_size = comb_capture_enabled_base + comb_capture_enabled_size;
        let mem_pages = wasm_state_size.div_ceil(65536) as u64;
        let mem_pages = mem_pages.max(1);
        let memory = Memory::new(
            &mut store,
            wasmtime::MemoryType::new(mem_pages as u32, None)
                .map_err(|source| wasm_codegen_error("memory creation", source))?,
        )
        .map_err(|source| wasm_codegen_error("memory creation", source))?;

        // Initialize 4-state regions to X
        {
            let mem_data = memory.data_mut(&mut store);
            mem_data[STATE_HEADER_RUNTIME_EVENT_ADDR_OFFSET..][..8]
                .copy_from_slice(&(runtime_event_base as u64).to_le_bytes());
            mem_data[STATE_HEADER_COMB_CAPTURE_ENABLED_ADDR_OFFSET..][..8]
                .copy_from_slice(&(comb_capture_enabled_base as u64).to_le_bytes());
            for &(offset, allocated_size) in &four_state_inits {
                // value bytes = 0xFF, mask bytes = 0xFF
                for i in 0..allocated_size {
                    if offset + i < mem_data.len() {
                        mem_data[offset + i] = 0xFF;
                    }
                    if offset + allocated_size + i < mem_data.len() {
                        mem_data[offset + allocated_size + i] = 0xFF;
                    }
                }
            }
        }

        let extern_functions = options
            .dpi
            .resolve(&sir.runtime().runtime_schema.extern_functions)?;

        // Helper: instantiate a WASM module with the shared memory and the
        // extern functions it imports.
        fn instantiate_module(
            engine: &Engine,
            store: &mut Store<celox_heap::Heap>,
            module: &Module,
            memory: &Memory,
            extern_functions: &crate::dpi::ExternFunctionTable,
        ) -> Result<TypedFunc<(), i64>, crate::SimulatorError> {
            let mut linker = Linker::new(engine);
            linker
                .define(&mut *store, "env", "memory", *memory)
                .map_err(|source| wasm_codegen_error("linking", source))?;
            for import in module.imports() {
                let Some(func) = import
                    .name()
                    .strip_prefix("celox_extern_")
                    .and_then(|index| index.parse::<u32>().ok())
                else {
                    continue;
                };
                let Some(ty) = import.ty().func().cloned() else {
                    continue;
                };
                let extern_functions = extern_functions.clone();
                linker
                    .func_new(
                        "env",
                        import.name(),
                        ty,
                        move |mut caller, params, results| {
                            // The SIR verifier bounds the argument count.
                            let mut args = [0; celox_sir::MAX_EXTERN_CALL_ARGUMENTS];
                            let args = &mut args[..params.len()];
                            for (arg, param) in args.iter_mut().zip(params) {
                                *arg = param.unwrap_i64() as u64;
                            }
                            // SAFETY: the module calls each import with the
                            // argument count of the DPI-C import it links to.
                            let result = if func == u32::MAX {
                                celox_sir::float::evaluate(args[0], args[1], args[2])
                            } else if celox_sir::extern_abi::is_heap_helper(func) {
                                caller.data_mut().call(args[0], args[1], args[2], args[3])
                            } else {
                                unsafe { extern_functions.call(func, args) }
                            };
                            results[0] = wasmtime::Val::I64(result as i64);
                            Ok(())
                        },
                    )
                    .map_err(|source| wasm_codegen_error("linking", source))?;
            }
            let instance = linker
                .instantiate(&mut *store, module)
                .map_err(|source| wasm_codegen_error("instantiation", source))?;
            let func = instance
                .get_typed_func::<(), i64>(&mut *store, "run")
                .map_err(|source| wasm_codegen_error("entry-point lookup", source))?;
            Ok(func)
        }

        let comb_func = instantiate_module(
            &engine,
            &mut store,
            &comb_module,
            &memory,
            &extern_functions,
        )?;

        let mut event_funcs: HashMap<AbsoluteAddr, Vec<TypedFunc<(), i64>>> = HashMap::default();
        for (addr, module) in &event_modules {
            let func = instantiate_module(&engine, &mut store, module, &memory, &extern_functions)?;
            event_funcs.entry(*addr).or_default().push(func);
        }
        let mut eval_only_funcs: HashMap<AbsoluteAddr, Vec<TypedFunc<(), i64>>> =
            HashMap::default();
        for (addr, module) in &eval_only_modules {
            let func = instantiate_module(&engine, &mut store, module, &memory, &extern_functions)?;
            eval_only_funcs.entry(*addr).or_default().push(func);
        }
        let mut apply_funcs: HashMap<AbsoluteAddr, Vec<TypedFunc<(), i64>>> = HashMap::default();
        for (addr, module) in &apply_modules {
            let func = instantiate_module(&engine, &mut store, module, &memory, &extern_functions)?;
            apply_funcs.entry(*addr).or_default().push(func);
        }

        let process_funcs = sir
            .sir
            .processes
            .iter()
            .map(|unit| {
                let wasm = wasm_codegen::compile_units_calling(
                    std::slice::from_ref(unit),
                    &sir.sir.functions,
                    &layout,
                    options.four_state,
                    false,
                );
                let module = Module::new(&engine, &wasm.bytes)
                    .map_err(|source| wasm_codegen_error("process compilation", source))?;
                instantiate_module(&engine, &mut store, &module, &memory, &extern_functions)
            })
            .collect::<Result<Vec<_>, _>>()?;

        let id_to_event: Vec<WasmEventRef> =
            id_to_addr.iter().map(|addr| event_map[addr]).collect();

        Ok(Self {
            store,
            memory,
            raw_view_exposed: false,
            comb_func,
            event_funcs,
            eval_only_funcs,
            apply_funcs,
            process_funcs,
            event_map,
            eval_only_event_map,
            apply_event_map,
            id_to_addr,
            id_to_event,
            layout,
            options: options.clone(),
        })
    }

    fn run_func(&mut self, func: &TypedFunc<(), i64>) -> Result<(), SimulatorErrorCode> {
        let res = func.call(&mut self.store, ()).unwrap_or(2);
        match res {
            0 => Ok(()),
            1 => Err(SimulatorErrorCode::DetectedTrueLoopCode(1)),
            code if code >= 2000 => Err(SimulatorErrorCode::DetectedTrueLoopCode(code)),
            code if celox_runtime::comb_fatal_site(code).is_some() => {
                Err(SimulatorErrorCode::DetectedTrueLoopCode(code))
            }
            _ => Err(SimulatorErrorCode::InternalError),
        }
    }

    pub fn eval_comb(&mut self) -> Result<(), SimulatorErrorCode> {
        let func = self.comb_func.clone();
        self.run_func(&func)
    }

    pub fn eval_apply_ff_at(&mut self, event: &WasmEventRef) -> Result<(), SimulatorErrorCode> {
        if let Some(funcs) = self.event_funcs.get(&event.addr).cloned() {
            for func in funcs {
                self.run_func(&func)?;
            }
        }
        Ok(())
    }

    pub fn eval_only_ff_at(&mut self, event: &WasmEventRef) -> Result<(), SimulatorErrorCode> {
        if let Some(funcs) = self.eval_only_funcs.get(&event.addr).cloned() {
            for func in funcs {
                self.run_func(&func)?;
            }
        }
        Ok(())
    }

    pub fn apply_ff_at(&mut self, event: &WasmEventRef) -> Result<(), SimulatorErrorCode> {
        if let Some(funcs) = self.apply_funcs.get(&event.addr).cloned() {
            for func in funcs {
                self.run_func(&func)?;
            }
        }
        Ok(())
    }

    pub fn run_process(&mut self, index: usize) -> Result<(), SimulatorErrorCode> {
        let func = self
            .process_funcs
            .get(index)
            .cloned()
            .ok_or(SimulatorErrorCode::InternalError)?;
        self.run_func(&func)
    }

    pub fn resolve_signal(&self, addr: &AbsoluteAddr) -> SignalSlot {
        let offset = self.layout.offsets[addr];
        let width = self.layout.widths[addr];
        let is_4state = self.layout.is_4states[addr];
        SignalSlot {
            offset,
            width,
            is_4state,
            array_layout: self.layout.unpacked_arrays.get(addr).map(|array| {
                celox_runtime::SignalArrayLayout {
                    element_width: array.element_width,
                    element_count: array.element_count,
                    element_stride: array.element_stride,
                    plane_size: array.plane_size,
                }
            }),
        }
    }

    pub fn resolve_event(&self, addr: &AbsoluteAddr) -> WasmEventRef {
        self.event_map[addr]
    }

    pub fn resolve_event_opt(&self, addr: &AbsoluteAddr) -> Option<WasmEventRef> {
        self.event_map.get(addr).cloned()
    }

    pub fn resolve_eval_only_event(&self, addr: &AbsoluteAddr) -> Option<WasmEventRef> {
        self.eval_only_event_map.get(addr).cloned()
    }

    pub fn resolve_apply_event(&self, addr: &AbsoluteAddr) -> Option<WasmEventRef> {
        self.apply_event_map.get(addr).cloned()
    }

    pub fn set<T: Copy>(&mut self, signal: SignalSlot, value: T) {
        if signal.array_layout.is_some() {
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    (&value as *const T).cast::<u8>(),
                    std::mem::size_of::<T>(),
                )
            };
            self.set_wide(signal, BigUint::from_bytes_le(bytes));
            return;
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let allocated_size = get_byte_size(signal.width);
        let provided_size = std::mem::size_of::<T>();
        let copy_size = provided_size.min(allocated_size);

        let mem = self.memory.data_mut(&mut self.store);
        // Zero the allocated region
        for i in 0..allocated_size {
            mem[signal.offset + i] = 0;
        }
        // Write value
        let bytes =
            unsafe { std::slice::from_raw_parts(&value as *const T as *const u8, copy_size) };
        mem[signal.offset..signal.offset + copy_size].copy_from_slice(bytes);

        if !signal.width.is_multiple_of(8) && allocated_size != 0 {
            mem[signal.offset + allocated_size - 1] &= (1u8 << (signal.width % 8)) - 1;
        }

        // Clear 4-state mask
        if self.options.four_state && signal.is_4state {
            for i in 0..allocated_size {
                mem[signal.offset + allocated_size + i] = 0;
            }
        }
    }

    pub fn set_wide(&mut self, signal: SignalSlot, value: BigUint) {
        if let Some(array) = signal.array_layout {
            celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
            let mem = self.memory.data_mut(&mut self.store);
            let end = signal.offset + array.element_extent();
            array.scatter(&mut mem[signal.offset..end], &value);
            if self.options.four_state && signal.is_4state {
                array.scatter(
                    &mut mem[signal.offset + array.plane_size..end + array.plane_size],
                    &BigUint::from(0u8),
                );
            }
            return;
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let allocated_size = get_byte_size(signal.width);
        let mut bytes = value.to_bytes_le();
        bytes.resize(allocated_size, 0u8);

        let mem = self.memory.data_mut(&mut self.store);
        mem[signal.offset..signal.offset + allocated_size]
            .copy_from_slice(&bytes[..allocated_size]);

        if self.options.four_state && signal.is_4state {
            for i in 0..allocated_size {
                mem[signal.offset + allocated_size + i] = 0;
            }
        }
    }

    pub fn set_four_state(&mut self, signal: SignalSlot, value: BigUint, mask: BigUint) {
        if let Some(array) = signal.array_layout {
            celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
            let mem = self.memory.data_mut(&mut self.store);
            let end = signal.offset + array.element_extent();
            array.scatter(&mut mem[signal.offset..end], &value);
            if self.options.four_state && signal.is_4state {
                array.scatter(
                    &mut mem[signal.offset + array.plane_size..end + array.plane_size],
                    &mask,
                );
            }
            return;
        }
        celox_runtime::backend::SimBackend::mark_vcd_signal(self, signal);
        let allocated_size = get_byte_size(signal.width);
        let mut v_bytes = value.to_bytes_le();
        v_bytes.resize(allocated_size, 0u8);

        let mem = self.memory.data_mut(&mut self.store);
        mem[signal.offset..signal.offset + allocated_size]
            .copy_from_slice(&v_bytes[..allocated_size]);

        if self.options.four_state && signal.is_4state {
            let mut m_bytes = mask.to_bytes_le();
            m_bytes.resize(allocated_size, 0u8);
            mem[signal.offset + allocated_size..signal.offset + 2 * allocated_size]
                .copy_from_slice(&m_bytes[..allocated_size]);
        }
    }

    pub fn get(&self, signal: SignalSlot) -> BigUint {
        if let Some(array) = signal.array_layout {
            let mem = self.memory.data(&self.store);
            let end = signal.offset + array.element_extent();
            return array.gather(&mem[signal.offset..end]);
        }
        let byte_size = get_byte_size(signal.width);
        let mem = self.memory.data(&self.store);
        let slice = &mem[signal.offset..signal.offset + byte_size];
        let mut val = BigUint::from_bytes_le(slice);
        let extra_bits = byte_size * 8 - signal.width;
        if extra_bits > 0 {
            let mask = (BigUint::from(1u32) << signal.width) - 1u32;
            val &= mask;
        }
        val
    }

    pub fn get_as<T: Default + Copy>(&self, signal: SignalSlot) -> T {
        if signal.array_layout.is_some() {
            assert!(get_byte_size(signal.width) <= std::mem::size_of::<T>());
            let bytes = self.get(signal).to_bytes_le();
            let mut value = T::default();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    (&mut value as *mut T).cast::<u8>(),
                    bytes.len(),
                );
            }
            return value;
        }
        let byte_size = get_byte_size(signal.width);
        let provided_size = std::mem::size_of::<T>();
        assert!(byte_size <= provided_size);

        let mem = self.memory.data(&self.store);
        let slice = &mem[signal.offset..signal.offset + byte_size];

        let mut val = T::default();
        unsafe {
            let val_ptr = &mut val as *mut T as *mut u8;
            std::ptr::copy_nonoverlapping(slice.as_ptr(), val_ptr, byte_size);
        }
        val
    }

    pub fn get_four_state(&self, signal: SignalSlot) -> (BigUint, BigUint) {
        if let Some(array) = signal.array_layout {
            let mem = self.memory.data(&self.store);
            let end = signal.offset + array.element_extent();
            let value = array.gather(&mem[signal.offset..end]);
            return (
                value,
                if self.options.four_state && signal.is_4state {
                    array.gather(&mem[signal.offset + array.plane_size..end + array.plane_size])
                } else {
                    BigUint::from(0u8)
                },
            );
        }
        let byte_size = get_byte_size(signal.width);
        let mem = self.memory.data(&self.store);
        let v_slice = &mem[signal.offset..signal.offset + byte_size];
        let mut v_val = BigUint::from_bytes_le(v_slice);

        let mut m_val = if self.options.four_state && signal.is_4state {
            let m_slice = &mem[signal.offset + byte_size..signal.offset + 2 * byte_size];
            BigUint::from_bytes_le(m_slice)
        } else {
            BigUint::from(0u32)
        };

        let extra_bits = byte_size * 8 - signal.width;
        if extra_bits > 0 {
            let bitmask = (BigUint::from(1u32) << signal.width) - 1u32;
            v_val &= &bitmask;
            m_val &= &bitmask;
        }

        (v_val, m_val)
    }

    pub fn memory_as_ptr(&self) -> (*const u8, usize) {
        let data = self.memory.data(&self.store);
        (data.as_ptr(), self.layout.merged_total_size)
    }

    pub fn memory_as_mut_ptr(&mut self) -> (*mut u8, usize) {
        self.raw_view_exposed = true;
        celox_runtime::backend::SimBackend::mark_settle_untracked(self);
        let data = self.memory.data_mut(&mut self.store);
        (data.as_mut_ptr(), self.layout.merged_total_size)
    }

    pub fn runtime_event_buffer_as_ptr(&self) -> (*const u8, usize) {
        let data = self.memory.data(&self.store);
        let event_base = self.layout.merged_total_size;
        (
            unsafe { data.as_ptr().add(event_base) },
            self.layout.runtime_event_buffer_size,
        )
    }

    pub fn set_comb_capture_event_enabled(&mut self, active_sites: &[bool]) {
        let enabled_base = self.layout.merged_total_size + self.layout.runtime_event_buffer_size;
        let enabled_len = self.layout.runtime_event_site_layouts.len().max(1);
        let mem = self.memory.data_mut(&mut self.store);
        mem[enabled_base..enabled_base + enabled_len].fill(0);
        for (idx, &active) in active_sites.iter().enumerate().take(enabled_len) {
            if active {
                mem[enabled_base + idx] = 1;
            }
        }
    }

    pub fn comb_capture_event_enabled(&self) -> Vec<bool> {
        let enabled_base = self.layout.merged_total_size + self.layout.runtime_event_buffer_size;
        let enabled_len = self.layout.runtime_event_site_layouts.len();
        let mem = self.memory.data(&self.store);
        mem[enabled_base..enabled_base + enabled_len]
            .iter()
            .map(|&enabled| enabled != 0)
            .collect()
    }

    pub fn stable_region_size(&self) -> usize {
        self.layout.total_size
    }

    pub fn layout(&self) -> &MemoryLayout {
        &self.layout
    }

    pub fn id_to_addr_slice(&self) -> &[AbsoluteAddr] {
        &self.id_to_addr
    }

    pub fn id_to_event_slice(&self) -> &[WasmEventRef] {
        &self.id_to_event
    }

    pub fn num_events(&self) -> usize {
        let mut max_id = 0;
        for ev in self.event_map.values() {
            max_id = max_id.max(ev.id);
        }
        for ev in self.eval_only_event_map.values() {
            max_id = max_id.max(ev.id);
        }
        for ev in self.apply_event_map.values() {
            max_id = max_id.max(ev.id);
        }
        if self.event_map.is_empty()
            && self.eval_only_event_map.is_empty()
            && self.apply_event_map.is_empty()
        {
            0
        } else {
            max_id + 1
        }
    }

    pub fn clear_triggered_bits(&mut self) {
        let offset = self.layout.triggered_bits_offset;
        let size = self.layout.triggered_bits_total_size;
        let mem = self.memory.data_mut(&mut self.store);
        for i in 0..size {
            mem[offset + i] = 0;
        }
    }

    pub fn mark_triggered_bit(&mut self, id: usize) {
        let byte_idx = id / 8;
        let bit_idx = id % 8;
        let offset = self.layout.triggered_bits_offset + byte_idx;
        let mem = self.memory.data_mut(&mut self.store);
        mem[offset] |= 1 << bit_idx;
    }

    pub fn get_triggered_bits(&self) -> bit_set::BitSet {
        let mem = self.memory.data(&self.store);
        let offset = self.layout.triggered_bits_offset;
        let size = self.layout.triggered_bits_total_size;
        celox_runtime::backend::triggered_bits_from_bytes(&mem[offset..offset + size])
    }
}

// Tests: crates/celox/tests/wasm_backend.rs
