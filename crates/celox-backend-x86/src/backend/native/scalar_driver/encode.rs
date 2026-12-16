//! Encode tiny JIT bodies once, with fixed-width local displacements.
//!
//! All our targets belong to this body. Avoid rebuilding and relaxing
//! an instruction graph on the simulation thread for each new driver.
//! Entry points, like branches, are resolved before the page is executable.

use iced_x86::{
    Code, Encoder, EncodingKind, IcedError, Instruction, OpKind, Register, code_asm::CodeAssembler,
};

#[derive(Debug)]
pub(super) struct Error;

impl From<IcedError> for Error {
    fn from(_: IcedError) -> Self {
        Self
    }
}

pub(super) fn assembler() -> Result<CodeAssembler, IcedError> {
    let mut a = CodeAssembler::new(64)?;
    a.set_prefer_short_branch(false);
    Ok(a)
}

// Large scheduler pages repeat the same few encodings with different
// state offsets. Keep the table local to the body, and check the whole
// instruction on a hit. A hash collision only evicts a form.
const FORMS: usize = 256;

#[derive(Clone, Default)]
struct Form {
    key: Instruction,
    bytes: [u8; 16],
    size: u8,
    displacement: u8,
}

fn emit(encoder: &mut Encoder, inst: &Instruction, ip: usize) -> Result<usize, Error> {
    if inst.op0_kind() != OpKind::NearBranch64 {
        return Ok(encoder.encode(inst, ip as u64)?);
    }
    let mut branch = *inst;
    branch.set_near_branch64(ip as u64);
    let size = encoder.encode(&branch, ip as u64)?;
    let offsets = encoder.get_constant_offsets();
    if offsets.immediate_size() != 4 || offsets.immediate_offset() + 4 != size {
        return Err(Error);
    }
    Ok(size)
}

fn append(
    forms: &mut [Form],
    encoder: &mut Encoder,
    bytes: &mut Vec<u8>,
    inst: &Instruction,
) -> Result<(), Error> {
    let start = bytes.len();
    let mut key = *inst;
    let disp = inst.memory_displacement64();
    let base = inst.memory_base();
    let reusable = !inst.is_ip_rel_memory_operand()
        && !matches!(inst.op0_kind(), OpKind::NearBranch16 | OpKind::NearBranch32)
        && !matches!(
            inst.code(),
            Code::INVALID
                | Code::DeclareByte
                | Code::DeclareWord
                | Code::DeclareDword
                | Code::DeclareQword
        );
    // Only normalize legacy base-relative state accesses that need a
    // positive disp32. Confirm the field size when saving a new form.
    let relocate = reusable
        && base != Register::None
        && (128..=i32::MAX as u64).contains(&disp)
        && inst.op_code().encoding() == EncodingKind::Legacy;
    if inst.op0_kind() == OpKind::NearBranch64 {
        // Every local branch has a trailing rel32 patched after layout.
        key.set_near_branch64(0);
    } else if relocate {
        key.set_memory_displacement64(256);
    }
    // Mix only inexpensive fields that distinguish common scalar ops.
    // Instruction equality also compares prefixes, widths, immediates,
    // segment and index registers. Labels and instruction IPs are local.
    let index = (key.code() as usize * 137
        + key.op0_register() as usize * 59
        + key.op1_register() as usize * 31
        + base as usize * 41
        + key.immediate8() as usize * 3)
        & (FORMS - 1);
    let slot = &mut forms[index];
    if reusable && slot.size != 0 && slot.key == key {
        bytes.extend_from_slice(&slot.bytes[..slot.size as usize]);
        if relocate {
            let at = start + slot.displacement as usize;
            bytes[at..at + 4].copy_from_slice(&(disp as u32).to_le_bytes());
        }
        return Ok(());
    }

    encoder.set_buffer(std::mem::take(bytes));
    let n = emit(encoder, inst, start)?;
    *bytes = encoder.take_buffer();
    if !reusable || n > slot.bytes.len() {
        return Ok(());
    }
    let displacement = if relocate {
        let offsets = encoder.get_constant_offsets();
        if offsets.displacement_size() != 4 {
            return Ok(());
        }
        offsets.displacement_offset()
    } else {
        0
    };
    slot.key = key;
    slot.size = n as u8;
    slot.displacement = displacement as u8;
    slot.bytes[..n].copy_from_slice(&bytes[start..]);
    Ok(())
}

/// Translate sorted instruction indices to offsets in the returned bytes.
/// CodeAssembler uses nonzero instruction IPs as local label IDs.
pub(super) fn local(a: &CodeAssembler, entries: &mut [usize]) -> Result<Vec<u8>, Error> {
    // For a small entry, allocating the table costs more than encoding.
    if a.instructions().len() < 1024 {
        return body::<false>(a, entries);
    }
    body::<true>(a, entries)
}

fn body<const CACHE: bool>(a: &CodeAssembler, entries: &mut [usize]) -> Result<Vec<u8>, Error> {
    let instructions = a.instructions();
    let mut encoder = Encoder::try_with_capacity(64, instructions.len() * 5)?;
    let mut forms = if CACHE {
        vec![Form::default(); FORMS]
    } else {
        Vec::new()
    };
    let mut bytes = if CACHE {
        encoder.take_buffer()
    } else {
        Vec::new()
    };
    let mut labels = Vec::new();
    let mut branches = Vec::new();
    let mut len = 0;
    let mut next = entries.iter_mut().peekable();
    for (i, inst) in instructions.iter().enumerate() {
        while let Some(entry) = next.next_if(|e| **e == i) {
            *entry = len;
        }
        if inst.ip() != 0 {
            let id = inst.ip() as usize;
            if labels.len() <= id {
                labels.resize((id + 1).next_power_of_two(), None);
            }
            if labels[id].replace(len).is_some() {
                return Err(Error);
            }
        }
        if CACHE {
            append(&mut forms, &mut encoder, &mut bytes, inst)?;
            len = bytes.len();
        } else {
            len += emit(&mut encoder, inst, len)?;
        }
        if inst.op0_kind() == OpKind::NearBranch64 {
            branches.push((len, inst.near_branch64() as usize));
        }
    }
    if next.next().is_some() {
        return Err(Error);
    }
    if !CACHE {
        bytes = encoder.take_buffer();
    }
    for (end, id) in branches {
        let to = labels.get(id).copied().flatten().ok_or(Error)?;
        let delta = i32::try_from(to as isize - end as isize).map_err(|_| Error)?;
        bytes[end - 4..end].copy_from_slice(&delta.to_le_bytes());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_and_entries_point_to_instruction_boundaries() {
        let mut a = assembler().unwrap();
        let mut first = a.create_label();
        let mut last = a.create_label();
        a.set_label(&mut first).unwrap();
        a.jz(last).unwrap();
        for _ in 0..160 {
            a.nop().unwrap();
        }
        a.set_label(&mut last).unwrap();
        a.jmp(first).unwrap();
        let mut entries = [0, 1, 161];
        let code = local(&a, &mut entries).unwrap();
        assert_eq!(entries, [0, 6, 166]);
        assert_eq!(&code[..6], &[0x0f, 0x84, 160, 0, 0, 0]);
        assert_eq!(&code[166..], &[0xe9, 0x55, 0xff, 0xff, 0xff]);
        assert!(local(&a, &mut [162]).is_err());
        assert!(local(&a, &mut [1, 0]).is_err());
    }

    #[test]
    fn cached_pages_match_independent_encoding_at_every_entry() {
        use iced_x86::code_asm::*;
        let mut a = assembler().unwrap();
        let mut start = a.create_label();
        let mut end = a.create_label();
        a.set_label(&mut start).unwrap();
        for i in 0..256 {
            let disp = match i % 8 {
                0 => 0,
                1 => 127,
                2 => 128,
                3 => 256,
                4 => i32::MAX,
                5 => -129,
                _ => 512 + i * 8,
            };
            // Repeated IP-relative instructions have distinct encodings.
            a.add_instruction(
                Instruction::with2(
                    Code::Mov_r64_rm64,
                    Register::RCX,
                    iced_x86::MemoryOperand::with_base_displ(Register::RIP, 0x20000),
                )
                .unwrap(),
            )
            .unwrap();
            a.mov(rax, qword_ptr(rdi + disp)).unwrap();
            a.mov(qword_ptr(r14 + disp), rax).unwrap();
            a.test(byte_ptr(r13 + disp), 1u32 << (i % 8)).unwrap();
            a.jz(end).unwrap();
            a.mov(rdx, 0x100000000u64 + (i as u64) * 256).unwrap();
            a.and(rdx, rax).unwrap();
            a.jnz(start).unwrap();
        }
        a.set_label(&mut end).unwrap();
        a.ret().unwrap();
        let mut cached: Vec<_> = (0..a.instructions().len()).collect();
        let mut reference = cached.clone();
        let bytes = local(&a, &mut cached).unwrap();
        let expected = body::<false>(&a, &mut reference).unwrap();
        assert_eq!(cached, reference);
        assert_eq!(bytes, expected);
    }

    #[test]
    fn reject_unbound_labels_and_short_displacements() {
        let mut a = assembler().unwrap();
        let label = a.create_label();
        a.jmp(label).unwrap();
        assert!(local(&a, &mut []).is_err());
        assert!(body::<true>(&a, &mut []).is_err());

        let mut a = assembler().unwrap();
        a.set_prefer_short_branch(true);
        let mut label = a.create_label();
        a.set_label(&mut label).unwrap();
        a.jmp(label).unwrap();
        assert!(local(&a, &mut []).is_err());
        assert!(body::<true>(&a, &mut []).is_err());
    }
}
