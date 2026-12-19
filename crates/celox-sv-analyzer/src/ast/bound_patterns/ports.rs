//! Port patterns bind values in the caller and sizes in the specialized callee.
use super::*;

/// Keep the operand's type independently of its lowered bit expression. A
/// conditional retains matching branch types; calls resolve after caller
/// signatures are complete, before inlining erases their declared return type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::ast) enum ValueType {
    Known(Option<Type>),
    Call(Expr),
    Conditional(Box<Self>, Box<Self>),
}

impl ValueType {
    /// The type as [`super::BoundPattern::canonical`] writes it.
    pub(super) fn canonical(&self, table: &mut semantic_types::TyTable) -> String {
        match self {
            Self::Known(None) => String::new(),
            Self::Known(Some(ty)) => format!(
                ":{}",
                classes::specializations::spelling(
                    ty,
                    table,
                    &const_functions::ConstantFunctions::default(),
                    &ConstEnv::default(),
                )
            ),
            Self::Call(expr) => format!(":type({})", canonical_text::expr(expr)),
            Self::Conditional(then_type, else_type) => format!(
                ":({}|{})",
                then_type.canonical(table),
                else_type.canonical(table)
            ),
        }
    }

    pub(super) fn known(&self) -> Option<&Type> {
        match self {
            Self::Known(ty) => ty.as_ref(),
            _ => None,
        }
    }

    fn resolve(&self, dims: &PackedDimensions) -> Option<Type> {
        match self {
            Self::Known(ty) => ty.clone(),
            Self::Call(Expr::Call {
                callee: Callee::Subroutine(name),
                ..
            }) => dims
                .function_return_types
                .get(name)
                .and_then(|metadata| metadata.pattern_type.clone()),
            Self::Call(_) => None,
            Self::Conditional(left, right) => {
                let left = left.resolve(dims)?;
                (right.resolve(dims).as_ref() == Some(&left)).then_some(left)
            }
        }
    }

    fn expressions<'a>(&'a self, visit: &mut impl FnMut(&'a Expr)) {
        match self {
            Self::Known(_) => {}
            Self::Call(expr) => visit(expr),
            Self::Conditional(left, right) => {
                left.expressions(visit);
                right.expressions(visit);
            }
        }
    }

    fn map_expressions(&mut self, map: &mut impl FnMut(Expr) -> Expr) {
        match self {
            Self::Known(_) => {}
            Self::Call(expr) => *expr = map(expr.clone()),
            Self::Conditional(left, right) => {
                left.map_expressions(map);
                right.map_expressions(map);
            }
        }
    }
}

pub(in crate::ast) fn from_port(
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<BoundPattern> {
    match binding::value_mode(root, tree, session, dims, false)? {
        Value::Pattern(pattern) => Ok(pattern),
        _ => Err(unsupported("untyped port assignment pattern")),
    }
}

impl BoundPattern {
    pub(in crate::ast) fn resolve_types(&mut self, dims: &PackedDimensions) -> Converted<()> {
        fn value(value: &mut Value, dims: &PackedDimensions) -> Converted<()> {
            match value {
                Value::Pattern(pattern) => pattern.resolve_types(dims)?,
                Value::Expression {
                    expr,
                    signed,
                    value_type,
                } => {
                    if signed.is_none() {
                        *signed = Some(
                            dimensions::expression_signedness(expr, dims, &dims.const_env)
                                .ok_or_else(|| {
                                    unsupported("assignment pattern operand signedness")
                                })?,
                        );
                    }
                    **value_type = ValueType::Known(value_type.resolve(dims));
                }
            }
            Ok(())
        }
        match Arc::make_mut(&mut self.items) {
            Items::List(items) | Items::Repeat(_, items) => {
                for item in items {
                    value(item, dims)?;
                }
            }
            Items::Keyed(items) => {
                for (_, item) in items {
                    value(item, dims)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Visit the expressions of the pattern, as [`Self::map_expressions`]
    /// maps them.
    pub(in crate::ast) fn expressions<'a>(&'a self, visit: &mut impl FnMut(&'a Expr)) {
        fn value<'a>(value: &'a Value, visit: &mut impl FnMut(&'a Expr)) {
            match value {
                Value::Pattern(pattern) => pattern.expressions(visit),
                Value::Expression {
                    expr, value_type, ..
                } => {
                    visit(expr);
                    value_type.expressions(visit);
                }
            }
        }
        match self.items.as_ref() {
            Items::Value(expr) | Items::ArrayValue { value: expr, .. } => visit(expr),
            Items::List(items) | Items::Repeat(_, items) => {
                for item in items {
                    value(item, visit);
                }
            }
            Items::Keyed(items) => {
                for (_, item) in items {
                    value(item, visit);
                }
            }
        }
    }

    pub(in crate::ast) fn map_expressions(&mut self, map: &mut impl FnMut(Expr) -> Expr) {
        fn value(value: &mut Value, map: &mut impl FnMut(Expr) -> Expr) {
            match value {
                Value::Pattern(pattern) => pattern.map_expressions(map),
                Value::Expression {
                    expr, value_type, ..
                } => {
                    *expr = map(expr.clone());
                    value_type.map_expressions(map);
                }
            }
        }
        match Arc::make_mut(&mut self.items) {
            Items::Value(expr) | Items::ArrayValue { value: expr, .. } => {
                *expr = map(expr.clone());
            }
            Items::List(items) | Items::Repeat(_, items) => {
                for item in items {
                    value(item, map);
                }
            }
            Items::Keyed(items) => {
                for (_, item) in items {
                    value(item, map);
                }
            }
        }
    }

    /// Bind the pattern to unpacked structure port type `target`, as a
    /// value of each leaf, in the types of `design`, which the analysis
    /// that published the port bound `target` in.
    pub(crate) fn bind_structure_port(
        &self,
        target: &Type,
        design: &mut packages::Design,
    ) -> Converted<Vec<crate::ir::Expr>> {
        in_design(design, |session| {
            let aggregate = target
                .unpacked_struct()
                .ok_or_else(|| unsupported("unpacked structure port type"))?;
            let syntax = SyntaxTree::empty();
            let tree = AnalysisContext::unspecialized(&syntax);
            let shape = port_shape(session, &tree, target);
            let value = self.lower(&tree, session, &shape, &PackedDimensions::default())?;
            unpacked_structs::leaf_parts(aggregate, &value)
                .ok_or_else(|| unsupported("unpacked structure port pattern layout"))
                .map(|parts| parts.into_iter().map(Into::into).collect())
        })
    }

    /// Bind the pattern to port type `target` in the types of `design`
    /// (see [`Self::bind_structure_port`]).
    pub(crate) fn bind_port(
        &self,
        target: &Type,
        design: &mut packages::Design,
    ) -> Converted<crate::ir::Expr> {
        in_design(design, |session| {
            let syntax = SyntaxTree::empty();
            let tree = AnalysisContext::unspecialized(&syntax);
            let shape = port_shape(session, &tree, target);
            self.lower(&tree, session, &shape, &PackedDimensions::default())
                .map(Into::into)
        })
    }
}

/// `bind` in a session of its own that works in the types of `design`: those
/// the analyses of the design published their IR with, so a port type keeps
/// the semantic type its module bound it to.
fn in_design<T>(design: &mut packages::Design, bind: impl FnOnce(&mut Session) -> T) -> T {
    let mut session = Session {
        types: std::mem::take(&mut design.types),
        ..Session::default()
    };
    let result = bind(&mut session);
    design.types = std::mem::take(&mut session.types);
    result
}

impl Type {
    /// Freeze declaration bounds while constant functions and child parameters
    /// are available. Caller identifiers in pattern values never enter this scope.
    pub(crate) fn pattern_target(
        &self,
        constants: &dyn typecheck::ConstantEnvironment,
    ) -> Option<Self> {
        let literal = |expr: &ConstExpr| {
            typecheck::eval_const_expr_in_env(expr, constants)
                .map(|value| ConstExpr::Literal(value.to_string()))
        };
        let mut ty = self.clone();
        // The values of the bounds are those the type was bound with, so it
        // keeps its semantic type.
        let shape = ty.shape_keeping_binding();
        for range in &mut shape.packed_ranges {
            range.left = literal(&range.left)?;
            range.right = literal(&range.right)?;
        }
        for range in &mut shape.unpacked_ranges {
            range.left = literal(&range.left)?;
            range.right = literal(&range.right)?;
            range.size = match range.size.as_ref() {
                Some(size) => Some(literal(size)?),
                None => None,
            };
        }
        shape.members = std::mem::take(&mut shape.members)
            .into_iter()
            .map(|member| {
                let ty = member.r#type().pattern_target(constants)?;
                Some(member.with_type(|_| ty))
            })
            .collect::<Option<_>>()?;
        Some(ty)
    }
}

/// Capture aggregate identity before caller names and dimensions are lowered.
pub(in crate::ast) fn native_value_type(
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Type>> {
    native_value_type_plan(root, tree, session, dims).map(|ty| ty.resolve(dims))
}

pub(super) fn native_value_type_plan(
    root: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<ValueType> {
    use celox_sv_syntax::ExprKind;
    enum Job {
        Enter(celox_sv_syntax::ExprId),
        Conditional,
    }
    let native = tree.declarations();
    let mut jobs = vec![Job::Enter(root)];
    let mut values = Vec::new();
    while let Some(job) = jobs.pop() {
        match job {
            Job::Enter(root) => {
                let root = expression_binding::ungroup(root, native);
                match native.expression(root).kind {
                    ExprKind::Conditional {
                        then_expression,
                        else_expression,
                        ..
                    } => {
                        jobs.push(Job::Conditional);
                        jobs.push(Job::Enter(else_expression));
                        jobs.push(Job::Enter(then_expression));
                    }
                    ExprKind::Call { .. } => values.push(ValueType::Call(
                        expression_binding::bind(root, tree, session, dims)?,
                    )),
                    _ => {
                        let shape =
                            if matches!(native.expression(root).kind, ExprKind::Pattern { .. }) {
                                patterns::typed_shape(root, tree, dims)?
                            } else {
                                dimensions::operand_shape(root, tree, session, dims)?
                            };
                        // A shape whose bounds call a function the scan of
                        // the constant calls missed has no pattern type, and
                        // would broadcast a default it holds whole (10.9.2).
                        if let Some(shape) = &shape {
                            tree.functions.reject_missed_in_shape(shape)?;
                        }
                        values.push(ValueType::Known(
                            shape
                                .filter(|shape| {
                                    !shape.members.is_empty()
                                        || unpacked_structs::holds_struct(
                                            shape, tree, session, dims,
                                        )
                                        || !shape.unpacked.is_empty()
                                        || shape.packed.len() > 1
                                })
                                .and_then(|shape| shape.pattern_type(&tree.functions, dims)),
                        ));
                    }
                }
            }
            Job::Conditional => {
                let right = values
                    .pop()
                    .ok_or_else(|| unsupported("pattern operand type"))?;
                let left = values
                    .pop()
                    .ok_or_else(|| unsupported("pattern operand type"))?;
                values.push(ValueType::Conditional(Box::new(left), Box::new(right)));
            }
        }
    }
    values
        .pop()
        .ok_or_else(|| unsupported("pattern operand type"))
}

impl VariableDimensions {
    pub(in crate::ast) fn pattern_type(
        &self,
        functions: &const_functions::ConstantFunctions,
        dims: &PackedDimensions,
    ) -> Option<Type> {
        let mut ty = Type::new(if self.string {
            TypeKind::String
        } else if self.is_2state {
            TypeKind::Bit
        } else {
            TypeKind::Logic
        });
        ty.is_signed = self.signed;
        ty.packed_ranges = self
            .packed
            .iter()
            .map(|dim| PackedRange::new(dim.left.clone(), dim.right.clone()))
            .collect();
        ty.unpacked_ranges = self
            .unpacked
            .iter()
            .map(|dim| UnpackedRange::new(dim.left.clone(), dim.right.clone()))
            .collect();
        ty.members = self.members.clone();
        ty.signed_element_depth = self.signed_element_depth;
        // The type keeps the structure the shape keeps, after the changes of
        // its shape above, which forget it.
        if let Some(aggregate) = self.structure_declaration() {
            ty.keep_structure(Some(aggregate.clone()));
        }
        ty.pattern_target(&const_functions::Environment {
            constants: &*dims.const_env,
            functions,
        })
    }
}

/// The shape of a port of type `target`, bound to its semantic type in the
/// table of `session`: the port's type is specialized, so it names no
/// constant of a scope.
fn port_shape(
    session: &mut Session,
    tree: &AnalysisContext<'_>,
    target: &Type,
) -> VariableDimensions {
    debug_assert!(
        target.binding.get(&session.types).is_some(),
        "a port's pattern target is bound in the types of the design that published it"
    );
    let mut target = target.clone();
    semantic_types::bind_declared(
        &mut session.types,
        &tree.functions,
        &mut target,
        &ConstEnv::default(),
    );
    procedural::dimensions_from_type(&target)
}
