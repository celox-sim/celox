//! Shared, bounded elaboration of generate scopes before collecting RTL objects.
//!
//! IEEE 1800-2023 sections 12.5 and 27.4–27.6 define the comparison and scope
//! rules used here. Each active iteration owns its subroutines and the
//! implicit local parameter that holds its genvar value.
use super::*;
use celox_sv_syntax::ExprId;
mod elaboration;
mod memo;
pub(super) use memo::{CallSites, memoize, restore};

mod dependency_order;
pub(super) use dependency_order::DependencyOrder;
mod scope_views;
pub(super) use scope_views::ScopeViews;

// Temporary identifiers protect definition-site bindings while functions are
// inlined into a generate scope. They are removed when that item's names are
// qualified, and never reach the public analyzer IR.
pub(super) const OUTER_BINDING: &str = "\0generate_outer:";

/// Component `name` of a hierarchical name as one spells it: an escaped
/// identifier keeps the white space that ends it (IEEE 1800-2023 5.6.1).
pub(super) fn scope_component(name: &str) -> String {
    let mut name = name.to_string();
    instances::terminate_escaped_component(&mut name);
    name
}

/// The name of the instance that `path` names from generate scope `scope`
/// (the module for an empty one), as [`Item::instance_name`] spells it.
/// Each component keeps its parsed generate index separate from its name:
/// an escaped name may itself contain `[` (IEEE 1800-2023 5.6.1), which is
/// not an index.
pub(super) fn scoped_instance_name(scope: &str, path: &[(String, Option<i128>)]) -> String {
    match path {
        [(name, None)] if scope.is_empty() => name.clone(),
        _ => {
            let mut name = scope.to_string();
            for (component, index) in path {
                if !name.is_empty() {
                    name.push('.');
                }
                // The index of a block follows its name.
                name.push_str(&scope_component(component));
                if let Some(index) = index {
                    name.push_str(&format!("[{index}]"));
                }
            }
            name
        }
    }
}

/// The generate scope that encloses `scope`.
pub(super) fn parent_scope(scope: &str) -> &str {
    scope.rsplit_once('.').map_or("", |(parent, _)| parent)
}

/// The name that a task, function, or DPI import introduces in its block.
/// An export refers to an existing declaration (IEEE 1800-2023 35.7).
pub(super) fn callable_name(
    id: celox_sv_syntax::BodyItemId,
    native: &celox_sv_syntax::Declarations,
) -> Option<String> {
    use celox_sv_syntax::BodyItemKind;
    let name = match native.body_item(id).kind {
        BodyItemKind::Subroutine(id) => &native.subroutine(id).name,
        BodyItemKind::Dpi(id) => {
            let declaration = native.dpi_declaration(id);
            if !declaration.import {
                return None;
            }
            &declaration.name
        }
        _ => return None,
    };
    Some(instances::normalize_identifier(&name.spelling))
}

/// The tasks and functions that active generate blocks declare. The same
/// declaration may have many instances, each with its own static storage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SubroutineInstances {
    names: HashMap<String, Vec<String>>,
    /// Length of the prefix ending at the innermost unnamed block.
    unnamed: HashMap<String, usize>,
}

impl SubroutineInstances {
    pub(super) fn collect(items: &[Item], native: &celox_sv_syntax::Declarations) -> Self {
        let mut instances = Self::default();
        for item in items {
            if !item.scope.is_empty()
                && let Some(name) = callable_name(item.id, native)
            {
                let owner = item.name(&name);
                if item.unnamed_scope_len > 0 {
                    instances
                        .unnamed
                        .insert(owner.clone(), item.unnamed_scope_len);
                }
                instances.names.entry(name).or_default().push(owner);
            }
        }
        instances
    }

    pub(super) fn names(&self, name: &str) -> &[String] {
        self.names.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    /// A synthesized genblk name is for external interfaces only. Names
    /// below an unnamed block are visible only from within that block
    /// (IEEE 1800-2023 23.6, 27.6).
    pub(super) fn visible(&self, owner: &str, tree: &AnalysisContext<'_>) -> bool {
        let Some(&len) = self.unnamed.get(owner) else {
            return true;
        };
        tree.generate_scope.as_ref().is_some_and(|scope| {
            scope
                .path
                .strip_prefix(&owner[..len])
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('.'))
        })
    }
}

#[derive(Clone)]
pub(super) struct Item {
    /// The symbols the scope that elaborated the item imports.
    imported: Arc<scope::ScopeSymbols>,
    pub id: celox_sv_syntax::BodyItemId,
    /// Its enclosing generate blocks declare only loop indices.
    pub indices_only: bool,
    pub env: SharedEnv,
    pub literals: SharedMap<Expr>,
    parameter_dimensions: Arc<VariablePackedDimensions>,
    array_shapes: SharedMap<VariableDimensions>,
    qualified_types: SharedAliases,
    constant_types: SharedMap<semantic_types::ConstantType>,
    names: SharedMap<String>,
    imports: SharedMap<String>,
    shadowed: Arc<HashSet<String>>,
    scope: String,
    /// The generate blocks of `scope`, outermost first, each as a
    /// hierarchical name spells it (`g[1]`): an escaped name may contain
    /// `.` (IEEE 1800-2023 5.6.1), so `scope` cannot be split into them.
    blocks: Arc<[String]>,
    /// Length of the prefix ending at the innermost unnamed generate block.
    /// Its external name cannot occur in a hierarchical reference (27.6).
    pub(super) unnamed_scope_len: usize,
    /// Named blocks instantiated below each generate scope in this module.
    nested_blocks: Option<Arc<NestedBlocks>>,
}

/// The names the imports of the enclosing generate blocks bind to another
/// declaration than the module does (see `imports::resolve_imports`), unless
/// a declaration of an inner block hides them again. The module-wide tables
/// hold those declarations under their qualified names.
#[derive(Clone, Copy)]
struct BlockImports<'s> {
    names: &'s HashMap<String, String>,
    imports: &'s HashMap<String, String>,
    /// The names the blocks declare or import.
    shadowed: &'s HashSet<String>,
}

impl<'s> BlockImports<'s> {
    fn bindings(self) -> impl Iterator<Item = (&'s String, &'s String)> {
        self.imports
            .iter()
            .filter(move |(name, target)| self.names.get(*name) == Some(*target))
    }

    /// The type aliases visible here: a name the blocks declare or import
    /// hides the module's type of that name, and an imported name denotes
    /// the type of its declaration.
    fn type_aliases<'m>(self, aliases: &'m TypeAliases) -> Cow<'m, TypeAliases> {
        let mut visible = Cow::Borrowed(aliases);
        let hidden: Vec<&String> = if aliases.len() <= self.shadowed.len() {
            aliases
                .keys()
                .filter(|name| self.shadowed.contains(*name))
                .collect()
        } else {
            self.shadowed
                .iter()
                .filter(|name| aliases.contains_key(*name))
                .collect()
        };
        for name in hidden {
            visible.to_mut().remove(name);
        }
        for (name, target) in self.bindings() {
            if let Some(r#type) = aliases.get(target) {
                visible.to_mut().insert(name.clone(), r#type.clone());
            }
        }
        visible
    }

    /// `installed` with each imported name calling the constant function of
    /// its declaration, or `None` if no name rebinds one; a name that imports
    /// no constant function calls none. Calls in the bodies of the functions
    /// it hides keep their definition-site meaning.
    fn visible_constant_functions(
        self,
        installed: &const_functions::ConstantFunctions,
    ) -> Option<const_functions::ConstantFunctions> {
        let rebound: Vec<_> = self
            .bindings()
            .filter(|(name, target)| installed.contains(name) || installed.contains(target))
            .collect();
        if rebound.is_empty() {
            return None;
        }
        let hidden: HashMap<String, String> = rebound
            .iter()
            .filter(|(name, _)| installed.contains(name))
            .map(|(name, _)| ((*name).clone(), format!("{OUTER_BINDING}{name}")))
            .collect();
        let rename = scope::Renamer { names: &hidden };
        let mut visible =
            installed.renamed(&mut |name| rename.name(name), &mut |stmt| rename.stmt(stmt));
        for (name, target) in rebound {
            visible.alias(name, target);
        }
        Some(visible)
    }
}

impl Item {
    /// Executable ownership is the elaborated native body item.
    pub fn continuous_assignment<'n>(
        &self,
        native: &'n celox_sv_syntax::Declarations,
    ) -> Converted<Option<&'n celox_sv_syntax::AssignSyntax>> {
        Ok(match native.body_item(self.id).kind {
            celox_sv_syntax::BodyItemKind::Assign(id) => {
                let assignment = native.assign_statement(id);
                let owner = native.body_item(self.id).tokens;
                if assignment.tokens.start < owner.start || assignment.tokens.end > owner.end {
                    return Err(AnalyzerError::Parse(
                        "native continuous assignment is outside its owner".into(),
                    ));
                }
                Some(assignment)
            }
            _ => None,
        })
    }

    pub fn procedure<'n>(
        &self,
        native: &'n celox_sv_syntax::Declarations,
    ) -> Converted<Option<&'n celox_sv_syntax::Procedure>> {
        Ok(match native.body_item(self.id).kind {
            celox_sv_syntax::BodyItemKind::Procedure(id) => Some(native.procedure(id)),
            _ => None,
        })
    }

    fn block_imports(&self) -> BlockImports<'_> {
        BlockImports {
            names: &self.names,
            imports: &self.imports,
            shadowed: &self.shadowed,
        }
    }

    /// The type aliases this item sees, given the module's.
    pub fn type_aliases<'m>(&self, aliases: &'m TypeAliases) -> Cow<'m, TypeAliases> {
        if self.qualified_types.is_empty() {
            return self.block_imports().type_aliases(aliases);
        }
        let mut all = aliases.clone();
        all.extend(
            self.qualified_types
                .iter()
                .map(|(name, ty)| (name.clone(), ty.clone())),
        );
        Cow::Owned(self.block_imports().type_aliases(&all).into_owned())
    }

    /// [`Self::type_aliases`] of a shared table, which stays shared when
    /// the item sees it unchanged.
    pub fn shared_type_aliases(&self, aliases: &SharedAliases) -> SharedAliases {
        match self.type_aliases(aliases) {
            Cow::Borrowed(_) => aliases.clone(),
            Cow::Owned(visible) => visible.into(),
        }
    }

    /// `tree` calling the constant functions this item sees.
    pub fn enter<'a, 'b>(&self, tree: &'b AnalysisContext<'a>) -> Cow<'b, AnalysisContext<'a>> {
        match self
            .block_imports()
            .visible_constant_functions(&tree.functions)
        {
            Some(functions) => Cow::Owned(tree.with_functions(functions)),
            None => Cow::Borrowed(tree),
        }
    }

    /// A module item enters the same validation environment as its
    /// containing module unless it adds parameter values or dimensions.
    /// Every generate or checker block, even an unnamed one, adds a block.
    pub(super) fn inherits_module_bindings(&self) -> bool {
        self.blocks.is_empty() && self.literals.is_empty() && self.parameter_dimensions.is_empty()
    }

    pub fn scope_name(&self) -> &str {
        &self.scope
    }

    /// The generate blocks that hold the item, outermost first.
    pub fn blocks(&self) -> &[String] {
        &self.blocks
    }

    pub(super) fn refresh_imports(&mut self, symbols: Arc<scope::ScopeSymbols>) {
        self.imported = symbols;
    }

    /// `tree` analyzing the item, which sees the interface bindings of the
    /// generate scopes that enclose it, and declares types of the instance
    /// of the generate block it is in (IEEE 1800-2023 27.4).
    pub fn scoped<'a, 'b>(&self, tree: &'b AnalysisContext<'a>) -> Cow<'b, AnalysisContext<'a>> {
        let symbols = self.interface_scope();
        // An ordinary item can use its module's bindings directly. A
        // context coming from a generate block must still lose that scope
        // when the new item has no enclosing block.
        if symbols.is_none() && self.scope.is_empty() && tree.generate_scope.is_none() {
            return Cow::Borrowed(tree);
        }
        let tokens = tree.declarations().body_item(self.id).tokens;
        let mut local = tree.in_generate_scope(&self.scope, tokens);
        if let Some(symbols) = symbols {
            local.imported = symbols;
        }
        Cow::Owned(local)
    }

    /// The interface bindings of the generate scopes that enclose the item,
    /// outermost first, by their names.
    fn enclosing_interface_scopes(
        &self,
    ) -> Vec<(&String, &super::interface_binding::ScopeBinding)> {
        let mut scopes = self
            .imported
            .interface_scopes
            .iter()
            .filter(|(name, _)| {
                self.scope == **name
                    || self
                        .scope
                        .strip_prefix(name.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
            })
            .collect::<Vec<_>>();
        scopes.sort_by_key(|(name, _)| name.len());
        scopes
    }

    /// The module's name for the interface instance or port that `local`
    /// names where the item is, as [`Self::scoped`] resolves it: one of the
    /// innermost generate scope around the item that declares it, or else
    /// one of the module.
    pub fn interface_handle(&self, local: &str) -> Option<String> {
        if let Some((scope, _)) = self
            .enclosing_interface_scopes()
            .into_iter()
            .rev()
            .find(|(_, bindings)| bindings.types.contains_key(local))
        {
            return Some(format!("{scope}.{}", scope_component(local)));
        }
        self.imported
            .interface_types
            .contains_key(local)
            .then(|| local.to_owned())
    }

    fn interface_scope(&self) -> Option<Arc<scope::ScopeSymbols>> {
        let imported = &self.imported;
        if imported.interface_scopes.is_empty() {
            return None;
        }
        let scopes = self.enclosing_interface_scopes();
        if scopes.is_empty() {
            return None;
        }
        let mut local = (**imported).clone();
        for (scope, bindings) in scopes {
            // A simple name denotes the nearest enclosing declaration
            // (27.4). Its identity signal and parameter values live under
            // the qualified instance name, even when it hides an outer
            // instance or a port with the same name (25.9).
            for handle in bindings.types.keys() {
                let qualified = format!("{scope}.{}", scope_component(handle));
                local.aliases.insert(
                    virtual_interfaces::identity_name(handle),
                    virtual_interfaces::identity_name(&qualified),
                );
                local.interface_modports.remove(handle);
                if let Some(arguments) = imported.interface_arguments.get(&qualified) {
                    local
                        .interface_arguments
                        .insert(handle.clone(), arguments.clone());
                } else {
                    local.interface_arguments.remove(handle);
                }
            }
            local.interface_members.extend(bindings.members.clone());
            local.interface_types.extend(bindings.types.clone());
            local.interface_arrays.extend(bindings.arrays.clone());
            local.interface_instances.extend(bindings.instances.clone());
        }
        Some(Arc::new(local))
    }

    /// Parameters have already populated the enclosing constant environment.
    pub fn is_parameter_declaration(&self, native: &celox_sv_syntax::Declarations) -> bool {
        matches!(
            native.body_item(self.id).kind,
            celox_sv_syntax::BodyItemKind::Parameter(_)
        )
    }

    pub fn shadows(&self, name: &str) -> bool {
        self.shadowed.contains(name)
    }

    pub fn name(&self, name: &str) -> String {
        if let Some(name) = name.strip_prefix(OUTER_BINDING) {
            return name.to_string();
        }
        self.names
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    /// Keep the existing allocation for identifiers that already name
    /// their declaration, as most references outside generate blocks do.
    fn qualify_name(&self, name: &mut String) {
        if name.starts_with(OUTER_BINDING) {
            name.drain(..OUTER_BINDING.len());
        } else if let Some(qualified) = self.names.get(name.as_str()) {
            name.clone_from(qualified);
        }
    }

    pub fn instance_name(&self, name: &str) -> String {
        if self.scope.is_empty() {
            name.to_string()
        } else {
            format!("{}.{}", self.scope, scope_component(name))
        }
    }

    pub fn parameter_literals(&self, inherited: &HashMap<String, Expr>) -> HashMap<String, Expr> {
        let mut literals = inherited.clone();
        for name in self.shadowed.iter() {
            if let Some(value) = inherited.get(name) {
                literals.insert(format!("{OUTER_BINDING}{name}"), value.clone());
            }
        }
        literals.extend(self.literals.clone());
        for name in self.names.keys() {
            literals.remove(name);
        }
        literals
    }

    pub fn dimensions(&self, dimensions: &PackedDimensions) -> PackedDimensions {
        let mut local = dimensions.clone();
        local.const_env = self.env.clone();
        local.generate_shadowed = (!self.shadowed.is_empty()).then(|| self.shadowed.clone());
        // `%m` in the item names its generate blocks (IEEE 1800-2023
        // 21.2.1.5).
        if !self.scope.is_empty() {
            local.scope_name = Some(Arc::new(expression_binding::ScopeName::nested(
                dimensions.scope_name.as_deref(),
                &self.scope,
            )));
        }
        if !self.shadowed.is_empty() || !self.names.is_empty() || !self.constant_types.is_empty() {
            let mut bindings = self.function_aliases(
                dimensions
                    .constant_types
                    .iter()
                    .map(|(name, r#type)| (name.clone(), r#type.clone()))
                    .collect::<HashMap<_, _>>(),
            );
            bindings.extend(
                self.constant_types
                    .iter()
                    .map(|(n, t)| (n.clone(), t.clone())),
            );
            local.constant_types = bindings.into_iter().collect();
        }
        local.parameter_values =
            if self.shadowed.is_empty() && self.names.is_empty() && self.literals.is_empty() {
                dimensions.parameter_values.clone()
            } else {
                self.parameter_literals(&dimensions.parameter_values).into()
            };
        if !self.shadowed.is_empty() || !self.names.is_empty() {
            local
                .array_parameter_values
                .retain(|name, _| !self.shadowed.contains(name) && !self.names.contains_key(name));
        }
        // Ordinary module items keep the module's function bindings. Rewriting
        // every function body for every item costs O(items * function size).
        if !self.shadowed.is_empty() || !self.names.is_empty() {
            if !dimensions.functions.is_empty() {
                local.functions = Arc::new(self.functions(&dimensions.functions));
            }
            if !dimensions.subroutine_param_names.is_empty() {
                local.subroutine_param_names =
                    Arc::new(self.function_aliases((*dimensions.subroutine_param_names).clone()));
            }
            if !dimensions.subroutine_param_shapes.is_empty() {
                local.subroutine_param_shapes =
                    Arc::new(self.function_aliases((*dimensions.subroutine_param_shapes).clone()));
            }
            if !dimensions.subroutine_directions.is_empty() {
                local.subroutine_directions =
                    Arc::new(self.function_aliases((*dimensions.subroutine_directions).clone()));
            }
            if !dimensions.function_return_types.is_empty() {
                local.function_return_types = self
                    .function_aliases((*dimensions.function_return_types).clone())
                    .into();
            }
        }
        if let Cow::Owned(aliases) = self.type_aliases(&dimensions.type_aliases) {
            local.type_aliases = aliases.into();
        }
        let mut signedness = dimensions.expression_signedness.clone();
        for name in self.shadowed.iter() {
            let protected = format!("{OUTER_BINDING}{name}");
            if let Some(value) = dimensions.get(name) {
                local.insert(protected.clone(), value.clone());
                signedness.insert(protected.clone(), value.signed);
            }
            if let Some(value) = dimensions.const_env.get(name) {
                local.const_env.insert(protected.clone(), *value);
                if let Some(ty) = parameter_type_from_const_env(&dimensions.const_env, name) {
                    insert_parameter_type_markers(&mut local.const_env, &protected, ty);
                }
            }
        }
        for name in self.shadowed.iter() {
            local.remove(name);
            signedness.remove(name);
        }
        local.extend(
            self.parameter_dimensions
                .iter()
                .map(|(name, dims)| (name.clone(), dims.clone())),
        );
        signedness.extend(
            self.parameter_dimensions
                .iter()
                .map(|(name, dimensions)| (name.clone(), dimensions.signed)),
        );
        for (name, qualified) in self.names.iter() {
            if let Some(value) = dimensions.get(qualified) {
                local.insert(name.clone(), value.clone());
                signedness.insert(name.clone(), value.signed);
            }
            // The generate-local name refers to the value of this
            // particular array parameter, just as it does its shape.
            // Instance overrides are frozen before qualification.
            if let Some(value) = dimensions.array_parameter_values.get(qualified) {
                local
                    .array_parameter_values
                    .insert(name.clone(), value.clone());
            }
        }
        for (name, shape) in self.array_shapes.iter() {
            if local.get(name).is_none() {
                local.insert(name.clone(), shape.clone());
                signedness.insert(name.clone(), shape.signed);
            }
            if !local.array_parameter_values.contains_key(name)
                && let Some(text) = parameters::array_parameter_literal(name, &self.env)
            {
                local
                    .array_parameter_values
                    .insert(name.clone(), Expr::Literal(text));
            }
        }
        // Bind the first component of a dotted name in the nearest
        // enclosing scope (IEEE 1800-2023 23.7, 23.8). A missing member
        // of that block never restarts the search further out.
        if let Some(blocks) = &self.nested_blocks {
            for depth in (1..=self.blocks.len()).rev() {
                let path = &self.blocks[..depth];
                let Some(labels) = blocks.get(path) else {
                    continue;
                };
                let scope = path.join(".");
                let prefix: Arc<[String]> = path.into();
                for label in labels {
                    if local.generate_blocks.contains_key(label)
                        || self.names.get(label).is_some_and(|name| {
                            name.strip_prefix(&scope)
                                .is_some_and(|tail| tail.starts_with('.'))
                        })
                    {
                        continue;
                    }
                    local.remove(label);
                    signedness.remove(label);
                    local.generate_blocks.insert(label.clone(), prefix.clone());
                }
            }
        }
        local.expression_signedness = signedness;
        local
    }

    pub fn qualify_function(&self, function: &mut Function) {
        let mut bindings = self.clone();
        for parameter in &function.params {
            bindings.names.remove(&parameter.name);
        }
        if let Some(body) = &mut function.body {
            bindings.expr(body);
        }
    }

    fn functions(&self, functions: &HashMap<String, Function>) -> HashMap<String, Function> {
        let mut functions = functions.clone();
        let mut bindings = self.clone();
        bindings.names = self
            .shadowed
            .iter()
            .map(|name| (name.clone(), format!("{OUTER_BINDING}{name}")))
            .collect::<HashMap<_, _>>()
            .into();
        for function in functions.values_mut() {
            bindings.qualify_function(function);
        }
        self.function_aliases(functions)
    }

    fn function_aliases<T: Clone>(&self, mut functions: HashMap<String, T>) -> HashMap<String, T> {
        // Keep definition-site calls to hidden module functions available to the
        // inliner, then expose only the functions visible in this lexical scope.
        for name in self.shadowed.iter() {
            if let Some(function) = functions.remove(name) {
                functions.insert(format!("{OUTER_BINDING}{name}"), function);
            }
        }
        for (name, qualified) in self.names.iter() {
            if let Some(function) = functions.get(qualified).cloned() {
                functions.insert(name.clone(), function);
            }
        }
        functions
    }

    pub fn expr(&self, expr: &mut Expr) {
        match expr {
            Expr::Ident(name) => self.qualify_name(name),
            Expr::Literal(_) => {}
            Expr::Select { expr, msb, lsb, .. } => {
                self.expr(expr);
                self.constant(msb);
                self.constant(lsb);
            }
            Expr::Concat(parts) => parts.iter_mut().for_each(|e| self.expr(e)),
            Expr::RepeatConcat { count, parts } => {
                self.constant(count);
                parts.iter_mut().for_each(|e| self.expr(e));
            }
            Expr::Resize { expr, .. } => self.expr(expr),
            Expr::Unary { expr, .. } => self.expr(expr),
            Expr::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                self.expr(condition);
                self.expr(then_expr);
                self.expr(else_expr);
            }
            Expr::Inside { expr, items } => {
                self.expr(expr);
                for item in items {
                    match item {
                        InsideItem::Value(value) => self.expr(value),
                        InsideItem::Range { low, high } => {
                            self.expr(low);
                            self.expr(high);
                        }
                    }
                }
            }
            Expr::Call { callee, args, .. } => {
                if let Callee::Subroutine(name) = callee {
                    self.qualify_name(name);
                }
                args.iter_mut().flatten().for_each(|e| self.expr(e));
            }
        }
    }

    fn constant(&self, expr: &mut ConstExpr) {
        match expr {
            ConstExpr::Ident(name) => self.qualify_name(name),
            ConstExpr::Literal(_) => {}
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                self.constant(expr);
                self.constant(msb);
                self.constant(lsb);
            }
            ConstExpr::Select { expr, bit } => {
                self.constant(expr);
                self.constant(bit);
            }
            ConstExpr::Function { callee, args, .. } => {
                if let Callee::Subroutine(name) = callee {
                    self.qualify_name(name);
                }
                args.iter_mut().for_each(|e| self.constant(e));
            }
            ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => self.constant(expr),
            ConstExpr::Binary { left, right, .. } => {
                self.constant(left);
                self.constant(right);
            }
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                self.constant(condition);
                self.constant(then_expr);
                self.constant(else_expr);
            }
        }
    }

    pub fn assignment(&self, assignment: &mut Assignment) {
        self.lvalue(&mut assignment.lhs);
        self.expr(&mut assignment.rhs);
    }

    pub fn lvalue(&self, lvalue: &mut LValue) {
        match lvalue {
            LValue::Object { .. } => lowered_object(),
            LValue::Ident(name) => self.qualify_name(name),
            LValue::Select {
                name,
                msb,
                lsb,
                array_slice_width,
                window,
                ..
            } => {
                self.qualify_name(name);
                self.constant(msb);
                self.constant(lsb);
                if let Some(width) = array_slice_width {
                    self.constant(width);
                }
                // The position of a run-time element names the index.
                if let Some(at) = window.as_mut().and_then(|window| window.at.as_mut()) {
                    self.constant(at);
                }
            }
        }
    }
}

#[derive(Clone, Default)]
struct Scope {
    imported: Arc<scope::ScopeSymbols>,
    path: String,
    /// The blocks of `path`, outermost first.
    blocks: Vec<String>,
    unnamed_scope_len: usize,
    indices_only: bool,
    env: SharedEnv,
    literals: SharedMap<Expr>,
    // An iteration inherits its surrounding declarations until it binds one of its own.
    parameters: Arc<Vec<Parameter>>,
    array_shapes: SharedMap<VariableDimensions>,
    dimension_source: std::sync::Weak<Vec<Parameter>>,
    parameter_dimensions: Arc<VariablePackedDimensions>,
    qualified_types: SharedAliases,
    constant_types: SharedMap<semantic_types::ConstantType>,
    names: SharedMap<String>,
    imports: SharedMap<String>,
    shadowed: Arc<HashSet<String>>,
}

impl Scope {
    // Each iteration starts with its parent's declarations. Only a real
    // shadowing declaration should detach this list and its packed shapes.
    fn hide_parameter(&mut self, name: &str) {
        if self
            .parameters
            .iter()
            .any(|parameter| parameter.name() == name)
        {
            Arc::make_mut(&mut self.parameters).retain(|p| p.name() != name);
        }
    }

    /// Give later declarations and nested generate conditions the
    /// constants of an array of this block, including an array copied
    /// from an enclosing scope (6.20.2, 27.2).
    fn array_constants(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        aliases: &TypeAliases,
        module_aliases: &TypeAliases,
        name: &str,
        parameter: &celox_sv_syntax::Parameter,
    ) -> Converted<()> {
        let Some(root) = parameters::ownership::default(parameter) else {
            return Ok(());
        };
        let mut dims =
            PackedDimensions::new(Arc::clone(&self.parameter_dimensions), &self.env, aliases);
        dims.parameter_values = self.literals.clone();
        // Package and compilation-unit arrays have both a declared
        // shape and a value. Import them before selecting which nested
        // blocks to elaborate (26.3, 27.5).
        dims.array_parameter_values.extend(
            self.imported
                .array_parameter_values()
                .filter(|(name, _)| !self.shadowed.contains(name)),
        );
        for signal in &self.imported.signals {
            if dims.array_parameter_values.contains_key(signal.name()) {
                dims.insert(
                    signal.name().to_string(),
                    procedural::dimensions_from_type(signal.r#type()),
                );
            }
        }
        for (local, target) in self.block_imports().bindings() {
            if let Some(value) = dims.array_parameter_values.get(target).cloned()
                && let Some(shape) = dims.get(target).cloned()
            {
                dims.array_parameter_values.insert(local.clone(), value);
                dims.insert(local.clone(), shape);
            }
        }
        let mut inherited = HashSet::default();
        for source in native_expression_dependencies(root, tree.declarations()) {
            let Some(text) = parameters::array_parameter_literal(&source, &self.env) else {
                continue;
            };
            dims.array_parameter_values
                .insert(source.clone(), Expr::Literal(text));
            if let Some(shape) = self.array_shapes.get(&source) {
                dims.insert(source, shape.clone());
            } else {
                inherited.insert(source);
            }
        }
        if !inherited.is_empty() {
            for array in array_parameters::array_parameters_from_scope(
                tree,
                session,
                &self.env,
                module_aliases,
                &self.parameters,
            )? {
                let source = array.signal.name();
                if inherited.contains(source) {
                    dims.insert(
                        source.to_string(),
                        procedural::dimensions_from_type(array.signal.r#type()),
                    );
                }
            }
        }
        if let Some((Some(elements), shape)) =
            array_parameters::constant_elements_and_shape(parameter, tree, session, &dims)
        {
            let members = parameters::element_member_markers(
                &tree.functions,
                &self.env,
                name,
                &shape.members,
            );
            self.array_shapes.insert(name.to_owned(), shape);
            self.env.extend(
                parameters::element_markers(name, &elements)
                    .into_iter()
                    .chain(members),
            );
        }
        Ok(())
    }

    /// Populate `array_shapes` for any enclosing module-level array parameter
    /// referenced by a generate-local parameter initializer so constant casts
    /// and selects can resolve its layout alongside its element constants.
    fn ensure_inherited_array_shapes(
        &mut self,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        module_aliases: &TypeAliases,
        parameters: &[&celox_sv_syntax::Parameter],
    ) -> Converted<()> {
        let mut inherited = HashSet::default();
        for parameter in parameters {
            let Some(root) = parameters::ownership::default(parameter) else {
                continue;
            };
            for source in native_expression_dependencies(root, tree.declarations()) {
                if !self.array_shapes.contains_key(&source)
                    && parameters::array_parameter_literal(&source, &self.env).is_some()
                {
                    inherited.insert(source);
                }
            }
        }
        if !inherited.is_empty() {
            for array in array_parameters::array_parameters_from_scope(
                tree,
                session,
                &self.env,
                module_aliases,
                &self.parameters,
            )? {
                let source = array.signal.name();
                if inherited.contains(source) {
                    self.array_shapes.insert(
                        source.to_string(),
                        procedural::dimensions_from_type(array.signal.r#type()),
                    );
                }
            }
        }
        Ok(())
    }

    fn refresh_parameter_dimensions(&mut self) {
        // Arc::make_mut detaches weak pointers even for a single owner.
        // A matching identity therefore covers the exact declaration list
        // used for the snapshot, including types of shadowed parameters.
        let source = Arc::downgrade(&self.parameters);
        if !self.dimension_source.ptr_eq(&source) {
            self.parameter_dimensions = Arc::new(parameter_packed_dimensions(&self.parameters));
            self.dimension_source = source;
        }
    }

    fn type_aliases<'m>(&self, aliases: &'m TypeAliases) -> Cow<'m, TypeAliases> {
        if self.qualified_types.is_empty() {
            return self.block_imports().type_aliases(aliases);
        }
        let mut all = aliases.clone();
        all.extend(
            self.qualified_types
                .iter()
                .map(|(name, ty)| (name.clone(), ty.clone())),
        );
        Cow::Owned(self.block_imports().type_aliases(&all).into_owned())
    }

    fn block_imports(&self) -> BlockImports<'_> {
        BlockImports {
            names: &self.names,
            imports: &self.imports,
            shadowed: &self.shadowed,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct ElaboratedItems {
    // All collectors of a memoized scope read the same elaboration.
    pub items: Arc<[Item]>,
    pub parameters: crate::ir::GeneratedParameterLiterals,
    // No retained literals distinguish a full walk from a subroutine walk.
    numeric_only: bool,
    // An earlier walk can share these parameters if their binding did
    // not consume any call sites. Keep the original declaration order.
    bound: Option<Arc<Vec<Parameter>>>,
}

type NestedBlocks = HashMap<Vec<String>, HashSet<String>>;

struct Elaborator<'a, 'b> {
    /// The context of the scope being elaborated, whose constant functions
    /// change with the imports of each generate block.
    tree: AnalysisContext<'a>,
    session: &'b mut Session,
    module_aliases: &'b TypeAliases,
    /// The type aliases of the scope being elaborated.
    aliases: Cow<'b, TypeAliases>,
    remaining: usize,
    functions: HashMap<String, Function>,
    items: Vec<Item>,
    scopes: crate::ir::GenerateScopes,
    nested_blocks: NestedBlocks,
    keep_parameters: bool,
}

/// Elaborations of the module being analyzed, see [`memoize`].
pub(super) type Memo = memo::State;

pub(super) fn items(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Result<Arc<[Item]>, AnalyzerError> {
    Ok(items_and_parameters(tree, session, env, aliases, None)?.items)
}

pub(super) fn items_and_parameters(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    fixed: Option<&[Parameter]>,
) -> Result<ElaboratedItems, AnalyzerError> {
    items_with_literal_use(tree, session, env, aliases, LiteralUse::All, fixed)
}

/// Elaborate the same scopes and diagnostics, retaining module parameter
/// literals needed by subroutines, declarations and generate constructs.
pub(super) fn subroutine_items(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
) -> Result<Arc<[Item]>, AnalyzerError> {
    Ok(items_with_literal_use(
        tree,
        session,
        env,
        aliases,
        if tree.root_subroutines {
            LiteralUse::RootSubroutines
        } else {
            LiteralUse::Subroutines
        },
        None,
    )?
    .items)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LiteralUse {
    All,
    Subroutines,
    RootSubroutines,
}

fn items_with_literal_use(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    literal_use: LiteralUse,
    fixed: Option<&[Parameter]>,
) -> Result<ElaboratedItems, AnalyzerError> {
    memo::items(
        tree,
        session,
        env,
        aliases,
        literal_use,
        |session, bound| {
            let fixed = fixed.map(|v| Arc::new(v.to_vec())).or(bound);
            elaborate(tree, session, env, aliases, literal_use, fixed)
        },
    )
}

/// These root items are all emitted directly by `item_job`: none can
/// introduce a nested scope, select another item, or declare a parameter.
pub(super) fn flat_without_parameters(tree: &AnalysisContext<'_>) -> bool {
    flat_items(tree, false)
}

// The root parameter bindings are already installed when elaborating
// items. An item_job at this level only pushes the declaration. Callers
// that would skip binding array parameters must still exclude it.
fn flat_items(tree: &AnalysisContext<'_>, allow_parameters: bool) -> bool {
    use celox_sv_syntax::BodyItemKind;
    tree.scope_handle()
        .unit(tree.declarations())
        .is_some_and(|unit| {
            (allow_parameters || unit.parameters.as_ref().is_none_or(Vec::is_empty))
                && unit.items.iter().all(|&id| {
                    let kind = &tree.declarations().body_item(id).kind;
                    (allow_parameters && matches!(kind, BodyItemKind::Parameter(_)))
                        || matches!(
                            kind,
                            BodyItemKind::Data(_)
                                | BodyItemKind::Net(_)
                                | BodyItemKind::Instance(_)
                                | BodyItemKind::Assign(_)
                                | BodyItemKind::LogicGate(_)
                                | BodyItemKind::Procedure(_)
                                | BodyItemKind::Subroutine(_)
                                | BodyItemKind::TypeAlias(_)
                                | BodyItemKind::Time(_)
                        )
                })
        })
}

fn elaborate(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    literal_use: LiteralUse,
    fixed: Option<Arc<Vec<Parameter>>>,
) -> Result<ElaboratedItems, AnalyzerError> {
    let site = session.next_call_site;
    let parameters = if let Some(fixed) = fixed {
        fixed
    } else {
        Arc::new(parameters_from_scope(
            tree,
            session,
            aliases,
            env,
            &tree.parameter_overrides,
        )?)
    };
    let bound =
        (site == session.next_call_site && !parameters.is_empty()).then(|| parameters.clone());
    let flat = flat_items(tree, true);
    let needs_functions = !flat && elaboration::needs_functions(tree)?;
    // Literal bindings for numeric parameters are dropped below. When no
    // generate control needs a function, nothing reads them before that.
    let numeric_only = !needs_functions && parameters.iter().all(|p| env.contains_key(p.name()));
    let mut literals = if parameters.is_empty() || numeric_only {
        HashMap::default()
    } else {
        let references = parameter_literal_references(tree, literal_use)?;
        parameters::parameter_value_env_for_references(tree, session, &parameters, env, &references)
    };
    let functions = if needs_functions {
        module_constant_functions(tree, session, env, aliases, &literals)?
    } else {
        HashMap::default()
    };
    // Numeric values and their type markers are already carried by `env`.
    literals.retain(|name, _| !env.contains_key(name));
    let mut scope = Scope {
        imported: scope::imported(tree),
        env: env.clone().into(),
        literals: literals.into(),
        parameters,
        ..Scope::default()
    };
    scope.refresh_parameter_dimensions();
    let mut elaborator = Elaborator {
        tree: tree.clone(),
        session,
        module_aliases: aliases,
        aliases: Cow::Borrowed(aliases),
        remaining: MAX_GENERATE_LOOP_EXPANSION,
        functions,
        items: Vec::new(),
        scopes: Default::default(),
        nested_blocks: Default::default(),
        keep_parameters: literal_use == LiteralUse::All,
    };
    let is_package = tree
        .scope_handle()
        .unit(tree.declarations())
        .is_none_or(|unit| unit.kind == celox_sv_syntax::UnitKind::Package);
    if is_package || flat {
        let ids = tree.body_membership()?;
        elaborator.items.reserve(ids.len());
        for id in ids {
            elaborator.push(id, &scope);
        }
    } else {
        elaborator.elaborate_root(scope, literal_use)?;
    }
    Ok(ElaboratedItems {
        items: elaborator.items.into(),
        parameters: Arc::new(elaborator.scopes),
        numeric_only,
        bound,
    })
}

fn parameter_literal_references(
    tree: &AnalysisContext<'_>,
    literal_use: LiteralUse,
) -> Converted<HashSet<String>> {
    use celox_sv_syntax::{BodyItemKind, ExprKind, LocalDeclaration, StatementKind};
    let native = tree.declarations();
    let mut ranges = Vec::new();
    for id in tree.body_membership()? {
        let item = native.body_item(id);
        // Scalar initializers are already represented by the parameter binding
        // environment. Array defaults are lowered later and still need literals.
        if let BodyItemKind::Parameter(id) = item.kind
            && !native
                .parameter_declaration(id)
                .parameters
                .iter()
                .any(|parameter| array_parameters::is_array_parameter(parameter, native))
        {
            continue;
        }
        if matches!(
            literal_use,
            LiteralUse::Subroutines | LiteralUse::RootSubroutines
        ) {
            match item.kind {
                BodyItemKind::Assign(_) => continue,
                BodyItemKind::Procedure(id)
                    if !native.procedure(id).authored_statements.iter().any(|id| {
                        matches!(
                            native.statement(*id).kind,
                            StatementKind::Declaration(
                                LocalDeclaration::Variables(_)
                                    | LocalDeclaration::Constructed(_)
                                    | LocalDeclaration::Unconverted(_)
                            )
                        )
                    }) =>
                {
                    continue;
                }
                _ => {}
            }
        }
        // Generate containers retain all authored branches here; elaboration
        // decides active execution separately. Arena nodes preserve escaped names.
        ranges.push(item.tokens);
    }
    let mut references = HashSet::default();
    let scope = crate::source_tree::Ranges::new(ranges.iter().copied());
    for id in tree.spans().expressions.within(&ranges) {
        let expression = native.expression(id);
        if !scope.contains(expression.tokens) {
            continue;
        }
        if let ExprKind::Name(name) | ExprKind::Member { name, .. } = &expression.kind {
            references.insert(name.spelling.clone());
        }
    }
    Ok(references)
}

impl<'a> Elaborator<'a, '_> {
    /// A constant expression in this scope, or `None` when it has no
    /// constant value Celox can determine.
    fn expression(
        &mut self,
        root: ExprId,
        scope: &Scope,
    ) -> Result<Option<ConstExpr>, AnalyzerError> {
        // A select of a parameter names indices of its declared range,
        // which may be ascending (IEEE 1800-2023 7.4.1, 11.5.1).
        let mut parameters = PackedDimensions::new(
            Arc::clone(&scope.parameter_dimensions),
            &scope.env,
            &*self.aliases,
        );
        // A parameter wider than the numeric environment holds is known by
        // its literal, which a select of it reads, such as of an element of
        // a member of a packed structure (IEEE 1800-2023 11.2.1).
        parameters.parameter_values = scope.literals.clone();
        let Some(expr) = constant_binding::bind(root, &self.tree, self.session, &parameters)?
        else {
            return Ok(None);
        };
        let dimensions = PackedDimensions {
            const_env: scope.env.clone(),
            ..PackedDimensions::default()
        };
        let Some(mut expr) = expr_to_index_const(
            &self.tree,
            self.session,
            substitute_expr_idents(const_expr_to_expr(expr), &scope.literals),
            &dimensions,
        ) else {
            return Ok(None);
        };
        Ok(
            Self::expand_constant_calls(
                &self.functions,
                &self.tree,
                self.session,
                &mut expr,
                scope,
            )
            .map(|()| expr),
        )
    }

    fn expand_constant_calls(
        functions: &HashMap<String, Function>,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        expr: &mut ConstExpr,
        scope: &Scope,
    ) -> Option<()> {
        match expr {
            ConstExpr::Function { callee, args, .. } => {
                for arg in args {
                    Self::expand_constant_calls(functions, tree, session, arg, scope)?;
                }
                // A block import binds the call to the qualified declaration,
                // which the installed constant functions evaluate.
                if let Callee::Subroutine(name) = callee
                    && let Some(target) = scope
                        .block_imports()
                        .bindings()
                        .find_map(|(imported, target)| (imported == name).then_some(target))
                {
                    *name = target.clone();
                }
                if let Callee::Subroutine(name) = callee
                    && functions.contains_key(name)
                {
                    if scope.shadowed.contains(name) {
                        return None;
                    }
                    let signedness: HashMap<_, _> = parameter_types_from_const_env(&scope.env)
                        .into_iter()
                        .map(|(name, ty)| (name, ty.signed))
                        .collect();
                    let expanded = expand_expr_calls(
                        const_expr_to_expr(expr.clone()),
                        functions,
                        &signedness,
                        0,
                        true,
                    );
                    let expanded =
                        simplify_constant_mux_conditions(tree, session, expanded, &scope.env);
                    let folded = fold_const_integral_expr_preserving_mask(
                        tree, session, expanded, &scope.env,
                    );
                    // Fold only the call: surrounding case arithmetic still needs
                    // the common comparison width, while function results are self-determined.
                    *expr = expr_to_const(session, folded)?;
                }
            }
            ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
                Self::expand_constant_calls(functions, tree, session, expr, scope)?
            }
            ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                Self::expand_constant_calls(functions, tree, session, expr, scope)?;
                Self::expand_constant_calls(functions, tree, session, msb, scope)?;
                Self::expand_constant_calls(functions, tree, session, lsb, scope)?;
            }
            ConstExpr::Select { expr, bit } => {
                Self::expand_constant_calls(functions, tree, session, expr, scope)?;
                Self::expand_constant_calls(functions, tree, session, bit, scope)?;
            }
            ConstExpr::Binary { left, right, .. } => {
                Self::expand_constant_calls(functions, tree, session, left, scope)?;
                Self::expand_constant_calls(functions, tree, session, right, scope)?;
            }
            ConstExpr::Mux {
                condition,
                then_expr,
                else_expr,
            } => {
                Self::expand_constant_calls(functions, tree, session, condition, scope)?;
                Self::expand_constant_calls(functions, tree, session, then_expr, scope)?;
                Self::expand_constant_calls(functions, tree, session, else_expr, scope)?;
            }
            ConstExpr::Ident(_) | ConstExpr::Literal(_) => {}
        }
        Some(())
    }

    fn value(&mut self, root: ExprId, scope: &Scope, detail: &str) -> Result<i128, AnalyzerError> {
        self.expression(root, scope)?
            .and_then(|expr| eval_ast_const_expr(&self.tree.functions, &expr, &scope.env))
            .ok_or_else(|| AnalyzerError::Unsupported(detail.to_string()))
    }

    fn condition(
        &mut self,
        root: ExprId,
        scope: &Scope,
        detail: &str,
    ) -> Result<bool, AnalyzerError> {
        let expr = self.expression(root, scope)?;
        self.condition_value(expr.as_ref(), scope, detail)
    }
    fn condition_value(
        &self,
        expr: Option<&ConstExpr>,
        scope: &Scope,
        detail: &str,
    ) -> Result<bool, AnalyzerError> {
        let lookup = |name: &str| {
            parameter_type_from_const_env(&scope.env, name).map(|ty| (ty.width, ty.signed))
        };
        expr.and_then(|expr| {
            // Preserve four-state truth first (IEEE 1800-2023 12.4).
            // The numeric interpreter additionally handles user functions
            // kept symbolic for declaration-contract specialization.
            typecheck::eval_const_integral_literal_with_lookup(expr, &*scope.env, &lookup)
                .map(|literal| typecheck::integral_literal_truth(&literal) == Some(true))
                .or_else(|| {
                    typecheck::eval_const_expr_with_types_in_env(
                        expr,
                        &const_functions::Environment {
                            constants: &*scope.env,
                            functions: &self.tree.functions,
                        },
                        &lookup,
                    )
                    .map(|value| value != 0)
                })
        })
        .ok_or_else(|| AnalyzerError::Unsupported(detail.to_string()))
    }

    fn push(&mut self, id: celox_sv_syntax::BodyItemId, scope: &Scope) {
        self.items.push(Item {
            indices_only: scope.indices_only,
            imported: scope::imported(&self.tree),
            id,
            env: scope.env.clone(),
            literals: scope.literals.clone(),
            parameter_dimensions: scope.parameter_dimensions.clone(),
            array_shapes: scope.array_shapes.clone(),
            qualified_types: scope.qualified_types.clone(),
            constant_types: scope.constant_types.clone(),
            names: scope.names.clone(),
            imports: scope.imports.clone(),
            shadowed: scope.shadowed.clone(),
            scope: scope.path.clone(),
            blocks: scope.blocks.clone().into(),
            unnamed_scope_len: scope.unnamed_scope_len,
            nested_blocks: None,
        });
    }

    fn constants_and_signal_types(
        &mut self,
        children: &[celox_sv_syntax::BodyItemId],
        scope: &mut Scope,
        declared: &mut HashSet<String>,
    ) -> Result<(), AnalyzerError> {
        use celox_sv_syntax::{BodyItemKind, DataDeclaration, ParameterKind};
        let native = self.tree.declarations();
        let mut signal_declarations = Vec::new();
        for id in children {
            let mut instance = false;
            let (data_type, variables): (_, Vec<_>) = match native.body_item(*id).kind {
                BodyItemKind::Data(id) => match native.data_declaration(id) {
                    DataDeclaration::Variables(value) | DataDeclaration::Constructed(value) => (
                        Some(value.data_type),
                        value
                            .variables
                            .iter()
                            .map(|variable| (&variable.name, variable.dimensions.as_slice()))
                            .collect(),
                    ),
                    DataDeclaration::Unconverted(_) => continue,
                },
                BodyItemKind::Net(id) => {
                    let value = native.net_declaration(id);
                    (
                        Some(value.data_type),
                        value
                            .variables
                            .iter()
                            .map(|variable| (&variable.name, variable.dimensions.as_slice()))
                            .collect(),
                    )
                }
                BodyItemKind::Instance(id) => {
                    let value = native.instantiation(id);
                    // An instantiation may turn out to declare variables of
                    // a typedef. Only those declarations need signal shapes.
                    instance = !self
                        .aliases
                        .contains_key(&instances::normalize_identifier(&value.name.spelling));
                    (
                        None,
                        value
                            .instances
                            .iter()
                            .map(|variable| (&variable.name, variable.dimensions.as_slice()))
                            .collect(),
                    )
                }
                _ => continue,
            };
            let shared_dependencies = data_type
                .map(|id| native_type_dependencies(id, native))
                .unwrap_or_default();
            for (name, dimensions) in variables {
                let name = instances::normalize_identifier(&name.spelling);
                if !declared.insert(name.clone()) {
                    return Err(unsupported(format!(
                        "duplicate generate-local declaration `{name}`"
                    )));
                }
                scope.constant_types.remove(&name);
                for key in [
                    name.clone(),
                    parameter_marker(&name),
                    parameters::unbounded_parameter_marker(&name),
                    local_parameter_marker(&name),
                    enum_marker(&name),
                    parameter_width_marker(&name),
                    parameter_signed_marker(&name),
                    parameter_rank_marker(&name),
                    variable_bits_marker(&name),
                    variable_size_marker(&name),
                    variable_signed_marker(&name),
                    variable_unpacked_dimensions_marker(&name),
                    variable_dimensions_marker(&name),
                ]
                .into_iter()
                .chain(parameters::member_keys(&name, &scope.env))
                .chain(parameters::element_keys(&name, &scope.env))
                {
                    scope.env.remove(&key);
                }
                scope.literals.remove(&name);
                if instance {
                    // The local instance hides an outer variable even though
                    // the instance itself has no signal shape (23.9, 27.3).
                    scope.names.remove(&name);
                    scope.hide_parameter(&name);
                    Arc::make_mut(&mut scope.shadowed).insert(name);
                    continue;
                }
                let mut dependencies = shared_dependencies.clone();
                dependencies.extend(native_dimension_dependencies(dimensions, native));
                signal_declarations.push((name, *id, dependencies));
            }
        }
        let mut pending = Vec::new();
        let mut parameter_names = HashSet::default();
        for id in children {
            let BodyItemKind::Parameter(declaration) = native.body_item(*id).kind else {
                continue;
            };
            let assignments = &native.parameter_declaration(declaration).parameters;
            let single = assignments.len() == 1;
            for assignment in assignments {
                let ParameterKind::Value {
                    data_type, default, ..
                } = assignment.kind
                else {
                    return Err(unsupported("generate-local type parameter"));
                };
                let name = instances::normalize_identifier(&assignment.name.spelling);
                if !declared.insert(name.clone()) {
                    return Err(unsupported(format!(
                        "duplicate generate-local declaration `{name}`"
                    )));
                }
                parameter_names.insert(name.clone());
                let mut dependencies = native_type_dependencies(data_type, native);
                if let Some(root) = default {
                    dependencies.extend(native_expression_dependencies(root, native));
                }
                scope.constant_types.remove(&name);
                for key in [
                    name.clone(),
                    parameter_marker(&name),
                    parameters::unbounded_parameter_marker(&name),
                    local_parameter_marker(&name),
                    enum_marker(&name),
                    parameter_width_marker(&name),
                    parameter_signed_marker(&name),
                    parameter_rank_marker(&name),
                    variable_bits_marker(&name),
                    variable_size_marker(&name),
                    variable_signed_marker(&name),
                    variable_unpacked_dimensions_marker(&name),
                    variable_dimensions_marker(&name),
                ]
                .into_iter()
                .chain(parameters::member_keys(&name, &scope.env))
                .chain(parameters::element_keys(&name, &scope.env))
                {
                    scope.env.remove(&key);
                }
                scope.literals.remove(&name);
                scope.hide_parameter(&name);
                scope.array_shapes.remove(&name);
                scope.names.remove(&name);
                Arc::make_mut(&mut scope.shadowed).insert(name.clone());
                pending.push((name, *id, dependencies, single));
            }
        }
        // Signal dimensions and localparams can depend on each other. Preserve
        // signal-first/source-order priority, but build local dependency edges
        // once rather than rescanning all unresolved declarations after each bind.
        let signal_count = signal_declarations.len();
        let mut order = DependencyOrder::new(
            signal_declarations
                .iter()
                .map(|(name, _, deps)| (name.as_str(), deps))
                .chain(
                    pending
                        .iter()
                        .map(|(name, _, deps, _)| (name.as_str(), deps)),
                ),
        );
        let mut signal_declarations: Vec<_> = signal_declarations.into_iter().map(Some).collect();
        let mut pending: Vec<_> = pending.into_iter().map(Some).collect();
        while !order.is_complete() {
            let index = order.pop_ready().ok_or_else(|| {
                AnalyzerError::Unsupported("cyclic generate-local parameter dependency".to_string())
            })?;
            if index < signal_count {
                let (name, id, _) = signal_declarations[index]
                    .take()
                    .expect("ready signal is unbound");
                let mut signals = Vec::new();
                signals_from_body_item(
                    id,
                    &self.tree,
                    self.session,
                    &self.aliases,
                    None,
                    &scope.env,
                    Some(&name),
                    &mut signals,
                )?;
                // Validate before exporting this type: a symbolic bound must
                // never reach IR resolution with a same-named outer number.
                for signal in &signals {
                    let ty = signal.r#type();
                    for bound in ty
                        .packed_ranges()
                        .iter()
                        .flat_map(|r| [r.left(), r.right()])
                        .chain(
                            ty.unpacked_ranges()
                                .iter()
                                .flat_map(|r| [r.left(), r.right()]),
                        )
                    {
                        if parameters::contains_unbounded_operand(bound, &scope.env)
                            && eval_ast_const_expr(&self.tree.functions, bound, &scope.env)
                                .is_none()
                        {
                            return Err(AnalyzerError::Unsupported(
                                "numeric use of unbounded parameter in generate signal range"
                                    .into(),
                            ));
                        }
                    }
                }
                extend_const_env_with_variable_types(
                    &self.tree.functions,
                    &mut scope.env,
                    signals
                        .iter()
                        .map(|signal| (signal.name(), signal.r#type())),
                );
            } else {
                if pending[index - signal_count]
                    .as_ref()
                    .is_some_and(|(_, _, _, single)| *single)
                {
                    // Reuse the declaration-order prefix while parameters remain
                    // consecutive in the original priority order. Signals can
                    // publish new type metadata; grouped declarations temporarily
                    // bind siblings. Either ends this run before rebuilding it.
                    let base = scope.env.clone();
                    let mut environment = parameters::ParameterEnvironment::new(
                        &self.tree,
                        self.session,
                        &scope.parameters,
                        &base,
                        &pending
                            .iter()
                            .flatten()
                            .map(|(name, _, _, _)| name.clone())
                            .collect::<Vec<_>>(),
                    );
                    environment.seed_arrays(scope.array_shapes.iter(), &base);
                    let mut types = parameter_types_from_const_env(&base);
                    let mut next = index;
                    loop {
                        let (name, id, _, _) = pending[next - signal_count]
                            .take()
                            .expect("ready parameter is unbound");
                        let authored = parameters::ownership::body(id, &self.tree)?;
                        let before_shapes = scope.array_shapes.len();
                        scope.ensure_inherited_array_shapes(
                            &self.tree,
                            self.session,
                            self.module_aliases,
                            &authored,
                        )?;
                        if scope.array_shapes.len() != before_shapes {
                            environment.seed_arrays(scope.array_shapes.iter(), &base);
                        }
                        let inherited_count = scope.parameters.len();
                        parameters::parameters_from_native_with_environment(
                            &authored,
                            &self.tree,
                            self.session,
                            Arc::make_mut(&mut scope.parameters),
                            true,
                            &base,
                            &self.aliases,
                            &HashMap::default(),
                            &mut environment,
                        )?;
                        let Some(parameter) = scope
                            .parameters
                            .get(inherited_count)
                            .filter(|parameter| parameter.name() == name)
                            .cloned()
                        else {
                            self.local_array_parameter(scope, &name, id)?;
                            order.complete(next);
                            // Resume with the array's element constants.
                            break;
                        };
                        constants::bind_generate_parameter_with_types(
                            &self.tree,
                            self.session,
                            parameter,
                            &mut scope.env,
                            &mut scope.literals,
                            &mut types,
                        );
                        order.complete(next);
                        let Some(ready) = order.peek_ready().filter(|ready| {
                            *ready >= signal_count
                                && pending[*ready - signal_count]
                                    .as_ref()
                                    .is_some_and(|(_, _, _, single)| *single)
                        }) else {
                            break;
                        };
                        next = order
                            .pop_ready()
                            .expect("the ready frontier was just inspected");
                        debug_assert_eq!(next, ready);
                    }
                    continue;
                }
                let (name, id, _, _) = pending[index - signal_count]
                    .take()
                    .expect("ready parameter is unbound");
                // The declaration may contain siblings. Temporarily append all
                // of them for the existing lowering semantics, then keep only
                // this scheduled parameter, without cloning the inherited prefix.
                let authored = parameters::ownership::body(id, &self.tree)?;
                scope.ensure_inherited_array_shapes(
                    &self.tree,
                    self.session,
                    self.module_aliases,
                    &authored,
                )?;
                let base = scope.env.clone();
                let mut environment = parameters::ParameterEnvironment::new(
                    &self.tree,
                    self.session,
                    &scope.parameters,
                    &base,
                    &authored
                        .iter()
                        .map(|parameter| instances::normalize_identifier(&parameter.name.spelling))
                        .collect::<Vec<_>>(),
                );
                environment.seed_arrays(scope.array_shapes.iter(), &base);
                let inherited_count = scope.parameters.len();
                parameters::parameters_from_native_with_environment(
                    &authored,
                    &self.tree,
                    self.session,
                    Arc::make_mut(&mut scope.parameters),
                    true,
                    &base,
                    &self.aliases,
                    &HashMap::default(),
                    &mut environment,
                )?;
                let Some(parameter) = Arc::make_mut(&mut scope.parameters)
                    .drain(inherited_count..)
                    .find(|parameter| parameter.name() == name)
                else {
                    self.local_array_parameter(scope, &name, id)?;
                    order.complete(index);
                    continue;
                };
                Arc::make_mut(&mut scope.parameters).push(parameter.clone());
                bind_generate_parameter(
                    &self.tree,
                    self.session,
                    parameter,
                    &mut scope.env,
                    &mut scope.literals,
                );
            }
            order.complete(index);
        }
        scope.refresh_parameter_dimensions();
        for parameter in scope
            .parameters
            .iter()
            .filter(|p| parameter_names.contains(p.name()))
        {
            scope.constant_types.remove(parameter.name());
            if let Some(ty) = &parameter.semantic_type {
                scope
                    .constant_types
                    .insert(parameter.name().into(), ty.clone());
                scope.constant_types.insert(
                    format!("{}.{}", scope.path, scope_component(parameter.name())),
                    ty.clone(),
                );
            }
        }
        Ok(())
    }

    /// Name the unpacked array parameter `name` that declaration `id` of the
    /// block declares, which is a constant variable of the block rather than
    /// a parameter value (see [`array_parameters`]): its name in the block is
    /// that of the variable, qualified by the block.
    fn local_array_parameter(
        &mut self,
        scope: &mut Scope,
        name: &str,
        id: celox_sv_syntax::BodyItemId,
    ) -> Result<(), AnalyzerError> {
        let authored = parameters::ownership::body(id, &self.tree)?;
        let parameter = authored
            .iter()
            .find(|parameter| instances::normalize_identifier(&parameter.name.spelling) == name);
        if let Some(parameter) = parameter
            && array_parameters::uses_signal_representation(
                parameter,
                &self.tree,
                self.session,
                &scope.env,
                &self.aliases,
            )?
        {
            scope.array_constants(
                &self.tree,
                self.session,
                &self.aliases,
                self.module_aliases,
                name,
                parameter,
            )?;
            scope.names.insert(
                name.to_string(),
                format!("{}.{}", scope.path, scope_component(name)),
            );
            return Ok(());
        }
        Err(AnalyzerError::Unsupported(format!(
            "generate-local parameter `{name}`"
        )))
    }

    fn prepare_block_contents(
        &mut self,
        children: &[celox_sv_syntax::BodyItemId],
        mut scope: Scope,
        index: Option<(&str, i128)>,
    ) -> Result<Scope, AnalyzerError> {
        // Bind all declarations before lowering expressions, including forward references.
        let mut declared = HashSet::default();
        if let Some((genvar, value)) = index {
            scope.constant_types.remove(genvar);
            // loop_scope already removed all inherited variable and
            // element markers. Only an intervening block binding could
            // have introduced another variable with this name.
            if !scope.indices_only {
                forget_variable(&mut scope.env, genvar);
            }
            // The implicit localparam in each loop body (IEEE 1800-2023 27.4)
            // must override inherited literals during expression substitution.
            // Mark it as a bounded value parameter for queries such as $isunbounded.
            scope
                .env
                .insert(parameters::unbounded_parameter_marker(genvar), 0);
            scope.literals.insert(
                genvar.to_string(),
                Expr::Literal(format_typed_parameter_literal(value, 32, true)),
            );
            // loop_scope already prepared the inherited parameter
            // dimensions. With only assignments and nested loops the
            // genvar is this block's only declaration.
            if scope.indices_only {
                if self.keep_parameters {
                    self.record_parameter(&scope, genvar, Default::default());
                }
                return Ok(scope);
            }
            declared.insert(genvar.to_owned());
        }
        // Native declarations remain in their owning scope. Carry qualified
        // bindings with every item rather than leaking a sibling's typedefs.
        let type_names = children
            .iter()
            .filter_map(|id| match self.tree.declarations().body_item(*id).kind {
                celox_sv_syntax::BodyItemKind::TypeAlias(alias) => {
                    Some(instances::normalize_identifier(
                        &self.tree.declarations().type_alias(alias).name.spelling,
                    ))
                }
                // A covergroup declares a type of the block too (IEEE
                // 1800-2023 19.3), unless the analysis does not model it.
                celox_sv_syntax::BodyItemKind::Covergroup(covergroup)
                    if covergroups::place(&self.tree, covergroup) == covergroups::Place::Scope =>
                {
                    Some(covergroups::identifier(
                        self.tree.declarations(),
                        covergroup,
                    ))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        // Include inline declarations even in a block without typedefs.
        let enum_types = children
            .iter()
            .filter_map(|&id| {
                parameters::inline_enum(self.tree.declarations(), id).map(|(ty, _)| ty)
            })
            .collect::<Vec<_>>();
        let mut deferred = Vec::new();
        // The parameters of the block, and the typedefs whose bounds name
        // one: such a bound has the block's value, which an enclosing
        // constant of the name hides from the first resolution below.
        let native = self.tree.declarations();
        let block_parameters: HashSet<String> = children
            .iter()
            .filter_map(|id| match native.body_item(*id).kind {
                celox_sv_syntax::BodyItemKind::Parameter(declaration) => Some(declaration),
                _ => None,
            })
            .flat_map(|declaration| native.parameter_declaration(declaration).parameters.iter())
            .map(|parameter| instances::normalize_identifier(&parameter.name.spelling))
            .collect();
        // A typedef that names such a parameter, directly or through
        // another such typedef, until no more are found.
        let block_aliases: Vec<(String, HashSet<String>)> = children
            .iter()
            .filter_map(|id| match native.body_item(*id).kind {
                celox_sv_syntax::BodyItemKind::TypeAlias(alias) => Some(native.type_alias(alias)),
                _ => None,
            })
            .filter_map(|alias| match alias.target {
                celox_sv_syntax::TypeAliasTarget::DataType(ty) => Some((
                    instances::normalize_identifier(&alias.name.spelling),
                    native_type_dependencies(ty, native),
                )),
                _ => None,
            })
            .collect();
        let mut shadowed_bounds: HashSet<String> = HashSet::default();
        loop {
            let before = shadowed_bounds.len();
            for (name, dependencies) in &block_aliases {
                if dependencies.iter().any(|dependency| {
                    block_parameters.contains(dependency) || shadowed_bounds.contains(dependency)
                }) {
                    shadowed_bounds.insert(name.clone());
                }
            }
            if shadowed_bounds.len() == before {
                break;
            }
        }
        if !type_names.is_empty() || !enum_types.is_empty() {
            let mut enum_names = HashSet::default();
            for ty in &enum_types {
                if let celox_sv_syntax::DataTypeKind::Enum { items, .. } =
                    &self.tree.declarations().data_type(*ty).kind
                {
                    for item in items {
                        let name = instances::normalize_identifier(&item.name.spelling);
                        if !enum_names.insert(name.clone()) {
                            return Err(unsupported(format!(
                                "duplicate generate-local declaration `{name}`"
                            )));
                        }
                    }
                }
            }
            let mut aliases = if block_parameters.is_empty() {
                types::type_aliases_of_generate_scope(
                    &self.tree,
                    self.session,
                    children,
                    &scope.env,
                    &self.aliases,
                    &scope.path,
                )?
            } else {
                types::type_aliases_of_generate_scope_deferred(
                    &self.tree,
                    self.session,
                    children,
                    &scope.env,
                    &self.aliases,
                    &scope.path,
                )?
            };
            let enums = parameters::enum_member_constants_from_items(
                &self.tree,
                self.session,
                children,
                &scope.env,
                &aliases,
                &HashMap::default(),
                Some(&scope.path),
            )?;
            for name in type_names {
                if !declared.insert(name.clone()) {
                    return Err(unsupported(format!(
                        "duplicate generate-local declaration `{name}`"
                    )));
                }
                forget_variable(&mut scope.env, &name);
                let Some(ty) = aliases.get(&name).cloned() else {
                    if !block_parameters.is_empty() {
                        deferred.push(name);
                        continue;
                    }
                    return Err(unsupported(format!(
                        "unresolved generate-local typedef `{name}`"
                    )));
                };
                // Freeze definition-site dimensions before a nested block or
                // another loop iteration shadows the names in their bounds.
                let ty = procedural::scoped_type(ty, &scope.env);
                if !bounds_known(&self.tree, &ty, &scope.env) || shadowed_bounds.contains(&name) {
                    // The bounds may name a parameter of this block, which
                    // is bound below (IEEE 1800-2023 27.2): resolve the
                    // typedef again then.
                    deferred.push(name.clone());
                }
                let qualified = format!("{}.{}", scope.path, scope_component(&name));
                scope.qualified_types.insert(qualified.clone(), ty.clone());
                scope.names.insert(name.clone(), qualified.clone());
                scope.imports.insert(name.clone(), qualified.clone());
                Arc::make_mut(&mut scope.shadowed).insert(name.clone());
                aliases.insert(qualified, ty.clone());
                aliases.insert(name, ty);
            }
            for (name, binding) in &enums.declarations {
                scope.constant_types.insert(name.clone(), binding.clone());
                scope.constant_types.insert(
                    format!("{}.{}", scope.path, scope_component(name)),
                    binding.clone(),
                );
            }
            for (name, literal) in enums.exprs {
                if !declared.insert(name.clone()) {
                    return Err(unsupported(format!(
                        "duplicate generate-local declaration `{name}`"
                    )));
                }
                forget_variable(&mut scope.env, &name);
                if let Some(&number) = enums.numbers.get(&name) {
                    scope.env.insert(name.clone(), number);
                } else {
                    // A wide or four-state member can hide a numeric outer constant.
                    scope.env.remove(&name);
                }
                insert_parameter_type_markers(&mut scope.env, &name, enums.types[&name]);
                scope.env.insert(enum_marker(&name), 1);
                // Constant expressions use the local spelling. Subroutine bodies
                // qualify their references before substituting parameter literals.
                let qualified = format!("{}.{}", scope.path, scope_component(&name));
                scope.literals.insert(name.clone(), literal.clone());
                scope.literals.insert(qualified.clone(), literal);
                scope.names.insert(name.clone(), qualified);
                Arc::make_mut(&mut scope.shadowed).insert(name);
            }
            self.aliases = Cow::Owned(aliases);
        }
        let declared_before = declared.clone();
        self.constants_and_signal_types(children, &mut scope, &mut declared)?;
        if !deferred.is_empty() {
            let mut merged_literals = (*self.session.scope_parameter_literals).clone();
            for name in scope.shadowed.iter().chain(scope.names.keys()) {
                merged_literals.remove(name);
            }
            merged_literals.extend(scope.literals.clone());
            let mut merged_constant_types = self.session.scope_constant_types.clone();
            for name in scope.shadowed.iter().chain(scope.names.keys()) {
                merged_constant_types.remove(name);
            }
            for (name, binding) in scope.constant_types.iter() {
                merged_constant_types.insert(name.clone(), binding.clone());
            }
            let previous_literals = std::mem::replace(
                &mut self.session.scope_parameter_literals,
                merged_literals.into(),
            );
            let previous_constant_types = std::mem::replace(
                &mut self.session.scope_constant_types,
                merged_constant_types,
            );
            let aliases = types::type_aliases_of_generate_scope(
                &self.tree,
                self.session,
                children,
                &scope.env,
                &self.aliases,
                &scope.path,
            );
            self.session.scope_parameter_literals = previous_literals;
            self.session.scope_constant_types = previous_constant_types;
            let aliases = aliases?;
            let mut resolved = self.aliases.clone().into_owned();
            for name in deferred {
                let ty = procedural::scoped_type(
                    aliases
                        .get(&name)
                        .ok_or_else(|| {
                            unsupported(format!("unresolved generate-local typedef `{name}`"))
                        })?
                        .clone(),
                    &scope.env,
                );
                if !bounds_known(&self.tree, &ty, &scope.env) {
                    return Err(unsupported(format!(
                        "unresolved generate-local typedef bounds `{name}`"
                    )));
                }
                let qualified = format!("{}.{}", scope.path, scope_component(&name));
                scope.qualified_types.insert(qualified.clone(), ty.clone());
                scope.names.insert(name.clone(), qualified.clone());
                scope.imports.insert(name.clone(), qualified.clone());
                Arc::make_mut(&mut scope.shadowed).insert(name.clone());
                resolved.insert(qualified, ty.clone());
                resolved.insert(name, ty);
            }
            self.aliases = Cow::Owned(resolved);
            // The parameters and variables of the block that the deferred
            // typedefs type were bound with their first resolution: bind
            // them again with the block's.
            let mut again = declared_before;
            self.constants_and_signal_types(children, &mut scope, &mut again)?;
            declared = again;
        }
        for id in children {
            if let Some(name) = callable_name(*id, self.tree.declarations()) {
                // Each generated instance owns both its tasks and its functions,
                // including their static variables (IEEE 1800-2023 27.3, 23.6).
                if !declared.insert(name.clone()) {
                    return Err(unsupported(format!(
                        "duplicate generate-local declaration `{name}`"
                    )));
                }
                Arc::make_mut(&mut scope.shadowed).insert(name.clone());
                let qualified = format!("{}.{}", scope.path, scope_component(&name));
                // A child in this block can call its subroutines even
                // when it has no name usable from outside (23.8, 27.6).
                if self.keep_parameters {
                    // Keep the terminator of an escaped block name
                    // separate from an index that follows it (5.6.1).
                    let mut path = scope.blocks.clone();
                    path.push(name.clone());
                    self.scopes
                        .subroutines
                        .insert(path, (qualified.clone(), scope.unnamed_scope_len));
                }
                scope.names.insert(name, qualified);
            }
            let mut signals = Vec::new();
            signals_from_body_item(
                *id,
                &self.tree,
                self.session,
                &self.aliases,
                None,
                &scope.env,
                None,
                &mut signals,
            )?;
            for signal in signals {
                for key in [
                    signal.name.clone(),
                    parameter_marker(&signal.name),
                    parameters::unbounded_parameter_marker(&signal.name),
                    local_parameter_marker(&signal.name),
                    enum_marker(&signal.name),
                    parameter_width_marker(&signal.name),
                    parameter_signed_marker(&signal.name),
                ]
                .into_iter()
                .chain(parameters::element_keys(&signal.name, &scope.env))
                {
                    scope.env.remove(&key);
                }
                scope.literals.remove(&signal.name);
                Arc::make_mut(&mut scope.shadowed).insert(signal.name.clone());
                scope.hide_parameter(&signal.name);
                scope.names.insert(
                    signal.name.clone(),
                    format!("{}.{}", scope.path, scope_component(&signal.name)),
                );
            }
        }
        if self.keep_parameters {
            // Each active loop block declares a localparam named after its
            // genvar, including a block with no items (IEEE 1800-2023 27.4).
            if let Some((name, _)) = index {
                self.record_parameter(&scope, name, Default::default());
            }
            if !block_parameters.is_empty() {
                for parameter in scope.parameters.iter() {
                    if !block_parameters.contains(parameter.name()) {
                        continue;
                    }
                    if let Some(value) =
                        parameter.floating_value(scope.literals.get(parameter.name()), self.session)
                    {
                        self.scopes
                            .floating
                            .insert(Self::parameter_path(&scope, parameter.name()), value);
                    } else if let Some(layout) = parameter.packed_layout(&self.tree, &scope.env) {
                        self.record_parameter(&scope, parameter.name(), layout);
                    }
                }
            }
        }
        Ok(scope)
    }

    fn record_parameter(
        &mut self,
        scope: &Scope,
        name: &str,
        layout: crate::ir::PackedParameterLayout,
    ) {
        if let Some(Expr::Literal(literal)) = scope.literals.get(name)
            && literal.contains('\'')
        {
            self.scopes.parameters.insert(
                Self::parameter_path(scope, name),
                crate::ir::GeneratedParameter {
                    literal: literal.clone(),
                    layout,
                },
            );
        }
    }

    fn parameter_path(scope: &Scope, name: &str) -> Vec<String> {
        let mut path: Vec<_> = scope
            .blocks
            .iter()
            .map(|component| component.replace(' ', ""))
            .collect();
        path.push(name.to_owned());
        path
    }
}

/// Forget the markers of an outer variable `name` that a declaration of the
/// block hides: a query of the name reads the nearer declaration (IEEE
/// 1800-2023 23.9).
fn forget_variable(env: &mut SharedEnv, name: &str) {
    // The elements of an outer array parameter of the name, too: a select
    // of the name selects the bits of the nearer declaration.
    for key in [
        variable_bits_marker(name),
        variable_size_marker(name),
        variable_signed_marker(name),
        variable_unpacked_dimensions_marker(name),
        variable_dimensions_marker(name),
    ]
    .into_iter()
    .chain(parameters::element_keys(name, env))
    {
        env.remove(&key);
    }
}

/// Make `name` in `scope` denote the package item `target`, as an import of
/// the generate block does.
fn bind_import(scope: &mut Scope, name: &str, target: &str, session: &mut Session) {
    // Every imported declaration hides an enclosing constant type, including
    // enumerators that are exposed through the qualified module bindings.
    scope.constant_types.remove(name);
    let imported = scope.imported.clone();
    Arc::make_mut(&mut scope.shadowed).insert(name.to_string());
    scope.names.insert(name.to_string(), target.to_string());
    scope.imports.insert(name.to_string(), target.to_string());
    // The constant value and type markers of the item, under the name.
    let names = |key: &str| -> Option<String> {
        if key == target {
            return Some(name.to_string());
        }
        let (prefix, marked) = scope::split_marker(key)?;
        (marked == target).then(|| format!("{prefix}{name}"))
    };
    scope.env.retain(|key, _| {
        key != name && scope::split_marker(key).is_none_or(|(_, marked)| marked != name)
    });
    let constants: Vec<(String, i128)> = scope
        .env
        .iter()
        .filter_map(|(key, value)| Some((names(key)?, *value)))
        .collect();
    scope.env.extend(constants);
    let literal = scope
        .literals
        .get(target)
        .cloned()
        .or_else(|| imported.parameter_values.get(target).cloned());
    match &literal {
        Some(value) => {
            scope.literals.insert(name.to_string(), value.clone());
        }
        None => {
            scope.literals.remove(name);
        }
    }
    scope.hide_parameter(name);
    // Keep the imported binding's shape and four-state literal as well as its
    // numeric markers. Later localparam selections must use this block's
    // import, which can shadow a module import with different declared bounds.
    if let Some(parameter) = imported
        .parameters
        .iter()
        .find(|parameter| parameter.name() == target)
    {
        let mut parameter = parameter.clone();
        parameter.name = name.to_string();
        // The exported literal is already evaluated in the package scope.
        // Keep that snapshot when rebuilding declaration-order environments;
        // the initializer may name a package dependency absent from this scope.
        if let Some(value) = literal.and_then(|expr| expr_to_const(session, expr)) {
            parameter.value = Some(value);
        }
        if let Some(ty) = &parameter.semantic_type {
            scope.constant_types.insert(name.into(), ty.clone());
        }
        Arc::make_mut(&mut scope.parameters).push(parameter);
    }
}

// Bootstrap only module-scope functions; collecting the full function map would
// itself elaborate generate blocks and recurse into the conditions being decided.
fn module_constant_functions(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &TypeAliases,
    literals: &HashMap<String, Expr>,
) -> Converted<HashMap<String, Function>> {
    let dimensions = PackedDimensions::new(HashMap::default(), env, aliases);
    let types = parameter_types_from_const_env(env);
    let mut roots = Vec::new();
    let mut pending = tree.body_membership()?;
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "repeated native function scope owner".into(),
            ));
        }
        match &tree.declarations().body_item(id).kind {
            celox_sv_syntax::BodyItemKind::Region(items) => {
                pending.extend(items);
                continue;
            }
            celox_sv_syntax::BodyItemKind::Unit(_)
            | celox_sv_syntax::BodyItemKind::Block { .. }
            | celox_sv_syntax::BodyItemKind::Conditional { .. }
            | celox_sv_syntax::BodyItemKind::Case { .. }
            | celox_sv_syntax::BodyItemKind::Loop { .. } => continue,
            _ => {}
        }
        roots.push(Item {
            indices_only: false,
            imported: scope::imported(tree),
            id,
            env: env.clone().into(),
            literals: literals.clone().into(),
            parameter_dimensions: Arc::default(),
            array_shapes: SharedMap::default(),
            qualified_types: SharedMap::default(),
            constant_types: SharedMap::default(),
            names: SharedMap::default(),
            imports: SharedMap::default(),
            shadowed: Arc::default(),
            scope: String::new(),
            blocks: Arc::default(),
            unnamed_scope_len: 0,
            nested_blocks: None,
        });
    }
    let mut functions = functions::native_functions(
        &roots,
        tree,
        session,
        &dimensions,
        lifetimes::automatic_by_default(tree),
    )?;
    let mut calls = HashMap::default();
    for function in functions.values_mut() {
        let mut pending = function.body.iter().collect::<Vec<_>>();
        let mut used = HashSet::default();
        let mut coordinates = Vec::new();
        let mut callees = Vec::new();
        while let Some(expr) = pending.pop() {
            match expr {
                Expr::Ident(name) => {
                    used.insert(name.clone());
                }
                Expr::Select { expr, msb, lsb, .. } => {
                    pending.push(expr);
                    coordinates.extend([msb, lsb]);
                }
                Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => pending.push(expr),
                Expr::Concat(parts) => pending.extend(parts),
                Expr::RepeatConcat { count, parts } => {
                    pending.extend(parts);
                    coordinates.push(count);
                }
                Expr::Binary { left, right, .. } => pending.extend([left.as_ref(), right.as_ref()]),
                Expr::Mux {
                    condition,
                    then_expr,
                    else_expr,
                } => pending.extend([condition.as_ref(), then_expr.as_ref(), else_expr.as_ref()]),
                Expr::Call { callee, args, .. } => {
                    if let Callee::Subroutine(name) = callee {
                        callees.push(name.clone());
                    }
                    pending.extend(args.iter().flatten());
                }
                Expr::Inside { expr, items } => {
                    pending.push(expr);
                    pending.extend(items.iter().flat_map(|item| item.exprs()));
                }
                _ => {}
            }
        }
        while let Some(expr) = coordinates.pop() {
            match expr {
                ConstExpr::Ident(name) => {
                    used.insert(name.clone());
                }
                ConstExpr::Select { expr, bit } => {
                    coordinates.extend([expr.as_ref(), bit.as_ref()])
                }
                ConstExpr::SelectRange { expr, msb, lsb, .. } => {
                    coordinates.extend([expr.as_ref(), msb.as_ref(), lsb.as_ref()])
                }
                ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
                    coordinates.push(expr)
                }
                ConstExpr::Binary { left, right, .. } => {
                    coordinates.extend([left.as_ref(), right.as_ref()])
                }
                ConstExpr::Mux {
                    condition,
                    then_expr,
                    else_expr,
                } => {
                    coordinates.extend([condition.as_ref(), then_expr.as_ref(), else_expr.as_ref()])
                }
                ConstExpr::Function { callee, args, .. } => {
                    if let Callee::Subroutine(name) = callee {
                        callees.push(name.clone());
                    }
                    coordinates.extend(args);
                }
                ConstExpr::Literal(_) => {}
            }
        }
        let mut bindings = HashMap::default();
        for name in used {
            if function.params.iter().any(|param| param.name == name) {
                continue;
            }
            let value = literals
                .get(&name)
                .cloned()
                .or_else(|| {
                    env.get(&name).map(|value| {
                        Expr::Literal(types.get(&name).map_or_else(
                            || value.to_string(),
                            |ty| format_typed_parameter_literal(*value, ty.width, ty.signed),
                        ))
                    })
                })
                .unwrap_or_else(|| Expr::Ident(format!("\0constant_function:{name}")));
            bindings.insert(name, value);
        }
        function.body = function
            .body
            .take()
            .map(|body| substitute_expr_idents(body, &bindings));
        calls.insert(function.name.clone(), callees);
    }
    // The existing inliner bounds call depth, but branching recursion would
    // still expand exponentially. Keep recursive call graphs unsupported here.
    fn acyclic(
        name: &str,
        calls: &HashMap<String, Vec<String>>,
        active: &mut HashSet<String>,
    ) -> bool {
        let Some(children) = calls.get(name) else {
            return true;
        };
        if !active.insert(name.to_string()) {
            return false;
        }
        let valid = children.iter().all(|child| acyclic(child, calls, active));
        active.remove(name);
        valid
    }
    functions.retain(|name, _| acyclic(name, &calls, &mut HashSet::default()));
    Ok(functions)
}

// Inspect dimension expressions only, excluding runtime declaration initializers.
fn native_expression_dependencies(
    root: ExprId,
    native: &celox_sv_syntax::Declarations,
) -> HashSet<String> {
    let mut pending = vec![root];
    let mut seen = HashSet::default();
    let mut names = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let celox_sv_syntax::ExprKind::Name(name) = &native.expression(id).kind {
            names.insert(instances::normalize_identifier(&name.spelling));
        }
        pending.extend(parameters::skipped::children(id, native));
    }
    names
}
fn native_dimension_dependencies(
    dimensions: &[celox_sv_syntax::Dimension],
    native: &celox_sv_syntax::Declarations,
) -> HashSet<String> {
    use celox_sv_syntax::DimensionKind;
    let mut names = HashSet::default();
    for dimension in dimensions {
        let roots = match dimension.kind {
            DimensionKind::Index(id) | DimensionKind::Queue(Some(id)) => vec![id],
            DimensionKind::Range { left, right } => vec![left, right],
            DimensionKind::Indexed { base, width, .. } => vec![base, width],
            _ => Vec::new(),
        };
        for root in roots {
            names.extend(native_expression_dependencies(root, native));
        }
    }
    names
}
fn native_type_dependencies(
    root: celox_sv_syntax::TypeId,
    native: &celox_sv_syntax::Declarations,
) -> HashSet<String> {
    use celox_sv_syntax::DataTypeKind;
    let mut pending = vec![root];
    let mut seen = HashSet::default();
    let mut names = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let ty = native.data_type(id);
        names.extend(native_dimension_dependencies(&ty.packed_dimensions, native));
        match &ty.kind {
            DataTypeKind::Named(path) => {
                for part in path {
                    names.insert(instances::normalize_identifier(&part.name.spelling));
                    for argument in part.arguments.iter().flatten() {
                        if let Some(root) = argument.value {
                            names.extend(native_expression_dependencies(root, native));
                        }
                    }
                }
            }
            DataTypeKind::TypeOf(root) => {
                names.extend(native_expression_dependencies(*root, native))
            }
            DataTypeKind::Struct { fields, .. } => {
                for field in fields {
                    pending.push(field.data_type);
                    names.extend(native_dimension_dependencies(&field.dimensions, native));
                }
            }
            DataTypeKind::Enum { base, items } => {
                pending.extend(base.iter().copied());
                for item in items {
                    names.extend(native_dimension_dependencies(&item.dimensions, native));
                    if let Some(root) = item.value {
                        names.extend(native_expression_dependencies(root, native));
                    }
                }
            }
            _ => {}
        }
    }
    names
}

#[cfg(test)]
mod tests;

/// Whether the packed bounds of `ty` have values in `env`.
fn bounds_known(tree: &AnalysisContext<'_>, ty: &Type, env: &SharedEnv) -> bool {
    ty.packed_ranges().iter().all(|range| {
        eval_ast_const_expr(&tree.functions, range.left(), env).is_some()
            && eval_ast_const_expr(&tree.functions, range.right(), env).is_some()
    })
}
