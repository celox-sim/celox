//! Declaration-bound constant types shared by parameters and enumerators.
use super::*;
use crate::ast::{ConstEnv, Type, const_functions::ConstantFunctions, enums::EnumDomain, types};

/// A frozen declaration type plus an owner-checked interned semantic node.
#[derive(Debug, Clone)]
pub(in crate::ast) struct ConstantType {
    declared: Arc<Type>,
    semantic: RetainedType,
    parameter: Option<(std::path::PathBuf, celox_sv_syntax::ParameterId)>,
}
impl ConstantType {
    pub(in crate::ast) fn of_type(
        mut declared: Type,
        functions: &ConstantFunctions,
        table: &mut TyTable,
        env: &ConstEnv,
    ) -> Option<Self> {
        types::freeze_bounds(&mut declared, functions, env);
        // `env` is the scope that declares the constant: its type is bound
        // there, as a declaration's is.
        super::bind_declared(table, functions, &mut declared, env);
        let id = declared.binding.get(table)?;
        Some(Self {
            declared: Arc::new(declared),
            semantic: table.retain(id),
            parameter: None,
        })
    }
    /// Keep binding provenance separate from nominal type identity. A query
    /// must not retain the type of an imported parameter hidden by this one.
    pub(in crate::ast) fn for_parameter(
        mut self,
        tree: &crate::ast::AnalysisContext<'_>,
        parameter: &celox_sv_syntax::Parameter,
    ) -> Self {
        self.parameter = Some((tree.compilation_path().to_owned(), parameter.id));
        self
    }

    pub(in crate::ast) fn declares_parameter(
        &self,
        tree: &crate::ast::AnalysisContext<'_>,
        parameter: &celox_sv_syntax::Parameter,
    ) -> bool {
        self.parameter
            .as_ref()
            .is_some_and(|(path, id)| path == tree.compilation_path() && *id == parameter.id)
    }

    pub(in crate::ast) fn enum_member(
        mut base: Type,
        declaration: &Type,
        functions: &ConstantFunctions,
        table: &mut TyTable,
        env: &ConstEnv,
    ) -> Option<Self> {
        let mut declaration = declaration;
        while let Some(container) = declaration.container() {
            declaration = &container.element;
        }
        // A member has the enumerated type that declares it (6.19), not the
        // semantic type of its base, which it forgets with the integer type
        // keyword of the declaration.
        base.keyword = declaration.keyword;
        base.keep_enumeration(declaration.enumeration.binding());
        Self::of_type(base, functions, table, env)
    }

    pub(in crate::ast) fn type_id(&self, table: &mut TyTable) -> Option<TyId> {
        self.semantic.in_table(table).or_else(|| {
            // Imported metadata may enter another independent analysis. Bounds
            // are already frozen; never reinterpret them in the caller's env.
            super::of_type(
                table,
                &Default::default(),
                &self.declared,
                &Default::default(),
            )
        })
    }
    pub(in crate::ast) fn declared_type(&self) -> Arc<Type> {
        self.declared.clone()
    }

    /// The enumerated type the constant is of, or whose elements it has.
    pub(in crate::ast) fn enumeration(&self) -> EnumBinding {
        self.declared.enumeration.binding()
    }
    pub(in crate::ast) fn domain(&self) -> Option<Arc<EnumDomain>> {
        self.declared.enum_domain().cloned()
    }

    /// Give an implicitly typed integral parameter a two-state `bit` type
    /// while preserving its bounds, signing, and parameter provenance (6.20.2).
    pub(in crate::ast) fn with_two_state(
        &self,
        functions: &crate::ast::const_functions::ConstantFunctions,
        table: &mut TyTable,
        env: &ConstEnv,
    ) -> Option<Self> {
        let mut declared = (*self.declared).clone();
        if !matches!(
            declared.kind(),
            crate::ast::TypeKind::Logic
                | crate::ast::TypeKind::Reg
                | crate::ast::TypeKind::Implicit
        ) {
            return Some(self.clone());
        }
        declared.kind = crate::ast::TypeKind::Bit;
        declared.binding = Default::default();
        let mut rebuilt = Self::of_type(declared, functions, table, env)?;
        rebuilt.parameter = self.parameter.clone();
        Some(rebuilt)
    }

    /// Build a `string` constant type for an implicitly typed parameter
    /// assigned a `string` value (6.20.2).
    pub(in crate::ast) fn of_string(
        table: &mut TyTable,
        tree: &crate::ast::AnalysisContext<'_>,
        parameter: &celox_sv_syntax::Parameter,
    ) -> Option<Self> {
        let declared = crate::ast::type_binding::builtin_type("string", None)?;
        Self::of_type(declared, &Default::default(), table, &Default::default())
            .map(|ty| ty.for_parameter(tree, parameter))
    }
}
impl PartialEq for ConstantType {
    fn eq(&self, other: &Self) -> bool {
        self.parameter == other.parameter
            && (Arc::ptr_eq(&self.declared, &other.declared)
                || (self.semantic.same_node(&other.semantic) && self.declared == other.declared))
    }
}
impl Eq for ConstantType {}
