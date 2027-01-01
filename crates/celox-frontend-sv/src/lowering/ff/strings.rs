//! String operations (IEEE 1800-2023 6.16), lowered to calls of the heap
//! helper.
//!
//! A string value is a 32-bit heap handle. Each operation evaluates its
//! operands, calls the helper with a `celox_heap::ops` opcode, and leaves
//! its result in a temporary that the expression then reads. Operations
//! that build a string fill a heap buffer and intern it at the end.

use super::*;
use celox_heap::{containers as heap, ops};
use sv::ir::{Radix, StringOp};

impl Ff<'_, '_> {
    /// The value of string operation `op`, as a temporary.
    pub(super) fn string_call(
        &mut self,
        op: StringOp,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<sv::ir::Expr, sv::AnalyzerError> {
        let mut args = args
            .iter()
            .map(|arg| {
                arg.clone()
                    .ok_or_else(|| unsupported(format!("omitted argument of `{op}`")))
            })
            .collect::<Result<Vec<_>, _>>()?;
        // A format captures each operand at its own type, in order.
        if let StringOp::Format { options } = &op {
            return self.format_string(options, &args);
        }
        if let StringOp::BitSize { elements } = op
            && elements > 1
        {
            return self.fixed_string_array_bits(&args[0], elements);
        }
        if args.iter().any(|arg| self.m.calls(arg)) {
            for (index, arg) in args.iter_mut().enumerate() {
                let context = match op {
                    StringOp::FromBits | StringOp::Concat => None,
                    // A `real` argument, not a string handle (6.16.15); keep
                    // its natural width, signedness, and float precision for
                    // conversion to `f64` below.
                    StringOp::Realtoa => None,
                    StringOp::Itoa(_) if self.m.expr_float_precision(arg).is_some() => None,
                    StringOp::Itoa(_) => Some((32, self.expr_signed(arg))),
                    _ if index == 0 || matches!(op, StringOp::Compare | StringOp::ICompare) => {
                        Some((32, false))
                    }
                    _ if self.m.expr_float_precision(arg).is_some() => None,
                    StringOp::Putc if index == 2 => Some((8, self.expr_signed(arg))),
                    StringOp::Getc | StringOp::Putc | StringOp::Substr => {
                        Some((32, self.expr_signed(arg)))
                    }
                    _ => Some((64, self.expr_signed(arg))),
                };
                *arg = self.heap_operand(arg, context, None)?;
            }
        }
        let (width, signed) = op.result_type();
        let returns_string = op.returns_string();
        let atoreal = op == StringOp::Atoreal;
        let result = match op {
            StringOp::Format { .. } => unreachable!("formatted above"),
            StringOp::Pattern(layout) => {
                let handle = self.handle(&args[0])?;
                let code = match layout {
                    Some(layout) => ops::encode(
                        heap::PATTERN,
                        self.container_parameter(&layout)
                            | if layout.signed {
                                heap::SIGNED_ELEMENTS
                            } else {
                                0
                            },
                    ),
                    None => heap::HANDLE_PATTERN,
                };
                let buffer = self.heap_call(code, &[handle]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::FromBits => {
                if let Some(bytes) = self.const_string_bytes(&args[0])? {
                    if self.frame.is_none() {
                        let (_, name) = self.m.string_literal(bytes);
                        return Ok(sv::ir::Expr::Ident(name));
                    } else if bytes.is_empty() {
                        self.constant64(u64::from(celox_heap::EMPTY_STRING))
                    } else {
                        self.frozen_bytes(&bytes)
                    }
                } else {
                    let buffer = self.heap_call(ops::NEW, &[]);
                    let buffer = self.append_bits(buffer, &args[0])?;
                    self.heap_call(ops::FREEZE, &[buffer])
                }
            }
            StringOp::WildcardKeyText => {
                let key = self.handle(&args[0])?;
                self.heap_call(ops::KEY_DECIMAL, &[key])
            }
            StringOp::FromHandle => {
                self.eval(&args[0], Some((celox_design::HANDLE_WIDTH, false)))?
            }
            StringOp::Concat => {
                let mut buffer = self.heap_call(ops::NEW, &[]);
                for arg in &args {
                    buffer = if self.m.expr_is_string(arg) {
                        let string = self.handle(arg)?;
                        self.heap_call(ops::APPEND, &[buffer, string])
                    } else {
                        self.append_bits(buffer, arg)?
                    };
                }
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::Replicate => {
                let string = self.handle(&args[0])?;
                let count = self.string_int_argument(&args[1], 64, false)?;
                let buffer = self.heap_call(ops::REPLICATE, &[string, count]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::Compare | StringOp::ICompare => {
                let left = self.handle(&args[0])?;
                let right = self.handle(&args[1])?;
                let code = if op == StringOp::Compare {
                    ops::COMPARE
                } else {
                    ops::ICOMPARE
                };
                self.heap_call(code, &[left, right])
            }
            StringOp::Len | StringOp::BitSize { .. } => {
                let string = self.hoist(&args[0])?;
                let raw = self.eval(&string, Some((celox_design::HANDLE_WIDTH, false)))?;
                let handle = self.extend_integer(raw, celox_design::HANDLE_WIDTH, false);
                // An ambiguous conditional keeps matching string elements
                // and gives each differing element the empty string (11.4.11).
                let string = self.zero_if_unknown(handle, raw);
                let bytes = self.heap_call(ops::LEN, &[string]);
                if matches!(op, StringOp::BitSize { .. }) {
                    let shift = self.constant64(3);
                    let bits = self.b.alloc_bit(64, false);
                    self.b
                        .emit(SIRInstruction::Binary(bits, bytes, BinaryOp::Shl, shift));
                    bits
                } else {
                    bytes
                }
            }
            StringOp::Getc => {
                let string = self.handle(&args[0])?;
                // Index formal parameter is 32-bit signed `int` (6.16.3).
                let index = self.string_int_argument(&args[1], 32, true)?;
                self.heap_call(ops::GETC, &[string, index])
            }
            StringOp::Putc => {
                let string = self.handle(&args[0])?;
                // Formal parameters are `int i` and `byte c` (6.16.2).
                let index = self.string_int_argument(&args[1], 32, true)?;
                let character = self.string_int_argument(&args[2], 8, false)?;
                let buffer = self.heap_call(ops::COPY, &[string]);
                let buffer = self.heap_call(ops::PUTC, &[buffer, index, character]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::Substr => {
                let string = self.handle(&args[0])?;
                // Index formal parameters are 32-bit signed `int` (6.16.8).
                let first = self.string_int_argument(&args[1], 32, true)?;
                let last = self.string_int_argument(&args[2], 32, true)?;
                let buffer = self.heap_call(ops::SUBSTR, &[string, first, last]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::ToUpper | StringOp::ToLower => {
                let string = self.handle(&args[0])?;
                let code = if op == StringOp::ToUpper {
                    ops::TO_UPPER
                } else {
                    ops::TO_LOWER
                };
                let buffer = self.heap_call(code, &[string]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::Atoi(radix) => {
                let string = self.handle(&args[0])?;
                let parameter = ops::radix_parameter(radix_value(radix), 0, false);
                self.heap_call(ops::encode(ops::ATOI, parameter), &[string])
            }
            StringOp::Itoa(radix) => {
                // The argument is an `integer` (6.16.11).
                let value = self.string_int_argument(&args[0], 32, false)?;
                let parameter = ops::radix_parameter(radix_value(radix), 32, true);
                let buffer = self.heap_call(ops::encode(ops::ITOA, parameter), &[value]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
            StringOp::Atoreal => {
                let string = self.handle(&args[0])?;
                self.heap_call(ops::ATOREAL, &[string])
            }
            StringOp::Realtoa => {
                // The argument is a `real` (6.16.15); convert integral or
                // `shortreal` operands to `f64` before formatting.
                let arg = self.hoist(&args[0])?;
                let from = self.m.expr_float_precision(&arg);
                let signed = self.expr_signed(&arg);
                let mut arena = SLTNodeArena::new();
                let node = self.expr_slt(&arg, None, &mut arena)?;
                let node = floating::convert(
                    &mut arena,
                    node,
                    from,
                    Some(celox_sir::FloatPrecision::F64),
                    64,
                    signed,
                    true,
                )
                .ok_or_else(|| unsupported("realtoa real conversion"))?;
                let raw = self.lower_slt(&arena, node)?;
                let value = self.extend_integer(raw, 64, false);
                let buffer = self.heap_call(ops::REALTOA, &[value]);
                self.heap_call(ops::FREEZE, &[buffer])
            }
        };
        let value = self.b.alloc_bit(width, false);
        self.b.emit(SIRInstruction::Slice(value, result, 0, width));
        let (temp, name) = self.m.temp("string", width, signed, false);
        if atoreal {
            self.m.variables.get_mut(&temp).unwrap().float = Some(celox_sir::FloatPrecision::F64);
        }
        if returns_string {
            self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::StrRef;
        }
        self.store(temp, SIROffset::Static(0), width, value);
        Ok(sv::ir::Expr::Ident(name))
    }

    /// `value` as the value of string variable `target`: an integral value
    /// such as a string literal becomes its bytes (IEEE 1800-2023 6.16).
    pub(super) fn string_conversion(
        &self,
        target: SourceVarId,
        value: sv::ir::Expr,
    ) -> sv::ir::Expr {
        if self.m.var(target).value_kind == celox_design::ValueKind::StrRef
            && self.m.var(target).array_dims.is_empty()
            && !self.m.expr_is_string(&value)
        {
            sv::ir::Expr::Call {
                callee: sv::ir::Callee::String(StringOp::FromBits),
                args: vec![Some(value)],
                arg_order: Vec::new(),
            }
        } else {
            value
        }
    }

    /// If `expr` is a compile-time known 2-state byte-aligned integral literal
    /// (such as a SystemVerilog string literal), return its NUL-stripped bytes.
    fn const_string_bytes(
        &mut self,
        expr: &sv::ir::Expr,
    ) -> Result<Option<Vec<u8>>, sv::AnalyzerError> {
        if self.m.calls(expr) {
            return Ok(None);
        }
        let mut arena = SLTNodeArena::new();
        let natural = self.expr_slt(expr, None, &mut arena)?;
        let width = celox_slt::get_width(natural, &arena);
        if width.is_multiple_of(8)
            && let SLTNode::Constant(value, mask, _, _) = arena.get(natural)
            && mask.is_zero()
        {
            let bytes = width / 8;
            let mut data = value.to_bytes_le();
            data.resize(bytes, 0);
            data.reverse();
            data.retain(|&b| b != 0);
            return Ok(Some(data));
        }
        Ok(None)
    }

    /// A frozen string of `bytes`. Outside an out-of-line function frame,
    /// constant bytes are interned once at startup into a hidden `StrRef`
    /// slot and loaded directly without any runtime heap call.
    pub(super) fn frozen_bytes(&mut self, bytes: &[u8]) -> RegisterId {
        let stripped: Vec<u8> = bytes.iter().copied().filter(|&b| b != 0).collect();
        if stripped.is_empty() {
            return self.constant64(u64::from(celox_heap::EMPTY_STRING));
        }
        if self.frame.is_none() {
            let (slot, _) = self.m.string_literal(stripped);
            let handle = self.b.alloc_bit(celox_design::HANDLE_WIDTH, false);
            self.b.emit(SIRInstruction::Load(
                handle,
                stable(slot),
                SIROffset::Static(0),
                celox_design::HANDLE_WIDTH,
            ));
            return self.heap_word(handle);
        }
        let buffer = self.heap_call(ops::NEW, &[]);
        let buffer = self.append_bytes(buffer, &stripped);
        self.heap_call(ops::FREEZE, &[buffer])
    }

    fn append_bytes(&mut self, mut buffer: RegisterId, bytes: &[u8]) -> RegisterId {
        for chunk in bytes.chunks(8) {
            let value = chunk
                .iter()
                .fold(0u64, |value, byte| (value << 8) | u64::from(*byte));
            let value = self.constant64(value);
            let count = self.constant64(chunk.len() as u64);
            buffer = self.heap_call(ops::APPEND_BYTES, &[buffer, value, count]);
        }
        buffer
    }

    /// Call the heap helper with `code` and up to three operands.
    pub(super) fn heap_call(&mut self, code: u64, operands: &[RegisterId]) -> RegisterId {
        let arity = celox_sir::extern_abi::HEAP_HELPER_ARGUMENTS;
        let mut args = Vec::with_capacity(arity);
        args.push(self.constant64(code));
        args.extend_from_slice(operands);
        if args.len() < arity {
            args.resize(arity, self.constant64(0));
        }
        let dst = self.b.alloc_bit(64, false);
        self.b.emit(SIRInstruction::ExternCall {
            dst: Some(dst),
            func: celox_sir::extern_abi::HEAP_HELPER_ID,
            args,
        });
        dst
    }

    pub(super) fn constant64(&mut self, value: u64) -> RegisterId {
        self.b.constant_u64(value)
    }

    /// The handle of string `expr`, as a 64-bit operand.
    pub(super) fn handle(&mut self, expr: &sv::ir::Expr) -> Result<RegisterId, sv::AnalyzerError> {
        self.integer_of_width(expr, celox_design::HANDLE_WIDTH, false)
    }

    /// Convert a string method argument to its formal parameter width
    /// (`int` = 32 bits, `byte` = 8 bits), then widen to a 64-bit heap
    /// operand, sign-extending when `sign_extend` is set. Unknown bits read
    /// as zero.
    fn string_int_argument(
        &mut self,
        expr: &sv::ir::Expr,
        width: usize,
        sign_extend: bool,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        let expr = self.hoist(expr)?;
        let value = if let Some(from) = self.m.expr_float_precision(&expr) {
            let mut arena = SLTNodeArena::new();
            let node = self.expr_slt(&expr, None, &mut arena)?;
            let node = floating::convert(&mut arena, node, Some(from), None, width, true, true)
                .ok_or_else(|| unsupported("string method real argument conversion"))?;
            self.lower_slt(&arena, node)?
        } else {
            // Evaluate with the argument's own signedness (assignment-like
            // conversion to the formal width) so narrower unsigned values
            // zero-extend rather than sign-extending.
            let expr_signed = self.expr_signed(&expr);
            self.eval(&expr, Some((width, expr_signed)))?
        };
        let word = self.extend_integer(value, width, sign_extend);
        if sign_extend && width < 64 {
            // Explicitly sign-extend from `width` to 64 bits so backends
            // where `UnaryOp::Ident` does not sign-extend (e.g. native x86)
            // still pass a signed `i64` to the heap op.
            let shift = self.constant64((64 - width) as u64);
            let shifted = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Binary(shifted, word, BinaryOp::Shl, shift));
            let extended = self.b.alloc_bit(64, false);
            self.b.emit(SIRInstruction::Binary(
                extended,
                shifted,
                BinaryOp::Sar,
                shift,
            ));
            return Ok(extended);
        }
        Ok(word)
    }

    /// `expr` converted to `width` bits, then extended to a 64-bit operand.
    /// Unknown bits read as zero.
    pub(super) fn integer_of_width(
        &mut self,
        expr: &sv::ir::Expr,
        width: usize,
        signed: bool,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        let expr = self.hoist(expr)?;
        let value = self.eval(&expr, Some((width, signed)))?;
        Ok(self.extend_integer(value, width, signed))
    }

    fn extend_integer(&mut self, value: RegisterId, width: usize, signed: bool) -> RegisterId {
        let known = if self.b.register(&value) == &(RegisterType::Bit { width, signed }) {
            value
        } else {
            let known = self.b.alloc_bit(width, signed);
            self.b
                .emit(SIRInstruction::Unary(known, UnaryOp::ToTwoState, value));
            known
        };
        self.heap_word(known)
    }

    /// Heap operands are unsigned words. Narrower integers extend with
    /// the operand's signedness.
    pub(super) fn heap_word(&mut self, value: RegisterId) -> RegisterId {
        if matches!(
            self.b.register(&value),
            RegisterType::Bit {
                width: 64,
                signed: false
            }
        ) {
            return value;
        }
        let operand = self.b.alloc_bit(64, false);
        self.b
            .emit(SIRInstruction::Unary(operand, UnaryOp::Ident, value));
        operand
    }

    /// `buffer` extended by the bytes of integral `expr`, most significant
    /// first.
    fn append_bits(
        &mut self,
        mut buffer: RegisterId,
        expr: &sv::ir::Expr,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        let expr = self.hoist(expr)?;
        // A width query must not emit a second copy of the expression.
        let mut arena = SLTNodeArena::new();
        let natural = self.expr_slt(&expr, None, &mut arena)?;
        let width = celox_slt::get_width(natural, &arena);
        let bytes = width.div_ceil(8);
        // String literals already contain the bytes that the heap wants.
        // Preserve leading zero bytes and leave context-sized values and
        // unknowns to the ordinary conversion below.
        if width.is_multiple_of(8)
            && let SLTNode::Constant(value, mask, _, _) = arena.get(natural)
            && mask.is_zero()
        {
            let mut data = value.to_bytes_le();
            data.resize(bytes, 0);
            data.reverse();
            return Ok(self.append_bytes(buffer, &data));
        }
        // Evaluate at the operand's own width, then pad on the left
        // with zeroes to complete a byte, even for signed values (6.16).
        let value = self.lower_slt(&arena, natural)?;
        let known = self.b.alloc_bit(width, false);
        self.b
            .emit(SIRInstruction::Unary(known, UnaryOp::ToTwoState, value));
        let known = self.zero_extended(known, width, bytes * 8);
        let mut first = 0;
        while first < bytes {
            let count = (bytes - first).min(8);
            let lsb = (bytes - first - count) * 8;
            let chunk = self.b.alloc_bit(count * 8, false);
            self.b
                .emit(SIRInstruction::Slice(chunk, known, lsb, count * 8));
            let operand = self.heap_word(chunk);
            let count_register = self.constant64(count as u64);
            buffer = self.heap_call(ops::APPEND_BYTES, &[buffer, operand, count_register]);
            first += count;
        }
        Ok(buffer)
    }
}

fn radix_value(radix: Radix) -> u32 {
    match radix {
        Radix::Binary => 2,
        Radix::Octal => 8,
        Radix::Decimal => 10,
        Radix::Hexadecimal => 16,
    }
}
