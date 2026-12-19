//! Execute selected drivers and propagate changes in the same native loop.
//!
//! A bit in the pending set names a driver in source order. A pass starts
//! at a cursor and stops before a feedback region or an unpublished driver.
//! New work at or behind the cursor belongs to the next pass. The same
//! bitset and snapshots remain authoritative across a return to the caller.

use super::{JitCode, Operation, Output, encode};
use iced_x86::{IcedError, code_asm::*};
use std::mem::offset_of;

/// Dimensions in u64 words, including pending bits for consumers that
/// do not themselves occur in the driver list.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Layout {
    pub state: usize,
    pub pending: usize,
    pub previous: usize,
    pub activity: usize,
}

/// A masked word change schedules the corresponding consumer bits.
pub struct Listener {
    pub mask: u64,
    pub block: usize,
    pub bits: u64,
}
pub struct Watch {
    pub word: usize,
    pub snapshot: usize,
    pub listeners: Vec<Listener>,
}

pub struct Driver<'a> {
    pub action: Action<'a>,
    pub writes: Vec<Watch>,
    pub activity: &'a [(usize, u64)],
}

impl Driver<'_> {
    /// Check every access before adding this driver to a batch. A single
    /// ineligible lane need not prevent the other drivers from compiling.
    pub fn valid(&self, l: Layout) -> bool {
        l.state <= isize::MAX as usize / 8
            && self.action.valid(l.state * 8)
            && self.writes.iter().all(|w| {
                w.word < l.state
                    && w.snapshot < l.previous
                    && w.listeners.iter().all(|s| s.block < l.pending)
            })
            && self.activity.iter().all(|&(b, _)| b < l.activity)
    }
}

// Keep construction private so only self-contained scalar entries may
// be inlined. General JIT images can contain calls and relocations.
pub struct Action<'a>(Body<'a>);

enum Body<'a> {
    Scalar(&'a [u8], usize),
    Wire([Operation; 2], Output),
    Expression(Vec<Operation>, Output),
    Linked { self_read: bool },
}

impl<'a> Action<'a> {
    /// Execute the driver's existing entry through the binding supplied
    /// to [`Schedule::run_with`]. The page retains no entry point or state
    /// pointer. A self-read can set this driver's bit for the next pass.
    pub fn linked(self_read: bool) -> Self {
        Self(Body::Linked { self_read })
    }

    pub fn scalar(code: &'a JitCode) -> Option<Self> {
        let size = code.scalar_extent?;
        // The scalar emitter ends each standalone driver in ret. All
        // internal branches stay inside its body. Read the mapping, never
        // the public entry pointer which may refer to a different function.
        let body = code.image().strip_suffix(&[0xc3])?;
        Some(Self(Body::Scalar(body, size)))
    }
    /// Emit one scalar assignment as part of the page, without allocating
    /// a separate executable mapping for the expression.
    pub fn expression(ops: Vec<Operation>, target: Output) -> Self {
        Self(Body::Expression(ops, target))
    }
    pub fn wire(source: usize, plane: usize, shift: u8, target: Output) -> Option<Self> {
        let ops = [
            Operation::Read(source.try_into().ok()?, plane.try_into().ok()?, shift),
            Operation::Truncate(target.width),
        ];
        Some(Self(Body::Wire(ops, target)))
    }
    fn valid(&self, size: usize) -> bool {
        let size = size.min(i32::MAX as usize);
        match &self.0 {
            Body::Linked { .. } => true,
            Body::Scalar(_, extent) => *extent <= size,
            Body::Wire(ops, out) => super::valid(ops, size) && out.within(size),
            Body::Expression(ops, out) => super::valid(ops, size) && out.within(size),
        }
    }
    fn emit(&self, a: &mut CodeAssembler, leave_word: CodeLabel) -> Result<(), IcedError> {
        a.mov(rdi, r12)?;
        match &self.0 {
            Body::Linked { .. } => {
                // System V keeps rbp, rbx and r12..r15 across calls.
                // The six prologue pushes leave rsp at 8 mod 16. Saving
                // the live pending word also aligns the stack for call.
                a.push(r11)?;
                a.mov(rdi, rbp)?;
                a.mov(esi, ebx)?;
                a.mov(rax, invoke as *const () as u64)?;
                a.call(rax)?;
                a.pop(r11)?;
                a.test(eax, eax)?;
                a.jz(leave_word)?;
                a.inc(qword_ptr(rbp + offset_of!(Frame, calls) as i32))?;
            }
            Body::Scalar(bytes, _) => {
                a.db(bytes)?;
                a.inc(qword_ptr(rbp + offset_of!(Frame, calls) as i32))?;
            }
            Body::Expression(ops, out) => {
                super::emit_assignment(a, ops, *out)?;
                a.inc(qword_ptr(rbp + offset_of!(Frame, calls) as i32))?;
            }
            Body::Wire(ops, out) => {
                super::emit_assignment(a, ops, *out)?;
            }
        }
        Ok(())
    }
}

#[repr(C)]
struct Frame<'a> {
    state: *mut u64,
    pending: *mut u64,
    previous: *mut u64,
    activity: *mut u64,
    jumps: *const usize,
    cursor: usize,
    end: usize,
    words: usize,
    calls: usize,
    processed: usize,
    state_len: usize,
    driver: &'a mut dyn FnMut(usize, &mut [u64]) -> bool,
    panic: Option<Box<dyn std::any::Any + Send>>,
}

// SAFETY: only emitted by Action::linked. The frame and its driver are
// exclusively borrowed for this call. No page accesses state until return.
unsafe extern "sysv64" fn invoke(frame: *mut (), index: usize) -> u32 {
    // SAFETY: run_with keeps this frame and the entire exclusive image
    // alive until the native call returns. The wrapper never retains them.
    let f = unsafe { &mut *frame.cast::<Frame<'_>>() };
    let memory = unsafe { std::slice::from_raw_parts_mut(f.state, f.state_len) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (f.driver)(index, memory))) {
        Ok(complete) => u32::from(complete),
        Err(payload) => {
            // The generated stack has no unwind metadata. Commit the
            // pending word before resuming the unwind in Rust.
            f.panic = Some(payload);
            0
        }
    }
}

pub struct Progress {
    pub cursor: usize,
    pub calls: usize,
    pub processed: usize,
}

pub struct Schedule {
    target: PageBuilder,
    pages: Vec<JitCode>,
    miss: usize,
    jumps: Vec<usize>,
}

impl Schedule {
    pub fn new(len: usize, layout: Layout) -> Option<Self> {
        // Cursor arithmetic uses 32-bit instructions. The work lists must
        // fit signed displacements. The state itself can include large RAMs:
        // validate scalar operands per driver and address distant watches
        // through a register.
        if len == 0
            || len > 1_000_000
            || len.div_ceil(64) > layout.pending
            || layout.state > isize::MAX as usize / 8
            || [layout.pending, layout.previous, layout.activity]
                .into_iter()
                .any(|n| n > i32::MAX as usize / 8)
        {
            return None;
        }
        Some(Self {
            target: PageBuilder {
                layout,
                len,
                fixed_end: false,
            },
            pages: vec![],
            miss: 0,
            jumps: vec![0; len],
        })
    }
    /// Specialize a pass that always scans to `len`. The cursor can
    /// still start anywhere and a missing driver still interrupts the
    /// scan. [`Self::run`] rejects shorter ranges on this schedule.
    pub fn to_end(len: usize, layout: Layout) -> Option<Self> {
        let mut pass = Self::new(len, layout)?;
        pass.target.fixed_end = true;
        Some(pass)
    }

    pub fn has(&self, i: usize) -> bool {
        self.jumps.get(i).is_some_and(|&entry| entry != self.miss)
    }
    pub fn run(
        &self,
        state: &mut [u64],
        pending: &mut [u64],
        previous: &mut [u64],
        activity: &mut [u64],
        cursor: usize,
        end: usize,
    ) -> Option<Progress> {
        self.run_with(state, pending, previous, activity, cursor..end, |_, _| {
            false
        })
    }

    /// Resume an ordered pass. Return false from `driver` to stop before
    /// retiring that entry. Completed drivers publish their writes before
    /// the next pending bit is chosen, including across installed pages.
    pub fn run_with(
        &self,
        state: &mut [u64],
        pending: &mut [u64],
        previous: &mut [u64],
        activity: &mut [u64],
        range: std::ops::Range<usize>,
        mut driver: impl FnMut(usize, &mut [u64]) -> bool,
    ) -> Option<Progress> {
        let std::ops::Range { start: cursor, end } = range;
        let entry = self.pages.first()?;
        let l = self.target.layout;
        if cursor > end
            || end > self.jumps.len()
            || self.target.fixed_end && end != self.target.len
            || state.len() < l.state
            || pending.len() < l.pending
            || previous.len() < l.previous
            || activity.len() < l.activity
        {
            return None;
        }
        let mut f = Frame {
            state: state.as_mut_ptr(),
            pending: pending.as_mut_ptr(),
            previous: previous.as_mut_ptr(),
            activity: activity.as_mut_ptr(),
            jumps: self.jumps.as_ptr(),
            cursor,
            end,
            words: end.div_ceil(64),
            calls: 0,
            processed: 0,
            state_len: state.len(),
            driver: &mut driver,
            panic: None,
        };
        // SAFETY: only checked code can enter pages. All four exclusive
        // arrays cover the offsets checked at publication. The pending
        // scan checks the dynamic end or uses a bound proven at assembly.
        // Installation checks the same target, including the fixed end.
        // Linked entries call only invoke with this live frame and their
        // ordinal. Pages and the dispatch table stay live throughout.
        unsafe {
            (entry.fn_ptr)((&mut f as *mut Frame).cast());
        }
        if let Some(payload) = f.panic {
            std::panic::resume_unwind(payload);
        }
        Some(Progress {
            cursor: f.cursor,
            calls: f.calls,
            processed: f.processed,
        })
    }

    /// Publish one batch without moving any old entry point. A failed
    /// compilation leaves the existing table and executable pages intact.
    pub fn extend(&mut self, drivers: &[Option<Driver<'_>>], budget: usize) -> Option<usize> {
        if drivers.len() != self.jumps.len() {
            return None;
        }
        self.publish(
            drivers
                .iter()
                .enumerate()
                .filter_map(|(i, d)| d.as_ref().map(|driver| (i, driver))),
            budget,
        )
    }

    /// Append a batch of newly active driver indices in source order.
    /// Gaps refer to the same dispatch table as in the dense interface.
    pub fn extend_sparse(
        &mut self,
        drivers: &[(usize, Driver<'_>)],
        budget: usize,
    ) -> Option<usize> {
        self.publish(drivers.iter().map(|(i, d)| (*i, d)), budget)
    }

    fn publish<'a, 'b: 'a>(
        &mut self,
        drivers: impl Iterator<Item = (usize, &'a Driver<'b>)> + Clone,
        budget: usize,
    ) -> Option<usize> {
        let page = self.builder().build(drivers, budget, false)?;
        self.install(page, budget)
    }

    /// A worker needs the image bounds and driver count, never a reference
    /// to the running scheduler or its dispatch table.
    pub fn builder(&self) -> PageBuilder {
        self.target
    }

    /// The driver set and the code budget may have changed while the page
    /// was being assembled. Recheck both before exposing any entry point.
    pub fn install(&mut self, prepared: PreparedPage, budget: usize) -> Option<usize> {
        let PreparedPage {
            target,
            page,
            stop,
            offsets,
        } = prepared;
        let size = page.image().len();
        if target != self.builder() || size > budget || offsets.iter().any(|&(i, _)| self.has(i)) {
            return None;
        }
        // Every offset names an instruction in the immutable new mapping.
        // Do not modify the dispatch table until all offsets are known.
        let base = page.image().as_ptr() as usize;
        if self.pages.is_empty() {
            self.miss = base + stop;
            self.jumps.fill(self.miss);
        }
        for (i, offset) in offsets {
            self.jumps[i] = base + offset;
        }
        self.pages.push(page);
        Some(size)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PageBuilder {
    fixed_end: bool,
    layout: Layout,
    len: usize,
}

pub struct PreparedPage {
    target: PageBuilder,
    page: JitCode,
    stop: usize,
    offsets: Vec<(usize, usize)>,
}

impl PageBuilder {
    pub fn prepare(self, drivers: &[(usize, Driver<'_>)], budget: usize) -> Option<PreparedPage> {
        self.build(drivers.iter().map(|(i, d)| (*i, d)), budget, false)
    }
    /// Prepare assignments whose neighbors have their own write barriers.
    /// When a single snapshot covers an entire packed output, update just
    /// its bytes and notify listeners of those bits. Other bytes retain
    /// their previous values until their writer reconciles them.
    pub fn prepare_assignments(
        self,
        drivers: &[(usize, Driver<'_>)],
        budget: usize,
    ) -> Option<PreparedPage> {
        self.build(drivers.iter().map(|(i, d)| (*i, d)), budget, true)
    }
    fn build<'a, 'b: 'a>(
        self,
        drivers: impl Iterator<Item = (usize, &'a Driver<'b>)> + Clone,
        budget: usize,
        assignments: bool,
    ) -> Option<PreparedPage> {
        let mut previous = None;
        for (i, d) in drivers.clone() {
            if i >= self.len || previous.is_some_and(|p| p >= i) || !d.valid(self.layout) {
                return None;
            }
            previous = Some(i);
        }
        previous?;
        let Page {
            bytes,
            miss: stop,
            offsets,
        } = assemble(drivers, assignments, self.fixed_end.then_some(self.len)).ok()?;
        if bytes.len() > budget {
            return None;
        }
        let page = JitCode::new_named_profiled(&bytes, "celox_sparse_pass", false).ok()?;
        if stop >= bytes.len() || offsets.iter().any(|&(_, p)| p >= bytes.len()) {
            return None;
        }
        Some(PreparedPage {
            target: self,
            page,
            stop,
            offsets,
        })
    }
}

struct Page {
    bytes: Vec<u8>,
    miss: usize,
    offsets: Vec<(usize, usize)>,
}

fn assemble<'a, 'b: 'a>(
    drivers: impl Iterator<Item = (usize, &'a Driver<'b>)>,
    assignments: bool,
    fixed_end: Option<usize>,
) -> Result<Page, encode::Error> {
    let mut a = encode::assembler()?;
    let mut resume = a.create_label();
    let mut empty = a.create_label();
    let mut mask = a.create_label();
    let mut leave_word = a.create_label();
    let mut finish = a.create_label();
    let mut chunk = a.create_label();
    let mut tail = a.create_label();
    let mut scalar = a.create_label();
    let mut hit = a.create_label();
    let mut done = a.create_label();

    // All pages share this register convention. rbx is the cursor,
    // rbp points to the frame and r12..r15 hold the four arrays.
    // r11 holds the complete current pending word, including bits
    // behind the cursor that must survive for the next pass. Scalar
    // bodies preserve it even when control moves between pages.
    for r in [rbp, rbx, r12, r13, r14, r15] {
        a.push(r)?;
    }
    a.mov(rbp, rdi)?;
    a.mov(r12, qword_ptr(rbp + offset_of!(Frame, state) as i32))?;
    a.mov(r13, qword_ptr(rbp + offset_of!(Frame, pending) as i32))?;
    a.mov(r14, qword_ptr(rbp + offset_of!(Frame, previous) as i32))?;
    a.mov(r15, qword_ptr(rbp + offset_of!(Frame, activity) as i32))?;
    a.mov(rbx, qword_ptr(rbp + offset_of!(Frame, cursor) as i32))?;
    let limit = qword_ptr(rbp + offset_of!(Frame, end) as i32);
    let jumps = qword_ptr(rbp + offset_of!(Frame, jumps) as i32);

    a.cmp(rbx, limit)?;
    a.jae(done)?;
    a.mov(ecx, ebx)?;
    a.shr(ebx, 6)?;
    a.mov(r11, qword_ptr(r13 + rbx * 8))?;
    a.set_label(&mut mask)?;
    a.mov(rax, -1i64)?;
    a.shl(rax, cl)?;
    a.and(rax, r11)?;
    a.jnz(hit)?;
    a.set_label(&mut empty)?;
    a.mov(qword_ptr(r13 + rbx * 8), r11)?;
    // Long inactive runs are common on sparse passes. Test eight whole
    // words with two independent reductions. The first word was masked
    // above. Never load past ceil(end / 64), even on the final page.
    let words = qword_ptr(rbp + offset_of!(Frame, words) as i32);
    a.inc(ebx)?;
    a.set_label(&mut chunk)?;
    a.lea(edx, ptr(rbx + 7))?;
    a.cmp(rdx, words)?;
    a.jae(tail)?;
    a.mov(rax, qword_ptr(r13 + rbx * 8))?;
    a.mov(rdx, qword_ptr(r13 + rbx * 8 + 8))?;
    for i in 1..4 {
        a.or(rax, qword_ptr(r13 + rbx * 8 + i * 16))?;
        a.or(rdx, qword_ptr(r13 + rbx * 8 + i * 16 + 8))?;
    }
    a.or(rax, rdx)?;
    a.jnz(scalar)?;
    a.add(ebx, 8)?;
    a.jmp(chunk)?;

    // Locate the first set bit in source order. A hit in the partial
    // final word is still checked against the exact bit limit below.
    a.set_label(&mut tail)?;
    a.cmp(rbx, words)?;
    a.jae(done)?;
    a.set_label(&mut scalar)?;
    a.mov(rax, qword_ptr(r13 + rbx * 8))?;
    a.mov(r11, rax)?;
    a.test(rax, rax)?;
    a.jnz(hit)?;
    a.inc(ebx)?;
    a.jmp(tail)?;
    a.set_label(&mut hit)?;
    a.bsf(rax, rax)?;
    a.shl(ebx, 6)?;
    a.add(ebx, eax)?;
    a.cmp(rbx, limit)?;
    a.jae(leave_word)?;
    a.mov(rdx, jumps)?;
    a.jmp(qword_ptr(rdx + rbx * 8))?;

    // A driver advanced within this word. Keep any newly scheduled
    // consumers in r11 and select only those at or above the cursor.
    a.set_label(&mut resume)?;
    a.mov(ecx, ebx)?;
    a.shr(ebx, 6)?;
    a.jmp(mask)?;

    // The initial empty interval and the end of the scan have no
    // current word. Only a partial word or an unpublished entry needs
    // a writeback. Both can be reached from any installed page.
    a.set_label(&mut done)?;
    a.mov(rbx, limit)?;
    a.jmp(finish)?;
    let mut entries = vec![a.instructions().len()];
    a.set_label(&mut leave_word)?;
    a.mov(ecx, ebx)?;
    a.shr(ecx, 6)?;
    a.mov(qword_ptr(r13 + rcx * 8), r11)?;
    a.cmp(rbx, limit)?;
    a.cmova(rbx, limit)?;
    a.set_label(&mut finish)?;
    a.mov(qword_ptr(rbp + offset_of!(Frame, cursor) as i32), rbx)?;
    a.xor(eax, eax)?;
    for r in [r15, r14, r13, r12, rbx, rbp] {
        a.pop(r)?;
    }
    a.ret()?;

    let mut indices = Vec::new();
    let mut listeners = Vec::new();
    let mut drivers = drivers.peekable();
    while let Some((i, d)) = drivers.next() {
        indices.push(i);
        entries.push(a.instructions().len());
        d.action.emit(&mut a, leave_word)?;
        a.inc(qword_ptr(rbp + offset_of!(Frame, processed) as i32))?;
        a.btr(r11, (i % 64) as u32)?;
        for &(block, bits) in d.activity {
            update(&mut a, qword_ptr(r15 + (block * 8) as i32), bits)?;
        }
        // The packed store is still in rax. Marking waiters only
        // uses rdx as scratch.
        let packed = if assignments { Packed::bind(d) } else { None };
        for w in &d.writes {
            let self_read = matches!(d.action.0, Body::Linked { self_read: true });
            observe(&mut a, w, i, self_read, packed, &mut listeners)?;
        }
        if i % 64 == 63 {
            // Publish the old word before testing the next one. The
            // last driver may have scheduled either side of the boundary.
            a.mov(qword_ptr(r13 + (i / 64 * 8) as i32), r11)?;
            a.mov(ebx, (i / 64 + 1) as u32)?;
            a.jmp(chunk)?;
        } else if drivers.peek().is_some_and(|(next, _)| *next == i + 1) {
            a.inc(ebx)?;
            // Both indices were checked against the page's driver count.
            // Only a shorter scan can stop between them.
            if fixed_end.is_none() {
                a.cmp(rbx, limit)?;
                a.jae(leave_word)?;
            }
            a.bt(r11, ((i + 1) % 64) as u32)?;
            a.jnc(resume)?;
        } else {
            // At a gap the next driver may live on any page. Keep the
            // indirect branch local to this producer so its common
            // successor does not compete with the entire dispatch table.
            // The unshifted word still carries work for the next pass.
            let mut found = a.create_label();
            a.mov(rax, r11)?;
            a.shr(rax, (i % 64 + 1) as u32)?;
            a.jnz(found)?;
            a.mov(ebx, (i / 64) as u32)?;
            a.jmp(empty)?;

            a.set_label(&mut found)?;
            a.bsf(rax, rax)?;
            a.lea(ebx, ptr(rax + (i + 1) as i32))?;
            // A gap can reach any set bit in this word, including
            // padding or non-driver consumers in the final partial word.
            if fixed_end.is_none_or(|end| i / 64 >= end / 64) {
                a.cmp(rbx, limit)?;
                a.jae(leave_word)?;
            }
            a.mov(rdx, jumps)?;
            a.jmp(qword_ptr(rdx + rbx * 8))?;
        }
    }
    let bytes = encode::local(&a, &mut entries)?;
    let miss = entries[0];
    let offsets = indices
        .into_iter()
        .zip(entries.into_iter().skip(1))
        .collect();
    Ok(Page {
        bytes,
        miss,
        offsets,
    })
}

fn update(a: &mut CodeAssembler, word: AsmMemoryOperand, bits: u64) -> Result<(), IcedError> {
    if bits <= i32::MAX as u64 {
        a.or(word, bits as i32)
    } else {
        a.mov(rdx, bits)?;
        a.or(word, rdx)
    }
}

#[derive(Clone, Copy)]
struct Packed {
    offset: usize,
    bytes: usize,
}

impl Packed {
    fn bind(driver: &Driver<'_>) -> Option<Self> {
        let [watch] = driver.writes.as_slice() else {
            return None;
        };
        let out = match &driver.action.0 {
            Body::Scalar(..) | Body::Linked { .. } => return None,
            Body::Expression(_, out) | Body::Wire(_, out) => out,
        };
        let bytes = usize::from(out.width.div_ceil(8)) * (1 + usize::from(out.four_state));
        let offset = out.offset % 8;
        if !bytes.is_power_of_two() || out.offset / 8 != watch.word || offset + bytes > 8 {
            return None;
        }
        // A transition counter can be adjacent to the signal. In that
        // case the whole-word comparison must include it as well.
        let start = watch.word * 8;
        if [out.changes, out.rises, out.falls]
            .into_iter()
            .flatten()
            .any(|c| c.offset < start + 8 && c.offset + if c.four_state { 8 } else { 4 } > start)
        {
            return None;
        }
        Some(Self { offset, bytes })
    }
}

fn observe(
    a: &mut CodeAssembler,
    w: &Watch,
    index: usize,
    self_read: bool,
    packed: Option<Packed>,
    listeners: &mut Vec<Listener>,
) -> Result<(), IcedError> {
    let mut same = a.create_label();
    let base = r14 + (w.snapshot * 8) as i32;
    let (shift, cover) = if let Some(Packed { offset, bytes }) = packed
        && bytes < 8
    {
        let prior = base + offset as i32;
        // Read the previous value at exactly the width just stored.
        // The xor leaves a zero-extended delta in edx.
        match bytes {
            1 => {
                a.movzx(edx, byte_ptr(prior))?;
                a.xor(dl, al)?;
            }
            2 => {
                a.movzx(edx, word_ptr(prior))?;
                a.xor(dx, ax)?;
            }
            4 => {
                a.mov(edx, dword_ptr(prior))?;
                a.xor(edx, eax)?;
            }
            _ => unreachable!(),
        }
        a.jz(same)?;
        match bytes {
            1 => a.mov(byte_ptr(prior), al)?,
            2 => a.mov(word_ptr(prior), ax)?,
            4 => a.mov(dword_ptr(prior), eax)?,
            _ => unreachable!(),
        }
        a.mov(eax, edx)?;
        (offset * 8, (1u64 << (bytes * 8)) - 1)
    } else {
        let prior = qword_ptr(base);
        if packed.is_none() {
            let offset = w.word * 8;
            if let Ok(disp) = i32::try_from(offset) {
                a.mov(rax, qword_ptr(r12 + disp))?;
            } else {
                a.mov(rax, offset as u64)?;
                a.mov(rax, qword_ptr(r12 + rax))?;
            }
        }
        a.mov(rdx, rax)?;
        a.xor(rax, prior)?;
        a.jz(same)?;
        a.mov(prior, rdx)?;
        (0, u64::MAX)
    };
    // These ORs only set pending bits. Group equal tests after clipping
    // to the stored field, without changing the order of driver execution.
    listeners.clear();
    for s in &w.listeners {
        // Only a read of this destination can wake the producer
        // itself. Other producers still observe the change.
        let mut bits = s.bits;
        if !self_read && s.block == index / 64 {
            bits &= !(1u64 << (index % 64));
        }
        let mask = (s.mask >> shift) & cover;
        if bits == 0 || mask == 0 {
            continue;
        }
        listeners.push(Listener {
            mask,
            block: s.block,
            bits,
        });
    }
    listeners.sort_unstable_by_key(|s| s.mask);
    let mut groups = listeners.chunk_by(|a, b| a.mask == b.mask).peekable();
    while let Some(group) = groups.next() {
        let mask = group[0].mask;
        let last = groups.peek().is_none();
        let mut skip = a.create_label();
        if mask != cover {
            if mask <= u32::MAX as u64 {
                a.test(eax, mask as u32)?;
            } else {
                a.mov(rdx, mask)?;
                a.test(rax, rdx)?;
            }
            a.jz(if last { same } else { skip })?;
        }
        for &Listener { block, bits, .. } in group {
            if block != index / 64 {
                update(a, qword_ptr(r13 + (block * 8) as i32), bits)?;
            } else if bits <= i32::MAX as u64 {
                a.or(r11, bits as i32)?;
            } else {
                a.mov(rdx, bits)?;
                a.or(r11, rdx)?;
            }
        }
        if mask != cover && !last {
            a.set_label(&mut skip)?;
        }
    }
    a.set_label(&mut same)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::scalar_driver::{self, Operation::*};

    fn image(n: usize) -> Layout {
        Layout {
            state: n + 1,
            pending: n.div_ceil(64),
            previous: n,
            activity: 1,
        }
    }

    fn bit(offset: usize) -> Output {
        Output {
            offset,
            width: 1,
            four_state: true,
            changes: None,
            rises: None,
            falls: None,
        }
    }

    fn driver(i: usize, action: Action<'_>, mask: u64, block: usize, bits: u64) -> Driver<'_> {
        Driver {
            action,
            writes: vec![Watch {
                word: i + 1,
                snapshot: i,
                listeners: vec![Listener { mask, block, bits }],
            }],
            activity: &[(0, 1 << 63)],
        }
    }

    #[test]
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn sparse_pass_observes_distant_writes_and_keeps_local_drivers_native() {
        let layout = Layout {
            state: (1usize << 29) + 17,
            ..image(2)
        };
        let far = layout.state - 1;
        let bytes = layout.state * 8;
        let mut memory = memmap2::MmapOptions::new()
            .len(bytes)
            .no_reserve_swap()
            .map_anon()
            .unwrap();
        // SAFETY: All bit patterns of these exclusively borrowed bytes
        // are valid u64s. The mapping starts at a page boundary.
        let (before, state, after) = unsafe { memory.align_to_mut::<u64>() };
        assert!(before.is_empty() && after.is_empty());
        let mut pass = Schedule::to_end(2, layout).unwrap();
        let mut a = driver(0, Action::linked(false), 1, 0, 2);
        a.writes[0].word = far;
        let local = scalar_driver::compile_to(&[Constant(1, 0)], bit(16), bytes).unwrap();
        let b = driver(1, Action::scalar(&local).unwrap(), 1, 0, 0);
        assert!(Action::wire(8, 0, 0, bit(16)).unwrap().valid(bytes));
        assert!(!Action::wire(8, 0, 0, bit(far * 8)).unwrap().valid(bytes));
        assert!(!Action::expression(vec![Read(i32::MAX - 1, 8, 0)], bit(16)).valid(bytes));
        assert!(scalar_driver::compile_to(&[Constant(1, 0)], bit(far * 8), bytes).is_none());
        assert!(pass.extend_sparse(&[(0, a), (1, b)], usize::MAX).is_some());
        let mut previous = [0; 2];
        let mut pending = [1];
        let mut activity = [0];
        assert!(
            pass.run(
                &mut state[..far],
                &mut pending,
                &mut previous,
                &mut activity,
                0,
                2
            )
            .is_none()
        );
        let progress = pass
            .run_with(
                state,
                &mut pending,
                &mut previous,
                &mut activity,
                0..2,
                |i, state| {
                    assert_eq!(i, 0);
                    state[far] = 1;
                    true
                },
            )
            .unwrap();
        assert_eq!(progress.processed, 2);
        assert_eq!(previous, [1, 1]);
        assert_eq!(state[2], 1);
        assert_eq!(pending, [0]);
    }

    #[test]
    fn linked_drivers_reschedule_reads_and_stop_before_unpublished_writes() {
        let mut pass = Schedule::to_end(66, image(66)).unwrap();
        // Cross both a page and a pending-word boundary. The second
        // driver wakes a predecessor and also reads its own destination.
        let a = driver(63, Action::linked(false), 1, 1, 1);
        let mut b = driver(64, Action::linked(true), 1, 0, 1);
        b.writes[0].listeners.push(Listener {
            mask: 1,
            block: 1,
            bits: 3,
        });
        let c = driver(65, Action::linked(false), 1, 1, 2);
        pass.extend_sparse(&[(63, a)], usize::MAX).unwrap();
        pass.extend_sparse(&[(64, b), (65, c)], usize::MAX).unwrap();
        let mut pending = [1 << 63, 0];
        let mut state = [0; 67];
        let mut previous = [0; 66];
        let mut activity = [0; 1];
        let mut trace = Vec::new();
        let progress = pass
            .run_with(
                &mut state,
                &mut pending,
                &mut previous,
                &mut activity,
                0..66,
                |id, memory| {
                    trace.push(id);
                    if id == 65 {
                        return false;
                    }
                    memory[id + 1] = 1;
                    true
                },
            )
            .unwrap();
        assert_eq!(trace, [63, 64, 65]);
        assert_eq!(
            (progress.cursor, progress.processed, progress.calls),
            (65, 2, 2)
        );
        assert_eq!(pending, [1, 3]);
        assert_eq!(&previous[63..], &[1, 1, 0]);
        assert_eq!(activity, [1 << 63]);
        // A missing binding leaves the bit and the snapshots untouched.
        assert_eq!(
            pass.run(
                &mut state,
                &mut pending,
                &mut previous,
                &mut activity,
                65,
                66
            )
            .unwrap()
            .cursor,
            65
        );
        assert_eq!(pending, [1, 3]);
        let progress = pass
            .run_with(
                &mut state,
                &mut pending,
                &mut previous,
                &mut activity,
                64..66,
                |i, m| {
                    m[i + 1] = 1;
                    true
                },
            )
            .unwrap();
        assert_eq!(
            (progress.cursor, progress.processed, progress.calls),
            (66, 2, 2)
        );
        assert_eq!(pending, [1, 0]);
        assert_eq!(&previous[63..], &[1, 1, 1]);
    }

    #[test]
    fn linked_drivers_resume_unwinding_after_leaving_the_native_pass() {
        let mut pass = Schedule::new(2, image(2)).unwrap();
        pass.extend_sparse(
            &[
                (0, driver(0, Action::linked(false), 1, 0, 2)),
                (1, driver(1, Action::linked(false), 1, 0, 0)),
            ],
            usize::MAX,
        )
        .unwrap();
        let mut pending = [1];
        let mut state = [0; 3];
        let mut previous = [0; 2];
        let mut activity = [0];
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pass.run_with(
                &mut state,
                &mut pending,
                &mut previous,
                &mut activity,
                0..2,
                |i, m| {
                    assert_eq!(i, 0, "second driver");
                    m[1] = 1;
                    true
                },
            )
        }));
        assert!(failed.is_err());
        assert_eq!(pending, [2]);
        assert_eq!(previous, [1, 0]);
    }

    #[test]
    fn sparse_publication_validates_all_indices_before_installing_code() {
        let mut pass = Schedule::new(130, image(130)).unwrap();
        let copy = |i: usize| {
            let action = Action::wire(0, 1, 0, bit(8)).unwrap();
            (i, driver(0, action, 0x101, 0, 0))
        };
        for invalid in [[copy(4), copy(4)], [copy(4), copy(3)], [copy(4), copy(130)]] {
            assert!(pass.extend_sparse(&invalid, 16 * 1024).is_none());
            assert!(!pass.has(4));
        }
        let batch = [copy(4), copy(67), copy(68)];
        assert!(pass.extend_sparse(&batch, 0).is_none());
        pass.extend_sparse(&batch, 16 * 1024).unwrap();
        assert!(pass.extend_sparse(&[copy(1), copy(4)], 16 * 1024).is_none());
        assert!(!pass.has(1));
        let mut pending = [1 << 4, 0b1_1000, 2];
        let mut state = [0; 131];
        state[0] = 0x101;
        let stop = pass
            .run(&mut state, &mut pending, &mut [0; 130], &mut [0], 0, 130)
            .unwrap();
        assert_eq!((stop.cursor, stop.processed), (129, 3));
        assert_eq!(pending, [0, 0, 2]);
        assert_eq!(state[1], 0x101);
    }

    #[test]
    fn inline_assignments_truncate_both_planes_before_counting_and_storing() {
        for (width, data, mask) in [(8, 0x100, 0), (3, 8, 0x88), (1, 2, 4)] {
            let mut pass = Schedule::new(1, image(1)).unwrap();
            let output = Output {
                width,
                changes: Some(scalar_driver::Counter {
                    offset: 0,
                    four_state: false,
                }),
                ..bit(8)
            };
            let action = Action::expression(vec![Constant(data, mask)], output);
            pass.extend_sparse(&[(0, driver(0, action, u64::MAX, 0, 1))], 16384)
                .unwrap();
            let mut state = [0; 2];
            let mut pending = [1];
            pass.run(&mut state, &mut pending, &mut [0], &mut [0], 0, 1)
                .unwrap();
            // All set bits are outside the destination. Neither the data
            // nor the X/Z mask should change or notify a listener.
            assert_eq!(state, [0; 2], "width {width}");
            assert_eq!(pending, [0]);
        }
    }

    #[test]
    fn packed_comparison_keeps_neighboring_snapshots_and_shifts_listener_masks() {
        for (width, offset, four) in [
            (1, 7, false),
            (8, 5, true),
            (13, 3, true),
            (32, 0, true),
            (64, 0, false),
        ] {
            let out = Output {
                offset: 8 + offset,
                width,
                four_state: four,
                ..bit(8)
            };
            let plane = width.div_ceil(8);
            let shift = 8 * offset;
            let mask = if four { 1u64 << (8 * plane) } else { 0 };
            let expected = (mask | 1) << shift;
            let action = Action::expression(vec![Constant(1, u64::from(four))], out);
            let mut d = driver(0, action, expected, 0, 2);
            d.writes[0].listeners.extend([
                Listener {
                    mask: 2 << shift,
                    block: 0,
                    bits: 4,
                },
                Listener {
                    mask: 1,
                    block: 0,
                    bits: 8,
                },
            ]);
            let mut pass = Schedule::new(4, image(1)).unwrap();
            let page = pass
                .builder()
                .prepare_assignments(&[(0, d)], 16384)
                .unwrap();
            pass.install(page, 16384).unwrap();
            let mut state = [0, if offset == 0 { 0 } else { 1 }];
            let mut previous = [0];
            let mut pending = [1];
            let progress = pass
                .run(&mut state, &mut pending, &mut previous, &mut [0], 0, 4)
                .unwrap();
            assert_eq!((progress.calls, progress.cursor), (1, 1));
            assert_eq!(pending, [if offset == 0 { 10 } else { 2 }]);
            assert_eq!(previous, [expected]);
            pending = [1];
            pass.run(&mut state, &mut pending, &mut previous, &mut [0], 0, 4)
                .unwrap();
            assert_eq!(pending, [0]);
        }
    }

    #[test]
    fn shared_tests_notify_every_matching_block_after_clipping() {
        let action = Action::wire(0, 1, 0, bit(33 * 8 + 4)).unwrap();
        let data = 1u64 << 32;
        let unknown = 1u64 << 40;
        let mut d = driver(32, action, data | 1, 0, (1 << 32) | (1 << 31));
        d.writes[0].listeners.extend([
            Listener {
                mask: unknown,
                block: 1,
                bits: 1 << 33,
            },
            Listener {
                mask: data,
                block: 1,
                bits: 1 << 47,
            },
            Listener {
                mask: unknown | 2,
                block: 0,
                bits: 1 << 60,
            },
            Listener {
                mask: 1,
                block: 0,
                bits: 1 << 28,
            },
        ]);
        let mut pass = Schedule::new(128, image(128)).unwrap();
        let page = pass
            .builder()
            .prepare_assignments(&[(32, d)], 16384)
            .unwrap();
        pass.install(page, 16384).unwrap();
        let mut state = [0; 129];
        let mut previous = [0; 128];
        for (value, expected) in [
            (1, [1 << 31, 1 << 47]),
            (0x101, [1 << 60, 1 << 33]),
            (0, [(1 << 60) | (1 << 31), (1 << 47) | (1 << 33)]),
            (0, [0, 0]),
        ] {
            state[0] = value;
            let mut pending = [1 << 32, 0];
            pass.run(&mut state, &mut pending, &mut previous, &mut [0], 32, 33)
                .unwrap();
            assert_eq!(pending, expected);
            assert_eq!(previous[32], value << 32);
        }
    }

    #[test]
    fn fixed_end_accepts_only_matching_pages_and_stops_before_padding() {
        let copy = |i| {
            (
                i,
                driver(0, Action::wire(0, 1, 0, bit(8)).unwrap(), 0x101, 0, 0),
            )
        };
        let mut pass = Schedule::to_end(66, image(66)).unwrap();
        let mut ranged = Schedule::new(66, image(66)).unwrap();
        let first = [copy(2), copy(3), copy(63), copy(64)];
        let budget = 16384;
        let page = pass.builder().prepare(&first, budget).unwrap();
        assert!(ranged.install(page, budget).is_none());
        let page = ranged.builder().prepare(&first, budget).unwrap();
        assert!(pass.install(page, budget).is_none());
        pass.extend_sparse(&first, budget).unwrap();
        let mut state = [0; 67];
        state[0] = 0x101;
        let mut pending = [(1 << 63) | 0b1101, (1 << 63) | 0b111];
        assert!(
            pass.run(&mut state, &mut pending, &mut [0; 66], &mut [0], 2, 3)
                .is_none()
        );
        assert_eq!(state[1], 0);
        let stop = pass
            .run(&mut state, &mut pending, &mut [0; 66], &mut [0], 2, 66)
            .unwrap();
        assert_eq!((stop.cursor, stop.processed), (65, 4));
        assert_eq!(state[1], 0x101);
        assert_eq!(pending, [1, (1 << 63) | 0b110]);
        pass.extend_sparse(&[copy(65)], budget).unwrap();
        let done = pass
            .run(
                &mut state,
                &mut pending,
                &mut [0; 66],
                &mut [0],
                stop.cursor,
                66,
            )
            .unwrap();
        assert_eq!((done.cursor, done.processed), (66, 1));
        assert_eq!(pending, [1, (1 << 63) | 0b100]);
    }

    #[test]
    fn detached_pages_recheck_bounds_ownership_and_budget() {
        let mut pass = Schedule::new(3, image(3)).unwrap();
        let plan = pass.builder();
        let one = || {
            let ops = vec![Operation::Read(0, 1, 0), Operation::Truncate(1)];
            (0, driver(0, Action::expression(ops, bit(8)), 0x101, 0, 2))
        };
        let page = std::thread::spawn(move || plan.prepare(&[one()], 16384).unwrap())
            .join()
            .unwrap();
        let mut other = Schedule::new(3, image(4)).unwrap();
        assert!(other.install(page, 16384).is_none());
        assert!(!other.has(0));
        let prepare = || plan.prepare(&[one()], 16384).unwrap();
        assert!(pass.install(prepare(), 0).is_none());
        assert!(!pass.has(0));
        let late = prepare();
        let size = pass.install(prepare(), 16384).unwrap();
        assert!(size > 0);
        assert!(pass.install(late, 16384).is_none());
        let mut pending = [1];
        let mut state = [0x101, 0, 0, 0];
        let stop = pass
            .run(&mut state, &mut pending, &mut [0; 3], &mut [0], 0, 3)
            .unwrap();
        assert_eq!((stop.cursor, stop.processed, stop.calls), (1, 1, 1));
        assert_eq!(state[1], 0x101);
        assert_eq!(pending, [2]);
        let bad = Action::expression(vec![Operation::Read(32, 1, 0)], bit(8));
        assert!(
            plan.prepare(&[(1, driver(0, bad, 1, 0, 0))], 16384)
                .is_none()
        );
    }

    #[test]
    fn resume_at_unpublished_driver_and_cross_pages() {
        let mut pass = Schedule::new(3, image(3)).unwrap();
        let copy = |i: usize| Action::wire(i * 8, 1, 0, bit((i + 1) * 8)).unwrap();
        let mut d = [
            Some(driver(0, copy(0), 0x101, 0, 3)),
            None,
            Some(driver(2, copy(2), 0x101, 0, 5)),
        ];
        assert!(pass.extend(&d, 0).is_none());
        assert!(!pass.has(0));
        pass.extend(&d, 16 * 1024).unwrap();
        let mut p = [1];
        let mut state = [0x100, 0, 0, 0];
        let mut previous = [0; 3];
        let mut activity = [0];
        let stop = pass
            .run(&mut state, &mut p, &mut previous, &mut activity, 0, 3)
            .unwrap();
        assert_eq!((stop.cursor, stop.processed, stop.calls), (1, 1, 0));
        assert_eq!(p, [2]);
        assert_eq!(state, [0x100, 0x100, 0, 0]);
        // Changing only the mask must schedule the next driver.
        assert_eq!(activity, [1 << 63]);
        assert!(!pass.has(1));
        assert!(pass.extend(&d, 16 * 1024).is_none());
        let code =
            scalar_driver::compile_to(&[Read(8, 1, 0), Truncate(1), Not], bit(16), 32).unwrap();
        d = [
            None,
            Some(driver(1, Action::scalar(&code).unwrap(), 0x101, 0, 4)),
            None,
        ];
        assert!(pass.extend(&d, 16 * 1024).is_some());
        drop(code);
        let stop = pass
            .run(&mut state, &mut p, &mut previous, &mut activity, 1, 3)
            .unwrap();
        assert_eq!((stop.cursor, stop.processed, stop.calls), (3, 2, 1));
        assert_eq!(state, [0x100, 0x100, 0x101, 0x101]);
        assert_eq!(previous, [0x100, 0x101, 0x101]);
        assert_eq!(p, [1], "an earlier consumer stays pending");
        activity.fill(0);
        let stop = pass
            .run(&mut state, &mut p, &mut previous, &mut activity, 0, 3)
            .unwrap();
        assert_eq!(stop.processed, 1);
        assert_eq!(p, [0], "unchanged values do not propagate");
        assert_ne!(activity, [0], "the assignment still ran");
    }

    #[test]
    fn sparse_scan_stops_at_first_unpublished_bit_across_empty_chunks() {
        const N: usize = 19 * 64 + 5;
        let mut pass = Schedule::new(N, image(N)).unwrap();
        let wire = Action::wire(0, 1, 0, bit(8)).unwrap();
        pass.extend_sparse(&[(0, driver(0, wire, 1, 0, 0))], 16 * 1024)
            .unwrap();
        let mut state = [0; N + 1];
        let mut previous = [0; N];
        for start in [1, 63, 64, 65, 129] {
            for end in [8 * 64, 8 * 64 + 1, 9 * 64, 17 * 64 + 1, N] {
                for first in start..=end {
                    let mut pending = [0; N.div_ceil(64)];
                    for i in [start - 1, first, end] {
                        pending[i / 64] |= 1u64 << (i % 64);
                    }
                    let before = pending;
                    let progress = pass
                        .run(
                            &mut state,
                            &mut pending,
                            &mut previous,
                            &mut [0],
                            start,
                            end,
                        )
                        .unwrap();
                    assert_eq!(
                        (progress.cursor, progress.processed),
                        (first, 0),
                        "{start}..{end}"
                    );
                    assert_eq!(pending, before);
                }
            }
        }
    }

    #[test]
    fn sparse_gap_scan_preserves_lower_bits_and_respects_an_exclusive_limit() {
        for i in 0..63 {
            let mut pass = Schedule::new(66, image(66)).unwrap();
            let action = Action::wire(0, 1, 0, bit((i + 1) * 8)).unwrap();
            pass.extend_sparse(&[(i, driver(i, action, 1, 0, 0))], 4096)
                .unwrap();
            let earlier = (1u64 << i) - 1;
            for bit in [i + 1, 63, 65] {
                for end in [i + 1, bit, bit + 1] {
                    let mut expected = [earlier, 0];
                    expected[bit / 64] |= 1u64 << (bit % 64);
                    let mut pending = expected;
                    pending[0] |= 1u64 << i;
                    let p = pass
                        .run(&mut [0; 67], &mut pending, &mut [0; 66], &mut [0], i, end)
                        .unwrap();
                    assert_eq!((p.cursor, p.processed), (bit.min(end), 1));
                    assert_eq!(pending, expected);
                }
            }
        }
    }

    #[test]
    fn sparse_pending_word_survives_partial_scans_misses_and_page_changes() {
        let mut pass = Schedule::new(66, image(66)).unwrap();
        let copy = |src: usize, i: usize| Action::wire(src * 8, 1, 0, bit((i + 1) * 8)).unwrap();
        let mut last = driver(63, copy(56, 63), 1, 1, 1);
        last.writes[0].listeners.push(Listener {
            mask: 256,
            block: 0,
            bits: 1 << 17,
        });
        pass.extend_sparse(
            &[
                (33, driver(33, copy(0, 33), 1, 0, 1 | (1 << 33) | (1 << 55))),
                (63, last),
            ],
            16 * 1024,
        )
        .unwrap();
        pass.extend_sparse(
            &[
                (
                    55,
                    driver(55, copy(34, 55), 256, 0, (1 << 31) | (1 << 61) | (1 << 63)),
                ),
                (64, driver(64, copy(64, 64), 1, 0, 1 << 20)),
            ],
            16 * 1024,
        )
        .unwrap();

        let mut state = [0; 67];
        state[0] = 0x101;
        let mut prev = [0; 66];
        let mut pending = [(1 << 32) | (1 << 33), 1 << 59];
        let mut run = |start, end, p: &mut [u64]| {
            let progress = pass
                .run(&mut state, p, &mut prev, &mut [0], start, end)
                .unwrap();
            (progress.cursor, progress.processed)
        };
        // Leave the new consumer just past the end of a partial word.
        assert_eq!(run(33, 52, &mut pending), (52, 1));
        let retained = 1 | (1 << 32);
        assert_eq!(pending, [retained | (1 << 55), 1 << 59]);
        // The second page must publish its changes before returning through
        // the first page's miss entry, without consuming the missing bit.
        assert_eq!(run(52, 66, &mut pending), (61, 1));
        let retained = retained | (1 << 31) | (1 << 61);
        assert_eq!(pending, [retained | (1 << 63), 1 << 59]);
        // The last driver in the word schedules work on both sides.
        assert_eq!(run(62, 66, &mut pending), (66, 2));
        assert_eq!(pending, [retained | (1 << 17) | (1 << 20), 1 << 59]);
        assert_eq!(
            (state[34], state[56], state[64], state[65]),
            (0x101, 0x101, 0x101, 0x101)
        );
    }

    #[test]
    fn masked_propagation_matches_an_ordered_walk() {
        const N: usize = 133;
        let mut pass = Schedule::new(N, image(N)).unwrap();
        for range in [0..65, 65..N] {
            let entries = (0..N)
                .map(|i| {
                    if !range.contains(&i) {
                        return None;
                    }
                    let mut d = driver(
                        i,
                        Action::wire(i * 8, 1, 0, bit((i + 1) * 8))?,
                        1,
                        (i + 1) / 64,
                        1 << ((i + 1) % 64),
                    );
                    d.writes[0].listeners.push(Listener {
                        mask: 256,
                        block: 0,
                        bits: 1 << 63,
                    });
                    d.writes[0].listeners.push(Listener {
                        mask: u64::MAX,
                        block: i / 64,
                        bits: 1 << (i % 64),
                    });
                    Some(d)
                })
                .collect::<Vec<_>>();
            pass.extend(&entries, 1024 * 1024).unwrap();
        }
        let mut seed = 41u64;
        let mut random = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for end in [0, 1, 63, 64, 65, 66, 127, 128, 129, N] {
            for start in 0..=end {
                let mut pending = [random(), random(), random()];
                let mut state = [0; N + 1];
                for v in &mut state {
                    *v = random() & 0x101;
                }
                let mut prev = [0; N];
                prev.copy_from_slice(&state[1..]);
                let (mut expected, mut todo) = (state, pending);
                let mut count = 0;
                for i in start..end {
                    if todo[i / 64] >> (i % 64) & 1 == 0 {
                        continue;
                    }
                    count += 1;
                    let delta = expected[i] ^ expected[i + 1];
                    expected[i + 1] = expected[i];
                    if delta & 1 != 0 {
                        todo[(i + 1) / 64] |= 1 << ((i + 1) % 64);
                    }
                    if delta & 256 != 0 {
                        todo[0] |= 1 << 63;
                    }
                    todo[i / 64] &= !(1 << (i % 64));
                }
                let done = pass
                    .run(&mut state, &mut pending, &mut prev, &mut [0], start, end)
                    .unwrap();
                assert_eq!((done.cursor, done.processed), (end, count));
                assert_eq!(pending, todo);
                assert_eq!(expected, state);
                assert_eq!(prev, expected[1..]);
            }
        }
    }

    #[test]
    fn reject_foreign_code_and_out_of_bounds_layouts() {
        let other = JitCode::new(&[0xc3]).unwrap();
        assert!(Action::scalar(&other).is_none());
        let mut pass = Schedule::new(1, image(1)).unwrap();
        let install = |pass: &mut Schedule, src, offset, block, word, snapshot| {
            let mut d = driver(
                0,
                Action::wire(src, 1, 0, bit(offset)).unwrap(),
                1,
                block,
                1,
            );
            d.writes[0].word = word;
            d.writes[0].snapshot = snapshot;
            pass.extend(&[Some(d)], 1024)
        };
        for (src, offset, block, word, snapshot) in [
            (15, 8, 0, 1, 0),
            (0, 15, 0, 1, 0),
            (0, 8, 1, 1, 0),
            (0, 8, 0, 2, 0),
            (0, 8, 0, 1, 1),
        ] {
            assert!(install(&mut pass, src, offset, block, word, snapshot).is_none());
        }
        assert!(install(&mut pass, 0, 8, 0, 1, 0).is_some());
        assert!(
            pass.run(&mut [0], &mut [1], &mut [0], &mut [0], 0, 1)
                .is_none()
        );
        assert!(
            pass.run(&mut [0, 0], &mut [], &mut [0], &mut [0], 0, 1)
                .is_none()
        );
        assert!(
            pass.run(&mut [0, 0], &mut [1], &mut [], &mut [0], 0, 1)
                .is_none()
        );
        assert!(
            pass.run(&mut [0, 0], &mut [1], &mut [0], &mut [], 0, 1)
                .is_none()
        );
        assert!(
            pass.run(&mut [0, 0], &mut [1], &mut [0], &mut [0], 0, 2)
                .is_none()
        );
    }
}
