//! Native assignment-pattern receiving-shape jobs.
use super::*;
use bound_patterns::{Key, NativeKind};
use celox_sv_syntax::{ExprId, ExprKind};
use std::sync::Arc;
fn mismatch() -> AnalyzerError {
    AnalyzerError::Parse("native assignment pattern disagrees with validated syntax".into())
}
#[derive(Clone)]
enum Shape<'a> {
    Borrowed(&'a VariableDimensions),
    Owned(Arc<VariableDimensions>),
}
impl std::ops::Deref for Shape<'_> {
    type Target = VariableDimensions;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(shape) => shape,
            Self::Owned(shape) => shape,
        }
    }
}
type Pair = ExprId;
struct Selected<'a> {
    value: Pair,
    shape: Shape<'a>,
    default: bool,
    check: bool,
}
#[derive(Clone)]
struct Fallback {
    typed: Arc<[(semantic_types::TyId, Pair)]>,
    default: Option<Pair>,
}
enum SelectedItem<'a> {
    Value(Selected<'a>),
    Fallback {
        shape: Shape<'a>,
        fallback: Fallback,
    },
}
enum SlotValue {
    Explicit(Pair),
    Default(Pair),
    Fallback(Fallback),
}

fn packed_element_shape(
    shape: &VariableDimensions,
    rest: &[PackedDimension],
) -> VariableDimensions {
    VariableDimensions::new(VariableShape {
        declared: type_names::Declared::default(),
        chandle: false,
        randomizable: true,
        real: false,
        shortreal: false,
        string: false,
        packed: rest.to_vec(),
        unpacked: Vec::new(),
        signed: shape.signed_element_depth == Some(1),
        is_2state: shape.is_2state,
        members: shape.members.clone(),
        signed_element_depth: shape
            .signed_element_depth
            .and_then(|depth| depth.checked_sub(1))
            .filter(|depth| *depth > 0),
    })
}

/// The type an assignment-pattern type key names (10.9).
fn key_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    dims: &PackedDimensions,
) -> Converted<semantic_types::TyId> {
    expression_types::cast_type(tree, session, id, tree.declarations(), dims)
        .ok_or_else(|| unsupported("assignment pattern type key"))
}

fn type_alias_key(
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
    name: &str,
) -> Converted<Option<semantic_types::TyId>> {
    let Some(ty) = dims.type_aliases.get(name) else {
        return Ok(None);
    };
    semantic_types::of_type(&mut session.types, functions, ty, &dims.const_env)
        .map(Some)
        .ok_or_else(|| unsupported("assignment pattern type key"))
}

/// Whether a member or element of type `ty` matches type key `key`
/// (10.9.1-2, by the matching-types rules of 6.22.1).
fn type_matches(
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
    ty: &Type,
    key: semantic_types::TyId,
) -> bool {
    semantic_types::of_type(&mut session.types, functions, ty, &dims.const_env)
        .is_some_and(|element| session.types.matches(element, key))
}

/// Whether any type key in `typed` matches a descendant element or member of
/// aggregate `shape` (IEEE 1800-2023 10.9.1, 10.9.2).
fn has_nested_type_match(
    shape: &VariableDimensions,
    typed: &[(semantic_types::TyId, Pair)],
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
) -> bool {
    if typed.is_empty() {
        return false;
    }
    let mut pending = vec![Shape::Borrowed(shape)];
    while let Some(current) = pending.pop() {
        if current.container().is_some() && current.unpacked.is_empty() {
            continue;
        }
        if let Some(aggregate) = current.unpacked_struct_in(&session.types).cloned()
            && current.unpacked.is_empty()
        {
            for member in aggregate.members() {
                if typed
                    .iter()
                    .any(|(key, _)| type_matches(session, functions, dims, &member.r#type, *key))
                {
                    return true;
                }
                pending.push(Shape::Owned(Arc::new(current.member_shape(
                    &session.types,
                    &member.name,
                    &member.r#type,
                ))));
            }
            continue;
        }
        if !current.unpacked.is_empty() {
            let sub = current.unpacked_element(&session.types);
            let element_type = sub.type_id(&mut session.types, functions, &dims.const_env);
            if element_type.is_some_and(|element| {
                typed
                    .iter()
                    .any(|(key, _)| session.types.matches(element, *key))
            }) {
                return true;
            }
            pending.push(Shape::Owned(Arc::new(sub)));
            continue;
        }
        if let Some((_, rest)) = current.packed.split_first()
            && !rest.is_empty()
        {
            let sub = packed_element_shape(&current, rest);
            let element_type = sub.type_id(&mut session.types, functions, &dims.const_env);
            if element_type.is_some_and(|element| {
                typed
                    .iter()
                    .any(|(key, _)| session.types.matches(element, *key))
            }) {
                return true;
            }
            pending.push(Shape::Owned(Arc::new(sub)));
            continue;
        }
        if !current.members.is_empty() && !current.members[0].in_union() {
            for member in &current.members {
                if typed
                    .iter()
                    .any(|(key, _)| type_matches(session, functions, dims, member.r#type(), *key))
                {
                    return true;
                }
                pending.push(Shape::Owned(Arc::new(current.member_shape(
                    &session.types,
                    member.name(),
                    member.r#type(),
                ))));
            }
        }
    }
    false
}

fn indexed_items(
    kind: NativeKind,
    bindings: Vec<Pair>,
    count: usize,
    index_offset: impl Fn(i128) -> Option<usize>,
    type_fill: Option<Pair>,
    nested_typed: Arc<[(semantic_types::TyId, Pair)]>,
) -> Converted<Vec<SlotValue>> {
    match kind {
        NativeKind::List => {
            if bindings.len() != count {
                return Err(unsupported(format!(
                    "assignment pattern with {} items for {count} elements",
                    bindings.len()
                )));
            }
            Ok(bindings.into_iter().map(SlotValue::Explicit).collect())
        }
        NativeKind::Repeat(times) => {
            let size = times
                .checked_mul(bindings.len())
                .ok_or_else(|| unsupported("assignment pattern repetition size"))?;
            if size != count {
                return Err(unsupported(format!(
                    "assignment pattern with {size} items for {count} elements"
                )));
            }
            Ok(bindings
                .iter()
                .copied()
                .cycle()
                .take(count)
                .map(SlotValue::Explicit)
                .collect())
        }
        NativeKind::Keyed(keys) => {
            let mut slots = vec![None; count];
            let mut default = None;
            for (key, value) in keys.into_iter().zip(bindings) {
                match key {
                    Key::Index(index) => {
                        let slot = index_offset(index)
                            .and_then(|at| slots.get_mut(at))
                            .ok_or_else(|| {
                                unsupported(format!(
                                    "assignment pattern index {index} outside the target"
                                ))
                            })?;
                        if slot.replace(value).is_some() {
                            return Err(unsupported("duplicate assignment pattern key"));
                        }
                    }
                    Key::Default => {
                        if default.replace(value).is_some() {
                            return Err(unsupported("duplicate assignment pattern key"));
                        }
                    }
                    Key::Type(_) => {
                        return Err(unsupported("type key in an integer assignment pattern"));
                    }
                    Key::Member(_) | Key::Name { .. } => {
                        return Err(unsupported("member key in an array assignment pattern"));
                    }
                }
            }
            slots
                .into_iter()
                .enumerate()
                .map(|(at, value)| {
                    // Explicit index key > direct type key > nested type keys
                    // (propagated with default) > default (10.9.1).
                    if let Some(value) = value.or(type_fill) {
                        Ok(SlotValue::Explicit(value))
                    } else if !nested_typed.is_empty() {
                        Ok(SlotValue::Fallback(Fallback {
                            typed: nested_typed.clone(),
                            default,
                        }))
                    } else if let Some(value) = default {
                        Ok(SlotValue::Default(value))
                    } else {
                        Err(unsupported(format!(
                            "assignment pattern without a value for element {at}"
                        )))
                    }
                })
                .collect()
        }
    }
}

struct ExtractedTypeKeys {
    kind: NativeKind,
    bindings: Vec<Pair>,
    fill: Option<Pair>,
    nested: Arc<[(semantic_types::TyId, Pair)]>,
}

/// Split the type keys out of a keyed array pattern: the remaining pattern,
/// the value of the last type key that matches the immediate element type (if
/// any), and the type keys to propagate when a descendant matches (10.9.1,
/// 10.9.2).
fn extract_type_keys(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    kind: NativeKind,
    bindings: Vec<Pair>,
    element: &VariableDimensions,
    dims: &PackedDimensions,
) -> Converted<ExtractedTypeKeys> {
    let NativeKind::Keyed(keys) = kind else {
        return Ok(ExtractedTypeKeys {
            kind,
            bindings,
            fill: None,
            nested: Vec::new().into(),
        });
    };
    if !keys
        .iter()
        .any(|key| matches!(key, Key::Type(_) | Key::Member(_)))
    {
        return Ok(ExtractedTypeKeys {
            kind: NativeKind::Keyed(keys),
            bindings,
            fill: None,
            nested: Vec::new().into(),
        });
    }
    let element_type = element.type_id(&mut session.types, functions, &dims.const_env);
    let mut kept = Vec::new();
    let mut kept_bindings = Vec::new();
    let mut typed = Vec::new();
    let mut fill = None;
    for (key, value) in keys.into_iter().zip(bindings) {
        match key {
            Key::Type(id) => {
                let key = key_type(tree, session, id, dims)?;
                if element_type.is_some_and(|element| session.types.matches(element, key)) {
                    fill = Some(value);
                }
                typed.push((key, value));
            }
            Key::Member(name) => {
                if let Some(key) = type_alias_key(session, functions, dims, &name)? {
                    if element_type.is_some_and(|element| session.types.matches(element, key)) {
                        fill = Some(value);
                    }
                    typed.push((key, value));
                } else {
                    kept.push(Key::Member(name));
                    kept_bindings.push(value);
                }
            }
            key => {
                kept.push(key);
                kept_bindings.push(value);
            }
        }
    }
    let nested =
        if fill.is_none() && has_nested_type_match(element, &typed, session, functions, dims) {
            typed.into()
        } else {
            Vec::new().into()
        };
    Ok(ExtractedTypeKeys {
        kind: NativeKind::Keyed(kept),
        bindings: kept_bindings,
        fill,
        nested,
    })
}

fn select<'a>(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    kind: NativeKind,
    bindings: Vec<Pair>,
    shape: Shape<'a>,
    dims: &PackedDimensions,
) -> Converted<(Vec<SelectedItem<'a>>, bool, bool)> {
    if let Some(aggregate) = shape.unpacked_struct_in(&session.types).cloned()
        && shape.unpacked.is_empty()
    {
        return Ok((
            unpacked_struct_items(
                tree, session, functions, &shape, &aggregate, kind, bindings, dims,
            )?,
            false,
            true,
        ));
    }
    if let Some(dim) = shape.unpacked.first() {
        let (left, right, count) = dimension_bounds(functions, &dim.left, &dim.right, dims)?;
        let sub = Shape::Owned(Arc::new(shape.unpacked_element(&session.types)));
        let ExtractedTypeKeys {
            kind,
            bindings,
            fill,
            nested,
        } = extract_type_keys(tree, session, functions, kind, bindings, &sub, dims)?;
        let items = indexed_items(
            kind,
            bindings,
            count,
            |index| {
                (left.min(right)..=left.max(right))
                    .contains(&index)
                    .then(|| usize::try_from(index.abs_diff(left)).ok())
                    .flatten()
            },
            fill,
            nested,
        )?;
        return Ok((
            items
                .into_iter()
                .map(|slot| match slot {
                    SlotValue::Explicit(value) => SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: false,
                        check: true,
                    }),
                    SlotValue::Default(value) => SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: true,
                        check: false,
                    }),
                    SlotValue::Fallback(fallback) => SelectedItem::Fallback {
                        shape: sub.clone(),
                        fallback,
                    },
                })
                .collect(),
            true,
            false,
        ));
    }
    if let Some((dim, rest)) = shape.packed.split_first()
        && !rest.is_empty()
    {
        let (left, right, count) = dimension_bounds(functions, &dim.left, &dim.right, dims)?;
        let sub = Shape::Owned(Arc::new(packed_element_shape(&shape, rest)));
        let ExtractedTypeKeys {
            kind,
            bindings,
            fill,
            nested,
        } = extract_type_keys(tree, session, functions, kind, bindings, &sub, dims)?;
        let items = indexed_items(
            kind,
            bindings,
            count,
            |index| {
                (left.min(right)..=left.max(right))
                    .contains(&index)
                    .then(|| usize::try_from(index.abs_diff(left)).ok())
                    .flatten()
            },
            fill,
            nested,
        )?;
        return Ok((
            items
                .into_iter()
                .map(|slot| match slot {
                    SlotValue::Explicit(value) => SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: false,
                        check: false,
                    }),
                    SlotValue::Default(value) => SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: true,
                        check: false,
                    }),
                    SlotValue::Fallback(fallback) => SelectedItem::Fallback {
                        shape: sub.clone(),
                        fallback,
                    },
                })
                .collect(),
            false,
            true,
        ));
    }
    if !shape.members.is_empty() {
        let members = &shape.members;
        if members[0].in_union() {
            return Err(AnalyzerError::UnionAssignmentPattern);
        }
        let items = match kind {
            NativeKind::List => {
                if bindings.len() != members.len() {
                    return Err(unsupported(format!(
                        "assignment pattern with {} items for {} structure members",
                        bindings.len(),
                        members.len()
                    )));
                }
                members
                    .iter()
                    .zip(bindings)
                    .map(|(member, value)| {
                        SelectedItem::Value(Selected {
                            value,
                            shape: Shape::Owned(Arc::new(shape.member_shape(
                                &session.types,
                                member.name(),
                                member.r#type(),
                            ))),
                            default: false,
                            check: false,
                        })
                    })
                    .collect()
            }
            NativeKind::Keyed(keys) => {
                let mut named = Vec::new();
                let mut typed = Vec::new();
                let mut default = None;
                for (key, value) in keys.into_iter().zip(bindings) {
                    match key {
                        Key::Member(name) => {
                            if members.iter().any(|member| member.name() == name) {
                                if named.iter().any(|(seen, _)| seen == &name) {
                                    return Err(unsupported("duplicate assignment pattern key"));
                                }
                                named.push((name, value));
                            } else if let Some(key) =
                                type_alias_key(session, functions, dims, &name)?
                            {
                                typed.push((key, value));
                            } else {
                                return Err(unsupported(format!(
                                    "assignment pattern key `{name}` that is not a structure member"
                                )));
                            }
                        }
                        Key::Type(id) => {
                            typed.push((key_type(tree, session, id, dims)?, value));
                        }
                        Key::Default => {
                            if default.replace(value).is_some() {
                                return Err(unsupported("duplicate assignment pattern key"));
                            }
                        }
                        Key::Index(_) | Key::Name { .. } => {
                            return Err(unsupported("structure assignment pattern form"));
                        }
                    }
                }
                let typed: Arc<[(semantic_types::TyId, Pair)]> = typed.into();
                // A member key sets its member; a type key sets each
                // member of a matching type that no member key set, the
                // last of a type winning; unmatched aggregate members
                // propagate type keys and default recursively; the default
                // sets the rest (10.9.2).
                let mut items = Vec::with_capacity(members.len());
                for member in members {
                    let member_shape = Shape::Owned(Arc::new(shape.member_shape(
                        &session.types,
                        member.name(),
                        member.r#type(),
                    )));
                    let item = if let Some((_, value)) =
                        named.iter().find(|(name, _)| name == member.name())
                    {
                        SelectedItem::Value(Selected {
                            value: *value,
                            shape: member_shape,
                            default: false,
                            check: false,
                        })
                    } else if let Some((_, value)) = typed.iter().rev().find(|(key, _)| {
                        type_matches(session, functions, dims, member.r#type(), *key)
                    }) {
                        SelectedItem::Value(Selected {
                            value: *value,
                            shape: member_shape,
                            default: false,
                            check: false,
                        })
                    } else if has_nested_type_match(&member_shape, &typed, session, functions, dims)
                    {
                        SelectedItem::Fallback {
                            shape: member_shape,
                            fallback: Fallback {
                                typed: typed.clone(),
                                default,
                            },
                        }
                    } else if let Some(value) = default {
                        SelectedItem::Value(Selected {
                            value,
                            shape: member_shape,
                            default: true,
                            check: false,
                        })
                    } else {
                        return Err(unsupported(format!(
                            "assignment pattern without a value for member `{}`",
                            member.name()
                        )));
                    };
                    items.push(item);
                }
                items
            }
            _ => return Err(unsupported("structure assignment pattern form")),
        };
        return Ok((items, false, false));
    }
    let width = vector_pattern_width(functions, &shape, dims)?;
    let dim = shape
        .packed
        .first()
        .ok_or_else(|| unsupported("assignment pattern target bounds"))?;
    let (left, right, count) = dimension_bounds(functions, &dim.left, &dim.right, dims)?;
    if count != width {
        return Err(mismatch());
    }
    let bit = Shape::Owned(Arc::new(VariableDimensions::new(VariableShape {
        declared: type_names::Declared::default(),
        chandle: false,
        randomizable: true,
        real: false,
        shortreal: false,
        string: false,
        packed: Vec::new(),
        unpacked: Vec::new(),
        signed: false,
        is_2state: shape.is_2state,
        members: Default::default(),
        signed_element_depth: None,
    })));
    let items = indexed_items(
        kind,
        bindings,
        count,
        |index| {
            (left.min(right)..=left.max(right))
                .contains(&index)
                .then(|| usize::try_from(index.abs_diff(left)).ok())
                .flatten()
        },
        None,
        Vec::new().into(),
    )?;
    Ok((
        items
            .into_iter()
            .map(|slot| match slot {
                SlotValue::Explicit(value) | SlotValue::Default(value) => {
                    SelectedItem::Value(Selected {
                        value,
                        shape: bit.clone(),
                        default: false,
                        check: false,
                    })
                }
                SlotValue::Fallback(_) => unreachable!("1D vectors do not carry nested type keys"),
            })
            .collect(),
        false,
        false,
    ))
}

/// Apply propagated type keys and optional `default` recursively to an
/// unmatched nested aggregate element or member (IEEE 1800-2023 10.9.1,
/// 10.9.2).
fn select_fallback<'a>(
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    fallback: Fallback,
    shape: Shape<'a>,
    dims: &PackedDimensions,
) -> Converted<(Vec<SelectedItem<'a>>, bool, bool)> {
    if let Some(aggregate) = shape.unpacked_struct_in(&session.types).cloned()
        && shape.unpacked.is_empty()
    {
        let members = aggregate.members();
        let mut items = Vec::with_capacity(members.len());
        for member in members {
            let member_shape = Shape::Owned(Arc::new(shape.member_shape(
                &session.types,
                &member.name,
                &member.r#type,
            )));
            let item = if let Some((_, value)) = fallback
                .typed
                .iter()
                .rev()
                .find(|(key, _)| type_matches(session, functions, dims, &member.r#type, *key))
            {
                SelectedItem::Value(Selected {
                    value: *value,
                    shape: member_shape,
                    default: false,
                    check: false,
                })
            } else if has_nested_type_match(
                &member_shape,
                &fallback.typed,
                session,
                functions,
                dims,
            ) {
                SelectedItem::Fallback {
                    shape: member_shape,
                    fallback: fallback.clone(),
                }
            } else if let Some(value) = fallback.default {
                SelectedItem::Value(Selected {
                    value,
                    shape: member_shape,
                    default: true,
                    check: false,
                })
            } else {
                return Err(unsupported(format!(
                    "assignment pattern without a value for member `{}`",
                    member.name
                )));
            };
            items.push(item);
        }
        return Ok((items, false, true));
    }
    if let Some(dim) = shape.unpacked.first() {
        let (_, _, count) = dimension_bounds(functions, &dim.left, &dim.right, dims)?;
        let sub = Shape::Owned(Arc::new(shape.unpacked_element(&session.types)));
        let element_type = sub.type_id(&mut session.types, functions, &dims.const_env);
        let fill = fallback.typed.iter().rev().find_map(|(key, value)| {
            element_type
                .is_some_and(|element| session.types.matches(element, *key))
                .then_some(*value)
        });
        let items = if let Some(value) = fill {
            (0..count)
                .map(|_| {
                    SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: false,
                        check: true,
                    })
                })
                .collect()
        } else if has_nested_type_match(&sub, &fallback.typed, session, functions, dims) {
            (0..count)
                .map(|_| SelectedItem::Fallback {
                    shape: sub.clone(),
                    fallback: fallback.clone(),
                })
                .collect()
        } else if let Some(value) = fallback.default {
            (0..count)
                .map(|_| {
                    SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: true,
                        check: false,
                    })
                })
                .collect()
        } else {
            return Err(unsupported(
                "assignment pattern without a value for element 0",
            ));
        };
        return Ok((items, true, false));
    }
    if let Some((dim, rest)) = shape.packed.split_first()
        && !rest.is_empty()
    {
        let (_, _, count) = dimension_bounds(functions, &dim.left, &dim.right, dims)?;
        let sub = Shape::Owned(Arc::new(packed_element_shape(&shape, rest)));
        let element_type = sub.type_id(&mut session.types, functions, &dims.const_env);
        let fill = fallback.typed.iter().rev().find_map(|(key, value)| {
            element_type
                .is_some_and(|element| session.types.matches(element, *key))
                .then_some(*value)
        });
        let items = if let Some(value) = fill {
            (0..count)
                .map(|_| {
                    SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: false,
                        check: false,
                    })
                })
                .collect()
        } else if has_nested_type_match(&sub, &fallback.typed, session, functions, dims) {
            (0..count)
                .map(|_| SelectedItem::Fallback {
                    shape: sub.clone(),
                    fallback: fallback.clone(),
                })
                .collect()
        } else if let Some(value) = fallback.default {
            (0..count)
                .map(|_| {
                    SelectedItem::Value(Selected {
                        value,
                        shape: sub.clone(),
                        default: true,
                        check: false,
                    })
                })
                .collect()
        } else {
            return Err(unsupported(
                "assignment pattern without a value for element 0",
            ));
        };
        return Ok((items, false, true));
    }
    if !shape.members.is_empty() && !shape.members[0].in_union() {
        let mut items = Vec::with_capacity(shape.members.len());
        for member in &shape.members {
            let member_shape = Shape::Owned(Arc::new(shape.member_shape(
                &session.types,
                member.name(),
                member.r#type(),
            )));
            let item = if let Some((_, value)) = fallback
                .typed
                .iter()
                .rev()
                .find(|(key, _)| type_matches(session, functions, dims, member.r#type(), *key))
            {
                SelectedItem::Value(Selected {
                    value: *value,
                    shape: member_shape,
                    default: false,
                    check: false,
                })
            } else if has_nested_type_match(
                &member_shape,
                &fallback.typed,
                session,
                functions,
                dims,
            ) {
                SelectedItem::Fallback {
                    shape: member_shape,
                    fallback: fallback.clone(),
                }
            } else if let Some(value) = fallback.default {
                SelectedItem::Value(Selected {
                    value,
                    shape: member_shape,
                    default: true,
                    check: false,
                })
            } else {
                return Err(unsupported(format!(
                    "assignment pattern without a value for member `{}`",
                    member.name()
                )));
            };
            items.push(item);
        }
        return Ok((items, false, false));
    }
    Err(mismatch())
}
/// A pattern used as a DPI copy-out target is positional. Use the same
/// element and member shapes as for a read, but exclude any conversion
/// that would change the width of a destination (10.9, 13.5).
pub(in crate::ast) fn check_output_pattern(
    root: ExprId,
    formal: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    let native = tree.declarations();
    let mut pending = vec![(root, Shape::Borrowed(formal))];
    let mut targets = Vec::new();
    while let Some((id, shape)) = pending.pop() {
        let shape = match typed_shape(id, tree, dims)? {
            Some(ty) => Shape::Owned(Arc::new(ty)),
            None => shape,
        };
        if shape
            .container()
            .is_some_and(|target| target.is_dynamic_sequence())
        {
            return Err(unsupported("non-writable dynamic array or queue pattern"));
        }
        let plan = bound_patterns::prepare_native(id, tree, session, dims, Some(&shape))?;
        if !matches!(plan.kind, NativeKind::List) {
            return Err(unsupported("DPI-C array output pattern must be positional"));
        }
        let (items, _, _) = select(
            tree,
            session,
            &tree.functions,
            plan.kind,
            plan.bindings,
            shape,
            dims,
        )?;
        for item in items {
            let SelectedItem::Value(item) = item else {
                return Err(mismatch());
            };
            let value = expression_binding::ungroup(item.value, native);
            let kind = &native.expression(value).kind;
            if !matches!(kind, ExprKind::Pattern { target: None, .. }) {
                let element = item
                    .shape
                    .type_id(&mut session.types, &tree.functions, &dims.const_env)
                    .ok_or_else(|| unsupported("DPI-C array output pattern element type"))?;
                let target = expression_types::type_of(tree, session, value, native, dims)?;
                let width = session.types.bit_stream(element).flatten();
                if width.is_none() || session.types.bit_stream(target).flatten() != width {
                    return Err(unsupported("DPI-C array output pattern element width"));
                }
                assignments::check_types(tree, session, dims, element, target, &|| {
                    "DPI-C array output pattern".into()
                })?;
            }
            if matches!(kind, ExprKind::Pattern { .. }) {
                pending.push((value, item.shape));
            } else {
                targets.push(value);
            }
        }
    }
    while let Some(id) = targets.pop() {
        let id = expression_binding::ungroup(id, native);
        if let ExprKind::Concatenation(parts) = &native.expression(id).kind {
            targets.extend(parts);
        } else {
            expression_binding::variable_lvalue(id, native, tree, session, dims, false)?;
        }
    }
    Ok(())
}

/// Resolve a native typed target into existing semantic shape metadata.
pub(in crate::ast) fn typed_shape(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<Option<VariableDimensions>> {
    let native = tree.declarations();
    let ExprKind::Pattern { target, .. } = &native.expression(root).kind else {
        return Err(mismatch());
    };
    let Some(target) = target else {
        return Ok(None);
    };
    let ty = if let Some((name, dimensions)) = type_binding::argument_alias(*target, native) {
        if !dimensions.is_empty() {
            return Err(unsupported("assignment pattern type"));
        }
        dims.type_aliases
            .get(&name)
            .cloned()
            .ok_or_else(|| unsupported(format!("assignment pattern type `{name}`")))?
    } else if let ExprKind::Type(id) = native.expression(*target).kind {
        let data = native.data_type(id);
        let celox_sv_syntax::DataTypeKind::Builtin(name) = &data.kind else {
            return Err(unsupported("assignment pattern type"));
        };
        if !data.packed_dimensions.is_empty()
            || !matches!(
                name.as_str(),
                "byte" | "shortint" | "int" | "longint" | "integer" | "time"
            )
        {
            return Err(unsupported("assignment pattern type"));
        }
        type_binding::builtin_type(name, data.signed).ok_or_else(mismatch)?
    } else {
        return Err(unsupported("assignment pattern type"));
    };
    Ok(Some(procedural::dimensions_from_type(&ty)))
}
pub(in crate::ast) fn constant_native(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<bound_patterns::Value> {
    let shape =
        typed_shape(root, tree, dims)?.ok_or_else(|| unsupported("assignment pattern type"))?;
    let value = bind_native(root, tree.declarations(), tree, session, dims, Some(&shape))?;
    super::constant_pattern_value(tree, session, value, &shape, dims)
}
pub(in crate::ast) fn expression(
    root: ExprId,
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    bind_native(root, tree.declarations(), tree, session, dims, Some(shape)).map(Some)
}
pub(in crate::ast) fn bind_native(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    shape: Option<&VariableDimensions>,
) -> Converted<Expr> {
    bind_pattern(root, native, tree, session, dims, shape, None)
}

/// A dynamic array or queue pattern determines its own length (10.9.1).
/// Index keys number elements from zero. A default can fill gaps but
/// contributes no indices of its own.
fn sequence_items(kind: NativeKind, bindings: Vec<Pair>) -> Converted<Vec<SlotValue>> {
    let count = match &kind {
        NativeKind::List => bindings.len(),
        NativeKind::Repeat(0) => {
            return Err(unsupported("zero assignment pattern repetition count"));
        }
        NativeKind::Repeat(times) => times
            .checked_mul(bindings.len())
            .ok_or_else(|| unsupported("assignment pattern repetition size"))?,
        NativeKind::Keyed(keys) => {
            let mut length = 0;
            for key in keys {
                match key {
                    Key::Index(index) => {
                        let next = usize::try_from(*index)
                            .ok()
                            .and_then(|n| n.checked_add(1))
                            .ok_or_else(|| unsupported("invalid dynamic array pattern index"))?;
                        length = length.max(next);
                    }
                    Key::Default => {}
                    _ => return Err(unsupported("non-index key in a dynamic array pattern")),
                }
            }
            length
        }
    };
    if count as u128 > containers::MAX_FIXED_PROPERTY_ELEMENTS {
        return Err(unsupported("dynamic array assignment pattern size"));
    }
    indexed_items(
        kind,
        bindings,
        count,
        |index| usize::try_from(index).ok(),
        None,
        Vec::new().into(),
    )
}

/// Use the same keys, index ranges, contextual conversions and defaults
/// for an array held as a sequence as for an ordinary flat variable.
/// A sequence keeps declaration order and singleton dimensions (10.9.1).
pub(in crate::ast) fn bind_pattern(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    shape: Option<&VariableDimensions>,
    storage: Option<&ContainerType>,
) -> Converted<Expr> {
    enum Job<'a> {
        Pattern(ExprId, Shape<'a>, Option<&'a ContainerType>),
        Fallback(Shape<'a>, Fallback, Option<&'a ContainerType>),
        Value(Selected<'a>, Option<&'a ContainerType>),
        Finish {
            count: usize,
            reverse: bool,
            keep: bool,
            storage: Option<&'a ContainerType>,
        },
        Broadcast(usize, Option<&'a ContainerType>),
    }
    let owned = typed_shape(root, tree, dims)?;
    let shape = owned.as_ref().or(shape).ok_or_else(|| {
        // The pattern itself tells which of a design's many it is.
        let mut text = native.token_text(native.expression(root).tokens);
        if let Some((end, _)) = text.char_indices().nth(80) {
            text.truncate(end);
            text.push_str("...");
        }
        unsupported(format!("assignment pattern without target shape: `{text}`"))
    })?;
    // Use the declared or contextual element type for each item, even
    // when passing a typed pattern straight to an open array (7.7).
    if let Some(target) = shape.container()
        && target.is_dynamic_sequence()
    {
        let plan = bound_patterns::prepare_native(root, tree, session, dims, Some(shape))?;
        let values = sequence_items(plan.kind, plan.bindings)?
            .into_iter()
            .map(|item| match item {
                SlotValue::Explicit(id) | SlotValue::Default(id) => {
                    containers::element_value(id, tree, session, dims, target)
                }
                SlotValue::Fallback(_) => unreachable!("sequence keys are indices or default"),
            })
            .collect::<Converted<_>>()?;
        return Ok(containers::call(
            system_functions::ContainerOp::Literal,
            target.layout.clone(),
            values,
        ));
    }
    let mut jobs = vec![Job::Pattern(root, Shape::Borrowed(shape), storage)];
    let mut operand = dimensions::pattern_operands(tree, dims);
    let mut values = Vec::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Pattern(id, shape, storage) => {
                let plan = bound_patterns::prepare_native(id, tree, session, dims, Some(&shape))?;
                let (items, reverse, keep) = select(
                    tree,
                    session,
                    &tree.functions,
                    plan.kind,
                    plan.bindings,
                    shape,
                    dims,
                )?;
                jobs.push(Job::Finish {
                    count: items.len(),
                    reverse,
                    keep,
                    storage,
                });
                let inner = storage.and_then(|s| s.element.container().map(AsRef::as_ref));
                jobs.extend(items.into_iter().rev().map(|item| match item {
                    SelectedItem::Value(selected) => Job::Value(selected, inner),
                    SelectedItem::Fallback { shape, fallback } => {
                        Job::Fallback(shape, fallback, inner)
                    }
                }));
            }
            Job::Fallback(shape, fallback, storage) => {
                let (items, reverse, keep) =
                    select_fallback(session, &tree.functions, fallback, shape, dims)?;
                jobs.push(Job::Finish {
                    count: items.len(),
                    reverse,
                    keep,
                    storage,
                });
                let inner = storage.and_then(|s| s.element.container().map(AsRef::as_ref));
                jobs.extend(items.into_iter().rev().map(|item| match item {
                    SelectedItem::Value(selected) => Job::Value(selected, inner),
                    SelectedItem::Fallback { shape, fallback } => {
                        Job::Fallback(shape, fallback, inner)
                    }
                }));
            }
            Job::Value(
                Selected {
                    value: id,
                    shape,
                    default,
                    check,
                },
                storage,
            ) => {
                let mut id = id;
                while let ExprKind::Group(inner) = native.expression(id).kind {
                    id = inner;
                }
                // A container member or element receives its item as a
                // container variable is assigned (10.9, 7.5-7.10): a
                // pattern, a concatenation or a container value.
                if let Some(container) = shape.container().cloned()
                    && shape.unpacked.is_empty()
                {
                    values.push(containers::assignment(id, tree, session, dims, &container)?);
                    continue;
                }
                let pattern = matches!(native.expression(id).kind, ExprKind::Pattern { .. });
                if default
                    && let Some(dim) = shape.unpacked.first()
                    && if pattern {
                        typed_shape(id, tree, dims)?
                            .is_some_and(|ty| ty.unpacked.len() < shape.unpacked.len())
                    } else {
                        native_rank(id, native, tree, session, dims)? < shape.unpacked.len()
                    }
                {
                    let (_, _, count) =
                        dimension_bounds(&tree.functions, &dim.left, &dim.right, dims)?;
                    let sub = Shape::Owned(Arc::new(shape.unpacked_element(&session.types)));
                    jobs.push(Job::Broadcast(count, storage));
                    let inner = storage.and_then(|s| s.element.container().map(AsRef::as_ref));
                    jobs.push(Job::Value(
                        Selected {
                            value: id,
                            shape: sub,
                            default: true,
                            check: false,
                        },
                        inner,
                    ));
                    continue;
                }
                // A row given as a variable or a typed pattern is a
                // whole array assignment, with its own type checks.
                if let Some(storage) = storage
                    && !matches!(
                        native.expression(id).kind,
                        ExprKind::Pattern { target: None, .. }
                    )
                {
                    values.push(containers::fixed_assignment(
                        id, tree, session, dims, storage,
                    )?);
                    continue;
                }
                // A nondefault item receives the selected member or element's
                // type (10.8). Bind a tagged union before querying its operand
                // in isolation: its tag and payload require that context (11.9).
                if !pattern
                    && ((shape.chandle && !shape.unpacked.is_empty())
                        || (!default
                            && shape.unpacked.is_empty()
                            && shape.packed.len() == 1
                            && shape
                                .members
                                .first()
                                .is_some_and(packed_structs::PackedMember::is_tagged)))
                {
                    values.push(expression_binding::bind_value(
                        id,
                        native,
                        tree,
                        session,
                        dims,
                        Some(&shape),
                    )?);
                    continue;
                }
                // A default that is not broadcast to the elements is an
                // array of the selected one's type, checked as an item is
                // (IEEE 1800-2023 10.9.1, 7.6).
                if check || (default && !pattern && !shape.unpacked.is_empty()) {
                    check_native_array(tree, session, id, &shape, dims)?;
                }
                // An item of an unpacked level is assigned to a subarray, so
                // a value that is no array is not assignment compatible with
                // it (10.9.1, 7.6).
                if check && !pattern && !shape.unpacked.is_empty() {
                    check_subarray_item(tree, session, id, &shape, dims)?;
                }
                // A typed pattern of a member must name the member's
                // structure type (6.22.3).
                if pattern
                    && shape.unpacked.is_empty()
                    && let Some(structure) =
                        unpacked_structs::shape_struct(&shape, tree, session, dims)?
                {
                    unpacked_structs::check_value(structure, id, native, tree, session, dims)?;
                }
                if let Some(aggregate) = shape.unpacked_struct_in(&session.types).cloned()
                    && shape.unpacked.is_empty()
                    && !pattern
                {
                    // A default that is not a structure of the member's type
                    // applies to each of its members (IEEE 1800-2023 10.9.2).
                    if default
                        && !unpacked_structs::value_struct(id, native, tree, session, dims)
                            .zip(unpacked_structs::shape_struct(&shape, tree, session, dims)?)
                            .is_some_and(|(value, target)| session.types.matches(value, target))
                    {
                        let members = aggregate.members();
                        jobs.push(Job::Finish {
                            count: members.len(),
                            reverse: false,
                            keep: true,
                            storage: None,
                        });
                        jobs.extend(members.iter().rev().map(|member| {
                            Job::Value(
                                Selected {
                                    value: id,
                                    shape: Shape::Owned(Arc::new(shape.member_shape(
                                        &session.types,
                                        &member.name,
                                        &member.r#type,
                                    ))),
                                    default: true,
                                    check: false,
                                },
                                None,
                            )
                        }));
                        continue;
                    }
                    let structure = shape
                        .type_id(&mut session.types, &tree.functions, &dims.const_env)
                        .ok_or_else(|| unsupported("unpacked structure member type"))?;
                    unpacked_structs::check_value(structure, id, native, tree, session, dims)?;
                    values.push(expression_binding::bind_value(
                        id, native, tree, session, dims, None,
                    )?);
                    continue;
                }
                // An item of an enumerated element is of its type (6.19.3).
                if !pattern
                    && shape.unpacked.is_empty()
                    && !containers::holds_container(&shape, tree, session, dims)
                    && let Some(enumeration) = shape
                        .type_id(&mut session.types, &tree.functions, &dims.const_env)
                        .filter(|ty| session.types.is_enum(*ty))
                {
                    assignments::check_assign(
                        tree,
                        session,
                        id,
                        native,
                        dims,
                        enumeration,
                        || "assignment pattern item".into(),
                    )?;
                }
                // A handle is checked where it is one element; a value
                // given to a subarray is an array, checked as one above.
                let class = expression_binding::objects::shape_class(&shape, tree, session, dims);
                if let Some(class) = class.as_deref()
                    && !pattern
                    && shape.unpacked.is_empty()
                {
                    if let Some(call) = expression_binding::object_constructor(
                        tree, session, id, native, dims, class,
                    )? {
                        values.push(call);
                        continue;
                    }
                    expression_binding::check_handle_assignment(
                        tree,
                        session,
                        id,
                        native,
                        dims,
                        class,
                        || "assignment pattern member".into(),
                    )?;
                }
                let scalar_string = shape.string && shape.unpacked.is_empty();
                if (scalar_string || class.is_some()) && !pattern {
                    let value =
                        expression_binding::bind_value(id, native, tree, session, dims, None)?;
                    values.push(if scalar_string {
                        expression_binding::string_operand(value, dims)
                    } else {
                        value
                    });
                    continue;
                }
                if pattern {
                    // A chandle has no elements a pattern could give (6.14).
                    if shape.chandle && shape.unpacked.is_empty() {
                        expression_binding::check_chandle_assignment(
                            true, id, tree, native, dims, session,
                        )?;
                    }
                    let typed = typed_shape(id, tree, dims)?;
                    jobs.push(Job::Pattern(
                        id,
                        typed
                            .map(|shape| Shape::Owned(Arc::new(shape)))
                            .unwrap_or(shape),
                        storage,
                    ));
                } else {
                    let chandle = shape.chandle && shape.unpacked.is_empty();
                    expression_binding::check_chandle_assignment(
                        chandle, id, tree, native, dims, session,
                    )?;
                    let value = if chandle {
                        expression_binding::bind_chandle_value(
                            id, native, tree, session, dims, None,
                        )?
                    } else {
                        expression_binding::bind_value(id, native, tree, session, dims, None)?
                    };
                    let type_dims = operand(id, session)?;
                    let signed =
                        dimensions::expression_signedness(&value, &type_dims, &type_dims.const_env)
                            .ok_or_else(|| unsupported("assignment pattern operand signedness"))?;
                    let descend_default = default
                        && (shape.unpacked.is_empty()
                            || native_rank(id, native, tree, session, dims)?
                                < shape.unpacked.len());
                    let value_type =
                        bound_patterns::native_value_type(id, tree, session, &type_dims)?;
                    values.push(assignment_value(
                        tree,
                        session,
                        &value,
                        signed,
                        value_type.as_ref(),
                        &shape,
                        dims,
                        descend_default,
                    )?);
                }
            }
            Job::Finish {
                count,
                reverse,
                keep,
                storage,
            } => {
                let start = values.len().checked_sub(count).ok_or_else(mismatch)?;
                let mut parts = values.split_off(start);
                if let Some(storage) = storage {
                    values.push(containers::fixed_pattern_literal(storage, parts));
                    continue;
                }
                if reverse {
                    parts.reverse();
                }
                values.push(if !keep && parts.len() == 1 {
                    parts.pop().unwrap()
                } else {
                    Expr::Concat(parts)
                });
            }
            Job::Broadcast(count, storage) => {
                let value = values.pop().ok_or_else(mismatch)?;
                values.push(if let Some(storage) = storage {
                    containers::fixed_pattern_literal(storage, vec![value; count])
                } else if count == 1 {
                    value
                } else {
                    Expr::Concat(vec![value; count])
                });
            }
        }
    }
    if values.len() != 1 {
        return Err(mismatch());
    }
    values.pop().ok_or_else(mismatch)
}
/// The member values of an assignment pattern for an unpacked structure
/// (IEEE 1800-2023 10.9.2), first declared first.
fn unpacked_struct_items<'a>(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    functions: &const_functions::ConstantFunctions,
    parent: &VariableDimensions,
    aggregate: &unpacked_structs::UnpackedStruct,
    kind: NativeKind,
    bindings: Vec<Pair>,
    dims: &PackedDimensions,
) -> Converted<Vec<SelectedItem<'a>>> {
    let members = aggregate.members();
    match kind {
        NativeKind::List => {
            if bindings.len() != members.len() {
                return Err(unsupported(format!(
                    "assignment pattern with {} items for {} structure members",
                    bindings.len(),
                    members.len()
                )));
            }
            Ok(members
                .iter()
                .zip(bindings)
                .map(|(member, value)| {
                    SelectedItem::Value(Selected {
                        value,
                        shape: Shape::Owned(Arc::new(parent.member_shape(
                            &session.types,
                            &member.name,
                            &member.r#type,
                        ))),
                        default: false,
                        check: false,
                    })
                })
                .collect())
        }
        NativeKind::Repeat(times) => Ok(indexed_items(
            NativeKind::Repeat(times),
            bindings,
            members.len(),
            |_| None,
            None,
            Vec::new().into(),
        )?
        .into_iter()
        .zip(members)
        .map(|(slot, member)| match slot {
            SlotValue::Explicit(value) => SelectedItem::Value(Selected {
                value,
                shape: Shape::Owned(Arc::new(parent.member_shape(
                    &session.types,
                    &member.name,
                    &member.r#type,
                ))),
                default: false,
                check: false,
            }),
            SlotValue::Default(_) | SlotValue::Fallback(_) => {
                unreachable!("repeat patterns produce explicit items")
            }
        })
        .collect()),
        NativeKind::Keyed(keys) => {
            let mut named = Vec::new();
            let mut typed = Vec::new();
            let mut default = None;
            for (key, value) in keys.into_iter().zip(bindings) {
                match key {
                    Key::Member(name) => {
                        if aggregate.member(&name).is_some() {
                            if named.iter().any(|(seen, _)| seen == &name) {
                                return Err(unsupported("duplicate assignment pattern key"));
                            }
                            named.push((name, value));
                        } else if let Some(key) = type_alias_key(session, functions, dims, &name)? {
                            typed.push((key, value));
                        } else {
                            return Err(unsupported(format!(
                                "assignment pattern key `{name}` that is not a structure member"
                            )));
                        }
                    }
                    Key::Type(id) => {
                        typed.push((key_type(tree, session, id, dims)?, value));
                    }
                    Key::Default => {
                        if default.replace(value).is_some() {
                            return Err(unsupported("duplicate assignment pattern key"));
                        }
                    }
                    Key::Index(_) | Key::Name { .. } => {
                        return Err(unsupported("structure assignment pattern form"));
                    }
                }
            }
            let typed: Arc<[(semantic_types::TyId, Pair)]> = typed.into();
            // Member, then type (direct or propagated into nested aggregates),
            // then default keys, as for a packed structure (10.9.2).
            let mut items = Vec::with_capacity(members.len());
            for member in members {
                let member_shape = Shape::Owned(Arc::new(parent.member_shape(
                    &session.types,
                    &member.name,
                    &member.r#type,
                )));
                let item =
                    if let Some((_, value)) = named.iter().find(|(name, _)| *name == member.name) {
                        SelectedItem::Value(Selected {
                            value: *value,
                            shape: member_shape,
                            default: false,
                            check: false,
                        })
                    } else if let Some((_, value)) = typed.iter().rev().find(|(key, _)| {
                        type_matches(session, functions, dims, &member.r#type, *key)
                    }) {
                        SelectedItem::Value(Selected {
                            value: *value,
                            shape: member_shape,
                            default: false,
                            check: false,
                        })
                    } else if has_nested_type_match(&member_shape, &typed, session, functions, dims)
                    {
                        SelectedItem::Fallback {
                            shape: member_shape,
                            fallback: Fallback {
                                typed: typed.clone(),
                                default,
                            },
                        }
                    } else if let Some(value) = default {
                        SelectedItem::Value(Selected {
                            value,
                            shape: member_shape,
                            default: true,
                            check: false,
                        })
                    } else {
                        return Err(unsupported(format!(
                            "assignment pattern without a value for member `{}`",
                            member.name
                        )));
                    };
                items.push(item);
            }
            Ok(items)
        }
    }
}
fn native_rank(
    mut id: ExprId,
    native: &celox_sv_syntax::Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<usize> {
    let root = id;
    let mut indices = 0;
    loop {
        match &native.expression(id).kind {
            ExprKind::Group(inner) => id = *inner,
            ExprKind::Select {
                expression,
                dimension,
            } if matches!(dimension.kind, celox_sv_syntax::DimensionKind::Index(_)) => {
                indices += 1;
                id = *expression;
            }
            ExprKind::Name(name) => {
                return Ok(dims
                    .get(&instances::normalize_identifier(&name.spelling))
                    .map_or(0, |shape| shape.unpacked.len().saturating_sub(indices)));
            }
            _ => {
                // Members and subarrays retain their resolved unpacked shape.
                // An array-valued default is copied as a whole value rather
                // than broadcast into scalar elements (10.9.2).
                if let Some(shape) = dimensions::operand_shape(root, tree, session, dims)? {
                    return Ok(shape.unpacked.len());
                }
                // Any other expression, such as a call returning an array,
                // has the unpacked dimensions of its own type.
                let Ok(mut ty) = expression_types::type_of(tree, session, root, native, dims)
                else {
                    return Ok(0);
                };
                let mut rank = 0;
                while let semantic_types::TyData::Array {
                    kind: semantic_types::ArrayKind::Fixed(_),
                    element,
                } = session.types.data(ty)
                {
                    rank += 1;
                    ty = *element;
                }
                return Ok(rank);
            }
        }
    }
}
fn check_subarray_item(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Converted<()> {
    let Some(item) = dimensions::operand_shape(id, tree, session, dims)? else {
        return Ok(());
    };
    if !item.unpacked.is_empty() || containers::holds_container(&item, tree, session, dims) {
        return Ok(());
    }
    let Some(target) = shape.type_id(&mut session.types, &tree.functions, &dims.const_env) else {
        return Ok(());
    };
    Err(AnalyzerError::NotUnpackedArray {
        context: "assignment pattern item".into(),
        target: session.types.spell(target),
    })
}
fn check_native_array(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    shape: &VariableDimensions,
    dims: &PackedDimensions,
) -> Converted<()> {
    array_compatibility::check_native_unpacked_assignment(
        tree,
        session,
        id,
        shape,
        || "assignment pattern item".into(),
        dims,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    struct Original(Option<SyntaxTree>);
    impl Drop for Original {
        fn drop(&mut self) {
            if let Some(tree) = self.0.take() {
                std::thread::Builder::new()
                    .stack_size(128 * 1024 * 1024)
                    .spawn(move || drop(tree))
                    .unwrap()
                    .join()
                    .unwrap();
            }
        }
    }
    #[test]
    fn deeply_nested_native_typed_patterns_share_the_job_stack() {
        let session = &mut Session::default();
        let tree = std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn(|| {
                let source = format!(
                    "module M(output logic y);typedef logic [0:0] T;assign y={}1{};endmodule",
                    "T'{".repeat(500),
                    "}".repeat(500)
                );
                crate::source_tree::parse_source(&source, Path::new("native-deep-typed-pattern.sv"))
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        let original = Original(Some(tree));
        let context = AnalysisContext::unspecialized(original.0.as_ref().unwrap());
        let tree = &context;
        let root = tree.declarations().assign_statements[0].assignments[0].right;
        let mut ty = Type::new(TypeKind::Logic);
        ty.packed_ranges.push(PackedRange::new(
            ConstExpr::Literal("0".into()),
            ConstExpr::Literal("0".into()),
        ));
        let dims = PackedDimensions::new(
            HashMap::default(),
            &ConstEnv::default(),
            &TypeAliases::from_iter([("T".into(), ty)]),
        );
        let result = bind_native(root, tree.declarations(), tree, session, &dims, None).map(Some);
        drop(context);
        drop(original);
        assert!(matches!(
            result.unwrap().unwrap(),
            Expr::Resize { width: 1, .. }
        ));
    }
    #[test]
    fn deeply_nested_native_patterns_check_dimensions_on_the_default_stack() {
        let session = &mut Session::default();
        let tree = std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn(|| {
                let source = format!(
                    "module M(output logic y);assign y={}1{};endmodule",
                    "'{".repeat(500),
                    "}".repeat(500)
                );
                crate::source_tree::parse_source(
                    &source,
                    Path::new("native-deep-vector-pattern.sv"),
                )
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        let original = Original(Some(tree));
        let context = AnalysisContext::unspecialized(original.0.as_ref().unwrap());
        let tree = &context;
        let root = tree.declarations().assign_statements[0].assignments[0].right;
        let shape = procedural::dimensions_from_type(&Type::new(TypeKind::Logic));
        let dims = PackedDimensions::new(
            HashMap::default(),
            &ConstEnv::default(),
            &TypeAliases::default(),
        );
        let result = expression(root, &shape, tree, session, &dims);
        let mut ty = Type::new(TypeKind::Logic);
        ty.packed_ranges = vec![
            PackedRange::new(
                ConstExpr::Literal("0".into()),
                ConstExpr::Literal("0".into())
            );
            500
        ];
        let ranked = expression(
            root,
            &procedural::dimensions_from_type(&ty),
            tree,
            session,
            &dims,
        );
        drop(context);
        drop(original);
        assert!(matches!(result, Err(AnalyzerError::Parse(_))));
        let ranked = ranked.unwrap().unwrap();
        let mut at = &ranked;
        let mut depth = 0;
        while let Expr::Concat(parts) = at {
            assert_eq!(parts.len(), 1);
            depth += 1;
            at = &parts[0];
        }
        assert_eq!(depth, 499);
        assert!(matches!(at, Expr::Resize { width: 1, .. }));
        drop(ranked);
    }
}
