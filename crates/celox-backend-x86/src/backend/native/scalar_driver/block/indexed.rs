//! A whole-element transfer between a four-state memory and a private
//! four-state sample slot. The caller evaluates the flat bit offset in
//! rdx:rax. Only a known, in-range and aligned offset reaches the memory.
use iced_x86::{IcedError, code_asm::*};

#[derive(Clone, Copy)]
pub enum Direction {
    Load,
    Store,
}

#[derive(Clone, Copy)]
pub struct Transfer {
    pub direction: Direction,
    pub data: usize,
    pub mask: usize,
    pub count: usize,
    /// Distance in bytes between consecutive elements of a plane.
    pub stride: usize,
    /// Element width in bits.
    pub width: usize,
    /// Packed value followed immediately by its mask.
    pub slot: usize,
}

impl Transfer {
    pub(super) fn checked(self, first_write: usize, size: usize) -> Option<usize> {
        let bytes = self.width.div_ceil(8);
        if !(1..=4096).contains(&self.width)
            || self.stride < bytes
            || self.stride > i32::MAX as usize
            || self.count == 0
            || self.count > i32::MAX as usize
        {
            return None;
        }
        let span = (self.count - 1)
            .checked_mul(self.stride)?
            .checked_add(bytes)?;
        let end = self.mask.checked_add(span)?;
        let slot_end = self.slot.checked_add(2 * bytes)?;
        let write = match self.direction {
            Direction::Load => self.slot,
            Direction::Store => self.data,
        };
        if write < first_write
            || self.data.checked_add(span)? > self.mask
            || end > size
            || slot_end > size
            || self.slot < end && self.data < slot_end
        {
            return None;
        }
        // Charge for both unrolled planes as well as the index expression.
        Some(2 * bytes)
    }

    pub(super) fn emit(self, a: &mut CodeAssembler) -> Result<(), IcedError> {
        let mut miss = a.create_label();
        let mut done = a.create_label();
        a.test(rdx, rdx)?;
        a.jnz(miss)?;
        if self.width.is_power_of_two() {
            if self.width != 1 {
                a.test(eax, self.width as u32 - 1)?;
                a.jnz(miss)?;
                a.shr(rax, self.width.trailing_zeros())?;
            }
        } else {
            // The high dividend is zero on the known-offset path.
            a.mov(r8d, self.width as u32)?;
            a.div(r8)?;
            a.test(rdx, rdx)?;
            a.jnz(miss)?;
        }
        a.cmp(rax, self.count as i32)?;
        a.jae(miss)?;
        if self.stride > 1 {
            a.imul_3(rax, rax, self.stride as i32)?;
        }
        a.lea(r8, ptr(rdi + rax))?;
        let bytes = self.width.div_ceil(8);
        for (plane, base) in [self.data, self.mask].into_iter().enumerate() {
            let array = address(a, r8, base, bytes, r9)?;
            let slot = address(a, rdi, self.slot + plane * bytes, bytes, r10)?;
            let (src, dst) = match self.direction {
                Direction::Load => (array, slot),
                Direction::Store => (slot, array),
            };
            copy_plane(a, Some(src), dst, self.width)?;
        }
        if let Direction::Load = self.direction {
            a.jmp(done)?;
            a.set_label(&mut miss)?;
            // Both planes set represents an X bit.
            for base in [self.slot, self.slot + bytes] {
                let slot = address(a, rdi, base, bytes, r10)?;
                copy_plane(a, None, slot, self.width)?;
            }
            a.set_label(&mut done)?;
        } else {
            a.set_label(&mut miss)?;
        }
        a.nop()
    }
}

type Address = (AsmRegister64, i32);

// The index is already part of the base register. Keep the short
// addressing mode when every chunk of this plane fits a disp32. For
// a distant plane compute its address once, before the unrolled copy.
fn address(
    a: &mut CodeAssembler,
    base: AsmRegister64,
    offset: usize,
    bytes: usize,
    temp: AsmRegister64,
) -> Result<Address, IcedError> {
    if offset + bytes <= (1usize << 31) {
        Ok((base, offset as i32))
    } else {
        a.mov(temp, offset as u64)?;
        a.add(temp, base)?;
        Ok((temp, 0))
    }
}

// Copy only complete bytes and clear the padding of the final partial
// byte. An absent source supplies ones for an invalid read.
fn copy_plane(
    a: &mut CodeAssembler,
    src: Option<Address>,
    dst: Address,
    width: usize,
) -> Result<(), IcedError> {
    if src.is_none() {
        a.mov(rax, u64::MAX)?;
    }
    let mut at = 0;
    let mut bytes = width / 8;
    for size in [8, 4, 2, 1] {
        while bytes >= size {
            if let Some((base, offset)) = src {
                let p = base + (offset + at);
                match size {
                    8 => a.mov(rax, qword_ptr(p))?,
                    4 => a.mov(eax, dword_ptr(p))?,
                    2 => a.mov(ax, word_ptr(p))?,
                    _ => a.mov(al, byte_ptr(p))?,
                }
            }
            let q = dst.0 + (dst.1 + at);
            match size {
                8 => a.mov(qword_ptr(q), rax)?,
                4 => a.mov(dword_ptr(q), eax)?,
                2 => a.mov(word_ptr(q), ax)?,
                _ => a.mov(byte_ptr(q), al)?,
            }
            at += size as i32;
            bytes -= size;
        }
    }
    if !width.is_multiple_of(8) {
        if let Some((base, offset)) = src {
            a.mov(al, byte_ptr(base + (offset + at)))?;
        }
        a.and(al, (1u32 << (width % 8)) - 1)?;
        a.mov(byte_ptr(dst.0 + (dst.1 + at)), al)?;
    }
    Ok(())
}
