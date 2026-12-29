//! Return metadata is constructed in one place from resolved declarations.
//! The semantic ID survives body binding; legacy metadata projections remain
//! while their consumers migrate to the semantic table.
use super::*;
use crate::ir::{DpiImport, DpiType};

#[cfg(test)]
mod tests;

/// Freeze a function result in its declaration scope. A caller may use
/// different values for the same parameter names (13.4.1, 20.7).
pub(super) fn declared_result(ty: &Type, tree: &AnalysisContext<'_>, env: &ConstEnv) -> Arc<Type> {
    let mut ty = ty.clone();
    types::freeze_bounds(&mut ty, &tree.functions, env);
    Arc::new(ty)
}

impl FunctionReturnMetadata {
    pub(super) fn from_type(
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        ty: Option<&Type>,
        arguments: Arc<[FunctionArgumentMetadata]>,
        context: &PackedDimensions,
    ) -> Self {
        let functions = &tree.functions;
        let widths = ty.map(|ty| {
            ty.packed_ranges()
                .iter()
                .map(|range| {
                    usize::try_from(
                        eval_ast_const_expr(functions, range.left(), &context.const_env)?.abs_diff(
                            eval_ast_const_expr(functions, range.right(), &context.const_env)?,
                        ),
                    )
                    .ok()?
                    .checked_add(1)
                })
                .collect::<Option<Vec<_>>>()
        });
        let width = ty
            .and_then(|ty| expr_type_from_type(&tree.functions, ty, &context.const_env))
            .map(|ty| ty.width);
        Self {
            declared_result: ty
                .map(|ty| function_returns::declared_result(ty, tree, &context.const_env)),
            semantic_type: ty.and_then(|ty| {
                semantic_types::of_type(&mut session.types, functions, ty, &context.const_env)
            }),
            arguments: Some(arguments),
            width,
            first_packed_dimension_width: widths
                .as_ref()
                .and_then(|widths| widths.as_ref())
                .and_then(|widths| widths.first().copied())
                .or(width),
            // A chandle has no packed dimensions (IEEE 1800-2023 6.14).
            dimensions: ty.map(|ty| {
                ty.unpacked_ranges().len()
                    + if ty.is_chandle()
                        || matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal)
                    {
                        0
                    } else {
                        ty.packed_ranges().len()
                    }
            }),
            signed: ty.is_some_and(Type::is_signed),
            is_2state: ty.is_some_and(|ty| matches!(ty.kind(), TypeKind::Bit | TypeKind::Chandle)),
            string: ty
                .is_some_and(|ty| ty.kind() == TypeKind::String && ty.unpacked_ranges().is_empty()),
            container: ty.and_then(|ty| ty.container().cloned()),
            chandle: ty.is_some_and(|ty| ty.is_chandle() && ty.unpacked_ranges.is_empty()),
            pattern_type: ty
                .filter(|ty| {
                    !ty.members.is_empty()
                        || !ty.unpacked_ranges.is_empty()
                        || ty.packed_ranges.len() > 1
                })
                .and_then(|ty| {
                    ty.pattern_target(&const_functions::Environment {
                        constants: &*context.const_env,
                        functions,
                    })
                }),
        }
    }

    pub(super) fn from_function(function: &Function) -> Self {
        Self {
            declared_result: function.declared_result.clone(),
            semantic_type: function.return_semantic_type,
            arguments: Some(function_argument_metadata(&function.params)),
            width: function.return_width,
            first_packed_dimension_width: function.return_first_packed_dimension_width,
            dimensions: function.return_dimensions,
            signed: function.return_signed,
            is_2state: function.return_is_2state,
            string: function.return_string,
            chandle: function.return_chandle,
            pattern_type: function.return_type.clone(),
            container: function.return_container.clone(),
        }
    }

    pub(super) fn from_dpi(import: &DpiImport, session: &mut Session) -> Option<Self> {
        let ty = import.return_type()?;
        // A function call has the declared SV type (13.4.1, 35.5.5).
        // Only synthetic imports lack a declaration. Recovering an enum
        // from its C representation would lose its identity (6.19).
        let result = import
            .declared_result
            .clone()
            .or_else(|| dpi::argument_type(session, ty).map(Arc::new))?;
        let semantic_type = semantic_types::of_type(
            &mut session.types,
            &const_functions::ConstantFunctions::default(),
            &result,
            &ConstEnv::default(),
        );
        Some(Self {
            declared_result: import.declared_result.clone(),
            semantic_type,
            arguments: Some(dpi_argument_metadata(import)),
            width: Some(ty.width()),
            first_packed_dimension_width: (ty.width() > 1).then_some(ty.width()),
            dimensions: Some(usize::from(
                ty.width() > 1 && ty != DpiType::Chandle && ty.float_precision().is_none(),
            )),
            signed: ty.is_signed(),
            is_2state: !ty.is_4state(),
            string: ty == DpiType::String,
            chandle: ty == DpiType::Chandle,
            pattern_type: None,
            container: None,
        })
    }
}
