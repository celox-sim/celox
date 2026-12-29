//! Unpacked array reductions (IEEE 1800-2023 7.12.3).
use super::*;
use celox_sv_syntax::{Declarations, ExprId, ExprKind};
use system_functions::ContainerOp;

/// A chandle is no integral value to combine (IEEE 1800-2023 6.14).
fn chandle_elements() -> AnalyzerError {
    AnalyzerError::IllegalChandleUse {
        detail: "an array reduction of chandle elements".into(),
    }
}

/// The reduction that array method `name` performs (7.12.3), the one
/// definition binding and result typing share.
pub(super) fn reduction_op(name: &str) -> Option<ContainerOp> {
    Some(match name {
        "sum" => ContainerOp::ReduceSum,
        "product" => ContainerOp::ReduceProduct,
        "and" => ContainerOp::ReduceAnd,
        "or" => ContainerOp::ReduceOr,
        "xor" => ContainerOp::ReduceXor,
        _ => return None,
    })
}

fn iterator_names(call: ExprId, native: &Declarations) -> Converted<(String, String)> {
    let arguments = match &native.expression(call).kind {
        ExprKind::Call { arguments, .. } => arguments.as_slice(),
        _ => &[],
    };
    let argument = |arg: &celox_sv_syntax::Argument| match arg.value {
        None if arg.name.is_none() => Ok(None),
        Some(value) if arg.name.is_none() => match &native.expression(value).kind {
            ExprKind::Name(name) => Ok(Some(instances::normalize_identifier(&name.spelling))),
            _ => Err(unsupported("array reduction iterator argument")),
        },
        _ => Err(unsupported("named array reduction argument")),
    };
    let (iterator, index_method) = match arguments {
        [] => (None, None),
        [item] => (argument(item)?, None),
        [item, method] => (argument(item)?, argument(method)?),
        _ => return Err(unsupported("array reduction arguments")),
    };
    Ok((
        iterator.unwrap_or_else(|| "item".into()),
        index_method.unwrap_or_else(|| "index".into()),
    ))
}

struct Call {
    call: ExprId,
    base: ExprId,
    projection: Option<ExprId>,
    op: ContainerOp,
}

fn parse(id: ExprId, native: &Declarations) -> Option<Call> {
    let (call, projection) = match native.expression(id).kind {
        ExprKind::ArrayMethodWith {
            expression,
            predicate,
        } => (expression, Some(predicate)),
        _ => (id, None),
    };
    let callee = match &native.expression(call).kind {
        ExprKind::Call { expression, .. } => *expression,
        _ => call,
    };
    let ExprKind::Member {
        expression: base,
        separator,
        name,
    } = &native.expression(callee).kind
    else {
        return None;
    };
    if separator != "." {
        return None;
    }
    let op = reduction_op(name.spelling.as_str())?;
    Some(Call {
        call,
        base: *base,
        projection,
        op,
    })
}

pub(super) fn is_reduction(id: ExprId, native: &Declarations) -> bool {
    parse(id, native).is_some()
}

fn check_arguments(
    call: ExprId,
    projection: Option<ExprId>,
    native: &Declarations,
) -> Converted<()> {
    if projection.is_none()
        && let ExprKind::Call { arguments, .. } = &native.expression(call).kind
        && arguments
            .iter()
            .any(|arg| arg.value.is_some() || arg.name.is_some())
    {
        return Err(unsupported(
            "array reduction arguments require a with expression",
        ));
    }
    Ok(())
}

fn fixed_element_type(shape: &VariableDimensions, dimensions: usize) -> Converted<Type> {
    let mut element = type_names::declared_type(shape)
        .cloned()
        .ok_or_else(|| unsupported("array reduction element type"))?;
    element.unpacked_ranges_mut().drain(..dimensions);
    Ok(element)
}

fn container_index(container: &ContainerType) -> Type {
    if container.layout.kind.wildcard_index() {
        type_binding::builtin_type("string", None).unwrap()
    } else {
        container.key.clone().unwrap_or_else(procedural::int_type)
    }
}

/// The iterator shadows surrounding declarations even in a type-only query.
pub(super) fn projection_scope(
    receiver: ExprId,
    call: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<PackedDimensions> {
    let (element, index_type) = if let Some(container) =
        containers::native_type(receiver, tree.declarations(), tree, session, dims).ok()?
    {
        (container.element.clone(), container_index(&container))
    } else {
        let (name, prefix) = containers::fixed_receiver(receiver, tree)?;
        let shape = dims.get(&name)?;
        shape.unpacked.get(prefix.len())?;
        (
            fixed_element_type(shape, prefix.len() + 1).ok()?,
            procedural::int_type(),
        )
    };
    let (item, index) = iterator_names(call, tree.declarations()).ok()?;
    Some(locators::Iterator::scope(
        dims,
        (&item, &index),
        "$celox_index",
        &element,
        &index_type,
        None,
    ))
}

fn numeric_type(data: &semantic_types::TyData) -> Converted<Type> {
    Ok(match data {
        semantic_types::TyData::Packed(bits) => Type::packed_bits(bits),
        semantic_types::TyData::Real => type_binding::builtin_type("real", None).unwrap(),
        semantic_types::TyData::Shortreal => type_binding::builtin_type("shortreal", None).unwrap(),
        _ => {
            return Err(unsupported(
                "array reduction operator is undefined for the projected type",
            ));
        }
    })
}

/// Evaluate a method of a constant array at elaboration (11.2.1). Use
/// the same typed element literals as a constant subscript, including X/Z.
pub(super) fn constant(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<ConstExpr>> {
    let Some(Call {
        call,
        base,
        projection: predicate,
        op,
    }) = parse(id, native)
    else {
        return Ok(None);
    };
    let Some(name) = expression_binding::native_name(tree, base, native) else {
        return Ok(None);
    };
    let fact = |key| {
        dims.const_env
            .get(&dimensions::parameter_element_marker(&name, key))
            .copied()
    };
    let (Some(left), Some(right), Some(encoding)) = (fact("left"), fact("right"), fact("type"))
    else {
        return Ok(None);
    };
    check_arguments(call, predicate, native)?;
    let width =
        usize::try_from(encoding >> 2).map_err(|_| unsupported("constant array element width"))?;
    let signed = encoding & 1 != 0;
    let mut element = procedural::vector_type(width, signed);
    if encoding & 2 != 0 {
        element.kind = TypeKind::Bit;
    }
    if let Some(kind) = parameters::array_element_precision(&name, &dims.const_env) {
        element.kind = kind;
    }
    let (item, method) = iterator_names(call, native)?;
    let index = "$celox_index";
    let scope = locators::Iterator::scope(
        dims,
        (&item, &method),
        index,
        &element,
        &procedural::int_type(),
        None,
    );
    let (value, ty) = if let Some(predicate) = predicate {
        let value = expression_binding::value(predicate, native, tree, session, &scope)?;
        let id = expression_types::type_of(tree, session, predicate, native, &scope)?;
        (value, numeric_type(session.types.data(id))?)
    } else {
        (Expr::Ident(item.clone()), element)
    };
    let floating = matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal);
    let mut acc = match op {
        ContainerOp::ReduceProduct => 1.0,
        ContainerOp::ReduceSum => 0.0,
        _ if floating => return Err(unsupported("bitwise array reduction of a real value")),
        _ => 0.0,
    };
    let mut values = Vec::new();
    for offset in 0..=left.abs_diff(right) {
        let subscript = if left <= right {
            left.wrapping_add_unsigned(offset)
        } else {
            left.wrapping_sub_unsigned(offset)
        };
        let Some(literal) = parameters::array_element_value(&name, subscript, &dims.const_env)
        else {
            return Ok(None);
        };
        let bindings = [
            (item.clone(), literal),
            (
                index.into(),
                Expr::Literal(format!("32'sh{:08x}", subscript as u32)),
            ),
        ]
        .into_iter()
        .collect();
        let projected = substitute_expr_constants_with_parameter_literals(
            tree,
            session,
            value.clone(),
            &scope.const_env,
            &bindings,
        );
        if floating {
            let Some(v) = expr_to_const(session, projected)
                .and_then(|v| typecheck::eval_real_const_expr(&v, &*scope.const_env))
            else {
                return Ok(None);
            };
            acc = if op == ContainerOp::ReduceSum {
                acc + v
            } else {
                acc * v
            };
            if ty.kind() == TypeKind::Shortreal {
                acc = f64::from(acc as f32);
            }
        } else {
            values.push(projected);
        }
    }
    if floating {
        return Ok(expr_to_const(session, parameters::real_value_literal(acc)));
    }
    let width = casts::expr_type_from_type(&tree.functions, &ty, &dims.const_env)
        .ok_or_else(|| unsupported("constant reduction result width"))?
        .width;
    let signed = ty.is_signed();
    let result = Expr::Resize {
        expr: Box::new(integral_fold(op, width, values.into_iter())),
        width,
        signed,
    };
    Ok(selects::indexed_expression_value(
        tree, session, result, dims,
    ))
}

/// Shape queries do not evaluate the receiver or projection (20.6, 20.7).
pub(super) fn query_shape(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<VariableDimensions>> {
    let Some(call) = parse(id, native) else {
        return Ok(None);
    };
    let Ok(receiver) = expression_types::type_of(tree, session, call.base, native, dims) else {
        return Ok(None);
    };
    if !matches!(
        session.types.data(receiver),
        semantic_types::TyData::Array { .. }
    ) {
        return Ok(None);
    }
    check_arguments(call.call, call.projection, native)?;
    let result = expression_types::type_of(tree, session, id, native, dims)?;
    let data = session.types.data(result);
    if matches!(data, semantic_types::TyData::Chandle) {
        return Err(chandle_elements());
    }
    let ty = numeric_type(data)?;
    check_operator(call.op, &ty)?;
    Ok(Some(procedural::dimensions_from_type(&ty)))
}

fn check_operator(op: ContainerOp, ty: &Type) -> Converted<()> {
    if matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal)
        && !matches!(
            op,
            ContainerOp::ReduceSum | ContainerOp::ReduceProduct | ContainerOp::LegacyReduceProduct
        )
    {
        return Err(unsupported("bitwise array reduction of a real value"));
    }
    Ok(())
}

pub(super) fn bind(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Expr, VariableDimensions)>> {
    let Some(Call {
        call,
        base,
        projection,
        mut op,
    }) = parse(id, native)
    else {
        return Ok(None);
    };
    if timescales::analysis_options(tree).legacy_empty_reductions {
        op = match op {
            ContainerOp::ReduceProduct => ContainerOp::LegacyReduceProduct,
            ContainerOp::ReduceAnd => ContainerOp::LegacyReduceAnd,
            _ => op,
        };
    }
    let container = containers::native_type(base, native, tree, session, dims)?;
    let fixed = containers::fixed_receiver(base, tree)
        .and_then(|(name, prefix)| Some((name.clone(), prefix, dims.get(&name)?)))
        .filter(|(_, prefix, shape)| shape.unpacked.len() > prefix.len());
    if container.is_none() && fixed.is_none() {
        return Ok(None);
    }
    check_arguments(call, projection, native)?;
    if let Some(container) = &container
        && projection.is_none()
        && !container.layout.real
    {
        if expression_binding::type_holds_chandle(&container.element) {
            return Err(chandle_elements());
        }
        if let Some(record) = &container.record
            && !container.element_is_unpacked_struct(&session.types)
        {
            op = ContainerOp::WideReduction {
                operator: op.reduction().expect("a reduction method"),
                field: record.fields[0],
                legacy_empty_zero: matches!(
                    op,
                    ContainerOp::LegacyReduceProduct | ContainerOp::LegacyReduceAnd
                ),
            };
        } else if container.layout.handle.is_some() {
            return Err(unsupported("array reduction requires integral elements"));
        }
        return Ok(Some((
            containers::call(
                op,
                container.layout.clone(),
                vec![expression_binding::value(
                    base, native, tree, session, dims,
                )?],
            ),
            procedural::dimensions_from_type(&container.element),
        )));
    }
    if projection.is_some()
        || container.is_some()
        || fixed
            .as_ref()
            .is_some_and(|(_, prefix, shape)| !prefix.is_empty() || shape.real)
    {
        let (iterator, index_method) = iterator_names(call, native)?;
        let (iterator, index_method) = (iterator.as_str(), index_method.as_str());
        let (element, index_type) = if let Some(container) = &container {
            (container.element.clone(), container_index(container))
        } else {
            let (_, prefix, shape) = fixed.as_ref().unwrap();
            (
                fixed_element_type(shape, prefix.len() + 1)?,
                procedural::int_type(),
            )
        };
        let record = container.as_ref().filter(|c| c.record.is_some());
        let sink = dims
            .locator_locals
            .as_ref()
            .ok_or_else(|| unsupported("array reduction in this expression context"))?;
        let tokens = native.expression(id).tokens;
        let site = format!("{}.{}", tokens.start, tokens.end);
        let index_name = sink.declare(
            &format!("{site}.index"),
            index_method,
            index_type.clone(),
            tree,
            session,
            dims,
        );
        let item = sink.declare(
            &format!("{site}.item"),
            iterator,
            if record.is_some() {
                locators::record_handle_type()
            } else {
                element.clone()
            },
            tree,
            session,
            dims,
        );
        let mut scope = locators::Iterator::scope(
            dims,
            (iterator, index_method),
            &index_name,
            &element,
            &index_type,
            record.map(|c| (c.clone(), item.clone())),
        );
        if container
            .as_ref()
            .is_some_and(|c| c.layout.kind.wildcard_index())
        {
            locators::Iterator::hide_index(&mut scope);
        }
        let (mut projection, ty) = if let Some(predicate) = projection {
            let projection = expression_binding::value(predicate, native, tree, session, &scope)?;
            let id = expression_types::type_of(tree, session, predicate, native, &scope)?;
            let ty = numeric_type(session.types.data(id))?;
            (projection, ty)
        } else {
            (Expr::Ident(item.clone()), element.clone())
        };
        let real = matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal);
        check_operator(op, &ty)?;
        if !ty.unpacked_ranges.is_empty()
            || matches!(
                ty.kind(),
                TypeKind::String | TypeKind::Chandle | TypeKind::Object
            )
        {
            return Err(unsupported(
                "array reduction operator is undefined for the element type",
            ));
        }
        let width = casts::expr_type_from_type(&tree.functions, &ty, &dims.const_env)
            .ok_or_else(|| unsupported("array reduction result type"))?
            .width;
        let signed = ty.is_signed();
        let (source, array, position, captures) = if let Some(c) = &container {
            let receiver = expression_binding::value(base, native, tree, session, dims)?;
            let (source, array, captures) = container_source(c, receiver, &index_name, || {
                sink.declare(
                    &format!("{site}.array"),
                    "$celox_array",
                    locators::record_handle_type(),
                    tree,
                    session,
                    dims,
                )
            })?;
            (source, array, index_name.clone(), captures)
        } else {
            let (_, prefix, shape) = fixed.as_ref().unwrap();
            let range = &shape.unpacked[prefix.len()];
            let bound = |expr: &ConstExpr| {
                eval_ast_const_expr(&tree.functions, expr, &dims.const_env)
                    .ok_or_else(|| unsupported("array reduction bound"))
            };
            let (left, right) = (bound(&range.left)?, bound(&range.right)?);
            let source = system_functions::LocatorSource::Fixed { left, right };
            // The observable index is an int (7.12.4); the array subscript must
            // retain all bits of its declared bounds.
            let width = system_functions::LocatorSource::fixed_index_width(left, right);
            let position = if width > 32 {
                sink.declare(
                    &format!("{site}.position"),
                    "$celox_position",
                    procedural::vector_type(width, true),
                    tree,
                    session,
                    dims,
                )
            } else {
                index_name.clone()
            };
            let (array, captures) =
                locators::fixed_element(base, &position, &site, None, tree, session, dims)?;
            (source, array, position, captures)
        };
        procedural::rename_expr_idents(&mut projection, &mut |name| {
            if name == iterator {
                name.clone_from(&item);
            }
            None
        });
        let acc = sink.declare(
            &format!("{site}.result"),
            "$celox_sum",
            ty.clone(),
            tree,
            session,
            dims,
        );
        let mut args = vec![
            array,
            projection,
            Expr::Ident(item),
            Expr::Ident(position),
            Expr::Ident(index_name),
            Expr::Ident(acc),
        ];
        args.extend(captures);
        return Ok(Some((
            unpacked_structs::real_from_bits(
                real.then_some(ty.kind()),
                classes::object_call(
                    ObjectOp::ProjectedReduction {
                        source,
                        op,
                        width,
                        signed,
                    },
                    args,
                ),
            ),
            procedural::dimensions_from_type(&ty),
        )));
    }
    let (receiver, _, shape) = fixed.expect("fixed integral reduction");
    fixed_integral(receiver, shape, op, tree, session, dims)
}

/// A heap array is traversed by the keys present in the container, except
/// for a fixed-size class property which must also visit unwritten elements.
fn container_source(
    c: &ContainerType,
    receiver: Expr,
    index: &str,
    save: impl FnOnce() -> String,
) -> Converted<(system_functions::LocatorSource, Expr, Vec<Expr>)> {
    use system_functions::LocatorSource;
    let Some((left, right)) = c.fixed else {
        return Ok((
            LocatorSource::Container(c.layout.clone()),
            receiver,
            Vec::new(),
        ));
    };
    let saved = Expr::Ident(save());
    let position = containers::fixed_position(c, Expr::Ident(index.to_owned()))?;
    let get = containers::call(
        ContainerOp::Get,
        c.layout.clone(),
        vec![saved.clone(), position],
    );
    Ok((
        LocatorSource::Fixed { left, right },
        c.layout.decode_element(get, containers::scalar_call),
        vec![saved, receiver],
    ))
}

pub(super) struct SetArray {
    pub container: Arc<ContainerType>,
    pub receiver: Expr,
    pub to_string: bool,
}

/// The left operand after comparison sizing. A case statement saves
/// this value once, even when several arms test different containers.
#[derive(Clone)]
pub(super) struct SetOperand {
    pub value: Expr,
    pub ty: Type,
    mixed_numeric: bool,
}

impl SetOperand {
    fn real(&self) -> bool {
        matches!(self.ty.kind(), TypeKind::Real | TypeKind::Shortreal)
    }

    // A comparison involving a real uses ordinary equality. Integral
    // pairs use the wildcard semantics of inside (11.4.13).
    fn compare_value(&self, value: Expr, floating: bool) -> Expr {
        if self.real() || floating {
            Expr::Binary {
                left: Box::new(self.value.clone()),
                op: BinaryOp::Eq,
                right: Box::new(value),
            }
        } else {
            Expr::Inside {
                expr: Box::new(self.value.clone()),
                items: vec![InsideItem::Value(value)],
            }
        }
    }

    pub(super) fn compare_item(&self, item: InsideItem, dims: &PackedDimensions) -> Expr {
        match item {
            InsideItem::Value(value) => {
                let floating = self.mixed_numeric
                    && !self.real()
                    && expression_binding::real_value(&value, dims);
                self.compare_value(value, floating)
            }
            range @ InsideItem::Range { .. } => Expr::Inside {
                expr: Box::new(self.value.clone()),
                items: vec![range],
            },
        }
    }
}

pub(super) fn set_operand(
    left: ExprId,
    mut operand: Expr,
    strings: bool,
    context: Option<ExprType>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<SetOperand> {
    let native = tree.declarations();
    let ty = if strings {
        type_binding::builtin_type("string", None).unwrap()
    } else if let Some(ExprType { width, signed }) = context {
        // Apply the comparison context before evaluating arithmetic (11.8.2).
        // The single capture then feeds both the scalar and array comparisons.
        operand = Expr::Resize {
            expr: Box::new(operand),
            width,
            signed,
        };
        procedural::vector_type(width, signed)
    } else if let Expr::Literal(value) = &operand
        && let Some(literal) = typecheck::parse_integral_literal(value)
    {
        // An unbased fill has already taken its width from the set.
        procedural::vector_type(literal.width, literal.signed)
    } else {
        let ty = expression_types::type_of(tree, session, left, native, dims)?;
        numeric_type(session.types.data(ty))?
    };
    Ok(SetOperand {
        value: operand,
        ty,
        mixed_numeric: context.is_none() && !strings,
    })
}

/// An unpacked array in an `inside` set contributes its elements (11.4.13).
/// OR the four-state comparisons, so an empty array gives 0, an indeterminate
/// comparison gives X, and a definite match dominates all other results.
pub(super) fn membership(
    site: ExprId,
    mut subject: SetOperand,
    items: Vec<InsideItem>,
    arrays: Vec<SetArray>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let native = tree.declarations();
    let sink = dims
        .locator_locals
        .as_ref()
        .ok_or_else(|| unsupported("array membership in this expression context"))?;
    let tokens = native.expression(site).tokens;
    let site = format!("{}.{}.inside", tokens.start, tokens.end);
    let saved = Expr::Ident(sink.declare(
        &site,
        "$celox_operand",
        subject.ty.clone(),
        tree,
        session,
        dims,
    ));
    let operand = std::mem::replace(&mut subject.value, saved.clone());
    let reduce = |source, array, projection, item, index: String, acc, captures: Vec<Expr>| {
        let mut args = vec![
            array,
            projection,
            item,
            Expr::Ident(index.clone()),
            Expr::Ident(index),
            Expr::Ident(acc),
        ];
        args.extend(captures);
        classes::object_call(
            ObjectOp::ProjectedReduction {
                source,
                op: ContainerOp::ReduceOr,
                width: 1,
                signed: false,
            },
            args,
        )
    };
    // With one array the operand is captured directly by that reduction,
    // including when the array is empty. In a mixed set the capture must
    // enclose every comparison, so project over the single operand itself.
    let single = items.is_empty() && arrays.len() == 1;
    let mut terms = Vec::new();
    if subject.mixed_numeric {
        terms.extend(
            items
                .into_iter()
                .map(|item| subject.compare_item(item, dims)),
        );
    } else if !items.is_empty() {
        terms.push(Expr::Inside {
            expr: Box::new(saved.clone()),
            items,
        });
    }
    for (
        i,
        SetArray {
            container: c,
            receiver,
            to_string,
        },
    ) in arrays.into_iter().enumerate()
    {
        if c.layout.fixed_elements.is_some()
            || c.element.container().is_some()
            || c.element_is_unpacked_struct(&session.types)
            || matches!(
                c.element.kind(),
                TypeKind::Chandle | TypeKind::Object | TypeKind::Event | TypeKind::Process
            )
        {
            return Err(unsupported("an unpacked array in the set of inside"));
        }
        let site = format!("{site}.{i}");
        let mut declare = |name, ty| sink.declare(&site, name, ty, tree, session, dims);
        let index = declare("$celox_index", container_index(&c));
        let item = Expr::Ident(declare(
            "$celox_item",
            if c.record.is_some() {
                locators::record_handle_type()
            } else {
                c.element.clone()
            },
        ));
        let acc = declare("$celox_match", Type::new(TypeKind::Logic));
        let (source, array, mut captures) = container_source(&c, receiver, &index, || {
            declare("$celox_array", locators::record_handle_type())
        })?;
        let mut element = if c.record.is_some() {
            containers::element_read(&c, &session.types, item.clone())
        } else {
            item.clone()
        };
        if to_string {
            element = expression_binding::string_call(StringOp::FromBits, vec![element]);
        }
        let comparison = subject.compare_value(element, c.layout.real);
        if single {
            captures.extend([saved, operand]);
            return Ok(reduce(
                source, array, comparison, item, index, acc, captures,
            ));
        }
        terms.push(reduce(
            source, array, comparison, item, index, acc, captures,
        ));
    }
    let index = sink.declare(
        &site,
        "$celox_index",
        procedural::int_type(),
        tree,
        session,
        dims,
    );
    let acc = sink.declare(
        &site,
        "$celox_match",
        Type::new(TypeKind::Logic),
        tree,
        session,
        dims,
    );
    Ok(reduce(
        system_functions::LocatorSource::Fixed { left: 0, right: 0 },
        operand,
        balanced_fold(BinaryOp::LogicOr, terms),
        saved,
        index,
        acc,
        Vec::new(),
    ))
}

fn fixed_integral(
    receiver: String,
    shape: &VariableDimensions,
    op: ContainerOp,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<(Expr, VariableDimensions)>> {
    if shape.is_unpacked_union() {
        return Err(unsupported("array reduction of unpacked union elements"));
    }
    if expression_binding::holds_chandle(shape) {
        return Err(chandle_elements());
    }
    if shape.unpacked.len() != 1
        || shape.string
        || expression_binding::objects::shape_class(shape, tree, session, dims).is_some()
    {
        return Err(unsupported(
            "array reduction operator is undefined for the element type",
        ));
    }
    let width = shape
        .packed
        .iter()
        .try_fold(1usize, |width, dim| {
            width.checked_mul(
                usize::try_from(eval_ast_const_expr(
                    &tree.functions,
                    &dim.width,
                    &dims.const_env,
                )?)
                .ok()?,
            )
        })
        .ok_or_else(|| unsupported("array reduction element width"))?;
    let count = usize::try_from(
        eval_ast_const_expr(&tree.functions, &shape.unpacked[0].width, &dims.const_env)
            .ok_or_else(|| unsupported("array reduction length"))?,
    )
    .map_err(|_| unsupported("array reduction length"))?;
    let elements = (0..count).map(|index| Expr::Select {
        expr: Box::new(Expr::Ident(receiver.clone())),
        msb: ConstExpr::Literal(((index + 1) * width - 1).to_string()),
        lsb: ConstExpr::Literal((index * width).to_string()),
        signed: shape.signed,
    });
    let result = integral_fold(op, width, elements);
    // A method result is self-determined: assignment context must not widen
    // intermediate additions or products past the element type.
    let mut result_shape = shape.clone();
    result_shape.unpacked.clear();
    Ok(Some((
        Expr::Resize {
            expr: Box::new(result),
            width,
            signed: shape.signed,
        },
        result_shape,
    )))
}

fn integral_fold(op: ContainerOp, width: usize, elements: impl Iterator<Item = Expr>) -> Expr {
    let identity = match op {
        ContainerOp::ReduceProduct | ContainerOp::LegacyReduceProduct => format!("{width}'d1"),
        ContainerOp::ReduceAnd | ContainerOp::LegacyReduceAnd => {
            format!("{width}'b{}", "1".repeat(width))
        }
        _ => format!("{width}'d0"),
    };
    let level = std::iter::once(Expr::Literal(identity))
        .chain(elements)
        .collect::<Vec<_>>();
    balanced_fold(op.reduction().expect("reduction method"), level)
}

pub(super) fn balanced_fold(op: BinaryOp, mut level: Vec<Expr>) -> Expr {
    // Keep expression depth logarithmic in the number of terms.
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut values = level.into_iter();
        while let Some(left) = values.next() {
            next.push(if let Some(right) = values.next() {
                Expr::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                }
            } else {
                left
            });
        }
        level = next;
    }
    level.pop().expect("at least one term")
}
