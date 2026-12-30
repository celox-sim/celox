//! Heap operations for a process which owns the state-header heap for
//! its entire activation. Use the same immutable handles and key rules
//! as the direct evaluator.
use super::*;
use celox_heap::{containers as heap, ops::encode};

impl Compiler<'_> {
    fn heap_call(
        &mut self,
        layout: u64,
        op: u64,
        handle: RegisterId,
        key: RegisterId,
        arg: RegisterId,
    ) -> RegisterId {
        let code = self.b.alloc_bit(64, false);
        self.b.emit(I::Imm(code, SIRValue::new(encode(op, layout))));
        let result = self.b.alloc_bit(64, false);
        self.b.emit(I::ExternCall {
            func: celox_sir::extern_abi::HEAP_HELPER_ID,
            args: vec![code, handle, key, arg],
            dst: Some(result),
        });
        result
    }

    // The direct evaluator interns at execution time. The same literal
    // may receive different handles after a checkpoint is restored or
    // when the image is loaded into another simulation.
    pub(super) fn string_literal(&mut self, bytes: &[u8]) -> Option<RegisterId> {
        // NEW and FREEZE pad to the heap ABI's arity. Each APPEND_BYTES
        // takes two constants, an opcode and a call. Slice the final handle.
        let remaining = MAX_EXPR_INSTRUCTIONS.checked_sub(self.b.built().instructions + 10)?;
        if !self.flow.heap_access
            || !self.active.is_empty()
            || bytes.len().div_ceil(8) > remaining / 4
        {
            return None;
        }
        let handle = celox_frontend_core::memory_file::lowering::frozen_bytes(&mut self.b, bytes);
        let result = self.b.alloc_bit(celox_design::HANDLE_WIDTH, false);
        self.b
            .emit(I::Slice(result, handle, 0, celox_design::HANDLE_WIDTH));
        Some(result)
    }

    // The heap ABI passes an unsigned word per plane. Keep X separate
    // from Z even for a narrow element and zero the unused high bits.
    fn heap_words(&mut self, arg: &Expr) -> Option<[RegisterId; 2]> {
        if !(1..=64).contains(&arg.width) {
            return None;
        }
        let value = self.expr(arg)?;
        let logic = matches!(
            self.b.register(&value),
            celox_sir::RegisterType::Logic { .. }
        );
        let word = if arg.width < 64 {
            let zero = self.b.alloc_bit(64 - arg.width, false);
            self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
            let padded = self.reg(64, logic);
            self.b.emit(I::Concat(padded, vec![zero, value]));
            padded
        } else {
            value
        };
        if !logic {
            let mask = self.b.alloc_bit(64, false);
            self.b.emit(I::Imm(mask, SIRValue::new(0u8)));
            return Some([word, mask]);
        }
        let both = self.b.alloc_bit(128, false);
        self.b.emit(I::Unary(both, UnaryOp::ToPlanes, word));
        Some([0, 64].map(|start| {
            let plane = self.b.alloc_bit(64, false);
            self.b.emit(I::Slice(plane, both, start, 64));
            plane
        }))
    }

    fn heap_slot(&self, receiver: &Expr) -> Option<usize> {
        let Op::Read(i) = receiver.op else {
            return None;
        };
        (self.flow.heap_access
            && (1..=64).contains(&receiver.width)
            && !(self.layout.four_state && self.layout.is_4states[&self.source.addresses[i]]))
            .then_some(i)
    }

    pub(super) fn exists(
        &mut self,
        layout: u64,
        args: &[Expr],
        width: usize,
    ) -> Option<RegisterId> {
        let [receiver, index] = args else {
            return None;
        };
        self.heap_slot(receiver)?;
        if width > 64 {
            return None;
        }
        let [key, invalid] = self.heap_words(index)?;
        let [handle, _] = self.heap_words(receiver)?;
        // An unknown key never exists, even when clearing its masked bits
        // would produce a valid key. Do not look it up in the heap.
        let zero = self.b.alloc_bit(64, false);
        self.b.emit(I::Imm(zero, SIRValue::new(0u8)));
        let valid = self.b.alloc_bit(1, false);
        self.b.emit(I::Binary(valid, invalid, BinaryOp::Eq, zero));
        let lookup = self.b.new_block();
        let raw = self.b.alloc_bit(64, false);
        let end = self.b.new_block_with(vec![raw]);
        self.b.seal_block(Term::Branch {
            cond: valid,
            true_block: (lookup, vec![]),
            false_block: (end, vec![zero]),
        });
        self.b.switch_to_block(lookup);
        let found = self.heap_call(layout, heap::EXISTS, handle, key, zero);
        self.b.seal_block(Term::Jump(end, vec![found]));
        self.b.switch_to_block(end);
        let result = self.reg(width, false);
        self.b.emit(I::Slice(result, raw, 0, width));
        Some(result)
    }

    pub(super) fn element(
        &mut self,
        layout: u64,
        args: &[Expr],
        width: usize,
    ) -> Option<RegisterId> {
        let [receiver, index] = args else {
            return None;
        };
        self.heap_slot(receiver)?;
        if width > 64 {
            return None;
        }
        let [key, invalid] = self.heap_words(index)?;
        let [handle, _] = self.heap_words(receiver)?;
        let bits = self.heap_call(layout, heap::GET, handle, key, invalid);
        let value = if self.layout.four_state {
            let mask = self.heap_call(layout, heap::GET_MASK, handle, key, invalid);
            let planes = self.b.alloc_bit(128, false);
            self.b.emit(I::Concat(planes, vec![mask, bits]));
            let value = self.b.alloc_logic(64);
            self.b.emit(I::Unary(value, UnaryOp::FromPlanes, planes));
            value
        } else {
            bits
        };
        let result = self.reg(width, true);
        self.b.emit(I::Slice(result, value, 0, width));
        Some(result)
    }

    pub(super) fn set_element(&mut self, layout: u64, args: &[Expr]) -> Option<()> {
        let [receiver, index, data] = args else {
            return None;
        };
        let dst = self.dest(self.heap_slot(receiver)?)?;
        // Sample both arguments before inspecting the key or loading
        // the receiver. An invalid key must leave the handle untouched.
        let [key, invalid] = self.heap_words(index)?;
        let [bits, mask] = self.heap_words(data)?;
        let write = self.b.new_block();
        let next = self.b.new_block();
        let skip = self.b.alloc_bit(1, false);
        self.b.emit(I::Unary(skip, UnaryOp::Or, invalid));
        self.b.seal_block(Term::Branch {
            cond: skip,
            true_block: (next, vec![]),
            false_block: (write, vec![]),
        });
        self.b.switch_to_block(write);
        let [handle, _] = self.heap_words(receiver)?;
        let updated = if self.layout.four_state {
            let new = self.heap_call(layout, heap::SET, handle, key, bits);
            self.heap_call(layout, heap::SET_MASK, new, key, mask)
        } else {
            self.heap_call(layout, heap::SET_KNOWN, handle, key, bits)
        };
        let result = self.b.alloc_bit(receiver.width, false);
        self.b.emit(I::Slice(result, updated, 0, receiver.width));
        self.store(dst, result)?;
        self.b.seal_block(Term::Jump(next, vec![]));
        self.b.switch_to_block(next);
        Some(())
    }
}
