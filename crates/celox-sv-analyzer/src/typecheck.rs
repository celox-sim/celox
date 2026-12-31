//! Type and width resolution helpers.

mod real;
pub(crate) use real::{
    evaluate as eval_real_const_expr, evaluate_budgeted as eval_real_const_expr_budgeted,
    has_real_type as const_expr_has_real_type, has_real_type_with as const_expr_has_real_type_with,
};
pub(crate) use real::{is_real_predicate, round_to_i128 as round_real_to_i128};

use std::borrow::Cow;

use fxhash::FxHashMap as HashMap;

use num_bigint::BigUint;

use crate::ast::ConstEnv;
use crate::ast::const_functions::Budget;
use crate::ir::{BinaryOp, Callee, ConstExpr, PackedRange, StringOp, SystemFunction, UnaryOp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegralLiteral {
    pub width: usize,
    pub signed: bool,
    pub value: BigUint,
    pub mask: BigUint,
}

/// The type of a fixed-size unpacked array.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnpackedArrayType {
    /// The element count of each unpacked dimension, slowest varying first.
    pub dims: Vec<usize>,
    /// The width of the integral element type.
    pub element_width: usize,
    pub signed: bool,
    pub four_state: bool,
    /// The element type when it is not an integral type that its width,
    /// state count and signedness describe: an enumeration, an unpacked
    /// structure, a class, a string, a real or a virtual interface type, as
    /// it spells in a diagnostic. Such a type is equivalent only to itself
    /// (IEEE 1800-2023 6.22.2).
    pub element: Option<String>,
}

impl UnpackedArrayType {
    /// Whether a value of this type can be assigned to an array of `target`
    /// (IEEE 1800-2023 7.6): the element types are equivalent, which for
    /// integral types means the same width, state count and signedness
    /// (6.22.2), and every dimension has the same element count; the bounds
    /// themselves do not matter.
    pub fn is_assignment_compatible_with(&self, target: &Self) -> bool {
        self == target
    }
}

impl std::fmt::Display for UnpackedArrayType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(element) = &self.element {
            f.write_str(element)?;
            f.write_str(" ")?;
            for count in &self.dims {
                write!(f, "[{count}]")?;
            }
            return Ok(());
        }
        f.write_str(if self.four_state { "logic" } else { "bit" })?;
        if self.signed {
            f.write_str(" signed")?;
        }
        if self.element_width > 1 {
            write!(f, " [{}:0]", self.element_width - 1)?;
        }
        f.write_str(" ")?;
        for count in &self.dims {
            write!(f, "[{count}]")?;
        }
        Ok(())
    }
}

pub fn resolve_packed_width(ranges: &[PackedRange]) -> Option<usize> {
    resolve_packed_width_with_env(ranges, &ConstEnv::default())
}

pub fn resolve_packed_width_with_env(
    ranges: &[PackedRange],
    constants: &ConstEnv,
) -> Option<usize> {
    resolve_packed_width_in_env(ranges, constants)
}

pub(crate) fn resolve_packed_width_in_env(
    ranges: &[PackedRange],
    constants: &dyn ConstantEnvironment,
) -> Option<usize> {
    resolve_packed_width_in_env_budgeted(ranges, constants, &mut Budget::default())
}

pub(crate) fn resolve_packed_width_in_env_budgeted(
    ranges: &[PackedRange],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<usize> {
    if ranges.is_empty() {
        return Some(1);
    }

    ranges.iter().try_fold(1usize, |acc, range| {
        let left = eval_const_expr_in_env_budgeted(range.left(), constants, budget)?;
        let right = eval_const_expr_in_env_budgeted(range.right(), constants, budget)?;
        let width = usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?;
        acc.checked_mul(width)
    })
}

/// Value lookup shared by immutable module environments and function frames.
/// Dynamic dispatch keeps recursive calls from nesting generic frame types.
pub(crate) trait ConstantEnvironment {
    /// The constant functions calls in the environment's expressions call.
    fn functions(&self) -> Option<&crate::ast::const_functions::ConstantFunctions> {
        None
    }
    fn get(&self, name: &str) -> Option<&i128>;
    fn literal(&self, _name: &str) -> Option<&IntegralLiteral> {
        None
    }
}

/// A table of constant values that the public evaluators read.
pub trait Constants {
    fn constant(&self, name: &str) -> Option<&i128>;
}

impl Constants for HashMap<String, i128> {
    fn constant(&self, name: &str) -> Option<&i128> {
        self.get(name)
    }
}

impl Constants for ConstEnv {
    fn constant(&self, name: &str) -> Option<&i128> {
        self.get(name)
    }
}

impl<T: Constants> ConstantEnvironment for T {
    fn get(&self, name: &str) -> Option<&i128> {
        self.constant(name)
    }
}

/// Width of flattened select bounds that differ by a constant offset.
pub fn select_range_width(msb: &ConstExpr, lsb: &ConstExpr, constants: &ConstEnv) -> Option<usize> {
    fn offset<'a>(
        expr: &'a ConstExpr,
        constants: &ConstEnv,
    ) -> Option<(Option<&'a ConstExpr>, i128)> {
        if let Some(value) = eval_const_expr(expr, constants) {
            return Some((None, value));
        }
        if let ConstExpr::Binary { left, op, right } = expr {
            if let Some(value) = eval_const_expr(right, constants) {
                let (base, addend) = offset(left, constants)?;
                match op {
                    BinaryOp::Add => return Some((base, addend.checked_add(value)?)),
                    BinaryOp::Sub => return Some((base, addend.checked_sub(value)?)),
                    _ => {}
                }
            }
            if *op == BinaryOp::Add
                && let Some(value) = eval_const_expr(left, constants)
            {
                let (base, addend) = offset(right, constants)?;
                return Some((base, addend.checked_add(value)?));
            }
        }
        Some((Some(expr), 0))
    }
    let (mut msb, mut lsb) = (msb, lsb);
    loop {
        match (msb, lsb) {
            (
                ConstExpr::Binary {
                    left: l1,
                    op: BinaryOp::Add,
                    right: r1,
                },
                ConstExpr::Binary {
                    left: l2,
                    op: BinaryOp::Add,
                    right: r2,
                },
            ) if l1 == l2 => {
                msb = r1;
                lsb = r2;
            }
            (
                ConstExpr::Binary {
                    left: l1,
                    op: op1 @ (BinaryOp::Add | BinaryOp::Sub),
                    right: r1,
                },
                ConstExpr::Binary {
                    left: l2,
                    op: op2,
                    right: r2,
                },
            ) if op1 == op2 && r1 == r2 => {
                msb = l1;
                lsb = l2;
            }
            _ => break,
        }
    }
    let (msb_base, msb_offset) = offset(msb, constants)?;
    let (lsb_base, lsb_offset) = offset(lsb, constants)?;
    if msb_base != lsb_base {
        return None;
    }
    usize::try_from(msb_offset.abs_diff(lsb_offset))
        .ok()?
        .checked_add(1)
}

pub fn eval_const_expr(expr: &ConstExpr, constants: &impl Constants) -> Option<i128> {
    eval_const_expr_in_env(expr, constants)
}

pub(crate) fn eval_const_expr_in_env(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
) -> Option<i128> {
    eval_const_expr_in_env_budgeted(expr, constants, &mut Budget::default())
}

pub(crate) fn eval_const_expr_in_env_budgeted(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<i128> {
    // A single literal cannot contain a real predicate or a function.
    // Keep real literals out of integral-only bounds and selectors.
    if let ConstExpr::Literal(text) = expr {
        return if real::has_real_type(expr) {
            None
        } else {
            literal_as_i128(text)
        };
    }
    // This evaluator serves integral-only bounds and selectors as well as
    // numeric parameters. A real result is converted only by a caller with
    // an explicit integer destination; truth/comparison results remain valid.
    if real::has_real_type_with(expr, constants.functions()) {
        return None;
    }
    if real::needs_real_evaluation(expr, constants.functions()) {
        return real::evaluate_budgeted(expr, constants, budget).map(real::round_to_i128);
    }
    if constants.functions().is_some()
        && !matches!(
            expr,
            ConstExpr::Function {
                callee: Callee::Subroutine(_),
                ..
            }
        )
        && expr.calls_subroutine()
    {
        if requires_unbound_value_in_env(expr, constants) {
            return None;
        }
        let materialized = materialize_subroutine_calls(expr, constants, budget)?;
        return eval_const_expr_in_env_budgeted(&materialized, constants, budget);
    }
    match expr {
        ConstExpr::Literal(_) => unreachable!("literal handled before real evaluation"),
        ConstExpr::Ident(name) => constants.get(name).copied(),
        ConstExpr::SelectRange {
            expr: operand,
            msb,
            lsb,
            signed,
        } => {
            if let Some(literal) = integral_literal_from_const_expr(expr) {
                return integral_literal_as_i128(&literal, *signed);
            }
            let value = eval_const_expr_in_env_budgeted(operand, constants, budget)?;
            let selected = ConstExpr::SelectRange {
                expr: Box::new(ConstExpr::Literal(format!("128'sh{:x}", value as u128))),
                msb: Box::new(ConstExpr::Literal(
                    eval_const_expr_in_env_budgeted(msb, constants, budget)?.to_string(),
                )),
                lsb: Box::new(ConstExpr::Literal(
                    eval_const_expr_in_env_budgeted(lsb, constants, budget)?.to_string(),
                )),
                signed: *signed,
            };
            integral_literal_as_i128(&integral_literal_from_const_expr(&selected)?, *signed)
        }
        ConstExpr::Resize {
            expr: operand,
            width,
            signed,
        } => {
            if let Some(literal) = integral_literal_from_const_expr(expr) {
                return integral_literal_as_i128(&literal, *signed);
            }
            let value = if real::has_real_type_with(operand, constants.functions()) {
                real::round_to_i128(real::evaluate_budgeted(operand, constants, budget)?)
            } else {
                eval_const_expr_in_env_budgeted(operand, constants, budget)?
            };
            literal_as_i128(&format_typed_constant_literal(value, *width, *signed))
        }
        ConstExpr::Select { expr: operand, bit } => {
            if let Some(literal) = integral_literal_from_const_expr(expr) {
                return integral_literal_as_i128(&literal, false);
            }
            let bit = eval_const_expr_in_env_budgeted(bit, constants, budget)?;
            let bit = usize::try_from(bit).ok()?;
            if let ConstExpr::Literal(value) = &**operand {
                let value = parse_integral_literal(value)?;
                if bit >= value.width || value.mask.bit(bit as u64) {
                    return None;
                }
                return Some(value.value.bit(bit as u64) as i128);
            }
            let value = eval_const_expr_in_env_budgeted(operand, constants, budget)?;
            let bit = u32::try_from(bit).ok()?;
            value.checked_shr(bit).map(|value| value & 1)
        }
        ConstExpr::Function { callee, args, .. } => match callee {
            Callee::Subroutine(name) => {
                crate::ast::const_functions::eval_call_budgeted(name, args, constants, budget)
            }
            Callee::System(function) => eval_system_function(*function, args, constants, budget),
            Callee::Checked { width, signed, .. } => {
                let [guard, payload] = args.as_slice() else {
                    return None;
                };
                // IEEE 1800-2023 7.3.2: a member can only be read with its active tag.
                // Keep the guard even when evaluating a constant function (13.4.3).
                if eval_const_expr_in_env_budgeted(guard, constants, budget)? == 0 {
                    return None;
                }
                eval_const_expr_in_env_budgeted(
                    &ConstExpr::Resize {
                        expr: Box::new(payload.clone()),
                        width: *width,
                        signed: *signed,
                    },
                    constants,
                    budget,
                )
            }
            Callee::Stream(stream) => {
                let values = args
                    .iter()
                    .map(|arg| eval_const_expr_in_env_budgeted(arg, constants, budget))
                    .collect::<Option<Vec<_>>>()?;
                stream.evaluate(&values)
            }
            Callee::ElementConditional(_) => {
                let [value] = args.as_slice() else {
                    return None;
                };
                eval_const_expr_in_env_budgeted(value, constants, budget)
            }
            Callee::Lookup { width, signed } => {
                let (selector, rest) = args.split_first()?;
                let (default, pairs) = rest.split_last()?;
                let selector = eval_const_expr_in_env_budgeted(selector, constants, budget)?;
                let (pairs, []) = pairs.as_chunks::<2>() else {
                    return None;
                };
                let mut value = default;
                for [key, candidate] in pairs {
                    if eval_const_expr_in_env_budgeted(key, constants, budget)? == selector {
                        value = candidate;
                        break;
                    }
                }
                eval_const_expr_in_env_budgeted(
                    &ConstExpr::Resize {
                        expr: Box::new(value.clone()),
                        width: *width,
                        signed: *signed,
                    },
                    constants,
                    budget,
                )
            }
            Callee::String(_) | Callee::Object(_) => None,
        },
        ConstExpr::Unary { op, expr: operand } => {
            if let Some(result) = integral_literal_from_const_expr(expr)
                && let Some(value) = integral_literal_as_i128(&result, result.signed)
            {
                return Some(value);
            }
            let value = eval_const_expr_in_env_budgeted(operand, constants, budget)?;
            match op {
                UnaryOp::Plus => Some(value),
                UnaryOp::Minus => value.checked_neg(),
                UnaryOp::BitNot => Some(!value),
                UnaryOp::LogicNot => Some((value == 0) as i128),
                UnaryOp::ToTwoState => Some(value),
                // The constant environment currently stores values without their
                // declared widths.  An all-ones reduction therefore cannot be
                // evaluated correctly for an identifier such as a 4-bit 4'hf.
                // Sized literal reductions are handled above; reject other
                // reduction-AND operands until constant widths are preserved.
                UnaryOp::RedAnd => None,
                UnaryOp::RedOr => Some((value != 0) as i128),
                UnaryOp::RedXor => Some((value.count_ones() & 1) as i128),
            }
        }
        ConstExpr::Binary { left, op, right } => {
            // Numeric declaration bounds need the same short-circuiting as
            // four-state generate conditions (11.3.5, 6.20.7).
            // A failed lookup has already tried both literal and numeric
            // evaluation. Retrying the left subtree doubles the work per
            // level. A four-state X/Z is still a value: the other operand
            // can determine the result (X && 0, X || 1).
            if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr)
                && let Some(truth) = eval_const_truth(left, constants, budget)?
            {
                if (*op == BinaryOp::LogicAnd && !truth) || (*op == BinaryOp::LogicOr && truth) {
                    return Some(i128::from(truth));
                }
                // Reuse the known left truth; reevaluating it recursively
                // would double the work at every level of a logical chain.
                return eval_const_truth(right, constants, budget)?.map(i128::from);
            }
            if let Some(result) = eval_literal_binary(left, *op, right) {
                return Some(result);
            }
            if matches!(
                op,
                BinaryOp::EqCase | BinaryOp::NeCase | BinaryOp::EqWildcard | BinaryOp::NeWildcard
            ) && let Some(result) = eval_literal_four_state_equality(left, *op, right)
            {
                return Some(result as i128);
            }
            let left = eval_const_expr_in_env_budgeted(left, constants, budget)?;
            let right = eval_const_expr_in_env_budgeted(right, constants, budget)?;
            match op {
                BinaryOp::Add => left.checked_add(right),
                BinaryOp::Sub => left.checked_sub(right),
                BinaryOp::Mul => left.checked_mul(right),
                BinaryOp::Div => left.checked_div(right),
                BinaryOp::Mod => left.checked_rem(right),
                BinaryOp::Pow => u32::try_from(right)
                    .ok()
                    .and_then(|right| left.checked_pow(right)),
                BinaryOp::Shl => shift_amount(right).and_then(|right| left.checked_shl(right)),
                // The untyped constant environment cannot recover the declared
                // width needed to zero-fill a negative value. Typed parameter
                // evaluation substitutes a sized literal before reaching this
                // fallback; reject any remaining ambiguous logical shift.
                BinaryOp::Shr if left.is_negative() => None,
                BinaryOp::Shr => shift_amount(right).and_then(|right| left.checked_shr(right)),
                BinaryOp::Sar => shift_amount(right).and_then(|right| left.checked_shr(right)),
                BinaryOp::BitAnd => Some(left & right),
                BinaryOp::BitOr => Some(left | right),
                BinaryOp::BitXor => Some(left ^ right),
                BinaryOp::LogicAnd => Some(((left != 0) && (right != 0)) as i128),
                BinaryOp::LogicOr => Some(((left != 0) || (right != 0)) as i128),
                BinaryOp::Eq => Some((left == right) as i128),
                BinaryOp::Ne => Some((left != right) as i128),
                BinaryOp::EqCase => Some((left == right) as i128),
                BinaryOp::NeCase => Some((left != right) as i128),
                BinaryOp::EqWildcard => Some((left == right) as i128),
                BinaryOp::NeWildcard => Some((left != right) as i128),
                BinaryOp::Lt => Some((left < right) as i128),
                BinaryOp::Le => Some((left <= right) as i128),
                BinaryOp::Gt => Some((left > right) as i128),
                BinaryOp::Ge => Some((left >= right) as i128),
            }
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            if let Some(literal) = integral_literal_from_const_expr(expr) {
                return integral_literal_as_i128(&literal, literal.signed);
            }
            match eval_const_truth(condition, constants, budget)? {
                Some(true) => eval_const_expr_in_env_budgeted(then_expr, constants, budget),
                Some(false) => eval_const_expr_in_env_budgeted(else_expr, constants, budget),
                None => merge_unknown_const_mux_arms(then_expr, else_expr, constants, budget),
            }
        }
    }
}

/// Evaluate a constant expression while preserving declared parameter types.
///
/// The plain constant environment stores only mathematical values. Replacing
/// typed identifiers with sized literals before evaluation preserves the
/// SystemVerilog width and signedness rules for mixed-type operations.
pub fn eval_const_expr_with_types(
    expr: &ConstExpr,
    constants: &impl Constants,
    types: &HashMap<String, (usize, bool)>,
) -> Option<i128> {
    // Runtime select bounds often contain large inlined expressions. Reject a
    // required runtime value before attempting literal folding at every node.
    if requires_unbound_value(expr, constants) {
        return None;
    }
    // Substitution only replaces the identifiers of typed constants.
    if !has_typed_constant(expr, constants, types) {
        return eval_const_expr(expr, constants);
    }
    let expr = substitute_typed_constants(expr.clone(), constants, types);
    eval_const_expr(&expr, constants)
}

fn requires_unbound_value(expr: &ConstExpr, constants: &impl Constants) -> bool {
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Function { .. } => return false,
        ConstExpr::Ident(name) => return constants.constant(name).is_none(),
        _ => {}
    }
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            ConstExpr::Ident(name) if constants.constant(name).is_none() => return true,
            ConstExpr::Unary { expr, .. } | ConstExpr::Resize { expr, .. } => pending.push(expr),
            ConstExpr::Select { expr, bit } => pending.extend([bit.as_ref(), expr.as_ref()]),
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                pending.extend([lsb.as_ref(), msb.as_ref(), expr.as_ref()]);
            }
            ConstExpr::Binary { left, op, right } => {
                // A right logical operand can be skipped. The left operand is
                // required; preserve the evaluator's short-circuiting policy.
                if !matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
                    pending.push(right);
                }
                pending.push(left);
            }
            ConstExpr::Mux { condition, .. } => pending.push(condition),
            // Argument evaluation belongs to the callee (including checked
            // accesses). Do not infer whether a call needs its actuals here.
            ConstExpr::Function { .. } | ConstExpr::Literal(_) | ConstExpr::Ident(_) => {}
        }
    }
    false
}

fn requires_unbound_value_in_env(expr: &ConstExpr, constants: &dyn ConstantEnvironment) -> bool {
    let is_unbound =
        |name: &str| constants.get(name).is_none() && constants.literal(name).is_none();
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Function { .. } => return false,
        ConstExpr::Ident(name) => return is_unbound(name),
        _ => {}
    }
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            ConstExpr::Ident(name) if is_unbound(name) => return true,
            ConstExpr::Unary { expr, .. } | ConstExpr::Resize { expr, .. } => pending.push(expr),
            ConstExpr::Select { expr, bit } => pending.extend([bit.as_ref(), expr.as_ref()]),
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                pending.extend([lsb.as_ref(), msb.as_ref(), expr.as_ref()]);
            }
            ConstExpr::Binary { left, op, right } => {
                if !matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
                    pending.push(right);
                }
                pending.push(left);
            }
            ConstExpr::Mux { condition, .. } => pending.push(condition),
            ConstExpr::Function { .. } | ConstExpr::Literal(_) | ConstExpr::Ident(_) => {}
        }
    }
    false
}

/// Replace reachable constant function calls in `expr` with sized literals of
/// their declared return types so enclosing arithmetic, shifts, comparisons,
/// and bit-vector system functions apply IEEE 1800-2023 sizing and wrapping.
/// Short-circuits `&&`, `||`, and `?:` so skipped branches are not invoked.
fn materialize_subroutine_calls(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<ConstExpr> {
    if !expr.calls_subroutine() {
        return Some(expr.clone());
    }
    if real::is_real_predicate(expr, constants.functions()) {
        let value = real::evaluate_budgeted(expr, constants, budget)?;
        return Some(ConstExpr::Literal(
            if value != 0.0 { "1'b1" } else { "1'b0" }.into(),
        ));
    }
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => {
            unreachable!("leaf cannot call a subroutine")
        }
        ConstExpr::Function {
            callee: Callee::Subroutine(name),
            args,
            ..
        } => {
            if constants
                .functions()
                .is_some_and(|functions| functions.returns_real(name))
            {
                return None;
            }
            let literal = crate::ast::const_functions::eval_call_literal_budgeted(
                name, args, constants, budget,
            )?;
            if literal.width == 0 || literal.width > crate::ast::MAX_CONSTANT_VALUE_BITS {
                return None;
            }
            Some(ConstExpr::Literal(format_integral_literal_binary(&literal)))
        }
        ConstExpr::Function {
            callee:
                Callee::System(
                    function @ (SystemFunction::Rtoi
                    | SystemFunction::Realtobits
                    | SystemFunction::Shortrealtobits),
                ),
            args,
            ..
        } => {
            let (width, signed) = function.result_type()?;
            let value = eval_system_function(*function, args, constants, budget)?;
            Some(ConstExpr::Literal(format_typed_constant_literal(
                value, width, signed,
            )))
        }
        ConstExpr::Function {
            callee: callee @ (Callee::System(_) | Callee::Stream(_) | Callee::String(_)),
            args,
            site,
        } => Some(ConstExpr::Function {
            callee: callee.clone(),
            args: args
                .iter()
                .map(|arg| materialize_subroutine_calls(arg, constants, budget))
                .collect::<Option<Vec<_>>>()?,
            site: *site,
        }),
        ConstExpr::Function {
            callee: Callee::Checked { width, signed, .. },
            args,
            ..
        } => {
            let [guard, payload] = args.as_slice() else {
                return None;
            };
            if eval_const_expr_in_env_budgeted(guard, constants, budget)? == 0 {
                return None;
            }
            let payload = materialize_subroutine_calls(payload, constants, budget)?;
            Some(ConstExpr::Resize {
                expr: Box::new(payload),
                width: *width,
                signed: *signed,
            })
        }
        ConstExpr::Function {
            callee: Callee::Lookup { width, signed },
            args,
            ..
        } => {
            let (selector, rest) = args.split_first()?;
            let (default, pairs) = rest.split_last()?;
            let selector = eval_const_expr_in_env_budgeted(selector, constants, budget)?;
            let (pairs, []) = pairs.as_chunks::<2>() else {
                return None;
            };
            let mut value = default;
            for [key, candidate] in pairs {
                if eval_const_expr_in_env_budgeted(key, constants, budget)? == selector {
                    value = candidate;
                    break;
                }
            }
            let value = materialize_subroutine_calls(value, constants, budget)?;
            Some(ConstExpr::Resize {
                expr: Box::new(value),
                width: *width,
                signed: *signed,
            })
        }
        ConstExpr::Function {
            callee: Callee::ElementConditional(_),
            args,
            ..
        } => {
            let [value] = args.as_slice() else {
                return None;
            };
            materialize_subroutine_calls(value, constants, budget)
        }
        ConstExpr::Function {
            callee: Callee::Object(_),
            ..
        } => None,
        ConstExpr::Resize {
            expr: operand,
            width,
            signed,
        } => {
            if real::has_real_type_with(operand, constants.functions()) {
                let value =
                    real::round_to_i128(real::evaluate_budgeted(operand, constants, budget)?);
                return Some(ConstExpr::Literal(format_typed_constant_literal(
                    value, *width, *signed,
                )));
            }
            Some(ConstExpr::Resize {
                expr: Box::new(materialize_subroutine_calls(operand, constants, budget)?),
                width: *width,
                signed: *signed,
            })
        }
        ConstExpr::Unary { op, expr: operand } => Some(ConstExpr::Unary {
            op: *op,
            expr: Box::new(materialize_subroutine_calls(operand, constants, budget)?),
        }),
        ConstExpr::Select { expr: operand, bit } => Some(ConstExpr::Select {
            expr: Box::new(materialize_subroutine_calls(operand, constants, budget)?),
            bit: Box::new(materialize_subroutine_calls(bit, constants, budget)?),
        }),
        ConstExpr::SelectRange {
            expr: operand,
            msb,
            lsb,
            signed,
        } => Some(ConstExpr::SelectRange {
            expr: Box::new(materialize_subroutine_calls(operand, constants, budget)?),
            msb: Box::new(materialize_subroutine_calls(msb, constants, budget)?),
            lsb: Box::new(materialize_subroutine_calls(lsb, constants, budget)?),
            signed: *signed,
        }),
        ConstExpr::Binary { left, op, right }
            if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) =>
        {
            let left = materialize_subroutine_calls(left, constants, budget)?;
            if let Some(truth) = eval_const_truth(&left, constants, budget)?
                && ((*op == BinaryOp::LogicAnd && !truth) || (*op == BinaryOp::LogicOr && truth))
            {
                return Some(ConstExpr::Literal(
                    if truth { "1'b1" } else { "1'b0" }.into(),
                ));
            }
            let right = materialize_subroutine_calls(right, constants, budget)?;
            Some(ConstExpr::Binary {
                left: Box::new(left),
                op: *op,
                right: Box::new(right),
            })
        }
        ConstExpr::Binary { left, op, right } => Some(ConstExpr::Binary {
            left: Box::new(materialize_subroutine_calls(left, constants, budget)?),
            op: *op,
            right: Box::new(materialize_subroutine_calls(right, constants, budget)?),
        }),
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let truth = if real::has_real_type_with(condition, constants.functions()) {
                Some(real::evaluate_budgeted(condition, constants, budget)? != 0.0)
            } else {
                let condition = materialize_subroutine_calls(condition, constants, budget)?;
                eval_const_truth(&condition, constants, budget)?
            };
            match truth {
                Some(true) => {
                    let then_expr = materialize_subroutine_calls(then_expr, constants, budget)?;
                    let else_expr = stub_subroutine_calls(else_expr, constants)?;
                    Some(ConstExpr::Mux {
                        condition: Box::new(ConstExpr::Literal("1'b1".into())),
                        then_expr: Box::new(then_expr),
                        else_expr: Box::new(else_expr),
                    })
                }
                Some(false) => {
                    let else_expr = materialize_subroutine_calls(else_expr, constants, budget)?;
                    let then_expr = stub_subroutine_calls(then_expr, constants)?;
                    Some(ConstExpr::Mux {
                        condition: Box::new(ConstExpr::Literal("1'b0".into())),
                        then_expr: Box::new(then_expr),
                        else_expr: Box::new(else_expr),
                    })
                }
                None => Some(ConstExpr::Mux {
                    condition: Box::new(ConstExpr::Literal("1'bx".into())),
                    then_expr: Box::new(materialize_subroutine_calls(
                        then_expr, constants, budget,
                    )?),
                    else_expr: Box::new(materialize_subroutine_calls(
                        else_expr, constants, budget,
                    )?),
                }),
            }
        }
    }
}

fn format_typed_zero_literal(width: usize, signed: bool) -> String {
    let signing = if signed { "s" } else { "" };
    format!("{width}'{signing}d0")
}

/// Replace subroutine calls in an untaken conditional arm with typed zero
/// literals of their return type so IEEE 1800-2023 width and signedness rules
/// still include the skipped arm without executing its calls.
fn stub_subroutine_calls(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
) -> Option<ConstExpr> {
    if !expr.calls_subroutine() {
        return Some(expr.clone());
    }
    if real::is_real_predicate(expr, constants.functions()) {
        return Some(ConstExpr::Literal("1'b0".into()));
    }
    if real::has_real_type_with(expr, constants.functions()) {
        return None;
    }
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => {
            unreachable!("leaf cannot call a subroutine")
        }
        ConstExpr::Function {
            callee: Callee::Subroutine(name),
            ..
        } => {
            let (width, signed) = constants.functions()?.return_type_in_env(name, constants)?;
            if width == 0 || width > crate::ast::MAX_CONSTANT_VALUE_BITS {
                return None;
            }
            Some(ConstExpr::Literal(format_typed_zero_literal(width, signed)))
        }
        ConstExpr::Function { callee, args, site } => {
            if let Some((width, signed)) = callee.result_type() {
                if width == 0 || width > crate::ast::MAX_CONSTANT_VALUE_BITS {
                    return None;
                }
                return Some(ConstExpr::Literal(format_typed_zero_literal(width, signed)));
            }
            match callee {
                Callee::ElementConditional(_) => {
                    let [value] = args.as_slice() else {
                        return None;
                    };
                    stub_subroutine_calls(value, constants)
                }
                Callee::Object(_) => None,
                _ => Some(ConstExpr::Function {
                    callee: callee.clone(),
                    args: args
                        .iter()
                        .map(|arg| stub_subroutine_calls(arg, constants))
                        .collect::<Option<Vec<_>>>()?,
                    site: *site,
                }),
            }
        }
        ConstExpr::Resize { width, signed, .. } => {
            if *width == 0 || *width > crate::ast::MAX_CONSTANT_VALUE_BITS {
                return None;
            }
            Some(ConstExpr::Literal(format_typed_zero_literal(
                *width, *signed,
            )))
        }
        ConstExpr::Unary { op, expr: operand } => {
            if matches!(
                op,
                UnaryOp::LogicNot | UnaryOp::RedAnd | UnaryOp::RedOr | UnaryOp::RedXor
            ) {
                return Some(ConstExpr::Literal("1'b0".into()));
            }
            Some(ConstExpr::Unary {
                op: *op,
                expr: Box::new(stub_subroutine_calls(operand, constants)?),
            })
        }
        ConstExpr::Select { .. } => Some(ConstExpr::Literal("1'b0".into())),
        ConstExpr::SelectRange {
            expr: operand,
            msb,
            lsb,
            signed,
        } => {
            if msb.calls_subroutine() || lsb.calls_subroutine() {
                return None;
            }
            Some(ConstExpr::SelectRange {
                expr: Box::new(stub_subroutine_calls(operand, constants)?),
                msb: msb.clone(),
                lsb: lsb.clone(),
                signed: *signed,
            })
        }
        ConstExpr::Binary { left, op, right } => {
            if matches!(
                op,
                BinaryOp::LogicAnd
                    | BinaryOp::LogicOr
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::EqCase
                    | BinaryOp::NeCase
                    | BinaryOp::EqWildcard
                    | BinaryOp::NeWildcard
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
            ) {
                return Some(ConstExpr::Literal("1'b0".into()));
            }
            let left = stub_subroutine_calls(left, constants)?;
            let right = if matches!(
                op,
                BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar | BinaryOp::Pow
            ) && right.calls_subroutine()
            {
                ConstExpr::Literal("1'b0".into())
            } else {
                stub_subroutine_calls(right, constants)?
            };
            Some(ConstExpr::Binary {
                left: Box::new(left),
                op: *op,
                right: Box::new(right),
            })
        }
        ConstExpr::Mux {
            then_expr,
            else_expr,
            ..
        } => Some(ConstExpr::Mux {
            condition: Box::new(ConstExpr::Literal("1'b1".into())),
            then_expr: Box::new(stub_subroutine_calls(then_expr, constants)?),
            else_expr: Box::new(stub_subroutine_calls(else_expr, constants)?),
        }),
    }
}

/// Whether `expr` names a constant that has a type, which
/// [`substitute_typed_constants`] replaces with a sized literal.
fn has_typed_constant(
    expr: &ConstExpr,
    constants: &impl Constants,
    types: &HashMap<String, (usize, bool)>,
) -> bool {
    let has = |expr| has_typed_constant(expr, constants, types);
    match expr {
        ConstExpr::Ident(name) => constants.constant(name).is_some() && types.contains_key(name),
        ConstExpr::Literal(_) => false,
        ConstExpr::SelectRange { expr, msb, lsb, .. } => has(expr) || has(msb) || has(lsb),
        ConstExpr::Select { expr, bit } => has(expr) || has(bit),
        ConstExpr::Function { args, .. } => args.iter().any(has),
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => has(expr),
        ConstExpr::Binary { left, right, .. } => has(left) || has(right),
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => has(condition) || has(then_expr) || has(else_expr),
    }
}

/// Evaluate a numeric constant expression in a real context.
///
/// Integral subexpressions retain their integer arithmetic before conversion.
/// Callers that only validate a parameter binding should preserve the original
/// expression so the receiving declaration still supplies its type context.
pub fn eval_const_real_expr(expr: &ConstExpr, constants: &impl Constants) -> Option<f64> {
    real::evaluate(expr, constants)
}

/// Evaluate a literal constant expression without discarding four-state masks.
pub fn eval_const_integral_literal_with_types(
    expr: &ConstExpr,
    constants: &impl Constants,
    types: &HashMap<String, (usize, bool)>,
) -> Option<IntegralLiteral> {
    eval_const_integral_literal_with_lookup(expr, constants, &|name| types.get(name).copied())
}

/// Query only the types of identifiers encountered during substitution.
pub(crate) fn eval_const_integral_literal_with_lookup(
    expr: &ConstExpr,
    constants: &impl Constants,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<IntegralLiteral> {
    eval_const_integral_literal_in_env(expr, constants, types)
}

pub(crate) fn eval_const_integral_literal_in_env(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<IntegralLiteral> {
    eval_const_integral_literal_in_env_budgeted(expr, constants, types, &mut Budget::default())
}

pub(crate) fn eval_const_integral_literal_in_env_budgeted(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
    budget: &mut Budget,
) -> Option<IntegralLiteral> {
    let expr = substitute_typed_constants_with_lookup(expr.clone(), constants, types);
    let expr = if constants.functions().is_some() && expr.calls_subroutine() {
        materialize_subroutine_calls(&expr, constants, budget)?
    } else {
        expr
    };
    integral_literal_from_const_expr(&expr)
}

pub(crate) fn eval_const_expr_with_types_in_env(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
) -> Option<i128> {
    eval_const_expr_with_types_in_env_budgeted(expr, constants, types, &mut Budget::default())
}

pub(crate) fn eval_const_expr_with_types_in_env_budgeted(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
    budget: &mut Budget,
) -> Option<i128> {
    // There are no names to substitute in a literal. Reuse its spelling.
    if matches!(expr, ConstExpr::Literal(_)) {
        return eval_const_expr_in_env_budgeted(expr, constants, budget);
    }
    let expr = substitute_typed_constants_with_lookup(expr.clone(), constants, types);
    eval_const_expr_in_env_budgeted(&expr, constants, budget)
}

/// An assignment supplies a size context before arithmetic is evaluated;
/// the receiving declaration supplies its signedness only after evaluation.
pub(crate) fn eval_const_assignment_in_env(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
    width: usize,
) -> Option<IntegralLiteral> {
    eval_const_assignment_in_env_budgeted(expr, constants, types, width, &mut Budget::default())
}

pub(crate) fn eval_const_assignment_in_env_budgeted(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
    width: usize,
    budget: &mut Budget,
) -> Option<IntegralLiteral> {
    let expr = substitute_typed_constants_with_lookup(expr.clone(), constants, types);
    let expr = if constants.functions().is_some() && expr.calls_subroutine() {
        materialize_subroutine_calls(&expr, constants, budget)?
    } else {
        expr
    };
    let literal = integral_literal_from_const_expr(&expr)?;
    if literal.width >= width {
        Some(literal)
    } else {
        eval_integral_in_context(&expr, width, literal.signed)
    }
}

/// Evaluate a constant expression assigned to a value of `width` and
/// `signed` without discarding X/Z masks.
///
/// The width is the context of the context-determined operands, which are
/// extended before they are evaluated (IEEE 1800-2023 11.6.1, 11.8.2); the
/// value keeps its own signedness until it is converted (11.8.1). A size
/// cast evaluates its operand the same way (6.24.1).
pub fn context_size_const_integral_literal(
    expr: &ConstExpr,
    constants: &impl Constants,
    types: &HashMap<String, (usize, bool)>,
    width: usize,
    signed: bool,
) -> Option<IntegralLiteral> {
    eval_const_integral_literal_with_types(
        &ConstExpr::Resize {
            expr: Box::new(expr.clone()),
            width,
            signed,
        },
        constants,
        types,
    )
}

/// Evaluate an integral expression in the common context of a case-generate.
/// Unlike a cast, an unsigned comparison context prevents sign extension and
/// propagates its width into arithmetic operands before they are evaluated.
pub(crate) fn eval_generate_case_operand(
    expr: &ConstExpr,
    constants: &ConstEnv,
    types: &HashMap<String, (usize, bool)>,
    width: usize,
    signed: bool,
) -> Option<IntegralLiteral> {
    eval_case_operand_in_env(
        expr,
        constants,
        &|name| types.get(name).copied(),
        width,
        signed,
    )
}

pub(crate) fn eval_case_operand_in_env(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
    width: usize,
    signed: bool,
) -> Option<IntegralLiteral> {
    eval_case_operand_in_env_budgeted(
        expr,
        constants,
        types,
        width,
        signed,
        &mut Budget::default(),
    )
}

pub(crate) fn eval_case_operand_in_env_budgeted(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
    width: usize,
    signed: bool,
    budget: &mut Budget,
) -> Option<IntegralLiteral> {
    let expr = substitute_typed_constants_with_lookup(expr.clone(), constants, types);
    let expr = if constants.functions().is_some() && expr.calls_subroutine() {
        materialize_subroutine_calls(&expr, constants, budget)?
    } else {
        expr
    };
    eval_integral_in_context(&expr, width, signed)
}

/// Evaluate a literal operand in an enclosing context of `width` and `signed`.
/// The context reaches the operands of arithmetic, bitwise and conditional
/// operators before they are evaluated (IEEE 1800-2023 11.6.1, 11.8.2).
pub fn eval_integral_in_context(
    expr: &ConstExpr,
    width: usize,
    signed: bool,
) -> Option<IntegralLiteral> {
    if let Some(fill) = unbased_fill_from_const_expr(expr) {
        let mut literal = integral_fill_literal(fill, width)?;
        literal.signed = signed;
        return Some(literal);
    }
    if let ConstExpr::Literal(text) = expr
        && let Some(extension) = unsized_based_xz_extension(text)
    {
        let literal = parse_integral_literal(text)?;
        return Some(resize_integral_literal(literal, width, signed, extension));
    }
    let literal = match expr {
        ConstExpr::Unary { op, expr }
            if matches!(op, UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitNot) =>
        {
            eval_integral_unary(*op, eval_integral_in_context(expr, width, signed)?)
        }
        ConstExpr::Binary { left, op, right }
            if matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
            ) =>
        {
            eval_four_state_binary_literal(
                &eval_integral_in_context(left, width, signed)?,
                *op,
                &eval_integral_in_context(right, width, signed)?,
                signed,
            )?
        }
        ConstExpr::Binary {
            left,
            op: BinaryOp::Pow,
            right,
        } => eval_four_state_binary_literal(
            &eval_integral_in_context(left, width, signed)?,
            BinaryOp::Pow,
            &self_determined_integral_literal(right)?,
            signed,
        )?,
        ConstExpr::Binary { left, op, right }
            if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar) =>
        {
            eval_integral_shift(
                eval_integral_in_context(left, width, signed)?,
                *op,
                self_determined_integral_literal(right)?,
            )
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let then_literal = eval_integral_in_context(then_expr, width, signed)?;
            let else_literal = eval_integral_in_context(else_expr, width, signed)?;
            match integral_literal_truth(&integral_literal_from_const_expr(condition)?) {
                Some(true) => then_literal,
                Some(false) => else_literal,
                None => merge_unknown_integral_literals(then_literal, else_literal),
            }
        }
        _ => integral_literal_from_const_expr(expr)?,
    };
    let extension = signed_extension(&literal, signed && literal.signed);
    Some(resize_integral_literal(literal, width, signed, extension))
}

/// Format an integral parameter whose value is a sign-extended i128 at its declared width.
pub fn format_typed_parameter_literal(value: i128, width: usize, signed: bool) -> String {
    let signing = if signed { "s" } else { "" };
    if width <= 128 {
        let mask = if width == 128 {
            u128::MAX
        } else {
            (1u128 << width) - 1
        };
        let bits = (value as u128) & mask;
        format!("{width}'{signing}d{bits}")
    } else {
        let extension = if value.is_negative() { '1' } else { '0' };
        let high_bits = extension.to_string().repeat(width - 128);
        let low_bits = value as u128;
        format!("{width}'{signing}b{high_bits}{low_bits:0128b}")
    }
}

pub fn format_integral_literal_binary(literal: &IntegralLiteral) -> String {
    let bits = (0..literal.width)
        .rev()
        .map(|bit| {
            let bit = bit as u64;
            if literal.mask.bit(bit) {
                if literal.value.bit(bit) { 'x' } else { 'z' }
            } else if literal.value.bit(bit) {
                '1'
            } else {
                '0'
            }
        })
        .collect::<String>();
    let signing = if literal.signed { "s" } else { "" };
    format!("{}'{signing}b{bits}", literal.width)
}

pub fn substitute_typed_constants(
    expr: ConstExpr,
    constants: &impl Constants,
    types: &HashMap<String, (usize, bool)>,
) -> ConstExpr {
    substitute_typed_constants_with_lookup(expr, constants, &|name| types.get(name).copied())
}

pub(crate) fn substitute_typed_constants_with_lookup(
    expr: ConstExpr,
    constants: &dyn ConstantEnvironment,
    types: &impl Fn(&str) -> Option<(usize, bool)>,
) -> ConstExpr {
    expr.map_values(&mut |name| {
        if let Some(literal) = constants.literal(&name) {
            ConstExpr::Literal(format_integral_literal_binary(literal))
        } else {
            match (constants.get(&name), types(&name)) {
                (Some(value), Some((width, signed))) => {
                    ConstExpr::Literal(format_typed_constant_literal(*value, width, signed))
                }
                _ => ConstExpr::Ident(name),
            }
        }
    })
}

fn format_typed_constant_literal(value: i128, width: usize, signed: bool) -> String {
    let signing = if signed { "s" } else { "" };
    if width <= 128 {
        let mask = if width == 128 {
            u128::MAX
        } else {
            (1u128 << width) - 1
        };
        let bits = (value as u128) & mask;
        format!("{width}'{signing}d{bits}")
    } else {
        let extension = if value.is_negative() { '1' } else { '0' };
        let high_bits = extension.to_string().repeat(width - 128);
        let low_bits = value as u128;
        format!("{width}'{signing}b{high_bits}{low_bits:0128b}")
    }
}

fn integral_binary_operands(
    left: &ConstExpr,
    right: &ConstExpr,
) -> Option<(IntegralLiteral, IntegralLiteral)> {
    let left_fill = unbased_fill_from_const_expr(left);
    let right_fill = unbased_fill_from_const_expr(right);
    Some(match (left_fill, right_fill) {
        (Some(left_fill), Some(right_fill)) => (
            integral_fill_literal(left_fill, 1)?,
            integral_fill_literal(right_fill, 1)?,
        ),
        (Some(fill), None) => {
            let right = integral_literal_from_const_expr(right)?;
            (integral_fill_literal(fill, right.width)?, right)
        }
        (None, Some(fill)) => {
            let left = integral_literal_from_const_expr(left)?;
            let right = integral_fill_literal(fill, left.width)?;
            (left, right)
        }
        (None, None) => (
            integral_literal_from_const_expr(left)?,
            integral_literal_from_const_expr(right)?,
        ),
    })
}

/// Evaluate the operands of a binary operator whose operands share one context
/// (IEEE 1800-2023 11.6.1), returning them with that context's signedness.
fn context_binary_operands(
    left: &ConstExpr,
    right: &ConstExpr,
) -> Option<(IntegralLiteral, IntegralLiteral, bool)> {
    let (left_type, right_type) = integral_binary_operands(left, right)?;
    context_binary_values(left, right, left_type, right_type)
}

fn context_binary_values(
    left: &ConstExpr,
    right: &ConstExpr,
    left_type: IntegralLiteral,
    right_type: IntegralLiteral,
) -> Option<(IntegralLiteral, IntegralLiteral, bool)> {
    let width = left_type.width.max(right_type.width);
    let signed = left_type.signed && right_type.signed;
    // These values were already evaluated in their own expression contexts.
    // IEEE 1800-2023 11.8.2 requires another descent only when the enclosing
    // context changes their size or signedness.
    let in_context = |expr, literal: IntegralLiteral| {
        if literal.width == width && literal.signed == signed {
            Some(literal)
        } else {
            eval_integral_in_context(expr, width, signed)
        }
    };
    Some((
        in_context(left, left_type)?,
        in_context(right, right_type)?,
        signed,
    ))
}

// Generated index bounds combine sized parameters with unsized literals.
// The enclosing expression can widen the arithmetic and make every operand
// unsigned (IEEE 1800-2023 11.8.1, 11.8.2). For add, subtract and multiply,
// reducing modulo 2^width only at the end gives the same low bits. Carry
// both extensions of the leaves until the context is known. A comparison
// or logical test determines its own context before returning one bit.
#[derive(Clone, Copy)]
struct SmallIntegral {
    zero_extended: u128,
    sign_extended: u128,
    width: usize,
    signed: bool,
}

impl SmallIntegral {
    fn bits(self, width: usize, signed: bool) -> u128 {
        let value = if signed {
            self.sign_extended
        } else {
            self.zero_extended
        };
        value & (u128::MAX >> (128 - width))
    }

    fn truth(self) -> bool {
        self.bits(self.width, self.signed) != 0
    }

    fn boolean(value: bool) -> Self {
        Self {
            zero_extended: value.into(),
            sign_extended: value.into(),
            width: 1,
            signed: false,
        }
    }

    fn operand(e: &ConstExpr) -> Option<Self> {
        #[cfg(test)]
        LITERAL_EVALUATIONS.with(|count| count.set(count.get() + 1));
        match e {
            ConstExpr::Literal(text) => {
                let (value, width, signed) = parse_small_bits(text).filter(|v| v.1 <= 128)?;
                Some(Self {
                    zero_extended: value,
                    sign_extended: bits_as_i128(value, width, signed)? as u128,
                    width,
                    signed,
                })
            }
            ConstExpr::Binary { left, op, right } => Self::binary(left, *op, right),
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                let condition = Self::operand(condition)?.truth();
                let a = Self::operand(then_expr)?;
                let b = Self::operand(else_expr)?;
                Some(Self {
                    width: a.width.max(b.width),
                    signed: a.signed && b.signed,
                    ..if condition { a } else { b }
                })
            }
            _ => None,
        }
    }

    fn binary(left: &ConstExpr, op: BinaryOp, right: &ConstExpr) -> Option<Self> {
        let a = Self::operand(left)?;
        if op == BinaryOp::LogicAnd && !a.truth() {
            return Some(Self::boolean(false));
        }
        let b = Self::operand(right)?;
        let width = a.width.max(b.width);
        let signed = a.signed && b.signed;
        let arithmetic = match op {
            BinaryOp::Add => u128::wrapping_add,
            BinaryOp::Sub => u128::wrapping_sub,
            BinaryOp::Mul => u128::wrapping_mul,
            BinaryOp::LogicAnd => return Some(Self::boolean(b.truth())),
            BinaryOp::Ge | BinaryOp::Le => {
                // Bias two's-complement values into unsigned sort order.
                let sign = if signed { 1u128 << (width - 1) } else { 0 };
                let cmp = (a.bits(width, signed) ^ sign).cmp(&(b.bits(width, signed) ^ sign));
                return Some(Self::boolean(if op == BinaryOp::Ge {
                    cmp.is_ge()
                } else {
                    cmp.is_le()
                }));
            }
            _ => return None,
        };
        Some(Self {
            zero_extended: arithmetic(a.zero_extended, b.zero_extended),
            sign_extended: arithmetic(a.sign_extended, b.sign_extended),
            width,
            signed,
        })
    }
}

fn small_binary(left: &ConstExpr, op: BinaryOp, right: &ConstExpr) -> Option<(u128, usize, bool)> {
    let result = SmallIntegral::binary(left, op, right)?;
    Some((
        result.bits(result.width, result.signed),
        result.width,
        result.signed,
    ))
}

fn eval_literal_binary(
    left_expr: &ConstExpr,
    op: BinaryOp,
    right_expr: &ConstExpr,
) -> Option<i128> {
    // The exponent does not take the base's width or unsignedness.
    // Extending both as for multiplication changes negative powers.
    if op == BinaryOp::Pow {
        let base = self_determined_integral_literal(left_expr)?;
        let exponent = self_determined_integral_literal(right_expr)?;
        return eval_four_state_binary(&base, op, &exponent, base.signed);
    }
    if let Some((value, width, signed)) = small_binary(left_expr, op, right_expr) {
        return bits_as_i128(value, width, signed);
    }
    let (mut left, mut right) = integral_binary_operands(left_expr, right_expr)?;
    if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar) {
        let result = eval_integral_shift(left, op, right);
        return integral_literal_as_i128(&result, result.signed);
    }

    if !matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::LogicAnd
            | BinaryOp::LogicOr
            | BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::EqCase
            | BinaryOp::NeCase
            | BinaryOp::EqWildcard
            | BinaryOp::NeWildcard
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
    ) {
        return None;
    }
    if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
        let width = left.width.max(right.width);
        let signed = left.signed && right.signed;
        left =
            resize_integral_literal(left.clone(), width, signed, signed_extension(&left, signed));
        right = resize_integral_literal(
            right.clone(),
            width,
            signed,
            signed_extension(&right, signed),
        );
        return eval_four_state_binary(&left, op, &right, signed);
    }
    let (left, right, signed) = context_binary_values(left_expr, right_expr, left, right)?;
    eval_four_state_binary(&left, op, &right, signed)
}

fn eval_four_state_binary(
    left: &IntegralLiteral,
    op: BinaryOp,
    right: &IntegralLiteral,
    signed: bool,
) -> Option<i128> {
    let result = eval_four_state_binary_literal(left, op, right, signed)?;
    integral_literal_as_i128(&result, result.signed)
}

fn eval_four_state_binary_literal(
    left: &IntegralLiteral,
    op: BinaryOp,
    right: &IntegralLiteral,
    signed: bool,
) -> Option<IntegralLiteral> {
    if matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::Pow
    ) {
        let width = left.width;
        let modulus = BigUint::from(1u8) << width;
        let width_mask = &modulus - BigUint::from(1u8);
        let negative_power = op == BinaryOp::Pow
            && right.signed
            && right.width != 0
            && right.value.bit((right.width - 1) as u64);
        // Arithmetic propagates any X/Z bit to the entire result, retaining
        // the common operand width and signedness. Division by zero does too.
        if left.mask != BigUint::default()
            || right.mask != BigUint::default()
            || (matches!(op, BinaryOp::Div | BinaryOp::Mod) && right.value == BigUint::default())
            || (negative_power && left.value == BigUint::default())
        {
            return Some(IntegralLiteral {
                width,
                signed,
                value: width_mask.clone(),
                mask: width_mask,
            });
        }
        let value = match op {
            BinaryOp::Add => (&left.value + &right.value) & &width_mask,
            BinaryOp::Sub => (&left.value + &modulus - &right.value) & &width_mask,
            BinaryOp::Mul => (&left.value * &right.value) & &width_mask,
            // IEEE 1800-2023 Table 11-4. For a negative exponent
            // only +1 and signed -1 yield a nonzero integral result.
            BinaryOp::Pow if negative_power => {
                if signed && left.value == width_mask {
                    if right.value.bit(0) {
                        width_mask
                    } else {
                        BigUint::from(1u8)
                    }
                } else if left.value == BigUint::from(1u8) {
                    BigUint::from(1u8)
                } else {
                    BigUint::default()
                }
            }
            BinaryOp::Pow => left.value.modpow(&right.value, &modulus),
            BinaryOp::Div | BinaryOp::Mod => {
                let negative = |literal: &IntegralLiteral| {
                    signed && width != 0 && literal.value.bit((width - 1) as u64)
                };
                let magnitude = |literal: &IntegralLiteral| {
                    if negative(literal) {
                        &modulus - &literal.value
                    } else {
                        literal.value.clone()
                    }
                };
                let (value, negative) = if op == BinaryOp::Div {
                    (
                        magnitude(left) / magnitude(right),
                        negative(left) ^ negative(right),
                    )
                } else {
                    (magnitude(left) % magnitude(right), negative(left))
                };
                if negative && value != BigUint::default() {
                    &modulus - value
                } else {
                    value
                }
            }
            _ => unreachable!(),
        };
        return Some(IntegralLiteral {
            width,
            signed,
            value,
            mask: BigUint::default(),
        });
    }
    if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
        let left = integral_literal_truth(left);
        let right = integral_literal_truth(right);
        let truth = match op {
            BinaryOp::LogicAnd if left == Some(false) || right == Some(false) => Some(false),
            BinaryOp::LogicAnd if left == Some(true) && right == Some(true) => Some(true),
            BinaryOp::LogicOr if left == Some(true) || right == Some(true) => Some(true),
            BinaryOp::LogicOr if left == Some(false) && right == Some(false) => Some(false),
            _ => None,
        };
        return Some(integral_literal_from_truth(truth));
    }
    if matches!(
        op,
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    ) {
        // Relational comparisons are unknown if either operand contains X/Z,
        // even when known bits alone would establish an ordering.
        if left.mask != BigUint::default() || right.mask != BigUint::default() {
            return Some(integral_literal_from_truth(None));
        }
        let negative = |literal: &IntegralLiteral| {
            signed && literal.width != 0 && literal.value.bit((literal.width - 1) as u64)
        };
        let ordering = negative(right)
            .cmp(&negative(left))
            .then_with(|| left.value.cmp(&right.value));
        let truth = match op {
            BinaryOp::Lt => ordering.is_lt(),
            BinaryOp::Le => ordering.is_le(),
            BinaryOp::Gt => ordering.is_gt(),
            BinaryOp::Ge => ordering.is_ge(),
            _ => unreachable!(),
        };
        return Some(integral_literal_from_truth(Some(truth)));
    }
    if matches!(
        op,
        BinaryOp::EqCase | BinaryOp::NeCase | BinaryOp::EqWildcard | BinaryOp::NeWildcard
    ) {
        let equal = if matches!(op, BinaryOp::EqCase | BinaryOp::NeCase) {
            Some(left.value == right.value && left.mask == right.mask)
        } else {
            let width_mask = (BigUint::from(1u8) << left.width) - BigUint::from(1u8);
            let compare_mask = &width_mask ^ &right.mask;
            let definite_compare = &compare_mask & (&width_mask ^ &left.mask);
            if ((&left.value ^ &right.value) & definite_compare) != BigUint::default() {
                Some(false)
            } else if (&left.mask & compare_mask) != BigUint::default() {
                None
            } else {
                Some(true)
            }
        };
        return Some(integral_literal_from_truth(equal.map(|equal| {
            equal ^ matches!(op, BinaryOp::NeCase | BinaryOp::NeWildcard)
        })));
    }
    if !matches!(
        op,
        BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Eq | BinaryOp::Ne
    ) {
        return None;
    }

    let width = left.width;
    let width_mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    let left_known = &width_mask ^ &left.mask;
    let right_known = &width_mask ^ &right.mask;
    if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
        // A definite mismatch decides equality even if other bits are X/Z.
        // Otherwise any unknown bit leaves a one-bit X result.
        let mismatch = (&left.value ^ &right.value) & (&left_known & &right_known);
        let equal = if mismatch != BigUint::default() {
            Some(false)
        } else if left.mask != BigUint::default() || right.mask != BigUint::default() {
            None
        } else {
            Some(true)
        };
        return Some(integral_literal_from_truth(
            equal.map(|equal| equal ^ (op == BinaryOp::Ne)),
        ));
    }
    let left_one = &left.value & &left_known;
    let right_one = &right.value & &right_known;
    let left_zero = &left_known ^ &left_one;
    let right_zero = &right_known ^ &right_one;
    let (known_zero, known_one) = match op {
        BinaryOp::BitAnd => (left_zero | right_zero, left_one & right_one),
        BinaryOp::BitOr => (left_zero & right_zero, left_one | right_one),
        BinaryOp::BitXor => {
            let known = &left_known & &right_known;
            let one = (&left.value ^ &right.value) & &known;
            (&known ^ &one, one)
        }
        _ => unreachable!(),
    };
    let known = &known_zero | &known_one;
    let mask = &width_mask ^ known;
    Some(IntegralLiteral {
        width,
        signed,
        value: known_one | &mask,
        mask,
    })
}

fn integral_literal_from_truth(truth: Option<bool>) -> IntegralLiteral {
    IntegralLiteral {
        width: 1,
        signed: false,
        value: BigUint::from(truth.unwrap_or(true) as u8),
        mask: BigUint::from(truth.is_none() as u8),
    }
}

pub(crate) fn integral_literal_truth(literal: &IntegralLiteral) -> Option<bool> {
    let width_mask = (BigUint::from(1u8) << literal.width) - BigUint::from(1u8);
    let known = width_mask ^ &literal.mask;
    if (&literal.value & known) != BigUint::default() {
        Some(true)
    } else if literal.mask == BigUint::default() {
        Some(false)
    } else {
        None
    }
}

fn eval_const_truth(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<Option<bool>> {
    if real::has_real_type_with(expr, constants.functions()) {
        return real::evaluate_budgeted(expr, constants, budget).map(|value| Some(value != 0.0));
    }
    if let Some(literal) = integral_literal_from_const_expr(expr) {
        return Some(integral_literal_truth(&literal));
    }
    eval_const_expr_in_env_budgeted(expr, constants, budget).map(|value| Some(value != 0))
}

fn merge_unknown_const_mux_arms(
    then_expr: &ConstExpr,
    else_expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<i128> {
    if let (Some(then_value), Some(else_value)) = (
        eval_const_expr_in_env_budgeted(then_expr, constants, budget),
        eval_const_expr_in_env_budgeted(else_expr, constants, budget),
    ) && then_value == else_value
    {
        return Some(then_value);
    }

    let then_literal = integral_literal_from_const_expr(then_expr)?;
    let else_literal = integral_literal_from_const_expr(else_expr)?;
    let merged = merge_unknown_integral_literals(then_literal, else_literal);
    integral_literal_as_i128(&merged, merged.signed)
}

fn merge_unknown_integral_literals(
    mut then_literal: IntegralLiteral,
    mut else_literal: IntegralLiteral,
) -> IntegralLiteral {
    let width = then_literal.width.max(else_literal.width);
    let signed = then_literal.signed && else_literal.signed;
    let then_extension = signed_extension(&then_literal, signed);
    let else_extension = signed_extension(&else_literal, signed);
    then_literal = resize_integral_literal(then_literal, width, signed, then_extension);
    else_literal = resize_integral_literal(else_literal, width, signed, else_extension);

    let width_mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    // IEEE 1800-2023 11.4.11, Table 11-20. Only matching known
    // bits survive. Even Z in both operands becomes X.
    let mask =
        ((&then_literal.value ^ &else_literal.value) | then_literal.mask | else_literal.mask)
            & &width_mask;
    IntegralLiteral {
        width,
        signed,
        value: (then_literal.value & width_mask) | &mask,
        mask,
    }
}

// Shift operands are self-determined. Shift the value and X/Z mask together,
// replicating the sign bit only for signed arithmetic right shifts.
fn eval_integral_shift(
    mut left: IntegralLiteral,
    op: BinaryOp,
    right: IntegralLiteral,
) -> IntegralLiteral {
    let width = left.width;
    let width_mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    if right.mask != BigUint::default() {
        left.value = width_mask.clone();
        left.mask = width_mask;
        return left;
    }
    // A shift count is unsigned; counts too large for usize shift out all bits.
    let amount = usize::try_from(&right.value).unwrap_or(width).min(width);
    let shift = |bits: &BigUint| {
        if op == BinaryOp::Shl {
            (bits << amount) & &width_mask
        } else {
            let mut result = bits >> amount;
            if op == BinaryOp::Sar && left.signed && width != 0 && bits.bit((width - 1) as u64) {
                result |= (&width_mask << (width - amount)) & &width_mask;
            }
            result
        }
    };
    left.value = shift(&left.value);
    left.mask = shift(&left.mask);
    left
}

fn self_determined_integral_literal(expr: &ConstExpr) -> Option<IntegralLiteral> {
    if let Some(fill) = unbased_fill_from_const_expr(expr) {
        integral_fill_literal(fill, 1)
    } else {
        integral_literal_from_const_expr(expr)
    }
}

#[cfg(test)]
thread_local! {
    static LITERAL_EVALUATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The packed value of the string an integral value makes: its bytes,
/// most significant first, without NUL bytes, as a string holds no NUL
/// byte (IEEE 1800-2023 6.16). `None` for a value with unknown bits.
pub(crate) fn packed_string_literal(operand: &IntegralLiteral) -> Option<IntegralLiteral> {
    if operand.mask.bits() != 0 {
        return None;
    }
    let bytes: Vec<u8> = literal_bytes(operand)
        .into_iter()
        .filter(|byte| *byte != 0)
        .collect();
    Some(IntegralLiteral {
        // The empty string literal is one NUL byte (5.9).
        width: (bytes.len() * 8).max(8),
        signed: false,
        value: BigUint::from_bytes_be(&bytes),
        mask: BigUint::default(),
    })
}

/// The bytes of the packed value `literal`, the most significant first.
fn literal_bytes(literal: &IntegralLiteral) -> Vec<u8> {
    let bytes = literal.value.to_bytes_be();
    let width = literal.width.div_ceil(8);
    let mut padded = vec![0; width.saturating_sub(bytes.len())];
    padded.extend(&bytes[bytes.len().saturating_sub(width)..]);
    padded
}

/// The packed value of the string `$sformatf` makes of constant `operands`,
/// a format and its values, as the call makes it at run time (IEEE 1800-2023
/// 21.2.1, 21.3.3). `None` for unknown bits outside binary data fields and for a
/// conversion that is not folded: one with a field width other than `0`, or
/// other than `%d`, `%h`, `%x`, `%o`, `%b`, `%c`, `%s`, `%u` and `%z`.
/// The longest string a constant `$sformatf` gives, in bytes: 65,536 bits.
const MAX_FORMAT_BYTES: usize = 65_536 / 8;

pub(crate) fn constant_format(operands: &[IntegralLiteral]) -> Option<IntegralLiteral> {
    use num_bigint::BigInt;
    let (format, values) = operands.split_first()?;
    if format.mask.bits() != 0 {
        return None;
    }
    // Formatting a wider operand could allocate a string of its whole
    // width (or the modulus of its type) before the result is measured;
    // the result holds at most 65,536 bits in any case.
    if operands.iter().any(|operand| operand.width > 65_536) {
        return None;
    }
    let mut values = values.iter();
    // The runtime formatter reads a format value without its NUL bytes,
    // so a NUL in the template is not a directive character: `%\0d` is
    // `%d`, not `%0d`.
    let template: Vec<u8> = literal_bytes(format)
        .into_iter()
        .filter(|byte| *byte != 0)
        .collect();
    let mut text = Vec::new();
    let mut input = template.iter().copied();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            text.push(byte);
            continue;
        }
        let mut conversion = input.next()?;
        if conversion == b'%' {
            text.push(b'%');
            continue;
        }
        // `%0d` prints no leading spaces or zeros (21.2.1.3).
        let minimal = conversion == b'0';
        if minimal {
            conversion = input.next()?;
        }
        let value = values.next()?;
        let conversion = conversion.to_ascii_lowercase();
        if value.mask.bits() != 0 && !matches!(conversion, b'u' | b'z') {
            return None;
        }
        let modulus = BigUint::from(1u8) << value.width;
        // Padded by hand: `format!` takes no field width above 65,535,
        // and a value may be 65,536 bits wide.
        let padded = |digits: String, width: usize, fill: u8| {
            let mut bytes = vec![fill; width.saturating_sub(digits.len())];
            bytes.extend(digits.into_bytes());
            bytes
        };
        let radix_digits = |radix: u32, bits: usize| {
            let width = if minimal {
                0
            } else {
                value.width.div_ceil(bits)
            };
            padded(value.value.to_str_radix(radix), width, b'0')
        };
        match conversion {
            b'u' | b'z' => text.extend(celox_design::unformatted_integral_bytes(
                &value.value,
                Some(&value.mask),
                value.width,
                conversion == b'z',
            )),
            b'd' => {
                let negative =
                    value.signed && value.width > 0 && value.value.bit(value.width as u64 - 1);
                let digits = if negative {
                    format!(
                        "-{}",
                        BigInt::from(modulus.clone()) - BigInt::from(value.value.clone())
                    )
                } else {
                    value.value.to_string()
                };
                // The width of the largest value of the type, with its sign.
                let width = if minimal {
                    0
                } else if value.signed {
                    (modulus >> 1usize).to_string().len() + 1
                } else {
                    (modulus - 1u8).to_string().len()
                };
                text.extend(padded(digits, width, b' '));
            }
            b'h' | b'x' => text.extend(radix_digits(16, 4)),
            b'o' => text.extend(radix_digits(8, 3)),
            b'b' => text.extend(radix_digits(2, 1)),
            b'c' => text.extend(value.value.to_bytes_le().first()),
            b's' => {
                // The characters of the value without its leading zero
                // bytes (21.2.1.7), right-justified in the width of the
                // value unless the field width is `0`, as other values are.
                let bytes = literal_bytes(value);
                let characters = &bytes[bytes
                    .iter()
                    .position(|byte| *byte != 0)
                    .unwrap_or(bytes.len())..];
                if !minimal {
                    text.resize(text.len() + bytes.len() - characters.len(), b' ');
                }
                text.extend(characters);
            }
            _ => return None,
        }
        // The result holds at most 65,536 bits: stop as soon as the text
        // cannot fit, without its NUL bytes, which the result drops.
        if text.len() > MAX_FORMAT_BYTES {
            text.retain(|byte| *byte != 0);
            if text.len() > MAX_FORMAT_BYTES {
                return None;
            }
        }
    }
    // Every value has a conversion (21.3.3), and the result is a string,
    // which holds no NUL byte (6.16).
    text.retain(|byte| *byte != 0);
    if values.next().is_some() || text.len() > MAX_FORMAT_BYTES {
        return None;
    }
    Some(IntegralLiteral {
        // The empty string literal is one NUL byte (5.9).
        width: (text.len() * 8).max(8),
        signed: false,
        value: BigUint::from_bytes_be(&text),
        mask: BigUint::default(),
    })
}

fn integral_literal_from_const_expr(expr: &ConstExpr) -> Option<IntegralLiteral> {
    #[cfg(test)]
    LITERAL_EVALUATIONS.with(|count| count.set(count.get() + 1));
    match expr {
        ConstExpr::Literal(literal) => parse_integral_literal(literal),
        ConstExpr::Resize {
            expr,
            width,
            signed,
        } => {
            if let Some(fill) = unbased_fill_from_const_expr(expr) {
                let mut literal = integral_fill_literal(fill, *width)?;
                literal.signed = *signed;
                return Some(literal);
            }
            let operand = self_determined_integral_literal(expr)?;
            let operand = if *width <= operand.width {
                operand
            } else {
                eval_integral_in_context(expr, *width, operand.signed)?
            };
            let extension = signed_extension(&operand, operand.signed);
            Some(resize_integral_literal(operand, *width, *signed, extension))
        }
        // User functions are evaluated by the numeric fallback with the
        // caller's environment.
        ConstExpr::Function {
            callee: Callee::System(function),
            args,
            ..
        } => {
            if let SystemFunction::Signed | SystemFunction::Unsigned = function {
                let [arg] = args.as_slice() else { return None };
                let mut literal = self_determined_integral_literal(arg)?;
                literal.signed = *function == SystemFunction::Signed;
                return Some(literal);
            }
            // The ceiling of the base-2 logarithm of an operand of any width,
            // as an unsigned value (20.8.1).
            if *function == SystemFunction::Clog2
                && let [arg] = args.as_slice()
                && let Some(operand) = self_determined_integral_literal(arg)
                && operand.mask == BigUint::default()
            {
                let result = clog2_biguint(&operand.value);
                let (width, signed) = function.result_type()?;
                return parse_integral_literal(&format_typed_constant_literal(
                    result, width, signed,
                ));
            }
            let (width, signed) = function.result_type()?;
            let value =
                eval_system_function(*function, args, &HashMap::default(), &mut Budget::default())?;
            parse_integral_literal(&format_typed_constant_literal(value, width, signed))
        }
        // A constant string value, as `$typename` makes of its type name,
        // is the packed value of its bytes (6.16).
        ConstExpr::Function {
            callee: Callee::String(StringOp::FromBits),
            args,
            ..
        } => {
            let [arg] = args.as_slice() else { return None };
            packed_string_literal(&integral_literal_from_const_expr(arg)?)
        }
        // `$sformatf` of constants is a constant system function call (IEEE
        // 1800-2023 11.2.1): the packed value of the string it makes.
        ConstExpr::Function {
            callee: Callee::String(StringOp::Format { .. }),
            args,
            ..
        } => constant_format(
            &args
                .iter()
                .map(integral_literal_from_const_expr)
                .collect::<Option<Vec<_>>>()?,
        ),
        ConstExpr::Function { .. } => None,
        ConstExpr::SelectRange {
            expr,
            msb,
            lsb,
            signed,
        } => {
            let two_state = matches!(
                expr.as_ref(),
                ConstExpr::Unary {
                    op: UnaryOp::ToTwoState,
                    ..
                }
            );
            let operand = integral_literal_from_const_expr(expr)?;
            let msb = integral_literal_from_const_expr(msb)?;
            let lsb = integral_literal_from_const_expr(lsb)?;
            let msb = integral_literal_as_i128(&msb, msb.signed)?;
            let lsb = integral_literal_as_i128(&lsb, lsb.signed)?;
            let low = msb.min(lsb);
            let width = usize::try_from(msb.abs_diff(lsb)).ok()?.checked_add(1)?;
            if width > crate::ast::MAX_CONSTANT_VALUE_BITS {
                return None;
            }
            let oob = if two_state {
                (false, false)
            } else {
                (true, true)
            };
            let mut value = BigUint::default();
            let mut mask = BigUint::default();
            for offset in 0..width {
                let index = usize::try_from(low.checked_add(i128::try_from(offset).ok()?)?)
                    .ok()
                    .filter(|index| *index < operand.width);
                let (v, m) = index.map_or(oob, |index| {
                    (
                        operand.value.bit(index as u64),
                        operand.mask.bit(index as u64),
                    )
                });
                value.set_bit(offset as u64, v);
                mask.set_bit(offset as u64, m);
            }
            Some(IntegralLiteral {
                width,
                signed: *signed,
                value,
                mask,
            })
        }
        ConstExpr::Select { expr, bit } => {
            let two_state = matches!(
                expr.as_ref(),
                ConstExpr::Unary {
                    op: UnaryOp::ToTwoState,
                    ..
                }
            );
            let literal = integral_literal_from_const_expr(expr)?;
            let bit = integral_literal_from_const_expr(bit)?;
            let oob = || {
                if two_state {
                    integral_literal_from_truth(Some(false))
                } else {
                    integral_literal_from_truth(None)
                }
            };
            if bit.mask != BigUint::default()
                || (bit.signed && bit.width != 0 && bit.value.bit((bit.width - 1) as u64))
            {
                return Some(oob());
            }
            let Some(index) = usize::try_from(&bit.value)
                .ok()
                .filter(|i| *i < literal.width)
            else {
                return Some(oob());
            };
            Some(IntegralLiteral {
                width: 1,
                signed: false,
                value: BigUint::from(literal.value.bit(index as u64) as u8),
                mask: BigUint::from(literal.mask.bit(index as u64) as u8),
            })
        }
        ConstExpr::Binary { left, op, right }
            if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::Sar) =>
        {
            Some(eval_integral_shift(
                self_determined_integral_literal(left)?,
                *op,
                self_determined_integral_literal(right)?,
            ))
        }
        ConstExpr::Unary { op, expr } => {
            let operand = if matches!(op, UnaryOp::RedAnd | UnaryOp::RedOr | UnaryOp::RedXor)
                && let Some(fill) = unbased_fill_from_const_expr(expr)
            {
                // Reduction operands are self-determined, so an unbased
                // unsized fill contributes one bit (not an integer's width).
                integral_fill_literal(fill, 1)?
            } else {
                integral_literal_from_const_expr(expr)?
            };
            Some(eval_integral_unary(*op, operand))
        }
        ConstExpr::Binary { left, op, right }
            if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) =>
        {
            // Logical operands are self-determined; only the truth result
            // has width one, including an unknown result.
            let left = integral_literal_from_const_expr(left)?;
            // IEEE 1800-2023 11.3.5: do not evaluate a skipped operand,
            // which can legally reference an unbounded parameter (6.20.7).
            let truth = integral_literal_truth(&left);
            if (*op == BinaryOp::LogicAnd && truth == Some(false))
                || (*op == BinaryOp::LogicOr && truth == Some(true))
            {
                return Some(integral_literal_from_truth(truth));
            }
            let right = integral_literal_from_const_expr(right)?;
            eval_four_state_binary_literal(&left, *op, &right, false)
        }
        // The result of `**` takes the type of its base; the exponent is
        // self-determined and does not take part in sizing.
        ConstExpr::Binary {
            left,
            op: BinaryOp::Pow,
            right,
        } => {
            let base = integral_literal_from_const_expr(left)?;
            let exponent = integral_literal_from_const_expr(right)?;
            let signed = base.signed;
            eval_four_state_binary_literal(&base, BinaryOp::Pow, &exponent, signed)
        }
        ConstExpr::Binary { left, op, right }
            if matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod
                    | BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::EqCase
                    | BinaryOp::NeCase
                    | BinaryOp::EqWildcard
                    | BinaryOp::NeWildcard
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
            ) =>
        {
            let (left, right, signed) = context_binary_operands(left, right)?;
            eval_four_state_binary_literal(&left, *op, &right, signed)
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            let then_literal = integral_literal_from_const_expr(then_expr)?;
            let else_literal = integral_literal_from_const_expr(else_expr)?;
            let arm_width = |expr, width| {
                if unbased_fill_from_const_expr(expr).is_some() {
                    1
                } else {
                    width
                }
            };
            let width = arm_width(then_expr, then_literal.width)
                .max(arm_width(else_expr, else_literal.width));
            let signed = then_literal.signed && else_literal.signed;
            let resize_arm = |expr: &ConstExpr, literal: IntegralLiteral| {
                if let Some(fill) = unbased_fill_from_const_expr(expr) {
                    let mut literal = integral_fill_literal(fill, width)?;
                    literal.signed = signed;
                    return Some(literal);
                }
                if literal.width == width && literal.signed == signed {
                    Some(literal)
                } else {
                    eval_integral_in_context(expr, width, signed)
                }
            };
            let then_literal = resize_arm(then_expr, then_literal)?;
            let else_literal = resize_arm(else_expr, else_literal)?;
            match integral_literal_truth(&integral_literal_from_const_expr(condition)?) {
                Some(true) => Some(then_literal),
                Some(false) => Some(else_literal),
                None => Some(merge_unknown_integral_literals(then_literal, else_literal)),
            }
        }
        _ => None,
    }
}

pub(crate) fn integral_literal_as_i128(literal: &IntegralLiteral, signed: bool) -> Option<i128> {
    if literal.width > 128 || literal.mask != BigUint::default() {
        return None;
    }
    bits_as_i128(u128::try_from(&literal.value).ok()?, literal.width, signed)
}

fn bits_as_i128(value: u128, width: usize, signed: bool) -> Option<i128> {
    // The constant environment stores unsigned 128-bit values as bit patterns.
    if width == 128 {
        return Some(value as i128);
    }
    if !signed || width == 0 || value & (1u128 << (width - 1)) == 0 {
        return i128::try_from(value).ok();
    }
    // Extend the sign as a bit pattern: 2^127 is not a positive i128.
    Some((value | (u128::MAX << width)) as i128)
}

/// The value of a literal wider than 128 bits in the i128 slot of the
/// constant environment, which holds it sign-extended from bit 127 (as
/// typed substitution restores it); `None` for any other value.
pub(crate) fn wide_integral_literal_as_i128(literal: &IntegralLiteral) -> Option<i128> {
    if literal.mask != BigUint::default() {
        return None;
    }
    let high = &literal.value >> 127usize;
    let all_ones = (BigUint::from(1u8) << literal.width.checked_sub(127)?) - BigUint::from(1u8);
    if high != BigUint::default() && high != all_ones {
        return None;
    }
    let low = &literal.value & BigUint::from(u128::MAX);
    Some(u128::try_from(low).ok()? as i128)
}

fn eval_integral_unary(op: UnaryOp, mut literal: IntegralLiteral) -> IntegralLiteral {
    let modulus = BigUint::from(1u8) << literal.width;
    let width_mask = &modulus - BigUint::from(1u8);
    match op {
        UnaryOp::Plus | UnaryOp::Minus if literal.mask != BigUint::default() => {
            literal.value = width_mask.clone();
            literal.mask = width_mask;
        }
        UnaryOp::Plus => {}
        UnaryOp::Minus => {
            if literal.value != BigUint::default() {
                literal.value = modulus - literal.value;
            }
        }
        UnaryOp::BitNot => {
            let known = &width_mask ^ &literal.mask;
            literal.value = ((&width_mask ^ literal.value) & known) | &literal.mask;
        }
        UnaryOp::LogicNot => {
            return integral_literal_from_truth(
                integral_literal_truth(&literal).map(|truth| !truth),
            );
        }
        UnaryOp::ToTwoState => {
            literal.value &= width_mask ^ &literal.mask;
            literal.mask = BigUint::default();
        }
        UnaryOp::RedAnd => {
            // A known zero dominates any X/Z bits; otherwise all bits must
            // be known ones for the reduction to be true.
            let truth = if (&literal.value | &literal.mask) != width_mask {
                Some(false)
            } else if literal.mask == BigUint::default() {
                Some(true)
            } else {
                None
            };
            return integral_literal_from_truth(truth);
        }
        UnaryOp::RedOr => return integral_literal_from_truth(integral_literal_truth(&literal)),
        UnaryOp::RedXor => {
            let truth = (literal.mask == BigUint::default()).then(|| {
                literal
                    .value
                    .iter_u64_digits()
                    .fold(false, |parity, digit| {
                        parity ^ (digit.count_ones() % 2 != 0)
                    })
            });
            return integral_literal_from_truth(truth);
        }
    }
    literal
}

fn eval_literal_four_state_equality(
    left: &ConstExpr,
    op: BinaryOp,
    right: &ConstExpr,
) -> Option<bool> {
    let ConstExpr::Literal(left_text) = left else {
        return None;
    };
    let ConstExpr::Literal(right_text) = right else {
        return None;
    };
    let left_fill = unbased_fill_literal(left_text);
    let right_fill = unbased_fill_literal(right_text);
    let (mut left, mut right) = match (left_fill, right_fill) {
        (Some(left_fill), Some(right_fill)) => (
            integral_fill_literal(left_fill, 1)?,
            integral_fill_literal(right_fill, 1)?,
        ),
        (Some(fill), None) => {
            let right = parse_integral_literal(right_text)?;
            (integral_fill_literal(fill, right.width)?, right)
        }
        (None, Some(fill)) => {
            let left = parse_integral_literal(left_text)?;
            let right = integral_fill_literal(fill, left.width)?;
            (left, right)
        }
        (None, None) => (
            parse_integral_literal(left_text)?,
            parse_integral_literal(right_text)?,
        ),
    };
    let width = left.width.max(right.width);
    let signed = left.signed && right.signed;
    let left_extension =
        unsized_based_xz_extension(left_text).unwrap_or_else(|| signed_extension(&left, signed));
    let right_extension =
        unsized_based_xz_extension(right_text).unwrap_or_else(|| signed_extension(&right, signed));
    left = resize_integral_literal(left, width, signed, left_extension);
    right = resize_integral_literal(right, width, signed, right_extension);
    integral_literal_truth(&eval_four_state_binary_literal(&left, op, &right, signed)?)
}

fn unbased_fill_literal(value: &str) -> Option<char> {
    single_fill_character(value.trim())
}

fn single_fill_character(value: &str) -> Option<char> {
    let mut chars = value.strip_prefix('\'')?.chars();
    let fill = chars.next()?;
    chars.next().is_none().then(|| fill.to_ascii_lowercase())
}

fn unbased_fill_from_const_expr(expr: &ConstExpr) -> Option<char> {
    let ConstExpr::Literal(value) = expr else {
        return None;
    };
    unbased_fill_literal(value)
}

fn integral_fill_literal(fill: char, width: usize) -> Option<IntegralLiteral> {
    let all_ones = (BigUint::from(1u8) << width) - BigUint::from(1u8);
    let (value, mask) = match fill {
        '0' => (BigUint::default(), BigUint::default()),
        '1' => (all_ones, BigUint::default()),
        'x' => (all_ones.clone(), all_ones),
        'z' | '?' => (BigUint::default(), all_ones),
        _ => return None,
    };
    Some(IntegralLiteral {
        width,
        signed: false,
        value,
        mask,
    })
}

fn signed_extension(literal: &IntegralLiteral, signed: bool) -> (bool, bool) {
    if !signed || literal.width == 0 {
        return (false, false);
    }
    let sign_bit = (literal.width - 1) as u64;
    (literal.value.bit(sign_bit), literal.mask.bit(sign_bit))
}

/// The value of a call of a system function with constant arguments.
fn eval_system_function(
    function: SystemFunction,
    args: &[ConstExpr],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<i128> {
    if matches!(
        function,
        SystemFunction::Rtoi | SystemFunction::Realtobits | SystemFunction::Shortrealtobits
    ) {
        let [arg] = args else {
            return None;
        };
        let value = real::evaluate_budgeted(arg, constants, budget)?;
        return Some(match function {
            SystemFunction::Rtoi => celox_design::eval_float_unary(
                celox_design::FloatUnaryOp::ToSigned {
                    width: 32,
                    round: false,
                },
                celox_design::FloatPrecision::F64,
                value.to_bits(),
            ) as u32 as i32 as i128,
            SystemFunction::Realtobits => i128::from(value.to_bits()),
            SystemFunction::Shortrealtobits => i128::from((value as f32).to_bits()),
            _ => unreachable!(),
        });
    }
    if function == SystemFunction::Countbits {
        let (arg, controls) = args.split_first()?;
        if controls.is_empty() {
            return None;
        }
        let operand = const_countbits_literal(arg, constants, budget)?;
        // Control arguments are converted to logic: only their LSB matters.
        // A set of states prevents duplicate controls from counting twice.
        let mut states = [false; 4];
        for control in controls {
            let literal = const_countbits_literal(control, constants, budget)?;
            let state = literal.value.bit(0) as usize + 2 * literal.mask.bit(0) as usize;
            states[state] = true;
        }
        let all = (BigUint::from(1u8) << operand.width) - BigUint::from(1u8);
        let inverted_value = &all ^ &operand.value;
        let known = &all ^ &operand.mask;
        let state_bits = [
            &inverted_value & &known,
            &operand.value & &known,
            &inverted_value & &operand.mask,
            &operand.value & &operand.mask,
        ];
        let count = state_bits
            .iter()
            .zip(states)
            .filter(|(_, selected)| *selected)
            .map(|(bits, _)| bits.iter_u64_digits().map(u64::count_ones).sum::<u32>())
            .sum::<u32>();
        return Some(count as i32 as i128);
    }
    let [arg] = args else {
        return None;
    };
    let mut ones = || {
        let value = const_expr_known_one_bits(arg, constants, budget)?;
        Some(value.iter_u64_digits().map(u64::count_ones).sum::<u32>())
    };
    match function {
        SystemFunction::Signed | SystemFunction::Unsigned => {
            let literal = self_determined_integral_literal(arg)?;
            integral_literal_as_i128(&literal, function == SystemFunction::Signed)
        }
        SystemFunction::Clog2 => {
            if let Some(operand) = self_determined_integral_literal(arg) {
                return (operand.mask == BigUint::default()).then(|| clog2_biguint(&operand.value));
            }
            clog2(eval_const_expr_in_env_budgeted(arg, constants, budget)?)
        }
        SystemFunction::Isunknown => {
            if let Some(literal) = self_determined_integral_literal(arg) {
                Some((literal.mask != BigUint::default()) as i128)
            } else {
                eval_const_expr_in_env_budgeted(arg, constants, budget).map(|_| 0)
            }
        }
        SystemFunction::Countones => Some(ones()? as i32 as i128),
        SystemFunction::Onehot => Some((ones()? == 1) as i128),
        SystemFunction::Onehot0 => Some((ones()? <= 1) as i128),
        _ => None,
    }
}

fn const_countbits_literal(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<IntegralLiteral> {
    self_determined_integral_literal(expr).or_else(|| {
        let value = eval_const_expr_in_env_budgeted(expr, constants, budget)?;
        parse_integral_literal(&format_typed_constant_literal(value, 32, true))
    })
}

fn const_expr_known_one_bits(
    expr: &ConstExpr,
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<BigUint> {
    if let Some(literal) = self_determined_integral_literal(expr) {
        // IEEE 1800-2023 20.9 counts only bits equal to 1; X/Z do not
        // contribute, and onehot/onehot0 always return a two-state bit.
        return Some(&literal.value ^ (&literal.value & &literal.mask));
    }
    let value = eval_const_expr_in_env_budgeted(expr, constants, budget)?;
    (value >= 0).then(|| BigUint::from(value as u128))
}

fn clog2_biguint(value: &BigUint) -> i128 {
    if *value <= BigUint::from(1u8) {
        0
    } else {
        (value - BigUint::from(1u8)).bits() as i128
    }
}

fn clog2(value: i128) -> Option<i128> {
    let value = if value < 0 {
        u128::from(i32::try_from(value).ok()? as u32)
    } else {
        value as u128
    };
    if value <= 1 {
        return Some(0);
    }
    Some((u128::BITS - (value - 1).leading_zeros()) as i128)
}

fn shift_amount(value: i128) -> Option<u32> {
    u32::try_from(value).ok()
}

fn literal_as_i128(value: &str) -> Option<i128> {
    // Constant substitution represents negative integers as decimal strings.
    // They are internal literals, rather than source tokens: the SV parser
    // represents a source minus sign as a unary expression.
    if value.starts_with('-') {
        return value.parse().ok();
    }
    let explicitly_signed = value
        .split_once('\'')
        .is_some_and(|(_, based)| matches!(based.trim_start().chars().next(), Some('s' | 'S')));
    let (value, width, signed) = if let Some(small) = parse_small_bits(value) {
        small
    } else {
        let literal = parse_any_integral_literal(value)?;
        if literal.mask != BigUint::default() {
            return None;
        }
        (
            u128::try_from(literal.value).ok()?,
            literal.width,
            literal.signed,
        )
    };
    if explicitly_signed && signed {
        if width > 128 {
            return None;
        }
        return bits_as_i128(value, width, true);
    }
    // The environment stores unsigned 128-bit values as bit patterns.
    if !signed && width == 128 {
        Some(value as i128)
    } else {
        i128::try_from(value).ok()
    }
}

fn literal_without_separators(value: &str) -> Cow<'_, str> {
    if value.contains('_') {
        Cow::Owned(value.replace('_', ""))
    } else {
        Cow::Borrowed(value)
    }
}

/// Static type of a syntax-validated literal, without expanding a sized value.
/// Type queries need only the size/sign prefix, including for huge operands.
pub fn integral_literal_type_metadata(value: &str) -> Option<(usize, bool)> {
    if let Some((_, width, signed)) = parse_small_bits(value) {
        return Some((width, signed));
    }
    let value = value.trim();
    if value.starts_with('"') {
        return parse_string_literal(value).map(|literal| (literal.width, false));
    }
    let normalized = literal_without_separators(value);
    if let Some((size, based)) = normalized.split_once('\'')
        && !size.is_empty()
    {
        let width = size.parse::<usize>().ok()?.max(1);
        let signed = based.starts_with(['s', 'S']);
        let based = &based.as_bytes()[usize::from(signed)..];
        if based.len() > 1 && matches!(based[0].to_ascii_lowercase(), b'b' | b'o' | b'd' | b'h') {
            return Some((width, signed));
        }
        return None;
    }
    parse_integral_literal(&normalized).map(|literal| (literal.width, literal.signed))
}

pub fn parse_integral_literal(value: &str) -> Option<IntegralLiteral> {
    parse_small_literal(value).or_else(|| parse_any_integral_literal(value))
}

/// For an unsized based literal whose leftmost specified digit is `x`, `z`, or `?`
/// (such as `'bx`, `'bz`, `'hx3`, `'bz1`), returns the `(value, mask)` fill bit
/// used when extending it past its default 32-bit width (IEEE 1800-2023 5.7.1).
pub fn unsized_based_xz_extension(value: &str) -> Option<(bool, bool)> {
    let value = value.trim();
    let rest = value.strip_prefix('\'')?;
    let normalized = literal_without_separators(rest);
    let mut chars = normalized.chars();
    let first = chars.next()?.to_ascii_lowercase();
    let base = if first == 's' {
        chars.next()?.to_ascii_lowercase()
    } else {
        first
    };
    if !matches!(base, 'b' | 'o' | 'd' | 'h') {
        return None;
    }
    let leading = chars
        .as_str()
        .trim_start()
        .chars()
        .next()?
        .to_ascii_lowercase();
    match leading {
        'x' => Some((true, true)),
        'z' | '?' => Some((false, true)),
        _ => None,
    }
}

/// Parses an integral literal for an optional target `context_width`, extending
/// unsized based literals with leading `x`/`z` (such as `'bx`, `'bz`, `'hx3`)
/// with `x`/`z` rather than `0` when widened beyond their default width
/// (IEEE 1800-2023 5.7.1).
pub fn parse_integral_literal_for_width(
    value: &str,
    context_width: Option<usize>,
) -> Option<IntegralLiteral> {
    let literal = parse_integral_literal(value)?;
    let Some(width) = context_width else {
        return Some(literal);
    };
    if width > literal.width
        && let Some(extension) = unsized_based_xz_extension(value)
    {
        let signed = literal.signed;
        return Some(resize_integral_literal(literal, width, signed, extension));
    }
    Some(literal)
}

/// Parses a literal of plain digits whose value fits in 128 bits, the form
/// constant substitution produces, without big-integer arithmetic. `None`
/// leaves the literal to [`parse_any_integral_literal`], which gives the
/// same result for the literals this accepts.
fn parse_small_literal(value: &str) -> Option<IntegralLiteral> {
    let (value, width, signed) = parse_small_bits(value)?;
    Some(IntegralLiteral {
        width,
        signed,
        value: BigUint::from(value),
        mask: BigUint::default(),
    })
}

/// Pack the low bit of each ASCII digit into the high byte of the
/// product. The first digit is the most significant bit, on either
/// host byte order. Other characters need the full four-state parser.
fn binary_byte(bytes: &[u8]) -> Option<u8> {
    let word = u64::from_le_bytes(bytes.try_into().ok()?);
    let bits = word ^ 0x3030_3030_3030_3030;
    if bits & 0xfefe_fefe_fefe_fefe != 0 {
        return None;
    }
    Some((bits.wrapping_mul(0x8040_2010_0804_0201) >> 56) as u8)
}

fn parse_binary_word(digits: &[u8]) -> Option<u128> {
    let (high, low) = digits.split_at(digits.len().saturating_sub(128));
    if high.iter().any(|&byte| byte != b'0') {
        return None;
    }
    let (head, tail) = low.as_rchunks::<8>();
    let mut value = 0u128;
    for &byte in head {
        let bit = byte ^ b'0';
        if bit > 1 {
            return None;
        }
        value = (value << 1) | u128::from(bit);
    }
    for chunk in tail {
        value = (value << 8) | u128::from(binary_byte(chunk)?);
    }
    Some(value)
}

pub(crate) fn parse_small_bits(value: &str) -> Option<(u128, usize, bool)> {
    let Some((size, based)) = value.split_once('\'') else {
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let value = value.parse::<u128>().ok()?;
        if value.leading_zeros() == 0 {
            // A sign bit would make it 129 bits wide.
            return None;
        }
        return Some((
            value,
            unsized_signed_width(128 - value.leading_zeros() as usize),
            true,
        ));
    };
    if !size.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let width = if size.is_empty() {
        None
    } else {
        Some(size.parse::<usize>().ok()?.max(1))
    };
    let (signed, based) = match based.as_bytes().first()? {
        b's' | b'S' => (true, &based[1..]),
        _ => (false, based),
    };
    let (radix, bits_per_digit) = match based.as_bytes().first()? {
        b'b' | b'B' => (2, 1),
        b'o' | b'O' => (8, 3),
        b'd' | b'D' => (10, 0),
        b'h' | b'H' => (16, 4),
        _ => return None,
    };
    let digits = &based[1..];
    // from_str_radix checks the digits up to the first overflow. Avoid
    // scanning an entire wide literal before taking the BigUint path.
    // A leading plus is valid for Rust integers but not for these digits.
    if digits.starts_with('+') {
        return None;
    }
    let value = if radix == 2 && digits.len() >= 8 {
        parse_binary_word(digits.as_bytes())?
    } else {
        u128::from_str_radix(digits, radix).ok()?
    };
    let natural_width = if bits_per_digit == 0 {
        let bits = 128 - value.leading_zeros() as usize;
        if signed && width.is_none() {
            if bits == 128 {
                return None;
            }
            unsized_signed_width(bits)
        } else {
            bits
        }
    } else {
        digits.len().checked_mul(bits_per_digit)?
    };
    let width = width.unwrap_or_else(|| natural_width.max(32));
    let value = if width < 128 {
        value & ((1u128 << width) - 1)
    } else {
        value
    };
    Some((value, width, signed))
}

fn parse_any_integral_literal(value: &str) -> Option<IntegralLiteral> {
    let value = value.trim();
    if value.starts_with('"') {
        return parse_string_literal(value);
    }
    let normalized = literal_without_separators(value);
    if let Some(literal) = parse_unbased_unsized_literal(&normalized) {
        return Some(literal);
    }
    if let Some((size, based)) = normalized.split_once('\'') {
        parse_based_literal(size, based)
    } else {
        parse_decimal_literal(&normalized)
    }
}

/// Parse a single SV literal, optionally preceded by a unary sign.
/// Parameter overrides use this instead of accepting arbitrary source text.
pub fn parse_parameter_literal(text: &str) -> Option<ConstExpr> {
    let text = text.trim();
    let (op, literal) = if let Some(value) = text.strip_prefix('-') {
        (Some(UnaryOp::Minus), value.trim())
    } else if let Some(value) = text.strip_prefix('+') {
        (Some(UnaryOp::Plus), value.trim())
    } else {
        (None, text)
    };
    let mut sources = celox_sv_syntax::SourceMap::default();
    let file = sources.add("<parameter-literal>", literal);
    let tokens = celox_sv_syntax::lex(&sources, file).ok()?;
    let [token] = tokens.as_slice() else {
        return None;
    };
    if !matches!(
        token.kind,
        celox_sv_syntax::TokenKind::Number | celox_sv_syntax::TokenKind::String
    ) {
        return None;
    }
    parse_integral_literal(literal)?;
    let value = ConstExpr::Literal(literal.to_string());
    Some(match op {
        Some(op) => ConstExpr::Unary {
            op,
            expr: Box::new(value),
        },
        None => value,
    })
}

/// The bytes of the text of a string literal, between its quotes, after
/// its escape sequences (IEEE 1800-2023 5.9.1): `\n`, `\t`, `\\`, `\"`,
/// `\v`, `\f`, `\a`, octal `\ddd` and hexadecimal `\xdd`; a backslash
/// before a newline continues the line. `None` for a `\x` without a digit
/// or a trailing backslash.
pub fn unescape_string_literal(text: &str) -> Option<Vec<u8>> {
    let mut input = text.bytes().peekable();
    let mut bytes = Vec::new();
    while let Some(byte) = input.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let escaped = input.next()?;
        let value = match escaped {
            b'n' => b'\n',
            b't' => b'\t',
            b'v' => 11,
            b'f' => 12,
            b'a' => 7,
            b'\\' => b'\\',
            b'"' => b'"',
            b'\n' => continue,
            b'\r' if input.peek() == Some(&b'\n') => {
                input.next();
                continue;
            }
            b'0'..=b'7' => {
                let mut value = escaped - b'0';
                for _ in 0..2 {
                    if let Some(&digit @ b'0'..=b'7') = input.peek() {
                        input.next();
                        value = value.wrapping_mul(8).wrapping_add(digit - b'0');
                    } else {
                        break;
                    }
                }
                value
            }
            b'x' => {
                let mut value = 0u8;
                let mut count = 0;
                for _ in 0..2 {
                    if let Some(digit) = input.peek().and_then(|byte| (*byte as char).to_digit(16))
                    {
                        input.next();
                        value = value * 16 + digit as u8;
                        count += 1;
                    } else {
                        break;
                    }
                }
                if count == 0 {
                    return None;
                }
                value
            }
            other => other,
        };
        bytes.push(value);
    }
    Some(bytes)
}

// IEEE 1800-2023 5.9 and 5.9.1: in integral expressions a string
// literal is an unsigned packed sequence of bytes, including decoded escapes.
fn parse_string_literal(text: &str) -> Option<IntegralLiteral> {
    let (triple, body) = if let Some(rest) = text.strip_prefix("\"\"\"") {
        (true, rest.strip_suffix("\"\"\"")?)
    } else {
        (false, text.strip_prefix('"')?.strip_suffix('"')?)
    };
    let mut input = body.bytes().peekable();
    let mut bytes = Vec::new();
    let mut consecutive_quotes = 0u8;
    while let Some(byte) = input.next() {
        let byte = match byte {
            b'\\' => {
                consecutive_quotes = 0;
                match input.next()? {
                    b'\n' => continue,
                    b'\r' if input.peek() == Some(&b'\n') => {
                        input.next();
                        continue;
                    }
                    b'n' => b'\n',
                    b't' => b'\t',
                    b'v' => 11,
                    b'f' => 12,
                    b'a' => 7,
                    first @ b'0'..=b'7' => {
                        let mut value = u16::from(first - b'0');
                        for _ in 0..2 {
                            let Some(next @ b'0'..=b'7') = input.peek().copied() else {
                                break;
                            };
                            input.next();
                            value = value * 8 + u16::from(next - b'0');
                        }
                        value as u8
                    }
                    b'x' => {
                        let mut value = 0;
                        let mut count = 0;
                        for _ in 0..2 {
                            let Some(next) = input
                                .peek()
                                .copied()
                                .and_then(|b| char::from(b).to_digit(16))
                            else {
                                break;
                            };
                            input.next();
                            value = value * 16 + next as u8;
                            count += 1;
                        }
                        if count == 0 {
                            return None;
                        }
                        value
                    }
                    escaped => escaped,
                }
            }
            b'"' | b'\n' | b'\r' if !triple => return None,
            b'"' => {
                consecutive_quotes += 1;
                if consecutive_quotes == 3 {
                    return None;
                }
                b'"'
            }
            byte => {
                consecutive_quotes = 0;
                byte
            }
        };
        bytes.push(byte);
    }
    Some(IntegralLiteral {
        width: bytes.len().max(1).checked_mul(8)?,
        signed: false,
        value: BigUint::from_bytes_be(&bytes),
        mask: BigUint::default(),
    })
}

fn parse_unbased_unsized_literal(value: &str) -> Option<IntegralLiteral> {
    integral_fill_literal(single_fill_character(value)?, 1)
}

/// The width of an unsized signed number whose magnitude has `bits` bits:
/// 32, or a sign bit above a magnitude that needs more than 32 bits
/// (IEEE 1800-2023, 5.7.1: 4294967296 is represented by at least 34 bits).
/// A magnitude of exactly 32 bits keeps the 32-bit integer width, as other
/// tools read 2147483648.
fn unsized_signed_width(bits: usize) -> usize {
    if bits <= 32 { 32 } else { bits + 1 }
}

fn parse_decimal_literal(value: &str) -> Option<IntegralLiteral> {
    let value = value.parse::<BigUint>().ok()?;
    let width = unsized_signed_width(value.bits() as usize);
    Some(IntegralLiteral {
        width,
        signed: true,
        value,
        mask: BigUint::default(),
    })
}

fn parse_based_literal(size: &str, based: &str) -> Option<IntegralLiteral> {
    let width = if size.is_empty() {
        None
    } else {
        Some(size.parse::<usize>().ok()?.max(1))
    };
    let mut chars = based.chars();
    let first = chars.next()?.to_ascii_lowercase();
    let (signed, base) = if first == 's' {
        (true, chars.next()?.to_ascii_lowercase())
    } else {
        (false, first)
    };
    let digit_text = chars.as_str();
    let bits_per_digit = match base {
        'b' => 1,
        'o' => 3,
        'd' => 0,
        'h' => 4,
        _ => return None,
    };
    if digit_text.is_empty() {
        return None;
    }

    let leading_digit = digit_text.chars().next()?.to_ascii_lowercase();
    let parsed = if base == 'd' {
        parse_based_decimal_digits(digit_text)?
    } else {
        parse_power_of_two_based_digits(digit_text, bits_per_digit)?
    };
    let natural_width = if bits_per_digit == 0 {
        let bits = parsed.value.bits() as usize;
        if signed && width.is_none() {
            unsized_signed_width(bits)
        } else {
            bits
        }
    } else {
        digit_text.chars().count().checked_mul(bits_per_digit)?
    };
    let width = width.unwrap_or_else(|| natural_width.max(32));
    Some(resize_integral_literal(
        parsed,
        width,
        signed,
        extension_for_leading_digit(leading_digit),
    ))
}

fn parse_based_decimal_digits(digits: &str) -> Option<IntegralLiteral> {
    // Packed constants can have thousands of decimal digits. Let BigUint
    // accumulate those in word-sized chunks. Checking the digits first
    // also keeps a leading sign out of the based number grammar.
    if digits.bytes().all(|byte| byte.is_ascii_digit()) {
        let value = digits.parse::<BigUint>().ok()?;
        return Some(IntegralLiteral {
            width: value.bits().max(1) as usize,
            signed: false,
            value,
            mask: BigUint::default(),
        });
    }
    let mut value = BigUint::default();
    let mut mask = BigUint::default();
    for ch in digits.chars() {
        match ch {
            '0'..='9' => {
                value *= 10u8;
                value += ch.to_digit(10)?;
                mask *= 10u8;
            }
            'x' | 'X' => {
                value = BigUint::from(1u8);
                mask = BigUint::from(1u8);
            }
            'z' | 'Z' | '?' => {
                value = BigUint::default();
                mask = BigUint::from(1u8);
            }
            _ => return None,
        }
    }
    Some(IntegralLiteral {
        width: value.bits().max(1) as usize,
        signed: false,
        value,
        mask,
    })
}

fn known_binary(digits: &[u8]) -> Option<IntegralLiteral> {
    let mut bytes = Vec::with_capacity(digits.len().div_ceil(8));
    let mut chunks = digits.rchunks_exact(8);
    for chunk in &mut chunks {
        bytes.push(binary_byte(chunk)?);
    }
    if !chunks.remainder().is_empty() {
        bytes.push(parse_binary_word(chunks.remainder())? as u8);
    }
    Some(IntegralLiteral {
        width: digits.len(),
        signed: false,
        value: BigUint::from_bytes_le(&bytes),
        mask: BigUint::default(),
    })
}

/// Each digit fills its own bits of the value and mask words, so a wide
/// literal is parsed in time linear in its length.
fn parse_power_of_two_based_digits(digits: &str, bits_per_digit: usize) -> Option<IntegralLiteral> {
    if bits_per_digit == 1
        && digits.len() > 128
        && let Some(parsed) = known_binary(digits.as_bytes())
    {
        return Some(parsed);
    }

    let width = digits.chars().count().checked_mul(bits_per_digit)?;
    let mut value = vec![0u32; width.div_ceil(32)];
    let mut mask = vec![0u32; value.len()];
    let all = (1u32 << bits_per_digit) - 1;
    for (index, ch) in digits.chars().rev().enumerate() {
        let (digit_value, digit_mask) = match ch {
            '0'..='9' | 'a'..='f' | 'A'..='F' => {
                let digit = ch.to_digit(16)?;
                if digit > all {
                    return None;
                }
                (digit, 0)
            }
            'x' | 'X' => (all, all),
            'z' | 'Z' | '?' => (0, all),
            _ => return None,
        };
        let bit = index * bits_per_digit;
        for (words, bits) in [(&mut value, digit_value), (&mut mask, digit_mask)] {
            // An octal digit can straddle two words.
            let shifted = u64::from(bits) << (bit % 32);
            words[bit / 32] |= shifted as u32;
            if let Some(next) = words.get_mut(bit / 32 + 1) {
                *next |= (shifted >> 32) as u32;
            }
        }
    }
    Some(IntegralLiteral {
        width,
        signed: false,
        value: BigUint::new(value),
        mask: BigUint::new(mask),
    })
}

pub(crate) fn resize_const_integral_literal(
    literal: IntegralLiteral,
    width: usize,
    signed: bool,
) -> IntegralLiteral {
    let extension = signed_extension(&literal, literal.signed);
    resize_integral_literal(literal, width, signed, extension)
}

fn resize_integral_literal(
    literal: IntegralLiteral,
    width: usize,
    signed: bool,
    extension: (bool, bool),
) -> IntegralLiteral {
    if width == literal.width
        && literal.value.bits() <= width as u64
        && literal.mask.bits() <= width as u64
    {
        return IntegralLiteral { signed, ..literal };
    }
    let keep = if width == 0 {
        BigUint::default()
    } else {
        (BigUint::from(1u8) << width) - BigUint::from(1u8)
    };
    let (extend_value, extend_mask) = extension;
    let extension_bits = width.saturating_sub(literal.width);
    let extension_mask = if extension_bits == 0 {
        BigUint::default()
    } else {
        ((BigUint::from(1u8) << extension_bits) - BigUint::from(1u8)) << literal.width
    };
    let extended_value = if extend_value {
        literal.value | &extension_mask
    } else {
        literal.value
    };
    let extended_mask = if extend_mask {
        literal.mask | extension_mask
    } else {
        literal.mask
    };
    IntegralLiteral {
        width,
        signed,
        value: extended_value & &keep,
        mask: extended_mask & keep,
    }
}

fn extension_for_leading_digit(ch: char) -> (bool, bool) {
    match ch {
        'x' => (true, true),
        'z' | '?' => (false, true),
        _ => (false, false),
    }
}

#[cfg(test)]
mod literal_tests {
    use super::*;

    #[test]
    fn fill_and_type_queries_preserve_spelling_and_width() {
        for (text, fill) in [
            (" '0 ", '0'),
            ("'1", '1'),
            ("'Z", 'z'),
            ("'X", 'x'),
            ("'?", '?'),
        ] {
            assert_eq!(unbased_fill_literal(text), Some(fill));
            assert_eq!(parse_integral_literal(text), integral_fill_literal(fill, 1));
        }
        for text in ["", "'", "'XX", "'h1", "0", "1'z", "1'X", "1_0"] {
            assert_eq!(unbased_fill_literal(text), None);
        }
        let long = format!("4096'SH{}", "F".repeat(1024));
        assert!(matches!(
            literal_without_separators(&long),
            Cow::Borrowed(_)
        ));
        for text in [
            long.as_str(),
            "  2_5_6'sHf_Fxz ",
            "500'DX",
            "7'B1_z",
            "9'So?",
            " 'X ",
            r#""a_b""#,
        ] {
            let literal = parse_integral_literal(text).unwrap();
            assert_eq!(
                integral_literal_type_metadata(text),
                Some((literal.width, literal.signed)),
                "{text}"
            );
        }
        for invalid in ["4'", "24'S", "24'SD", "24'6z", "7'ø"] {
            assert_eq!(integral_literal_type_metadata(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn constant_formats_stop_at_the_result_budget() {
        // Each conversion of a 65,536-bit value gives 65,536 digits, more
        // than the result can hold: the call is not folded.
        let format = |text: &str| IntegralLiteral {
            width: text.len() * 8,
            signed: false,
            value: BigUint::from_bytes_be(text.as_bytes()),
            mask: BigUint::default(),
        };
        let wide = IntegralLiteral {
            width: 65_536,
            signed: false,
            value: (BigUint::from(1u8) << 65_536usize) - 1u8,
            mask: BigUint::default(),
        };
        let mut operands = vec![format(&"%b".repeat(64))];
        operands.extend(std::iter::repeat_n(wide.clone(), 64));
        assert_eq!(constant_format(&operands), None);
        // One such conversion alone is 65,536 digits, more than one byte
        // per bit of the result, and is not folded either.
        assert_eq!(constant_format(&[format("%b"), wide]), None);
        // A result of the whole budget still folds.
        let characters = IntegralLiteral {
            width: 65_536,
            signed: false,
            value: BigUint::from_bytes_be(&[b'a'; MAX_FORMAT_BYTES]),
            mask: BigUint::default(),
        };
        assert_eq!(
            constant_format(&[format("%s"), characters]).map(|literal| literal.width),
            Some(65_536)
        );
    }

    #[test]
    fn numeric_binary_operands_are_evaluated_once_before_type_context() {
        let expr = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("2".into())),
            op: BinaryOp::Add,
            right: Box::new(ConstExpr::Literal("3".into())),
        };
        LITERAL_EVALUATIONS.with(|count| count.set(0));
        assert_eq!(
            eval_const_expr_with_types(&expr, &ConstEnv::default(), &HashMap::default()),
            Some(5)
        );
        assert_eq!(LITERAL_EVALUATIONS.with(|count| count.get()), 2);
    }

    #[test]
    fn runtime_bounds_skip_literal_evaluation_before_substitution() {
        let mut bound = ConstExpr::Ident("runtime_index".into());
        for _ in 0..64 {
            bound = ConstExpr::Resize {
                expr: Box::new(ConstExpr::Binary {
                    left: Box::new(bound),
                    op: BinaryOp::Add,
                    right: Box::new(ConstExpr::Ident("P".into())),
                }),
                width: 32,
                signed: false,
            };
        }
        LITERAL_EVALUATIONS.with(|count| count.set(0));
        assert_eq!(
            eval_const_expr_with_types(
                &bound,
                &ConstEnv::from_iter([("P".into(), 7)]),
                &HashMap::from_iter([("P".into(), (32, false))])
            ),
            None
        );
        assert_eq!(LITERAL_EVALUATIONS.with(|count| count.get()), 0);
    }

    #[test]
    fn unresolved_logical_chains_do_not_retry_the_left_operand() {
        let binary = |left, op, right| ConstExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let literal = |text: &str| ConstExpr::Literal(text.into());
        let missing = || ConstExpr::Ident("runtime_input".into());
        let env = ConstEnv::default();
        for (op, neutral, decisive) in [
            (BinaryOp::LogicAnd, "1", "0"),
            (BinaryOp::LogicOr, "0", "1"),
        ] {
            let mut chain = binary(missing(), BinaryOp::Eq, literal("9"));
            for _ in 0..14 {
                chain = binary(chain, op, literal(neutral));
            }
            LITERAL_EVALUATIONS.with(|count| count.set(0));
            assert_eq!(eval_const_expr(&chain, &env), None);
            let probes = LITERAL_EVALUATIONS.with(|count| count.get());
            assert!(probes < 1024, "{op:?} took {probes} literal probes");

            // An unresolved name, a four-state unknown and a skipped
            // expression are distinct in the constant evaluator.
            let expected = Some(i128::from(op == BinaryOp::LogicOr));
            assert_eq!(
                eval_const_expr(&binary(literal("1'bx"), op, literal(decisive)), &env),
                expected
            );
            assert_eq!(
                eval_const_expr(&binary(literal("1'bz"), op, literal(neutral)), &env),
                None
            );
            assert_eq!(
                eval_const_expr(&binary(literal(decisive), op, chain), &env),
                expected
            );
        }
    }

    #[test]
    fn runtime_bound_probe_preserves_short_circuiting_and_sampled_values() {
        let literal = |text: &str| ConstExpr::Literal(text.into());
        let missing = || ConstExpr::Ident("runtime_index".into());
        let expressions = [
            (
                ConstExpr::Binary {
                    left: Box::new(literal("0")),
                    op: BinaryOp::LogicAnd,
                    right: Box::new(missing()),
                },
                Some(0),
            ),
            (
                ConstExpr::Binary {
                    left: Box::new(literal("1")),
                    op: BinaryOp::LogicOr,
                    right: Box::new(missing()),
                },
                Some(1),
            ),
            (
                ConstExpr::Mux {
                    condition: Box::new(literal("1")),
                    then_expr: Box::new(literal("13")),
                    else_expr: Box::new(missing()),
                },
                Some(13),
            ),
            (
                ConstExpr::Mux {
                    condition: Box::new(literal("0")),
                    then_expr: Box::new(missing()),
                    else_expr: Box::new(literal("19")),
                },
                Some(19),
            ),
            (
                ConstExpr::Mux {
                    condition: Box::new(literal("1'bx")),
                    then_expr: Box::new(literal("17")),
                    else_expr: Box::new(literal("17")),
                },
                Some(17),
            ),
        ];
        for (expr, expected) in expressions {
            assert_eq!(
                eval_const_expr_with_types(&expr, &ConstEnv::default(), &HashMap::default()),
                expected,
                "{expr:?}"
            );
        }
        let sample = ConstExpr::Binary {
            left: Box::new(missing()),
            op: BinaryOp::Mul,
            right: Box::new(ConstExpr::Ident("P".into())),
        };
        assert_eq!(
            eval_const_expr_with_types(
                &sample,
                &ConstEnv::from_iter([("runtime_index".into(), 3), ("P".into(), 7)]),
                &HashMap::from_iter([("P".into(), (32, false))])
            ),
            Some(21)
        );
    }

    /// Expressions without typed constants evaluate as their substituted
    /// copies do, and typed constants still take their declared type.
    #[test]
    fn typed_evaluation_substitutes_only_typed_constants() {
        let lit = |text: &str| ConstExpr::Literal(text.into());
        let ident = |name: &str| ConstExpr::Ident(name.into());
        let binary = |left, op, right| ConstExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let constants: ConstEnv = [("N".to_string(), 255), ("M".to_string(), 3)]
            .into_iter()
            .collect();
        let types: HashMap<String, (usize, bool)> =
            [("N".to_string(), (8, false))].into_iter().collect();
        let untyped = [
            lit("7"),
            binary(lit("4'hf"), BinaryOp::Add, lit("1")),
            binary(ident("M"), BinaryOp::Mul, lit("8")),
            binary(lit("8'sd200"), BinaryOp::Lt, lit("0")),
        ];
        for expr in &untyped {
            assert!(!has_typed_constant(expr, &constants, &types));
            let substituted = substitute_typed_constants(expr.clone(), &constants, &types);
            assert_eq!(
                eval_const_expr_with_types(expr, &constants, &types),
                eval_const_expr(&substituted, &constants),
                "{expr:?}"
            );
        }
        // An 8-bit unsigned N wraps to 0 when incremented in its own width.
        let typed = binary(ident("N"), BinaryOp::Add, lit("8'd1"));
        assert!(has_typed_constant(&typed, &constants, &types));
        assert_eq!(
            eval_const_expr_with_types(&typed, &constants, &types),
            Some(0)
        );
        assert_eq!(eval_const_expr(&typed, &constants), Some(256));
    }

    /// The word-filling digit parser agrees with shifting the whole value in
    /// once per digit, including unknown digits and octal digits that cross
    /// a word boundary.
    #[test]
    fn power_of_two_digits_parse_like_shifting_parser() {
        fn shifting(digits: &str, bits_per_digit: usize) -> Option<IntegralLiteral> {
            let mut value = BigUint::default();
            let mut mask = BigUint::default();
            for ch in digits.chars() {
                value <<= bits_per_digit;
                mask <<= bits_per_digit;
                match ch {
                    '0'..='9' | 'a'..='f' | 'A'..='F' => {
                        let digit = ch.to_digit(16)?;
                        if digit >= (1 << bits_per_digit) {
                            return None;
                        }
                        value |= BigUint::from(digit);
                    }
                    'x' | 'X' => {
                        let unknown = (BigUint::from(1u8) << bits_per_digit) - BigUint::from(1u8);
                        value |= &unknown;
                        mask |= unknown;
                    }
                    'z' | 'Z' | '?' => {
                        mask |= (BigUint::from(1u8) << bits_per_digit) - BigUint::from(1u8);
                    }
                    _ => return None,
                }
            }
            Some(IntegralLiteral {
                width: digits.chars().count() * bits_per_digit,
                signed: false,
                value,
                mask,
            })
        }
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        let unknown: Vec<char> = "xXzZ?".chars().collect();
        let invalid: Vec<char> = "9fFg_".chars().collect();
        for _ in 0..20_000 {
            let bits_per_digit = [1, 3, 4][next(3)];
            let radix = 1u32 << bits_per_digit;
            let digits: String = (0..1 + next(80))
                .map(|_| match next(64) {
                    0..=5 => unknown[next(unknown.len())],
                    6 => invalid[next(invalid.len())],
                    _ => {
                        let digit = std::char::from_digit(next(radix as usize) as u32, radix);
                        let digit = digit.unwrap();
                        if next(2) == 0 {
                            digit.to_ascii_uppercase()
                        } else {
                            digit
                        }
                    }
                })
                .collect();
            assert_eq!(
                parse_power_of_two_based_digits(&digits, bits_per_digit),
                shifting(&digits, bits_per_digit),
                "{digits} with {bits_per_digit} bits per digit"
            );
        }
    }

    #[test]
    fn integral_powers_keep_the_signed_exponent_self_determined() {
        for (base, exponent, value, mask) in [
            ("8'hff", "4'shf", 0u8, 0u8),
            ("8'shff", "4'shf", 255, 0),
            ("8'shff", "4'she", 1, 0),
            ("8'd2", "4'she", 0, 0),
            ("8'd0", "4'shf", 255, 255),
            ("8'd1", "4'shf", 1, 0),
            ("8'd0", "4'd0", 1, 0),
            ("8'd2", "4'shz", 255, 255),
            ("8'hff", "16'd3", 255, 0),
            ("8'shff", "16'd3", 255, 0),
            ("8'd3", "4'hf", 107, 0),
        ] {
            let expr = ConstExpr::Binary {
                left: Box::new(ConstExpr::Literal(base.into())),
                op: BinaryOp::Pow,
                right: Box::new(ConstExpr::Literal(exponent.into())),
            };
            let expected = IntegralLiteral {
                width: 8,
                signed: base.contains('s'),
                value: BigUint::from(value),
                mask: BigUint::from(mask),
            };
            assert_eq!(
                integral_literal_from_const_expr(&expr),
                Some(expected.clone()),
                "{expr:?}"
            );
            assert_eq!(
                eval_integral_in_context(&expr, 8, expected.signed),
                Some(expected.clone()),
                "{expr:?}"
            );
            let ConstExpr::Binary { left, right, .. } = &expr else {
                unreachable!()
            };
            assert_eq!(
                eval_literal_binary(left, BinaryOp::Pow, right),
                integral_literal_as_i128(&expected, expected.signed),
                "{expr:?}"
            );
        }
    }

    #[test]
    fn small_arithmetic_matches_four_state_expression_sizing() {
        for width in [1, 7, 32, 63, 64, 65, 127, 128] {
            for sign in ["", "s"] {
                let literal = |value: u128| ConstExpr::Literal(format!("{width}'{sign}h{value:x}"));
                let left = ConstExpr::Binary {
                    left: Box::new(literal(0)),
                    op: BinaryOp::Sub,
                    right: Box::new(literal(1)),
                };
                let right = literal((1u128 << (width - 1)) | 3);
                for op in [BinaryOp::Add, BinaryOp::Sub, BinaryOp::Mul] {
                    let (a, b, signed) = context_binary_operands(&left, &right).unwrap();
                    let expected = eval_four_state_binary(&a, op, &b, signed);
                    assert!(small_binary(&left, op, &right).is_some());
                    assert_eq!(eval_literal_binary(&left, op, &right), expected);
                }
            }
        }
        let left = ConstExpr::Literal("8'd1".into());
        for text in ["8'hx", "'1", "129'd2"] {
            let right = ConstExpr::Literal(text.into());
            assert!(small_binary(&left, BinaryOp::Add, &right).is_none());
        }
    }

    #[test]
    fn mixed_width_offsets_use_the_enclosing_sign_before_arithmetic() {
        let lit = |s: &str| ConstExpr::Literal(s.into());
        let binary = |a, op, b| ConstExpr::Binary {
            left: Box::new(a),
            op,
            right: Box::new(b),
        };
        let compare = |a: &ConstExpr, op, b: &ConstExpr| {
            let (left, right, sign) = context_binary_operands(a, b).unwrap();
            let result = eval_four_state_binary_literal(&left, op, &right, sign).unwrap();
            let expected = (
                u128::try_from(&result.value).unwrap(),
                result.width,
                result.signed,
            );
            assert_eq!(small_binary(a, op, b), Some(expected), "{a:?} {op:?} {b:?}");
        };
        for text in ["8'sd2", "9'd2"] {
            compare(&lit("8'd1"), BinaryOp::Add, &lit(text));
        }
        // The same subtraction is 255 in eight bits and 65535 in sixteen.
        let borrow = binary(lit("8'd0"), BinaryOp::Sub, lit("8'd1"));
        assert_eq!(
            small_binary(&borrow, BinaryOp::Add, &lit("16'd0")),
            Some((65535, 16, false))
        );
        // A signed subexpression can become unsigned two levels higher up.
        // In that case the 4-bit -1 contributes 15 to the product.
        let product = binary(lit("4'shf"), BinaryOp::Mul, lit("8'sd2"));
        assert_eq!(
            small_binary(&product, BinaryOp::Add, &lit("8'd0")),
            Some((30, 8, false))
        );
        assert_eq!(
            small_binary(&product, BinaryOp::Add, &lit("16'sd0")),
            Some((65534, 16, true))
        );
        for width in [1, 7, 32, 65, 127, 128] {
            for sign in ["", "s"] {
                let high = lit(&format!("{width}'{sign}h{:x}", 1u128 << (width - 1)));
                let bound = binary(high.clone(), BinaryOp::Sub, lit("1"));
                let condition = binary(bound.clone(), BinaryOp::Ge, lit("0"));
                let offset = ConstExpr::Mux {
                    condition: Box::new(condition),
                    then_expr: Box::new(binary(high, BinaryOp::Add, product.clone())),
                    else_expr: Box::new(borrow.clone()),
                };
                for rhs in ["1'b1", "11'd16", "32'sh80000000", "128'sd1", "128'd0"] {
                    for op in [
                        BinaryOp::Add,
                        BinaryOp::Sub,
                        BinaryOp::Mul,
                        BinaryOp::Ge,
                        BinaryOp::Le,
                    ] {
                        compare(&offset, op, &lit(rhs));
                        compare(&lit(rhs), op, &bound);
                    }
                }
            }
        }
    }

    #[test]
    fn conditional_offsets_match_four_state_evaluation() {
        let binary = |a, op, b| ConstExpr::Binary {
            left: Box::new(a),
            op,
            right: Box::new(b),
        };
        for signed in ["", "s"] {
            for width in [1, 8, 32, 64, 128] {
                let lit = |n: u128| ConstExpr::Literal(format!("{width}'{signed}h{n:x}"));
                for value in [0, 1, u128::MAX, 1 << (width - 1)] {
                    let valid = binary(
                        binary(lit(value), BinaryOp::Ge, lit(0)),
                        BinaryOp::LogicAnd,
                        binary(lit(value), BinaryOp::Le, lit(15)),
                    );
                    let offset = ConstExpr::Mux {
                        condition: Box::new(valid),
                        then_expr: Box::new(binary(lit(15), BinaryOp::Sub, lit(value))),
                        else_expr: Box::new(lit(16)),
                    };
                    let stride = lit(3);
                    let (a, b, sign) = context_binary_operands(&offset, &stride).unwrap();
                    let expected = eval_four_state_binary(&a, BinaryOp::Mul, &b, sign);
                    assert!(small_binary(&offset, BinaryOp::Mul, &stride).is_some());
                    assert_eq!(
                        eval_literal_binary(&offset, BinaryOp::Mul, &stride),
                        expected
                    );
                }
            }
        }
    }

    /// The fast parser of plain-digit literals agrees with the general one.
    #[test]
    fn small_literals_parse_like_any_literal() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        let sizes = [
            "", "0", "1", "3", "7", "8", "16", "31", "32", "33", "63", "64", "65", "100", "127",
            "128", "129", "200",
        ];
        let bases = ["b", "o", "d", "h", "B", "O", "D", "H"];
        let mut fast = 0;
        for _ in 0..20_000 {
            let base = bases[next(bases.len())];
            let radix = match base.to_ascii_lowercase().as_str() {
                "b" => 2,
                "o" => 8,
                "d" => 10,
                _ => 16,
            };
            let digits: String = (0..1 + next(42))
                .map(|_| {
                    // Mostly leading zeros or small values, sometimes a
                    // digit the general parser treats specially.
                    match next(40) {
                        0 => 'x',
                        1 => 'z',
                        2 => '_',
                        _ => std::char::from_digit(next(radix) as u32, radix as u32).unwrap(),
                    }
                })
                .collect();
            let signing = ["", "s", "S"][next(3)];
            let literal = match next(4) {
                0 => digits
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect::<String>(),
                _ => format!("{}'{signing}{base}{digits}", sizes[next(sizes.len())]),
            };
            let small = parse_small_literal(&literal);
            fast += usize::from(small.is_some());
            if let Some(small) = small {
                assert_eq!(
                    integral_literal_type_metadata(&literal),
                    Some((small.width, small.signed)),
                    "{literal}"
                );
                assert_eq!(
                    Some(small),
                    parse_any_integral_literal(&literal),
                    "{literal}"
                );
            }
        }
        assert!(fast > 5_000, "{fast} literals took the fast path");
    }

    #[test]
    fn evaluates_deep_constant_casts_without_repeated_context_walks() {
        for (value, expected) in [("32'h12", "32'h12"), ("32'h1z", "32'h1x")] {
            let mut expr = ConstExpr::Literal(value.into());
            // Each layer used to evaluate every inner layer twice. Keep this
            // deep enough to catch that growth without a wall-clock assertion.
            for _ in 0..48 {
                expr = ConstExpr::Resize {
                    expr: Box::new(ConstExpr::Binary {
                        left: Box::new(expr),
                        op: BinaryOp::BitXor,
                        right: Box::new(ConstExpr::Literal("32'hf".into())),
                    }),
                    width: 32,
                    signed: false,
                };
            }
            assert_eq!(
                integral_literal_from_const_expr(&expr),
                parse_integral_literal(expected)
            );
        }
    }

    #[test]
    fn changed_constant_contexts_recompute_width_and_signedness() {
        let binary = |left, op, right| ConstExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let carry = binary(
            ConstExpr::Literal("32'hffffffff".into()),
            BinaryOp::Add,
            ConstExpr::Literal("32'd1".into()),
        );
        let widened = binary(carry, BinaryOp::Add, ConstExpr::Literal("64'd0".into()));
        assert_eq!(
            integral_literal_from_const_expr(&widened),
            parse_integral_literal("64'h100000000")
        );

        let quotient = binary(
            ConstExpr::Literal("32'shffffffff".into()),
            BinaryOp::Div,
            ConstExpr::Literal("32'sd2".into()),
        );
        let unsigned = binary(quotient, BinaryOp::Add, ConstExpr::Literal("32'd0".into()));
        assert_eq!(
            integral_literal_from_const_expr(&unsigned),
            parse_integral_literal("32'h7fffffff")
        );
    }

    #[test]
    fn evaluates_nested_logical_parameter_chains() {
        let constants = ConstEnv::from_iter([("P".to_string(), 1)]);
        let mut expr = ConstExpr::Ident("P".into());
        for _ in 0..64 {
            expr = ConstExpr::Binary {
                left: Box::new(expr),
                op: BinaryOp::LogicAnd,
                right: Box::new(ConstExpr::Ident("P".into())),
            };
        }
        assert_eq!(eval_const_expr(&expr, &constants), Some(1));
    }

    #[test]
    fn resizes_preserve_operand_extension_and_selected_unknowns() {
        for (operand, width, signed, expected) in [
            ("2'sb11", 4, true, "4'sb1111"),
            ("2'sb11", 4, false, "4'b1111"),
            ("2'b11", 4, true, "4'sb0011"),
            ("8'hff", 2, true, "2'sb11"),
            ("2'sbx1", 4, true, "4'sbxxx1"),
            ("2'sbz1", 4, false, "4'bzzz1"),
        ] {
            let expr = ConstExpr::Resize {
                expr: Box::new(ConstExpr::Literal(operand.into())),
                width,
                signed,
            };
            assert_eq!(
                integral_literal_from_const_expr(&expr),
                parse_integral_literal(expected),
                "{operand}"
            );
        }
        let expr = ConstExpr::Resize {
            expr: Box::new(ConstExpr::Ident("value".into())),
            width: 2,
            signed: true,
        };
        assert_eq!(
            eval_const_expr(&expr, &ConstEnv::from_iter([("value".into(), 3)])),
            Some(-1)
        );
    }

    #[test]
    fn resize_boundaries_keep_their_width_in_larger_contexts() {
        let sum = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("2'd3".into())),
            op: BinaryOp::Add,
            right: Box::new(ConstExpr::Literal("2'd1".into())),
        };
        for (width, expected) in [(2, "8'b00000000"), (4, "8'b00000100")] {
            let expr = ConstExpr::Resize {
                expr: Box::new(sum.clone()),
                width,
                signed: false,
            };
            assert_eq!(
                eval_integral_in_context(&expr, 8, false),
                parse_integral_literal(expected)
            );
        }
    }

    #[test]
    fn folds_masked_bit_selects_with_invalid_indices() {
        for (value, index, expected) in [
            ("4'bxz10", "3", "1'bx"),
            ("4'bxz10", "2", "1'bz"),
            ("4'bxz10", "1", "1'b1"),
            ("4'bxz10", "0", "1'b0"),
            ("4'b0000", "4", "1'bx"),
            ("4'b0000", "2'sb11", "1'bx"),
            ("4'b0000", "1'bz", "1'bx"),
        ] {
            let expr = ConstExpr::Select {
                expr: Box::new(ConstExpr::Literal(value.into())),
                bit: Box::new(ConstExpr::Literal(index.into())),
            };
            assert_eq!(
                integral_literal_from_const_expr(&expr),
                parse_integral_literal(expected),
                "{value}[{index}]",
            );
        }
    }

    #[test]
    fn preserves_shift_width_signedness_and_masks() {
        for (left, op, right, expected) in [
            ("4'sbxz01", BinaryOp::Sar, "2", "4'sbxxxz"),
            (
                "4'sbz101",
                BinaryOp::Sar,
                "128'hffffffffffffffffffffffffffffffff",
                "4'sbzzzz",
            ),
            ("4'bx001", BinaryOp::Shr, "0", "4'bx001"),
            ("4'bx001", BinaryOp::Shl, "4", "4'b0000"),
            ("4'sb0000", BinaryOp::Shl, "1'bx", "4'sbxxxx"),
            (
                "4'b1010",
                BinaryOp::Shr,
                "128'hffffffffffffffffffffffffffffffff",
                "4'b0000",
            ),
            ("256'bz", BinaryOp::Shr, "255", "256'b0z"),
        ] {
            let expr = ConstExpr::Binary {
                left: Box::new(ConstExpr::Literal(left.into())),
                op,
                right: Box::new(ConstExpr::Literal(right.into())),
            };
            assert_eq!(
                integral_literal_from_const_expr(&expr),
                parse_integral_literal(expected),
                "{left} {op:?} {right}",
            );
        }
    }

    #[test]
    fn preserves_four_state_arithmetic_results() {
        for op in [
            BinaryOp::Add,
            BinaryOp::Sub,
            BinaryOp::Mul,
            BinaryOp::Div,
            BinaryOp::Mod,
        ] {
            for (left, right, expected) in [
                ("1'bx", "1'b0", "1'bx"),
                ("2'b1z", "4'b0001", "4'bxxxx"),
                ("4'sb0001", "2'sb1z", "4'sbxxxx"),
                ("4'sb0001", "2'b1z", "4'bxxxx"),
                ("'z", "8'h01", "8'bxxxxxxxx"),
                ("'x", "'1", "1'bx"),
                ("256'hx", "1'b1", &format!("256'b{}", "x".repeat(256))),
            ] {
                let expr = ConstExpr::Binary {
                    left: Box::new(ConstExpr::Literal(left.to_string())),
                    op,
                    right: Box::new(ConstExpr::Literal(right.to_string())),
                };
                let result = integral_literal_from_const_expr(&expr)
                    .unwrap_or_else(|| panic!("{left} {op:?} {right}"));
                assert_eq!(
                    format_integral_literal_binary(&result),
                    expected,
                    "{left} {op:?} {right}"
                );
                assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), None);
            }
        }
        for op in [UnaryOp::Plus, UnaryOp::Minus] {
            for (operand, expected) in [("2'b1z", "2'bxx"), ("2'sb0x", "2'sbxx")] {
                let expr = ConstExpr::Unary {
                    op,
                    expr: Box::new(ConstExpr::Literal(operand.to_string())),
                };
                let result = integral_literal_from_const_expr(&expr).unwrap();
                assert_eq!(format_integral_literal_binary(&result), expected);
            }
        }
    }

    #[test]
    fn folds_nested_sized_arithmetic_without_losing_width_or_sign() {
        for (left, op, right, expected) in [
            ("4'hf", BinaryOp::Add, "4'h1", "4'b0000"),
            ("4'h0", BinaryOp::Sub, "4'h1", "4'b1111"),
            ("4'h8", BinaryOp::Mul, "4'h2", "4'b0000"),
            ("4'sh9", BinaryOp::Div, "4'sh2", "4'sb1101"),
            ("4'sh9", BinaryOp::Mod, "4'sh2", "4'sb1111"),
            ("4'sh9", BinaryOp::Div, "4'h2", "4'b0100"),
            ("4'sh7", BinaryOp::Div, "4'she", "4'sb1101"),
            ("4'sh7", BinaryOp::Mod, "4'she", "4'sb0001"),
            ("4'sh8", BinaryOp::Div, "4'shf", "4'sb1000"),
            ("4'sh8", BinaryOp::Mod, "4'shf", "4'sb0000"),
            ("4'h7", BinaryOp::Div, "4'h0", "4'bxxxx"),
            ("4'h7", BinaryOp::Mod, "4'h0", "4'bxxxx"),
        ] {
            let expr = ConstExpr::Binary {
                left: Box::new(ConstExpr::Literal(left.to_string())),
                op,
                right: Box::new(ConstExpr::Literal(right.to_string())),
            };
            let result = integral_literal_from_const_expr(&expr).unwrap();
            assert_eq!(
                format_integral_literal_binary(&result),
                expected,
                "{left} {op:?} {right}"
            );
            let reduced = ConstExpr::Unary {
                op: UnaryOp::RedAnd,
                expr: Box::new(expr),
            };
            let result = integral_literal_from_const_expr(&reduced).unwrap();
            assert_eq!(result.width, 1);
            assert!(!result.signed);
            assert_eq!(
                eval_const_expr(&reduced, &ConstEnv::default()),
                integral_literal_as_i128(&result, false)
            );
        }
    }

    #[test]
    fn preserves_four_state_reduction_truth_tables() {
        let states = ['0', '1', 'x', 'z'];
        for a in states {
            for b in states {
                for c in states {
                    let bits = [a, b, c];
                    let unknown = bits.contains(&'x') || bits.contains(&'z');
                    for (op, truth) in [
                        (
                            UnaryOp::RedAnd,
                            if bits.contains(&'0') {
                                Some(false)
                            } else if unknown {
                                None
                            } else {
                                Some(true)
                            },
                        ),
                        (
                            UnaryOp::RedOr,
                            if bits.contains(&'1') {
                                Some(true)
                            } else if unknown {
                                None
                            } else {
                                Some(false)
                            },
                        ),
                        (
                            UnaryOp::RedXor,
                            if unknown {
                                None
                            } else {
                                Some(bits.iter().filter(|&&bit| bit == '1').count() % 2 == 1)
                            },
                        ),
                    ] {
                        let expr = ConstExpr::Unary {
                            op,
                            expr: Box::new(ConstExpr::Literal(format!("3'sb{a}{b}{c}"))),
                        };
                        let result = integral_literal_from_const_expr(&expr)
                            .unwrap_or_else(|| panic!("{op:?} 3'sb{a}{b}{c}"));
                        assert_eq!(
                            result,
                            integral_literal_from_truth(truth),
                            "{op:?} 3'sb{a}{b}{c}"
                        );
                        assert_eq!(
                            eval_const_expr(&expr, &ConstEnv::default()),
                            truth.map(i128::from)
                        );
                        let complement = ConstExpr::Unary {
                            op: UnaryOp::BitNot,
                            expr: Box::new(expr),
                        };
                        assert_eq!(
                            integral_literal_from_const_expr(&complement).unwrap(),
                            integral_literal_from_truth(truth.map(|value| !value))
                        );
                        assert_eq!(
                            eval_const_expr(&complement, &ConstEnv::default()),
                            truth.map(|value| i128::from(!value))
                        );
                    }
                }
            }
        }
        for op in [UnaryOp::RedAnd, UnaryOp::RedOr, UnaryOp::RedXor] {
            for (operand, truth) in [
                ("'0", Some(false)),
                ("'1", Some(true)),
                ("'x", None),
                ("'z", None),
            ] {
                let expr = ConstExpr::Unary {
                    op,
                    expr: Box::new(ConstExpr::Literal(operand.to_string())),
                };
                assert_eq!(
                    integral_literal_from_const_expr(&expr).unwrap(),
                    integral_literal_from_truth(truth)
                );
                assert_eq!(
                    eval_const_expr(&expr, &ConstEnv::default()),
                    truth.map(i128::from)
                );
            }
        }
    }

    #[test]
    fn gives_unsized_signed_literals_over_32_bits_a_sign_bit() {
        for (text, width) in [
            ("2147483647", 32),
            ("4294967295", 32),
            ("4294967296", 34),
            ("10000000000", 35),
            ("'sd4294967296", 34),
            ("'d4294967296", 33),
            ("340282366920938463463374607431768211455", 129),
        ] {
            let lit = parse_integral_literal(text).unwrap();
            assert_eq!(lit.width, width, "{text}");
        }
    }

    #[test]
    fn binary_digits_preserve_width_sign_and_both_planes_across_byte_boundaries() {
        for n in 0..=255u8 {
            let text = format!("{n:08b}");
            assert_eq!(binary_byte(text.as_bytes()), Some(n));
            for pos in 0..8 {
                for byte in [b'2', b'_', b'X', b'z', b'?', b'+', 0xf1] {
                    let mut bytes = text.as_bytes().to_vec();
                    bytes[pos] = byte;
                    assert_eq!(binary_byte(&bytes), None);
                }
            }
        }
        for count in (8..=40).chain(120..=149).chain([255, 256, 1024, 4097]) {
            let digits = "101101000101001".repeat(count / 15 + 1);
            let digits = &digits[..count];
            let expected = BigUint::parse_bytes(digits.as_bytes(), 2).unwrap();
            let val = parse_integral_literal(&format!("{count}'sb{digits}")).unwrap();
            assert_eq!(
                (val.width, val.signed, val.value, val.mask),
                (count, true, expected.clone(), BigUint::default())
            );
            let clipped = parse_integral_literal(&format!("13'b000{digits}")).unwrap();
            assert_eq!(clipped.value, &expected & BigUint::from(8191u32));
            let mixed = parse_integral_literal(&format!("{}'b{digits}xZ?", count + 3)).unwrap();
            assert_eq!(mixed.mask, BigUint::from(7u8));
            assert_eq!(mixed.value, (&expected << 3) + BigUint::from(4u8));
            assert!(parse_integral_literal(&format!("16'b{digits}2")).is_none());
        }
        let text = format!("777'b{}10101", "0".repeat(450));
        assert_eq!(parse_small_bits(&text), Some((21, 777, false)));
    }

    #[test]
    fn parses_sized_based_literals() {
        let lit = parse_integral_literal("8'hf_f").unwrap();
        assert_eq!(lit.width, 8);
        assert!(!lit.signed);
        assert_eq!(lit.value, BigUint::from(0xffu32));
        assert_eq!(lit.mask, BigUint::default());
    }

    #[test]
    fn parses_wide_based_decimal_constants_before_resizing() {
        let value = (BigUint::from(1u8) << 2687usize) + 12345u32;
        let parsed = parse_integral_literal(&format!("2688'sd{value}")).unwrap();
        assert_eq!(parsed.width, 2688);
        assert!(parsed.signed);
        assert_eq!(parsed.value, value);
        assert_eq!(parsed.mask, BigUint::default());
        let narrowed = parse_integral_literal(&format!("16'd{value}")).unwrap();
        assert_eq!(narrowed.value, BigUint::from(12345u32));
        assert!(!narrowed.signed);
        assert!(parse_integral_literal(&format!("2688'd+{value}")).is_none());
        for literal in ["16'd+1", "4'b-0", "4'o8", "4'h+f", "16'd"] {
            assert!(parse_integral_literal(literal).is_none(), "{literal}");
        }
        assert_eq!(
            parse_integral_literal(&format!(" 2_688'sD0_{value} ")).unwrap(),
            parsed,
        );
        for ch in ['x', 'z', '?'] {
            let unknown = parse_integral_literal(&format!("256'd{ch}")).unwrap();
            assert_eq!(unknown.mask.bits(), 256);
            assert_eq!(unknown.value.bits(), if ch == 'x' { 256 } else { 0 });
        }
    }

    #[test]
    fn parses_unsized_based_literals_as_at_least_32_bits() {
        let lit = parse_integral_literal("'b1010").unwrap();
        assert_eq!(lit.width, 32);
        assert_eq!(lit.value, BigUint::from(10u32));
    }

    #[test]
    fn preserves_unknown_and_high_impedance_masks() {
        let lit = parse_integral_literal("4'b10xz").unwrap();
        assert_eq!(lit.width, 4);
        assert_eq!(lit.value, BigUint::from(0b1010u32));
        assert_eq!(lit.mask, BigUint::from(0b0011u32));

        let lit = parse_integral_literal("8'hz?").unwrap();
        assert_eq!(lit.width, 8);
        assert_eq!(lit.value, BigUint::default());
        assert_eq!(lit.mask, BigUint::from(0xffu32));

        let lit = parse_integral_literal("8'hx").unwrap();
        assert_eq!(lit.width, 8);
        assert_eq!(lit.value, BigUint::from(0xffu32));
        assert_eq!(lit.mask, BigUint::from(0xffu32));
    }

    #[test]
    fn parses_signed_based_literals() {
        let lit = parse_integral_literal("12'sd42").unwrap();
        assert_eq!(lit.width, 12);
        assert!(lit.signed);
        assert_eq!(lit.value, BigUint::from(42u32));
    }

    #[test]
    fn preserves_128_bit_unsigned_literals_as_bit_patterns() {
        let expr = ConstExpr::Literal("128'h80000000000000000000000000000000".to_string());

        assert_eq!(
            eval_const_expr(&expr, &ConstEnv::default()),
            Some(i128::MIN)
        );
        for op in [UnaryOp::Plus, UnaryOp::ToTwoState] {
            let unary = ConstExpr::Unary {
                op,
                expr: Box::new(expr.clone()),
            };
            assert_eq!(
                eval_const_expr(&unary, &ConstEnv::default()),
                Some(i128::MIN)
            );
        }
    }

    #[test]
    fn truncates_to_explicit_size() {
        let lit = parse_integral_literal("4'hff").unwrap();
        assert_eq!(lit.width, 4);
        assert_eq!(lit.value, BigUint::from(0xfu32));
        assert_eq!(lit.mask, BigUint::default());
    }

    #[test]
    fn rejects_invalid_digits_for_base() {
        assert!(parse_integral_literal("4'b102").is_none());
        assert!(parse_integral_literal("4'o8").is_none());
    }

    #[test]
    fn evaluates_unknown_literals_in_constant_case_equality() {
        let eq = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("1'bx".to_string())),
            op: BinaryOp::EqCase,
            right: Box::new(ConstExpr::Literal("1'bx".to_string())),
        };
        let ne = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("1'bx".to_string())),
            op: BinaryOp::NeCase,
            right: Box::new(ConstExpr::Literal("1'bz".to_string())),
        };

        assert_eq!(eval_const_expr(&eq, &ConstEnv::default()), Some(1));
        assert_eq!(eval_const_expr(&ne, &ConstEnv::default()), Some(1));
    }

    #[test]
    fn preserves_four_state_logical_truth_tables() {
        let inputs = ["1'b0", "1'b1", "1'bx", "1'bz"];
        for (op, truth_table) in [
            (BinaryOp::LogicAnd, ["0000", "01xx", "0xxx", "0xxx"]),
            (BinaryOp::LogicOr, ["01xx", "1111", "x1xx", "x1xx"]),
        ] {
            for (left_index, left) in inputs.iter().enumerate() {
                for (right_index, right) in inputs.iter().enumerate() {
                    let expr = ConstExpr::Binary {
                        left: Box::new(ConstExpr::Literal((*left).to_string())),
                        op,
                        right: Box::new(ConstExpr::Literal((*right).to_string())),
                    };
                    let literal = eval_const_integral_literal_with_types(
                        &expr,
                        &ConstEnv::default(),
                        &HashMap::default(),
                    )
                    .unwrap();
                    let expected = truth_table[left_index].as_bytes()[right_index] as char;
                    assert_eq!(
                        format_integral_literal_binary(&literal),
                        format!("1'b{expected}")
                    );
                }
            }
        }
        let expr = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("2'sb1x".to_string())),
            op: BinaryOp::LogicAnd,
            right: Box::new(ConstExpr::Literal("1'sb1".to_string())),
        };
        assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), Some(1));
        let literal = eval_const_integral_literal_with_types(
            &expr,
            &ConstEnv::default(),
            &HashMap::default(),
        )
        .unwrap();
        assert_eq!(format_integral_literal_binary(&literal), "1'b1");
    }

    #[test]
    fn preserves_four_state_equality_truth_tables() {
        let inputs = ["1'b0", "1'b1", "1'bx", "1'bz"];
        for (op, truth_table) in [
            (BinaryOp::Eq, ["10xx", "01xx", "xxxx", "xxxx"]),
            (BinaryOp::Ne, ["01xx", "10xx", "xxxx", "xxxx"]),
        ] {
            for (left_index, left) in inputs.iter().enumerate() {
                for (right_index, right) in inputs.iter().enumerate() {
                    let expr = ConstExpr::Binary {
                        left: Box::new(ConstExpr::Literal((*left).to_string())),
                        op,
                        right: Box::new(ConstExpr::Literal((*right).to_string())),
                    };
                    let literal = eval_const_integral_literal_with_types(
                        &expr,
                        &ConstEnv::default(),
                        &HashMap::default(),
                    )
                    .unwrap_or_else(|| panic!("failed to evaluate {expr:?}"));
                    let expected = truth_table[left_index].as_bytes()[right_index] as char;
                    assert_eq!(
                        format_integral_literal_binary(&literal),
                        format!("1'b{expected}"),
                        "{expr:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn context_sizes_four_state_equality_operands() {
        for (left, right, equality) in [
            ("2'b0x", "2'b1x", Some(false)),
            ("2'bxz", "2'bzx", None),
            ("1'sb1", "2'sb11", Some(true)),
            ("1'sb1", "2'b11", Some(false)),
            ("1'sbx", "2'sb1x", None),
            ("1'sbx", "2'b1x", Some(false)),
            ("8'hff", "'1", Some(true)),
            ("'0", "8'b0000000x", None),
            ("'x", "8'b0000000x", None),
            ("129'bx", "129'b1", None),
            ("129'bx", "129'b0", None),
        ] {
            for op in [BinaryOp::Eq, BinaryOp::Ne] {
                let expr = ConstExpr::Binary {
                    left: Box::new(ConstExpr::Literal(left.to_string())),
                    op,
                    right: Box::new(ConstExpr::Literal(right.to_string())),
                };
                let literal = eval_const_integral_literal_with_types(
                    &expr,
                    &ConstEnv::default(),
                    &HashMap::default(),
                )
                .unwrap_or_else(|| panic!("failed to evaluate {expr:?}"));
                let expected = equality.map(|equal| equal ^ (op == BinaryOp::Ne));
                let expected_bit = expected.map_or('x', |equal| if equal { '1' } else { '0' });
                assert_eq!(
                    format_integral_literal_binary(&literal),
                    format!("1'b{expected_bit}"),
                    "{expr:?}"
                );
                assert_eq!(
                    eval_const_expr(&expr, &ConstEnv::default()),
                    expected.map(i128::from),
                    "{expr:?}"
                );
            }
        }
    }

    #[test]
    fn preserves_four_state_relational_truth_tables() {
        let inputs = ["1'b0", "1'b1", "1'bx", "1'bz"];
        for (op, truth_table) in [
            (BinaryOp::Lt, ["01xx", "00xx", "xxxx", "xxxx"]),
            (BinaryOp::Le, ["11xx", "01xx", "xxxx", "xxxx"]),
            (BinaryOp::Gt, ["00xx", "10xx", "xxxx", "xxxx"]),
            (BinaryOp::Ge, ["10xx", "11xx", "xxxx", "xxxx"]),
        ] {
            for (left_index, left) in inputs.iter().enumerate() {
                for (right_index, right) in inputs.iter().enumerate() {
                    let expr = ConstExpr::Binary {
                        left: Box::new(ConstExpr::Literal((*left).to_string())),
                        op,
                        right: Box::new(ConstExpr::Literal((*right).to_string())),
                    };
                    let literal = eval_const_integral_literal_with_types(
                        &expr,
                        &ConstEnv::default(),
                        &HashMap::default(),
                    )
                    .unwrap_or_else(|| panic!("failed to evaluate {expr:?}"));
                    let expected = truth_table[left_index].as_bytes()[right_index] as char;
                    assert_eq!(
                        format_integral_literal_binary(&literal),
                        format!("1'b{expected}"),
                        "{expr:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn context_sizes_four_state_relational_operands() {
        for (left, right, ordering) in [
            ("2'b0x", "2'b1x", None),
            ("2'b1z", "2'b00", None),
            ("1'sb1", "2'sb00", Some(std::cmp::Ordering::Less)),
            ("1'sb1", "2'b00", Some(std::cmp::Ordering::Greater)),
            ("1'sb1", "2'sb11", Some(std::cmp::Ordering::Equal)),
            ("8'hff", "'1", Some(std::cmp::Ordering::Equal)),
            (
                "129'sh1ffffffffffffffffffffffffffffffff",
                "129'sb0",
                Some(std::cmp::Ordering::Less),
            ),
            ("129'bx", "129'b0", None),
        ] {
            for op in [BinaryOp::Lt, BinaryOp::Le, BinaryOp::Gt, BinaryOp::Ge] {
                let expr = ConstExpr::Binary {
                    left: Box::new(ConstExpr::Literal(left.to_string())),
                    op,
                    right: Box::new(ConstExpr::Literal(right.to_string())),
                };
                let expected = ordering.map(|ordering| match op {
                    BinaryOp::Lt => ordering.is_lt(),
                    BinaryOp::Le => ordering.is_le(),
                    BinaryOp::Gt => ordering.is_gt(),
                    BinaryOp::Ge => ordering.is_ge(),
                    _ => unreachable!(),
                });
                let literal = eval_const_integral_literal_with_types(
                    &expr,
                    &ConstEnv::default(),
                    &HashMap::default(),
                )
                .unwrap_or_else(|| panic!("failed to evaluate {expr:?}"));
                let expected_bit = expected.map_or('x', |value| if value { '1' } else { '0' });
                assert_eq!(
                    format_integral_literal_binary(&literal),
                    format!("1'b{expected_bit}"),
                    "{expr:?}"
                );
                assert_eq!(
                    eval_const_expr(&expr, &ConstEnv::default()),
                    expected.map(i128::from),
                    "{expr:?}"
                );
            }
        }
    }

    #[test]
    fn context_sizes_known_constant_mux_arms() {
        for (condition, then_arm, else_arm, expected) in [
            ("1'b1", "1'sb1", "2'sb00", "2'sb11"),
            ("1'b0", "2'sb00", "1'sb1", "2'sb11"),
            ("1'b1", "1'sb1", "2'b00", "2'b01"),
            ("1'b1", "1'sbx", "2'sb00", "2'sbxx"),
            ("1'b1", "1'sbz", "2'b00", "2'b0z"),
            ("1'b1", "'1", "2'b00", "2'b11"),
        ] {
            let expr = ConstExpr::Mux {
                condition: Box::new(ConstExpr::Literal(condition.to_string())),
                then_expr: Box::new(ConstExpr::Literal(then_arm.to_string())),
                else_expr: Box::new(ConstExpr::Literal(else_arm.to_string())),
            };
            let literal = eval_const_integral_literal_with_types(
                &expr,
                &ConstEnv::default(),
                &HashMap::default(),
            )
            .unwrap();
            assert_eq!(format_integral_literal_binary(&literal), expected);
        }
    }

    #[test]
    fn ambiguous_integral_conditional_uses_table_11_20() {
        for condition in ["1'bx", "1'bz"] {
            for a in ['0', '1', 'x', 'z'] {
                for b in ['0', '1', 'x', 'z'] {
                    let expr = ConstExpr::Mux {
                        condition: Box::new(ConstExpr::Literal(condition.into())),
                        then_expr: Box::new(ConstExpr::Literal(format!("1'b{a}"))),
                        else_expr: Box::new(ConstExpr::Literal(format!("1'b{b}"))),
                    };
                    let result = eval_const_integral_literal_with_types(
                        &expr,
                        &ConstEnv::default(),
                        &HashMap::default(),
                    )
                    .unwrap();
                    let expected = match (a, b) {
                        ('0', '0') => "1'b0",
                        ('1', '1') => "1'b1",
                        _ => "1'bx",
                    };
                    assert_eq!(
                        format_integral_literal_binary(&result),
                        expected,
                        "{expr:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn context_sizes_fills_in_constant_case_equality() {
        let eq = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("8'hff".to_string())),
            op: BinaryOp::EqCase,
            right: Box::new(ConstExpr::Literal("'1".to_string())),
        };
        let ne = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("4'bxxxx".to_string())),
            op: BinaryOp::NeCase,
            right: Box::new(ConstExpr::Literal("'x".to_string())),
        };

        assert_eq!(eval_const_expr(&eq, &ConstEnv::default()), Some(1));
        assert_eq!(eval_const_expr(&ne, &ConstEnv::default()), Some(0));
    }

    #[test]
    fn evaluates_masked_literals_in_constant_wildcard_equality() {
        let eq = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("2'b10".to_string())),
            op: BinaryOp::EqWildcard,
            right: Box::new(ConstExpr::Literal("2'b1x".to_string())),
        };
        let ne = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("2'b00".to_string())),
            op: BinaryOp::NeWildcard,
            right: Box::new(ConstExpr::Literal("2'b1z".to_string())),
        };
        let indeterminate = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("2'bx0".to_string())),
            op: BinaryOp::EqWildcard,
            right: Box::new(ConstExpr::Literal("2'b10".to_string())),
        };

        assert_eq!(eval_const_expr(&eq, &ConstEnv::default()), Some(1));
        assert_eq!(eval_const_expr(&ne, &ConstEnv::default()), Some(1));
        assert_eq!(eval_const_expr(&indeterminate, &ConstEnv::default()), None);
    }

    #[test]
    fn rejects_overflowing_constant_division_and_remainder() {
        for op in [BinaryOp::Div, BinaryOp::Mod] {
            let expr = ConstExpr::Binary {
                left: Box::new(ConstExpr::Literal(i128::MIN.to_string())),
                op,
                right: Box::new(ConstExpr::Unary {
                    op: UnaryOp::Minus,
                    expr: Box::new(ConstExpr::Literal("1".to_string())),
                }),
            };

            assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), None);
        }
    }

    #[test]
    fn sign_interprets_literals_before_unary_operations() {
        let minus = ConstExpr::Unary {
            op: UnaryOp::Minus,
            expr: Box::new(ConstExpr::Literal("8'shff".to_string())),
        };
        let bit_not = ConstExpr::Unary {
            op: UnaryOp::BitNot,
            expr: Box::new(ConstExpr::Literal("8'sh00".to_string())),
        };

        assert_eq!(eval_const_expr(&minus, &ConstEnv::default()), Some(1));
        assert_eq!(eval_const_expr(&bit_not, &ConstEnv::default()), Some(-1));
    }

    #[test]
    fn wraps_unsigned_literal_negation_to_its_width() {
        let expr = ConstExpr::Unary {
            op: UnaryOp::Minus,
            expr: Box::new(ConstExpr::Literal("8'd1".to_string())),
        };

        assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), Some(0xff));
    }

    #[test]
    fn wraps_sized_literal_arithmetic_to_expression_width() {
        let expr = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("8'hff".to_string())),
            op: BinaryOp::Add,
            right: Box::new(ConstExpr::Literal("8'h01".to_string())),
        };

        assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), Some(0));
    }

    #[test]
    fn logically_shifts_signed_literals_right() {
        let expr = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("8'shfe".to_string())),
            op: BinaryOp::Shr,
            right: Box::new(ConstExpr::Literal("1".to_string())),
        };

        assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), Some(0x7f));
    }

    #[test]
    fn compares_mixed_signed_literals_as_unsigned() {
        let expr = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("8'shff".to_string())),
            op: BinaryOp::Lt,
            right: Box::new(ConstExpr::Literal("8'h01".to_string())),
        };

        assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), Some(0));
    }

    #[test]
    fn divides_and_remainders_mixed_signed_literals_as_unsigned() {
        for (op, expected) in [(BinaryOp::Div, 127), (BinaryOp::Mod, 0)] {
            let expr = ConstExpr::Binary {
                left: Box::new(ConstExpr::Literal("8'shfe".to_string())),
                op,
                right: Box::new(ConstExpr::Literal("8'h02".to_string())),
            };

            assert_eq!(eval_const_expr(&expr, &ConstEnv::default()), Some(expected));
        }
    }
    #[test]
    fn scalar_literal_bounds_preserve_size_sign_and_unknowns() {
        for (text, expected) in [
            ("4'shF", Some(-1)),
            ("4'hff", Some(15)),
            ("8'he1", Some(225)),
            ("5'sb1_1111", Some(-1)),
            (
                "127'sh40000000000000000000000000000000",
                Some(-(1i128 << 126)),
            ),
            ("128'h80000000000000000000000000000000", Some(i128::MIN)),
            ("129'h1", Some(1)),
            ("129'sh1", None),
            ("8'hx1", None),
            ("32'dz", None),
            ("1.75", None),
            ("3E2", None),
        ] {
            let expr = ConstExpr::Literal(text.into());
            let env = ConstEnv::default();
            assert_eq!(eval_const_expr(&expr, &env), expected, "{text}");
            assert_eq!(
                eval_const_expr_with_types(&expr, &env, &HashMap::default()),
                expected,
                "{text}"
            );
        }
    }

    #[test]
    fn signed_127_bit_literals_extend_without_overflow() {
        for (text, signed, expected) in [
            (
                "127'sh40000000000000000000000000000000",
                true,
                -(1i128 << 126),
            ),
            ("127'sh7fffffffffffffffffffffffffffffff", true, -1),
            ("127'h7fffffffffffffffffffffffffffffff", false, i128::MAX),
            ("128'h80000000000000000000000000000000", false, i128::MIN),
        ] {
            let literal = parse_integral_literal(text).unwrap();
            assert_eq!(
                integral_literal_as_i128(&literal, signed),
                Some(expected),
                "{text}"
            );
        }
    }

    #[test]
    fn clog2_treats_signed_and_128bit_operands_as_unsigned() {
        let clog2_call = |arg: ConstExpr| ConstExpr::Function {
            callee: Callee::System(SystemFunction::Clog2),
            args: vec![arg],
            site: None,
        };
        let env = ConstEnv::default();
        for (arg, expected) in [
            (ConstExpr::Literal("0".into()), 0),
            (ConstExpr::Literal("1".into()), 0),
            (ConstExpr::Literal("8'shFF".into()), 8),
            (ConstExpr::Literal("4'sb1000".into()), 3),
            (
                ConstExpr::Unary {
                    op: UnaryOp::Minus,
                    expr: Box::new(ConstExpr::Literal("1".into())),
                },
                32,
            ),
            (ConstExpr::Literal("32'sh80000000".into()), 31),
            (
                ConstExpr::Literal("128'h80000000000000000000000000000000".into()),
                127,
            ),
            (
                ConstExpr::Literal("128'h80000000000000000000000000000001".into()),
                128,
            ),
            (
                ConstExpr::Literal("128'hffffffffffffffffffffffffffffffff".into()),
                128,
            ),
        ] {
            let expr = clog2_call(arg);
            assert_eq!(eval_const_expr(&expr, &env), Some(expected), "{expr:?}");
            let lit = integral_literal_from_const_expr(&expr).unwrap();
            assert_eq!(integral_literal_as_i128(&lit, true), Some(expected));
        }
    }

    #[test]
    fn unsized_based_xz_literals_extend_xz_past_32_bits() {
        for (text, expected) in [
            ("'bx", format!("64'b{}", "x".repeat(64))),
            ("'bz", format!("64'b{}", "z".repeat(64))),
            ("'hx3", format!("64'b{}0011", "x".repeat(60))),
            ("'bz1", format!("64'b{}1", "z".repeat(63))),
            ("32'bx", format!("64'b{}{}", "0".repeat(32), "x".repeat(32))),
            ("8'hx3", format!("64'b{}xxxx0011", "0".repeat(56))),
        ] {
            let resized = parse_integral_literal_for_width(text, Some(64)).unwrap();
            let resized = resize_const_integral_literal(resized, 64, false);
            assert_eq!(format_integral_literal_binary(&resized), expected, "{text}");
            let in_ctx =
                eval_integral_in_context(&ConstExpr::Literal(text.into()), 64, false).unwrap();
            assert_eq!(format_integral_literal_binary(&in_ctx), expected, "{text}");
        }
    }

    #[test]
    fn triple_quoted_string_literals_parse_in_constant_expressions() {
        for (text, width, value) in [
            ("\"\"\"AB\"\"\"", 16, 0x4142u64),
            ("\"\"\"\"\"\"", 8, 0u64),
            ("\"\"\"A\"B\nC\"\"\"", 40, 0x0041_2242_0a43u64),
            ("\"\"\"A\r\nB\"\"\"", 32, 0x410d_0a42u64),
            ("\"\"\"ab\\\ncd\"\"\"", 32, 0x6162_6364u64),
            ("\"\"\"ab\\\r\ncd\"\"\"", 32, 0x6162_6364u64),
        ] {
            let lit = parse_integral_literal(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(lit.width, width, "{text}");
            assert!(!lit.signed, "{text}");
            assert_eq!(lit.value, BigUint::from(value), "{text}");
            assert_eq!(integral_literal_type_metadata(text), Some((width, false)));
        }
        for invalid in ["\"\"\"", "\"\"\"\"", "\"\"\"\"\"", "\"\"\"a\"\"\"b\"\"\""] {
            assert_eq!(parse_integral_literal(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn two_state_oob_selects_return_zero_while_four_state_return_x() {
        let four_state = ConstExpr::Literal("4'b1111".into());
        let two_state = ConstExpr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(four_state.clone()),
        };
        let part_2s = ConstExpr::SelectRange {
            expr: Box::new(two_state.clone()),
            msb: Box::new(ConstExpr::Literal("5".into())),
            lsb: Box::new(ConstExpr::Literal("2".into())),
            signed: false,
        };
        let part_4s = ConstExpr::SelectRange {
            expr: Box::new(four_state.clone()),
            msb: Box::new(ConstExpr::Literal("5".into())),
            lsb: Box::new(ConstExpr::Literal("2".into())),
            signed: false,
        };
        assert_eq!(
            format_integral_literal_binary(&integral_literal_from_const_expr(&part_2s).unwrap()),
            "4'b0011"
        );
        assert_eq!(
            format_integral_literal_binary(&integral_literal_from_const_expr(&part_4s).unwrap()),
            "4'bxx11"
        );
        let bit_2s = ConstExpr::Select {
            expr: Box::new(two_state),
            bit: Box::new(ConstExpr::Literal("5".into())),
        };
        let bit_4s = ConstExpr::Select {
            expr: Box::new(four_state),
            bit: Box::new(ConstExpr::Literal("5".into())),
        };
        assert_eq!(
            format_integral_literal_binary(&integral_literal_from_const_expr(&bit_2s).unwrap()),
            "1'b0"
        );
        assert_eq!(
            format_integral_literal_binary(&integral_literal_from_const_expr(&bit_4s).unwrap()),
            "1'bx"
        );
        assert_eq!(eval_const_expr(&bit_2s, &ConstEnv::default()), Some(0));
        assert_eq!(eval_const_expr(&bit_4s, &ConstEnv::default()), None);
    }

    #[test]
    fn unbased_unsized_literals_are_one_bit_self_determined_and_fill_context() {
        let pow = ConstExpr::Binary {
            left: Box::new(ConstExpr::Literal("8'd2".into())),
            op: BinaryOp::Pow,
            right: Box::new(ConstExpr::Literal("'1".into())),
        };
        assert_eq!(eval_const_expr(&pow, &ConstEnv::default()), Some(2));
        let inv = ConstExpr::Unary {
            op: UnaryOp::BitNot,
            expr: Box::new(ConstExpr::Literal("'0".into())),
        };
        assert_eq!(
            format_integral_literal_binary(&integral_literal_from_const_expr(&inv).unwrap()),
            "1'b1"
        );
        assert_eq!(
            format_integral_literal_binary(&eval_integral_in_context(&inv, 8, false).unwrap()),
            "8'b11111111"
        );
    }
}
