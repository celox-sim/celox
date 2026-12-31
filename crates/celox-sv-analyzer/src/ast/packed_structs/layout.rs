//! Packed structure declaration types and field layout.

use super::*;

#[derive(Clone, Copy)]
pub(in crate::ast) enum AggregateKind {
    Struct,
    HardUnion,
    SoftUnion,
    TaggedUnion {
        packed: bool,
    },
    /// A plain unpacked union (7.3), laid out like a soft union but no
    /// integral type.
    UnpackedUnion,
}

/// Freeze member bounds in the declaration environment before generated scopes
/// can shadow their parameter names. Shared by both syntax owners.
pub(in crate::ast) fn capture_member_type(
    functions: &const_functions::ConstantFunctions,
    mut ty: Type,
    env: &ConstEnv,
) -> Option<Type> {
    if !ty.unpacked_ranges.is_empty()
        || ty.unpacked_struct().is_some()
        || matches!(ty.kind, TypeKind::Real | TypeKind::Shortreal)
    {
        return None;
    }
    // The bounds become their values, which the type had already.
    for range in &mut ty.shape_keeping_binding().packed_ranges {
        range.left = ConstExpr::Literal(format_typed_parameter_literal(
            eval_ast_const_expr(functions, &range.left, env)?,
            128,
            true,
        ));
        range.right = ConstExpr::Literal(format_typed_parameter_literal(
            eval_ast_const_expr(functions, &range.right, env)?,
            128,
            true,
        ));
    }
    Some(ty)
}

/// Syntax-independent IEEE 7.2.1/7.3.1 layout kernel; an unpacked union
/// (7.3) shares the soft layout.
pub(in crate::ast) fn native_type(
    tree: &AnalysisContext<'_>,
    kind: AggregateKind,
    signed: bool,
    owner: AggregateDeclaration,
    fields: Vec<(String, Type, bool)>,
    ranges: Vec<PackedRange>,
    env: &ConstEnv,
) -> Option<Type> {
    let functions = &tree.functions;
    let unpacked_tagged = matches!(kind, AggregateKind::TaggedUnion { packed: false });
    // A tag and an opaque payload can share storage, but the union cannot
    // be used as an integer or enclosed in a packed aggregate.
    let opaque_payload = unpacked_tagged
        && fields.iter().any(|(_, ty, _)| {
            ty.is_chandle()
                || ty.is_unpacked_union()
                || matches!(ty.kind, TypeKind::Real | TypeKind::Shortreal)
        });
    let owner = Arc::new(AggregateDeclaration {
        unpacked_union: matches!(kind, AggregateKind::UnpackedUnion) || opaque_payload,
        ..owner
    });
    let mut names = HashSet::default();
    let members = fields
        .into_iter()
        .map(|(name, ty, is_void)| {
            // A chandle is permitted in an unpacked tagged union (7.3.2).
            if !names.insert(name.clone()) || ty.is_chandle() && !unpacked_tagged {
                return None;
            }
            let unpacked = unpacked_tagged || matches!(kind, AggregateKind::UnpackedUnion);
            let captured = if matches!(kind, AggregateKind::UnpackedUnion) {
                ty.pattern_target(&const_functions::Environment {
                    constants: env,
                    functions,
                })?
            } else if unpacked_tagged
                && ty.unpacked_ranges.is_empty()
                && matches!(ty.kind, TypeKind::Real | TypeKind::Shortreal)
            {
                ty
            } else {
                capture_member_type(functions, ty, env)?
            };
            if captured.is_unpacked_union() && !unpacked {
                return None;
            }
            Some(PackedMember {
                owner: owner.clone(),
                name,
                offset: 0,
                tag: None,
                is_void,
                in_union: !matches!(kind, AggregateKind::Struct),
                r#type: captured,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    finish_type(&tree.functions, kind, signed, members, ranges, env)
}
fn finish_type(
    functions: &const_functions::ConstantFunctions,
    kind: AggregateKind,
    signed: bool,
    mut members: Vec<PackedMember>,
    ranges: Vec<PackedRange>,
    const_env: &ConstEnv,
) -> Option<Type> {
    let mut width = 0usize;
    // The first declared member occupies the most significant bits.
    for member in members.iter_mut().rev() {
        let member_width = if member.is_void {
            0
        } else {
            member_width(functions, &member.r#type, const_env)?
        };
        if !matches!(kind, AggregateKind::Struct) {
            // IEEE 1800-2023 7.3.1: hard packed members share all bits
            // and must have the same width.
            if matches!(kind, AggregateKind::HardUnion) && width != 0 && width != member_width {
                return None;
            }
            // Soft and unpacked-union members are right-justified in the
            // largest member width (7.3 leaves the representation of an
            // unpacked union to the tool).
            width = width.max(member_width);
        } else {
            member.offset = width;
            width = width.checked_add(member_width)?;
        }
    }
    if matches!(kind, AggregateKind::UnpackedUnion) {
        // The common initial sequence of two structure members overlaps
        // (7.3). The first field is at the high end of a flat structure.
        for member in &mut members {
            if member.r#type.unpacked_struct().is_some() && member.r#type.unpacked_ranges.is_empty()
            {
                member.offset = width - member_width(functions, &member.r#type, const_env)?;
            }
        }
    }
    let tagged = matches!(kind, AggregateKind::TaggedUnion { .. });
    if tagged {
        let tag_width = (usize::BITS - members.len().checked_sub(1)?.leading_zeros()) as usize;
        for (index, member) in members.iter_mut().enumerate() {
            member.tag = Some(TaggedMember {
                index,
                tag_width,
                payload_width: width,
            });
        }
        width = width.checked_add(tag_width)?;
    }
    let kind = if !matches!(kind, AggregateKind::TaggedUnion { packed: false })
        && members.iter().all(|member| {
            member.is_void || matches!(member.r#type.kind, TypeKind::Bit | TypeKind::Chandle)
        }) {
        TypeKind::Bit
    } else {
        TypeKind::Logic
    };
    let mut r#type = Type::new(kind);
    r#type.is_signed = signed;
    r#type.packed_ranges = ranges;
    r#type.packed_ranges.push(PackedRange::new(
        ConstExpr::Literal(width.checked_sub(1)?.to_string()),
        ConstExpr::Literal("0".into()),
    ));
    r#type.members = members.into();
    Some(r#type)
}

/// Storage width of a member, including its fixed unpacked dimensions.
pub(super) fn member_width(
    functions: &const_functions::ConstantFunctions,
    ty: &Type,
    env: &ConstEnv,
) -> Option<usize> {
    if ty.unpacked_ranges.is_empty() {
        return Some(expr_type_from_type(functions, ty, env)?.width);
    }
    ty.packed_ranges
        .iter()
        .map(|r| (r.left(), r.right()))
        .chain(ty.unpacked_ranges.iter().map(|r| (r.left(), r.right())))
        .try_fold(1usize, |width, (left, right)| {
            let size = eval_ast_const_expr(functions, left, env)?
                .abs_diff(eval_ast_const_expr(functions, right, env)?);
            width.checked_mul(usize::try_from(size).ok()?.checked_add(1)?)
        })
}
