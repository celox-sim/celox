//! Assignment-pattern bindings retain structure, not generated source. Names,
//! keys and repetition counts bind in the caller; element sizing happens in
//! the receiving declaration's assignment context (IEEE 1800-2023 10.9).
use super::*;
mod binding;
mod ports;
pub(super) use binding::{Kind as NativeKind, prepare_native};
pub(in crate::ast) use ports::{ValueType, from_port, native_value_type};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoundPattern {
    // Most ports and parameters have no pattern. Keep their optional
    // binding to a single pointer and share the caller's expressions
    // across instances until a specialization needs to rewrite them.
    items: Arc<Items>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Items {
    Value(Expr),
    ArrayValue {
        value: Expr,
        ty: typecheck::UnpackedArrayType,
        /// The semantic type of the argument, where the caller binds it.
        semantic: semantic_types::Binding,
    },
    List(Vec<Value>),
    Repeat(usize, Vec<Value>),
    Keyed(Vec<(Key, Value)>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Index(i128),
    Member(String),
    Name {
        name: String,
        index: Option<i128>,
    },
    /// A type key (10.9), as the native expression that names the type.
    Type(celox_sv_syntax::ExprId),
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Value {
    Expression {
        expr: Expr,
        signed: Option<bool>,
        // A deferred return type can itself hold an entire call.
        value_type: Box<ports::ValueType>,
    },
    Pattern(BoundPattern),
}

impl Value {
    fn canonical(&self, table: &mut semantic_types::TyTable) -> String {
        match self {
            Self::Expression {
                expr,
                signed,
                value_type,
            } => format!(
                "{}{}{}",
                canonical_text::expr(expr),
                match signed {
                    Some(true) => "s",
                    Some(false) => "u",
                    None => "",
                },
                value_type.canonical(table)
            ),
            Self::Pattern(pattern) => pattern.canonical(table),
        }
    }
}

pub(super) fn from_param(
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<BoundPattern> {
    match binding::value(root, tree, session, dims)? {
        Value::Pattern(pattern) => Ok(pattern),
        Value::Expression { expr, .. } => Ok(BoundPattern {
            items: Arc::new(Items::Value(expr)),
        }),
    }
}

pub(super) fn from_array_parameter(
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    shape: &VariableDimensions,
) -> Converted<BoundPattern> {
    let ty = array_compatibility::unpacked_array_type(&tree.functions, &session.types, shape, dims)
        .ok_or_else(|| unsupported("array parameter argument type"))?;
    let mut semantic = semantic_types::Binding::default();
    if let Some(id) = shape.type_id(&mut session.types, &tree.functions, &dims.const_env) {
        semantic.set(&session.types, id);
    }
    let value = substitute_expr_idents(
        expression_binding::bind(root, tree, session, dims)?,
        &dims.array_parameter_values,
    );
    let value = frozen(tree, session, value, dims)?;
    Ok(BoundPattern {
        items: Arc::new(Items::ArrayValue {
            value,
            ty,
            semantic,
        }),
    })
}

fn frozen(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    expr: Expr,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let functions = &tree.functions;
    let mut freeze = |expr| frozen(tree, session, expr, dims).map(Box::new);
    Ok(match expr {
        Expr::Literal(_) => expr,
        Expr::Unary { op, expr } => Expr::Unary {
            op,
            expr: freeze(*expr)?,
        },
        Expr::Binary { left, op, right } => Expr::Binary {
            left: freeze(*left)?,
            op,
            right: freeze(*right)?,
        },
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => Expr::Mux {
            condition: freeze(*condition)?,
            then_expr: freeze(*then_expr)?,
            else_expr: freeze(*else_expr)?,
        },
        // The actuals are in the order of the formals; the order in which
        // the call names them does not change the value of a constant one.
        Expr::Call {
            callee: Callee::Subroutine(name),
            args,
            arg_order: _,
        } => {
            let args = args
                .into_iter()
                .map(|arg| {
                    let expr = frozen(
                        tree,
                        session,
                        arg.ok_or_else(|| {
                            unsupported("default constant function argument in pattern")
                        })?,
                        dims,
                    )?;
                    expr_to_const(session, expr)
                        .ok_or_else(|| unsupported("constant pattern function argument"))
                })
                .collect::<Converted<Vec<crate::ir::ConstExpr>>>()?;
            // The function may read an unpacked array parameter of the
            // scope, a variable there whose value is a constant.
            let arrays = dims
                .array_parameter_values
                .iter()
                .filter_map(|(array, value)| {
                    let Expr::Literal(text) = fold_const_integral_expr_preserving_mask(
                        tree,
                        session,
                        value.clone(),
                        &dims.const_env,
                    ) else {
                        return None;
                    };
                    Some((array.clone(), typecheck::parse_integral_literal(&text)?))
                })
                .collect::<HashMap<_, _>>();
            let literal = const_functions::eval_call_literal_with_arrays(
                functions,
                &name,
                &args,
                &dims.const_env,
                &arrays,
            )
            .ok_or_else(|| unsupported("constant parameter pattern function"))?;
            Expr::Literal(typecheck::format_integral_literal_binary(&literal))
        }
        value => {
            let value = substitute_expr_idents(value, &dims.array_parameter_values);
            let values = dims
                .parameter_values
                .iter()
                .map(|(n, v)| (n.clone(), v.clone()))
                .collect();
            let value = substitute_expr_constants_with_parameter_literals(
                tree,
                session,
                value,
                &dims.const_env,
                &values,
            );
            let folded =
                fold_const_integral_expr_preserving_mask(tree, session, value, &dims.const_env);
            if !matches!(folded, Expr::Literal(_)) {
                return Err(unsupported("nonconstant parameter pattern element"));
            }
            folded
        }
    })
}

impl Value {
    pub(super) fn list(values: Vec<Self>) -> Self {
        Self::Pattern(BoundPattern {
            items: Arc::new(Items::List(values)),
        })
    }
    fn lower(
        &self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        shape: &VariableDimensions,
        dims: &PackedDimensions,
        default: bool,
    ) -> Converted<Expr> {
        if let Self::Pattern(pattern) = self {
            return pattern.lower(tree, session, shape, dims);
        }
        let (value, signed, value_type) = match self {
            Self::Expression {
                expr,
                signed,
                value_type,
            } => (
                expr,
                signed.ok_or_else(|| unsupported("assignment pattern operand signedness"))?,
                value_type.known(),
            ),
            Self::Pattern(_) => unreachable!(),
        };
        patterns::assignment_value(
            tree, session, value, signed, value_type, shape, dims, default,
        )
    }
}

impl BoundPattern {
    /// The pattern as the name of the analysis of a design element writes a
    /// parameter value: its values and keys, and the types it binds by their
    /// semantic types (see [`semantic_types::TyTable::canonical_text`]), the same
    /// in every run. A type key is written by its native expression, by its
    /// position in the parsed source, which is the same in every run.
    pub(super) fn canonical(&self, table: &mut semantic_types::TyTable) -> String {
        let items = match self.items.as_ref() {
            Items::Value(value) => return canonical_text::expr(value),
            Items::ArrayValue {
                value,
                ty,
                semantic,
            } => {
                let element = match semantic.get(table) {
                    Some(id) => table.canonical_text(id),
                    None => format!(
                        "{}{}{}{:?}{}",
                        ty.element_width,
                        if ty.signed { "s" } else { "" },
                        if ty.four_state { "l" } else { "b" },
                        ty.dims,
                        ty.element.as_deref().unwrap_or_default()
                    ),
                };
                return format!("{}:{element}", canonical_text::expr(value));
            }
            Items::List(values) => values
                .iter()
                .map(|value| value.canonical(table))
                .collect::<Vec<_>>(),
            Items::Repeat(count, values) => {
                let values = values
                    .iter()
                    .map(|value| value.canonical(table))
                    .collect::<Vec<_>>();
                return format!("'{{{count}{{{}}}}}", values.join(","));
            }
            Items::Keyed(items) => items
                .iter()
                .map(|(key, value)| {
                    let key = match key {
                        Key::Index(index) => index.to_string(),
                        Key::Member(name) => name.clone(),
                        Key::Name { name, index: None } => name.clone(),
                        Key::Name {
                            name,
                            index: Some(index),
                        } => format!("{name}[{index}]"),
                        Key::Type(id) => format!("type#{id:?}"),
                        Key::Default => "default".to_owned(),
                    };
                    format!("{key}:{}", value.canonical(table))
                })
                .collect(),
        };
        format!("'{{{}}}", items.join(","))
    }

    pub(super) fn lower(
        &self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        shape: &VariableDimensions,
        dims: &PackedDimensions,
    ) -> Converted<Expr> {
        let functions = &tree.functions;
        if let Items::ArrayValue {
            value,
            ty,
            semantic,
        } = self.items.as_ref()
        {
            let target =
                array_compatibility::unpacked_array_type(functions, &session.types, shape, dims)
                    .ok_or_else(|| unsupported("unpacked array parameter supplied to a scalar"))?;
            // The argument is assigned to the parameter (IEEE 1800-2023 7.6,
            // 23.10): their types, the argument's as the caller bound it,
            // decide, as the type system tells.
            let target_type = shape.type_id(&mut session.types, functions, &dims.const_env);
            let compatible = match (semantic.get(&session.types), target_type) {
                (Some(actual), Some(target)) => {
                    array_compatibility::incompatible_types(&session.types, actual, target)
                        .is_none()
                }
                _ => ty.is_assignment_compatible_with(&target),
            };
            if !compatible {
                return Err(AnalyzerError::IncompatibleUnpackedArray {
                    context: "module parameter override".into(),
                    actual: ty.to_string(),
                    target: target.to_string(),
                });
            }
            return Ok(value.clone());
        }
        if let Items::Value(value) = self.items.as_ref() {
            return Ok(value.clone());
        }
        let eval = |expr| {
            eval_ast_const_expr(functions, expr, &dims.const_env)
                .ok_or_else(|| unsupported("assignment pattern target bounds"))
        };
        let unpacked = !shape.unpacked.is_empty();
        let mut shapes = Vec::new();
        let keys;
        if let Some((dim, rest)) = shape.unpacked.split_first() {
            let left = eval(&dim.left)?;
            let right = eval(&dim.right)?;
            let count = usize::try_from(left.abs_diff(right) + 1)
                .map_err(|_| unsupported("assignment pattern target size"))?;
            let mut element = shape.derived(VariableShape {
                declared: type_names::Declared::default(),
                real: false,
                shortreal: false,
                string: false,
                unpacked: rest.to_vec(),
                ..shape.clone_shape()
            });
            // An element has the element type of the array (7.4), which
            // tells a virtual interface apart by its semantic type.
            if let Some(id) = shape.bound_element(&session.types) {
                element.bind_to(&session.types, id);
            }
            shapes = vec![element; count];
            keys = (0..count)
                .map(|i| {
                    Key::Index(if left <= right {
                        left + i as i128
                    } else {
                        left - i as i128
                    })
                })
                .collect::<Vec<_>>();
        } else if let Some((dim, rest)) = shape.packed.split_first()
            && !rest.is_empty()
        {
            let left = eval(&dim.left)?;
            let right = eval(&dim.right)?;
            let count = usize::try_from(left.abs_diff(right) + 1)
                .map_err(|_| unsupported("assignment pattern target size"))?;
            shapes = vec![
                shape.derived(VariableShape {
                    declared: type_names::Declared::default(),
                    real: false,
                    shortreal: false,
                    string: false,
                    packed: rest.to_vec(),
                    signed: shape.signed_element_depth == Some(1),
                    signed_element_depth: shape
                        .signed_element_depth
                        .and_then(|n| n.checked_sub(1))
                        .filter(|n| *n > 0),
                    ..shape.clone_shape()
                });
                count
            ];
            keys = (0..count)
                .map(|i| {
                    Key::Index(if left <= right {
                        left + i as i128
                    } else {
                        left - i as i128
                    })
                })
                .collect();
        } else if let Some(aggregate) = shape.unpacked_struct_in(&session.types) {
            keys = aggregate
                .members()
                .iter()
                .map(|member| Key::Member(member.name.clone()))
                .collect();
            shapes.extend(
                aggregate
                    .members()
                    .iter()
                    .map(|member| shape.member_shape(&session.types, &member.name, &member.r#type)),
            );
        } else if !shape.members.is_empty() {
            if shape.members[0].in_union() {
                return Err(AnalyzerError::UnionAssignmentPattern);
            }
            keys = shape
                .members
                .iter()
                .map(|m| Key::Member(m.name().into()))
                .collect();
            shapes.extend(
                shape
                    .members
                    .iter()
                    .map(|m| shape.member_shape(&session.types, m.name(), m.r#type())),
            );
        } else {
            let _ = patterns::vector_pattern_width(&tree.functions, shape, dims)?;
            let dim = shape
                .packed
                .first()
                .ok_or_else(|| unsupported("assignment pattern target bounds"))?;
            let left = eval(&dim.left)?;
            let right = eval(&dim.right)?;
            let count = usize::try_from(left.abs_diff(right) + 1)
                .map_err(|_| unsupported("assignment pattern target size"))?;
            shapes = vec![
                VariableDimensions::new(VariableShape {
                    declared: type_names::Declared::default(),
                    real: false,
                    shortreal: false,
                    string: false,
                    packed: Vec::new(),
                    signed: false,
                    signed_element_depth: None,
                    ..shape.clone_shape()
                });
                count
            ];
            keys = (0..count)
                .map(|i| {
                    Key::Index(if left <= right {
                        left + i as i128
                    } else {
                        left - i as i128
                    })
                })
                .collect();
        }
        let selected = match self.items.as_ref() {
            Items::Value(value) | Items::ArrayValue { value, .. } => return Ok(value.clone()),
            Items::Repeat(count, values) => {
                if count.checked_mul(values.len()) != Some(shapes.len()) {
                    return Err(unsupported(
                        "assignment pattern repetition size does not match target",
                    ));
                }
                (0..*count)
                    .flat_map(|_| values.iter().map(|v| (v, false)))
                    .collect()
            }
            Items::List(values) => {
                if values.len() != shapes.len() {
                    return Err(unsupported(format!(
                        "assignment pattern with {} items for {} elements",
                        values.len(),
                        shapes.len()
                    )));
                }
                values.iter().map(|v| (v, false)).collect::<Vec<_>>()
            }
            Items::Keyed(items) => {
                // Type keys apply to array and structure elements, not to
                // the bits of a packed integer (10.9.1-2).
                if shape.unpacked.is_empty()
                    && !unpacked_structs::holds_struct(shape, tree, session, dims)
                    && shape.members.is_empty()
                    && shape.packed.len() <= 1
                    && items.iter().any(|(key, _)| matches!(key, Key::Type(_)))
                {
                    return Err(unsupported("type key in an integer assignment pattern"));
                }
                let structure = shape.unpacked.is_empty()
                    && shape.packed.len() <= 1
                    && (!shape.members.is_empty() || shape.is_unpacked_struct_in(&session.types));
                let items = items
                    .iter()
                    .map(|(key, value)| {
                        let key = match key {
                            Key::Name { name, .. } if structure => Key::Member(name.clone()),
                            Key::Name { index, .. } => Key::Index(index.ok_or_else(|| {
                                unsupported("nonconstant assignment pattern index")
                            })?),
                            key => key.clone(),
                        };
                        Ok((key, value))
                    })
                    .collect::<Converted<Vec<_>>>()?;
                let mut seen = HashSet::default();
                for (key, _) in &items {
                    // A type key may repeat; its last value is used
                    // (10.9.2).
                    if !matches!(key, Key::Type(_)) && !seen.insert(key) {
                        return Err(unsupported("duplicate assignment pattern key"));
                    }
                    if *key != Key::Default && !matches!(key, Key::Type(_)) && !keys.contains(key) {
                        return Err(unsupported("assignment pattern key outside target"));
                    }
                }
                // The type of each type key, resolved once (10.9).
                let mut typed = Vec::new();
                for (key, value) in &items {
                    if let Key::Type(id) = key {
                        let ty = expression_types::cast_type(
                            tree,
                            session,
                            *id,
                            tree.declarations(),
                            dims,
                        )
                        .ok_or_else(|| unsupported("assignment pattern type key"))?;
                        typed.push((ty, *value));
                    }
                }
                // An explicit key sets its element; a type key sets each
                // element of a matching type that no explicit key set,
                // the last of a type winning; the default sets the rest
                // (10.9.1-2).
                let mut selected = Vec::new();
                for (key, element) in keys.iter().zip(&shapes) {
                    let value = items
                        .iter()
                        .rev()
                        .find(|(k, _)| k == key)
                        .map(|(_, v)| (*v, false))
                        .or_else(|| {
                            let element_type =
                                element.type_id(&mut session.types, functions, &dims.const_env)?;
                            typed
                                .iter()
                                .rev()
                                .find(|(ty, _)| session.types.matches(element_type, *ty))
                                .map(|(_, v)| (*v, false))
                        })
                        .or_else(|| {
                            items
                                .iter()
                                .rev()
                                .find(|(k, _)| *k == Key::Default)
                                .map(|(_, v)| (*v, true))
                        })
                        .ok_or_else(|| unsupported("assignment pattern missing element"))?;
                    selected.push(value);
                }
                selected
            }
        };
        let mut parts = selected
            .into_iter()
            .zip(shapes)
            .map(|((v, default), shape)| v.lower(tree, session, &shape, dims, default))
            .collect::<Converted<Vec<_>>>()?;
        if unpacked {
            parts.reverse();
        }
        Ok(
            if parts.len() == 1 && !shape.is_unpacked_struct_in(&session.types) {
                parts.remove(0)
            } else {
                Expr::Concat(parts)
            },
        )
    }
}
