//! Store to the direct image and update any whole-signal transition counters.
use iced_x86::{IcedError, code_asm::*};

#[derive(Clone, Copy)]
pub struct Counter {
    pub offset: usize,
    pub four_state: bool,
}

#[derive(Clone, Copy)]
pub struct Output {
    pub offset: usize,
    pub width: u8,
    pub four_state: bool,
    pub changes: Option<Counter>,
    pub rises: Option<Counter>,
    pub falls: Option<Counter>,
}

// Store precisely the low bytes in rax, preserving rdx for a second
// (possibly non-adjacent) plane. No assumptions about padding.
pub(super) fn store_bytes(a: &mut CodeAssembler, offset: i32, size: u8) -> Result<(), IcedError> {
    if size == 8 {
        return a.mov(qword_ptr(rdi + offset), rax);
    }
    let mut at = offset;
    if size >= 4 {
        a.mov(dword_ptr(rdi + at), eax)?;
        if size > 4 {
            a.shr(rax, 32)?;
        }
        at += 4;
    }
    if size & 2 != 0 {
        a.mov(word_ptr(rdi + at), ax)?;
        if size & 1 != 0 {
            a.shr(eax, 16)?;
            at += 2;
        }
    }
    if size & 1 != 0 {
        a.mov(byte_ptr(rdi + at), al)?;
    }
    Ok(())
}

impl Output {
    fn counters(self) -> [Option<Counter>; 3] {
        [self.changes, self.rises, self.falls]
    }

    pub(super) fn within(self, size: usize) -> bool {
        if !(1..=64).contains(&self.width) || self.offset > size || size > i32::MAX as usize {
            return false;
        }
        if self.width != 1 && (self.rises.is_some() || self.falls.is_some()) {
            return false;
        }
        let bytes = usize::from(self.width.div_ceil(8));
        let end = self.offset + bytes * (1 + usize::from(self.four_state));
        if end > size {
            return false;
        }
        for c in self.counters().into_iter().flatten() {
            // Comparisons may read a rounded machine word. No store
            // may extend past its exact plane or alias a counter.
            if end - bytes + bytes.next_power_of_two() > size || c.offset > size {
                return false;
            }
            let tail = c.offset + if c.four_state { 8 } else { 4 };
            if tail > size || c.offset < end && self.offset < tail {
                return false;
            }
        }
        true
    }

    pub(super) fn store(self, a: &mut CodeAssembler) -> Result<(), IcedError> {
        let size = self.width.div_ceil(8);
        let offset = self.offset as i32;
        if !self.four_state {
            // Assignment to a two-state variable clears unknown bits.
            a.not(rdx)?;
            a.and(rax, rdx)?;
            a.xor(edx, edx)?;
        }
        if self.counters().iter().any(Option::is_some) {
            self.observe(a)?;
        }
        let dst = rdi + offset;
        if !size.is_power_of_two() {
            store_bytes(a, offset, size)?;
            if self.four_state {
                a.mov(rax, rdx)?;
                store_bytes(a, offset + i32::from(size), size)?;
            }
            return Ok(());
        }
        if self.four_state && size < 8 {
            a.shl(rdx, u32::from(size) * 8)?;
            a.or(rax, rdx)?;
        }
        match if self.four_state { size * 2 } else { size } {
            1 => a.mov(byte_ptr(dst), al)?,
            2 => a.mov(word_ptr(dst), ax)?,
            4 => a.mov(dword_ptr(dst), eax)?,
            8 => a.mov(qword_ptr(dst), rax)?,
            16 => {
                a.mov(qword_ptr(dst), rax)?;
                a.mov(qword_ptr(dst + 8), rdx)?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn observe(self, a: &mut CodeAssembler) -> Result<(), IcedError> {
        let size = self.width.div_ceil(8);
        let mut read = |reg: AsmRegister64, at: i32| -> Result<(), IcedError> {
            match size {
                1 => a.movzx(reg, byte_ptr(rdi + at))?,
                2 => a.movzx(reg, word_ptr(rdi + at))?,
                3 | 4 => {
                    if reg == r8 {
                        a.mov(r8d, dword_ptr(rdi + at))?;
                    } else {
                        a.mov(r9d, dword_ptr(rdi + at))?;
                    };
                }
                _ => a.mov(reg, qword_ptr(rdi + at))?,
            }
            if self.width != size.next_power_of_two() * 8 {
                a.mov(r10, u64::MAX >> (64 - self.width))?;
                a.and(reg, r10)?;
            }
            Ok(())
        };
        let offset = self.offset as i32;
        read(r8, offset)?;
        if self.four_state {
            read(r9, offset + i32::from(size))?;
        } else {
            a.xor(r9d, r9d)?;
        }
        let mut done = a.create_label();
        if self.rises.is_some() || self.falls.is_some() {
            // The scalar level is 0, 1, Z (2) or X (3). A change
            // counts even when both values are unknown.
            a.shl(r9, 1)?;
            a.or(r8, r9)?;
            a.mov(r10, rdx)?;
            a.shl(r10, 1)?;
            a.or(r10, rax)?;
            a.cmp(r8, r10)?;
            a.je(done)?;
        } else {
            a.xor(r8, rax)?;
            a.xor(r9, rdx)?;
            a.or(r8, r9)?;
            a.jz(done)?;
        }
        for (i, maybe) in self.counters().into_iter().enumerate() {
            let Some(c) = maybe else {
                continue;
            };
            let mut skip = a.create_label();
            if i != 0 {
                // A rising edge leaves 0 or reaches 1. A falling
                // edge leaves 1 or reaches 0 (IEEE 1800 Table 9-2).
                let mut count = a.create_label();
                a.cmp(r8d, (i - 1) as i32)?;
                a.je(count)?;
                a.cmp(r10d, (2 - i) as i32)?;
                a.jne(skip)?;
                a.set_label(&mut count)?;
            }
            a.inc(dword_ptr(rdi + c.offset as i32))?;
            if c.four_state {
                a.mov(dword_ptr(rdi + c.offset as i32 + 4), 0i32)?;
            }
            if i != 0 {
                a.set_label(&mut skip)?;
                a.nop()?;
            }
        }
        a.set_label(&mut done)?;
        Ok(())
    }
}
