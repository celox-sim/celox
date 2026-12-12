//! Lower testbench expressions into the same SIR operations as HDL processes.
//! Widths remain explicit through native instruction selection, including
//! values wider than a host register. Strings use the existing heap ABI.
use crate::{ExprBytecode, ExprOpcode, StateLocation, TestbenchOperator as Op};
use celox_design::{BinaryOp, UnaryOp};
use celox_sir::{
    RegisterId, RegisterType, SIRBuilder, SIRInstruction as Inst, SIROffset, SIRTerminator,
    SIRValue,
};
use num_bigint::BigUint;

#[derive(Clone, Copy, Debug)]
pub struct Value {
    pub register: RegisterId,
    pub string: bool,
}

/// In a four-state build, values that can hold unknown bits live in logic
/// registers, as the HDL's do: loads of four-state storage, constants with
/// unknown bits and every result computed from one. Everything else, and
/// everything in a two-state build, uses bit registers.
pub struct Expressions<'a, A> {
    pub builder: &'a mut SIRBuilder<A>,
    pub four_state: bool,
    /// Whether loads of this storage keep its unknown bits: false for every
    /// address in a two-state build.
    pub logic: &'a dyn Fn(&A) -> bool,
}
impl<A: Clone> Expressions<'_, A> {
    fn bits(&mut self, width: usize, value: impl Into<BigUint>) -> Value {
        let register = self.builder.alloc_bit(width.max(1), false);
        self.builder.emit(Inst::Imm(register, SIRValue::new(value)));
        Value {
            register,
            string: false,
        }
    }
    /// A `width`-bit register for a result computed from `operands`: a logic
    /// register when one of them is.
    fn alloc(&mut self, width: usize, signed: bool, operands: &[RegisterId]) -> RegisterId {
        if operands.iter().any(|operand| self.is_logic(operand)) {
            self.builder.alloc_logic(width.max(1))
        } else {
            self.builder.alloc_bit(width.max(1), signed)
        }
    }
    fn is_logic(&self, register: &RegisterId) -> bool {
        matches!(self.builder.register(register), RegisterType::Logic { .. })
    }
    /// The truth of `value` as a condition: a value with no known one bit is
    /// false, whatever its unknown bits (IEEE 1800-2023 12.4).
    pub fn condition(&mut self, value: RegisterId) -> RegisterId {
        if !self.is_logic(&value) {
            return value;
        }
        let any = self.builder.alloc_logic(1);
        self.builder.emit(Inst::Unary(any, UnaryOp::Or, value));
        let known = self.builder.alloc_bit(1, false);
        self.builder
            .emit(Inst::Unary(known, UnaryOp::ToTwoState, any));
        known
    }
    /// `value` with its unknown bits read as 0.
    fn two_state(&mut self, value: Value) -> Value {
        if !self.is_logic(&value.register) {
            return value;
        }
        let width = self.builder.register(&value.register).width();
        let register = self.builder.alloc_bit(width, false);
        self.builder
            .emit(Inst::Unary(register, UnaryOp::ToTwoState, value.register));
        Value { register, ..value }
    }
    fn index_offset(
        &mut self,
        base: Value,
        coordinate: Value,
        first: usize,
        end: usize,
        stride: usize,
    ) -> Value {
        let known = self.two_state(coordinate);
        let coordinate_width = self.builder.register(&known.register).width().max(64);
        let extended = self.unary(UnaryOp::Ident, known, coordinate_width, false);
        let first = self.bits(coordinate_width, first as u64);
        let end = self.bits(coordinate_width, end as u64);
        let above_first = self.binary(BinaryOp::GeU, extended, first, 1);
        let below_end = self.binary(BinaryOp::LtU, extended, end, 1);
        let mut valid = self.binary(BinaryOp::And, above_first, below_end, 1);
        if self.is_logic(&coordinate.register) {
            let fully_known = self.builder.alloc_bit(1, false);
            self.builder.emit(Inst::Binary(
                fully_known,
                coordinate.register,
                BinaryOp::EqCase,
                known.register,
            ));
            valid = self.binary(
                BinaryOp::And,
                valid,
                Value {
                    register: fully_known,
                    string: false,
                },
                1,
            );
        }
        let invalid = self.bits(64, u64::MAX);
        let base_valid = self.binary(BinaryOp::Ne, base, invalid, 1);
        let valid = self.binary(BinaryOp::And, valid, base_valid, 1);
        let delta = self.binary(BinaryOp::Sub, extended, first, coordinate_width);
        let delta = self.unary(UnaryOp::Ident, delta, 64, false);
        let stride = self.bits(64, stride as u64);
        let term = self.binary(BinaryOp::Mul, delta, stride, 64);
        let offset = self.binary(BinaryOp::Add, base, term, 64);
        let offset_fits = self.binary(BinaryOp::GeU, offset, base, 1);
        let valid = self.binary(BinaryOp::And, valid, offset_fits, 1);
        let register = self.builder.alloc_bit(64, false);
        self.builder.emit(Inst::Mux(
            register,
            valid.register,
            offset.register,
            invalid.register,
        ));
        Value {
            register,
            string: false,
        }
    }

    fn mux(&mut self, condition: Value, yes: Value, no: Value, width: usize) -> Value {
        let register = self.alloc(width, false, &[yes.register, no.register]);
        self.builder.emit(Inst::Mux(
            register,
            condition.register,
            yes.register,
            no.register,
        ));
        Value {
            register,
            string: false,
        }
    }

    fn slice(&mut self, value: Value, offset: usize, width: usize) -> Value {
        let register = self.alloc(width, false, &[value.register]);
        self.builder
            .emit(Inst::Slice(register, value.register, offset, width));
        Value {
            register,
            string: false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn array_slice_window(
        &mut self,
        base: Value,
        anchor: Value,
        size: usize,
        count: usize,
        stride: usize,
        subtract: usize,
        step: usize,
        signed: bool,
    ) -> Value {
        let known = self.two_state(anchor);
        let anchor_width = self.builder.register(&known.register).width();
        // Keep room for end points just past the signed or unsigned anchor.
        let wide = anchor_width.max(64) + 2;
        let anchor_bits = self.resize(known, anchor_width, wide, signed);
        let zero = self.bits(wide, 0u8);
        let limit = self.bits(wide, size as u64);
        let count = self.bits(wide, count as u64);

        // Bound the step index before multiplication, including negative
        // indices, whose entire stepped slice is outside the dimension.
        let (start, step_valid) = if step == 1 {
            let subtract = self.bits(wide, subtract as u64);
            (
                self.binary(BinaryOp::Sub, anchor_bits, subtract, wide),
                None,
            )
        } else {
            let limit = self.bits(wide, size.div_ceil(step) as u64);
            let valid = self.binary(BinaryOp::LtU, anchor_bits, limit, 1);
            let anchor = self.mux(valid, anchor_bits, zero, wide);
            let step = self.bits(wide, step as u64);
            (self.binary(BinaryOp::Mul, anchor, step, wide), Some(valid))
        };
        let end = self.binary(BinaryOp::Add, start, count, wide);
        let before_end = self.binary(BinaryOp::LtS, start, limit, 1);
        let after_start = self.binary(BinaryOp::GtS, end, zero, 1);
        let mut valid = self.binary(BinaryOp::And, before_end, after_start, 1);
        if let Some(step_valid) = step_valid {
            valid = self.binary(BinaryOp::And, valid, step_valid, 1);
        }
        if self.is_logic(&anchor.register) {
            let known = self.binary(BinaryOp::EqCase, anchor, known, 1);
            let known = self.two_state(known);
            valid = self.binary(BinaryOp::And, valid, known, 1);
        }
        let invalid_base = self.bits(64, u64::MAX);
        let base_valid = self.binary(BinaryOp::Ne, base, invalid_base, 1);
        let valid = self.binary(BinaryOp::And, valid, base_valid, 1);

        let left = self.binary(BinaryOp::LtS, start, zero, 1);
        let right = self.binary(BinaryOp::GtS, end, limit, 1);
        let first = self.mux(left, zero, start, wide);
        let last = self.mux(right, limit, end, wide);
        let skipped = self.binary(BinaryOp::Sub, first, start, wide);
        let overlap = self.binary(BinaryOp::Sub, last, first, wide);
        let scale = self.bits(64, stride as u64);
        let first = self.slice(first, 0, 64);
        let first = self.binary(BinaryOp::Mul, first, scale, 64);
        let offset = self.binary(BinaryOp::Add, base, first, 64);
        let skipped = self.slice(skipped, 0, 64);
        let skipped = self.binary(BinaryOp::Mul, skipped, scale, 64);
        let overlap = self.slice(overlap, 0, 64);
        let overlap = self.binary(BinaryOp::Mul, overlap, scale, 64);
        let register = self.builder.alloc_bit(3 * 64, false);
        self.builder.emit(Inst::Concat(
            register,
            vec![overlap.register, skipped.register, offset.register],
        ));
        let empty = self.bits(3 * 64, 0u8);
        self.mux(
            valid,
            Value {
                register,
                string: false,
            },
            empty,
            3 * 64,
        )
    }

    fn load_array_slice(
        &mut self,
        location: &StateLocation<A>,
        offset: Value,
        source_width: usize,
        element_width: usize,
        width: usize,
    ) -> Value {
        let zero = self.bits(64, 0u8);
        let width_bits = self.bits(64, width as u64);
        let (offset, skip, overlap) = if self.builder.register(&offset.register).width() == 3 * 64 {
            (
                self.slice(offset, 0, 64),
                self.slice(offset, 64, 64),
                self.slice(offset, 128, 64),
            )
        } else {
            let limit = self.bits(
                64,
                source_width
                    .checked_sub(width)
                    .map_or(0, |max| max as u64 + 1),
            );
            let valid = self.binary(BinaryOp::LtU, offset, limit, 1);
            (offset, zero, self.mux(valid, width_bits, zero, 64))
        };
        let valid = self.binary(BinaryOp::Ne, overlap, zero, 1);
        let present = self.builder.new_block();
        let absent = self.builder.new_block();
        let result = self.load(location, width);
        let join = self.builder.new_block_with(vec![result]);
        self.builder.seal_block(SIRTerminator::Branch {
            cond: valid.register,
            true_block: (present, vec![]),
            false_block: (absent, vec![]),
        });
        self.builder.switch_to_block(present);
        // Load a full run inside this row, then align its overlap with the
        // result. A slice that crosses the right edge backs up the load.
        let end = self.binary(BinaryOp::Add, skip, overlap, 64);
        let backtrack = self.binary(BinaryOp::Sub, width_bits, end, 64);
        let offset = self.binary(BinaryOp::Sub, offset, backtrack, 64);
        let base = self.bits(64, (location.byte_offset * 8) as u64);
        let offset = self.binary(BinaryOp::Add, offset, base, 64);
        let stride = self.bits(64, element_width as u64);
        let index = self.binary(BinaryOp::DivU, offset, stride, 64);
        let loaded = self.load(location, width);
        self.builder.emit(Inst::Load(
            loaded,
            location.address.clone(),
            SIROffset::ElementRun {
                index: index.register,
                element_width,
            },
            width,
        ));
        let loaded = self.align_array_slice(
            Value {
                register: loaded,
                string: false,
            },
            backtrack,
            skip,
            width,
        );
        self.builder
            .seal_block(SIRTerminator::Jump(join, vec![loaded.register]));
        self.builder.switch_to_block(absent);
        let invalid = if self.is_logic(&result) {
            let ones = (BigUint::from(1u8) << width) - BigUint::from(1u8);
            let invalid = self.builder.alloc_logic(width);
            self.builder.emit(Inst::Imm(
                invalid,
                SIRValue::new_four_state(ones.clone(), ones),
            ));
            invalid
        } else {
            self.bits(width, 0u8).register
        };
        self.builder
            .seal_block(SIRTerminator::Jump(join, vec![invalid]));
        self.builder.switch_to_block(join);
        Value {
            register: result,
            string: false,
        }
    }

    fn align_array_slice(
        &mut self,
        loaded: Value,
        right: Value,
        left: Value,
        width: usize,
    ) -> Value {
        if !self.is_logic(&loaded.register) {
            let value = self.binary(BinaryOp::Shr, loaded, right, width);
            return self.binary(BinaryOp::Shl, value, left, width);
        }

        // Align the planes independently so in-range Z stays Z.
        let plane_width = width.next_multiple_of(64);
        let wide = self.unary(UnaryOp::Ident, loaded, plane_width, false);
        let planes = self.builder.alloc_bit(plane_width * 2, false);
        self.builder
            .emit(Inst::Unary(planes, UnaryOp::ToPlanes, wide.register));
        let planes = Value {
            register: planes,
            string: false,
        };
        let ones = self.bits(plane_width, (BigUint::from(1u8) << width) - 1u8);
        let align = |value, this: &mut Self| {
            let value = this.binary(BinaryOp::Shr, value, right, plane_width);
            this.binary(BinaryOp::Shl, value, left, plane_width)
        };
        let inside = align(ones, self);
        let outside = self.binary(BinaryOp::Xor, ones, inside, plane_width);
        let value = self.slice(planes, 0, plane_width);
        let mask = self.slice(planes, plane_width, plane_width);
        let value = align(value, self);
        let mask = align(mask, self);
        let value = self.binary(BinaryOp::Or, value, outside, plane_width);
        let mask = self.binary(BinaryOp::Or, mask, outside, plane_width);
        let planes = self.builder.alloc_bit(plane_width * 2, false);
        self.builder
            .emit(Inst::Concat(planes, vec![mask.register, value.register]));
        let result = self.builder.alloc_logic(plane_width);
        self.builder
            .emit(Inst::Unary(result, UnaryOp::FromPlanes, planes));
        self.slice(
            Value {
                register: result,
                string: false,
            },
            0,
            width,
        )
    }

    fn load(&mut self, location: &StateLocation<A>, width: usize) -> RegisterId {
        if (self.logic)(&location.address) {
            self.builder.alloc_logic(width.max(1))
        } else {
            self.builder.alloc_bit(width.max(1), false)
        }
    }
    fn unary(&mut self, op: UnaryOp, value: Value, width: usize, signed: bool) -> Value {
        let register = self.alloc(width, signed, &[value.register]);
        if op == UnaryOp::Ident && width < self.builder.register(&value.register).width() {
            self.builder
                .emit(Inst::Slice(register, value.register, 0, width.max(1)));
        } else {
            self.builder.emit(Inst::Unary(register, op, value.register));
        }
        Value {
            register,
            string: false,
        }
    }
    fn binary(&mut self, op: BinaryOp, lhs: Value, rhs: Value, width: usize) -> Value {
        let register = self.alloc(width, false, &[lhs.register, rhs.register]);
        self.builder
            .emit(Inst::Binary(register, lhs.register, op, rhs.register));
        Value {
            register,
            string: false,
        }
    }
    fn resize(&mut self, value: Value, source: usize, target: usize, signed: bool) -> Value {
        if target == 0 {
            return self.bits(1, 0u8);
        }
        if source == 0 {
            let value = self.unary(UnaryOp::Ident, value, 1, false);
            let value = self.unary(UnaryOp::Ident, value, target, false);
            return self.unary(UnaryOp::Minus, value, target, false);
        }
        let value = self.unary(UnaryOp::Ident, value, source, signed);
        let value = self.unary(UnaryOp::Ident, value, target, false);
        if signed && target > source {
            let shift = self.bits(64, (target - source) as u64);
            let value = self.binary(BinaryOp::Shl, value, shift, target);
            self.binary(BinaryOp::Sar, value, shift, target)
        } else {
            value
        }
    }
    fn heap(&mut self, operation: u64, args: &[Value]) -> Value {
        let op = self.bits(64, operation);
        let zero = self.bits(64, 0u8);
        let mut inputs = vec![op.register];
        inputs.extend(args.iter().map(|arg| arg.register));
        inputs.resize(4, zero.register);
        let register = self.builder.alloc_bit(64, false);
        self.builder.emit(Inst::ExternCall {
            dst: Some(register),
            func: celox_sir::extern_abi::HEAP_HELPER_ID,
            args: inputs,
        });
        Value {
            register,
            string: true,
        }
    }
    /// Whether both arms of a conditional can be evaluated and combined, as
    /// an unknown condition requires (IEEE 1800-2023 11.4.11), even when the
    /// condition is known: they write nothing, are not strings and load no
    /// unchecked dynamic address. Other arms run as the condition's known
    /// bits select, so an unknown condition runs the second one.
    fn selectable(code: &[ExprOpcode<StateLocation<A>>]) -> bool {
        !code.iter().any(|op| {
            matches!(
                op,
                ExprOpcode::StoreU64 { .. }
                    | ExprOpcode::StoreString { .. }
                    | ExprOpcode::ConstString(_)
                    | ExprOpcode::LoadString { .. }
                    | ExprOpcode::LoadIndexed { .. }
                    | ExprOpcode::LoadArraySlice { .. }
            )
        })
    }
    fn pop(stack: &mut Vec<Value>) -> Result<Value, String> {
        stack
            .pop()
            .ok_or_else(|| "testbench expression stack underflow".into())
    }
    pub fn compile(
        &mut self,
        expression: &ExprBytecode<StateLocation<A>>,
    ) -> Result<Value, String> {
        let mut stack = Vec::new();
        self.block(expression.ops(), &mut stack)?;
        if stack.len() != 1 {
            return Err("testbench expression must produce one value".into());
        }
        let value = Self::pop(&mut stack)?;
        if value.string {
            let width = self.builder.register(&value.register).width();
            let mut value = self.resize(value, width, celox_design::HANDLE_WIDTH, false);
            value.string = true;
            Ok(value)
        } else {
            Ok(value)
        }
    }
    fn block(
        &mut self,
        code: &[ExprOpcode<StateLocation<A>>],
        stack: &mut Vec<Value>,
    ) -> Result<(), String> {
        let mut cursor = 0;
        while cursor < code.len() {
            let instruction = &code[cursor];
            cursor += 1;
            let value = match instruction {
                ExprOpcode::ConstU64(value) => self.bits(64, *value),
                ExprOpcode::ConstWide(value) => {
                    self.bits((value.bits() as usize).max(65), value.clone())
                }
                ExprOpcode::ConstLogic {
                    payload,
                    mask,
                    width,
                } => {
                    if self.four_state {
                        let register = self.builder.alloc_logic((*width).max(1));
                        self.builder.emit(Inst::Imm(
                            register,
                            SIRValue::new_four_state(payload.clone(), mask.clone()),
                        ));
                        Value {
                            register,
                            string: false,
                        }
                    } else {
                        self.bits(*width, payload ^ (payload & mask))
                    }
                }
                ExprOpcode::IsUnknown => {
                    let value = Self::pop(stack)?;
                    let known = self.two_state(value);
                    let register = self.builder.alloc_bit(1, false);
                    self.builder.emit(Inst::Binary(
                        register,
                        value.register,
                        BinaryOp::NeCase,
                        known.register,
                    ));
                    Value {
                        register,
                        string: false,
                    }
                }
                ExprOpcode::ToTwoState => {
                    let value = Self::pop(stack)?;
                    self.two_state(value)
                }
                ExprOpcode::LoadU64 {
                    location,
                    byte_size,
                    mask,
                } => {
                    let register = self.load(location, byte_size * 8);
                    self.builder.emit(Inst::Load(
                        register,
                        location.address.clone(),
                        SIROffset::Static(location.byte_offset * 8),
                        byte_size * 8,
                    ));
                    let value = Value {
                        register,
                        string: false,
                    };
                    let width = mask.trailing_ones() as usize;
                    if self.is_logic(&register) && mask.count_ones() as usize == width {
                        // Keep the low bits by moving them, not with a
                        // four-state AND, which reads a Z bit as X.
                        let value = self.unary(UnaryOp::Ident, value, width.max(1), false);
                        self.unary(UnaryOp::Ident, value, 64, false)
                    } else {
                        let mask = self.bits(64, *mask);
                        self.binary(BinaryOp::And, value, mask, 64)
                    }
                }
                ExprOpcode::LoadWide {
                    location, width, ..
                } => {
                    let register = self.load(location, *width);
                    self.builder.emit(Inst::Load(
                        register,
                        location.address.clone(),
                        SIROffset::Static(location.byte_offset * 8),
                        *width,
                    ));
                    Value {
                        register,
                        string: false,
                    }
                }
                ExprOpcode::BinOp(op) => {
                    let rhs = Self::pop(stack)?;
                    let lhs = Self::pop(stack)?;
                    let width = self
                        .builder
                        .register(&lhs.register)
                        .width()
                        .max(self.builder.register(&rhs.register).width());
                    // A selection keeps its low bits with a constant mask.
                    // Move them instead, as a four-state AND reads a Z bit
                    // as X.
                    let selected = match code.get(cursor.wrapping_sub(2)) {
                        Some(ExprOpcode::ConstU64(mask))
                            if *op == Op::BitAnd
                                && self.is_logic(&lhs.register)
                                && mask.count_ones() == mask.trailing_ones() =>
                        {
                            Some(mask.trailing_ones() as usize)
                        }
                        _ => None,
                    };
                    match selected {
                        Some(bits) => {
                            let value = self.unary(UnaryOp::Ident, lhs, bits.max(1), false);
                            self.unary(UnaryOp::Ident, value, width, false)
                        }
                        None => self.operation(*op, lhs, rhs, width, width, width, false, false)?,
                    }
                }
                ExprOpcode::TypedBinOp {
                    op,
                    lhs_width,
                    rhs_width,
                    result_width,
                    lhs_signed,
                    rhs_signed,
                } => {
                    let rhs = Self::pop(stack)?;
                    let lhs = Self::pop(stack)?;
                    self.operation(
                        *op,
                        lhs,
                        rhs,
                        *lhs_width,
                        *rhs_width,
                        *result_width,
                        *lhs_signed,
                        *rhs_signed,
                    )?
                }
                ExprOpcode::TypedUnary {
                    op,
                    operand_width,
                    result_width,
                } => {
                    let operand = Self::pop(stack)?;
                    let operand = self.resize(operand, *operand_width, *operand_width, false);
                    let (op, invert) = match op {
                        Op::Add => (UnaryOp::Ident, false),
                        Op::Sub => (UnaryOp::Minus, false),
                        Op::LogicNot => (UnaryOp::LogicNot, false),
                        Op::BitNot => (UnaryOp::BitNot, false),
                        Op::BitAnd => (UnaryOp::And, false),
                        Op::BitNand => (UnaryOp::And, true),
                        Op::BitOr => (UnaryOp::Or, false),
                        Op::BitNor => (UnaryOp::Or, true),
                        Op::BitXor => (UnaryOp::Xor, false),
                        Op::BitXnor => (UnaryOp::Xor, true),
                        _ => return Err("invalid testbench unary operator".into()),
                    };
                    let value = self.unary(op, operand, *result_width, false);
                    if invert {
                        self.unary(UnaryOp::LogicNot, value, 1, false)
                    } else {
                        value
                    }
                }
                ExprOpcode::FloatBinary { op, precision } => {
                    let rhs = Self::pop(stack)?;
                    let lhs = Self::pop(stack)?;
                    let lhs = self.resize(lhs, precision.width(), precision.width(), false);
                    let rhs = self.resize(rhs, precision.width(), precision.width(), false);
                    let op = BinaryOp::Float {
                        op: *op,
                        precision: *precision,
                    };
                    let width = match op {
                        BinaryOp::Float {
                            op:
                                celox_design::FloatBinaryOp::Eq
                                | celox_design::FloatBinaryOp::Ne
                                | celox_design::FloatBinaryOp::Lt
                                | celox_design::FloatBinaryOp::Le
                                | celox_design::FloatBinaryOp::Gt
                                | celox_design::FloatBinaryOp::Ge,
                            ..
                        } => 1,
                        _ => precision.width(),
                    };
                    self.binary(op, lhs, rhs, width)
                }
                ExprOpcode::FloatUnary { op, precision } => {
                    let value = Self::pop(stack)?;
                    let input_width = match op {
                        celox_design::FloatUnaryOp::FromSigned { width }
                        | celox_design::FloatUnaryOp::FromUnsigned { width } => *width,
                        _ => precision.width(),
                    };
                    let value = self.resize(value, input_width, input_width, false);
                    let op = UnaryOp::Float {
                        op: *op,
                        precision: *precision,
                    };
                    self.unary(op, value, op.result_width(precision.width()), false)
                }
                ExprOpcode::Resize {
                    source_width,
                    target_width,
                    signed,
                } => {
                    let value = Self::pop(stack)?;
                    self.resize(value, *source_width, *target_width, *signed)
                }
                ExprOpcode::ConcatPart {
                    part_width,
                    result_width,
                } => {
                    let rhs = Self::pop(stack)?;
                    let lhs = Self::pop(stack)?;
                    if *part_width >= *result_width {
                        self.resize(rhs, *part_width, *result_width, false)
                    } else {
                        let rhs = self.resize(rhs, *part_width, *part_width, false);
                        let lhs = self.resize(
                            lhs,
                            self.builder.register(&lhs.register).width(),
                            result_width - part_width,
                            false,
                        );
                        let register =
                            self.alloc(*result_width, false, &[lhs.register, rhs.register]);
                        self.builder
                            .emit(Inst::Concat(register, vec![lhs.register, rhs.register]));
                        Value {
                            register,
                            string: false,
                        }
                    }
                }
                ExprOpcode::Ternary { then_len, else_len } => {
                    let condition = Self::pop(stack)?;
                    let end = cursor
                        .checked_add(*then_len)
                        .and_then(|x| x.checked_add(*else_len))
                        .filter(|x| *x <= code.len())
                        .ok_or("invalid testbench conditional lengths")?;
                    let (then_code, else_code) = (
                        &code[cursor..cursor + then_len],
                        &code[cursor + then_len..end],
                    );
                    if self.is_logic(&condition.register)
                        && Self::selectable(then_code)
                        && Self::selectable(else_code)
                    {
                        // An unknown condition combines both arms bit by
                        // bit (IEEE 1800-2023 11.4.11), as `Mux` does.
                        let mut left = stack.clone();
                        self.block(then_code, &mut left)?;
                        let mut right = stack.clone();
                        self.block(else_code, &mut right)?;
                        if left.len() != stack.len() + 1 || right.len() != stack.len() + 1 {
                            return Err("testbench conditional stack mismatch".into());
                        }
                        let (yes, no) = (Self::pop(&mut left)?, Self::pop(&mut right)?);
                        let width = self
                            .builder
                            .register(&yes.register)
                            .width()
                            .max(self.builder.register(&no.register).width());
                        let yes = self.unary(UnaryOp::Ident, yes, width, false);
                        let no = self.unary(UnaryOp::Ident, no, width, false);
                        let register = self.alloc(
                            width,
                            false,
                            &[condition.register, yes.register, no.register],
                        );
                        self.builder.emit(Inst::Mux(
                            register,
                            condition.register,
                            yes.register,
                            no.register,
                        ));
                        stack.push(Value {
                            register,
                            string: false,
                        });
                        cursor = end;
                        continue;
                    }
                    let condition = self.condition(condition.register);
                    let yes = self.builder.new_block();
                    let no = self.builder.new_block();
                    self.builder.seal_block(SIRTerminator::Branch {
                        cond: condition,
                        true_block: (yes, vec![]),
                        false_block: (no, vec![]),
                    });
                    self.builder.switch_to_block(yes);
                    let mut left = stack.clone();
                    self.block(&code[cursor..cursor + then_len], &mut left)?;
                    let yes_end = self.builder.current_block();
                    self.builder.seal_block(SIRTerminator::Return);
                    self.builder.switch_to_block(no);
                    let mut right = stack.clone();
                    self.block(&code[cursor + then_len..end], &mut right)?;
                    if left.len() != right.len() || left.len() != stack.len() + 1 {
                        return Err("testbench conditional stack mismatch".into());
                    }
                    let no_end = self.builder.current_block();
                    self.builder.seal_block(SIRTerminator::Return);
                    let mut params = Vec::new();
                    let mut merged = Vec::new();
                    for (l, r) in left.iter().zip(&right) {
                        if l.string != r.string {
                            return Err("testbench conditional value kind mismatch".into());
                        }
                        let width = self
                            .builder
                            .register(&l.register)
                            .width()
                            .max(self.builder.register(&r.register).width());
                        let register = self.alloc(width, false, &[l.register, r.register]);
                        params.push(register);
                        merged.push(Value {
                            register,
                            string: l.string,
                        });
                    }
                    let join = self.builder.new_block_with(params);
                    for (block, values) in [(yes_end, left), (no_end, right)] {
                        self.builder.switch_to_block(block);
                        let values = values
                            .into_iter()
                            .zip(&merged)
                            .map(|(value, target)| {
                                let width = self.builder.register(&target.register).width();
                                if self.is_logic(&target.register) {
                                    // A known arm joins as a logic value.
                                    let register = self.builder.alloc_logic(width);
                                    self.builder.emit(Inst::Unary(
                                        register,
                                        UnaryOp::Ident,
                                        value.register,
                                    ));
                                    register
                                } else {
                                    self.unary(UnaryOp::Ident, value, width, false).register
                                }
                            })
                            .collect();
                        self.builder.seal_block(SIRTerminator::Jump(join, values));
                    }
                    self.builder.switch_to_block(join);
                    *stack = merged;
                    cursor = end;
                    continue;
                }
                ExprOpcode::ArraySliceWindow {
                    size,
                    count,
                    stride,
                    subtract,
                    step,
                    signed,
                } => {
                    let anchor = Self::pop(stack)?;
                    let base = Self::pop(stack)?;
                    self.array_slice_window(
                        base, anchor, *size, *count, *stride, *subtract, *step, *signed,
                    )
                }
                ExprOpcode::IndexOffset { first, end, stride } => {
                    let coordinate = Self::pop(stack)?;
                    let base = Self::pop(stack)?;
                    self.index_offset(base, coordinate, *first, *end, *stride)
                }
                ExprOpcode::LoadArraySlice {
                    location,
                    source_width,
                    element_width,
                    width,
                } => {
                    let offset = Self::pop(stack)?;
                    self.load_array_slice(location, offset, *source_width, *element_width, *width)
                }
                ExprOpcode::LoadIndexed {
                    location,
                    stride_bits,
                    base_bit_offset,
                    element_width,
                } => {
                    let index = Self::pop(stack)?;
                    // An index with unknown bits is invalid and reads x, or
                    // 0 from two-state storage (IEEE 1800-2023 11.5.1). Its
                    // known bits address the load, which stays in range.
                    let (index, valid) = if self.is_logic(&index.register) {
                        let known = self.two_state(index);
                        let valid = self.builder.alloc_bit(1, false);
                        self.builder.emit(Inst::Binary(
                            valid,
                            index.register,
                            BinaryOp::EqCase,
                            known.register,
                        ));
                        (known, Some(valid))
                    } else {
                        (index, None)
                    };
                    let stride = self.bits(64, *stride_bits as u64);
                    let offset = self.binary(BinaryOp::Mul, index, stride, 64);
                    let base = self.bits(64, (location.byte_offset * 8 + base_bit_offset) as u64);
                    let offset = self.binary(BinaryOp::Add, offset, base, 64);
                    let register = self.load(location, *element_width);
                    self.builder.emit(Inst::Load(
                        register,
                        location.address.clone(),
                        SIROffset::Dynamic(offset.register),
                        *element_width,
                    ));
                    match valid {
                        None => Value {
                            register,
                            string: false,
                        },
                        Some(valid) => {
                            let width = (*element_width).max(1);
                            let invalid = if self.is_logic(&register) {
                                let ones = (BigUint::from(1u8) << width) - BigUint::from(1u8);
                                let unknown = self.builder.alloc_logic(width);
                                self.builder.emit(Inst::Imm(
                                    unknown,
                                    SIRValue::new_four_state(ones.clone(), ones),
                                ));
                                unknown
                            } else {
                                self.bits(width, 0u8).register
                            };
                            let result = self.alloc(width, false, &[register, invalid]);
                            self.builder
                                .emit(Inst::Mux(result, valid, register, invalid));
                            Value {
                                register: result,
                                string: false,
                            }
                        }
                    }
                }
                ExprOpcode::LoadBitSelect {
                    location,
                    base_byte_size,
                    select_width,
                } => {
                    // Select from the value, not from an unchecked dynamic
                    // memory address. A selection may extend past the object.
                    let offset = Self::pop(stack)?;
                    let width = base_byte_size.saturating_mul(8);
                    if width == 0 || *select_width == 0 {
                        self.bits((*select_width).max(1), 0u8)
                    } else {
                        let register = self.load(location, width);
                        self.builder.emit(Inst::Load(
                            register,
                            location.address.clone(),
                            SIROffset::Static(location.byte_offset * 8),
                            width,
                        ));
                        let value = Value {
                            register,
                            string: false,
                        };
                        let value = self.binary(BinaryOp::Shr, value, offset, width);
                        self.resize(value, width, *select_width, false)
                    }
                }
                ExprOpcode::StoreU64 {
                    location,
                    byte_size,
                } => {
                    let value = Self::pop(stack)?;
                    // Two-state storage keeps no unknown bits (IEEE
                    // 1800-2023 6.11.2).
                    let value = if (self.logic)(&location.address) {
                        value
                    } else {
                        self.two_state(value)
                    };
                    self.builder.emit(Inst::Store(
                        location.address.clone(),
                        SIROffset::Static(location.byte_offset * 8),
                        byte_size * 8,
                        value.register,
                        vec![],
                        vec![],
                    ));
                    continue;
                }
                ExprOpcode::ConstString(bytes) => {
                    let mut value = self.heap(celox_heap::ops::NEW, &[]);
                    for chunk in bytes.chunks(8) {
                        let bits = chunk
                            .iter()
                            .fold(0u64, |v, byte| (v << 8) | u64::from(*byte));
                        let bits = self.bits(64, bits);
                        let count = self.bits(64, chunk.len() as u64);
                        value = self.heap(celox_heap::ops::APPEND_BYTES, &[value, bits, count]);
                    }
                    self.heap(celox_heap::ops::FREEZE, &[value])
                }
                ExprOpcode::LoadString { location, elements } => {
                    let offset = Self::pop(stack)?;
                    // Unknown offset bits must not address memory.
                    let offset = self.two_state(offset);
                    let shift = self.bits(64, celox_design::HANDLE_WIDTH.trailing_zeros() as u64);
                    let index = self.binary(BinaryOp::Shr, offset, shift, 64);
                    let limit = self.bits(64, *elements as u64);
                    let valid = self.binary(BinaryOp::LtU, index, limit, 1);
                    let present = self.builder.new_block();
                    let absent = self.builder.new_block();
                    let result = self.builder.alloc_bit(celox_design::HANDLE_WIDTH, false);
                    let join = self.builder.new_block_with(vec![result]);
                    self.builder.seal_block(SIRTerminator::Branch {
                        cond: valid.register,
                        true_block: (present, vec![]),
                        false_block: (absent, vec![]),
                    });
                    self.builder.switch_to_block(present);
                    let shift = self.bits(64, celox_design::HANDLE_WIDTH.trailing_zeros() as u64);
                    let offset = self.binary(BinaryOp::Shl, index, shift, 64);
                    let base = self.bits(64, (location.byte_offset * 8) as u64);
                    let offset = self.binary(BinaryOp::Add, offset, base, 64);
                    let register = self.builder.alloc_bit(celox_design::HANDLE_WIDTH, false);
                    self.builder.emit(Inst::Load(
                        register,
                        location.address.clone(),
                        SIROffset::Dynamic(offset.register),
                        celox_design::HANDLE_WIDTH,
                    ));
                    self.builder
                        .seal_block(SIRTerminator::Jump(join, vec![register]));
                    self.builder.switch_to_block(absent);
                    let zero = self.bits(celox_design::HANDLE_WIDTH, 0u8);
                    self.builder
                        .seal_block(SIRTerminator::Jump(join, vec![zero.register]));
                    self.builder.switch_to_block(join);
                    Value {
                        register: result,
                        string: true,
                    }
                }
                ExprOpcode::StoreString { location } => {
                    let value = Self::pop(stack)?;
                    let width = self.builder.register(&value.register).width();
                    let value = self.resize(value, width, celox_design::HANDLE_WIDTH, false);
                    self.builder.emit(Inst::Store(
                        location.address.clone(),
                        SIROffset::Static(location.byte_offset * 8),
                        celox_design::HANDLE_WIDTH,
                        value.register,
                        vec![],
                        vec![],
                    ));
                    continue;
                }
            };
            stack.push(value);
        }
        Ok(())
    }
    fn operation(
        &mut self,
        op: Op,
        mut lhs: Value,
        mut rhs: Value,
        lw: usize,
        rw: usize,
        width: usize,
        ls: bool,
        rs: bool,
    ) -> Result<Value, String> {
        if lhs.string && rhs.string {
            lhs = self.heap(celox_heap::ops::COMPARE, &[lhs, rhs]);
            rhs = self.bits(64, 0u8);
            return self.operation(
                op,
                Value {
                    string: false,
                    ..lhs
                },
                rhs,
                64,
                64,
                1,
                true,
                true,
            );
        }
        lhs = self.resize(lhs, lw, lw, ls);
        rhs = self.resize(rhs, rw, rw, rs);
        let signed = ls && rs;
        if op == Op::Pow {
            let mut result = self.bits(width, 1u8);
            let mut factor = self.resize(lhs, lw, width, false);
            for bit in 0..rw {
                let predicate = self.alloc(1, false, &[rhs.register]);
                self.builder
                    .emit(Inst::Slice(predicate, rhs.register, bit, 1));
                let product = self.binary(BinaryOp::Mul, result, factor, width);
                let register = self.alloc(
                    width,
                    false,
                    &[predicate, product.register, result.register],
                );
                self.builder.emit(Inst::Mux(
                    register,
                    predicate,
                    product.register,
                    result.register,
                ));
                result = Value {
                    register,
                    string: false,
                };
                if bit + 1 < rw {
                    factor = self.binary(BinaryOp::Mul, factor, factor, width);
                }
            }
            return Ok(result);
        }
        let (binary, boolean, invert) = match op {
            Op::Add => (BinaryOp::Add, false, false),
            Op::Sub => (BinaryOp::Sub, false, false),
            Op::Mul => (BinaryOp::Mul, false, false),
            Op::Div => (
                if signed {
                    BinaryOp::DivS
                } else {
                    BinaryOp::DivU
                },
                false,
                false,
            ),
            Op::Rem => (
                if signed {
                    BinaryOp::RemS
                } else {
                    BinaryOp::RemU
                },
                false,
                false,
            ),
            Op::BitAnd | Op::BitNand => (BinaryOp::And, false, op == Op::BitNand),
            Op::BitOr | Op::BitNor => (BinaryOp::Or, false, op == Op::BitNor),
            Op::BitXor | Op::BitXnor => (BinaryOp::Xor, false, op == Op::BitXnor),
            Op::LogicShiftL | Op::ArithShiftL => (BinaryOp::Shl, false, false),
            Op::LogicShiftR => (BinaryOp::Shr, false, false),
            Op::ArithShiftR => (if ls { BinaryOp::Sar } else { BinaryOp::Shr }, false, false),
            Op::Eq => (BinaryOp::Eq, true, false),
            Op::Ne => (BinaryOp::Ne, true, false),
            // The right operand's unknown bits match anything (11.4.6).
            Op::EqWildcard => (BinaryOp::EqWildcard, true, false),
            Op::NeWildcard => (BinaryOp::NeWildcard, true, false),
            Op::Less => (
                if signed { BinaryOp::LtS } else { BinaryOp::LtU },
                true,
                false,
            ),
            Op::LessEq => (
                if signed { BinaryOp::LeS } else { BinaryOp::LeU },
                true,
                false,
            ),
            Op::Greater => (
                if signed { BinaryOp::GtS } else { BinaryOp::GtU },
                true,
                false,
            ),
            Op::GreaterEq => (
                if signed { BinaryOp::GeS } else { BinaryOp::GeU },
                true,
                false,
            ),
            Op::LogicAnd => (BinaryOp::LogicAnd, true, false),
            Op::LogicOr => (BinaryOp::LogicOr, true, false),
            _ => return Err("invalid testbench binary operator".into()),
        };
        let result = self.binary(binary, lhs, rhs, if boolean { 1 } else { width });
        Ok(if invert {
            self.unary(UnaryOp::BitNot, result, width, false)
        } else {
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lower(ops: Vec<ExprOpcode<StateLocation<u32>>>) -> celox_sir::ExecutionUnit<u32> {
        let mut builder = SIRBuilder::new();
        let value = Expressions {
            builder: &mut builder,
            four_state: false,
            logic: &|_| false,
        }
        .compile(&ExprBytecode::new(ops))
        .unwrap();
        let width = builder.register(&value.register).width();
        builder.emit(Inst::Store(
            0,
            SIROffset::Static(0),
            width,
            value.register,
            vec![],
            vec![],
        ));
        builder.seal_block(SIRTerminator::Return);
        let (blocks, register_map, _) = builder.drain();
        let unit = celox_sir::ExecutionUnit {
            entry_block_id: celox_sir::BlockId(0),
            blocks,
            register_map,
        };
        unit.verify_result().unwrap();
        unit
    }
    #[test]
    fn wide_arithmetic_uses_sir_instead_of_value_callbacks() {
        let unit = lower(vec![
            ExprOpcode::ConstWide(BigUint::from(1u8) << 170),
            ExprOpcode::ConstU64(37),
            ExprOpcode::TypedBinOp {
                op: Op::Mul,
                lhs_width: 192,
                rhs_width: 192,
                result_width: 192,
                lhs_signed: false,
                rhs_signed: false,
            },
        ]);
        assert!(unit.blocks.values().flat_map(|b|&b.instructions).any(|i|matches!(i,Inst::Binary(dst,_,BinaryOp::Mul,_) if unit.register_map[dst].width()==192)));
        assert!(
            !unit
                .blocks
                .values()
                .flat_map(|b| &b.instructions)
                .any(|i| matches!(i, Inst::ExternCall { .. }))
        );
    }
    #[test]
    fn floating_point_uses_the_shared_sir_operator() {
        let unit = lower(vec![
            ExprOpcode::ConstU64(1.5f64.to_bits()),
            ExprOpcode::ConstU64(2.0f64.to_bits()),
            ExprOpcode::FloatBinary {
                op: celox_design::FloatBinaryOp::Mul,
                precision: celox_design::FloatPrecision::F64,
            },
        ]);
        assert!(
            unit.blocks
                .values()
                .flat_map(|b| &b.instructions)
                .any(|i| matches!(i, Inst::Binary(_, _, BinaryOp::Float { .. }, _)))
        );
    }
    #[test]
    fn strings_use_the_existing_hdl_heap_abi() {
        let unit = lower(vec![ExprOpcode::ConstString(b"native testbench".to_vec())]);
        assert!(
            unit.blocks
                .values()
                .flat_map(|b| &b.instructions)
                .filter_map(|i| if let Inst::ExternCall { func, .. } = i {
                    Some(*func)
                } else {
                    None
                })
                .all(celox_sir::extern_abi::is_heap_helper)
        );
    }
    #[test]
    fn conditional_side_effects_remain_in_separate_blocks() {
        let unit = lower(vec![
            ExprOpcode::ConstU64(1),
            ExprOpcode::Ternary {
                then_len: 1,
                else_len: 1,
            },
            ExprOpcode::ConstWide(BigUint::from(1u8) << 127),
            ExprOpcode::ConstU64(42),
        ]);
        assert_eq!(unit.blocks.len(), 4);
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
#[path = "lowering_native_tests.rs"]
pub(crate) mod native_tests;
