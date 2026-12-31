//! `let` declarations (IEEE 1800-2023 11.12).
//!
//! Calls inside modules, interfaces, programs, generate blocks and procedural scopes are
//! expanded before elaboration. The nearest visible declaration supplies the
//! body. Each typed formal casts its actual, and an omitted actual takes the
//! formal's default (11.12, 13.5.4). Free names resolve in the declaring scope,
//! including a generate loop's implicit index parameter. Nested scopes keep
//! module signals qualified and use the declaring specialization's parameters.
//!
//! Nothing is expanded in what follows the name of a covergroup, which the
//! element does not bind: a name there may be a formal, a coverpoint or
//! `item` (19.3, 19.5.1.1, 19.6.1).

use super::*;
use celox_sv_syntax::{
    BodyItemKind, DataTypeKind, Declarations, Expr, ExprId, ExprKind, Field, LetDeclaration,
    LocalDeclaration, StatementId, StatementKind, TokenRange, TypeAlias, TypeAliasTarget, TypeId,
    Unit, UnitKind,
};

/// A call to expand: the `let` it calls and the actual of each formal,
/// `None` for one that takes its default.
struct Expansion {
    call: ExprId,
    declaration: usize,
    actuals: Vec<Option<ExprId>>,
    /// Free names whose declaring module a block around this call hides.
    qualified: Vec<Capture>,
}

enum Capture {
    Parameter(celox_sv_syntax::ParameterId, celox_sv_syntax::Name),
    Signal {
        module: celox_sv_syntax::Name,
        signal: celox_sv_syntax::Name,
    },
}

/// Private parameter name that cannot be written in SystemVerilog source.
pub(super) fn parameter_alias(name: &str) -> String {
    format!("\0let_parameter:{name}")
}

/// Expand the calls of the `let` declarations of `tree`.
pub(crate) fn expand(tree: &mut SyntaxTree) -> Converted<()> {
    if tree.declarations().lets.is_empty() {
        return Ok(());
    }
    let mut claimed = HashSet::default();
    let mut expansions = Vec::new();
    let mut struct_keys = HashSet::default();
    for handle in tree.root_scopes()? {
        let scoped = tree.scoped(handle)?;
        if scoped.root_unit()?.kind == UnitKind::Package {
            continue;
        }
        let context = AnalysisContext::unspecialized(&scoped);
        let first = expansions.len();
        plan(&context, &mut claimed, &mut expansions, &mut struct_keys)?;
        for capture in expansions[first..].iter().flat_map(|e| &e.qualified) {
            if let Capture::Parameter(id, _) = capture {
                Arc::make_mut(&mut tree.let_parameters).insert(*id);
            }
        }
    }
    let native = tree.declarations();
    if let Some(declaration) = (0..native.lets.len())
        .find(|index| !claimed.contains(index))
        .map(|index| &native.lets[index])
    {
        return Err(unsupported(format!(
            "`let` `{}` declared outside a module, interface, program, generate block or procedural scope",
            declaration.name.spelling
        )));
    }
    // A call in a body is expanded before the calls of that body copy it,
    // as the body comes first.
    expansions.sort_by_key(|expansion| native.expression(expansion.call).tokens.start);
    // The arenas' index is built again once every call is expanded.
    let mut native = tree.declarations_mut();
    let mut protected = struct_keys;
    for expansion in &expansions {
        apply(&mut native, expansion, &mut protected);
    }
    Ok(())
}

fn name(name: &celox_sv_syntax::Name) -> String {
    instances::normalize_identifier(&name.spelling)
}

fn contains(outer: TokenRange, inner: TokenRange) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

#[derive(Clone, Copy)]
struct ScopedLet {
    index: usize,
    scope: TokenRange,
}

#[derive(Clone, Copy)]
struct ScopedTypeAlias<'a> {
    alias: &'a TypeAlias,
    scope: TokenRange,
}

#[derive(Clone)]
struct ScopedImport {
    package: String,
    item: Option<String>,
    scope: TokenRange,
    tokens: TokenRange,
}

fn record_type_alias<'a>(
    native: &'a Declarations,
    id: celox_sv_syntax::TypeAliasId,
    scope: TokenRange,
    aliases: &mut HashMap<String, Vec<ScopedTypeAlias<'a>>>,
) {
    let alias = native.type_alias(id);
    if matches!(alias.target, TypeAliasTarget::DataType(_)) {
        aliases
            .entry(name(&alias.name))
            .or_default()
            .push(ScopedTypeAlias { alias, scope });
    }
}

fn record_package_imports(
    native: &Declarations,
    id: celox_sv_syntax::PackageBindingId,
    scope: TokenRange,
    imports: &mut Vec<ScopedImport>,
) {
    let binding = native.package_binding(id);
    if binding.kind != celox_sv_syntax::PackageBindingKind::Import {
        return;
    }
    for item in &binding.items {
        match &item.kind {
            celox_sv_syntax::PackageBindingItemKind::Wildcard(pkg) => imports.push(ScopedImport {
                package: name(pkg),
                item: None,
                scope,
                tokens: item.tokens,
            }),
            celox_sv_syntax::PackageBindingItemKind::Named { package, name: sym } => {
                imports.push(ScopedImport {
                    package: name(package),
                    item: Some(name(sym)),
                    scope,
                    tokens: item.tokens,
                });
            }
            celox_sv_syntax::PackageBindingItemKind::All => {}
        }
    }
}

/// Collect let declarations, typedefs, and imports with their enclosing
/// sequential/parallel block or subroutine. Statements outside a nested block
/// retain the enclosing scope.
fn procedural_items<'a>(
    native: &'a Declarations,
    roots: &[StatementId],
    scope: TokenRange,
    lets: Option<&mut HashMap<usize, TokenRange>>,
    aliases: &mut HashMap<String, Vec<ScopedTypeAlias<'a>>>,
    imports: &mut Vec<ScopedImport>,
) {
    let mut lets = lets;
    let mut pending: Vec<_> = roots.iter().map(|id| (*id, scope)).collect();
    while let Some((id, scope)) = pending.pop() {
        let statement = native.statement(id);
        match statement.kind {
            StatementKind::Declaration(LocalDeclaration::Let(tokens)) => {
                if let Some(lets) = lets.as_deref_mut() {
                    lets.insert(tokens.start, scope);
                }
            }
            StatementKind::Declaration(LocalDeclaration::TypeAlias(alias_id)) => {
                record_type_alias(native, alias_id, scope, aliases);
            }
            StatementKind::Declaration(LocalDeclaration::PackageBinding(binding_id)) => {
                record_package_imports(native, binding_id, scope, imports);
            }
            _ => {}
        }
        let scope = match statement.kind {
            StatementKind::Block { .. } | StatementKind::Parallel { .. } => statement.tokens,
            _ => scope,
        };
        pending.extend(statement.kind.children().map(|child| (child, scope)));
    }
}

fn visible_let(
    tree: &AnalysisContext<'_>,
    named: &HashMap<String, Vec<ScopedLet>>,
    name: &str,
    at: TokenRange,
) -> Converted<Option<ScopedLet>> {
    let Some(binding) = named
        .get(name)
        .into_iter()
        .flatten()
        .filter(|entry| contains(entry.scope, at))
        .min_by_key(|entry| entry.scope.end - entry.scope.start)
    else {
        return Ok(None);
    };
    let inside = (binding.scope != tree.root_unit()?.tokens).then_some(binding.scope);
    Ok((!dimensions::hides_scope_item(tree, at, name, inside)?).then_some(*binding))
}

/// Look up a signal or scalar value parameter in the declaring module before a nested scope can
/// hide it. A generate region shares its surrounding scope (27.3).
fn module_value(
    unit: &celox_sv_syntax::Unit,
    native: &Declarations,
    wanted: &str,
) -> Option<Capture> {
    if let Some(parameter) = unit.parameters.iter().flatten().chain(&unit.body_parameters).find(|parameter| {
        name(&parameter.name) == wanted
            && matches!(&parameter.kind, celox_sv_syntax::ParameterKind::Value { dimensions, .. } if dimensions.is_empty())
    }) {
        return Some(Capture::Parameter(parameter.id, parameter.name.clone()));
    }
    for port in &unit.ports {
        if let celox_sv_syntax::PortKind::Named(declared) = &port.kind
            && name(declared) == wanted
        {
            return Some(Capture::Signal {
                module: unit.name.clone(),
                signal: declared.clone(),
            });
        }
    }
    let mut items = unit.items.clone();
    while let Some(id) = items.pop() {
        let signals = match &native.body_item(id).kind {
            BodyItemKind::Region(children) => {
                items.extend(children);
                continue;
            }
            BodyItemKind::Data(id) => match native.data_declaration(*id) {
                celox_sv_syntax::DataDeclaration::Variables(data)
                | celox_sv_syntax::DataDeclaration::Constructed(data) => &data.variables,
                _ => continue,
            },
            BodyItemKind::Net(id) => &native.net_declaration(*id).variables,
            _ => continue,
        };
        if let Some(signal) = signals.iter().find(|signal| name(&signal.name) == wanted) {
            return Some(Capture::Signal {
                module: unit.name.clone(),
                signal: signal.name.clone(),
            });
        }
    }
    None
}

/// The calls of the `let` declarations among the items of the element of
/// `tree` to expand, into `expansions`; `claimed` receives those
/// declarations.
fn plan(
    tree: &AnalysisContext<'_>,
    claimed: &mut HashSet<usize>,
    expansions: &mut Vec<Expansion>,
    struct_keys: &mut HashSet<ExprId>,
) -> Converted<()> {
    let native = tree.declarations();
    let unit = tree.root_unit()?;
    // A generate region groups items in the surrounding scope. Each block
    // or conditional/loop branch owns the declarations of its own scope (27.3).
    let mut items = HashMap::default();
    let mut scoped_aliases: HashMap<String, Vec<ScopedTypeAlias<'_>>> = HashMap::default();
    let mut scoped_imports: Vec<ScopedImport> = Vec::new();
    for &binding_id in &unit.package_bindings {
        record_package_imports(native, binding_id, unit.tokens, &mut scoped_imports);
    }
    let mut pending: Vec<_> = unit.items.iter().map(|id| (*id, unit.tokens)).collect();
    while let Some((id, owner)) = pending.pop() {
        let item = native.body_item(id);
        match &item.kind {
            BodyItemKind::Region(nested) => pending.extend(nested.iter().map(|id| (*id, owner))),
            BodyItemKind::Block { items, .. } => {
                pending.extend(items.iter().map(|child| (*child, item.tokens)));
            }
            BodyItemKind::Loop { body, .. } => {
                pending.push((*body, native.body_item(*body).tokens))
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                pending.extend(
                    std::iter::once(then_body)
                        .chain(otherwise)
                        .map(|id| (*id, native.body_item(*id).tokens)),
                );
            }
            BodyItemKind::Case { arms, .. } => pending.extend(
                arms.iter()
                    .map(|arm| (arm.body, native.body_item(arm.body).tokens)),
            ),
            BodyItemKind::TypeAlias(alias_id) => {
                record_type_alias(native, *alias_id, owner, &mut scoped_aliases);
            }
            BodyItemKind::PackageBinding(binding_id) => {
                record_package_imports(native, *binding_id, owner, &mut scoped_imports);
            }
            BodyItemKind::Procedure(id) => {
                let procedure = native.procedure(*id);
                procedural_items(
                    native,
                    &[procedure.body],
                    item.tokens,
                    Some(&mut items),
                    &mut scoped_aliases,
                    &mut scoped_imports,
                );
            }
            BodyItemKind::Subroutine(id) => {
                let subroutine = native.subroutine(*id);
                procedural_items(
                    native,
                    &subroutine.items,
                    subroutine.tokens,
                    Some(&mut items),
                    &mut scoped_aliases,
                    &mut scoped_imports,
                );
            }
            BodyItemKind::Unconverted { category, .. } if category == "let" => {
                items.insert(item.tokens.start, owner);
            }
            _ => {}
        }
    }
    let mut lets: Vec<_> = native
        .lets
        .iter()
        .enumerate()
        .filter_map(|(index, declaration)| {
            items.get(&declaration.tokens.start).map(|owner| ScopedLet {
                index,
                scope: *owner,
            })
        })
        .collect();
    if lets.is_empty() {
        return Ok(());
    }
    lets.sort_by_key(|entry| native.lets[entry.index].tokens.start);
    let mut named: HashMap<String, Vec<ScopedLet>> = HashMap::default();
    for entry in &lets {
        claimed.insert(entry.index);
        let declared = name(&native.lets[entry.index].name);
        let same_name = named.entry(declared.clone()).or_default();
        if same_name
            .iter()
            .any(|previous| previous.scope == entry.scope)
        {
            return Err(AnalyzerError::Parse(format!(
                "`let` `{declared}` is declared twice in the same scope of `{}`",
                unit.name.spelling
            )));
        }
        same_name.push(*entry);
    }
    // A nested element has a scope of its own.
    let children = unit
        .children
        .iter()
        .map(|id| native.unit(*id).tokens)
        .collect::<Vec<_>>();
    // Collect class- and method-local typedefs/imports in this unit with their
    // own enclosing scopes, plus enclosing parent units' visible typedefs.
    for class in &native.classes {
        if !contains(unit.tokens, class.tokens)
            || children.iter().any(|child| contains(*child, class.tokens))
        {
            continue;
        }
        for &alias_id in &class.type_aliases {
            record_type_alias(native, alias_id, class.tokens, &mut scoped_aliases);
        }
        for method in &class.methods {
            let subroutine = native.subroutine(method.subroutine);
            procedural_items(
                native,
                &subroutine.items,
                subroutine.tokens,
                None,
                &mut scoped_aliases,
                &mut scoped_imports,
            );
        }
    }
    for parent in &native.units {
        if parent.tokens == unit.tokens || !contains(parent.tokens, unit.tokens) {
            continue;
        }
        for &binding_id in &parent.package_bindings {
            record_package_imports(native, binding_id, parent.tokens, &mut scoped_imports);
        }
        let mut parent_pending: Vec<_> =
            parent.items.iter().map(|id| (*id, parent.tokens)).collect();
        while let Some((id, owner)) = parent_pending.pop() {
            let item = native.body_item(id);
            match &item.kind {
                BodyItemKind::Region(nested) => {
                    parent_pending.extend(nested.iter().map(|id| (*id, owner)))
                }
                BodyItemKind::Block { items, .. } if contains(item.tokens, unit.tokens) => {
                    parent_pending.extend(items.iter().map(|child| (*child, item.tokens)));
                }
                BodyItemKind::Loop { body, .. }
                    if contains(native.body_item(*body).tokens, unit.tokens) =>
                {
                    parent_pending.push((*body, native.body_item(*body).tokens));
                }
                BodyItemKind::Conditional {
                    then_body,
                    otherwise,
                    ..
                } => {
                    for id in std::iter::once(then_body).chain(otherwise) {
                        let tokens = native.body_item(*id).tokens;
                        if contains(tokens, unit.tokens) {
                            parent_pending.push((*id, tokens));
                        }
                    }
                }
                BodyItemKind::Case { arms, .. } => {
                    for arm in arms {
                        let tokens = native.body_item(arm.body).tokens;
                        if contains(tokens, unit.tokens) {
                            parent_pending.push((arm.body, tokens));
                        }
                    }
                }
                BodyItemKind::TypeAlias(alias_id) => {
                    record_type_alias(native, *alias_id, owner, &mut scoped_aliases);
                }
                BodyItemKind::PackageBinding(binding_id) => {
                    record_package_imports(native, *binding_id, owner, &mut scoped_imports);
                }
                _ => {}
            }
        }
    }
    let type_scopes = PatternTypeScopes {
        aliases: &scoped_aliases,
        imports: &scoped_imports,
    };
    collect_struct_pattern_keys(
        native,
        unit,
        &children,
        &type_scopes,
        &named,
        &lets,
        struct_keys,
    );
    // The names each body resolves where it is declared, through the
    // bodies of the earlier `let` declarations it calls.
    let mut free: HashMap<usize, Vec<String>> = HashMap::default();
    for entry in &lets {
        let names = free_names(tree, &native.lets[entry.index], &named, &free, struct_keys)?;
        free.insert(entry.index, names);
    }
    let callees = native
        .expression_nodes()
        .filter_map(|(_, node)| match &node.kind {
            ExprKind::Call { expression, .. } => Some(*expression),
            _ => None,
        })
        .collect::<HashSet<_>>();
    // Build per-covergroup shadowing/skip info so `let` calls inside
    // covergroup headers and bodies expand per IEEE 1800-2023 11.12 without
    // hijacking covergroup formals, `item`, cross items, own cross labels, or
    // cross-body function names/locals.
    struct CovergroupLetContext {
        tokens: TokenRange,
        port_ranges: Vec<TokenRange>,
        body_formals: HashSet<String>,
        bound: covergroups::Bound,
        skip_exprs: HashSet<ExprId>,
        extra_scopes: Vec<(TokenRange, HashSet<String>)>,
    }
    impl CovergroupLetContext {
        fn shadows(&self, native: &Declarations, wanted: &str, at: TokenRange) -> bool {
            if self.port_ranges.iter().any(|r| contains(*r, at)) {
                return false;
            }
            self.body_formals.contains(wanted)
                || self.bound.names_item(native, wanted, at)
                || self
                    .extra_scopes
                    .iter()
                    .any(|(r, names)| contains(*r, at) && names.contains(wanted))
        }
    }
    let mut cg_contexts: Vec<CovergroupLetContext> = Vec::new();
    for cg in &native.covergroups {
        if !contains(unit.tokens, cg.tokens)
            || children.iter().any(|child| contains(*child, cg.tokens))
        {
            continue;
        }
        let mut port_ranges = Vec::new();
        let mut body_formals = HashSet::default();
        for port in covergroups::formal_ports(cg) {
            port_ranges.push(port.tokens);
            if let Some(port_name) = &port.name {
                body_formals.insert(name(port_name));
            }
        }
        let bound = covergroups::Bound::of(native, cg);
        let mut skip_exprs = HashSet::default();
        let mut extra_scopes = Vec::new();
        for item in &cg.items {
            let celox_sv_syntax::CoverageItem::Cross(cross) = item else {
                continue;
            };
            for &cross_item in &cross.items {
                skip_exprs.insert(cross_item);
            }
            let own_label = cross.label.as_ref().map(name);
            let mut cross_fns = HashSet::default();
            for body_item in &cross.body_items {
                match body_item {
                    celox_sv_syntax::CrossItem::Bins(bins) => {
                        if let Some(own) = &own_label {
                            let mut pending = vec![bins.select];
                            while let Some(sel) = pending.pop() {
                                match &native.coverage_select(sel).kind {
                                    celox_sv_syntax::SelectKind::Expression { value, .. } => {
                                        let ungrouped = expression_binding::ungroup(*value, native);
                                        if let ExprKind::Name(n) =
                                            &native.expression(ungrouped).kind
                                            && name(n) == *own
                                        {
                                            skip_exprs.insert(*value);
                                            skip_exprs.insert(ungrouped);
                                        }
                                    }
                                    celox_sv_syntax::SelectKind::And { left, right }
                                    | celox_sv_syntax::SelectKind::Or { left, right } => {
                                        pending.extend([*left, *right]);
                                    }
                                    celox_sv_syntax::SelectKind::Group(inner)
                                    | celox_sv_syntax::SelectKind::Not(inner) => {
                                        pending.push(*inner);
                                    }
                                    celox_sv_syntax::SelectKind::With { select, .. } => {
                                        pending.push(*select);
                                    }
                                    celox_sv_syntax::SelectKind::Binsof { .. } => {}
                                }
                            }
                        }
                    }
                    celox_sv_syntax::CrossItem::Function(func) => {
                        let fn_name = name(&func.name);
                        cross_fns.insert(fn_name.clone());
                        let mut fn_locals = HashSet::default();
                        fn_locals.insert(fn_name);
                        for port in func.ports.iter().flatten() {
                            if let Some(port_name) = &port.name {
                                fn_locals.insert(name(port_name));
                            }
                        }
                        let mut stmts: Vec<StatementId> = func.items.clone();
                        while let Some(sid) = stmts.pop() {
                            let stmt = native.statement(sid);
                            if let StatementKind::Declaration(
                                LocalDeclaration::Variables(v) | LocalDeclaration::Constructed(v),
                            ) = &stmt.kind
                            {
                                for var in &v.variables {
                                    fn_locals.insert(name(&var.name));
                                }
                            }
                            stmts.extend(stmt.kind.children());
                        }
                        extra_scopes.push((func.tokens, fn_locals));
                    }
                    celox_sv_syntax::CrossItem::Option(_) => {}
                }
            }
            if !cross_fns.is_empty() {
                extra_scopes.push((cross.tokens, cross_fns));
            }
        }
        cg_contexts.push(CovergroupLetContext {
            tokens: cg.tokens,
            port_ranges,
            body_formals,
            bound,
            skip_exprs,
            extra_scopes,
        });
    }

    let covergroups = &tree.spans().covergroups;
    for (id, node) in native.expression_nodes() {
        if struct_keys.contains(&id) {
            continue;
        }
        let at = node.tokens;
        if !contains(unit.tokens, at) || children.iter().any(|child| contains(*child, at)) {
            continue;
        }
        let cg_ctx = if covergroups.contain(at) {
            cg_contexts.iter().find(|cg| contains(cg.tokens, at))
        } else {
            None
        };
        if let Some(cg_ctx) = cg_ctx
            && cg_ctx.skip_exprs.contains(&id)
        {
            continue;
        }
        let (callee, arguments) = match &node.kind {
            ExprKind::Call {
                expression,
                arguments,
            } => match &native.expression(*expression).kind {
                ExprKind::Name(callee) => (callee, arguments.as_slice()),
                _ => continue,
            },
            ExprKind::Name(callee) if !callees.contains(&id) => (callee, &[][..]),
            _ => continue,
        };
        let called = name(callee);
        if let Some(cg_ctx) = cg_ctx
            && cg_ctx.shadows(native, &called, at)
        {
            continue;
        }
        let Some(binding) = visible_let(tree, &named, &called, at)? else {
            continue;
        };
        let index = binding.index;
        let declaration = &native.lets[index];
        // A nested call binds its free names before the containing let's
        // formals are substituted into the enclosing expression (11.12).
        let enclosing = lets
            .iter()
            .map(|entry| &native.lets[entry.index])
            .find(|other| contains(other.tokens, at));
        let is_formal = |wanted: &str| {
            enclosing.is_some_and(|other| other.ports.iter().any(|port| name(&port.name) == wanted))
        };
        if is_formal(&called) {
            continue;
        }
        if at.start < declaration.tokens.end {
            return Err(AnalyzerError::Parse(
                if declaration.tokens.start <= at.start {
                    format!("`let` `{called}` calls itself (IEEE 1800-2023 11.12)")
                } else {
                    format!("`let` `{called}` used before its declaration (IEEE 1800-2023 11.12)")
                },
            ));
        }
        let formals = declaration
            .ports
            .iter()
            .map(|port| Some(name(&port.name)))
            .collect::<Vec<_>>();
        let (actuals, _) = expression_binding::formal_arguments(&called, arguments, &formals)?;
        for (actual, port) in actuals.iter().zip(&declaration.ports) {
            if actual.is_none() && port.default.is_none() {
                return Err(AnalyzerError::InvalidCallArguments {
                    subroutine: called.clone(),
                    detail: format!(
                        "no actual for formal `{}`, which has no default (IEEE 1800-2023 11.12)",
                        name(&port.name)
                    ),
                });
            }
        }
        let mut qualified = Vec::new();
        let inside = (binding.scope != unit.tokens).then_some(binding.scope);
        for hidden in &free[&index] {
            if is_formal(hidden)
                || dimensions::hides_scope_item(tree, at, hidden, inside)?
                || cg_ctx.is_some_and(|cg_ctx| cg_ctx.shadows(native, hidden, at))
            {
                if unit.kind == UnitKind::Module
                    && binding.scope == unit.tokens
                    && let Some(value) = module_value(unit, native, hidden)
                    && (matches!(value, Capture::Parameter(..))
                        || !dimensions::hides_scope_item(tree, at, &name(&unit.name), None)?)
                {
                    qualified.push(value);
                    continue;
                }
                return Err(unsupported(format!(
                    "call of `let` `{called}`, whose body names `{hidden}`, which a scope around \
                     the call declares again"
                )));
            }
        }
        expansions.push(Expansion {
            call: id,
            declaration: index,
            actuals,
            qualified,
        });
    }
    Ok(())
}

struct PatternTypeScopes<'a> {
    aliases: &'a HashMap<String, Vec<ScopedTypeAlias<'a>>>,
    imports: &'a [ScopedImport],
}

#[derive(Clone, Copy)]
enum PatternType<'a> {
    Struct {
        fields: &'a [Field],
        scope_at: TokenRange,
        package: Option<&'a Unit>,
    },
    ArrayOfStruct {
        dims: usize,
        fields: &'a [Field],
        scope_at: TokenRange,
        package: Option<&'a Unit>,
    },
    NonStruct,
}

fn in_hidden_class(native: &Declarations, alias_tokens: TokenRange, at: TokenRange) -> bool {
    native
        .classes
        .iter()
        .any(|class| contains(class.tokens, alias_tokens) && !contains(class.tokens, at))
}

fn in_hidden_subroutine(native: &Declarations, alias_tokens: TokenRange, at: TokenRange) -> bool {
    native
        .subroutines
        .iter()
        .any(|sub| contains(sub.tokens, alias_tokens) && !contains(sub.tokens, at))
}

fn find_package_unit<'a>(native: &'a Declarations, package: &str) -> Option<&'a Unit> {
    native
        .units
        .iter()
        .find(|u| u.kind == UnitKind::Package && name(&u.name) == package)
}

fn lookup_package_alias<'a>(
    native: &'a Declarations,
    pkg_unit: &'a Unit,
    wanted: &str,
    at: TokenRange,
) -> Option<&'a TypeAlias> {
    pkg_unit
        .type_aliases
        .iter()
        .map(|id| native.type_alias(*id))
        .filter(|alias| {
            matches!(alias.target, TypeAliasTarget::DataType(_))
                && name(&alias.name) == wanted
                && (!contains(pkg_unit.tokens, at) || alias.tokens.start <= at.start)
        })
        .max_by_key(|alias| alias.tokens.start)
}

fn resolve_type_alias<'a>(
    native: &'a Declarations,
    scopes: &PatternTypeScopes<'a>,
    package: Option<&'a Unit>,
    wanted: &str,
    at: TokenRange,
) -> Option<(&'a TypeAlias, Option<&'a Unit>)> {
    if let Some(pkg_unit) = package {
        if let Some(alias) = lookup_package_alias(native, pkg_unit, wanted, at) {
            return Some((alias, Some(pkg_unit)));
        }
        // A package typedef can refer to a $unit typedef declared earlier.
        return resolve_unit_top_level_alias(native, wanted, at).map(|alias| (alias, None));
    }

    let local = scopes
        .aliases
        .get(wanted)
        .into_iter()
        .flatten()
        .filter(|entry| contains(entry.scope, at) && entry.alias.tokens.start <= at.start)
        .min_by_key(|entry| {
            (
                entry.scope.end - entry.scope.start,
                std::cmp::Reverse(entry.alias.tokens.start),
            )
        });

    let imported = scopes
        .imports
        .iter()
        .filter(|imp| {
            contains(imp.scope, at)
                && imp.tokens.start <= at.start
                && imp.item.as_deref().is_none_or(|sym| sym == wanted)
        })
        .filter_map(|imp| {
            let pkg_unit = find_package_unit(native, &imp.package)?;
            let alias = lookup_package_alias(native, pkg_unit, wanted, at)?;
            let explicit_rank = usize::from(imp.item.is_none());
            Some((
                alias,
                pkg_unit,
                imp.scope.end - imp.scope.start,
                explicit_rank,
                imp.tokens.start,
            ))
        })
        .min_by_key(|&(_, _, scope_len, explicit_rank, start)| {
            (scope_len, explicit_rank, std::cmp::Reverse(start))
        });

    match (local, imported) {
        (Some(local), Some((imp_alias, imp_pkg, imp_scope_len, _, _))) => {
            let local_scope_len = local.scope.end - local.scope.start;
            if imp_scope_len < local_scope_len {
                return Some((imp_alias, Some(imp_pkg)));
            }
            return Some((local.alias, None));
        }
        (Some(local), None) => return Some((local.alias, None)),
        (None, Some((imp_alias, imp_pkg, _, _, _))) => return Some((imp_alias, Some(imp_pkg))),
        (None, None) => {}
    }

    if let Some(alias) = resolve_unit_top_level_alias(native, wanted, at) {
        return Some((alias, None));
    }

    // Compilation-unit (`$unit`) package imports.
    native
        .package_bindings
        .iter()
        .filter(|binding| {
            binding.kind == celox_sv_syntax::PackageBindingKind::Import
                && binding.tokens.start <= at.start
                && !native
                    .units
                    .iter()
                    .any(|u| contains(u.tokens, binding.tokens))
        })
        .flat_map(|binding| binding.items.iter())
        .filter_map(|item| {
            let (pkg_name, explicit_rank) = match &item.kind {
                celox_sv_syntax::PackageBindingItemKind::Named { package, name: sym }
                    if name(sym) == wanted =>
                {
                    (name(package), 0usize)
                }
                celox_sv_syntax::PackageBindingItemKind::Wildcard(package) => {
                    (name(package), 1usize)
                }
                _ => return None,
            };
            let pkg_unit = find_package_unit(native, &pkg_name)?;
            let alias = lookup_package_alias(native, pkg_unit, wanted, at)?;
            Some((alias, pkg_unit, explicit_rank, item.tokens.start))
        })
        .min_by_key(|&(_, _, explicit_rank, start)| (explicit_rank, std::cmp::Reverse(start)))
        .map(|(alias, pkg_unit, _, _)| (alias, Some(pkg_unit)))
}

fn resolve_unit_top_level_alias<'a>(
    native: &'a Declarations,
    wanted: &str,
    at: TokenRange,
) -> Option<&'a TypeAlias> {
    native
        .type_aliases
        .iter()
        .filter(|alias| {
            matches!(alias.target, TypeAliasTarget::DataType(_))
                && name(&alias.name) == wanted
                && alias.tokens.start <= at.start
                && !native
                    .units
                    .iter()
                    .any(|u| contains(u.tokens, alias.tokens))
                && !in_hidden_class(native, alias.tokens, at)
                && !in_hidden_subroutine(native, alias.tokens, at)
        })
        .max_by_key(|alias| alias.tokens.start)
}

fn resolve_pattern_type<'a>(
    native: &'a Declarations,
    scopes: &PatternTypeScopes<'a>,
    mut package: Option<&'a Unit>,
    mut type_id: TypeId,
    mut dims: usize,
    mut at: TokenRange,
) -> Option<PatternType<'a>> {
    let mut visited = HashSet::default();
    visited.insert(type_id);
    loop {
        let data_type = native.data_type(type_id);
        dims += data_type.packed_dimensions.len();
        match &data_type.kind {
            DataTypeKind::Struct {
                union: false,
                fields,
                ..
            } => {
                return Some(if dims == 0 {
                    PatternType::Struct {
                        fields,
                        scope_at: at,
                        package,
                    }
                } else {
                    PatternType::ArrayOfStruct {
                        dims,
                        fields,
                        scope_at: at,
                        package,
                    }
                });
            }
            DataTypeKind::Named(segments) => {
                let (alias, alias_pkg) = match segments.as_slice() {
                    [segment] => {
                        resolve_type_alias(native, scopes, package, &name(&segment.name), at)
                    }
                    [pkg, segment] => {
                        let pkg_unit = find_package_unit(native, &name(&pkg.name))?;
                        resolve_type_alias(native, scopes, Some(pkg_unit), &name(&segment.name), at)
                    }
                    _ => None,
                }?;
                let TypeAliasTarget::DataType(next) = alias.target else {
                    return None;
                };
                dims += alias.dimensions.len();
                if !visited.insert(next) {
                    return None;
                }
                type_id = next;
                at = alias.tokens;
                package = alias_pkg;
            }
            _ => return Some(PatternType::NonStruct),
        }
    }
}

fn resolve_target_pattern_type<'a>(
    native: &'a Declarations,
    scopes: &PatternTypeScopes<'a>,
    target: ExprId,
    at: TokenRange,
) -> Option<PatternType<'a>> {
    let target = expression_binding::ungroup(target, native);
    match &native.expression(target).kind {
        ExprKind::Type(type_id) => resolve_pattern_type(native, scopes, None, *type_id, 0, at),
        ExprKind::Name(type_name) => {
            let (alias, alias_pkg) =
                resolve_type_alias(native, scopes, None, &name(type_name), at)?;
            let TypeAliasTarget::DataType(type_id) = alias.target else {
                return None;
            };
            resolve_pattern_type(
                native,
                scopes,
                alias_pkg,
                type_id,
                alias.dimensions.len(),
                alias.tokens,
            )
        }
        ExprKind::Member {
            expression,
            separator,
            name: type_name,
        } if separator == "::" => {
            let ExprKind::Name(pkg) = &native.expression(*expression).kind else {
                return None;
            };
            let pkg_unit = find_package_unit(native, &name(pkg))?;
            let (alias, alias_pkg) =
                resolve_type_alias(native, scopes, Some(pkg_unit), &name(type_name), at)?;
            let TypeAliasTarget::DataType(type_id) = alias.target else {
                return None;
            };
            resolve_pattern_type(
                native,
                scopes,
                alias_pkg,
                type_id,
                alias.dimensions.len(),
                alias.tokens,
            )
        }
        _ => None,
    }
}

/// Collect bare-identifier `PatternItem.key` expressions that name structure
/// members (not array index expressions) so `let` free-name analysis, call
/// detection and substitution leave member names untouched (IEEE 1800-2023
/// 10.9.2, 11.12).
fn collect_struct_pattern_keys<'a>(
    native: &'a Declarations,
    unit: &Unit,
    children: &[TokenRange],
    type_scopes: &PatternTypeScopes<'a>,
    named: &HashMap<String, Vec<ScopedLet>>,
    lets: &[ScopedLet],
    struct_keys: &mut HashSet<ExprId>,
) {
    let mut non_member_keys: HashSet<String> = named.keys().cloned().collect();
    for parameter in unit
        .parameters
        .iter()
        .flatten()
        .chain(&unit.body_parameters)
    {
        non_member_keys.insert(name(&parameter.name));
    }
    for decl in &native.parameter_declarations {
        for parameter in &decl.parameters {
            non_member_keys.insert(name(&parameter.name));
        }
    }
    for body_item in &native.body_items {
        if contains(unit.tokens, body_item.tokens)
            && let BodyItemKind::Loop { variable, .. } = &body_item.kind
        {
            non_member_keys.insert(name(variable));
        }
    }
    for data_type in &native.types {
        if let DataTypeKind::Enum { items, .. } = &data_type.kind {
            for item in items {
                non_member_keys.insert(name(&item.name));
            }
        }
    }
    for alias in &native.type_aliases {
        non_member_keys.insert(name(&alias.name));
    }

    let mut patterns = Vec::new();
    let mut nested_patterns = HashSet::default();
    for (id, node) in native.expression_nodes() {
        if !contains(unit.tokens, node.tokens)
            || children.iter().any(|child| contains(*child, node.tokens))
        {
            continue;
        }
        if let ExprKind::Pattern { items, .. } = &node.kind {
            patterns.push(id);
            for item in items {
                let value = expression_binding::ungroup(item.value, native);
                if matches!(native.expression(value).kind, ExprKind::Pattern { .. }) {
                    nested_patterns.insert(value);
                }
            }
        }
    }
    if patterns.is_empty() {
        return;
    }

    let mut pending: Vec<(ExprId, Option<PatternType<'_>>)> = patterns
        .into_iter()
        .filter(|id| !nested_patterns.contains(id))
        .map(|id| (id, None))
        .collect();
    while let Some((pattern_id, expected)) = pending.pop() {
        let node = native.expression(pattern_id);
        let ExprKind::Pattern { target, items } = &node.kind else {
            continue;
        };
        let effective = match target {
            Some(target) => resolve_target_pattern_type(native, type_scopes, *target, node.tokens),
            None => expected,
        };
        let is_struct = match effective {
            Some(PatternType::Struct { .. }) => true,
            Some(PatternType::ArrayOfStruct { .. } | PatternType::NonStruct) => false,
            None => {
                let enclosing = lets
                    .iter()
                    .map(|entry| &native.lets[entry.index])
                    .find(|other| contains(other.tokens, node.tokens));
                let is_formal = |wanted: &str| {
                    enclosing.is_some_and(|other| {
                        other.ports.iter().any(|port| name(&port.name) == wanted)
                    })
                };
                let has_non_name_index = items.iter().filter_map(|item| item.key).any(|key| {
                    let kind = &native.expression(key).kind;
                    !matches!(kind, ExprKind::Name(_) | ExprKind::Type(_))
                        && !matches!(kind, ExprKind::Literal(text) if text == "default")
                });
                !has_non_name_index
                    && items.iter().filter_map(|item| item.key).any(|key| {
                        let ExprKind::Name(key_name) = &native.expression(key).kind else {
                            return false;
                        };
                        let key_name = name(key_name);
                        !is_formal(&key_name) && !non_member_keys.contains(&key_name)
                    })
            }
        };
        if is_struct {
            for item in items {
                if let Some(key_id) = item.key
                    && matches!(native.expression(key_id).kind, ExprKind::Name(_))
                {
                    struct_keys.insert(key_id);
                }
            }
        }
        for (index, item) in items.iter().enumerate() {
            let value = expression_binding::ungroup(item.value, native);
            if !matches!(native.expression(value).kind, ExprKind::Pattern { .. }) {
                continue;
            }
            let child_expected = match effective {
                Some(PatternType::ArrayOfStruct {
                    dims,
                    fields,
                    scope_at,
                    package,
                }) => Some(if dims > 1 {
                    PatternType::ArrayOfStruct {
                        dims: dims - 1,
                        fields,
                        scope_at,
                        package,
                    }
                } else {
                    PatternType::Struct {
                        fields,
                        scope_at,
                        package,
                    }
                }),
                Some(PatternType::Struct {
                    fields,
                    scope_at,
                    package,
                }) => {
                    let field = match item.key {
                        None => fields.get(index),
                        Some(key_id) => match &native.expression(key_id).kind {
                            ExprKind::Name(key_name) => {
                                let wanted = name(key_name);
                                fields.iter().find(|field| name(&field.name) == wanted)
                            }
                            _ => None,
                        },
                    };
                    field.and_then(|field| {
                        resolve_pattern_type(
                            native,
                            type_scopes,
                            package,
                            field.data_type,
                            field.dimensions.len(),
                            scope_at,
                        )
                    })
                }
                Some(PatternType::NonStruct) => Some(PatternType::NonStruct),
                None => None,
            };
            pending.push((value, child_expected));
        }
    }
}

/// The names `declaration` refers to other than its formals, in its body,
/// in the defaults and in the types of its formals; for a call of another
/// `let` of `named`, the names of that one, from `free`.
fn free_names(
    tree: &AnalysisContext<'_>,
    declaration: &LetDeclaration,
    named: &HashMap<String, Vec<ScopedLet>>,
    free: &HashMap<usize, Vec<String>>,
    struct_keys: &HashSet<ExprId>,
) -> Converted<Vec<String>> {
    enum Part {
        Expression(ExprId),
        Type(TypeId),
    }
    let formals = declaration
        .ports
        .iter()
        .map(|port| name(&port.name))
        .collect::<HashSet<_>>();
    let native = tree.declarations();
    let mut pending = vec![Part::Expression(declaration.body)];
    for port in &declaration.ports {
        pending.extend(port.default.map(Part::Expression));
        pending.extend(port.data_type.map(Part::Type));
    }
    let mut names = Vec::new();
    while let Some(part) = pending.pop() {
        match part {
            Part::Expression(id) => {
                if struct_keys.contains(&id) {
                    continue;
                }
                let expression = native.expression(id);
                match &expression.kind {
                    ExprKind::Name(used) => {
                        let used = name(used);
                        if formals.contains(&used) {
                            continue;
                        }
                        match visible_let(tree, named, &used, expression.tokens)?
                            .and_then(|entry| free.get(&entry.index))
                        {
                            Some(called) => names.extend(called.iter().cloned()),
                            None => names.push(used),
                        }
                    }
                    ExprKind::Type(data_type) => pending.push(Part::Type(*data_type)),
                    _ => {}
                }
                expression.kind.map_expressions(|child| {
                    pending.push(Part::Expression(child));
                    child
                });
            }
            Part::Type(id) => {
                let data_type = native.data_type(id);
                if let DataTypeKind::Named(segments) = &data_type.kind
                    && let Some(segment) = segments.first()
                {
                    names.push(name(&segment.name));
                }
                let mut types = Vec::new();
                data_type.map_parts(
                    &mut |child| {
                        pending.push(Part::Expression(child));
                        child
                    },
                    &mut |child| {
                        types.push(child);
                        child
                    },
                );
                pending.extend(types.into_iter().map(Part::Type));
            }
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
}

/// Replace the call of `expansion` with the parenthesized body of its `let`.
fn apply(native: &mut Declarations, expansion: &Expansion, protected: &mut HashSet<ExprId>) {
    let declaration = native.lets[expansion.declaration].clone();
    let mut qualified = HashMap::default();
    let tokens = native.expression(expansion.call).tokens;
    for capture in &expansion.qualified {
        let (original, value) = match capture {
            Capture::Parameter(_, parameter) => {
                let mut alias = parameter.clone();
                alias.spelling = parameter_alias(&name(parameter));
                (
                    parameter,
                    native.push_expression(Expr {
                        kind: ExprKind::Name(alias),
                        tokens,
                    }),
                )
            }
            Capture::Signal { module, signal } => {
                let scope = native.push_expression(Expr {
                    kind: ExprKind::Name(module.clone()),
                    tokens,
                });
                let value = native.push_expression(Expr {
                    kind: ExprKind::Member {
                        expression: scope,
                        separator: ".".into(),
                        name: signal.clone(),
                    },
                    tokens,
                });
                (signal, value)
            }
        };
        // A later let may have a formal named after the declaring module.
        // The reference already denotes its declaration as a whole.
        protected.insert(value);
        qualified.insert(name(original), value);
    }
    let mut replacements = qualified.clone();
    for (port, actual) in declaration.ports.iter().zip(&expansion.actuals) {
        // A written actual belongs to the caller. A default and a formal's
        // type belong to the declaration (11.12).
        let actual = actual.unwrap_or_else(|| {
            let default = port.default.expect("the call is checked");
            if qualified.is_empty() {
                default
            } else {
                substitute(native, default, &qualified, protected)
            }
        });
        // A typed formal converts its actual as an assignment would; an
        // untyped one is the parenthesized actual (11.12).
        let tokens = native.expression(actual).tokens;
        let replacement = match port.data_type {
            Some(data_type) => {
                let data_type = if qualified.is_empty() {
                    data_type
                } else {
                    substitute_type(native, data_type, &qualified, protected)
                };
                let target = native.push_expression(Expr {
                    kind: ExprKind::Type(data_type),
                    tokens,
                });
                native.push_expression(Expr {
                    kind: ExprKind::Cast {
                        target,
                        expression: actual,
                    },
                    tokens,
                })
            }
            None => native.push_expression(Expr {
                kind: ExprKind::Group(actual),
                tokens,
            }),
        };
        replacements.insert(name(&port.name), replacement);
    }
    let body = substitute(native, declaration.body, &replacements, protected);
    native.expression_mut(expansion.call).kind = ExprKind::Group(body);
}

/// `id` with each name of `replacements` replaced, also in the types it
/// holds, such as the operand of `type(...)`, copying only the nodes above
/// a replaced name. The traversal keeps its own stack, as the parser does,
/// so that a deep body cannot exhaust the thread's.
fn substitute(
    native: &mut Declarations,
    id: ExprId,
    replacements: &HashMap<String, ExprId>,
    protected: &HashSet<ExprId>,
) -> ExprId {
    enum Step {
        Enter(ExprId),
        Leave(ExprId, Vec<ExprId>),
    }
    let mut steps = vec![Step::Enter(id)];
    let mut results: Vec<ExprId> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Enter(id) if protected.contains(&id) => results.push(id),
            Step::Enter(id) => {
                let node = native.expression(id);
                match &node.kind {
                    ExprKind::Name(used) => {
                        results.push(replacements.get(&name(used)).copied().unwrap_or(id));
                        continue;
                    }
                    ExprKind::Type(data_type) => {
                        let (data_type, tokens) = (*data_type, node.tokens);
                        let substituted =
                            substitute_type(native, data_type, replacements, protected);
                        results.push(if substituted == data_type {
                            id
                        } else {
                            native.push_expression(Expr {
                                kind: ExprKind::Type(substituted),
                                tokens,
                            })
                        });
                        continue;
                    }
                    _ => {}
                }
                let mut children = Vec::new();
                node.kind.map_expressions(|child| {
                    children.push(child);
                    child
                });
                steps.push(Step::Leave(id, children.clone()));
                steps.extend(children.into_iter().rev().map(Step::Enter));
            }
            Step::Leave(id, children) => {
                let substituted = results.split_off(results.len() - children.len());
                if substituted == children {
                    results.push(id);
                    continue;
                }
                let node = native.expression(id);
                let mut next = substituted.into_iter();
                let kind = node
                    .kind
                    .map_expressions(|_| next.next().expect("one replacement per child"));
                let tokens = node.tokens;
                results.push(native.push_expression(Expr { kind, tokens }));
            }
        }
    }
    results.pop().expect("the substituted root")
}

/// Type `id` with each name of `replacements` replaced in the expressions
/// it holds, or `id` itself when none is.
fn substitute_type(
    native: &mut Declarations,
    id: TypeId,
    replacements: &HashMap<String, ExprId>,
    protected: &HashSet<ExprId>,
) -> TypeId {
    let data_type = native.data_type(id).clone();
    let (mut expressions, mut types) = (Vec::new(), Vec::new());
    data_type.map_parts(
        &mut |child| {
            expressions.push(child);
            child
        },
        &mut |child| {
            types.push(child);
            child
        },
    );
    let substituted_expressions = expressions
        .iter()
        .map(|child| substitute(native, *child, replacements, protected))
        .collect::<Vec<_>>();
    let substituted_types = types
        .iter()
        .map(|child| substitute_type(native, *child, replacements, protected))
        .collect::<Vec<_>>();
    if substituted_expressions == expressions && substituted_types == types {
        return id;
    }
    let (mut expressions, mut types) = (
        substituted_expressions.into_iter(),
        substituted_types.into_iter(),
    );
    let copy = data_type.map_parts(
        &mut |_| expressions.next().expect("one replacement per expression"),
        &mut |_| types.next().expect("one replacement per type"),
    );
    native.push_data_type(copy)
}

#[cfg(test)]
mod tests;
