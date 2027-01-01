//! Assignment-pattern structure and values bind native item IDs directly.
use super::*;
use celox_sv_syntax::{ExprId, ExprKind};
fn mismatch() -> AnalyzerError {
    AnalyzerError::Parse("invalid native assignment pattern".into())
}
pub(in crate::ast) enum Kind {
    List,
    Repeat(usize),
    Keyed(Vec<Key>),
}
pub(in crate::ast) struct Plan {
    pub kind: Kind,
    pub bindings: Vec<ExprId>,
}
pub(in crate::ast) fn prepare_native(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    shape: Option<&VariableDimensions>,
) -> Converted<Plan> {
    let native = tree.declarations();
    let ExprKind::Pattern { items, .. } = &native.expression(root).kind else {
        return Err(mismatch());
    };
    let mut integer = |id| {
        validation::validate_pattern_index(id, tree, session, dims)?;
        constant_binding::bind(id, tree, session, dims)?
            .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &dims.const_env))
            .ok_or_else(|| unsupported("nonconstant assignment pattern key or count"))
    };
    if let [item] = items.as_slice()
        && item.key.is_none()
        // PatternReplication starts at the pattern itself. In
        // '{{N{bit_value}}} the inner packed replication starts later
        // and supplies one element (10.9.1, 11.4.12.1).
        && native.expression(item.value).tokens.start == native.expression(root).tokens.start
        && let ExprKind::Replication { count, expressions } = &native.expression(item.value).kind
    {
        return Ok(Plan {
            kind: Kind::Repeat(
                usize::try_from(integer(*count)?)
                    .map_err(|_| unsupported("assignment pattern repetition count"))?,
            ),
            bindings: expressions.clone(),
        });
    }
    let bindings = items.iter().map(|item| item.value).collect();
    if items.iter().all(|item| item.key.is_none()) {
        return Ok(Plan {
            kind: Kind::List,
            bindings,
        });
    }
    let mut keys = Vec::new();
    for item in items {
        let id = item.key.ok_or_else(mismatch)?;
        keys.push(match &native.expression(id).kind {
            ExprKind::Literal(text) if text == "default" => Key::Default,
            ExprKind::Name(name) if shape.is_none() => Key::Name {
                name: instances::normalize_identifier(&name.spelling),
                index: integer(id).ok(),
            },
            // A record typedef in an array pattern names the type of
            // the elements to fill. A structure member name still wins
            // in a structure pattern (10.9.1, 10.9.2).
            ExprKind::Name(name)
                if shape.is_some_and(|shape| !shape.unpacked.is_empty())
                    && dims
                        .type_aliases
                        .get(&instances::normalize_identifier(&name.spelling))
                        .is_some_and(|ty| ty.unpacked_struct().is_some()) =>
            {
                Key::Type(id)
            }
            ExprKind::Name(name)
                if shape.is_some_and(|shape| {
                    shape.unpacked.is_empty()
                        && shape.packed.len() <= 1
                        && (shape.members.iter().any(|member| {
                            member.name() == instances::normalize_identifier(&name.spelling)
                        }) || shape.structure_declaration().is_some_and(|aggregate| {
                            aggregate
                                .member(&instances::normalize_identifier(&name.spelling))
                                .is_some()
                        }))
                }) || !dims
                    .const_env
                    .contains_key(&instances::normalize_identifier(&name.spelling)) =>
            {
                Key::Member(instances::normalize_identifier(&name.spelling))
            }
            ExprKind::Type(_) => Key::Type(id),
            _ => Key::Index(integer(id)?),
        });
    }
    Ok(Plan {
        kind: Kind::Keyed(keys),
        bindings,
    })
}
pub(super) fn value(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Value> {
    value_mode(root, tree, session, dims, true)
}

pub(super) fn value_mode(
    root: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    constant: bool,
) -> Converted<Value> {
    enum Job {
        Enter(ExprId),
        Finish(Kind, usize),
    }
    let native = tree.declarations();
    let mut jobs = vec![Job::Enter(root)];
    let mut operand = dimensions::pattern_operands(tree, dims);
    let mut values = Vec::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Enter(id) => {
                let mut id = id;
                while let ExprKind::Group(inner) = native.expression(id).kind {
                    id = inner;
                }
                match &native.expression(id).kind {
                    ExprKind::Pattern { target: None, .. } => {
                        let plan = prepare_native(id, tree, session, dims, None)?;
                        jobs.push(Job::Finish(plan.kind, plan.bindings.len()));
                        jobs.extend(plan.bindings.into_iter().rev().map(Job::Enter));
                    }
                    ExprKind::Pattern { .. } if constant => {
                        values.push(patterns::constant_native(id, tree, session, dims)?)
                    }
                    _ => {
                        let expr = expression_binding::bind(id, tree, session, dims)?;
                        let (expr, signed, value_type) = if constant {
                            // Capture the self-determined type before folding the
                            // value into bits, just as for runtime port values.
                            let types = operand(id, session)?;
                            let value_type = super::ports::ValueType::Known(
                                super::ports::native_value_type(id, tree, session, &types)?,
                            );
                            let signed =
                                dimensions::expression_signedness(&expr, &types, &types.const_env);
                            let expr = frozen(tree, session, expr, dims)?;
                            let signed = Some(signed.unwrap_or_else(|| {
                                dimensions::expression_signedness(&expr, &types, &types.const_env)
                                    .unwrap_or(false)
                            }));

                            (expr, signed, value_type)
                        } else {
                            let signed =
                                dimensions::expression_signedness(&expr, dims, &dims.const_env);
                            (
                                expr,
                                signed,
                                super::ports::native_value_type_plan(id, tree, session, dims)?,
                            )
                        };
                        values.push(Value::Expression {
                            expr,
                            signed,
                            value_type: Box::new(value_type),
                        });
                    }
                }
            }
            Job::Finish(kind, count) => {
                let start = values.len().checked_sub(count).ok_or_else(mismatch)?;
                let items = values.split_off(start);
                let items = match kind {
                    Kind::List => Items::List(items),
                    Kind::Repeat(n) => Items::Repeat(n, items),
                    Kind::Keyed(keys) => Items::Keyed(keys.into_iter().zip(items).collect()),
                };
                values.push(Value::Pattern(BoundPattern {
                    items: Arc::new(items),
                }));
            }
        }
    }
    if values.len() != 1 {
        return Err(mismatch());
    }
    values.pop().ok_or_else(mismatch)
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
    fn cloned_port_patterns_detach_only_when_rebinding_values() {
        // Every ordinary port and parameter reserves space for this option.
        assert_eq!(
            std::mem::size_of::<Option<BoundPattern>>(),
            std::mem::size_of::<usize>()
        );
        let inner = BoundPattern {
            items: Arc::new(Items::Value(Expr::Literal("1".into()))),
        };
        let original = BoundPattern {
            items: Arc::new(Items::List(vec![Value::Pattern(inner)])),
        };
        let mut rebound = original.clone();
        assert!(Arc::ptr_eq(&original.items, &rebound.items));
        rebound.map_expressions(&mut |_| Expr::Literal("2".into()));
        assert!(!Arc::ptr_eq(&original.items, &rebound.items));
        for (pattern, expected) in [(original, "1"), (rebound, "2")] {
            let Items::List(entries) = pattern.items.as_ref() else {
                unreachable!()
            };
            let [Value::Pattern(nested)] = entries.as_slice() else {
                unreachable!()
            };
            assert_eq!(*nested.items, Items::Value(Expr::Literal(expected.into())));
        }
    }

    #[test]
    fn deeply_nested_native_override_pattern_jobs_use_the_default_stack() {
        let session = &mut Session::default();
        let tree = std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn(|| {
                let source = format!(
                    "module M;C#(.P({}1{}))c();endmodule",
                    "'{".repeat(500),
                    "}".repeat(500)
                );
                crate::source_tree::parse_source(&source, Path::new("native-deep-pattern.sv"))
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        let original = Original(Some(tree));
        let context = AnalysisContext::unspecialized(original.0.as_ref().unwrap());
        let tree = &context;
        let root = tree.declarations().instantiations[0]
            .parameters
            .as_ref()
            .unwrap()[0]
            .value
            .unwrap();
        let dims = PackedDimensions::new(
            HashMap::default(),
            &ConstEnv::default(),
            &TypeAliases::default(),
        );
        let result = super::super::from_param(root, tree, session, &dims);
        drop(context);
        drop(original);
        let pattern = result.unwrap();
        let mut at = &pattern;
        let mut depth = 0;
        loop {
            let Items::List(items) = at.items.as_ref() else {
                panic!()
            };
            assert_eq!(items.len(), 1);
            depth += 1;
            match &items[0] {
                Value::Pattern(pattern) => at = pattern,
                Value::Expression {
                    expr: Expr::Literal(value),
                    ..
                } => {
                    assert_eq!(value, "1");
                    break;
                }
                _ => panic!(),
            }
        }
        assert_eq!(depth, 500);
        drop(pattern);
    }
}
