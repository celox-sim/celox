//! Function declaration validation and function-body expression construction.

use super::*;

mod symbolic;

pub(super) fn functions_from_scope(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    dimensions: &PackedDimensions,
) -> Converted<HashMap<String, Function>> {
    let aliases = type_aliases_from_scope_with_env(tree, session, env)?;
    let items = generate::items(tree, session, env, &aliases)?;
    native_functions(
        &items,
        tree,
        session,
        dimensions,
        lifetimes::automatic_by_default(tree),
    )
}

pub(super) fn native_functions(
    items: &[generate::Item],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    automatic: bool,
) -> Converted<HashMap<String, Function>> {
    let mut owners = Vec::new();
    let mut names = HashMap::default();
    let mut directions = HashMap::default();
    for item in items {
        for id in subroutine_owners::item(item.id, tree)? {
            let native = tree.declarations().subroutine(id);
            let mut arguments = Vec::new();
            let mut modes = Vec::new();
            let mut previous = crate::procedural::ParamDirection::Input;
            for port in native
                .ports
                .iter()
                .flatten()
                .chain(native.port_declarations.iter().flat_map(|decl| &decl.ports))
            {
                if let Some(direction) = port.direction {
                    previous =
                        crate::procedural::ParamDirection::declared(direction, port.constant);
                }
                if let Some(name) = &port.name {
                    arguments.push(instances::normalize_identifier(&name.spelling));
                    modes.push(previous);
                }
            }
            let name = item.name(&instances::normalize_identifier(&native.name.spelling));
            names.insert(name.clone(), arguments);
            directions.insert(name, modes);
            owners.push((item, id));
        }
    }
    let names = Arc::new(names);
    let mut functions = HashMap::default();
    for (item, id) in owners {
        let aliases = item.shared_type_aliases(&dimensions.type_aliases);
        let tree = &item.scoped(tree);
        let tree = &item.enter(tree);
        let mut signature_context = item.dimensions(dimensions);
        signature_context.const_env = item.env.clone();
        signature_context.type_aliases = aliases.clone();
        let mut function = native_signature(
            tree.declarations().subroutine(id),
            tree,
            session,
            &signature_context,
        )?;
        let mut locals = Vec::new();
        let mut counter = 0;
        let mut state = procedural::BodyState {
            locals: &mut locals,
            counter: &mut counter,
            subroutine_params: &names,
            subroutine_directions: &directions,
            automatic,
            statics: Vec::new(),
            const_locals: Vec::new(),
            explicit_statics: HashSet::default(),
            subroutine_statics: HashMap::default(),
            static_initializers: Vec::new(),
            constant_evaluation: false,
            assertion_callees: Vec::new(),
            disables: Default::default(),
        };
        let mut dims = item.dimensions(dimensions);
        dims.subroutine_param_names = names.clone();
        match procedural::lower_subroutine(
            id,
            tree,
            session,
            &item.env,
            &aliases,
            &dims,
            &item.literals,
            &mut state,
            item,
            None,
            None,
            None,
        ) {
            Ok(subroutine) => {
                let has_real = subroutine.return_type.as_ref().is_some_and(|ty| {
                    matches!(
                        ty.kind(),
                        crate::ir::TypeKind::Real | crate::ir::TypeKind::Shortreal
                    )
                }) || subroutine.params.iter().any(|param| {
                    matches!(
                        param.r#type.kind(),
                        crate::ir::TypeKind::Real | crate::ir::TypeKind::Shortreal
                    )
                });
                let body = if has_real {
                    None
                } else {
                    symbolic::body(&subroutine, &locals)
                };
                if let Some((value, outputs)) = body {
                    function.body = Some(value);
                    function.outputs = outputs;
                }
                function.name = subroutine.name;
            }
            Err(error) if matches!(error.source_error(), AnalyzerError::Parse(_)) => {
                return Err(error);
            }
            // Signature-only functions are the existing representation for
            // bodies that cannot be inlined; execution still validates/lowers
            // their native subroutine body through the ordinary path.
            Err(_) => function.name = item.name(&function.name),
        }
        let name = function.name.clone();
        if functions.insert(name.clone(), function).is_some() {
            return Err(unsupported(format!(
                "duplicate function declaration `{name}`"
            )));
        }
    }
    Ok(functions)
}

/// The statements of a function body.
fn coerce_function_local_assignment(expr: Expr, r#type: FunctionLocalType) -> Expr {
    let expr = Expr::Resize {
        expr: Box::new(expr),
        width: r#type.width,
        signed: r#type.signed,
    };
    if r#type.is_2state {
        Expr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(expr),
        }
    } else {
        expr
    }
}

pub(super) fn procedural_truth_condition(condition: Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::RedOr,
        expr: Box::new(Expr::Unary {
            op: UnaryOp::ToTwoState,
            expr: Box::new(condition),
        }),
    }
}

pub(super) fn case_item_condition(case_expr: Expr, item_expr: Expr, wildcard: bool) -> Expr {
    Expr::Binary {
        left: Box::new(case_expr),
        op: if wildcard {
            BinaryOp::EqWildcard
        } else {
            BinaryOp::EqCase
        },
        right: Box::new(item_expr),
    }
}

fn native_signature(
    native: &celox_sv_syntax::Subroutine,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    context: &PackedDimensions,
) -> Converted<Function> {
    let mut params = Vec::new();
    let mut previous: Option<Type> = None;
    let mut direction = ParamDirection::Input;
    for port in native.ports.iter().flatten().chain(
        native
            .port_declarations
            .iter()
            .flat_map(|group| &group.ports),
    ) {
        if let Some(value) = port.direction {
            direction = ParamDirection::declared(value, port.constant);
        }
        let Some(name) = &port.name else { continue };
        let data = tree.declarations().data_type(port.data_type);
        let omitted = matches!(data.kind, celox_sv_syntax::DataTypeKind::Implicit)
            && data.signed.is_none()
            && data.packed_dimensions.is_empty();
        let ty =
            if let Some((_, element)) = dpi::OpenArray::forwarded(port, tree, session, context)? {
                Some(element)
            } else if port.direction.is_none() && omitted {
                previous
                    .clone()
                    .or(type_binding::bind(port.data_type, tree, session, context)?)
            } else {
                type_binding::bind(port.data_type, tree, session, context)?
            };
        previous = ty.clone();
        let expr_type = ty
            .as_ref()
            .and_then(|ty| expr_type_from_type(&tree.functions, ty, &context.const_env));
        params.push(FunctionParam {
            name: instances::normalize_identifier(&name.spelling),
            has_default: port.default.is_some(),
            direction,
            width: expr_type.map(|ty| ty.width),
            signed: expr_type.is_some_and(|ty| ty.signed),
            is_2state: ty
                .as_ref()
                .is_some_and(|ty| matches!(ty.kind(), TypeKind::Bit | TypeKind::Chandle)),
            packed_dimensions: ty
                .as_ref()
                .map(|ty| dimensions::function_packed_dimension_widths(ty.packed_ranges()))
                .unwrap_or_default(),
            signed_element_depth: ty.as_ref().and_then(|ty| ty.signed_element_depth),
        });
    }
    let ty = match native.return_type {
        Some(id) => type_binding::bind(id, tree, session, context)?,
        None => None,
    };
    let ty = ty
        .map(|ty| unpacked_structs::record_array_storage(ty, tree, &session.types, context))
        .transpose()?;
    let result = ty
        .as_ref()
        .and_then(|ty| expr_type_from_type(&tree.functions, ty, &context.const_env));
    let first = match ty.as_ref().and_then(|ty| ty.packed_ranges().first()) {
        Some(range) => (|| {
            let left = eval_ast_const_expr(&tree.functions, &range.left, &context.const_env)?;
            let right = eval_ast_const_expr(&tree.functions, &range.right, &context.const_env)?;
            usize::try_from(left.abs_diff(right).checked_add(1)?).ok()
        })(),
        None => result.map(|ty| ty.width),
    };
    Ok(Function {
        declared_result: ty
            .as_ref()
            .map(|ty| function_returns::declared_result(ty, tree, &context.const_env)),
        return_semantic_type: ty.as_ref().and_then(|ty| {
            semantic_types::of_type(&mut session.types, &tree.functions, ty, &context.const_env)
        }),
        return_real: ty
            .as_ref()
            .is_some_and(|ty| matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal)),
        return_string: ty
            .as_ref()
            .is_some_and(|ty| ty.kind() == TypeKind::String && ty.unpacked_ranges().is_empty()),
        return_handle: ty.as_ref().is_some_and(|ty| ty.kind() == TypeKind::Object),
        return_chandle: ty
            .as_ref()
            .is_some_and(|ty| ty.is_chandle() && ty.unpacked_ranges.is_empty()),
        name: instances::normalize_identifier(&native.name.spelling),
        params,
        body: None,
        outputs: Vec::new(),
        return_width: result.map(|ty| ty.width),
        return_first_packed_dimension_width: first,
        return_dimensions: ty.as_ref().map(|ty| {
            ty.unpacked_ranges().len()
                // A chandle has no packed dimensions (IEEE 1800-2023 6.14).
                + if ty.is_chandle() || matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal) {
                    0
                } else {
                    ty.packed_ranges().len()
                }
        }),
        return_signed: result.is_some_and(|ty| ty.signed),
        return_is_2state: ty
            .as_ref()
            .is_some_and(|ty| matches!(ty.kind(), TypeKind::Bit | TypeKind::Chandle)),
        return_container: ty.as_ref().and_then(|ty| ty.container().cloned()),
        return_type: ty
            .filter(|ty| {
                !ty.members.is_empty()
                    || !ty.unpacked_ranges.is_empty()
                    || ty.packed_ranges.len() > 1
                    || ty.is_unpacked_struct_in(&session.types)
            })
            .and_then(|ty| {
                ty.pattern_target(&const_functions::Environment {
                    constants: &*context.const_env,
                    functions: &tree.functions,
                })
            }),
    })
}
