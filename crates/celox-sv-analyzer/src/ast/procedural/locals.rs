//! Declarations of a body: its typedefs, variables and parameters.
use super::*;

/// Static variables of named sequential and parallel blocks are visible
/// through the instance hierarchy (IEEE 1800-2023 6.21, 9.3.4, 23.6).
/// Publish the storage before binding any process, including when the
/// caller is only collecting declarations to resolve hierarchical paths.
pub(in crate::ast) fn block_statics(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    env: &ConstEnv,
    aliases: &SharedAliases,
    signals: &mut Vec<Signal>,
) -> Result<HashSet<usize>, AnalyzerError> {
    use celox_sv_syntax::{BodyItemKind, LocalDeclaration, StatementKind};
    let mut sites = HashSet::default();
    let native = tree.declarations();
    if native.statements.is_empty() {
        return Ok(sites);
    }
    let automatic = lifetimes::automatic_by_default(tree);
    for item in generate::items(tree, session, env, aliases)?.iter() {
        let BodyItemKind::Procedure(id) = native.body_item(item.id).kind else {
            continue;
        };
        if item.unnamed_scope_len != 0 {
            continue;
        }
        let procedure = native.procedure(id);
        if !procedure
            .authored_statements
            .iter()
            .any(|id| native.statement(*id).block_name().is_some())
        {
            continue;
        }
        control::validate_body(native, &[procedure.body], &procedure.authored_statements)?;
        let mut pending = vec![(procedure.body, item.scope_name().to_owned())];
        'scope: while let Some((id, mut path)) = pending.pop() {
            let stmt = native.statement(id);
            if matches!(stmt.kind, StatementKind::Unconverted { .. }) {
                continue;
            }
            if let Some(label) = scope::statement_label(stmt) {
                let label = instances::normalize_identifier(&label.spelling);
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&generate::scope_component(&label));
            } else if scope::statement_scope(stmt, native) {
                // Named descendants of an unnamed scope cannot be
                // reached through the instance (9.3.4, 12.7).
                continue;
            }
            if let StatementKind::Block { items, .. } | StatementKind::Parallel { items, .. } =
                &stmt.kind
            {
                let declarations =
                    items
                        .iter()
                        .filter_map(|id| match &native.statement(*id).kind {
                            StatementKind::Declaration(decl) => Some(decl),
                            _ => None,
                        });
                if stmt.block_name().is_some() {
                    let context = item.scoped(tree);
                    let context = item.enter(&context);
                    let local_types = item.shared_type_aliases(aliases);
                    for decl in declarations {
                        // Locally declared types, imports and parameters
                        // require the lexical bindings built by the body.
                        let LocalDeclaration::Variables(vars) = decl else {
                            continue 'scope;
                        };
                        if vars
                            .lifetime
                            .as_deref()
                            .map_or(automatic, |s| s == "automatic")
                        {
                            continue;
                        }
                        let Ok(variables) = type_binding::local_signals(
                            vars,
                            &context,
                            session,
                            &item.env,
                            &local_types,
                            None,
                            None,
                            None,
                        ) else {
                            continue;
                        };
                        for (mut signal, var) in variables.into_iter().zip(&vars.variables) {
                            if signal.is_aggregate(&session.types)
                                || signal.r#type.container().is_some()
                            {
                                continue;
                            }
                            signal.name = format!("{path}.{}", signal.name());
                            signal.r#type = scoped_type(signal.r#type, &item.env);
                            sites.insert(var.tokens.start);
                            signals.push(signal);
                        }
                    }
                }
            }
            pending.extend(stmt.kind.children().map(|child| (child, path.clone())));
        }
    }
    Ok(sites)
}

impl BodyBuilder<'_, '_, '_> {
    /// Named-block statics are hoisted directly into the module initializer.
    /// Apply the same generate bindings as the process body before leaving
    /// this iteration (IEEE 1800-2023 6.21, 27.4).
    pub(in crate::ast) fn process_body(
        &mut self,
        body: celox_sv_syntax::StatementId,
        procedure: &celox_sv_syntax::Procedure,
        item: &generate::Item,
        literals: &HashMap<String, Expr>,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let start = self.state.static_initializers.len();
        let statements = self.native_body(&[body], &procedure.authored_statements)?;
        for initializer in &mut self.state.static_initializers[start..] {
            if let StaticInitializer::Declaration(stmt) = initializer {
                substitute_stmt_constants(&self.tree, self.session, stmt, &item.env, literals);
                qualify_stmt(item, stmt);
            }
        }
        Ok(statements)
    }

    /// Note a static variable initialized without the `static` keyword
    /// (IEEE 1800-2023 6.21): it is forgiven, but diagnosed. The site
    /// distinguishes same-named declarations in different blocks.
    fn note_implicit_static_initializer(
        &mut self,
        name: &str,
        tokens: celox_sv_syntax::TokenRange,
    ) {
        self.note_implicit_static_initializer_at(name, super::source_span(tokens, &self.tree));
    }

    fn note_implicit_static_initializer_at(
        &mut self,
        name: &str,
        site: Option<crate::procedural::SourceSpan>,
    ) {
        super::super::warnings::append(
            &mut self.session.diagnostics,
            [
                super::super::warnings::AnalyzerWarning::ImplicitStaticInitializer {
                    name: name.to_string(),
                    site,
                },
            ],
        );
    }

    /// Declare typedef `id` of a block or subroutine body, visible to the
    /// rest of the scope (IEEE 1800-2023 6.18). A forward typedef declares
    /// nothing a body uses.
    pub(super) fn local_type_alias(&mut self, id: celox_sv_syntax::TypeAliasId) -> Converted<()> {
        let native = self.syntax().declarations();
        let alias = native.type_alias(id);
        let celox_sv_syntax::TypeAliasTarget::DataType(target) = alias.target else {
            return Ok(());
        };
        // The members of an enumeration the typedef declares, collected and
        // checked as those of a typedef of the module (6.19); a typedef of
        // another enumeration declares none.
        let mut members = EnumMemberConstants::default();
        let aliases: SharedAliases = self.type_aliases.clone().into();
        let ty = types::bind_local_alias(
            &self.tree,
            self.session,
            alias,
            &self.dims.const_env,
            &aliases,
            self.dims.type_declarations.as_ref(),
            &mut members,
        )?
        .ok_or_else(|| unsupported("local type declaration of this type"))?;
        drop(aliases);
        let name = instances::normalize_identifier(&alias.name.spelling);
        // The type hides a variable or constant of an enclosing scope with
        // its name.
        let hidden = self.take_binding(&name, None, 0);
        self.names
            .scopes
            .last_mut()
            .expect("a body always has a scope")
            .entries
            .push(hidden);
        self.declare_enum_members(target, &ty, members)?;
        let shadowed = self.type_aliases.insert(name.clone(), ty.clone());
        self.dims.type_aliases.insert(name.clone(), ty);
        self.names
            .scopes
            .last_mut()
            .expect("a body always has a scope")
            .shadowed_types
            .push((name, shadowed));
        Ok(())
    }

    pub(super) fn bind_enum_members(
        &mut self,
        id: celox_sv_syntax::TypeId,
        base: &Type,
    ) -> Converted<()> {
        let mut members = EnumMemberConstants::default();
        let mut env = (*self.dims.const_env).clone();
        parameters::enum_members_of(
            &self.tree,
            self.session,
            id,
            &mut env,
            &self.type_aliases,
            &mut members,
        )?;
        self.declare_enum_members(id, base, members)
    }

    // Both typedefs and variable declarations introduce the members of
    // an inline enum into the enclosing scope (IEEE 1800-2023 6.19).
    fn declare_enum_members(
        &mut self,
        target: celox_sv_syntax::TypeId,
        ty: &Type,
        members: EnumMemberConstants,
    ) -> Converted<()> {
        let binding = parameters::enum_constant_type(
            &self.tree,
            self.session,
            target,
            ty,
            &self.dims.const_env,
            &self.type_aliases,
        )?;
        for (member, literal) in members.exprs {
            if self.declared_here(&member) {
                return types::invalid_enumeration(format!(
                    "duplicate declaration of enumeration member `{member}` in one scope"
                ));
            }
            let r#type = members.types[&member];
            let entry = self.take_binding(&member, None, 0);
            if let Some(&number) = members.numbers.get(&member) {
                self.dims.const_env.insert(member.clone(), number);
            }
            self.dims.const_env.insert(enum_marker(&member), 1);
            insert_parameter_type_markers(&mut self.dims.const_env, &member, r#type);
            if let Expr::Literal(text) = &literal {
                self.names
                    .local_constants
                    .insert(member.clone(), text.clone());
            }
            self.dims.parameter_values.insert(member.clone(), literal);
            self.dims
                .expression_signedness
                .insert(member.clone(), r#type.signed);
            if let Some(binding) = &binding {
                self.dims
                    .constant_types
                    .insert(member.clone(), binding.clone());
            }
            self.names
                .scopes
                .last_mut()
                .expect("a body always has a scope")
                .entries
                .push(entry);
        }
        Ok(())
    }

    /// A declaration may not repeat a name of its own scope, such as a
    /// subroutine argument (IEEE 1800-2023 6.21).
    fn declared_here(&self, name: &str) -> bool {
        let scope = self.names.scopes.last().expect("a body always has a scope");
        scope.entries.iter().any(|entry| entry.source == name)
    }

    fn local_enum_variables(
        &mut self,
        native: &celox_sv_syntax::VariableDeclaration,
    ) -> Converted<Vec<Signal>> {
        // Bind the base before the new members shadow any outer
        // constants. They are then visible in the dimensions and
        // initializers of all the variables in the declaration.
        let id = native.data_type;
        let mut base = type_binding::bind(id, &self.tree, self.session, &self.dims)?
            .ok_or_else(|| unsupported("local enumeration type"))?;
        types::freeze_bounds(&mut base, &self.tree.functions, &self.dims.const_env);
        self.bind_enum_members(id, &base)?;
        type_binding::variable_signals(native, &self.tree, self.session, &self.dims, None, &base)
    }

    /// Declare native local variables and return their initializations.
    pub(in crate::ast) fn block_item_declaration(
        &mut self,
        native: &celox_sv_syntax::LocalDeclaration,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let native = match native {
            celox_sv_syntax::LocalDeclaration::Parameters(id) => return self.local_parameters(*id),
            celox_sv_syntax::LocalDeclaration::Variables(value)
            | celox_sv_syntax::LocalDeclaration::Constructed(value) => value,
            celox_sv_syntax::LocalDeclaration::TypeAlias(id) => {
                self.local_type_alias(*id)?;
                return Ok(Vec::new());
            }
            celox_sv_syntax::LocalDeclaration::Let(_) => return Ok(Vec::new()),
            celox_sv_syntax::LocalDeclaration::Unconverted(_) => {
                return Err(unsupported("unconverted procedural block declaration"));
            }
            celox_sv_syntax::LocalDeclaration::PackageBinding(id) => {
                let offset = self
                    .syntax()
                    .declarations()
                    .package_binding(*id)
                    .tokens
                    .start;
                self.import_into_block(offset);
                return Ok(Vec::new());
            }
            _ => return Err(unsupported("local declaration")),
        };
        let signals = if matches!(
            self.syntax()
                .declarations()
                .data_type(native.data_type)
                .kind,
            celox_sv_syntax::DataTypeKind::Enum { .. }
        ) {
            self.local_enum_variables(native)?
        } else {
            type_binding::local_signals(
                native,
                &self.tree,
                self.session,
                &self.dims.const_env,
                &self.type_aliases,
                self.dims.type_declarations.as_ref(),
                None,
                Some(&self.dims),
            )?
        };
        let mut stmts = Vec::new();
        for (mut signal, assignment) in signals.into_iter().zip(native.variables.iter()) {
            if signal.r#type.is_unpacked_struct_in(&self.session.types)
                && !signal.r#type.unpacked_ranges.is_empty()
            {
                if signal.is_const {
                    return Err(unsupported("const variable of unpacked structure type"));
                }
                signal.r#type = unpacked_structs::array_storage(
                    signal.r#type,
                    &self.tree,
                    &self.session.types,
                    &self.dims,
                )?;
            }
            if self.declared_here(signal.name()) {
                return Err(unsupported(format!(
                    "duplicate declaration of `{}` in one scope",
                    signal.name()
                )));
            }
            let automatic = match native.lifetime.as_deref() {
                Some("automatic") => true,
                Some("static") => false,
                _ => self.automatic,
            };
            let init = match assignment.value {
                Some(root) => {
                    let effects = self.effects(&[root])?;
                    // A static variable is initialized once, before any
                    // process starts (IEEE 1800-2023 6.21).
                    if !automatic && !effects.is_empty() {
                        return Err(unsupported(
                            "assignment, increment or decrement in a static variable initializer",
                        ));
                    }
                    stmts.extend(effects);
                    self.prepare_pattern_values(root)?;
                    if !automatic && !self.pattern_prelude.is_empty() {
                        return Err(unsupported(
                            "pattern matching in a static variable initializer",
                        ));
                    }
                    stmts.append(&mut self.pattern_prelude);
                    let target = LValue::Ident(signal.name().to_string());
                    let mut scoped = self.dims.clone();
                    scoped.insert(
                        signal.name().to_string(),
                        dimensions_from_type(signal.r#type()),
                    );
                    if let Some(shape) = scoped.get(signal.name()) {
                        array_compatibility::note_packed_initializer(
                            &self.tree,
                            self.session,
                            root,
                            shape,
                            &scoped,
                        );
                    }
                    expression_binding::check_chandle_assignment(
                        signal.r#type().is_chandle() && signal.r#type().unpacked_ranges.is_empty(),
                        root,
                        &self.tree,
                        self.syntax().declarations(),
                        &self.dims,
                        self.session,
                    )?;
                    let mut init = expression_binding::expression(
                        root,
                        self.syntax().declarations(),
                        &target,
                        &self.tree,
                        self.session,
                        &scoped,
                    )?;
                    self.rename_expr(&mut init);
                    Some(init)
                }
                None if let Some(storage) =
                    signal.r#type.container().filter(|ty| ty.fixed.is_some()) =>
                {
                    Some(containers::fixed_default(storage))
                }
                // Each declaration of an event creates a synchronization
                // object (IEEE 1800-2023 15.5).
                None if events::is_event(signal.r#type()) => Some(events::new_event()),
                None if signal.r#type().kind() == TypeKind::Event => {
                    return Err(unsupported("array of named events"));
                }
                None => None,
            };
            let implicit_default = assignment.value.is_none() && init.is_some();
            // An array of structures was replaced by its storage above,
            // which has no semantic type.
            if signal.r#type().is_unpacked_struct_in(&self.session.types)
                && signal.r#type().unpacked_ranges.is_empty()
            {
                let explicit = native.lifetime.as_deref() == Some("static");
                stmts.extend(self.aggregate_local(
                    &signal,
                    assignment.value,
                    init,
                    automatic,
                    explicit,
                    assignment.tokens.start,
                    super::source_span(assignment.tokens, &self.tree),
                )?);
                continue;
            }
            let published = if !automatic
                && self.owner.is_none()
                && self.dims.block_statics.contains(&assignment.tokens.start)
                && let Some(expression_binding::ScopeName::Relative(path)) =
                    self.dims.scope_name.as_deref()
            {
                let name = format!("{path}.{}", signal.name());
                self.dims.get(&name).is_some().then_some(name)
            } else {
                None
            };
            let name = if let Some(name) = &published {
                self.bind_as(signal.name(), signal.r#type(), name);
                name.clone()
            } else if automatic {
                self.declare(signal.name(), signal.r#type().clone())
            } else {
                self.declare_static(
                    signal.name(),
                    signal.r#type().clone(),
                    assignment.tokens.start,
                )
            };
            if signal.is_const {
                self.state
                    .const_locals
                    .push((name.clone(), signal.name().to_owned()));
                let mut shape = self.dims.get(signal.name()).unwrap().clone();
                shape.randomizable = false;
                shape.read_only_variable = true;
                self.dims.insert(signal.name().to_string(), shape);
            }
            if !automatic && published.is_none() {
                if self.subroutine && implicit_default && signal.r#type.container().is_some() {
                    self.static_array_locals.insert(name.clone());
                }
                // Implicit storage allocation runs once for a static variable.
                if native.lifetime.as_deref() == Some("static") || implicit_default {
                    self.state.explicit_statics.insert(name.clone());
                }
                let r#type = scoped_type(signal.r#type().clone(), &self.dims.const_env);
                self.state.statics.push((name.clone(), r#type));
            }
            if !automatic
                && assignment.value.is_some()
                && init.is_some()
                && native.lifetime.as_deref() != Some("static")
            {
                self.note_implicit_static_initializer(signal.name(), assignment.tokens);
            }
            if published.is_some() {
                if let Some(rhs) = init {
                    self.state
                        .static_initializers
                        .push(StaticInitializer::Declaration(Stmt::Assign {
                            lhs: LValue::Ident(name),
                            rhs,
                            nonblocking: false,
                        }));
                }
            } else {
                stmts.push(Stmt::Local { name, init });
            }
        }
        Ok(stmts)
    }

    /// A local of unpacked structure type: its leaf variables, then the
    /// assignment of its initializer.
    pub(super) fn aggregate_local(
        &mut self,
        signal: &crate::ast::Signal,
        root: Option<celox_sv_syntax::ExprId>,
        init: Option<Expr>,
        automatic: bool,
        explicit: bool,
        declaration: usize,
        site: Option<crate::procedural::SourceSpan>,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        if signal.is_const {
            return Err(unsupported("const variable of unpacked structure type"));
        }
        if let Some(root) = root {
            let structure =
                unpacked_structs::type_id(signal.r#type(), &self.tree, self.session, &self.dims)?;
            unpacked_structs::check_value(
                structure,
                root,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
            )?;
        }
        let leaves = self.declare_aggregate(
            signal.name(),
            signal.r#type(),
            (!automatic).then_some(declaration),
        )?;
        // A static variable is initialized once, not on each entry: each leaf
        // keeps its part of the initializer, which is hoisted with it.
        let aggregate = signal
            .r#type()
            .unpacked_struct_in(&self.session.types)
            .expect("an unpacked structure local")
            .clone();
        let mut init = init;
        let mut parts = match init.take() {
            Some(value)
                if !automatic && unpacked_structs::leaf_parts(&aggregate, &value).is_some() =>
            {
                unpacked_structs::leaf_parts(&aggregate, &value)
                    .expect("checked by the guard")
                    .into_iter()
                    .map(Some)
                    .collect()
            }
            Some(_) if !automatic => {
                return Err(unsupported(
                    "initializer of a static variable of unpacked structure type that is not a pattern or variable",
                ));
            }
            None if root.is_none() => aggregate
                .leaves()
                .into_iter()
                .map(|leaf| leaf.storage_default().or(leaf.default))
                .collect(),
            other => {
                init = other;
                vec![None; leaves.len()]
            }
        };
        let mut stmts = Vec::new();
        for ((name, r#type), part) in leaves.iter().zip(parts.drain(..)) {
            if !automatic && !explicit && root.is_some() && part.is_some() {
                let leaf_name = name.clone();
                self.note_implicit_static_initializer_at(&leaf_name, site.clone());
            }
            if !automatic {
                // An explicitly static member of a repeating process is
                // initialized before simulation, like a scalar.
                if explicit {
                    self.state.explicit_statics.insert(name.clone());
                }
                let r#type = scoped_type(r#type.clone(), &self.dims.const_env);
                self.state.statics.push((name.clone(), r#type));
            }
            stmts.push(Stmt::Local {
                name: name.clone(),
                init: part,
            });
        }
        if let Some(rhs) = init {
            stmts.push(Stmt::AssignConcat {
                parts: leaves
                    .into_iter()
                    .map(|(name, _)| LValue::Ident(name))
                    .collect(),
                rhs,
                nonblocking: false,
            });
        }
        Ok(stmts)
    }

    /// Declare a variable of unpacked structure type: hide the names of it
    /// and its members, then declare its leaf variables. Returns their unique
    /// names and types, first declared first.
    pub(in crate::ast) fn declare_aggregate(
        &mut self,
        source: &str,
        r#type: &Type,
        static_declaration: Option<usize>,
    ) -> Result<Vec<(String, Type)>, AnalyzerError> {
        if !r#type.unpacked_ranges.is_empty() {
            return Err(unsupported("array of unpacked structures"));
        }
        for (name, ty) in unpacked_structs::aggregates(source, r#type) {
            let shape = bound_dimensions_from_type(
                &ty,
                &self.tree.functions,
                &mut self.session.types,
                &self.dims.const_env,
            );
            let entry = self.take_binding(&name, None, 0);
            self.dims.insert(name.clone(), shape);
            self.names
                .scopes
                .last_mut()
                .expect("a body always has a scope")
                .entries
                .push(entry);
        }
        let aggregate = r#type
            .unpacked_struct_in(&self.session.types)
            .expect("an unpacked structure type")
            .clone();
        Ok(aggregate
            .leaves()
            .into_iter()
            .map(|leaf| {
                let name = if let Some(declaration) = static_declaration {
                    self.declare_static(&leaf.name(source), leaf.r#type.clone(), declaration)
                } else {
                    self.declare(&leaf.name(source), leaf.r#type.clone())
                };
                (name, leaf.r#type)
            })
            .collect())
    }

    /// Make the parameters of a declaration in the body known as constants.
    pub(super) fn local_parameters(
        &mut self,
        id: celox_sv_syntax::ParameterDeclarationId,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        // Keep consecutive scalar parameters together, but publish each
        // array before resolving later initializers in the declaration.
        let declaration = self.syntax().declarations().parameter_declaration(id);
        let mut scalars = Vec::new();
        for native in &declaration.parameters {
            if array_parameters::declares_array(
                native,
                &self.tree,
                self.session,
                &self.dims.const_env,
                &self.type_aliases,
            )? {
                self.local_scalar_parameters(&scalars)?;
                scalars.clear();
                self.local_array_parameter(native)?;
            } else {
                scalars.push(native);
            }
        }
        self.local_scalar_parameters(&scalars)?;
        Ok(Vec::new())
    }

    // A module has a signal for an unpacked array parameter. A procedural
    // scope instead substitutes the constant storage when renaming a use
    // and retains the declared shape for run-time indices (6.20.2, 6.20.4).
    fn local_array_parameter(&mut self, native: &celox_sv_syntax::Parameter) -> Converted<()> {
        let name = instances::normalize_identifier(&native.name.spelling);
        if self.declared_here(&name) {
            return Err(unsupported(format!(
                "duplicate declaration of `{name}` in one scope"
            )));
        }
        let mut entry = self.take_binding(&name, None, 0);
        let Some((Some(elements), mut shape)) = array_parameters::constant_elements_and_shape(
            native,
            &self.tree,
            self.session,
            &self.dims,
        ) else {
            return Err(unsupported(
                "local array parameter without constant packed elements",
            ));
        };
        let members = parameters::element_member_markers(
            &self.tree.functions,
            &self.dims.const_env,
            &name,
            &shape.members,
        );
        // take_binding also saves this marker for $isunbounded (20.6.3).
        self.dims
            .const_env
            .insert(parameters::unbounded_parameter_marker(&name), 0);
        // Remove the new element constants before restoring an outer
        // declaration, which can have different bounds and widths.
        let mut remove = Vec::new();
        for (key, value) in parameters::element_markers(&name, &elements)
            .into_iter()
            .chain(members)
        {
            self.dims.const_env.insert(key.clone(), value);
            remove.push((key, None));
        }
        remove.append(&mut entry.shadowed_constants);
        entry.shadowed_constants = remove;
        let Expr::Literal(literal) = &elements.value else {
            unreachable!("constant elements have a folded literal")
        };
        self.names
            .local_constants
            .insert(name.clone(), literal.clone());
        self.dims
            .array_parameter_values
            .insert(name.clone(), elements.value);
        shape.literal_array = true;
        self.dims.insert(name, shape);
        self.names
            .scopes
            .last_mut()
            .expect("a body always has a scope")
            .entries
            .push(entry);
        Ok(())
    }

    fn local_scalar_parameters(
        &mut self,
        authored: &[&celox_sv_syntax::Parameter],
    ) -> Converted<()> {
        if authored.is_empty() {
            return Ok(());
        }
        let mut parameters = Vec::new();
        parameters::parameters_from_native(
            authored,
            &self.tree,
            self.session,
            &mut parameters,
            true,
            &self.dims.const_env,
            &self.type_aliases,
            &HashMap::default(),
        )?;
        let mut types = parameter_types_from_const_env(&self.dims.const_env);
        for parameter in &parameters {
            let name = parameter.name();
            if self.declared_here(name) {
                return Err(unsupported(format!(
                    "duplicate declaration of `{name}` in one scope"
                )));
            }
            let entry = self.take_binding(name, None, parameter.packed_ranges.len());
            types.remove(name);
            if !parameters::bind_parameter(
                &self.tree,
                self.session,
                &mut self.dims.const_env,
                &mut types,
                &mut self.dims.parameter_values,
                parameter,
            ) {
                return Err(unsupported("local parameter whose value is not constant"));
            }
            let literal = if let Some(value) = self.dims.const_env.get(name).copied() {
                match types.get(name) {
                    Some(ty) => format_typed_parameter_literal(value, ty.width, ty.signed),
                    None => value.to_string(),
                }
            } else if let Some(Expr::Literal(value)) = self.dims.parameter_values.get(name) {
                value.clone()
            } else {
                return Err(unsupported("local parameter whose value is not constant"));
            };
            self.names
                .local_constants
                .insert(name.to_string(), literal.clone());
            self.dims
                .parameter_values
                .insert(name.to_string(), Expr::Literal(literal));
            if let Some(dimensions) =
                parameter_packed_dimensions(std::slice::from_ref(parameter)).remove(name)
            {
                self.dims.insert(name.to_string(), dimensions);
            }
            if let Some(ty) = &parameter.semantic_type {
                self.dims.constant_types.insert(name.into(), ty.clone());
            }
            if let Some(ty) = types.get(name) {
                self.dims
                    .expression_signedness
                    .insert(name.to_string(), ty.signed);
            }
            self.names
                .scopes
                .last_mut()
                .expect("a body always has a scope")
                .entries
                .push(entry);
        }
        Ok(())
    }
}
