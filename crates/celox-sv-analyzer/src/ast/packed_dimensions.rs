//! The declarations a scope sees while its expressions are bound.

use super::*;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct PackedDimensions {
    pub(super) variables: ScopedMap<VariableDimensions>,
    /// Outer value names hidden in the selected generate item.
    pub(super) generate_shadowed: Option<Arc<HashSet<String>>>,
    /// Paths from the module to the scopes declaring visible generate blocks.
    pub(super) generate_blocks: SharedMap<Arc<[String]>>,
    pub(super) generated_subroutines: Arc<generate::SubroutineInstances>,
    /// Declarators already allocated as named-block signals (6.21, 23.6).
    pub(super) block_statics: Arc<HashSet<usize>>,
    pub(super) const_env: SharedEnv,
    pub(super) type_aliases: SharedAliases,
    /// The names of every type visible in the scope of a typedef being
    /// bound, also those `type_aliases` has no binding for (yet), which tell
    /// an undeclared name from a type not bound; `None` where the context
    /// does not know all of them.
    pub(super) type_declarations: Option<Arc<types::TypeDeclarations>>,
    pub(super) function_return_types: SharedMap<FunctionReturnMetadata>,
    pub(super) functions: Arc<HashMap<String, Function>>,
    pub(super) parameter_values: SharedMap<Expr>,
    /// Signed-int literals that this body substitutes for parameter names.
    /// Declarations can still be instantiated at other widths.
    pub(super) bound_ints: Option<SharedMap<i32>>,
    /// Constant array initializers for binding child parameter values.
    pub(super) array_parameter_values: SharedMap<Expr>,
    pub(super) expression_signedness: ScopedMap<bool>,
    pub(super) constant_indexed_base: bool,
    /// The assertion operand is sampled on the global clock of this scope (16.9.4).
    pub(super) sampling_global_clock: bool,
    /// The bodies bound in this context are those of constant functions,
    /// for evaluation in constant expressions (13.4.3).
    pub(super) constant_function_bodies: bool,
    /// The current lexical scope has already collected its visible declarations.
    /// Preliminary parameter/function/range lowering must keep this false.
    pub(super) scope_types_complete: bool,
    /// Calls are checked for legality while their operands remain unexecuted.
    pub(super) type_query: bool,
    /// The declared shape of each argument of each subroutine, for
    /// assignment patterns passed as arguments.
    pub(super) subroutine_param_shapes: Arc<HashMap<String, Arc<Vec<VariableDimensions>>>>,
    pub(super) subroutine_directions: Arc<lifetimes::Directions>,
    pub(super) subroutine_param_names: Arc<HashMap<String, Vec<String>>>,
    /// The class whose method is being bound.
    pub(super) class_scope: Option<String>,
    /// The method being bound is the constructor of `class_scope`.
    pub(super) constructor: bool,
    /// The name of the method being bound, which a call `name(...)` in its
    /// body calls rather than reads its result variable (IEEE 1800-2023
    /// 13.4.1).
    pub(super) method_name: Option<String>,
    /// The name `%m` prints in the body being bound, when the body is a
    /// subroutine's; `None` names the calling instance.
    pub(super) scope_name: Option<Arc<expression_binding::ScopeName>>,
    /// Where array locator methods declare their iterator locals; `None`
    /// outside a procedural body.
    pub(super) locator_locals: Option<locators::LocalSink>,
    /// The iterators of the enclosing `with` expressions, innermost last.
    pub(super) locator_iterators: Arc<Vec<locators::Iterator>>,
    /// The values of the operands whose side effects a procedural body has
    /// already executed before their statement (see [`effects`]).
    pub(super) effect_values: Arc<HashMap<celox_sv_syntax::ExprId, Expr>>,
    /// Positions shared by the tag and payload of one selected member.
    /// Both reads must carry the same subroutine call sites.
    pub(super) member_indices: Arc<HashMap<celox_sv_syntax::ExprId, ConstExpr>>,
    /// The saved index of the last element of a queue that a select `q[$]`
    /// of an assignment target names, by the select (IEEE 1800-2023 7.10.1).
    pub(super) last_indices: Arc<HashMap<celox_sv_syntax::ExprId, Expr>>,
    /// The frozen declaration types of visible enumerators and scalar
    /// parameters, independent of their numeric values.
    pub(super) constant_types: ConstantTypes,
    /// Whether `constant_types` and `parameter_values` already incorporate the
    /// enclosing scope and active class lineage, so an empty table reflects
    /// shadowing rather than an uninitialized lookup context.
    pub(super) constant_types_bound: bool,
    /// Inside a class specialization, the tables of the scope around the
    /// class, before the specialization's parameters were added.
    pub(super) class_base: Option<ClassBase>,
    /// The names in a method's body that denote static properties of its
    /// class, until a local or formal of the name hides one (IEEE 1800-2023
    /// 6.21): `p.rand_mode()` names the static property only while `p`
    /// is one of them.
    pub(super) class_static_members: Arc<HashSet<String>>,
    /// Whether these tables hold every value name the body being bound may
    /// read, so that another one is undeclared (IEEE 1800-2023 6.6, 23.9):
    /// those of a free subroutine of a package or of a compilation unit.
    pub(super) declared_values: bool,
}

/// The tables of the scope that declares a class, which
/// [`classes::specializations::body_scope`] adds the parameters of one of
/// its specializations to. The scope's declarations are discovered from
/// these, the same for all specializations, and each query in the class
/// adds the specialization back. Two are equal when they are the same.
#[derive(Debug, Clone)]
pub(super) struct ClassBase(pub(super) Arc<ClassTables>);

#[derive(Debug)]
pub(super) struct ClassTables {
    pub(super) const_env: SharedEnv,
    pub(super) type_aliases: SharedAliases,
    pub(super) parameter_values: SharedMap<Expr>,
    pub(super) constant_types: ConstantTypes,
}

impl PartialEq for ClassBase {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ClassBase {}

impl ClassBase {
    /// The base of a class scope added to the tables of `outer`. A base
    /// `outer` already carries is not reused: `outer` may hold more than
    /// that base and its class, as the constants of a package analyzed for
    /// one of its specializations.
    pub(super) fn of(outer: &PackedDimensions) -> Self {
        Self(Arc::new(ClassTables {
            const_env: outer.const_env.clone(),
            type_aliases: outer.type_aliases.clone(),
            parameter_values: outer.parameter_values.clone(),
            constant_types: outer.constant_types.clone(),
        }))
    }
}

impl PackedDimensions {
    /// Bind each declaration of the completed set that is not bound yet.
    /// A set whose declarations are all bound is left as it is, so its
    /// tables stay shared with the contexts that copied them.
    pub(super) fn bind_types(
        &mut self,
        table: &mut semantic_types::TyTable,
        functions: &const_functions::ConstantFunctions,
    ) {
        if self.iter().all(|(_, shape)| shape.bound(table).is_some()) {
            return;
        }
        let env = self.const_env.clone();
        self.variables.update(|shape| {
            shape.bind_type(table, functions, &env);
        });
    }

    pub(super) fn new(
        variables: impl Into<ScopedMap<VariableDimensions>>,
        const_env: impl ToShared<i128, ConstEnv>,
        type_aliases: impl ToShared<Type, TypeAliases>,
    ) -> Self {
        // Most expression queries use only the declarations supplied by
        // their caller. Share immutable empty tables until a context writes
        // to one of them. Give signedness its own base so a local insert
        // still populates the base directly without creating an overlay.
        static EMPTY: std::sync::LazyLock<PackedDimensions> =
            std::sync::LazyLock::new(PackedDimensions::default);
        let empty = &*EMPTY;
        Self {
            variables: variables.into(),
            const_env: const_env.to_shared(),
            generate_shadowed: None,
            generate_blocks: empty.generate_blocks.clone(),
            generated_subroutines: empty.generated_subroutines.clone(),
            block_statics: empty.block_statics.clone(),
            type_aliases: type_aliases.to_shared(),
            type_declarations: None,
            function_return_types: empty.function_return_types.clone(),
            functions: empty.functions.clone(),
            parameter_values: empty.parameter_values.clone(),
            bound_ints: None,
            array_parameter_values: empty.array_parameter_values.clone(),
            expression_signedness: ScopedMap::default(),
            constant_indexed_base: false,
            sampling_global_clock: false,
            constant_function_bodies: false,
            scope_types_complete: false,
            type_query: false,
            subroutine_param_shapes: empty.subroutine_param_shapes.clone(),
            subroutine_directions: empty.subroutine_directions.clone(),
            subroutine_param_names: empty.subroutine_param_names.clone(),
            class_scope: None,
            constructor: false,
            method_name: None,
            scope_name: None,
            locator_locals: None,
            locator_iterators: empty.locator_iterators.clone(),
            effect_values: empty.effect_values.clone(),
            member_indices: empty.member_indices.clone(),
            last_indices: empty.last_indices.clone(),
            constant_types: empty.constant_types.clone(),
            constant_types_bound: false,
            class_base: None,
            class_static_members: empty.class_static_members.clone(),
            declared_values: false,
        }
    }
}

impl Deref for PackedDimensions {
    type Target = ScopedMap<VariableDimensions>;

    fn deref(&self) -> &Self::Target {
        &self.variables
    }
}

impl DerefMut for PackedDimensions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.variables
    }
}

impl Signedness for PackedDimensions {
    fn signedness(&self, name: &str) -> Option<bool> {
        self.get(name).map(|dimensions| dimensions.signed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_lookup_tables_detach_on_the_first_binding() {
        let new = || {
            PackedDimensions::new(
                HashMap::default(),
                &ConstEnv::default(),
                &TypeAliases::default(),
            )
        };
        let mut local = new();
        let sibling = new();
        assert!(Arc::ptr_eq(&local.functions, &sibling.functions));
        assert_eq!(
            local.parameter_values.identity(),
            sibling.parameter_values.identity()
        );
        local
            .parameter_values
            .insert("N".into(), Expr::Literal("5".into()));
        Arc::make_mut(&mut local.class_static_members).insert("count".into());
        local.expression_signedness.insert("i".into(), true);
        assert!(sibling.parameter_values.is_empty());
        assert!(sibling.class_static_members.is_empty());
        assert!(sibling.expression_signedness.get("i").is_none());
        assert_eq!(new(), sibling);
        assert_ne!(local, sibling);
    }
}
