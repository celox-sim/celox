//! Defaults of unpacked structures and unions (IEEE 1800-2023 7.2.2, 7.3, Table 7-1).

use super::*;
use num_bigint::BigUint;
use typecheck::IntegralLiteral;

impl Type {
    /// The value of the first member's type, repeated for a fixed array of
    /// unions. All member dimensions have been captured in declaration scope.
    pub(crate) fn union_initial_value(&self, width: usize) -> Option<IntegralLiteral> {
        self.plain_union_identity()?;
        let functions = const_functions::ConstantFunctions::default();
        let env = ConstEnv::default();
        let mut element = self.clone();
        element.unpacked_ranges_mut().clear();
        let element_width = expr_type_from_type(&functions, &element, &env)?.width;
        let (value, mask) = default_bits(&element, element_width, &functions, &env)?;
        Some(IntegralLiteral {
            width,
            signed: false,
            value: repeat(value, element_width, width),
            mask: repeat(mask, element_width, width),
        })
    }
}

/// Replicate a fixed-width word by doubling blocks. The representation has
/// no machine-word width limit.
fn repeat(mut word: BigUint, mut stride: usize, width: usize) -> BigUint {
    let mut count = width / stride;
    if count == 1 || word == BigUint::default() {
        return word;
    }
    let mut result = BigUint::default();
    while count != 0 {
        if count & 1 != 0 {
            result = (result << stride) | &word;
        }
        count >>= 1;
        if count != 0 {
            word = (&word << stride) | word;
            stride *= 2;
        }
    }
    result
}

fn default_bits(
    ty: &Type,
    width: usize,
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
) -> Option<(BigUint, BigUint)> {
    let zero = BigUint::default;
    if !ty.unpacked_ranges.is_empty() {
        let mut element = ty.clone();
        element.unpacked_ranges_mut().clear();
        let stride = expr_type_from_type(functions, &element, env)?.width;
        let (value, mask) = default_bits(&element, stride, functions, env)?;
        return Some((repeat(value, stride, width), repeat(mask, stride, width)));
    }
    if ty.plain_union_identity().is_some() {
        let first = &ty.members[0];
        let (value, mask) = default_bits(
            first.r#type(),
            super::layout::member_width(functions, first.r#type(), env)?,
            functions,
            env,
        )?;
        return Some((value << first.offset(), mask << first.offset()));
    }
    if let Some(structure) = ty.unpacked_struct() {
        return record_default(structure, width, functions, env);
    }
    if matches!(
        ty.kind(),
        TypeKind::Logic | TypeKind::Reg | TypeKind::Implicit
    ) {
        let mask = (BigUint::from(1u8) << width) - 1u8;
        return Some((mask.clone(), mask));
    }
    Some((zero(), zero()))
}

/// A structure value or a fixed row of such values (Table 7-1).
pub(in crate::ast) fn record_default(
    structure: &unpacked_structs::UnpackedStruct,
    width: usize,
    functions: &const_functions::ConstantFunctions,
    env: &ConstEnv,
) -> Option<(BigUint, BigUint)> {
    let (mut value, mut mask) = (BigUint::default(), BigUint::default());
    for member in structure.members() {
        let (bits, unknown) = match &member.default {
            Some(default) => literal_bits(default, member.r#type.kind())?,
            None => default_bits(&member.r#type, member.width, functions, env)?,
        };
        value = (value << member.width) | bits;
        mask = (mask << member.width) | unknown;
    }
    let stride = structure.width();
    if stride == 0 || !width.is_multiple_of(stride) {
        return None;
    }
    Some((repeat(value, stride, width), repeat(mask, stride, width)))
}

fn literal_bits(default: &Expr, kind: TypeKind) -> Option<(BigUint, BigUint)> {
    if matches!(kind, TypeKind::Real | TypeKind::Shortreal) {
        let constant = expr_to_const(&mut Session::default(), default.clone())?;
        let real = typecheck::eval_real_const_expr(&constant, &ConstEnv::default())?;
        let bits = if kind == TypeKind::Real {
            real.to_bits()
        } else {
            u64::from((real as f32).to_bits())
        };
        return Some((BigUint::from(bits), BigUint::default()));
    }
    let Expr::Literal(text) = default else {
        return None;
    };
    let literal = typecheck::parse_integral_literal(text)?;
    Some((literal.value, literal.mask))
}
