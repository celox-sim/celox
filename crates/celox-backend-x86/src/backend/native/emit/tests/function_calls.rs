//! Function units called through `SIRInstruction::Call`, compiled by hand-built
//! SIR as Cranelift's call tests are: a recursive function with a register
//! live across the call, recursion whose activations spill and make extern
//! calls, wide four-state values through a frame, a callee's error, a slot at
//! the very end of the stack, and the guards' traps.

use std::sync::Arc;

use celox_design::{FRAME_REGION, InstanceId, StateObjectId};
use celox_state_layout::{LayoutInput, LayoutSource, MemoryLayoutMode, StateObjectLayout};
use num_bigint::BigUint;

use super::*;
use crate::{
    AbsoluteAddr, BasicBlock, BinaryOp, ExecutionUnit, FrameLayout, FrameSlot, FunctionId,
    FunctionUnit, MemoryLayout, NativeFunctions, RegionedAbsoluteAddr, RegisterId, RegisterType,
    SIRInstruction, SIROffset, SIRTerminator, SIRValue, STABLE_REGION, X86BackendOptions,
};

/// The stack pointer, which call sites move around their calls.
const SP: u32 = 0;
/// Where the caller stores the call's result.
const OUT: u32 = 1;
/// Where the caller stores a register that lives across the call.
const KEEP: u32 = 2;
/// Where the caller stores after the call.
const MARK: u32 = 3;
/// A 100-bit four-state result.
const WIDE: u32 = 4;
/// A 200-bit four-state result, of two output slots.
const PAIR: u32 = 5;
/// The first frame slot address, in `FRAME_REGION`. A frame slot may share
/// its object identity with a state object, so the slots reuse the state's.
const SLOT: u32 = 0;

fn object(id: u32) -> AbsoluteAddr {
    AbsoluteAddr {
        instance_id: InstanceId(0),
        var_id: StateObjectId(id),
    }
}

fn state(id: u32) -> RegionedAbsoluteAddr {
    RegionedAbsoluteAddr::from_absolute_addr(STABLE_REGION, object(id))
}

fn slot(id: u32) -> RegionedAbsoluteAddr {
    RegionedAbsoluteAddr::from_absolute_addr(FRAME_REGION, object(SLOT + id))
}

struct Objects;
impl LayoutSource<AbsoluteAddr> for Objects {
    fn layout_input(&self, _: MemoryLayoutMode) -> LayoutInput<AbsoluteAddr> {
        LayoutInput {
            state_objects: [
                (SP, 32, false),
                (OUT, 32, false),
                (KEEP, 32, false),
                (MARK, 8, false),
                (WIDE, 100, true),
                (PAIR, 200, true),
            ]
            .into_iter()
            .map(|(id, width, is_4state)| StateObjectLayout {
                address: object(id),
                width,
                is_4state,
            })
            .collect(),
            working_addresses: vec![],
            sparse_addresses: vec![],
            unpacked_arrays: crate::HashMap::default(),
            requirements: Default::default(),
            ff_referenced_addresses: crate::HashSet::default(),
            num_events: 0,
            runtime_event_sites: vec![],
            lane_writers: Default::default(),
            access_rank: Default::default(),
            call_stack: Some(crate::STACK_SIZE),
        }
    }
}

fn reg(id: usize) -> RegisterId {
    RegisterId(id)
}

fn bit(width: usize) -> RegisterType {
    RegisterType::Bit {
        width,
        signed: false,
    }
}

fn block(
    id: usize,
    instructions: Vec<SIRInstruction<RegionedAbsoluteAddr>>,
    terminator: SIRTerminator,
) -> (crate::BlockId, BasicBlock<RegionedAbsoluteAddr>) {
    (
        crate::BlockId(id),
        BasicBlock {
            id: crate::BlockId(id),
            params: vec![],
            instructions,
            terminator,
        },
    )
}

fn store(
    addr: RegionedAbsoluteAddr,
    bits: usize,
    src: usize,
) -> SIRInstruction<RegionedAbsoluteAddr> {
    SIRInstruction::Store(addr, SIROffset::Static(0), bits, reg(src), vec![], vec![])
}

fn load(
    dst: usize,
    addr: RegionedAbsoluteAddr,
    bits: usize,
) -> SIRInstruction<RegionedAbsoluteAddr> {
    SIRInstruction::Load(reg(dst), addr, SIROffset::Static(0), bits)
}

fn imm(dst: usize, value: u64) -> SIRInstruction<RegionedAbsoluteAddr> {
    SIRInstruction::Imm(reg(dst), SIRValue::new(value))
}

fn binary(
    dst: usize,
    lhs: usize,
    op: BinaryOp,
    rhs: usize,
) -> SIRInstruction<RegionedAbsoluteAddr> {
    SIRInstruction::Binary(reg(dst), reg(lhs), op, reg(rhs))
}

fn call(
    frame: usize,
    args: Vec<(usize, RegisterId)>,
    outputs: Vec<usize>,
    dst: usize,
) -> SIRInstruction<RegionedAbsoluteAddr> {
    SIRInstruction::Call {
        function: FunctionId(0),
        frame: reg(frame),
        args,
        outputs,
        dst: Some(reg(dst)),
        effects: Arc::default(),
    }
}

/// A frame of `count` 32-bit two-state slots.
fn words(count: u32) -> FrameLayout<RegionedAbsoluteAddr> {
    FrameLayout {
        size: count as usize * 4,
        slots: (0..count)
            .map(|index| FrameSlot {
                addr: slot(index),
                offset: index as usize * 4,
                width: 32,
                four_state: false,
                handle: false,
                element_width: None,
            })
            .collect(),
    }
}

/// `fact(n)`: its frame holds `n` and the result, 32 bits each, and it calls
/// itself in a frame at the stack pointer, as an out-of-line call site does.
/// `n` keeps its value across the call. With `fail`, `fact(1)` raises error
/// 7 instead of returning.
fn factorial(fail: bool) -> FunctionUnit<RegionedAbsoluteAddr> {
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [
            block(
                0,
                vec![
                    load(0, slot(0), 32),
                    imm(1, 2),
                    binary(2, 0, BinaryOp::LtU, 1),
                ],
                SIRTerminator::Branch {
                    cond: reg(2),
                    true_block: (crate::BlockId(1), vec![]),
                    false_block: (crate::BlockId(2), vec![]),
                },
            ),
            block(
                1,
                vec![imm(3, 1), store(slot(1), 32, 3)],
                if fail {
                    SIRTerminator::Error(7)
                } else {
                    SIRTerminator::Return
                },
            ),
            block(
                2,
                vec![
                    load(4, state(SP), 32),
                    imm(5, 8),
                    binary(6, 4, BinaryOp::Add, 5),
                    store(state(SP), 32, 6),
                    imm(7, 1),
                    binary(8, 0, BinaryOp::Sub, 7),
                    call(4, vec![(0, reg(8))], vec![1], 9),
                    store(state(SP), 32, 4),
                    binary(10, 0, BinaryOp::Mul, 9),
                    store(slot(1), 32, 10),
                ],
                SIRTerminator::Return,
            ),
        ]
        .into_iter()
        .collect(),
        register_map: (0..=10)
            .map(|id| (reg(id), bit(if id == 2 { 1 } else { 32 })))
            .collect(),
    };
    unit.verify();
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: words(2),
    }
}

/// A unit that calls `fact(6)` in a frame at the stack pointer, stores the
/// result to `OUT`, a register defined before the call to `KEEP`, and then
/// sets `MARK`.
fn caller() -> ExecutionUnit<RegionedAbsoluteAddr> {
    caller_of(6)
}

fn caller_of(argument: u64) -> ExecutionUnit<RegionedAbsoluteAddr> {
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![
                imm(5, 0x1234),
                load(0, state(SP), 32),
                imm(1, 8),
                binary(2, 0, BinaryOp::Add, 1),
                store(state(SP), 32, 2),
                imm(3, argument),
                call(0, vec![(0, reg(3))], vec![1], 4),
                store(state(SP), 32, 0),
                store(state(OUT), 32, 4),
                store(state(KEEP), 32, 5),
                imm(6, 1),
                store(state(MARK), 8, 6),
            ],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(0, 32), (1, 32), (2, 32), (3, 32), (4, 32), (5, 32), (6, 8)]
            .into_iter()
            .map(|(id, width)| (reg(id), bit(width)))
            .collect(),
    };
    unit.verify();
    unit
}

/// `id(x)`: copies its 100-bit four-state slot 0 to slot 1.
fn identity() -> FunctionUnit<RegionedAbsoluteAddr> {
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![load(0, slot(0), 100), store(slot(1), 100, 0)],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(reg(0), RegisterType::Logic { width: 100 })]
            .into_iter()
            .collect(),
    };
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: FrameLayout {
            // The second slot starts within a byte of the first's mask plane.
            size: 52,
            slots: (0..2)
                .map(|index| FrameSlot {
                    addr: slot(index),
                    offset: index as usize * 26,
                    width: 100,
                    four_state: true,
                    handle: false,
                    element_width: None,
                })
                .collect(),
        },
    }
}

/// A unit that passes `value` to `id` and stores the result to `WIDE`, and
/// the concatenation of `id`'s slots 1 and 0 to `PAIR`.
fn wide_caller(value: &SIRValue) -> ExecutionUnit<RegionedAbsoluteAddr> {
    let logic = |width| RegisterType::Logic { width };
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![
                imm(0, 16),
                SIRInstruction::Imm(reg(1), value.clone()),
                call(0, vec![(0, reg(1))], vec![1], 2),
                store(state(WIDE), 100, 2),
                call(0, vec![(0, reg(1))], vec![1, 0], 3),
                store(state(PAIR), 200, 3),
            ],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [
            (reg(0), bit(32)),
            (reg(1), logic(100)),
            (reg(2), logic(100)),
            (reg(3), logic(200)),
        ]
        .into_iter()
        .collect(),
    };
    unit.verify();
    unit
}

fn wide_value() -> SIRValue {
    SIRValue::new_four_state(
        (BigUint::from(1u8) << 99u32) | (BigUint::from(0xabcdu32) << 40u32) | BigUint::from(5u8),
        (BigUint::from(1u8) << 70u32) | BigUint::from(4u8),
    )
}

fn layout(four_state: bool) -> MemoryLayout {
    MemoryLayout::build(&Objects, four_state, MemoryLayoutMode::Packed)
}

/// The code of a program's function units and one calling unit, with the
/// extern address table its calls use: `externs` first, then the functions.
struct Program {
    _code: Vec<JitCode>,
    table: Vec<usize>,
    entry: unsafe extern "sysv64" fn(*mut u8) -> i64,
    state_size: usize,
}

/// `layout` with the objects of the slots of `frame` placed, as a function
/// unit is compiled with.
fn placed(layout: &MemoryLayout, frame: &FrameLayout<RegionedAbsoluteAddr>) -> MemoryLayout {
    let mut layout = layout.clone();
    crate::native::emit::place_frame_slots(&mut layout, frame).unwrap();
    layout
}

fn compile(
    functions: &[FunctionUnit<RegionedAbsoluteAddr>],
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &MemoryLayout,
    externs: &[usize],
) -> Program {
    compile_for(functions, unit, layout, externs, None)
}

/// [`compile`] for a host with `target_features`, or this host's.
fn compile_for(
    functions: &[FunctionUnit<RegionedAbsoluteAddr>],
    unit: &ExecutionUnit<RegionedAbsoluteAddr>,
    layout: &MemoryLayout,
    externs: &[usize],
    target_features: Option<X86Features>,
) -> Program {
    let four_state = layout.four_state;
    let native = Arc::new(NativeFunctions {
        frames: functions
            .iter()
            .map(|function| function.frame.clone())
            .collect(),
        first_slot: externs.len() as u32,
    });
    let options = |function| X86BackendOptions {
        functions: Some(native.clone()),
        function,
        target_features,
        ..Default::default()
    };
    let mut code = Vec::new();
    let mut table = externs.to_vec();
    let mut state_size = 0;
    for (index, function) in functions.iter().enumerate() {
        let emitted = emit_prepared_eu(
            &function.unit,
            &placed(layout, &function.frame),
            four_state,
            "function",
            &options(Some(FunctionId(index as u32))),
            None,
            || false,
        )
        .unwrap();
        state_size = state_size.max(emitted.required_state_size as usize);
        let jit = JitCode::new(&emitted.code).unwrap();
        table.push(jit.fn_ptr as usize);
        code.push(jit);
    }
    let emitted = emit_prepared_eu(
        unit,
        layout,
        four_state,
        "caller",
        &options(None),
        None,
        || false,
    )
    .unwrap();
    state_size = state_size.max(emitted.required_state_size as usize);
    let jit = JitCode::new(&emitted.code).unwrap();
    let entry = jit.fn_ptr;
    code.push(jit);
    Program {
        _code: code,
        table,
        entry,
        state_size,
    }
}

impl Program {
    /// Run the calling unit on `memory`, a state image whose header the run
    /// fills in.
    ///
    /// # Safety
    ///
    /// `memory` must hold at least `self.state_size` writable bytes.
    unsafe fn run_on(&self, memory: *mut u8) -> i64 {
        // SAFETY: the header word holds the table's address, which outlives
        // the run, and the caller provides the complete image.
        unsafe {
            memory
                .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
                .cast::<u64>()
                .write_unaligned(self.table.as_ptr() as u64);
            (self.entry)(memory)
        }
    }

    fn run(&self) -> (i64, Vec<u8>) {
        self.run_with(|_| {})
    }

    fn run_with(&self, prepare: impl FnOnce(&mut [u8])) -> (i64, Vec<u8>) {
        let mut words = vec![0u64; self.state_size.div_ceil(8) + 1];
        // SAFETY: the words are the program's complete state image.
        let memory = unsafe {
            std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 8)
        };
        prepare(memory);
        // SAFETY: `memory` holds the program's complete state image.
        let status = unsafe { self.run_on(memory.as_mut_ptr()) };
        (status, memory.to_vec())
    }
}

fn read(memory: &[u8], offset: usize, bytes: usize) -> BigUint {
    BigUint::from_bytes_le(&memory[offset..offset + bytes])
}

fn word(layout: &MemoryLayout, memory: &[u8], id: u32) -> u64 {
    let bytes = layout.plane_size(&object(id));
    read(memory, layout.offsets[&object(id)], bytes)
        .to_u64_digits()
        .first()
        .copied()
        .unwrap_or(0)
}

/// The call depth, which every call restores.
fn depth(layout: &MemoryLayout, memory: &[u8]) -> u64 {
    let offset = layout.call_stack.unwrap().depth_offset;
    u64::from_le_bytes(memory[offset..offset + 8].try_into().unwrap())
}

fn check_factorial(layout: &MemoryLayout, status: i64, memory: &[u8]) {
    assert_eq!(status, 0);
    assert_eq!(word(layout, memory, OUT), 720);
    assert_eq!(word(layout, memory, KEEP), 0x1234);
    assert_eq!(word(layout, memory, SP), 0);
    assert_eq!(word(layout, memory, MARK), 1);
    assert_eq!(depth(layout, memory), 0);
}

#[test]
fn calls_a_recursive_function() {
    for four_state in [false, true] {
        let layout = layout(four_state);
        let program = compile(&[factorial(false)], &caller(), &layout, &[]);
        let (status, memory) = program.run();
        check_factorial(&layout, status, &memory);
    }
}

#[test]
fn a_callee_error_ends_the_caller() {
    for four_state in [false, true] {
        let layout = layout(four_state);
        let program = compile(&[factorial(true)], &caller(), &layout, &[]);
        let (status, memory) = program.run();
        assert_eq!(status, 7);
        // The caller's stores after the call do not happen.
        assert_eq!(word(&layout, &memory, MARK), 0);
        assert_eq!(word(&layout, &memory, OUT), 0);
        assert_eq!(depth(&layout, &memory), 0);
    }
}

#[test]
fn passes_wide_four_state_values_through_a_frame() {
    let value = wide_value();
    for four_state in [false, true] {
        let layout = layout(four_state);
        let program = compile(&[identity()], &wide_caller(&value), &layout, &[]);
        let (status, memory) = program.run();
        assert_eq!(status, 0);
        let mask = if four_state {
            value.mask.clone()
        } else {
            BigUint::default()
        };
        let wide = layout.offsets[&object(WIDE)];
        let plane = layout.plane_size(&object(WIDE));
        assert_eq!(read(&memory, wide, plane), value.payload);
        let pair = layout.offsets[&object(PAIR)];
        let pair_plane = layout.plane_size(&object(PAIR));
        assert_eq!(
            read(&memory, pair, pair_plane),
            &value.payload | (&value.payload << 100u32)
        );
        if four_state {
            assert_eq!(read(&memory, wide + plane, plane), mask);
            assert_eq!(
                read(&memory, pair + pair_plane, pair_plane),
                &mask | (&mask << 100u32)
            );
        }
    }
}

/// How many values `spilling` keeps live across its recursive call.
const LIVE: u64 = 24;

/// `sum(n)`: zero when `n` is zero, else `sum(n - 1)` plus `LIVE` distinct
/// values derived from `n`, all computed before the recursive call and used
/// after it, so that every activation spills them.
fn spilling() -> FunctionUnit<RegionedAbsoluteAddr> {
    // Registers: 0 = n, 1 = zero, 2 = n == 0, 3 = sp, 4 = 8, 5 = sp + 8,
    // 6 = 1, 7 = n - 1, 8 = result of the call, 10.. = the live values and
    // their sums.
    let live = |index: u64| 10 + 2 * index as usize;
    let mut body = vec![
        load(3, state(SP), 32),
        imm(4, 8),
        binary(5, 3, BinaryOp::Add, 4),
        store(state(SP), 32, 5),
        imm(6, 1),
        binary(7, 0, BinaryOp::Sub, 6),
    ];
    for index in 0..LIVE {
        // value = n * (index + 3) + index, from a constant in the register
        // after it.
        body.push(imm(live(index) + 1, index + 3));
        body.push(binary(live(index), 0, BinaryOp::Mul, live(index) + 1));
    }
    body.push(call(3, vec![(0, reg(7))], vec![1], 8));
    body.push(store(state(SP), 32, 3));
    let mut total = 8;
    let mut next = live(LIVE);
    for index in 0..LIVE {
        body.push(binary(next, total, BinaryOp::Add, live(index)));
        body.push(imm(next + 1, index));
        body.push(binary(next + 2, next, BinaryOp::Add, next + 1));
        total = next + 2;
        next += 3;
    }
    body.push(store(slot(1), 32, total));
    let registers = next;
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [
            block(
                0,
                vec![
                    load(0, slot(0), 32),
                    imm(1, 0),
                    binary(2, 0, BinaryOp::Eq, 1),
                ],
                SIRTerminator::Branch {
                    cond: reg(2),
                    true_block: (crate::BlockId(1), vec![]),
                    false_block: (crate::BlockId(2), vec![]),
                },
            ),
            block(1, vec![store(slot(1), 32, 1)], SIRTerminator::Return),
            block(2, body, SIRTerminator::Return),
        ]
        .into_iter()
        .collect(),
        register_map: (0..registers)
            .map(|id| (reg(id), bit(if id == 2 { 1 } else { 32 })))
            .collect(),
    };
    unit.verify();
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: words(2),
    }
}

fn expected_sum(n: u64) -> u64 {
    (1..=n)
        .map(|n| (0..LIVE).map(|index| n * (index + 3) + index).sum::<u64>())
        .sum::<u64>()
        & 0xffff_ffff
}

#[test]
fn recursive_activations_keep_their_own_spills() {
    for four_state in [false, true] {
        let layout = layout(four_state);
        // The function spills, and keeps its arena on the machine stack.
        let mut trace = NativeFunctionTrace::default();
        let options = X86BackendOptions {
            functions: Some(Arc::new(NativeFunctions {
                frames: vec![spilling().frame],
                first_slot: 0,
            })),
            function: Some(FunctionId(0)),
            ..Default::default()
        };
        let emitted = emit_prepared_eu(
            &spilling().unit,
            &placed(&layout, &spilling().frame),
            four_state,
            "function",
            &options,
            Some(&mut trace),
            || false,
        )
        .unwrap();
        assert!(
            trace.spill_frame_size >= 8 * LIVE as u32,
            "{}",
            trace.disassembly
        );
        assert_eq!(
            emitted.required_state_size as usize,
            layout.merged_total_size + layout.triggered_bits_total_size
        );
        let program = compile(&[spilling()], &caller_of(9), &layout, &[]);
        let (status, memory) = program.run();
        assert_eq!(status, 0);
        assert_eq!(word(&layout, &memory, OUT), expected_sum(9));
        assert_eq!(word(&layout, &memory, KEEP), 0x1234);
        assert_eq!(word(&layout, &memory, SP), 0);
        assert_eq!(depth(&layout, &memory), 0);
    }
}

/// Returns `x * 3 + 1` after overwriting every register a System V callee
/// may change.
extern "C" fn trashing_triple(x: u64) -> u64 {
    // SAFETY: the block writes only registers declared as clobbered.
    unsafe {
        std::arch::asm!(
            "mov rcx, -1", "mov rdx, -1", "mov rsi, -1", "mov rdi, -1",
            "mov r8, -1", "mov r9, -1", "mov r10, -1", "mov r11, -1",
            "pcmpeqd xmm0, xmm0", "pcmpeqd xmm1, xmm1", "pcmpeqd xmm2, xmm2",
            "pcmpeqd xmm3, xmm3", "pcmpeqd xmm4, xmm4", "pcmpeqd xmm5, xmm5",
            "pcmpeqd xmm6, xmm6", "pcmpeqd xmm7, xmm7", "pcmpeqd xmm8, xmm8",
            "pcmpeqd xmm9, xmm9", "pcmpeqd xmm10, xmm10", "pcmpeqd xmm11, xmm11",
            "pcmpeqd xmm12, xmm12", "pcmpeqd xmm13, xmm13", "pcmpeqd xmm14, xmm14",
            "pcmpeqd xmm15, xmm15",
            out("rcx") _, out("rdx") _, out("rsi") _, out("rdi") _,
            out("r8") _, out("r9") _, out("r10") _, out("r11") _,
            out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _,
            out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _,
            out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _,
            out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
        );
    }
    x.wrapping_mul(3).wrapping_add(1)
}

/// `ext(n)`: zero when `n` is zero, else `ext(n - 1) + triple(n) + n`, with
/// extern function 0 as `triple`, called after the recursive call so that
/// each activation's extern call uses its own argument area while its
/// callers' are live.
fn extern_calling() -> FunctionUnit<RegionedAbsoluteAddr> {
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [
            block(
                0,
                vec![
                    load(0, slot(0), 32),
                    imm(1, 0),
                    binary(2, 0, BinaryOp::Eq, 1),
                ],
                SIRTerminator::Branch {
                    cond: reg(2),
                    true_block: (crate::BlockId(1), vec![]),
                    false_block: (crate::BlockId(2), vec![]),
                },
            ),
            block(1, vec![store(slot(1), 32, 1)], SIRTerminator::Return),
            block(
                2,
                vec![
                    load(3, state(SP), 32),
                    imm(4, 8),
                    binary(5, 3, BinaryOp::Add, 4),
                    store(state(SP), 32, 5),
                    imm(6, 1),
                    binary(7, 0, BinaryOp::Sub, 6),
                    call(3, vec![(0, reg(7))], vec![1], 8),
                    store(state(SP), 32, 3),
                    SIRInstruction::ExternCall {
                        dst: Some(reg(9)),
                        func: 0,
                        args: vec![reg(0)],
                    },
                    binary(10, 8, BinaryOp::Add, 9),
                    binary(11, 10, BinaryOp::Add, 0),
                    store(slot(1), 32, 11),
                ],
                SIRTerminator::Return,
            ),
        ]
        .into_iter()
        .collect(),
        register_map: (0..=11)
            .map(|id| (reg(id), bit(if id == 2 { 1 } else { 32 })))
            .collect(),
    };
    unit.verify();
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: words(2),
    }
}

#[test]
fn recursive_activations_make_extern_calls() {
    for four_state in [false, true] {
        let layout = layout(four_state);
        let program = compile(
            &[extern_calling()],
            &caller_of(10),
            &layout,
            &[trashing_triple as *const () as usize],
        );
        let (status, memory) = program.run();
        assert_eq!(status, 0);
        let expected = (1..=10u64).map(|n| n * 3 + 1 + n).sum::<u64>();
        assert_eq!(word(&layout, &memory, OUT), expected);
        assert_eq!(word(&layout, &memory, KEEP), 0x1234);
        assert_eq!(depth(&layout, &memory), 0);
    }
}

/// A unit that does nothing.
fn empty_unit() -> ExecutionUnit<RegionedAbsoluteAddr> {
    ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(0, vec![], SIRTerminator::Return)]
            .into_iter()
            .collect(),
        register_map: Default::default(),
    }
}

/// Run `run` on a state image of `size` bytes for `program` that ends where
/// an inaccessible page starts, so an access past the image faults.
fn run_at_page_end(
    program: &Program,
    size: usize,
    run: impl FnOnce(*mut u8) -> i64,
) -> (i64, Vec<u8>) {
    // SAFETY: the mapping is private to this test and unmapped below.
    unsafe {
        let page = libc::sysconf(libc::_SC_PAGESIZE) as usize;
        let mapped = size.div_ceil(page) * page;
        let map = libc::mmap(
            std::ptr::null_mut(),
            mapped + page,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        assert_ne!(map, libc::MAP_FAILED);
        let guard = (map as *mut u8).add(mapped);
        assert_eq!(libc::mprotect(guard.cast(), page, libc::PROT_NONE), 0);
        let memory = guard.sub(size);
        memory
            .add(celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET)
            .cast::<u64>()
            .write_unaligned(program.table.as_ptr() as u64);
        let status = run(memory);
        let image = std::slice::from_raw_parts(memory, size).to_vec();
        libc::munmap(map, mapped + page);
        (status, image)
    }
}

#[test]
fn reads_a_slot_at_the_end_of_the_stack_within_the_image() {
    // `last(x)` returns bits 1..100 of its 100-bit slot 1, which ends its
    // frame; the frame ends the stack.
    let function = FunctionUnit {
        unit: ExecutionUnit {
            entry_block_id: crate::BlockId(0),
            blocks: [block(
                0,
                vec![
                    SIRInstruction::Load(reg(0), slot(1), SIROffset::Static(1), 99),
                    store(slot(0), 99, 0),
                ],
                SIRTerminator::Return,
            )]
            .into_iter()
            .collect(),
            register_map: [(reg(0), bit(99))].into_iter().collect(),
        },
        frame: FrameLayout {
            size: 26,
            slots: vec![
                FrameSlot {
                    addr: slot(0),
                    offset: 0,
                    width: 99,
                    four_state: false,
                    handle: false,
                    element_width: None,
                },
                FrameSlot {
                    addr: slot(1),
                    offset: 13,
                    width: 100,
                    four_state: false,
                    handle: false,
                    element_width: None,
                },
            ],
        },
        effects: Default::default(),
    };
    let value = (BigUint::from(1u8) << 99u32) | BigUint::from(0b1011u8);
    let caller = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![
                imm(0, (crate::STACK_SIZE - 26) as u64),
                SIRInstruction::Imm(reg(1), SIRValue::new(value.clone())),
                call(0, vec![(1, reg(1))], vec![0], 2),
                store(state(WIDE), 99, 2),
            ],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(reg(0), bit(32)), (reg(1), bit(100)), (reg(2), bit(99))]
            .into_iter()
            .collect(),
    };
    let layout = layout(false);
    let stack = layout.call_stack.unwrap();
    assert!(
        layout.merged_total_size
            <= stack.base_offset + stack.size + celox_state_layout::CALL_STACK_GUARD + 8,
        "the state image ends just after the stack's guard"
    );
    // An ordinary caller keeps its arena after the state, which would
    // separate the stack from the inaccessible page. Enter through a function
    // unit with an empty frame instead, whose arena is on the machine stack.
    let entry = FunctionUnit {
        unit: caller,
        frame: FrameLayout {
            size: 0,
            slots: vec![],
        },
        effects: Default::default(),
    };
    let program = compile(&[function, entry], &empty_unit(), &layout, &[]);
    // SAFETY: entry 1 is a function unit, `(state, frame) -> status`, owned
    // by the program for the whole test.
    let entry = unsafe {
        std::mem::transmute::<usize, unsafe extern "sysv64" fn(*mut u8, *mut u8) -> i64>(
            program.table[1],
        )
    };
    // The function units need no state past the call stack's guard.
    let (status, memory) = run_at_page_end(&program, layout.merged_total_size, |memory| {
        // SAFETY: the image holds the call stack, where the entry's empty
        // frame lies.
        unsafe { entry(memory, memory.add(stack.base_offset)) }
    });
    assert_eq!(status, 0);
    let wide = layout.offsets[&object(WIDE)];
    assert_eq!(
        read(&memory, wide, 13) & ((BigUint::from(1u8) << 99u32) - 1u8),
        &value >> 1u32
    );
}

/// Run `program` in a child process and return the signal that ended it.
fn signal_of(program: &Program, prepare: impl FnOnce(&mut [u8])) -> Option<i32> {
    let mut words = vec![0u64; program.state_size.div_ceil(8) + 1];
    // SAFETY: the words are the program's complete state image.
    let memory =
        unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), words.len() * 8) };
    prepare(memory);
    // SAFETY: the child only runs the generated code on its copy of the
    // image and exits without unwinding or touching the parent's threads.
    unsafe {
        let child = libc::fork();
        assert!(child >= 0, "fork failed");
        if child == 0 {
            program.run_on(memory.as_mut_ptr());
            libc::_exit(0);
        }
        let mut status = 0;
        assert_eq!(libc::waitpid(child, &mut status, 0), child);
        libc::WIFSIGNALED(status).then(|| libc::WTERMSIG(status))
    }
}

#[test]
fn a_frame_outside_the_stack_traps() {
    let layout = layout(false);
    // The frame starts one byte too far for fact's 8-byte frame.
    let program = compile(&[factorial(false)], &caller(), &layout, &[]);
    let pointer = layout.offsets[&object(SP)];
    let at = |frame: usize| {
        move |memory: &mut [u8]| {
            memory[pointer..pointer + 4].copy_from_slice(&(frame as u32).to_le_bytes());
        }
    };
    // fact(6) runs in six 8-byte frames from the stack pointer on; the last
    // one may end the stack, and one byte further it does not fit.
    let (status, memory) = program.run_with(at(crate::STACK_SIZE - 48));
    assert_eq!(status, 0);
    assert_eq!(word(&layout, &memory, OUT), 720);
    assert_eq!(
        signal_of(&program, at(crate::STACK_SIZE - 47)),
        Some(libc::SIGILL)
    );
    assert_eq!(
        signal_of(&program, at(crate::STACK_SIZE - 7)),
        Some(libc::SIGILL)
    );
    assert_eq!(
        signal_of(&program, at(u32::MAX as usize)),
        Some(libc::SIGILL)
    );
}

#[test]
fn calls_nested_too_deep_trap() {
    let layout = layout(false);
    let program = compile(&[factorial(false)], &caller(), &layout, &[]);
    let offset = layout.call_stack.unwrap().depth_offset;
    // fact(6) nests six calls deep.
    for (depth, signal) in [
        (crate::MAX_CALL_DEPTH as u64 - 5, Some(libc::SIGILL)),
        (crate::MAX_CALL_DEPTH as u64 - 6, None),
    ] {
        assert_eq!(
            signal_of(&program, |memory| {
                memory[offset..offset + 8].copy_from_slice(&depth.to_le_bytes());
            }),
            signal,
            "from depth {depth}"
        );
    }
}

#[test]
fn units_without_calls_compile_alike_with_functions_present() {
    // Compiling with the program's functions leaves the code of a unit that
    // calls none of them unchanged.
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![load(0, state(SP), 32), store(state(OUT), 32, 0)],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(reg(0), bit(32))].into_iter().collect(),
    };
    let layout = layout(true);
    let code = |functions: Option<Arc<NativeFunctions>>| {
        let options = X86BackendOptions {
            functions,
            ..Default::default()
        };
        emit_prepared_eu(&unit, &layout, true, "unit", &options, None, || false)
            .unwrap()
            .code
    };
    let functions = Arc::new(NativeFunctions {
        frames: vec![factorial(false).frame],
        first_slot: 0,
    });
    assert_eq!(code(None), code(Some(functions)));
}

/// `clear()`: overwrites its `width`-bit four-state slot 0, which the caller
/// passes and reads back, with zero in a single whole-slot store.
fn clearing(width: usize) -> FunctionUnit<RegionedAbsoluteAddr> {
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![imm(0, 0), store(slot(0), width, 0)],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(reg(0), RegisterType::Logic { width })]
            .into_iter()
            .collect(),
    };
    unit.verify();
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: FrameLayout {
            size: 2 * width.div_ceil(8),
            slots: vec![FrameSlot {
                addr: slot(0),
                offset: 0,
                width,
                four_state: true,
                handle: false,
                element_width: None,
            }],
        },
    }
}

#[test]
fn clears_wide_frame_slots_with_one_store() {
    // A whole-object zero store wider than 64 bits is what the sparse
    // zero-fill plan turns into one fill of the state; a frame slot's must
    // stay a store the emitter addresses from the frame register.
    for (width, target) in [(100, WIDE), (200, PAIR)] {
        for four_state in [false, true] {
            let layout = layout(four_state);
            let logic = RegisterType::Logic { width };
            let caller = ExecutionUnit {
                entry_block_id: crate::BlockId(0),
                blocks: [block(
                    0,
                    vec![
                        imm(0, 16),
                        SIRInstruction::Imm(reg(1), wide_value()),
                        call(0, vec![(0, reg(1))], vec![0], 2),
                        store(state(target), width, 2),
                    ],
                    SIRTerminator::Return,
                )]
                .into_iter()
                .collect(),
                register_map: [(reg(0), bit(32)), (reg(1), logic.clone()), (reg(2), logic)]
                    .into_iter()
                    .collect(),
            };
            caller.verify();
            let program = compile(&[clearing(width)], &caller, &layout, &[]);
            let offset = layout.offsets[&object(target)];
            let plane = layout.plane_size(&object(target));
            let planes = if four_state { 2 } else { 1 };
            let (status, memory) =
                program.run_with(|memory| memory[offset..offset + planes * plane].fill(0xff));
            assert_eq!(status, 0);
            // The store leaves the padding bits past the width alone.
            let value_bits = (BigUint::from(1u8) << width) - 1u8;
            for index in 0..planes {
                let bits = read(&memory, offset + index * plane, plane) & &value_bits;
                assert_eq!(bits, BigUint::default(), "{width} bits, plane {index}");
            }
            assert_eq!(depth(&layout, &memory), 0);
        }
    }
}

/// Returns `x * 3 + 1`, plus `(RSP mod 16) ^ 8` at its entry shifted left by
/// 20 bits: exactly `x * 3 + 1` when it is entered with the stack aligned as
/// the System V ABI requires.
#[unsafe(naked)]
extern "sysv64" fn checking_alignment_triple(_x: u64) -> u64 {
    std::arch::naked_asm!(
        "lea rax, [rdi + rdi * 2 + 1]",
        "mov rcx, rsp",
        "and rcx, 15",
        "xor rcx, 8",
        "shl rcx, 20",
        "add rax, rcx",
        "ret",
    );
}

#[test]
fn extern_calls_inside_recursion_see_the_abi_stack_alignment() {
    for four_state in [false, true] {
        let layout = layout(four_state);
        let program = compile(
            &[extern_calling()],
            &caller_of(10),
            &layout,
            &[checking_alignment_triple as *const () as usize],
        );
        let (status, memory) = program.run();
        assert_eq!(status, 0);
        let expected = (1..=10u64).map(|n| n * 3 + 1 + n).sum::<u64>();
        assert_eq!(word(&layout, &memory, OUT), expected);
        assert_eq!(depth(&layout, &memory), 0);
    }
}

/// How many 128-bit XORs `vector_pressure` keeps in flight at once: more
/// than the vector registers a function unit allocates, so some spill.
const VECTORS: u32 = 12;

/// State objects for `vector_pressure`: `VECTORS` 128-bit inputs on each
/// side and as many outputs.
struct VectorObjects;
impl LayoutSource<AbsoluteAddr> for VectorObjects {
    fn layout_input(&self, mode: MemoryLayoutMode) -> LayoutInput<AbsoluteAddr> {
        let mut input = Objects.layout_input(mode);
        input.state_objects = (0..3 * VECTORS)
            .map(|id| StateObjectLayout {
                address: object(id),
                width: 128,
                is_4state: false,
            })
            .collect();
        input
    }
}

/// A function unit that loads every input first and then stores the XOR of
/// each pair, so the vector selection finds `VECTORS` two-lane XORs whose
/// operands are all live together.
fn vector_pressure() -> FunctionUnit<RegionedAbsoluteAddr> {
    let count = VECTORS as usize;
    let mut instructions = (0..2 * count)
        .map(|index| load(index, state(index as u32), 128))
        .collect::<Vec<_>>();
    for index in 0..count {
        let result = 2 * count + index;
        instructions.push(binary(result, index, BinaryOp::Xor, count + index));
        instructions.push(store(state((2 * count + index) as u32), 128, result));
    }
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(0, instructions, SIRTerminator::Return)]
            .into_iter()
            .collect(),
        register_map: (0..3 * count).map(|id| (reg(id), bit(128))).collect(),
    };
    unit.verify();
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: FrameLayout {
            size: 0,
            slots: vec![],
        },
    }
}

#[test]
fn spilled_vectors_of_a_function_unit_are_aligned_without_avx() {
    // Without AVX a vector operand from a spill slot is a legacy SSE memory
    // operand, which faults unless it is 16-byte aligned; the function
    // unit's arena on the machine stack must keep that alignment.
    let features = X86Features::detect().with_avx(false);
    let layout = MemoryLayout::build(&VectorObjects, false, MemoryLayoutMode::Packed);
    let function = vector_pressure();
    let mut trace = NativeFunctionTrace::default();
    let options = X86BackendOptions {
        functions: Some(Arc::new(NativeFunctions {
            frames: vec![function.frame.clone()],
            first_slot: 0,
        })),
        function: Some(FunctionId(0)),
        target_features: Some(features),
        ..Default::default()
    };
    emit_prepared_eu(
        &function.unit,
        &placed(&layout, &function.frame),
        false,
        "function",
        &options,
        Some(&mut trace),
        || false,
    )
    .unwrap();
    // A legacy SSE XOR reads one operand from a spill slot on the stack.
    assert!(
        trace
            .disassembly
            .lines()
            .any(|line| line.contains("pxor") && !line.contains("vpxor") && line.contains("rsp")),
        "{}",
        trace.disassembly
    );
    let caller = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![
                imm(0, 0),
                SIRInstruction::Call {
                    function: FunctionId(0),
                    frame: reg(0),
                    args: vec![],
                    outputs: vec![],
                    dst: None,
                    effects: Arc::default(),
                },
            ],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(reg(0), bit(32))].into_iter().collect(),
    };
    caller.verify();
    let program = compile_for(&[function], &caller, &layout, &[], Some(features));
    let input = |id: u32| {
        (BigUint::from(id + 1) << 100u32)
            | (BigUint::from(0x5a5a_u32 ^ id) << 40u32)
            | BigUint::from(id)
    };
    let (status, memory) = program.run_with(|memory| {
        for id in 0..2 * VECTORS {
            let offset = layout.offsets[&object(id)];
            let mut bytes = input(id).to_bytes_le();
            bytes.resize(16, 0);
            memory[offset..offset + 16].copy_from_slice(&bytes);
        }
    });
    assert_eq!(status, 0);
    for index in 0..VECTORS {
        let offset = layout.offsets[&object(2 * VECTORS + index)];
        assert_eq!(
            read(&memory, offset, 16),
            input(index) ^ input(VECTORS + index),
            "output {index}"
        );
    }
}

#[test]
fn allocated_caller_uses_late_callee_extent_without_changing_code() {
    let layout = MemoryLayout::build(&VectorObjects, false, MemoryLayoutMode::Packed);
    let mut unit = vector_pressure().unit;
    unit.blocks
        .get_mut(&crate::BlockId(0))
        .unwrap()
        .instructions
        .insert(
            2 * VECTORS as usize,
            SIRInstruction::ExternCall {
                dst: None,
                func: celox_sir::extern_abi::NATIVE_KERNEL_CALL_TAG,
                args: vec![],
            },
        );
    let mut strategies = vec![StateBaseStrategy::Rbp];
    if X86Features::detect().state_base().uses_segment_base() {
        strategies.push(StateBaseStrategy::Gs);
        strategies.push(StateBaseStrategy::RbpGs);
    }
    for strategy in strategies {
        let features = X86Features::for_test_with_state_base(false, strategy);
        let options = X86BackendOptions {
            target_features: Some(features),
            ..Default::default()
        };
        let mut early_trace = NativeFunctionTrace::default();
        let allocated = allocate_owned_prepared_eu(
            unit.clone(),
            &layout,
            false,
            "caller",
            &options,
            Some(&mut early_trace),
            || false,
        )
        .unwrap();
        assert!(
            early_trace.spill_frame_size > 0,
            "values must spill across the call"
        );

        // The child is compiled only after caller allocation. It destroys its
        // entire private region, including where an unreserved caller would
        // have placed live spills. Its emitted extent, not a guess, is linked.
        let semantic_end =
            (layout.merged_total_size + layout.triggered_bits_total_size).next_multiple_of(8);
        let child_end = semantic_end + 4096;
        let mut vregs = VRegAllocator::new();
        let trash = vregs.alloc();
        let mut child = MFunction::new(vregs, vec![SpillDesc::transient()]);
        child.target_features = features;
        let mut block = MBlock::new(BlockId(0));
        block.push(MInst::LoadImm {
            dst: trash,
            value: 0xdead_beef_dead_beef,
        });
        for offset in (semantic_end..child_end).step_by(8) {
            block.push(MInst::Store {
                base: BaseReg::SimState,
                offset: offset as i32,
                src: trash,
                size: OpSize::S64,
            });
        }
        block.push(MInst::Return);
        child.push_block(block);
        let ra = regalloc::run_regalloc(&mut child).unwrap();
        let child_code =
            emit_with_callees(&child, &ra.assignment, ra.spill_frame_size, child_end, &[]).unwrap();
        let linked = options
            .clone()
            .with_native_callees([child_code.required_state_size as usize]);
        let expected =
            emit_prepared_eu(&unit, &layout, false, "caller", &linked, None, || false).unwrap();
        let actual = allocated
            .emit(linked.arena_base, Some(&mut early_trace), || false)
            .unwrap();
        assert_eq!(actual.code, expected.code);
        assert_eq!(actual.required_state_size, expected.required_state_size);
        assert!(!early_trace.disassembly.is_empty());
        let child_jit = JitCode::new(&child_code.code).unwrap();
        let caller_jit = JitCode::new(&actual.code).unwrap();
        let table = [child_jit.fn_ptr as usize];
        let mut memory = vec![0u8; actual.required_state_size as usize];
        memory[celox_state_layout::STATE_HEADER_EXTERN_FUNCTIONS_ADDR_OFFSET..][..8]
            .copy_from_slice(&(table.as_ptr() as u64).to_le_bytes());
        for id in 0..2 * VECTORS {
            let addr = layout.offsets[&object(id)];
            let value = (u128::from(id + 1) << 80) | u128::from(id + 101);
            memory[addr..][..16].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(unsafe { caller_jit.call(&mut memory) }, 0);
        for id in 0..VECTORS {
            let a = (u128::from(id + 1) << 80) | u128::from(id + 101);
            let b = (u128::from(id + VECTORS + 1) << 80) | u128::from(id + VECTORS + 101);
            let addr = layout.offsets[&object(2 * VECTORS + id)];
            assert_eq!(&memory[addr..][..16], &(a ^ b).to_le_bytes());
        }
        let missing = allocate_owned_prepared_eu(
            unit.clone(),
            &layout,
            false,
            "caller",
            &options,
            None,
            || false,
        )
        .unwrap()
        .emit(None, None, || false);
        assert!(
            missing.is_err(),
            "unresolved native callee must be rejected"
        );
        let cancelled = allocate_owned_prepared_eu(
            unit.clone(),
            &layout,
            false,
            "caller",
            &options,
            None,
            || false,
        )
        .unwrap()
        .emit(linked.arena_base, None, || true);
        assert!(matches!(cancelled, Err(ChainedEmitError::Cancelled)));
    }
}

#[test]
fn native_scheduler_memory_stays_in_generated_code() {
    use celox_sir::native_memory::NativeMemoryOp as Op;
    for four_state in [false, true] {
        let layout = layout(four_state);
        let offset = layout.offsets[&object(WIDE)];
        let mut arena = [0u64; 8];
        let operation = |op: Op, dst: Option<usize>, args: &[usize]| SIRInstruction::ExternCall {
            dst: dst.map(reg),
            func: op.function(),
            args: args.iter().copied().map(reg).collect(),
        };
        let unit = ExecutionUnit {
            entry_block_id: crate::BlockId(0),
            blocks: [block(
                0,
                vec![
                    imm(0, arena.as_mut_ptr() as u64),
                    imm(1, 24),
                    imm(2, offset as u64),
                    load(10, state(WIDE), 100),
                    imm(3, 0xfedc_ba98_7654_3210),
                    operation(Op::WriteIndirect, None, &[0, 1, 3]),
                    operation(Op::ReadIndirect, Some(4), &[0, 1]),
                    operation(Op::WriteState, None, &[2, 4]),
                    operation(Op::ReadState, Some(5), &[2]),
                    imm(6, 32),
                    operation(Op::WriteIndirect, None, &[0, 6, 5]),
                    // Overlapping, unaligned state stores preserve the neighbouring bytes.
                    imm(12, (offset + 1) as u64),
                    operation(Op::WriteState32, None, &[12, 3]),
                    imm(13, (offset + 2) as u64),
                    operation(Op::WriteState16, None, &[13, 3]),
                    imm(14, (offset + 3) as u64),
                    operation(Op::WriteState8, None, &[14, 3]),
                    SIRInstruction::Slice(reg(11), reg(10), 8, 8),
                    store(state(OUT), 8, 11),
                ],
                SIRTerminator::Return,
            )]
            .into_iter()
            .collect(),
            register_map: (0..=6)
                .map(|id| (reg(id), bit(64)))
                .chain([
                    (reg(10), RegisterType::Logic { width: 100 }),
                    (reg(11), RegisterType::Logic { width: 8 }),
                    (reg(12), bit(64)),
                    (reg(13), bit(64)),
                    (reg(14), bit(64)),
                ])
                .collect(),
        };
        unit.verify();
        let lowered = crate::isel::lower_execution_unit(&unit, &layout, four_state);
        assert!(lowered.blocks.iter().all(|block| {
            block
                .insts
                .iter()
                .all(|inst| !matches!(inst, MInst::CallExtern { .. }))
        }));
        let program = compile(&[], &unit, &layout, &[]);
        let (status, memory) = program.run_with(|memory| {
            memory[offset..offset + 8].copy_from_slice(&0x0123_4567_89ab_cdefu64.to_le_bytes());
        });
        assert_eq!(status, 0);
        assert_eq!(arena[3], 0xfedc_ba98_7654_3210);
        assert_eq!(arena[4], arena[3]);
        assert_eq!(
            memory[offset..offset + 8],
            [0x10, 0x10, 0x10, 0x10, 0x76, 0xba, 0xdc, 0xfe]
        );
        assert_eq!(
            memory[layout.offsets[&object(OUT)]],
            0xcd,
            "a slice of the earlier value must not reload through a raw state write"
        );
    }
}

#[test]
fn native_raw_state_write_invalidates_dynamic_load_caches() {
    use celox_sir::native_memory::NativeMemoryOp;
    for four_state in [false, true] {
        let layout = layout(four_state);
        let mut instructions = vec![
            imm(0, 0),
            imm(1, layout.offsets[&object(KEEP)] as u64),
            imm(2, 21),
        ];
        for base in [10, 20] {
            if base == 20 {
                instructions.push(SIRInstruction::ExternCall {
                    dst: None,
                    func: NativeMemoryOp::WriteState.function(),
                    args: vec![reg(1), reg(2)],
                });
            }
            for id in base..base + 4 {
                instructions.push(SIRInstruction::Load(
                    reg(id),
                    state(KEEP),
                    SIROffset::Dynamic(reg(0)),
                    32,
                ));
            }
            instructions.push(binary(base + 4, base, BinaryOp::Add, base + 1));
            instructions.push(binary(base + 5, base + 2, BinaryOp::Add, base + 3));
            instructions.push(binary(base + 6, base + 4, BinaryOp::Add, base + 5));
        }
        instructions.push(store(state(SP), 32, 16));
        instructions.push(store(state(OUT), 32, 26));
        let unit = ExecutionUnit {
            entry_block_id: crate::BlockId(0),
            blocks: [block(0, instructions, SIRTerminator::Return)]
                .into_iter()
                .collect(),
            register_map: (0..3)
                .map(|id| (reg(id), bit(64)))
                .chain((10..17).chain(20..27).map(|id| (reg(id), bit(32))))
                .collect(),
        };
        unit.verify();
        let program = compile(&[], &unit, &layout, &[]);
        let (status, memory) = program.run_with(|memory| {
            let offset = layout.offsets[&object(KEEP)];
            memory[offset..offset + 4].copy_from_slice(&10u32.to_le_bytes());
        });
        assert_eq!(status, 0);
        for (id, expected) in [(SP, 40u32), (OUT, 84u32)] {
            let offset = layout.offsets[&object(id)];
            assert_eq!(
                u32::from_le_bytes(memory[offset..offset + 4].try_into().unwrap()),
                expected
            );
        }
    }
}

#[test]
fn native_raw_state_write_preserves_packed_field_comparisons() {
    use celox_sir::native_memory::NativeMemoryOp;
    // The two placements exercise independent hazards: sinking earlier loads
    // past a raw write, and reusing a packed-word cache after that write.
    for (field_width, defer_first_pack) in [(12, false), (12, true), (16, false), (16, true)] {
        let layout = layout(false);
        let offset = layout.offsets[&object(PAIR)];
        let mut instructions = vec![imm(0, 1), imm(1, offset as u64), imm(2, 0)];
        let mut register_map = [
            (reg(0), bit(field_width)),
            (reg(1), bit(64)),
            (reg(2), bit(64)),
            (reg(3), bit(field_width)),
        ]
        .into_iter()
        .collect::<crate::HashMap<_, _>>();
        for (loads, comparisons) in [(10, 20), (30, 40)] {
            // Keep the second needle after the write as well. Otherwise its
            // old definition would conservatively reject the second plan,
            // hiding a failure to invalidate the packed-word cache itself.
            let needle = if loads == 10 { 0 } else { 3 };
            if loads == 30 {
                instructions.push(imm(needle, 1));
            }
            for lane in 0..8 {
                instructions.push(SIRInstruction::Load(
                    reg(loads + lane),
                    state(PAIR),
                    SIROffset::Static(lane * field_width),
                    field_width,
                ));
                instructions.push(binary(
                    comparisons + lane,
                    loads + lane,
                    BinaryOp::Eq,
                    needle,
                ));
                register_map.insert(reg(loads + lane), bit(field_width));
                register_map.insert(reg(comparisons + lane), bit(1));
            }
            if loads == 10 {
                if !defer_first_pack {
                    instructions.push(SIRInstruction::Concat(
                        reg(50),
                        (20..28).rev().map(reg).collect(),
                    ));
                }
                instructions.push(SIRInstruction::ExternCall {
                    dst: None,
                    func: NativeMemoryOp::WriteState.function(),
                    args: vec![reg(1), reg(2)],
                });
                if defer_first_pack {
                    instructions.push(SIRInstruction::Concat(
                        reg(50),
                        (20..28).rev().map(reg).collect(),
                    ));
                }
            } else {
                instructions.push(SIRInstruction::Concat(
                    reg(51),
                    (40..48).rev().map(reg).collect(),
                ));
            }
        }
        instructions.extend([store(state(SP), 8, 50), store(state(OUT), 8, 51)]);
        register_map.extend([(reg(50), bit(8)), (reg(51), bit(8))]);
        let unit = ExecutionUnit {
            entry_block_id: crate::BlockId(0),
            blocks: [block(0, instructions, SIRTerminator::Return)]
                .into_iter()
                .collect(),
            register_map,
        };
        unit.verify();
        // Disable BMI2 for 16-bit lanes to exercise the separate SIMD
        // packed-lane planner, which also sinks its loads to the Concat.
        let features =
            X86Features::detect().with_bmi2(field_width == 12 && X86Features::detect().bmi2());
        let program = compile_for(&[], &unit, &layout, &[], Some(features));
        let (status, memory) = program.run_with(|memory| {
            let fields = (0..8).fold(0u128, |value, lane| value | (1 << (lane * field_width)));
            memory[offset..offset + 16].copy_from_slice(&fields.to_le_bytes());
        });
        assert_eq!(status, 0);
        assert_eq!(
            memory[layout.offsets[&object(SP)]],
            0xff,
            "earlier loads, deferred={defer_first_pack}"
        );
        assert_eq!(
            memory[layout.offsets[&object(OUT)]],
            u8::MAX << 64usize.div_ceil(field_width),
            "fresh loads, deferred={defer_first_pack}"
        );
    }
}

/// `copy()`: copies its 128-bit two-state slot 0 to slot 1 as two 64-bit
/// halves, which the native code copies as one block of memory within the
/// frame.
fn copying() -> FunctionUnit<RegionedAbsoluteAddr> {
    let half = |dst: usize, from: u32, at: usize| {
        SIRInstruction::Load(reg(dst), slot(from), SIROffset::Static(at), 64)
    };
    let put = |to: u32, at: usize, src: usize| {
        SIRInstruction::Store(
            slot(to),
            SIROffset::Static(at),
            64,
            reg(src),
            vec![],
            vec![],
        )
    };
    let unit = ExecutionUnit {
        entry_block_id: crate::BlockId(0),
        blocks: [block(
            0,
            vec![half(0, 0, 0), put(1, 0, 0), half(1, 0, 64), put(1, 64, 1)],
            SIRTerminator::Return,
        )]
        .into_iter()
        .collect(),
        register_map: [(reg(0), bit(64)), (reg(1), bit(64))].into_iter().collect(),
    };
    unit.verify();
    let slot_of = |index: u32| FrameSlot {
        addr: slot(index),
        offset: index as usize * 16,
        width: 128,
        four_state: false,
        handle: false,
        element_width: None,
    };
    FunctionUnit {
        unit,
        effects: Arc::default(),
        frame: FrameLayout {
            size: 32,
            slots: vec![slot_of(0), slot_of(1)],
        },
    }
}

#[test]
fn copies_within_a_frame_as_blocks_of_memory() {
    // The halves of `copy()` are one memory copy, both of whose ranges are in
    // the frame: the frame register addresses them as it addresses a load or
    // a store.
    let value = (BigUint::from(0x0123_4567_89ab_cdefu64) << 64u32)
        | BigUint::from(0x0f1e_2d3c_4b5a_6978u64);
    for four_state in [false, true] {
        let layout = layout(four_state);
        let caller = ExecutionUnit {
            entry_block_id: crate::BlockId(0),
            blocks: [block(
                0,
                vec![
                    imm(0, 16),
                    SIRInstruction::Imm(reg(1), SIRValue::new(value.clone())),
                    call(0, vec![(0, reg(1))], vec![1], 2),
                    store(state(PAIR), 128, 2),
                ],
                SIRTerminator::Return,
            )]
            .into_iter()
            .collect(),
            register_map: [(reg(0), bit(32)), (reg(1), bit(128)), (reg(2), bit(128))]
                .into_iter()
                .collect(),
        };
        caller.verify();
        let program = compile(&[copying()], &caller, &layout, &[]);
        let (status, memory) = program.run_with(|_| {});
        assert_eq!(status, 0);
        let offset = layout.offsets[&object(PAIR)];
        assert_eq!(read(&memory, offset, 16), value, "four-state {four_state}");
        assert_eq!(depth(&layout, &memory), 0);
    }
}
