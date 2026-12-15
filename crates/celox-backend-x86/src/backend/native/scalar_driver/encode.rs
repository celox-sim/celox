//! Encode tiny JIT bodies once, with fixed-width local displacements.
//!
//! All our targets belong to this body. Avoid rebuilding and relaxing
//! an instruction graph on the simulation thread for each new driver.
//! Entry points, like branches, are resolved before the page is executable.

use iced_x86::{Encoder, IcedError, OpKind, code_asm::CodeAssembler};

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

/// Translate sorted instruction indices to offsets in the returned bytes.
/// CodeAssembler uses nonzero instruction IPs as local label IDs.
pub(super) fn local(a: &CodeAssembler, entries: &mut [usize]) -> Result<Vec<u8>, Error> {
    let instructions = a.instructions();
    let mut encoder = Encoder::try_with_capacity(64, instructions.len() * 5)?;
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
        if inst.op0_kind() == OpKind::NearBranch64 {
            let mut branch = *inst;
            branch.set_near_branch64(len as u64);
            let size = encoder.encode(&branch, len as u64)?;
            let offsets = encoder.get_constant_offsets();
            if offsets.immediate_size() != 4 || offsets.immediate_offset() + 4 != size {
                return Err(Error);
            }
            len += size;
            branches.push((len, inst.near_branch64() as usize));
        } else {
            len += encoder.encode(inst, len as u64)?;
        }
    }
    if next.next().is_some() {
        return Err(Error);
    }
    let mut bytes = encoder.take_buffer();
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
    fn reject_unbound_labels_and_short_displacements() {
        let mut a = assembler().unwrap();
        let label = a.create_label();
        a.jmp(label).unwrap();
        assert!(local(&a, &mut []).is_err());

        let mut a = assembler().unwrap();
        a.set_prefer_short_branch(true);
        let mut label = a.create_label();
        a.set_label(&mut label).unwrap();
        a.jmp(label).unwrap();
        assert!(local(&a, &mut []).is_err());
    }
}
