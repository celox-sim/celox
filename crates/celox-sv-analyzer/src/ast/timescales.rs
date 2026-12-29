//! Time scopes and SV 2023 timescale queries (IEEE 1800-2023 3.14, 20.4.1).

use super::*;

/// Celox's implementation-defined defaults, in powers of ten seconds.
const DEFAULT: Scale = Scale {
    unit: -9,
    precision: -12,
};

enum DisplayScope {
    Relative(String),
    Absolute(String),
}

struct ResolvedScope {
    /// The query or `$printtimescale` call that resolved the scope.
    call: system_functions::SystemCall,
    scale: Scale,
    display: DisplayScope,
}

impl ResolvedScope {
    fn value(&self) -> i32 {
        if self.call == system_functions::SystemCall::Function(SystemFunction::Timeunit) {
            self.scale.unit
        } else {
            self.scale.precision
        }
    }

    /// The report of the time scale. A relative scope is under the one `%m`
    /// names: the site's, which in an interface instance names the instance
    /// (see `interface_binding::bind_instances`).
    fn message(&self) -> String {
        let literal_name = |name: &str| name.replace('%', "%%");
        let display = match &self.display {
            DisplayScope::Absolute(name) => literal_name(name),
            DisplayScope::Relative(path) => {
                let mut name = "%m".to_string();
                if !path.is_empty() {
                    name.push('.');
                    name.push_str(&literal_name(path));
                }
                name
            }
        };
        let time = |exponent: i32| {
            let n = (exponent + 15) as usize;
            format!(
                "{}{}",
                [1, 10, 100][n % 3],
                ["fs", "ps", "ns", "us", "ms", "s"][n / 3]
            )
        };
        // SystemTaskArg::Str stores the source spelling of string contents.
        format!(
            "Time scale of ({display}) is {} / {}",
            time(self.scale.unit),
            time(self.scale.precision)
        )
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
    }
}

#[derive(Debug, Clone, Copy)]
struct Scale {
    unit: i32,
    precision: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    Definition,
    Package,
}

#[derive(Debug, Clone)]
struct Scope {
    // Keep the authored name for queries inside the scope and for diagnostics.
    name: String,
    qualified: Option<Box<str>>,
    kind: ScopeKind,
    start: usize,
    end: usize,
    scale: Scale,
    time_items_end: usize,
    specified: (bool, bool),
    instances: HashMap<String, (interface_binding::InstanceKey, String)>,
    // Nested modules in different parents can have the same name (23.4).
    // Point at the lexical scope in its own unit rather than a global name.
    implicit_instances: HashMap<String, (crate::source_tree::SourceText, usize)>,
    nested: bool,
    /// Celox generated the source that declares the scope (see
    /// [`generated_source`]).
    generated: bool,
}

impl Scope {
    fn definition_key(&self) -> &str {
        self.qualified.as_deref().unwrap_or(&self.name)
    }
}

/// Whether Celox generated the source at `path`, such as the wrapper of an
/// SV interface a Veryl module instantiates: such paths are written in
/// angle brackets, as `<sv-interface-behavior>`.
fn generated_source(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|path| path.starts_with('<') && path.ends_with('>'))
}

#[derive(Debug, Clone)]
struct Unit {
    scale: Scale,
    scopes: Vec<Scope>,
    parents: Vec<Option<usize>>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Timescales {
    // Identical expanded tokens have identical native scope positions. Content keys
    // remain valid when ParsedSource values move or their trees are dropped.
    units: HashMap<crate::source_tree::SourceText, Arc<Unit>>,
    definitions: HashMap<String, Scope>,
    packages: HashMap<String, Scope>,
    precision: Option<i32>,
    instantiated: HashSet<String>,
    roots: Option<HashSet<String>>,
    configured_roots: HashMap<String, String>,
    specified: [u8; 2],
    options: crate::AnalysisOptions,
}

/// Whether this module also denotes a top instance in an absolute name.
/// Simulator-selected roots take precedence over inferred tops.
pub(super) fn is_design_root(tree: &AnalysisContext<'_>, name: &str) -> bool {
    tree.timescale.design.is_root(name)
}

/// The options the design was analyzed with.
pub(super) fn analysis_options(tree: &AnalysisContext<'_>) -> crate::AnalysisOptions {
    tree.timescale.design.options.clone()
}

/// The hierarchical path of interface instance `name` inside the instance
/// at `parent`, which time messages of its body are prefixed with.
pub(super) fn interface_instance(parent: Option<&str>, name: &str) -> Arc<str> {
    match parent {
        Some(parent) => format!("{parent}.{name}").into(),
        None => name.into(),
    }
}

#[cfg(test)]
thread_local! {
    static COLLECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PARENT_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SCOPE_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The time scopes of the design, and those of the source being analyzed.
#[derive(Default)]
pub(super) struct QueryContext {
    design: Arc<Timescales>,
    prepared: Option<PreparedTree>,
    configured_parent: Option<String>,
}

struct PreparedTree {
    address: usize,
    unit: Arc<Unit>,
}

/// The time scopes of `design` with those of `tree`, which queries of the
/// tree's scopes read.
pub(super) fn for_tree(design: Arc<Timescales>, tree: &SyntaxTree) -> Converted<Arc<QueryContext>> {
    for_module(design, tree, None)
}

pub(super) fn for_module(
    design: Arc<Timescales>,
    tree: &SyntaxTree,
    configured_parent: Option<&str>,
) -> Converted<Arc<QueryContext>> {
    let source = key(tree);
    // Missing sources and type-specialized trees contribute to the same design.
    // Collect and merge once, before any query or module-body analysis.
    let (design, unit) = if let Some(unit) = design.units.get(&source) {
        let unit = unit.clone();
        (design, unit)
    } else {
        let design = Arc::new(design.including_tree(tree)?);
        let unit = design.units[&source].clone();
        (design, unit)
    };
    let prepared = Some(PreparedTree {
        address: tree as *const SyntaxTree as usize,
        unit,
    });
    Ok(Arc::new(QueryContext {
        design,
        prepared,
        configured_parent: configured_parent.map(str::to_owned),
    }))
}

fn key(tree: &SyntaxTree) -> crate::source_tree::SourceText {
    tree.source_text().clone()
}

fn exponent(number: &str, suffix: &str) -> Converted<i32> {
    let number = number.replace('_', "");
    let number = number.trim();
    let number = number
        .split_once('.')
        .map_or(Some(number), |(whole, fractional)| {
            fractional.chars().all(|c| c == '0').then_some(whole)
        });
    let magnitude = match number.and_then(|number| number.parse::<u16>().ok()) {
        Some(1) => 0,
        Some(10) => 1,
        Some(100) => 2,
        _ => {
            return Err(unsupported(
                "time unit or precision magnitude (expected 1, 10, or 100)",
            ));
        }
    };
    let base = match suffix.trim() {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ns" => -9,
        "ps" => -12,
        "fs" => -15,
        _ => return Err(unsupported("time unit or precision suffix")),
    };
    Ok(base + magnitude)
}

fn declaration(value: &celox_sv_syntax::TimeDeclaration) -> Converted<(Option<i32>, Option<i32>)> {
    let convert = |value: &celox_sv_syntax::TimeValue| exponent(&value.magnitude, &value.unit);
    Ok((
        value.unit.as_ref().map(convert).transpose()?,
        value.precision.as_ref().map(convert).transpose()?,
    ))
}

fn merge(
    target: &mut (Option<i32>, Option<i32>),
    value: (Option<i32>, Option<i32>),
) -> Converted<()> {
    for (previous, next) in [(&mut target.0, value.0), (&mut target.1, value.1)] {
        if let Some(next) = next {
            if previous.is_some_and(|previous| previous != next) {
                return Err(unsupported(
                    "conflicting timeunit or timeprecision declarations",
                ));
            }
            *previous = Some(next);
        }
    }
    Ok(())
}

/// Scope positions are native token indices, shared by all native expression
/// and declaration IDs, including macro expansions.
/// An uninstantiated portless nested module or program has one implicit
/// instance in its parent (IEEE 1800-2023 23.4 and 24.3). An explicit
/// instantiation must name this lexical declaration.
pub(super) fn implicit_modules(
    native: &celox_sv_syntax::Declarations,
) -> Result<HashSet<usize>, AnalyzerError> {
    let mut implicit = HashSet::default();
    if native.nested_units.is_empty() {
        return Ok(implicit);
    }
    for parent in native.all_units().filter(|unit| !unit.children.is_empty()) {
        let mut names = HashSet::default();
        for &id in &parent.children {
            let child = native.unit(id);
            if !child.kind.is_module_like() || child.external {
                continue;
            }
            let name = normalize_identifier(&child.name.spelling);
            if !names.insert(name.clone()) {
                return Err(AnalyzerError::DuplicateModule { name }
                    .with_location(procedural::source_span_in(child.header, native)));
            }
            if child.ports.is_empty() {
                implicit.insert(child.tokens.start);
            }
        }
    }
    for instance in &native.instantiations {
        let name = normalize_identifier(&instance.name.spelling);
        if let Some(child) = crate::source_tree::visible_nested_unit(native, &name, instance.tokens)
        {
            implicit.remove(&child.tokens.start);
        }
    }
    Ok(implicit)
}

/// An implicit instance containing only time declarations has no objects
/// or processes to elaborate. Keep the lexical time scope without exporting
/// it as a separately selectable root in the global module namespace.
pub(crate) fn time_only(
    child: &celox_sv_syntax::Unit,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    child.kind == celox_sv_syntax::UnitKind::Module
        && child.parameters.is_none()
        && child.items.iter().all(|id| {
            matches!(
                native.body_item(*id).kind,
                celox_sv_syntax::BodyItemKind::Time(_)
            )
        })
}

pub(super) fn time_only_modules(
    native: &celox_sv_syntax::Declarations,
) -> Result<HashSet<usize>, AnalyzerError> {
    let mut implicit = implicit_modules(native)?;
    for child in &native.nested_units {
        if !time_only(child, native) {
            implicit.remove(&child.tokens.start);
        }
    }
    Ok(implicit)
}

/// Reuse the same lexical instance selection as time-scope queries.
pub(super) fn implicit_module(
    tree: &AnalysisContext<'_>,
    parent: &celox_sv_syntax::Unit,
    child: &celox_sv_syntax::Unit,
) -> Converted<bool> {
    let native = tree.declarations();
    if time_only(child, native) {
        return Ok(false);
    }
    if let Some(unit) = tree.timescale.design.units.get(&key(tree))
        && let Ok(i) = unit
            .scopes
            .binary_search_by_key(&parent.tokens.start, |scope| scope.start)
    {
        return Ok(unit.scopes[i]
            .implicit_instances
            .get(&normalize_identifier(&child.name.spelling))
            .is_some_and(|(_, index)| unit.scopes[*index].start == child.tokens.start));
    }
    Ok(implicit_modules(native)?.contains(&child.tokens.start))
}

fn scope_node(unit: &celox_sv_syntax::Unit, tree: &SyntaxTree) -> Scope {
    let native = tree.declarations();
    let name = normalize_identifier(&unit.name.spelling);
    let key = tree.module_key(unit);
    Scope {
        qualified: (key != name).then(|| key.into()),
        name,
        kind: if unit.kind == celox_sv_syntax::UnitKind::Package {
            ScopeKind::Package
        } else {
            ScopeKind::Definition
        },
        start: unit.tokens.start,
        end: unit.tokens.end,
        scale: DEFAULT,
        time_items_end: unit
            .items
            .iter()
            .map(|id| native.body_item(*id))
            .find(|item| !matches!(item.kind, celox_sv_syntax::BodyItemKind::Time(_)))
            .map_or(unit.body.end, |item| item.tokens.start),
        specified: (false, false),
        generated: false,
        instances: HashMap::default(),
        implicit_instances: HashMap::default(),
        nested: false,
    }
}

/// Syntax scopes are sorted by start and either nest or are disjoint. Each
/// scope is pushed and popped at most once, including in flat generated files.
fn scope_parents(scopes: &[Scope]) -> Vec<Option<usize>> {
    let mut parents = Vec::with_capacity(scopes.len());
    let mut active: Vec<usize> = Vec::new();
    for (i, scope) in scopes.iter().enumerate() {
        while let Some(&parent) = active.last() {
            #[cfg(test)]
            PARENT_CHECKS.with(|count| count.set(count.get() + 1));
            if scopes[parent].start < scope.start && scope.end < scopes[parent].end {
                break;
            }
            active.pop();
        }
        parents.push(active.last().copied());
        active.push(i);
    }
    parents
}

fn scope_at(scopes: &[Scope], parents: &[Option<usize>], at: usize) -> Option<usize> {
    let mut candidate = scopes
        .partition_point(|scope| {
            #[cfg(test)]
            SCOPE_CHECKS.with(|count| count.set(count.get() + 1));
            scope.start <= at
        })
        .checked_sub(1);
    while let Some(i) = candidate {
        #[cfg(test)]
        SCOPE_CHECKS.with(|count| count.set(count.get() + 1));
        if at < scopes[i].end {
            return Some(i);
        }
        candidate = parents[i];
    }
    None
}

fn time_declarations(unit: Option<i32>, precision: Option<i32>) -> String {
    fn literal(exponent: i32) -> String {
        let suffix = match exponent.div_euclid(3) {
            -5 => "fs",
            -4 => "ps",
            -3 => "ns",
            -2 => "us",
            -1 => "ms",
            _ => "s",
        };
        format!("{}{suffix}", 10u32.pow(exponent.rem_euclid(3) as u32))
    }
    let mut declarations = String::new();
    if let Some(unit) = unit {
        declarations.push_str(&format!("timeunit {};\n", literal(unit)));
    }
    if let Some(precision) = precision {
        declarations.push_str(&format!("timeprecision {};\n", literal(precision)));
    }
    declarations
}

pub(crate) fn generated_source_declarations_from_parsed(
    parsed: &[&crate::ParsedSource],
    roots: Option<&[&str]>,
    options: crate::AnalysisOptions,
) -> Converted<String> {
    let mut scales = Timescales::collect_with_options(
        &parsed
            .iter()
            .map(|source| (source.tree(), source.path()))
            .collect::<Vec<_>>(),
        options,
    )?;
    if let Some(roots) = roots {
        scales.select_roots(roots);
    }
    Ok(scales.generated_declarations())
}

pub(crate) fn generated_source_declarations(
    sources: &[(&str, &Path)],
    roots: Option<&[&str]>,
    options: crate::AnalysisOptions,
) -> Converted<String> {
    // The declarations a `duplicate_module` diagnostic leaves out declare
    // no time units of the design.
    let trees = crate::source_tree::parse_units(sources, options.first_duplicate_module)?;
    let mut scales = Timescales::collect_with_options(
        &trees
            .iter()
            .zip(sources)
            .map(|((tree, _), (_, path))| (tree, *path))
            .collect::<Vec<_>>(),
        options,
    )?;
    if let Some(roots) = roots {
        scales.select_roots(roots);
    }
    Ok(scales.generated_declarations())
}

/// Validate authored native queries, including operands discarded by folding.
pub(super) fn validate_queries(
    tree: &AnalysisContext<'_>,
    candidates: &[celox_sv_syntax::ExprId],
    scope: &crate::source_tree::Ranges,
    excluded: &crate::source_tree::Ranges,
) -> Converted<()> {
    let native = tree.declarations();
    let facts = validation::Facts::of(tree);
    let (callees, statements) = (&facts.callees, &facts.expression_statements);
    for &id in candidates {
        let Some((name, _)) = call_parts(id, native) else {
            continue;
        };
        if matches!(name, "$timeunit" | "$timeprecision" | "$printtimescale") {
            let at = native.expression(id).tokens.start;
            if !scope.covers(at) || excluded.covers(at) || callees.contains(&id) {
                continue;
            }
            let site = if statements.contains(&id) {
                system_functions::CallSite::Statement(system_functions::Body::Subroutine)
            } else {
                system_functions::CallSite::Expression
            };
            if name == "$printtimescale" {
                print_message(id, tree, site)?;
            } else {
                query(id, tree)?;
            }
        }
    }
    Ok(())
}

fn call_parts(
    root: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Option<(&str, Option<&[celox_sv_syntax::Argument]>)> {
    use celox_sv_syntax::ExprKind;
    let (callee, arguments) = match &native.expression(root).kind {
        ExprKind::Call {
            expression,
            arguments,
        } => (*expression, Some(arguments.as_slice())),
        ExprKind::Name(_) => (root, None),
        _ => return None,
    };
    let ExprKind::Name(name) = &native.expression(callee).kind else {
        return None;
    };
    Some((&name.spelling, arguments))
}

pub(super) fn is_query(
    root: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
) -> bool {
    call_parts(root, native).is_some_and(|(name, _)| matches!(name, "$timeunit" | "$timeprecision"))
}

fn design_path(
    mut root: celox_sv_syntax::ExprId,
    native: &celox_sv_syntax::Declarations,
) -> Converted<(bool, Vec<String>)> {
    use celox_sv_syntax::ExprKind;
    let mut path = Vec::new();
    loop {
        match &native.expression(root).kind {
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                path.push(normalize_identifier(&name.spelling));
                root = *expression;
            }
            ExprKind::Name(name) => {
                path.push(normalize_identifier(&name.spelling));
                break;
            }
            ExprKind::Select { .. } => {
                return Err(unsupported("selected design element in timescale query"));
            }
            _ => return Err(unsupported("timescale query design-element argument")),
        }
    }
    path.reverse();
    let absolute = path.first().is_some_and(|name| name == "$root");
    if absolute {
        path.remove(0);
    }
    if path.is_empty() || path.iter().any(|name| name.starts_with('$')) {
        return Err(unsupported("timescale query design-element argument"));
    }
    Ok((absolute, path))
}

/// Resolve the scale of a closed module before building the package and
/// interface tables. Require a single scope with the global precision.
pub(crate) fn standalone(
    tree: &SyntaxTree,
    name: &str,
    options: &crate::AnalysisOptions,
) -> Option<(i32, i32)> {
    let scales =
        Timescales::collect_with_options(&[(tree, tree.compilation_path())], options.clone())
            .ok()?;
    let (unit, precision) = scales.scope_scale(name)?;
    (precision == scales.global_precision()).then_some((unit, precision))
}

impl Timescales {
    /// Retain the child selected at each instance of a configured module.
    pub(super) fn bind_configuration(&mut self, plan: &interfaces::NativeInterfacePlan) {
        self.configured_roots.clone_from(&plan.root_names);
        for (alias, children) in &plan.configured_children {
            let original = plan.modules.get(alias).map_or(alias, |plan| &plan.original);
            if let Some(mut scope) = self.definitions.get(original).cloned() {
                for (key, target) in scope.instances.values_mut() {
                    if let Some(selected) = children.get(key) {
                        // A generic interface specialization uses the time
                        // declarations of its authored module. Path-specific
                        // parents have a time scope of their own below.
                        let scope = if plan.configured_children.contains_key(selected) {
                            selected
                        } else {
                            plan.modules.get(selected).map_or(selected, |p| &p.original)
                        };
                        target.clone_from(scope);
                    }
                }
                self.definitions.insert(alias.clone(), scope);
            }
        }
    }

    pub(super) fn has_mixed_timescales(&self) -> bool {
        self.specified.contains(&3)
    }

    /// The design elements that take the default time unit or precision
    /// while others declare theirs (IEEE 1800-2023 3.14.2.3), by name, with
    /// whether the unit and whether the precision is the default.
    pub(super) fn defaulted_elements(&self) -> Vec<(String, bool, bool)> {
        let [unit, precision] = self.specified.map(|specified| specified == 3);
        let mut elements: Vec<_> = self
            .definitions
            .values()
            .chain(self.packages.values())
            // A module Celox generates, such as the wrapper of an SV
            // interface a Veryl module instantiates, copies the time
            // declarations of the element it stands for, which is named.
            .filter(|scope| !scope.generated)
            .map(|scope| {
                (
                    scope.name.clone(),
                    unit && !scope.specified.0,
                    precision && !scope.specified.1,
                )
            })
            .filter(|(_, unit, precision)| *unit || *precision)
            .collect();
        elements.sort();
        elements.dedup();
        elements
    }

    /// The error of a design that mixes declared and default time units or
    /// precisions, unless its analysis allows that.
    fn check_mixed(&self) -> Converted<()> {
        if !self.has_mixed_timescales() || self.options.allow_mixed_timescales {
            return Ok(());
        }
        const SHOWN: usize = 8;
        let elements = self.defaulted_elements();
        let mut names = elements
            .iter()
            .take(SHOWN)
            .map(|(name, unit, precision)| {
                let missing = match (unit, precision) {
                    (true, true) => "unit or precision",
                    (true, false) => "unit",
                    _ => "precision",
                };
                format!("`{name}` declares no time {missing}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        if elements.len() > SHOWN {
            names.push_str(&format!(" and {} more", elements.len() - SHOWN));
        }
        Err(unsupported(format!(
            "mixed explicit and default time units or precisions across design elements: {names}"
        )))
    }

    pub(super) fn scope_scale(&self, name: &str) -> Option<(i32, i32)> {
        let scope = self
            .definitions
            .get(name)
            .or_else(|| self.packages.get(name))?;
        Some((scope.scale.unit, scope.scale.precision))
    }

    pub(super) fn global_precision(&self) -> i32 {
        self.precision.unwrap_or(DEFAULT.precision)
    }
    fn including_tree(&self, tree: &SyntaxTree) -> Converted<Self> {
        let local = Self::collect_with_options(&[(tree, Path::new(""))], self.options.clone())?;
        let specified = [
            self.specified[0] | local.specified[0],
            self.specified[1] | local.specified[1],
        ];
        let mut design = self.clone();
        design.specified = specified;
        design.precision = self.precision.into_iter().chain(local.precision).min();
        design.units.extend(local.units);
        design.definitions.extend(local.definitions);
        design.packages.extend(local.packages);
        design.instantiated.extend(local.instantiated);
        design.check_mixed()?;
        // Explicit simulator roots remain authoritative; otherwise the merged
        // instantiation set determines inferred roots across all sources.
        Ok(design)
    }

    pub(super) fn select_roots(&mut self, roots: &[&str]) {
        self.roots = Some(roots.iter().map(|name| (*name).to_string()).collect());
    }

    fn is_root(&self, name: &str) -> bool {
        if self.definitions.get(name).is_some_and(|scope| scope.nested) {
            return false;
        }
        self.roots.as_ref().map_or_else(
            || !self.instantiated.contains(name),
            |roots| roots.contains(name),
        )
    }

    pub(super) fn generated_declarations(&self) -> String {
        let unit = self
            .definitions
            .values()
            .filter(|scope| self.is_root(scope.definition_key()))
            .map(|scope| scope.scale.unit)
            .min()
            .unwrap_or(DEFAULT.unit);
        time_declarations(
            (self.specified[0] == 2).then_some(unit),
            (self.specified[1] == 2).then_some(self.precision.unwrap_or(DEFAULT.precision)),
        )
    }

    pub(super) fn declaration_statements(&self, name: &str) -> Converted<String> {
        let scope = self
            .definitions
            .get(name)
            .ok_or_else(|| unsupported(format!("unknown time scope `{name}`")))?;
        Ok(time_declarations(
            scope.specified.0.then_some(scope.scale.unit),
            scope.specified.1.then_some(scope.scale.precision),
        ))
    }

    #[cfg(test)]
    pub(super) fn collect(trees: &[(&SyntaxTree, &Path)]) -> Converted<Self> {
        Self::collect_with_options(trees, crate::AnalysisOptions::default())
    }

    pub(super) fn collect_with_options(
        trees: &[(&SyntaxTree, &Path)],
        options: crate::AnalysisOptions,
    ) -> Converted<Self> {
        #[cfg(test)]
        COLLECTIONS.with(|count| count.set(count.get() + 1));
        let default = match options.default_timescale {
            Some((unit, precision))
                if (-15..=2).contains(&unit)
                    && (-15..=2).contains(&precision)
                    && precision <= unit =>
            {
                Scale { unit, precision }
            }
            Some(_) => return Err(unsupported("invalid default time unit or precision")),
            None => DEFAULT,
        };
        let mut design = Self {
            precision: options.default_timescale.map(|(_, precision)| precision),
            options: options.clone(),
            ..Self::default()
        };
        // Each bit records whether a design element uses a default (1) or an
        // explicit/inherited setting (2), independently for unit and precision.
        let mut specified = [0u8; 2];
        for (tree, path) in trees {
            let native = tree.declarations();
            let generated = generated_source(path);
            let mut scopes: Vec<_> = native
                .all_units()
                .map(|unit| Scope {
                    generated,
                    ..scope_node(unit, tree)
                })
                .collect();
            scopes.sort_by_key(|s| s.start);
            let parents = scope_parents(&scopes);
            let mut declarations = vec![(None, None); scopes.len()];
            let mut unit_decl = (None, None);
            let unit_time_items_end = native
                .source_items
                .iter()
                .find(|item| {
                    !matches!(item.kind, celox_sv_syntax::SourceItemKind::Declaration(id)
                    if matches!(native.body_item(id).kind, celox_sv_syntax::BodyItemKind::Time(_)))
                })
                .map_or(usize::MAX, |item| item.tokens.start);
            for value in &native.time_declarations {
                let at = value.tokens.start;
                let value = declaration(value)?;
                if let Some(p) = value.1 {
                    design.precision = Some(design.precision.map_or(p, |old| old.min(p)));
                }
                let target = scope_at(&scopes, &parents, at);
                let time_items_end =
                    target.map_or(unit_time_items_end, |i| scopes[i].time_items_end);
                let previous = target.map_or(&mut unit_decl, |i| &mut declarations[i]);
                if (previous.0.is_none() && value.0.is_some()
                    || previous.1.is_none() && value.1.is_some())
                    && at >= time_items_end
                {
                    return Err(unsupported(
                        "timeunit or timeprecision first declared after other scope items",
                    ));
                }
                merge(previous, value)?;
            }
            let mut directives = Vec::new();
            for directive in &native.time_directives {
                let scale = match &directive.kind {
                    celox_sv_syntax::TimeDirectiveKind::Scale { unit, precision } => {
                        let scale = Scale {
                            unit: exponent(&unit.magnitude, &unit.unit)?,
                            precision: exponent(&precision.magnitude, &precision.unit)?,
                        };
                        if scale.precision > scale.unit {
                            return Err(unsupported("timeprecision coarser than timeunit"));
                        }
                        design.precision = Some(
                            design
                                .precision
                                .map_or(scale.precision, |old| old.min(scale.precision)),
                        );
                        Some(scale)
                    }
                    celox_sv_syntax::TimeDirectiveKind::Reset => None,
                };
                directives.push((directive.tokens.start, scale));
            }
            // Every authored instance contributes to root inference. Only direct
            // unit instances are visible without elaborated generate paths.
            for instance in &native.instantiations {
                design
                    .instantiated
                    .insert(tree.instantiated_key(instance).to_owned());
            }
            let implicit = implicit_modules(native)?;
            for unit in native.all_units() {
                let Some(i) = scopes
                    .binary_search_by_key(&unit.tokens.start, |scope| scope.start)
                    .ok()
                else {
                    continue;
                };
                for &child in &unit.children {
                    let child = native.unit(child);
                    if implicit.contains(&child.tokens.start)
                        && let Ok(index) =
                            scopes.binary_search_by_key(&child.tokens.start, |s| s.start)
                    {
                        scopes[i].implicit_instances.insert(
                            normalize_identifier(&child.name.spelling),
                            (key(tree), index),
                        );
                    }
                }
                let mut items = unit.items.clone();
                while let Some(id) = items.pop() {
                    match &native.body_item(id).kind {
                        celox_sv_syntax::BodyItemKind::Region(children) => items.extend(children),
                        celox_sv_syntax::BodyItemKind::Instance(call) => {
                            let instance = native.instantiation(*call);
                            let target = tree.instantiated_key(instance);
                            for (index, declarator) in instance.instances.iter().enumerate() {
                                if declarator.dimensions.is_empty() {
                                    scopes[i].instances.insert(
                                        normalize_identifier(&declarator.name.spelling),
                                        ((id, index), target.to_owned()),
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            directives.sort_by_key(|(at, _)| *at);
            let unit = Scale {
                unit: unit_decl.0.unwrap_or(default.unit),
                precision: unit_decl.1.unwrap_or(default.precision),
            };
            if unit.precision > unit.unit {
                return Err(unsupported("timeprecision coarser than timeunit"));
            }
            for i in 0..scopes.len() {
                let enclosing = parents[i].map(|parent| {
                    let scope = &scopes[parent];
                    (scope.scale, scope.specified)
                });
                let inherited = enclosing
                    .or_else(|| {
                        let before = directives.partition_point(|(at, _)| *at < scopes[i].start);
                        before
                            .checked_sub(1)
                            .map(|i| &directives[i])
                            .and_then(|(_, scale)| scale.map(|scale| (scale, (true, true))))
                    })
                    .unwrap_or((unit, (unit_decl.0.is_some(), unit_decl.1.is_some())));
                let (inherited, inherited_specified) = inherited;
                scopes[i].specified = (
                    declarations[i].0.is_some() || inherited_specified.0,
                    declarations[i].1.is_some() || inherited_specified.1,
                );
                specified[0] |= if scopes[i].specified.0 { 2 } else { 1 };
                specified[1] |= if scopes[i].specified.1 { 2 } else { 1 };
                scopes[i].scale = Scale {
                    unit: declarations[i].0.unwrap_or(inherited.unit),
                    precision: declarations[i].1.unwrap_or(inherited.precision),
                };
                // Relaxed designs may mix explicit precision with the default.
                // Both contribute to the global simulation precision.
                let precision = scopes[i].scale.precision;
                design.precision =
                    Some(design.precision.map_or(precision, |old| old.min(precision)));
                if scopes[i].scale.precision > scopes[i].scale.unit {
                    return Err(unsupported("timeprecision coarser than timeunit"));
                }
                scopes[i].nested = parents[i].is_some();
                let table = match scopes[i].kind {
                    ScopeKind::Definition => &mut design.definitions,
                    ScopeKind::Package => &mut design.packages,
                };
                let key = scopes[i].definition_key();
                if !scopes[i].nested || !table.contains_key(key) {
                    table.insert(key.to_owned(), scopes[i].clone());
                }
            }
            design.units.insert(
                key(tree),
                Arc::new(Unit {
                    scale: unit,
                    scopes,
                    parents,
                }),
            );
        }
        design.specified = specified;
        design.check_mixed()?;
        Ok(design)
    }

    /// The time units of the simulation, which counts the global time
    /// precision (3.14.3), in one time unit of the scope of `node`.
    fn time_divisor_in_unit(&self, at: usize, unit: &Unit) -> Option<u64> {
        self.ticks_in(at, unit, |scale| scale.unit)
    }

    /// The time units of the simulation in one time precision step of the
    /// scope of `node` (3.14.1).
    fn precision_divisor_in_unit(&self, at: usize, unit: &Unit) -> Option<u64> {
        // A precision finer than the simulation's step rounds to whole
        // steps.
        Some(
            self.ticks_in(at, unit, |scale| scale.precision)
                .unwrap_or(1),
        )
    }

    /// The time precision steps of the scope of `node` in one time unit of
    /// the simulation: more than one where the scope's precision is finer
    /// than the global precision, and its delays round again to whole
    /// simulation steps (3.14.1, 3.14.3).
    fn precision_steps_per_tick_in_unit(&self, at: usize, unit: &Unit) -> Option<u64> {
        let scale =
            scope_at(&unit.scopes, &unit.parents, at).map_or(unit.scale, |i| unit.scopes[i].scale);
        let precision = self.precision.unwrap_or(DEFAULT.precision);
        Some(10u64.pow(u32::try_from(precision - scale.precision).unwrap_or(0)))
    }

    /// The time units of the simulation in `10^exponent(scale)` seconds,
    /// where `scale` is the time scale of the scope at `at`; `None` when that
    /// is less than one. The simulation counts the global precision (3.14.3),
    /// which only a scope with the default time scale, such as the
    /// compilation unit after a `timescale directive (3.14.2.3), can be
    /// coarser than.
    fn ticks_in(&self, at: usize, unit: &Unit, exponent: impl Fn(&Scale) -> i32) -> Option<u64> {
        // No unit is longer than 100 s or precision finer than 1 fs.
        u32::try_from(self.exponent_in(at, unit, exponent))
            .ok()
            .map(|power| 10u64.pow(power))
    }

    fn exponent_in(&self, at: usize, unit: &Unit, exponent: impl Fn(&Scale) -> i32) -> i32 {
        let scale =
            scope_at(&unit.scopes, &unit.parents, at).map_or(unit.scale, |i| unit.scopes[i].scale);
        exponent(&scale) - self.global_precision()
    }

    fn resolve(
        &self,
        call: celox_sv_syntax::ExprId,
        tree: &SyntaxTree,
        unit: &Unit,
        site: system_functions::CallSite,
        interface_types: &HashMap<String, String>,
        configured_parent: Option<&str>,
    ) -> Converted<ResolvedScope> {
        let native = tree.declarations();
        let (name, arguments) =
            call_parts(call, native).ok_or_else(|| unsupported("timescale query name"))?;
        let args = arguments.map(|args| {
            args.iter()
                .map(|arg| {
                    if arg.value.is_some() {
                        system_functions::Arg::Given
                    } else {
                        system_functions::Arg::Omitted
                    }
                })
                .collect::<Vec<_>>()
        });
        let named = arguments.is_some_and(|args| args.iter().any(|arg| arg.name.is_some()));
        let checked = system_functions::check_call(
            name,
            (!named).then_some(args.as_deref().unwrap_or(&[])),
            site,
        )?;
        let at = native.expression(call).tokens.start;
        let current = scope_at(&unit.scopes, &unit.parents, at).map(|i| &unit.scopes[i]);
        let current = current.map(|scope| {
            configured_parent
                .and_then(|name| self.definitions.get(name))
                .filter(|configured| {
                    scope.kind == ScopeKind::Definition
                        && configured.definition_key() == scope.definition_key()
                })
                .unwrap_or(scope)
        });
        let mut display = match current {
            Some(scope) if scope.kind == ScopeKind::Package => {
                DisplayScope::Absolute(scope.name.clone())
            }
            Some(_) => DisplayScope::Relative(String::new()),
            None => DisplayScope::Absolute("$unit".into()),
        };
        let scale = if arguments.is_none_or(|args| args.is_empty()) {
            current.map_or(unit.scale, |s| s.scale)
        } else {
            let argument = arguments
                .and_then(|args| args.first())
                .and_then(|arg| arg.value)
                .ok_or_else(|| unsupported("timescale query design-element argument"))?;
            match &native.expression(argument).kind {
                celox_sv_syntax::ExprKind::Name(name) if name.spelling == "$unit" => {
                    display = DisplayScope::Absolute("$unit".into());
                    unit.scale
                }
                celox_sv_syntax::ExprKind::Name(name) if name.spelling == "$root" => {
                    display = DisplayScope::Absolute("$root".into());
                    let precision = self.precision.unwrap_or(DEFAULT.precision);
                    Scale {
                        unit: precision,
                        precision,
                    }
                }
                _ => {
                    let (absolute, path) = design_path(argument, native)?;
                    let first = &path[0];
                    let (mut target, start) = if !absolute
                        && let Some(interface) = interface_types.get(first)
                        && let Some(target) = self.definitions.get(interface)
                    {
                        display = DisplayScope::Relative(path.join("."));
                        (target, 1)
                    } else if !absolute
                        && current.is_some_and(|s| {
                            s.instances.contains_key(first)
                                || s.implicit_instances.contains_key(first)
                        })
                    {
                        display = DisplayScope::Relative(path.join("."));
                        (current.unwrap(), 0)
                    } else if self.is_root(first)
                        && let Some(root) = self
                            .definitions
                            .get(self.configured_roots.get(first).unwrap_or(first))
                    {
                        display = DisplayScope::Absolute(path.join("."));
                        // A root instance is part of the hierarchy and takes
                        // precedence over a same-named global package.
                        (root, 1)
                    } else if !absolute
                        && path.len() == 1
                        && let Some(package) = self.packages.get(first)
                    {
                        display = DisplayScope::Absolute(path.join("."));
                        // Package and definition names have separate global
                        // namespaces (3.13). An instantiated module type with
                        // this spelling does not hide the package.
                        (package, 1)
                    } else {
                        if !self.is_root(first)
                            && (absolute || current.is_none_or(|scope| scope.name != *first))
                            && self.definitions.contains_key(first)
                        {
                            return Err(unsupported(format!(
                                "timescale query names module type `{first}`, not an instance"
                            )));
                        }
                        display = if !absolute && current.is_some_and(|scope| scope.name == *first)
                        {
                            DisplayScope::Relative(path[1..].join("."))
                        } else {
                            DisplayScope::Absolute(path.join("."))
                        };
                        (
                            current
                                .filter(|scope| !absolute && scope.name == *first)
                                .or_else(|| self.definitions.get(first))
                                .ok_or_else(|| {
                                    unsupported(format!(
                                        "unknown timescale query design element `{first}`"
                                    ))
                                })?,
                            1,
                        )
                    };
                    for part in &path[start..] {
                        if let Some((source, index)) = target.implicit_instances.get(part) {
                            target = &self.units[source].scopes[*index];
                            continue;
                        }
                        let (_, module) = target.instances.get(part).ok_or_else(|| {
                            unsupported(format!("unknown timescale query design element `{part}`"))
                        })?;
                        target = self.definitions.get(module).ok_or_else(|| {
                            unsupported(format!("unknown timescale query module `{module}`"))
                        })?;
                    }
                    target.scale
                }
            }
        };
        Ok(ResolvedScope {
            call: checked,
            scale,
            display,
        })
    }
}

fn resolve_query(
    call: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    site: system_functions::CallSite,
) -> Converted<ResolvedScope> {
    let context = &tree.timescale;
    let design = &context.design;
    let resolve = |design: &Timescales, unit: &Unit| {
        design.resolve(
            call,
            tree,
            unit,
            site,
            &scope::imported(tree).interface_types,
            context.configured_parent.as_deref(),
        )
    };
    if let Some(prepared) = &context.prepared
        && prepared.address == tree.syntax_tree as *const SyntaxTree as usize
    {
        return resolve(design, &prepared.unit);
    }
    let source = key(tree);
    if let Some(unit) = design.units.get(&source) {
        return resolve(design, unit);
    }
    let design = design.including_tree(tree)?;
    resolve(&design, &design.units[&source])
}

pub(super) fn print_message(
    call: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    site: system_functions::CallSite,
) -> Converted<String> {
    resolve_query(call, tree, site).map(|scope| scope.message())
}

pub(super) fn query(call: celox_sv_syntax::ExprId, tree: &AnalysisContext<'_>) -> Converted<i32> {
    resolve_query(call, tree, system_functions::CallSite::Expression).map(|scope| scope.value())
}

/// The simulation's time units in one time unit of the scope of `node`: the
/// divisor that scales the simulation time to `$time` (20.3.1), and the
/// factor that scales a delay to the simulation time (3.14.1).
pub(super) fn time_divisor(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
) -> Converted<u64> {
    divisor(node, tree, Timescales::time_divisor_in_unit)
}

/// Decimal exponent of a local time unit relative to one scheduler tick.
/// Formatted time input can express fractional ticks in a finer scope.
pub(super) fn time_unit_exponent(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
) -> Converted<i32> {
    divisor(node, tree, |design, at, unit| {
        Some(design.exponent_in(at, unit, |scale| scale.unit))
    })
}

/// The simulation's time units in one time precision step of the scope of
/// `node`, at which a real delay is rounded (3.14.1).
pub(super) fn precision_divisor(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
) -> Converted<u64> {
    divisor(node, tree, Timescales::precision_divisor_in_unit)
}

/// The time precision steps of the scope of `node` in one time unit of the
/// simulation, at least one (see `Timescales::precision_steps_per_tick_in_unit`).
pub(super) fn precision_steps_per_tick(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
) -> Converted<u64> {
    divisor(node, tree, Timescales::precision_steps_per_tick_in_unit)
}

/// Decimal exponent of the lexical time unit relative to the simulation tick.
pub(super) fn scope_unit_power(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
) -> Converted<i32> {
    divisor(node, tree, |design, at, unit| {
        let scale =
            scope_at(&unit.scopes, &unit.parents, at).map_or(unit.scale, |i| unit.scopes[i].scale);
        Some(scale.unit - design.global_precision())
    })
}

/// The power of ten seconds of the simulation's time unit, the global time
/// precision (3.14.3), in which `%t` reports by default (20.4.3, Table
/// 20-3).
pub(super) fn tick_exponent(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
) -> Converted<i32> {
    divisor(node, tree, |design, _, _| {
        Some(design.precision.unwrap_or(DEFAULT.precision))
    })
}

fn divisor<T>(
    node: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    in_unit: fn(&Timescales, usize, &Unit) -> Option<T>,
) -> Converted<T> {
    let finer = || unsupported("a time unit finer than the global time precision");
    let context = &*tree.timescale;
    let at = tree.declarations().expression(node).tokens.start;
    if let Some(prepared) = &context.prepared
        && prepared.address == tree.syntax_tree as *const SyntaxTree as usize
    {
        return in_unit(&context.design, at, &prepared.unit).ok_or_else(finer);
    }
    let design = &context.design;
    let source = key(tree);
    let extended = (!design.units.contains_key(&source))
        .then(|| design.including_tree(tree))
        .transpose()?;
    let design = extended.as_ref().unwrap_or(design);
    in_unit(design, at, &design.units[&source]).ok_or_else(finer)
}

/// A standalone time literal used as a delay: round at the declaring
/// scope's precision before converting to global scheduler ticks (3.14.1).
pub(super) fn delay_literal(
    node: celox_sv_syntax::ExprId,
    text: &str,
    tree: &AnalysisContext<'_>,
) -> Converted<Option<u64>> {
    let Some((number, exponent)) = time_literal_parts(text) else {
        return Ok(None);
    };
    scaled_delay(node, number, Some(exponent), tree).map(Some)
}

/// A fixed-point real literal (`0.5`) used as a delay, in time units of the
/// declaring scope: rounded at the scope's precision before converting to
/// global scheduler ticks, as a time literal is (3.14.1, 5.7.2).
pub(super) fn fixed_point_delay(
    node: celox_sv_syntax::ExprId,
    text: &str,
    tree: &AnalysisContext<'_>,
) -> Converted<Option<u64>> {
    let digits =
        |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit() || c == '_');
    match text.split_once('.') {
        Some((whole, fraction)) if digits(whole) && digits(fraction) => {
            scaled_delay(node, text, None, tree).map(Some)
        }
        _ => Ok(None),
    }
}

/// Real NBA delays round to the declaring scope's precision. Integer delays
/// keep the procedural conversion to the unsigned time type (9.4.1).
pub(super) fn nba_ticks(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<Option<u64>> {
    let native = tree.declarations();
    let mut id = expression_binding::ungroup(id, native);
    if let celox_sv_syntax::ExprKind::MinTypMax { typical, .. } = native.expression(id).kind {
        id = expression_binding::ungroup(typical, native);
    }
    if let celox_sv_syntax::ExprKind::Literal(text) = &native.expression(id).kind {
        if let Some(ticks) = delay_literal(id, text, tree)? {
            return Ok(Some(ticks));
        }
        if let Some(ticks) = fixed_point_delay(id, text, tree)? {
            return Ok(Some(ticks));
        }
    }
    let Some(expr) = constant_binding::bind_in(id, native, tree, session, dimensions)? else {
        return Ok(None);
    };
    if typecheck::const_expr_has_real_type_with(&expr, Some(&tree.functions)) {
        let Some(value) = typecheck::eval_real_const_expr(
            &expr,
            &const_functions::Environment {
                constants: &*dimensions.const_env,
                functions: &tree.functions,
            },
        ) else {
            return Ok(None);
        };
        if !value.is_finite() {
            return Err(unsupported(
                "nonconstant or overflowing nonblocking assignment delay",
            ));
        }
        let ticks = scaled_delay(id, &value.abs().to_string(), None, tree)?;
        return Ok(Some(if value < 0.0 {
            ticks.wrapping_neg()
        } else {
            ticks
        }));
    }
    Ok(None)
}

/// Convert a nonnegative constant delay to scheduler ticks, rounded at the
/// precision of the declaring scope (3.14, 14.4 and 28.16).
pub(super) fn constant_delay(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    invalid: impl Fn() -> AnalyzerError,
) -> Converted<u64> {
    constant_propagation_ticks(id, tree, session, dimensions, false, &invalid)?.ok_or_else(invalid)
}

/// Module path delays clamp negative values to zero (30.5.1).
pub(super) fn module_path_delay(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Converted<u64> {
    let invalid = || unsupported("nonconstant or overflowing module path delay");
    constant_propagation_ticks(id, tree, session, dimensions, true, invalid)?.ok_or_else(invalid)
}

/// An unevaluated expression may need the runtime delay conversion. Keep
/// invalid constant values distinct, including negative or overflowing delays.
pub(super) fn constant_propagation_ticks(
    id: celox_sv_syntax::ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    negative_to_zero: bool,
    invalid: impl Fn() -> AnalyzerError,
) -> Converted<Option<u64>> {
    let native = tree.declarations();
    let mut id = expression_binding::ungroup(id, native);
    if let celox_sv_syntax::ExprKind::MinTypMax { typical, .. } = native.expression(id).kind {
        id = expression_binding::ungroup(typical, native);
    }
    if let celox_sv_syntax::ExprKind::Literal(text) = &native.expression(id).kind {
        if let Some(ticks) = delay_literal(id, text, tree)? {
            return Ok(Some(ticks));
        }
        if let Some(ticks) = fixed_point_delay(id, text, tree)? {
            return Ok(Some(ticks));
        }
    }
    let expr = match constant_binding::bind_in(id, native, tree, session, dimensions)? {
        Some(expr) => expr,
        None if negative_to_zero => {
            // A typed assignment pattern acquires its packed value from its
            // target. The module path validator has checked its value operands.
            let value = expression_binding::bind(id, tree, session, dimensions)?;
            selects::indexed_expression_value(tree, session, value, dimensions)
                .ok_or_else(&invalid)?
        }
        None => return Ok(None),
    };
    if typecheck::const_expr_has_real_type_with(&expr, Some(&tree.functions)) {
        let Some(value) = typecheck::eval_real_const_expr(
            &expr,
            &const_functions::Environment {
                constants: &*dimensions.const_env,
                functions: &tree.functions,
            },
        ) else {
            return Ok(None);
        };
        if negative_to_zero && value < 0.0 {
            return Ok(Some(0));
        }
        if !value.is_finite() || value < 0.0 {
            return Err(invalid());
        }
        return scaled_delay(id, &value.to_string(), None, tree).map(Some);
    }
    let Some(value) = eval_ast_const_expr(&tree.functions, &expr, &dimensions.const_env) else {
        return Ok(None);
    };
    let divisor = time_divisor(id, tree)?;
    let value = if negative_to_zero {
        value.max(0)
    } else {
        value
    };
    u64::try_from(value)
        .ok()
        .and_then(|value| value.checked_mul(divisor))
        .map(Some)
        .ok_or_else(invalid)
}

/// The global scheduler ticks of `number` times ten to `exponent`, or to
/// the time unit of the scope of `node` without one, rounded at that
/// scope's precision.
fn scaled_delay(
    node: celox_sv_syntax::ExprId,
    number: &str,
    exponent: Option<i32>,
    tree: &AnalysisContext<'_>,
) -> Converted<u64> {
    let context = &*tree.timescale;
    let source = key(tree);
    let extended = (!context.design.units.contains_key(&source))
        .then(|| context.design.including_tree(tree))
        .transpose()?;
    let design = extended.as_ref().unwrap_or(&context.design);
    let unit = &design.units[&source];
    let at = tree.declarations().expression(node).tokens.start;
    let scale =
        scope_at(&unit.scopes, &unit.parents, at).map_or(unit.scale, |i| unit.scopes[i].scale);
    let exponent = exponent.unwrap_or(scale.unit);
    let global_precision = design.precision.unwrap_or(DEFAULT.precision);
    let number = number.replace('_', "");
    let fraction = number
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    let digits = number.replace('.', "");
    let coefficient = digits
        .parse::<num_bigint::BigUint>()
        .map_err(|_| unsupported("time literal delay"))?;
    let power = exponent
        - scale.precision
        - i32::try_from(fraction).map_err(|_| unsupported("time literal delay"))?;
    let precision_units = if power >= 0 {
        coefficient * num_bigint::BigUint::from(10u8).pow(power as u32)
    } else {
        let divisor = num_bigint::BigUint::from(10u8).pow(power.unsigned_abs());
        (coefficient + (&divisor / 2u8)) / divisor
    };
    // A precision finer than the simulation's step rounds to whole steps.
    let ticks = match u32::try_from(scale.precision - global_precision) {
        Ok(power) => precision_units * num_bigint::BigUint::from(10u8).pow(power),
        Err(_) => {
            let divisor =
                num_bigint::BigUint::from(10u8).pow((global_precision - scale.precision) as u32);
            (precision_units + (&divisor / 2u8)) / divisor
        }
    };
    u64::try_from(ticks).map_err(|_| unsupported("time literal delay exceeds scheduler range"))
}

/// A time literal in an expression: a realtime value scaled to the time unit
/// of the scope (IEEE 1800-2023 5.8), as the text of a real literal. Unlike a
/// delay, the time precision does not round it (3.14.1, 20.3).
pub(super) fn real_literal(
    node: celox_sv_syntax::ExprId,
    text: &str,
    tree: &AnalysisContext<'_>,
) -> Converted<Option<String>> {
    let Some((number, exponent)) = time_literal_parts(text) else {
        return Ok(None);
    };
    let scale = scope_scale(node, tree)?;
    let number = number.replace('_', "");
    let (whole, fraction) = number.split_once('.').unwrap_or((&number, ""));
    let digits = format!("{whole}{fraction}");
    let shift = i64::from(exponent) - i64::from(scale.unit) - fraction.len() as i64;
    Ok(Some(if shift >= 0 {
        format!("{digits}{}.0", "0".repeat(shift as usize))
    } else {
        let places = shift.unsigned_abs() as usize;
        let digits = format!("{digits:0>width$}", width = places + 1);
        let (whole, fraction) = digits.split_at(digits.len() - places);
        format!("{whole}.{fraction}")
    }))
}

/// The number and the power of ten of the unit of time literal `text`.
pub(super) fn time_literal_parts(text: &str) -> Option<(&str, i32)> {
    [
        ("fs", -15),
        ("ps", -12),
        ("ns", -9),
        ("us", -6),
        ("ms", -3),
        ("s", 0),
    ]
    .into_iter()
    .find_map(|(suffix, exponent)| text.strip_suffix(suffix).map(|n| (n, exponent)))
}

/// The time scale of the scope that `node` appears in.
fn scope_scale(node: celox_sv_syntax::ExprId, tree: &AnalysisContext<'_>) -> Converted<Scale> {
    let context = &*tree.timescale;
    let source = key(tree);
    let extended = (!context.design.units.contains_key(&source))
        .then(|| context.design.including_tree(tree))
        .transpose()?;
    let design = extended.as_ref().unwrap_or(&context.design);
    let unit = &design.units[&source];
    let at = tree.declarations().expression(node).tokens.start;
    Ok(scope_at(&unit.scopes, &unit.parents, at).map_or(unit.scale, |i| unit.scopes[i].scale))
}

#[cfg(test)]
mod tests {
    #[test]
    fn nested_interface_instances_keep_their_full_path() {
        let outer = interface_instance(None, "outer");
        assert_eq!(&*outer, "outer");
        assert_eq!(
            &*interface_instance(Some(&outer), "child[2]"),
            "outer.child[2]"
        );
    }

    use super::*;
    fn native_calls(tree: &SyntaxTree) -> Vec<celox_sv_syntax::ExprId> {
        let native = tree.declarations();
        let callees: HashSet<_> = native
            .expression_nodes()
            .filter_map(|(_, node)| match node.kind {
                celox_sv_syntax::ExprKind::Call { expression, .. } => Some(expression),
                _ => None,
            })
            .collect();
        let mut calls: Vec<_> = native
            .expression_nodes()
            .filter_map(|(id, _)| (is_query(id, native) && !callees.contains(&id)).then_some(id))
            .collect();
        calls.sort_by_key(|id| native.expression(*id).tokens.start);
        calls
    }
    #[test]
    fn current_query_scope_lookup_scales_logarithmically() {
        let mut code = String::new();
        for i in 0..1024 {
            let time = if i % 2 == 0 {
                "100ns / 1ns"
            } else {
                "1us / 100ps"
            };
            code.push_str(&format!(
                "module M{i}(); timeunit {time}; localparam Q=$timeunit(); endmodule\n"
            ));
        }
        let tree = crate::source_tree::parse_source(&code, Path::new("many_queries.sv")).unwrap();
        let design =
            Arc::new(Timescales::collect(&[(&tree, Path::new("many_queries.sv"))]).unwrap());
        let tree = AnalysisContext::unspecialized(&tree);
        let tree = AnalysisContext {
            timescale: for_tree(design, &tree).unwrap(),
            ..tree.clone()
        };
        let before = SCOPE_CHECKS.with(|count| count.get());
        let mut calls = 0;
        for call in native_calls(&tree) {
            assert_eq!(
                query(call, &tree).unwrap(),
                if calls % 2 == 0 { -7 } else { -6 }
            );
            calls += 1;
        }
        assert_eq!(calls, 1024);
        let checks = SCOPE_CHECKS.with(|count| count.get()) - before;
        assert!(
            checks < 16 * calls,
            "performed {checks} scope checks for {calls} queries"
        );
    }

    #[test]
    fn queries_after_nested_declarations_keep_the_enclosing_scope() {
        let code = "module Outer(); timeunit 100ns / 10ps;
            module Inner(); timeunit 10ns; localparam I=$timeunit(); endmodule
            localparam O=$timeunit(); endmodule
            module Sibling(); timeunit 1ns / 1ps; localparam S=$timeunit(); endmodule";
        let tree = crate::source_tree::parse_source(code, Path::new("nested_queries.sv")).unwrap();
        let design =
            Arc::new(Timescales::collect(&[(&tree, Path::new("nested_queries.sv"))]).unwrap());
        let tree = AnalysisContext::unspecialized(&tree);
        let tree = AnalysisContext {
            timescale: for_tree(design, &tree).unwrap(),
            ..tree.clone()
        };
        let values: Vec<_> = native_calls(&tree)
            .into_iter()
            .map(|call| query(call, &tree).unwrap())
            .collect();
        assert_eq!(values, [-8, -7, -9]);
    }

    #[test]
    fn separately_supplied_modules_share_the_package_design_precision() {
        let packages = crate::analyze_packages(&[(
            "package P; timeunit 1ns / 1ps; endpackage",
            Path::new("external.sv"),
        )])
        .unwrap();
        // Reusing Packages must not retain an earlier omitted module's precision.
        for (precision, expected) in [("1fs", -15), ("100ps", -12)] {
            let code = format!(
                "module Top(); timeunit 1ns / {precision}; localparam U=$timeunit($root); localparam P=$timeprecision($root); endmodule"
            );
            let ir = crate::analyze_source_module_with_packages(
                &code,
                Path::new("omitted.sv"),
                "Top",
                &HashMap::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
            let values: Vec<_> = ir.modules()[0]
                .parameters()
                .iter()
                .map(|p| p.resolved_value())
                .collect();
            assert_eq!(values, [Some(expected), Some(expected)]);
        }
    }

    #[test]
    fn separately_supplied_modules_validate_mixed_defaults_without_queries() {
        for (package, module) in [
            (
                "package P; timeunit 1ns / 1ps; endpackage",
                "module Top(output logic y); assign y = 0; endmodule",
            ),
            (
                "package P; endpackage",
                "module Top(output logic y); timeunit 1ns / 1ps; assign y = 0; endmodule",
            ),
        ] {
            let packages = crate::analyze_packages(&[(package, Path::new("external.sv"))]).unwrap();
            let result = crate::analyze_source_module_with_packages(
                module,
                Path::new("omitted.sv"),
                "Top",
                &HashMap::default(),
                &packages,
                &mut packages.design(),
            );
            assert!(result.is_err(), "accepted mixed defaults for {module}");
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("mixed explicit and default")
            );
        }
    }

    #[test]
    fn separately_supplied_modules_update_inferred_roots() {
        let packages = crate::analyze_packages(&[(
            "module Child(); timeunit 1ns / 1ps; endmodule",
            Path::new("external.sv"),
        )])
        .unwrap();
        let code = "module Top(); timeunit 1us / 1ns; Child child(); localparam Q=$timeunit($root.Child); endmodule";
        assert!(
            crate::analyze_source_module_with_packages(
                code,
                Path::new("omitted.sv"),
                "Top",
                &HashMap::default(),
                &packages,
                &mut packages.design()
            )
            .is_err()
        );
    }

    #[test]
    fn separately_supplied_modules_preserve_explicit_roots_and_external_paths() {
        let external = crate::ParsedSource::parse(
            "module Child(); timeunit 1ns / 1ps; endmodule module Other(); timeunit 100ns / 10ps; endmodule",
            Path::new("external.sv"),
        ).unwrap();
        let packages =
            crate::ParsedSource::analyze_packages_with_roots(&[&external], &["Top", "Other"])
                .unwrap();
        let source = crate::ParsedSource::parse(
            "module Top(); timeunit 1us / 1ns; Child child(); localparam U=$timeunit($root.Top.child); localparam P=$timeprecision($root.Other); endmodule",
            Path::new("omitted.sv"),
        ).unwrap();
        let ir = source
            .analyze_module(
                "Top",
                &HashMap::default(),
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        let values: Vec<_> = ir.modules()[0]
            .parameters()
            .iter()
            .map(|p| p.resolved_value())
            .collect();
        assert_eq!(values, [Some(-9), Some(-11)]);
    }

    #[test]
    fn sibling_scope_collection_uses_linear_parent_checks() {
        let mut code = "timeunit 1ns / 1ps;".to_string();
        for i in 0..1024 {
            code.push_str(&format!(
                "module M{i}(); timeunit 1us / 1ns; M0 child(); endmodule\n"
            ));
        }
        let tree = crate::source_tree::parse_source(&code, Path::new("many_scopes.sv")).unwrap();
        let before = PARENT_CHECKS.with(|count| count.get());
        let design = Timescales::collect(&[(&tree, Path::new("many_scopes.sv"))]).unwrap();
        let checks = PARENT_CHECKS.with(|count| count.get()) - before;
        assert!(checks < 2 * 1024, "performed {checks} parent checks");
        assert_eq!(design.definitions.len(), 1024);
        for scope in design.definitions.values() {
            assert_eq!((scope.scale.unit, scope.scale.precision), (-6, -9));
            assert_eq!(
                scope.instances.get("child").map(|(_, name)| name.as_str()),
                Some("M0")
            );
        }
    }

    #[test]
    fn nested_scopes_inherit_from_their_parent_without_leaking_to_siblings() {
        let code = "timeunit 1ns / 1ps;
            `timescale 1ms / 1us
            module Outer(); timeunit 100ns / 10ps;
                module First(); timeunit 10ns;
                    module Deep(); endmodule
                    Deep deep();
                endmodule
                module Second(); endmodule
                First first(); Second second();
                timeprecision 10ps;
            endmodule
            module Sibling(); endmodule
            `resetall
            package After; endpackage";
        let tree = crate::source_tree::parse_source(code, Path::new("nested_scopes.sv")).unwrap();
        let design = Timescales::collect(&[(&tree, Path::new("nested_scopes.sv"))]).unwrap();
        for (name, unit, precision) in [
            ("Outer", -7, -11),
            ("First", -8, -11),
            ("Deep", -8, -11),
            ("Second", -7, -11),
            ("Sibling", -3, -6),
        ] {
            let scope = &design.definitions[name];
            assert_eq!(
                (scope.scale.unit, scope.scale.precision),
                (unit, precision),
                "{name}"
            );
        }
        assert_eq!(design.definitions["Outer"].instances.len(), 2);
        assert_eq!(
            design.definitions["First"]
                .instances
                .get("deep")
                .map(|(_, name)| name.as_str()),
            Some("Deep")
        );
        assert!(design.definitions["Deep"].instances.is_empty());
        let after = &design.packages["After"];
        assert_eq!((after.scale.unit, after.scale.precision), (-9, -12));
    }

    #[test]
    fn a_nested_instantiation_does_not_hide_a_global_root_of_the_same_name() {
        let path = Path::new("root.sv");
        let source = "timeunit 1ns / 1ps;
            module Parent;
                module Child; timeunit 1us / 1ns; endmodule
                Child u();
            endmodule
            module Child; timeunit 10ns / 10ps; endmodule";
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let design = Timescales::collect(&[(&tree, path)]).unwrap();
        assert!(design.is_root("Child"));
        assert_eq!(design.scope_scale("Child"), Some((-8, -11)));
        let (_, child) = &design.definitions["Parent"].instances["u"];
        assert!(!design.is_root(child));
        assert_eq!(design.scope_scale(child), Some((-6, -9)));
    }

    #[test]
    fn nested_module_timescales_follow_implicit_instances() {
        let source = "timeunit 1ns / 1ps;
            module A;
                module Child; timeunit 100us / 1us; endmodule
                localparam U = $timeunit(Child);
            endmodule
            module B;
                module Child; timeunit 10ns / 10ps; endmodule
            endmodule
            module Top;
                localparam P = $timeprecision(A.Child);
                localparam U = $timeunit(B.Child);
                initial $printtimescale(A.Child);
            endmodule";
        let path = Path::new("nested.sv");
        let parsed = crate::ParsedSource::parse(source, path).unwrap();
        assert_eq!(parsed.module_names(), ["A", "B", "Top"]);
        crate::analyze_source(source, path).unwrap();
        let syntax = crate::source_tree::parse_source(source, path).unwrap();
        let design = Arc::new(Timescales::collect(&[(&syntax, Path::new("nested.sv"))]).unwrap());
        let tree = AnalysisContext::unspecialized(&syntax);
        let tree = AnalysisContext {
            timescale: for_tree(design, &tree).unwrap(),
            ..tree.clone()
        };
        let calls = native_calls(&tree);
        assert_eq!(query(calls[0], &tree).unwrap(), -4);
        assert_eq!(query(calls[1], &tree).unwrap(), -6);
        assert_eq!(query(calls[2], &tree).unwrap(), -8);
    }

    #[test]
    fn explicitly_instantiated_or_ported_nested_modules_have_no_implicit_instance() {
        for items in [
            "module Child; endmodule Child c();",
            "module Child(input bit x); endmodule",
        ] {
            let code =
                format!("module Top; {items} localparam P=$timeprecision(Top.Child); endmodule");
            assert!(
                crate::analyze_source(&code, Path::new("nested.sv")).is_err(),
                "{items}"
            );
        }
    }

    #[test]
    fn rejects_invalid_and_hidden_query_operands() {
        for expression in [
            "$timeunit(x)",
            "$timeprecision(1)",
            "$timeunit(x + 1)",
            "$timeunit(missing)",
            "$timeunit(1, 2)",
            "$timeprecision(,)",
            "$timeunit(.scope(x))",
            "$bits($timeunit(x))",
        ] {
            let code = format!(
                "module Top(input int x, output int y); timeunit 1ns / 1ps; localparam unused = {expression}; assign y = 0; endmodule"
            );
            assert!(
                crate::analyze_source(&code, Path::new("invalid_query.sv")).is_err(),
                "accepted {expression}"
            );
        }
    }

    #[test]
    fn rejects_invalid_time_declarations() {
        for items in [
            "timeunit 2ns;",
            "timeunit 1ps / 1ns;",
            "timeunit 1ns / 1ps; timeunit 10ns;",
            "logic x; timeunit 1ns;",
            "timeunit 1ns; logic x; timeprecision 1ps;",
        ] {
            let code = format!("module Top(); {items} endmodule");
            assert!(
                crate::analyze_source(&code, Path::new("invalid_scale.sv")).is_err(),
                "accepted {items}"
            );
        }
    }

    #[test]
    fn default_and_positive_exponents_keep_their_declared_values() {
        // 3.14.3 minimizes declared/directive precisions, not an unused default.
        for (prefix, unit, precision, root) in [
            ("", -9, -12, -12),
            ("timeunit 1ns / 1ns;", -9, -9, -9),
            ("timeunit 100s / 10s;", 2, 1, 1),
        ] {
            let code = format!(
                "module Top(); {prefix} localparam U=$timeunit(); localparam P=$timeprecision(); localparam R=$timeprecision($root); endmodule"
            );
            let ir = crate::analyze_source(&code, Path::new("values.sv")).unwrap();
            let values: Vec<_> = ir.modules()[0]
                .parameters()
                .iter()
                .map(|p| p.resolved_value())
                .collect();
            assert_eq!(values, [Some(unit), Some(precision), Some(root)]);
        }
    }

    #[test]
    fn generated_instances_are_not_visible_in_the_parent_scope() {
        let source = "module Child(); timeunit 1ns / 1ps; endmodule module Top(output int y); timeunit 1ns / 1ps; if (1) begin : g Child child(); end assign y = $timeunit(child); endmodule";
        assert!(crate::analyze_source(source, Path::new("generate_scope.sv")).is_err());
    }

    #[test]
    fn allows_separate_time_declarations_before_other_items() {
        for code in [
            "module Top(); timeunit 1ns; timeunit 1ns; timeprecision 1ps; localparam U=$timeunit(); localparam P=$timeprecision(); endmodule",
            "timeunit 1ns; timeunit 1ns; timeprecision 1ps; module Top(); localparam U=$timeunit($unit); localparam P=$timeprecision($unit); endmodule",
            "package P; timeprecision 1ps; timeprecision 1ps; timeunit 1ns; function automatic int u(); return $timeunit(); endfunction endpackage module Top(); timeunit 1ns / 1ps; localparam U=P::u(); endmodule",
        ] {
            let result = crate::analyze_source(code, Path::new("separate_times.sv"));
            assert!(result.is_ok(), "{result:?}");
        }
    }

    #[test]
    fn rejects_mixed_explicit_and_default_design_elements() {
        for code in [
            "module A(); timeunit 1ns / 1ns; endmodule module B(); endmodule",
            "module B(); endmodule module A(); timeunit 1ns / 1ns; endmodule",
            "module A(); timeunit 1ns / 1ns; endmodule package P; endpackage",
        ] {
            let tree = crate::source_tree::parse_source(code, Path::new("mixed_times.sv")).unwrap();
            assert!(
                Timescales::collect(&[(&tree, Path::new("mixed_times.sv"))]).is_err(),
                "accepted {code}"
            );
        }
        let explicit = crate::source_tree::parse_source(
            "module A(); timeunit 1ns / 1ns; endmodule",
            Path::new("a.sv"),
        )
        .unwrap();
        let default =
            crate::source_tree::parse_source("module B(); endmodule", Path::new("b.sv")).unwrap();
        assert!(
            Timescales::collect(&[
                (&explicit, Path::new("a.sv")),
                (&default, Path::new("b.sv"))
            ])
            .is_err()
        );
    }

    #[test]
    fn keeps_package_and_definition_time_scopes_independent() {
        let code = "module P(); timeunit 1us / 1ns; endmodule package P; timeunit 100ns / 10ps; endpackage module Top(); timeunit 1ns / 1ps; P p_inst(); localparam U=$timeunit(p_inst); localparam T=$timeprecision(p_inst); endmodule";
        let result = crate::analyze_source(code, Path::new("namespaces.sv")).unwrap();
        let top = result.modules().iter().find(|m| m.name() == "Top").unwrap();
        let values: Vec<_> = top
            .parameters()
            .iter()
            .map(|p| p.resolved_value())
            .collect();
        assert_eq!(values, [Some(-6), Some(-9)]);
    }

    #[test]
    fn package_queries_require_an_unqualified_single_component() {
        for function in ["$timeunit", "$timeprecision"] {
            for operand in ["P", "$root.P", "P.child", "$root.P.child"] {
                let code = format!(
                    "package P; timeunit 100ns / 10ps; endpackage module Top(); timeunit 1ns / 1ps; localparam Q={function}({operand}); endmodule"
                );
                let result = crate::analyze_source(&code, Path::new("package_path.sv"));
                let tree =
                    crate::source_tree::parse_source(&code, Path::new("package_path.sv")).unwrap();
                let call = native_calls(&tree)[0];
                // Exercise both collected design metadata and the local-tree fallback.
                let local = query(call, &AnalysisContext::unspecialized(&tree));
                if operand == "P" {
                    let expected: i32 = if function == "$timeunit" { -7 } else { -11 };
                    let ir = result.unwrap();
                    assert_eq!(
                        ir.modules()[0].parameters()[0].resolved_value(),
                        Some(i128::from(expected))
                    );
                    assert_eq!(local.unwrap(), expected);
                } else {
                    assert!(result.is_err(), "accepted {function}({operand})");
                    assert!(
                        local.is_err(),
                        "local fallback accepted {function}({operand})"
                    );
                }
            }
        }
    }

    #[test]
    fn explicitly_selected_roots_keep_multiple_roots_and_exclude_unused_definitions() {
        let code = "module A(); timeunit 1ns / 1ps; Child c(); endmodule module B(); timeunit 1us / 1ns; endmodule module Harness(); timeunit 1ms / 1us; A a(); B b(); endmodule module Child(); timeunit 1ns / 1ps; localparam U=$timeunit($root.A); localparam P=$timeprecision($root.B); endmodule";
        let source = crate::ParsedSource::parse(code, Path::new("roots.sv")).unwrap();
        let packages =
            crate::ParsedSource::analyze_packages_with_roots(&[&source], &["A", "B"]).unwrap();
        let ir = source
            .analyze_module(
                "Child",
                &HashMap::default(),
                &[],
                &[],
                &ModuleInterfaces::default(),
                &packages,
                &mut packages.design(),
            )
            .unwrap();
        let values: Vec<_> = ir.modules()[0]
            .parameters()
            .iter()
            .map(|p| p.resolved_value())
            .collect();
        assert_eq!(values, [Some(-9), Some(-9)]);
        for expression in [
            "$timeunit($root.Harness)",
            "$timeprecision(Harness)",
            "$timeunit($root.Child)",
        ] {
            let code = format!(
                "module Top(); timeunit 1ns / 1ps; Child c(); endmodule module Harness(); timeunit 1ms / 1us; endmodule module Child(); timeunit 1ns / 1ps; localparam U={expression}; endmodule"
            );
            let source = crate::ParsedSource::parse(&code, Path::new("non_roots.sv")).unwrap();
            let packages =
                crate::ParsedSource::analyze_packages_with_roots(&[&source], &["Top"]).unwrap();
            assert!(
                source
                    .analyze_module(
                        "Child",
                        &HashMap::default(),
                        &[],
                        &[],
                        &ModuleInterfaces::default(),
                        &packages,
                        &mut packages.design()
                    )
                    .is_err(),
                "accepted {expression}"
            );
        }
    }

    #[test]
    fn interface_handle_queries_validate_operands_without_editing_macros() {
        for (instance, expression) in [
            ("I i();", "$timeunit(i, 1)"),
            ("I i();", "$timeprecision(i + 1)"),
            ("I i[2]();", "$timeunit(i)"),
            ("I i[2]();", "$timeprecision(i[0])"),
            ("if (1) begin : g I i(); end", "$timeunit(i)"),
        ] {
            let code = format!(
                "interface I; timeunit 1ns / 1ps; endinterface module Top(output int y); timeunit 1ns / 1ps; {instance} assign y = {expression}; endmodule"
            );
            assert!(
                crate::analyze_source(&code, Path::new("invalid_handle_query.sv")).is_err(),
                "accepted {expression} with {instance}"
            );
        }
        for (definition, call) in [
            ("`define QUERY(h) $timeunit(h)", "`QUERY(i)"),
            ("`define QUERY $timeunit(i)", "`QUERY"),
            ("`define QUERY \\\n$timeunit(i)", "`QUERY"),
        ] {
            let code = format!(
                "{definition}\ninterface I; timeunit 1ns / 1ps; endinterface module Top(output int y); timeunit 1ns / 1ps; I i(); assign y = {call}; endmodule"
            );
            let result = crate::analyze_source(&code, Path::new("macro_handle_query.sv"));
            assert!(result.is_ok(), "{result:?}");
        }
    }

    #[test]
    fn root_instances_take_precedence_over_namesake_packages() {
        let code = "package P; timeunit 100ns / 10ps; endpackage module P(); timeunit 1us / 1ns; localparam U=$timeunit(P); localparam T=$timeprecision(P); endmodule module Top(); timeunit 1ms / 1us; localparam U=$timeunit(P); localparam T=$timeprecision(P); endmodule";
        let result = crate::analyze_source(code, Path::new("root_package_query.sv")).unwrap();
        for module in result.modules() {
            let values: Vec<_> = module
                .parameters()
                .iter()
                .map(|p| p.resolved_value())
                .collect();
            assert_eq!(values, [Some(-6), Some(-9)], "{}", module.name());
        }
    }

    #[test]
    fn interface_macro_queries_are_not_rewritten_into_shared_definitions() {
        let prefix = "`define SCALE $timeunit()\ninterface I; timeunit 100ps / 10fs; function automatic int u(); return `SCALE; endfunction endinterface";
        let code =
            format!("{prefix} module Top(); timeunit 1ms / 1us; localparam U=`SCALE; endmodule");
        let ir = crate::analyze_source(&code, Path::new("unused_macro_interface.sv")).unwrap();
        assert_eq!(ir.modules()[0].parameters()[0].resolved_value(), Some(-3));
        let code = format!(
            "{prefix} module Top(output int y); timeunit 1ms / 1us; localparam U=`SCALE; I i(); assign y=i.u(); endmodule"
        );
        let ir = crate::analyze_source(&code, Path::new("used_macro_interface.sv")).unwrap();
        assert_eq!(ir.modules()[0].parameters()[0].resolved_value(), Some(-3));
        assert!(
            ir.modules()[0]
                .subroutines()
                .iter()
                .any(|function| function.name == "i$u")
        );
    }

    #[test]
    fn prepared_tree_context_is_restored_after_nested_analysis_and_errors() {
        let a = crate::source_tree::parse_source(
            "module A(); timeunit 1us / 1ns; localparam U=$timeunit(); endmodule",
            Path::new("a.sv"),
        )
        .unwrap();
        let b = crate::source_tree::parse_source(
            "module B(); timeunit 1ns / 1ps; localparam U=$timeunit(); endmodule",
            Path::new("b.sv"),
        )
        .unwrap();
        let invalid = crate::source_tree::parse_source(
            "module Invalid(); timeunit 2ns; endmodule",
            Path::new("invalid.sv"),
        )
        .unwrap();
        let design = Arc::new(
            Timescales::collect(&[(&a, Path::new("a.sv")), (&b, Path::new("b.sv"))]).unwrap(),
        );
        fn call(tree: &SyntaxTree) -> celox_sv_syntax::ExprId {
            native_calls(tree)[0]
        }
        let a = AnalysisContext::unspecialized(&a);
        let overrides = HashMap::default();
        let b = a.child(&b, &overrides);
        let a = AnalysisContext {
            timescale: for_tree(design.clone(), &a).unwrap(),
            ..a.clone()
        };
        assert_eq!(query(call(&a), &a).unwrap(), -6);
        {
            let b = AnalysisContext {
                timescale: for_tree(design.clone(), &b).unwrap(),
                ..b.clone()
            };
            assert_eq!(query(call(&b), &b).unwrap(), -9);
            assert!(for_tree(design, &invalid).is_err());
            assert_eq!(query(call(&b), &b).unwrap(), -9);
        }
        assert_eq!(query(call(&a), &a).unwrap(), -6);
    }

    #[test]
    fn typed_specializations_collect_time_scopes_once() {
        let mut code = "timeunit 10ns / 1ps; module Child #(parameter type T = logic)(output T y); timeunit 1us / 1ns;".to_string();
        for i in 0..16 {
            code.push_str(&format!("localparam U{i}=$timeunit(); localparam P{i}=$timeprecision(); localparam R{i}=$timeprecision($root);"));
        }
        code.push_str("assign y = 1; endmodule");
        let source = crate::ParsedSource::parse(&code, Path::new("typed_times.sv")).unwrap();
        let unused = crate::ParsedSource::parse(
            "module Unused(); timeunit 1ns / 1fs; endmodule",
            Path::new("unused_times.sv"),
        )
        .unwrap();
        let packages = crate::ParsedSource::analyze_packages(&[&source, &unused]).unwrap();
        for width in [8, 4, 8] {
            let mut ty = Type::new(TypeKind::Logic);
            ty.packed_ranges = vec![PackedRange::new(
                ConstExpr::Literal((width - 1).to_string()),
                ConstExpr::Literal("0".into()),
            )];
            let before = COLLECTIONS.with(std::cell::Cell::get);
            let result = source
                .analyze_module(
                    "Child",
                    &HashMap::default(),
                    &[("T".into(), ty)],
                    &[],
                    &ModuleInterfaces::default(),
                    &packages,
                    &mut packages.design(),
                )
                .unwrap();
            let after = COLLECTIONS.with(std::cell::Cell::get);
            assert_eq!(
                after - before,
                0,
                "recollected cached time scopes for width {width}"
            );
            let values: Vec<_> = result.modules()[0]
                .parameters()
                .iter()
                .filter_map(|p| p.resolved_value())
                .collect();
            assert_eq!(values, [-6, -9, -15].repeat(16));
        }
    }

    #[test]
    fn resolves_packages_before_rejecting_instantiated_definition_names() {
        let code = "module P(); timeunit 1us / 1ns; endmodule package P; timeunit 100ns / 10ps; endpackage package Q; timeunit 10us / 100ps; endpackage module Q(); timeunit 10ns / 1ps; endmodule module Top(); timeunit 1ns / 1ps; P p_inst(); Q q_inst(); localparam U=$timeunit(P); localparam T=$timeprecision(P); localparam V=$timeunit(Q); localparam S=$timeprecision(Q); endmodule";
        let result = crate::analyze_source(code, Path::new("package_queries.sv")).unwrap();
        let top = result.modules().iter().find(|m| m.name() == "Top").unwrap();
        let values: Vec<_> = top
            .parameters()
            .iter()
            .map(|p| p.resolved_value())
            .collect();
        assert_eq!(values, [Some(-7), Some(-11), Some(-5), Some(-10)]);
        let code = "module P(); timeunit 1us / 1ns; endmodule module Top(); timeunit 1ns / 1ps; P p_inst(); localparam U=$timeunit(P); endmodule";
        assert!(crate::analyze_source(code, Path::new("module_type_query.sv")).is_err());
    }

    #[test]
    fn interface_bindings_preserve_macros_in_module_scopes() {
        let code = "`define U $timeunit()\ninterface I; timeunit 1ns / 1ps; endinterface module Top(); timeunit 1ms / 1us; localparam U=`U; endmodule module Child(); timeunit 1us / 1ns; localparam U=`U; endmodule";
        let result = crate::analyze_source(code, Path::new("macro_times.sv")).unwrap();
        for (name, value) in [("Top", -3), ("Child", -6)] {
            let module = result.modules().iter().find(|m| m.name() == name).unwrap();
            assert_eq!(module.parameters()[0].resolved_value(), Some(value));
        }
    }

    #[test]
    fn interface_queries_validate_discarded_and_hidden_operands() {
        for expression in [
            "$timeunit(missing);",
            "void'($timeprecision(1));",
            "int x = $bits($timeunit(1));",
        ] {
            let code = format!(
                "interface I; timeunit 1ns / 1ps; function automatic int f(); {expression} return 0; endfunction endinterface module Top(); timeunit 1ns / 1ps; I i(); endmodule"
            );
            assert!(
                crate::analyze_source(&code, Path::new("invalid_interface_query.sv")).is_err(),
                "accepted {expression}"
            );
        }
        for items in [
            "timeunit 1ns / 1ps; timeunit 10ns;",
            "logic x; timeunit 1ns;",
            "timeunit 1ns / 1ps;",
        ] {
            let code = format!("interface I; {items} endinterface module Top(); endmodule");
            assert!(
                crate::analyze_source(&code, Path::new("invalid_interface_scale.sv")).is_err(),
                "accepted {items}"
            );
        }
    }

    #[test]
    fn timescale_directives_leave_unit_time_declarations_open() {
        for declarations in [
            "`timescale 10ns / 1ns\ntimeunit 1ns; timeprecision 1ps;",
            "`timescale 10ns / 1ns\ntimeprecision 1ps; timeunit 1ns;",
            "`timescale 10ns / 1ns\ntimeunit 1ns;\n`timescale 10ns / 1ns\ntimeprecision 1ps;",
        ] {
            let code = format!(
                "{declarations} module Top(); localparam U=$timeunit($unit); localparam P=$timeprecision($unit); localparam M=$timeunit(); localparam T=$timeprecision(); endmodule"
            );
            let ir = crate::analyze_source(&code, Path::new("directive_before_unit.sv")).unwrap();
            let values: Vec<_> = ir.modules()[0]
                .parameters()
                .iter()
                .map(|p| p.resolved_value())
                .collect();
            assert_eq!(
                values,
                [Some(-9), Some(-12), Some(-8), Some(-9)],
                "{declarations}"
            );
        }
    }

    #[test]
    fn queries_declared_and_directive_time_scopes() {
        let source = r#"
            timeunit 100ps / 10fs;
            `timescale 10ns / 100ps
            module Child(output int y); assign y = $timeunit; endmodule
            module Top(output int y);
                timeunit 1ms / 1us;
                Child c();
                assign y = ($timeunit == -3) && ($timeprecision() == -6)
                    && ($timeunit(c) == -8) && ($timeprecision(c) == -10)
                    && ($timeunit($unit) == -10) && ($timeprecision($unit) == -14)
                    && ($timeunit($root) == -14) && ($timeprecision($root) == -14);
            endmodule
        "#;
        let result = crate::analyze_source(source, Path::new("timescales.sv"));
        assert!(result.is_ok(), "{result:?}");
    }
}
