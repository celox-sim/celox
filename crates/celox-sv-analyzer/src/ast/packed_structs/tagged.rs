//! Tagged packed values and access checks (IEEE 1800-2023 7.3.2, 11.9).
use super::*;

pub(in crate::ast) struct Construction {
    tag: TaggedMember,
    pub shape: Option<VariableDimensions>,
    signed: bool,
    storage: Option<(Arc<unpacked_structs::UnpackedStruct>, String)>,
}

pub(in crate::ast) fn construction_member(
    shape: &VariableDimensions,
    name: &str,
) -> Converted<Construction> {
    if let Some(storage) = shape
        .structure_declaration()
        .filter(|s| !s.variants.is_empty() && shape.unpacked.is_empty())
    {
        let index = storage
            .variants
            .iter()
            .position(|variant| variant == name)
            .ok_or_else(|| unsupported(format!("unknown tagged union member `{name}`")))?;
        let tag_width = storage.members()[0].width;
        return Ok(Construction {
            tag: TaggedMember {
                index,
                tag_width,
                payload_width: storage.width() - tag_width,
            },
            shape: storage
                .member(name)
                .map(|m| procedural::dimensions_from_type(&m.r#type)),
            signed: false,
            storage: Some((storage.clone(), name.into())),
        });
    }
    if !shape.members.first().is_some_and(PackedMember::is_tagged) {
        return Err(unsupported("tagged union expression for an untagged type"));
    }
    if !shape.unpacked.is_empty() || shape.packed.len() != 1 {
        return Err(unsupported(
            "tagged expression without a scalar union context",
        ));
    }
    let member = shape
        .members
        .iter()
        .find(|m| m.name == name)
        .ok_or_else(|| unsupported(format!("unknown tagged union member `{name}`")))?;
    let tag = member
        .tag
        .clone()
        .ok_or_else(|| unsupported("tagged expression for an untagged type"))?;
    Ok(Construction {
        tag,
        shape: (!member.is_void).then(|| procedural::dimensions_from_type(&member.r#type)),
        signed: shape.signed,
        storage: None,
    })
}

pub(in crate::ast) fn construct(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    plan: Construction,
    value: Option<Expr>,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let mut parts = Vec::new();
    if plan.tag.tag_width > 0 {
        parts.push(Expr::Literal(format!(
            "{}'d{}",
            plan.tag.tag_width, plan.tag.index
        )));
    }
    if let Some((storage, name)) = plan.storage {
        let mut value = value;
        for field in &storage.members()[1..] {
            let part = if field.name == name {
                let value = value
                    .take()
                    .ok_or_else(|| unsupported("missing tagged member value"))?;
                let shape = procedural::dimensions_from_type(&field.r#type);
                if shape.real && shape.unpacked.is_empty() {
                    unpacked_structs::real_bits(shape.shortreal, value)
                } else {
                    let signed = dimensions::expression_signedness(&value, dims, &dims.const_env)
                        .unwrap_or(false);
                    Expr::Resize {
                        expr: Box::new(value),
                        width: field.width,
                        signed,
                    }
                }
            } else {
                Expr::Literal(format!("{}'b0", field.width))
            };
            parts.push(part);
        }
        return Ok(Expr::Concat(parts));
    }
    let width = match &plan.shape {
        Some(shape) => patterns::shape_width(&tree.functions, shape, dims)
            .ok_or_else(|| unsupported("tagged payload width"))?,
        None => 0,
    };
    if plan.tag.payload_width > width {
        parts.push(Expr::Literal(format!(
            "{}'bx",
            plan.tag.payload_width - width
        )));
    }
    match (plan.shape, value) {
        (Some(shape), Some(value)) if shape.real && shape.unpacked.is_empty() => {
            parts.push(unpacked_structs::real_bits(shape.shortreal, value));
        }
        (Some(shape), Some(value)) => {
            let signed =
                dimensions::expression_signedness(&value, dims, &dims.const_env).unwrap_or(false);
            parts.push(patterns::assignment_value(
                tree, session, &value, signed, None, &shape, dims, false,
            )?);
        }
        (None, None) => {}
        _ => {
            return Err(unsupported(
                "tagged member payload does not match void/non-void member",
            ));
        }
    }
    Ok(Expr::Resize {
        expr: Box::new(Expr::Concat(parts)),
        width: plan.tag.tag_width + plan.tag.payload_width,
        signed: plan.signed,
    })
}

/// A member path can cross several nested tags; each must be checked.
pub(in crate::ast) fn member_access(
    mut path: Vec<String>,
    dims: &PackedDimensions,
    tree: &AnalysisContext<'_>,
) -> Converted<Option<(Vec<Expr>, Type)>> {
    if !selects::bind_interface_path(tree, &mut path, dims) {
        selects::bind_generate_path(&mut path, dims);
    }
    let Some(name) = path.first() else {
        return Ok(None);
    };
    let base = Expr::Ident(name.clone());
    member_guards(&path, base, dims)
}

/// The checks of the tags that member path `path`, a variable of `dims`
/// followed by members, crosses (IEEE 1800-2023 7.3.2), each reading the
/// tag of `base`, the variable's value, with the member's type.
pub(in crate::ast) fn member_guards(
    path: &[String],
    base: Expr,
    dims: &PackedDimensions,
) -> Converted<Option<(Vec<Expr>, Type)>> {
    let Some(root) = path.first().and_then(|name| dims.get(name)) else {
        return Ok(None);
    };
    if path.len() < 2 || !root.unpacked.is_empty() || root.packed.len() != 1 {
        return Ok(None);
    }
    element_guards(&root.members, &path[1..], || Ok(base.clone()))
}

/// Check the tags crossed in a packed value, binding its base only when a
/// member has a tag to check. Array elements, including dynamically indexed
/// ones, carry the same tag layout as standalone variables (7.3.2).
pub(in crate::ast) fn element_guards(
    mut members: &[PackedMember],
    path: &[String],
    mut value: impl FnMut() -> Converted<Expr>,
) -> Converted<Option<(Vec<Expr>, Type)>> {
    let mut base = None;
    let mut offset = 0;
    let mut guards = Vec::new();
    let mut result = None;
    for name in path {
        let Some(member) = members.iter().find(|m| &m.name == name) else {
            return Ok(None);
        };
        if member.is_void {
            return Err(unsupported("access to a void tagged union member"));
        }
        if let Some(tag) = &member.tag {
            if tag.tag_width > 0 {
                let lsb = offset + tag.payload_width;
                let base = match &base {
                    Some(base) => base,
                    None => base.insert(value()?),
                };
                guards.push(Expr::Binary {
                    left: Box::new(Expr::Select {
                        expr: Box::new(base.clone()),
                        msb: ConstExpr::Literal((lsb + tag.tag_width - 1).to_string()),
                        lsb: ConstExpr::Literal(lsb.to_string()),
                        signed: false,
                    }),
                    op: BinaryOp::EqCase,
                    right: Box::new(Expr::Literal(format!("{}'d{}", tag.tag_width, tag.index))),
                });
            }
        }
        offset += member.offset;
        result = Some(member.r#type.clone());
        members = &member.r#type.members;
    }
    Ok(result.map(|ty| (guards, ty)))
}

/// A whole array or a partial selection carries the stored bits. Only a
/// scalar leaf or a fully indexed element needs numeric conversion.
pub(in crate::ast) fn real_leaf<'a>(
    target: &LValue,
    dims: &'a PackedDimensions,
) -> Option<&'a VariableDimensions> {
    let shape = dims.get(target.name()).filter(|shape| shape.real)?;
    match target {
        LValue::Ident(_) if shape.unpacked.is_empty() => Some(shape),
        LValue::Select {
            array_slice_width: None,
            ..
        } if !shape.unpacked.is_empty() => Some(shape),
        _ => None,
    }
}

/// A separately stored real leaf must retain its precision across the
/// integral temporary used for a checked access.
pub(in crate::ast) fn checked_real(guards: Vec<Expr>, value: Expr, short: bool) -> Expr {
    let bits = unpacked_structs::real_bits(short, value);
    let kind = if short {
        TypeKind::Shortreal
    } else {
        TypeKind::Real
    };
    unpacked_structs::real_from_bits(
        Some(kind),
        checked_typed_value(guards, bits, if short { 32 } else { 64 }, false),
    )
}

/// A read-modify-write may evaluate its address twice. A tag test can
/// stop the simulation but does not change that address if the test and
/// member expression are both pure. Keep the checks on the actual read.
pub(in crate::ast) fn effectful_address(mut place: &Expr) -> bool {
    while let Expr::Call {
        callee:
            Callee::Checked {
                check: crate::system_functions::AccessCheck::TaggedMember,
                ..
            },
        args,
        ..
    } = place
        && let [Some(test), Some(member)] = args.as_slice()
        && !inlining::effectful(test)
    {
        place = member;
    }
    inlining::effectful(place)
}

/// A selection can use its receiver in several checks as well as the
/// payload. Sample a receiver with side effects before any of those uses.
pub(in crate::ast) fn checked_source(value: Expr, ty: &Type) -> (Expr, Option<Expr>) {
    if expression_binding::holds_tagged(ty) && inlining::effectful(&value) {
        (Expr::Ident(crate::ir::TAGGED_VALUE.into()), Some(value))
    } else {
        (value, None)
    }
}

pub(in crate::ast) fn sampled_member(
    source: Option<Expr>,
    guards: Vec<Expr>,
    value: Expr,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let checked = checked_value(guards, value, tree, dims)?;
    let Some(source) = source else {
        return Ok(checked);
    };
    let Expr::Call {
        callee: Callee::Checked { width, signed, .. },
        ..
    } = &checked
    else {
        return Ok(inlining::substitute_expr_idents(
            checked,
            &[(crate::ir::TAGGED_VALUE.into(), source)]
                .into_iter()
                .collect(),
        ));
    };
    Ok(classes::object_call(
        ObjectOp::TaggedAccess {
            width: *width,
            signed: *signed,
        },
        vec![source, checked],
    ))
}

pub(in crate::ast) fn checked_value(
    guards: Vec<Expr>,
    value: Expr,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    if guards.is_empty() {
        return Ok(value);
    }
    let width =
        expr_static_width(tree, &value, dims).ok_or_else(|| unsupported("tagged access width"))?;
    let signed = dimensions::expression_signedness(&value, dims, &dims.const_env).unwrap_or(false);
    Ok(checked_typed_value(guards, value, width, signed))
}

/// `value`, of `width` bits and signedness `signed`, read only when each of
/// `guards` holds (see [`checked_value`]).
pub(in crate::ast) fn checked_typed_value(
    guards: Vec<Expr>,
    mut value: Expr,
    width: usize,
    signed: bool,
) -> Expr {
    for guard in guards.into_iter().rev() {
        value = Expr::Call {
            callee: Callee::Checked {
                width,
                signed,
                check: crate::system_functions::AccessCheck::TaggedMember,
            },
            args: vec![Some(guard), Some(value)],
            arg_order: Vec::new(),
        };
    }
    value
}

impl Type {
    pub(crate) fn plain_union_identity(&self) -> Option<&str> {
        self.members
            .first()
            .filter(|m| m.declaration().is_unpacked_union() && !m.is_tagged())
            .map(|m| m.owner().as_ref())
    }

    pub(crate) fn tagged_identity(&self) -> Option<&str> {
        if let Some(s) = self.unpacked_struct().filter(|s| !s.variants.is_empty()) {
            return Some(s.identity());
        }
        self.members
            .first()
            .filter(|member| member.is_tagged())
            .map(|member| member.owner().as_ref())
    }
}
