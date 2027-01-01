//! Member, bit, part and indexed selects of a value of a known type, such as
//! a class property read through its handle or a container element.
//!
//! A select of a variable takes the bits that its layout places at the
//! selected positions (IEEE 1800-2023 7.2.1, 11.5.1). A value that is no
//! variable has the layout of its type: the selection of a value of type
//! `T` is the selection of a variable of type `T`, applied to the value.
//! The positions are computed from that layout alone, and the indices are
//! bound in the scope of the expression, so a select inside an index, of
//! another value or of the same one, is bound on its own.
use super::*;

/// One step of a select chain on a value: a member, or a select.
pub(in crate::ast) enum Step<'a> {
    Member(String),
    Select(ExprId, &'a DimensionKind),
}

/// The members and selects that native expression `root` applies to its
/// subexpression `base`, innermost first, or `None` when another kind of
/// expression comes between them.
pub(in crate::ast) fn steps<'a>(
    root: ExprId,
    base: ExprId,
    native: &'a Declarations,
) -> Option<Vec<Step<'a>>> {
    let base = ungroup(base, native);
    let mut steps = Vec::new();
    let mut id = ungroup(root, native);
    while id != base {
        match &native.expression(id).kind {
            ExprKind::Select {
                expression,
                dimension,
            } => {
                steps.push(Step::Select(id, &dimension.kind));
                id = ungroup(*expression, native);
            }
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                steps.push(Step::Member(instances::normalize_identifier(
                    &name.spelling,
                )));
                id = ungroup(*expression, native);
            }
            _ => return None,
        }
    }
    steps.reverse();
    Some(steps)
}

/// A selection of a value: the selection of a variable that holds it, the
/// checks of the tags its members cross, and the scope with its layout.
pub(in crate::ast) struct Selection {
    pub(in crate::ast) lvalue: LValue,
    pub(in crate::ast) guards: Vec<Expr>,
    pub(in crate::ast) scope: PackedDimensions,
    member_kind: Option<TypeKind>,
}

/// The indices and member names after a record-array leaf, e.g.
/// `[i].rows[j].word` in `q[k].data[i].rows[j].word`. Reuse the
/// variable selection path, including clipping at each record boundary.
fn indexed_records(key: &str, mut steps: &[Step<'_>]) -> Converted<element_members::ElementMember> {
    let mut chain = Vec::new();
    while !steps.is_empty() {
        let mut indices = Vec::new();
        let mut element = None;
        while let [Step::Select(id, DimensionKind::Index(index)), rest @ ..] = steps {
            indices.push(*index);
            element = Some(*id);
            steps = rest;
        }
        let mut members = Vec::new();
        while let [Step::Member(name), rest @ ..] = steps {
            members.push(name.clone());
            steps = rest;
        }
        if members.is_empty() || indices.is_empty() {
            return Err(unsupported("member of a record array slice"));
        }
        chain.push(element_members::IndexedMember {
            element: element.ok_or_else(disagreement)?,
            indices,
            members,
        });
    }
    let mut chain = chain.into_iter();
    Ok(element_members::ElementMember {
        name: key.to_owned(),
        prefix: Vec::new(),
        first: chain.next().ok_or_else(disagreement)?,
        nested: chain.collect(),
    })
}

/// The selection that `steps` make of a value of type `ty`, as a selection
/// of variable `key`, with `dimensions` extended by the layout of `key`.
/// A write assigns the selection of a variable `key` that holds the value.
/// Each member is accessed as a member of a variable is, so a member of a
/// tagged union, at any depth, is checked against the tag that `value`, the
/// value selected from, holds (IEEE 1800-2023 7.3.2).
#[allow(clippy::too_many_arguments)]
pub(in crate::ast) fn selection(
    key: &str,
    value: Expr,
    ty: &Type,
    steps: &[Step<'_>],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Selection> {
    selection_in(
        key, value, ty, steps, native, tree, session, dimensions, false,
    )
}

#[allow(clippy::too_many_arguments)]
fn selection_in(
    key: &str,
    value: Expr,
    ty: &Type,
    steps: &[Step<'_>],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    normalize_single: bool,
) -> Converted<Selection> {
    let mut scope = dimensions.clone();
    let mut shape = procedural::dimensions_from_type(ty);
    let two_state_scalar = normalize_single && shape.unpacked.is_empty() && shape.is_2state;
    if normalize_single
        && shape.unpacked.is_empty()
        && shape.packed.len() == 1
        && !(eval_ast_const_expr(
            &tree.functions,
            &shape.packed[0].right,
            &dimensions.const_env,
        ) == Some(0)
            && eval_ast_const_expr(
                &tree.functions,
                &shape.packed[0].left,
                &dimensions.const_env,
            )
            .is_some_and(|left| left >= 0))
    {
        shape.packed[0].normalize_single = true;
    }
    scope.insert(key.to_owned(), shape);
    scope
        .expression_signedness
        .insert(key.to_owned(), ty.is_signed());
    let mut parts = vec![key.to_owned()];
    parts.extend(steps.iter().map_while(|step| match step {
        Step::Member(name) => Some(name.clone()),
        Step::Select(..) => None,
    }));
    let indexed = if !ty.unpacked_ranges().is_empty() && !ty.members.is_empty() {
        steps
            .iter()
            .rposition(|step| matches!(step, Step::Member(_)))
    } else {
        None
    };
    let suffix = steps[indexed.map_or(parts.len() - 1, |i| i + 1)..]
        .iter()
        .map(|step| match step {
            Step::Select(_, dimension) => Ok(*dimension),
            Step::Member(name) => Err(unsupported(format!(
                "member `{name}` of a select of a value"
            ))),
        })
        .collect::<Converted<Vec<_>>>()?;
    // Every unpacked dimension must be consumed by an element index.
    // A range, even one of length one, still selects an array (7.4.5).
    let scalar_kind = |ty: &Type| {
        (suffix.len() == ty.unpacked_ranges().len()
            && suffix
                .iter()
                .all(|dim| matches!(dim, DimensionKind::Index(_))))
        .then(|| ty.kind())
    };
    if let Some(end) = indexed {
        let element = indexed_records(key, &steps[..=end])?;
        if element.first.indices.len() != ty.unpacked_ranges().len() {
            return Err(unsupported("member of a record array without all indices"));
        }
        let mut guards = Vec::new();
        let mut current = ty.clone();
        let mut count = 0;
        let tagged = direct::holds_tagged(ty);
        for part in std::iter::once(&element.first).chain(&element.nested) {
            // Bind the same index sites for the guard and the selected
            // value. A guard uses the value of the indexed element, not
            // the entire leaf containing all the records.
            if tagged {
                for &id in &part.indices {
                    let index = direct::runtime_index_value(id, native, tree, session, dimensions)?;
                    std::sync::Arc::make_mut(&mut scope.member_indices).insert(id, index);
                }
            }
            count += part.indices.len();
            let (checks, selected) =
                packed_structs::element_guards(&current.members, &part.members, || {
                    read(
                        value.clone(),
                        ty,
                        &steps[..count],
                        native,
                        tree,
                        session,
                        &scope,
                    )
                })?
                .ok_or_else(|| unsupported("structure array member"))?;
            guards.extend(checks);
            current = selected;
            count += part.members.len();
        }
        let mut lvalue = direct::indexed_members::lvalue(
            element, &suffix, native, tree, session, &scope, false,
        )?;
        let member_kind = scalar_kind(&current);
        member_state(&mut lvalue, member_kind);
        return Ok(Selection {
            lvalue,
            guards,
            scope,
            member_kind,
        });
    }
    let (guards, member_kind) = if parts.len() > 1 {
        packed_structs::member_guards(&parts, value, &scope)?
            .map(|(guards, ty)| (guards, scalar_kind(&ty)))
            .unwrap_or_default()
    } else if ty.kind() == TypeKind::String
        || !ty.unpacked_ranges().is_empty()
            && matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal)
    {
        (Vec::new(), scalar_kind(ty))
    } else {
        (Vec::new(), None)
    };
    let two_state_select = two_state_scalar && parts.len() == 1;
    let mut lvalue = match (parts.len(), suffix.is_empty()) {
        (1, true) => LValue::Ident(key.to_owned()),
        (_, true) => packed_structs::whole_member(tree, parts, None, &scope)?,
        (1, false) => direct::select_suffix(
            key.to_owned(),
            &suffix,
            native,
            tree,
            session,
            &scope,
            &scope,
            false,
            false,
        )?,
        (_, false) => {
            packed_structs::select_member(tree, parts, None, &scope, |name, context, strict| {
                direct::select_suffix(
                    name, &suffix, native, tree, session, context, &scope, strict, false,
                )
            })?
        }
    };
    if two_state_select && let LValue::Select { is_2state, .. } = &mut lvalue {
        *is_2state = true;
    }
    Ok(Selection {
        lvalue,
        guards,
        scope,
        member_kind,
    })
}

/// Real values and string handles are two-state even when another member gives
/// the record four-state storage. Convert an invalid selection to the
/// member's default before decoding the bits (IEEE 1800-2023 7.4.5).
pub(super) fn member_state(lvalue: &mut LValue, kind: Option<TypeKind>) {
    if matches!(
        kind,
        Some(TypeKind::Real | TypeKind::Shortreal | TypeKind::String)
    ) && let LValue::Select { is_2state, .. } = lvalue
    {
        *is_2state = true;
    }
}

/// The value that `steps` select of `value`, of type `ty`.
pub(in crate::ast) fn read(
    value: Expr,
    ty: &Type,
    steps: &[Step<'_>],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    // `$` starts no identifier, so the key names no declaration.
    const KEY: &str = "$value";
    let (value, source) = packed_structs::checked_source(value, ty);
    let mut selection = selection_in(
        KEY,
        value.clone(),
        ty,
        steps,
        native,
        tree,
        session,
        dimensions,
        true,
    )?;
    // An invalid array index reads an empty string or real zero. Apply
    // the conversion to the read only. A write into a typed string local
    // must keep its string type through assignment sizing.
    member_state(&mut selection.lvalue, selection.member_kind);
    // An unguarded member needs no saved receiver. Give the selection
    // its original source so an out-of-bounds read that folds to a
    // default still evaluates the receiver once (e.g. q.pop_front()).
    let (value, source) = if selection.guards.is_empty() {
        (source.unwrap_or(value), None)
    } else {
        (value, source)
    };
    let read = statements::expr_from_selection(
        tree,
        &session.types,
        value,
        &selection.lvalue,
        &selection.scope,
    );
    let bits =
        packed_structs::sampled_member(source, selection.guards, read, tree, &selection.scope)?;
    if selection.member_kind == Some(TypeKind::String) {
        return Ok(strings::call(StringOp::FromHandle, vec![bits]));
    }
    Ok(unpacked_structs::real_from_bits(
        selection.member_kind,
        bits,
    ))
}
