//! Package imports (IEEE 1800-2023 26.3).
//!
//! An explicit import `import p::x;` makes `x` visible in the importing
//! scope. A wildcard import `import p::*;` makes each name declared in `p`
//! potentially visible: a reference that no declaration of the scope matches
//! binds to it. A name that two wildcard-imported packages declare is an
//! error only when a reference matches it.
//!
//! The names a scope binds this way become aliases of the package items in
//! the symbols the scope starts from. Names declared in nested scopes still
//! shadow them, since nested declarations are renamed apart before names are
//! looked up.

use super::instances::normalize_identifier;
use super::scope::ScopeSymbols;
use super::*;

/// The imports of a scope, and the packages it refers to through a scope.
#[derive(Debug, Default)]
pub(super) struct ScopeImports {
    /// `import p::x;`, as `(p, x)`.
    pub explicit: Vec<(String, String)>,
    /// `import p::*;`
    pub wildcard: Vec<String>,
    /// The first token of the first wildcard import of each package of
    /// `wildcard`: it makes the package's names candidates only for the
    /// references after it (IEEE 1800-2023 26.3).
    pub wildcard_at: HashMap<String, usize>,
    /// Every package named by an import or a package scope.
    pub packages: Vec<String>,
    /// Every `p::x` reference, as `(p, x)`. `p` may also name a class.
    pub qualified: Vec<(String, String)>,
    /// The first token of each reference of `qualified`.
    pub qualified_tokens: Vec<usize>,
    /// Whether each reference of `qualified` is in a class that extends
    /// another, or in an out-of-block method of one, whose `p` may be a
    /// type parameter it inherits (IEEE 1800-2023 8.23, 8.25): unless `p`
    /// names a package, `p::x` then names a member of that parameter's
    /// class, which binding resolves.
    pub qualified_in_derived: Vec<bool>,
    /// The package exports (IEEE 1800-2023 26.6).
    pub exports: Vec<Export>,
    /// The source offset of each `export p::x;` item, by `(p, x)`.
    pub export_offsets: HashMap<(String, String), usize>,
    /// The imports declared in procedural blocks (IEEE 1800-2023 A.2.8).
    pub procedural: Vec<ProceduralImport>,
}

/// An import declared in a procedural block (`begin import p::x; ... end`),
/// or in the body of a task or function: it binds the names the block
/// references after it (IEEE 1800-2023 26.3).
#[derive(Debug, Clone, Default)]
pub(super) struct ProceduralImport {
    /// The source offset of the import.
    pub offset: usize,
    /// Where the block that declares it ends.
    pub end: usize,
    /// `import p::x;`, as `(p, x)`.
    pub explicit: Vec<(String, String)>,
    /// `import p::*;`
    pub wildcard: Vec<String>,
}

/// A package export declaration item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Export {
    /// `export *::*;`
    All,
    /// `export p::*;`
    Wildcard(String),
    /// `export p::x;`, as `(p, x)`.
    Item(String, String),
}

impl ScopeImports {
    pub(crate) fn from_scope(tree: &SyntaxTree) -> Result<Self, AnalyzerError> {
        use celox_sv_syntax::{PackageBindingItemKind, PackageBindingKind};
        let mut imports = Self::default();
        let blocks = generate_scopes(tree)?;
        let class_types = class_member_scopes(tree, true);
        let mut shadows = NameRanges::default();
        shadows.extend_scopes(nested_declarations(tree));
        let aliases = type_alias_scopes(tree, &blocks);
        let classes = visible_classes(tree);
        let derived = derived_class_ranges(tree);
        let in_derived = |offset: usize| {
            derived
                .iter()
                .any(|(start, end)| (*start..*end).contains(&offset))
        };
        for view in package_owners::scope(tree)? {
            let binding = tree.declarations().package_binding(view.id);
            // An import of a procedural block binds in the block only.
            if let Some(end) = view.procedural_end {
                if binding.kind == PackageBindingKind::Import {
                    imports.procedural.push(procedural_import(binding, end));
                }
                continue;
            }
            for native in &binding.items {
                let in_block = blocks
                    .iter()
                    .any(|scope| scope.contains(native.tokens.start));
                match (&binding.kind, &native.kind) {
                    (PackageBindingKind::Export, PackageBindingItemKind::All) => {
                        imports.exports.push(Export::All)
                    }
                    (
                        PackageBindingKind::Export,
                        PackageBindingItemKind::Named { package, name },
                    ) => {
                        let package = normalize_identifier(&package.spelling);
                        let name = normalize_identifier(&name.spelling);
                        imports.packages.push(package.clone());
                        imports
                            .export_offsets
                            .entry((package.clone(), name.clone()))
                            .or_insert(native.tokens.start);
                        imports.exports.push(Export::Item(package, name));
                    }
                    (PackageBindingKind::Export, PackageBindingItemKind::Wildcard(package)) => {
                        let package = normalize_identifier(&package.spelling);
                        imports.packages.push(package.clone());
                        imports.exports.push(Export::Wildcard(package));
                    }
                    (
                        PackageBindingKind::Import,
                        PackageBindingItemKind::Named { package, name },
                    ) => {
                        let package = normalize_identifier(&package.spelling);
                        imports.packages.push(package.clone());
                        if !in_block {
                            imports
                                .explicit
                                .push((package, normalize_identifier(&name.spelling)));
                        }
                    }
                    (PackageBindingKind::Import, PackageBindingItemKind::Wildcard(package)) => {
                        let package = normalize_identifier(&package.spelling);
                        imports.packages.push(package.clone());
                        if !in_block {
                            imports
                                .wildcard_at
                                .entry(package.clone())
                                .or_insert(native.tokens.start);
                            imports.wildcard.push(package);
                        }
                    }
                    _ => {}
                }
            }
        }
        // Qualified expression and type names carry their package segment natively.
        let native = tree.declarations();
        let ranges = active_ranges(tree)?;
        for import in &imports.procedural {
            imports.packages.extend(
                import
                    .explicit
                    .iter()
                    .map(|(package, _)| package.clone())
                    .chain(import.wildcard.iter().cloned()),
            );
        }
        let spans = tree.spans();
        // The formals of a covergroup name packages as the rest of the
        // scope does (see `CovergroupFormals`).
        let formals = CovergroupFormals::of(tree, &ranges);
        for id in spans
            .expressions
            .within(&ranges)
            .into_iter()
            .chain(formals.expressions.iter().copied())
        {
            let expression = native.expression(id);
            if !in_ranges(expression.tokens.start, &ranges) {
                continue;
            }
            if let celox_sv_syntax::ExprKind::Member {
                expression: base,
                separator,
                name,
            } = &expression.kind
                && separator == "::"
                && let celox_sv_syntax::ExprKind::Name(package) = &native.expression(*base).kind
            {
                let package = normalize_identifier(&package.spelling);
                // std::randomize is a built-in scope function, not a
                // user-declared package dependency (IEEE 1800-2023 18.12).
                if package == "std"
                    && matches!(
                        normalize_identifier(&name.spelling).as_str(),
                        "randomize" | "process" | "semaphore" | "mailbox"
                    )
                {
                    continue;
                }
                // Inline constraint local:: lookup bypasses the receiver class,
                // not through a package dependency (18.7.1).
                if package == "local" {
                    continue;
                }
                // `C::name` names a member of class `C` (IEEE 1800-2023 8.23).
                let offset = expression.tokens.start;
                if classes.contains(&package) || aliases.covers(&package, offset) {
                    continue;
                }
                if !shadows.covers(&package, offset) && !class_types.covers(&package, offset) {
                    imports
                        .qualified
                        .push((package, normalize_identifier(&name.spelling)));
                    imports.qualified_tokens.push(offset);
                    imports.qualified_in_derived.push(in_derived(offset));
                }
            }
        }
        for id in spans
            .types
            .within(&ranges)
            .into_iter()
            .chain(formals.types.iter().copied())
        {
            let ty = native.data_type(id);
            if in_ranges(ty.tokens.start, &ranges)
                && let celox_sv_syntax::DataTypeKind::Named(path) = &ty.kind
                // A member type such as p::C::item_t also needs p::C
                // when no handle or import mentions the class (8.23, 26.3).
                && let [package, name, ..] = path.as_slice()
                // `C::T` names a type of class `C` (IEEE 1800-2023 8.23).
                && !(package.name.spelling == "std"
                    && matches!(name.name.spelling.as_str(), "process" | "semaphore" | "mailbox"))
            {
                let package = normalize_identifier(&package.name.spelling);
                if !classes.contains(&package)
                    && !aliases.covers(&package, ty.tokens.start)
                    && !class_types.covers(&package, ty.tokens.start)
                {
                    imports
                        .qualified
                        .push((package, normalize_identifier(&name.name.spelling)));
                    imports.qualified_tokens.push(ty.tokens.start);
                    imports
                        .qualified_in_derived
                        .push(in_derived(ty.tokens.start));
                }
            }
        }
        for (package, _) in &imports.qualified {
            if package != packages::UNIT {
                imports.packages.push(package.clone());
            }
        }
        let mut seen = HashSet::default();
        imports.packages.retain(|name| seen.insert(name.clone()));
        seen.clear();
        imports.wildcard.retain(|name| seen.insert(name.clone()));
        Ok(imports)
    }
}

/// The import `binding`, which a procedural block or a subroutine body
/// ending at `end` declares.
fn procedural_import(binding: &celox_sv_syntax::PackageBinding, end: usize) -> ProceduralImport {
    use celox_sv_syntax::PackageBindingItemKind;
    let mut import = ProceduralImport {
        offset: binding.tokens.start,
        end,
        ..ProceduralImport::default()
    };
    for item in &binding.items {
        match &item.kind {
            PackageBindingItemKind::Named { package, name } => import.explicit.push((
                normalize_identifier(&package.spelling),
                normalize_identifier(&name.spelling),
            )),
            PackageBindingItemKind::Wildcard(package) => import
                .wildcard
                .push(normalize_identifier(&package.spelling)),
            _ => {}
        }
    }
    import
}

/// The names of the classes declared in the current scope or in the
/// compilation unit, where the scope sees them (IEEE 1800-2023 3.12.1).
fn visible_classes(tree: &SyntaxTree) -> HashSet<String> {
    let native = tree.declarations();
    let scope = tree.root_unit().ok().map(|unit| unit.tokens);
    native
        .classes
        .iter()
        .filter(|class| {
            let unit = super::classes::enclosing_unit(native, class.tokens).map(|unit| unit.tokens);
            unit.is_none() || unit == scope
        })
        .map(|class| normalize_identifier(&class.name.spelling))
        .collect()
}

/// Token ranges by a name declared in them, so a lookup checks only the
/// ranges that declare that name.
#[derive(Default)]
struct NameRanges(HashMap<String, Vec<(usize, usize)>>);

impl NameRanges {
    fn add(&mut self, name: String, start: usize, end: usize) {
        self.0.entry(name).or_default().push((start, end));
    }

    fn extend_scopes(&mut self, scopes: Vec<(usize, usize, HashSet<String>)>) {
        for (start, end, names) in scopes {
            for name in names {
                self.add(name, start, end);
            }
        }
    }

    /// Whether a range that declares `name` contains `offset`.
    fn covers(&self, name: &str, offset: usize) -> bool {
        self.0.get(name).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|(start, end)| (*start..*end).contains(&offset))
        })
    }
}

/// The out-of-block subroutine definitions (8.24), by the class name that
/// qualifies them.
fn out_of_block_subroutines(
    native: &celox_sv_syntax::Declarations,
) -> HashMap<String, Vec<&celox_sv_syntax::Subroutine>> {
    let mut result: HashMap<String, Vec<_>> = HashMap::default();
    for id in native.subroutine_ids() {
        let sub = native.subroutine(id);
        if let [scope] = &sub.scope[..] {
            result
                .entry(normalize_identifier(&scope.name.spelling))
                .or_default()
                .push(sub);
        }
    }
    result
}

/// A typedef's name becomes visible after its declaration, within its
/// lexical scope (6.18). A class alias can qualify members too (8.23).
fn type_alias_scopes(tree: &SyntaxTree, blocks: &[GenerateScope]) -> NameRanges {
    use celox_sv_syntax::BodyItemKind;
    let native = tree.declarations();
    let mut result = NameRanges::default();
    let Ok(items) = body_items(tree) else {
        return result;
    };
    let scope_end = tree.root_unit().map_or(usize::MAX, |unit| unit.tokens.end);
    let mut out_of_block = None;
    for id in items {
        // A covergroup declares a type of its name (19.3), which qualifies
        // its static method as a class does (19.8).
        if let BodyItemKind::Covergroup(id) = native.body_item(id).kind {
            if tree.spans().covergroup_index.place(id) != super::covergroups::Place::Scope {
                continue;
            }
            let covergroup = native.covergroup(id);
            let end = blocks
                .iter()
                .filter(|block| block.contains(covergroup.tokens.start))
                .map(|block| block.end)
                .fold(scope_end, usize::min);
            result.add(
                normalize_identifier(&covergroup.name.spelling),
                covergroup.header.end,
                end,
            );
            continue;
        }
        let BodyItemKind::TypeAlias(id) = native.body_item(id).kind else {
            continue;
        };
        let alias = native.type_alias(id);
        let name = normalize_identifier(&alias.name.spelling);
        let class = native
            .classes
            .iter()
            .filter(|class| {
                class.tokens.start <= alias.tokens.start && alias.tokens.end <= class.tokens.end
            })
            .min_by_key(|class| class.tokens.end - class.tokens.start);
        let end = blocks
            .iter()
            .filter(|block| block.contains(alias.tokens.start))
            .map(|block| block.end)
            .chain(class.map(|class| class.tokens.end))
            .fold(scope_end, usize::min);
        result.add(name.clone(), alias.tokens.end, end);
        if let Some(class) = class {
            let owner =
                super::classes::enclosing_unit(native, class.tokens).map(|unit| unit.tokens);
            let out_of_block = out_of_block.get_or_insert_with(|| out_of_block_subroutines(native));
            for sub in out_of_block
                .get(&normalize_identifier(&class.name.spelling))
                .into_iter()
                .flatten()
            {
                if super::classes::enclosing_unit(native, sub.tokens).map(|unit| unit.tokens)
                    == owner
                {
                    result.add(name.clone(), sub.tokens.start, sub.tokens.end);
                }
            }
        }
    }
    result
}

/// The names declared directly in a module or package scope: its ports and
/// parameters, and the declarations and instances of its items. Names
/// declared in nested scopes, such as structure members, function locals
/// and generate blocks, are left out.
pub(super) fn item_names(id: celox_sv_syntax::BodyItemId, tree: &SyntaxTree) -> HashSet<String> {
    use celox_sv_syntax::{BodyItemKind, DataDeclaration, DataTypeKind};
    let native = tree.declarations();
    let mut names = HashSet::default();
    let mut add = |name: &celox_sv_syntax::Name| {
        names.insert(normalize_identifier(&name.spelling));
    };
    let mut types = Vec::new();
    match &native.body_item(id).kind {
        BodyItemKind::Data(id) => {
            if let DataDeclaration::Variables(decl) | DataDeclaration::Constructed(decl) =
                native.data_declaration(*id)
            {
                for variable in &decl.variables {
                    add(&variable.name);
                }
                types.push(decl.data_type);
            }
        }
        BodyItemKind::Net(id) => {
            let decl = native.net_declaration(*id);
            for variable in &decl.variables {
                add(&variable.name);
            }
            types.push(decl.data_type);
        }
        BodyItemKind::Parameter(id) => {
            for parameter in &native.parameter_declaration(*id).parameters {
                add(&parameter.name);
                if let celox_sv_syntax::ParameterKind::Value { data_type, .. } = &parameter.kind {
                    types.push(*data_type);
                }
            }
        }
        BodyItemKind::TypeAlias(id) => {
            let alias = native.type_alias(*id);
            add(&alias.name);
            if let celox_sv_syntax::TypeAliasTarget::DataType(id) = alias.target {
                types.push(id);
            }
        }
        // An out-of-block method definition, `function C::f`, belongs to its
        // class (IEEE 1800-2023 8.24): the scope declares no `f`.
        BodyItemKind::Subroutine(id) if native.subroutine(*id).scope.is_empty() => {
            let declaration = native.subroutine(*id);
            add(&declaration.name);
            types.extend(declaration.return_type);
        }
        // An export names a subroutine the scope already declares.
        BodyItemKind::Dpi(id) if native.dpi_declaration(*id).import => {
            let declaration = native.dpi_declaration(*id);
            add(&declaration.name);
            types.extend(declaration.return_type);
        }
        BodyItemKind::Instance(id) => {
            for instance in &native.instantiation(*id).instances {
                add(&instance.name);
            }
        }
        // A nested class belongs to its enclosing class (8.23).
        BodyItemKind::Unconverted { category, .. } if category == "class" => {
            let tokens = native.body_item(id).tokens;
            if let Some(class) = native
                .classes
                .iter()
                .filter(|class| {
                    tokens.start <= class.tokens.start && class.tokens.end <= tokens.end
                })
                .min_by_key(|class| class.tokens.start)
            {
                add(&class.name);
            }
        }
        // The type a covergroup declares (IEEE 1800-2023 19.3).
        BodyItemKind::Covergroup(id) => add(&native.covergroup(*id).name),
        // The clocking block a clocking declaration names (14.3); a default
        // clocking specification names one declared elsewhere (14.12).
        BodyItemKind::Clocking(id) => {
            let clocking = native.clocking(*id);
            if clocking.kind != celox_sv_syntax::ClockingKind::DefaultReference
                && let Some(name) = &clocking.name
            {
                add(name);
            }
        }
        // The type a user-defined nettype declares (6.6.7), which Celox
        // keeps unconverted.
        BodyItemKind::Unconverted { category, .. } if category == "nettype" => {
            let tokens = native.body_item(id).tokens.range();
            for nettype in native
                .nettypes
                .iter()
                .filter(|nettype| tokens.contains(&nettype.tokens.start))
            {
                add(&nettype.name);
            }
        }
        _ => {}
    }
    for id in types {
        if let DataTypeKind::Enum { items, .. } = &native.data_type(id).kind {
            for item in items {
                add(&item.name);
            }
        }
    }
    names
}
pub(super) fn scope_names(tree: &SyntaxTree) -> Converted<HashSet<String>> {
    Ok(scope_declarations(tree)?.into_keys().collect())
}

/// Earliest point a declaration can hide a wildcard candidate (26.3).
/// Nested scopes and subroutine calls see declarations throughout the
/// scope. Values and typedefs can hide only subsequent references.
fn scope_declarations(tree: &SyntaxTree) -> Converted<HashMap<String, usize>> {
    use celox_sv_syntax::{BodyItemKind, PortKind};
    let mut names = HashMap::default();
    if let Ok(unit) = tree.root_unit() {
        for parameter in unit.parameters.iter().flatten() {
            names.insert(normalize_identifier(&parameter.name.spelling), 0);
        }
        for id in tree.header_port_ids()? {
            match &unit.ports[id].kind {
                PortKind::Named(name) | PortKind::Explicit { name, .. } => {
                    names.insert(normalize_identifier(&name.spelling), 0);
                }
                _ => {}
            }
        }
    }
    let mut pending = tree.body_membership()?;
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "repeated native scope declaration".into(),
            ));
        }
        if let BodyItemKind::Region(items) = &tree.declarations().body_item(id).kind {
            pending.extend(items);
        } else {
            let item = tree.declarations().body_item(id);
            let start = match item.kind {
                BodyItemKind::Data(_)
                | BodyItemKind::Net(_)
                | BodyItemKind::Parameter(_)
                | BodyItemKind::TypeAlias(_) => item.tokens.start,
                _ => 0,
            };
            for name in item_names(id, tree) {
                let first = names.entry(name).or_insert(start);
                *first = (*first).min(start);
            }
        }
    }
    Ok(names)
}

fn validate_children(
    item: &celox_sv_syntax::BodyItem,
    native: &celox_sv_syntax::Declarations,
) -> Converted<()> {
    use celox_sv_syntax::BodyItemKind;
    let children = match &item.kind {
        BodyItemKind::Region(items)
        | BodyItemKind::Block { items, .. }
        | BodyItemKind::Unconverted { items, .. } => items.clone(),
        BodyItemKind::Conditional {
            then_body,
            otherwise,
            ..
        } => std::iter::once(*then_body).chain(*otherwise).collect(),
        BodyItemKind::Case { arms, .. } => arms.iter().map(|arm| arm.body).collect(),
        BodyItemKind::Loop { body, .. } => vec![*body],
        _ => Vec::new(),
    };
    if children.iter().any(|id| {
        let range = native.body_item(*id).tokens;
        range.start < item.tokens.start || range.end > item.tokens.end
    }) {
        return Err(AnalyzerError::Parse(
            "native import scope child is outside its body owner".into(),
        ));
    }
    Ok(())
}

fn body_items(tree: &SyntaxTree) -> Converted<Vec<celox_sv_syntax::BodyItemId>> {
    use celox_sv_syntax::BodyItemKind;
    let mut pending = tree.body_membership()?;
    let mut result = Vec::new();
    let mut seen = HashSet::default();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "repeated native import scope item".into(),
            ));
        }
        result.push(id);
        validate_children(tree.declarations().body_item(id), tree.declarations())?;
        match &tree.declarations().body_item(id).kind {
            BodyItemKind::Region(items)
            | BodyItemKind::Block { items, .. }
            | BodyItemKind::Unconverted { items, .. } => pending.extend(items),
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                pending.push(*then_body);
                pending.extend(otherwise);
            }
            BodyItemKind::Case { arms, .. } => pending.extend(arms.iter().map(|arm| arm.body)),
            BodyItemKind::Loop { body, .. } => pending.push(*body),
            _ => {}
        }
    }
    Ok(result)
}
fn active_ranges(tree: &SyntaxTree) -> Converted<Vec<celox_sv_syntax::TokenRange>> {
    let mut ranges: Vec<_> = body_items(tree)?
        .into_iter()
        .map(|id| tree.declarations().body_item(id).tokens)
        .collect();
    if let Ok(unit) = tree.root_unit() {
        let end = unit
            .items
            .iter()
            .map(|id| tree.declarations().body_item(*id).tokens.start)
            .min()
            .unwrap_or(unit.tokens.end);
        ranges.push(celox_sv_syntax::TokenRange {
            start: unit.tokens.start,
            end,
        });
        // Non-ANSI port declarations and their separate object declarations
        // have been folded into the header. Their type and initializer may
        // follow an ordinary body item, outside the header's token range.
        let native = tree.declarations();
        let mut include = |tokens: celox_sv_syntax::TokenRange| {
            if tokens.end > end {
                ranges.push(tokens);
            }
        };
        for id in tree.header_port_ids()? {
            let port = &unit.ports[id];
            include(port.tokens);
            for ty in port.data_type.into_iter().chain(port.declared_type) {
                include(native.data_type(ty).tokens);
            }
            if let Some(expr) = port.default {
                include(native.expression(expr).tokens);
            }
        }
    }
    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<celox_sv_syntax::TokenRange> = Vec::new();
    for range in ranges {
        if let Some(previous) = merged.last_mut()
            && range.start <= previous.end
        {
            previous.end = previous.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    Ok(merged)
}
fn in_ranges(offset: usize, ranges: &[celox_sv_syntax::TokenRange]) -> bool {
    let next = ranges.partition_point(|range| range.start <= offset);
    next > 0 && offset < ranges[next - 1].end
}
/// The expressions and types of the covergroups in the ranges of a scope
/// that the analysis binds: those of their formals and of the formals of
/// their sample methods (IEEE 1800-2023 19.3, 19.8.1), and of their items
/// the coverpoint expressions, guards and types, the option values and the
/// bin operands (see `covergroups::Bound`). Nothing else of what follows
/// the name of a covergroup is bound, so the scans of the expressions and
/// types of the scope select none of it (see `Spans::covergroups`). These
/// are bound in the scope that declares the covergroup, so the names they
/// read resolve there, through its imports too (26.3). A default is
/// evaluated in the scope that declares the covergroup (13.5.3), so a name
/// in it is no formal, also when a formal has the name; in an item a name
/// a formal has is the formal (19.8.1), which names nothing of the scope.
#[derive(Default)]
struct CovergroupFormals {
    expressions: Vec<celox_sv_syntax::ExprId>,
    types: Vec<celox_sv_syntax::TypeId>,
}

impl CovergroupFormals {
    fn of(tree: &SyntaxTree, ranges: &[celox_sv_syntax::TokenRange]) -> Self {
        let native = tree.declarations();
        // A file without covergroups pays nothing.
        if native.covergroups.is_empty() {
            return Self::default();
        }
        let mut found = Self::default();
        let (expressions, types) = &tree.spans().covergroup_bound;
        for covergroup in native
            .covergroups
            .iter()
            .filter(|covergroup| in_ranges(covergroup.tokens.start, ranges))
        {
            let within = |ranges: &[celox_sv_syntax::TokenRange],
                          tokens: celox_sv_syntax::TokenRange| {
                ranges
                    .iter()
                    .any(|range| range.start <= tokens.start && tokens.start < range.end)
            };
            let ports: Vec<_> = super::covergroups::formal_ports(covergroup)
                .map(|port| port.tokens)
                .collect();
            if !ports.is_empty() {
                found.expressions.extend(
                    expressions
                        .within(&ports)
                        .into_iter()
                        .filter(|id| within(&ports, native.expression(*id).tokens)),
                );
                found.types.extend(
                    types
                        .within(&ports)
                        .into_iter()
                        .filter(|id| within(&ports, native.data_type(*id).tokens)),
                );
            }
            let items = super::covergroups::Bound::of(native, covergroup);
            let bound = items.ranges(native);
            if bound.is_empty() {
                continue;
            }
            let formals: HashSet<String> = super::covergroups::formal_ports(covergroup)
                .filter_map(|port| port.name.as_ref())
                .map(|name| normalize_identifier(&name.spelling))
                .collect();
            found
                .expressions
                .extend(expressions.within(&bound).into_iter().filter(|id| {
                    let expression = native.expression(*id);
                    // A name that a formal has is the formal, and `item`
                    // in a `with` expression the value the filter is asked
                    // about (19.5.1.1): neither names anything of the scope.
                    within(&bound, expression.tokens)
                        && !matches!(&expression.kind, celox_sv_syntax::ExprKind::Name(name)
                        if formals.contains(&normalize_identifier(&name.spelling))
                            || items.names_item(
                                native,
                                &normalize_identifier(&name.spelling),
                                expression.tokens,
                            ))
                }));
            found.types.extend(
                types
                    .within(&bound)
                    .into_iter()
                    .filter(|id| within(&bound, native.data_type(*id).tokens)),
            );
        }
        found
    }
}

/// Whole-file facts the reference collection selects from, built once per
/// file so each scope costs what its own token ranges contain.
#[derive(Debug)]
pub(crate) struct Facts {
    /// Token spans of the plain-name packages of qualified names.
    qualified_bases: HashSet<(usize, usize)>,
    /// First tokens of the bare-name keys of patterns.
    pattern_keys: HashSet<usize>,
}

impl Facts {
    fn of(tree: &SyntaxTree) -> &Self {
        &tree.spans().imports
    }

    /// The facts of the file whose arenas `native` are.
    pub(crate) fn new(native: &celox_sv_syntax::Declarations) -> Self {
        use celox_sv_syntax::{DataTypeKind, ExprKind};
        {
            let name = |id| {
                matches!(native.expression(id).kind, ExprKind::Name(_))
                    .then_some(native.expression(id).tokens)
            };
            let qualified_bases = native
                .expressions
                .iter()
                .filter_map(|expression| match &expression.kind {
                    ExprKind::Member {
                        expression,
                        separator,
                        ..
                    } if separator == "::" => name(*expression),
                    _ => None,
                })
                .chain(native.types.iter().filter_map(|ty| {
                    matches!(&ty.kind, DataTypeKind::Named(path) if path.len() > 1)
                        .then_some(ty.tokens)
                }))
                .map(|tokens| (tokens.start, tokens.end))
                .collect();
            // Bare pattern keys name members; they do not bind wildcard imports.
            let pattern_keys = native
                .expressions
                .iter()
                .flat_map(|expression| match &expression.kind {
                    ExprKind::Pattern { items, .. } => {
                        items.iter().filter_map(|item| item.key).collect::<Vec<_>>()
                    }
                    _ => Vec::new(),
                })
                .filter_map(name)
                .map(|tokens| tokens.start)
                .collect();
            Self {
                qualified_bases,
                pattern_keys,
            }
        }
    }
}

/// Unqualified expression and type references in the selected native scope.
pub(super) fn unqualified_names(tree: &SyntaxTree) -> HashMap<String, Vec<usize>> {
    referenced_names(tree, true)
}

/// References used to order dependent declarations include this scope's
/// own typedefs. Wildcard import lookup excludes those names.
pub(super) fn referenced_names(
    tree: &SyntaxTree,
    exclude_local_aliases: bool,
) -> HashMap<String, Vec<usize>> {
    use celox_sv_syntax::{DataTypeKind, ExprKind};
    let native = tree.declarations();
    let Ok(ranges) = active_ranges(tree) else {
        return HashMap::default();
    };
    let mut nested = class_member_scopes(tree, false);
    nested.extend_scopes(nested_declarations(tree));
    let aliases = exclude_local_aliases
        .then(|| type_alias_scopes(tree, &generate_scopes(tree).unwrap_or_default()));
    let Facts { pattern_keys, .. } = Facts::of(tree);
    let mut names: HashMap<String, Vec<usize>> = HashMap::default();
    let mut add = |name: &str, offset| {
        let name = normalize_identifier(name);
        if in_ranges(offset, &ranges)
            && !nested.covers(&name, offset)
            && !aliases
                .as_ref()
                .is_some_and(|aliases| aliases.covers(&name, offset))
        {
            names.entry(name).or_default().push(offset);
        }
    };
    // The scope of `C::x` is a name too: it may be a class that a wildcard
    // import makes visible (IEEE 1800-2023 8.23, 26.3), while a package name
    // binds nothing.
    let spans = tree.spans();
    // The types and defaults of the formals of a covergroup name what the
    // scope sees, a wildcard-imported name among it (see
    // `CovergroupFormals`).
    let formals = CovergroupFormals::of(tree, &ranges);
    for id in spans
        .expressions
        .within(&ranges)
        .into_iter()
        .chain(formals.expressions.iter().copied())
    {
        let expression = native.expression(id);
        if let ExprKind::Name(name) = &expression.kind
            && !pattern_keys.contains(&expression.tokens.start)
        {
            add(&name.spelling, expression.tokens.start);
        }
    }
    for id in spans
        .types
        .within(&ranges)
        .into_iter()
        .chain(formals.types.iter().copied())
    {
        let ty = native.data_type(id);
        if let DataTypeKind::Named(path) = &ty.kind
            && let Some(name) = path.first()
        {
            add(&name.name.spelling, ty.tokens.start);
        }
    }
    for offsets in names.values_mut() {
        offsets.sort_unstable();
        offsets.dedup();
    }
    names
}

/// The positions of the names that are the scope of `s::x`.
fn qualifier_offsets(tree: &SyntaxTree) -> HashSet<usize> {
    Facts::of(tree)
        .qualified_bases
        .iter()
        .map(|(start, _)| *start)
        .collect()
}

/// The block that owns a lexical scope with imports of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ScopeOwner {
    /// A generate block, by its native body identity.
    Generate(celox_sv_syntax::BodyItemId),
    /// A procedural block or a task or function body, by the source offset
    /// of its first import (see [`scope::ScopeSymbols::block_imports`]).
    Procedural(usize),
}

/// The lexical scopes of a module that may import: its generate blocks, and
/// the procedural blocks and subroutine bodies that declare imports.
struct GenerateScope {
    parent: Option<usize>,
    id: ScopeOwner,
    start: usize,
    end: usize,
    explicit: Vec<(String, String)>,
    /// `import p::*;`, with the first token of the import, which makes the
    /// names of `p` candidates only for the references after it (26.3).
    wildcard: Vec<(String, usize)>,
    declared: HashSet<String>,
}
impl GenerateScope {
    fn contains(&self, offset: usize) -> bool {
        (self.start..self.end).contains(&offset)
    }

    fn generate_block(&self) -> celox_sv_syntax::BodyItemId {
        match self.id {
            ScopeOwner::Generate(id) => id,
            ScopeOwner::Procedural(_) => unreachable!("generate scopes own generate blocks"),
        }
    }
}

/// The scopes of the procedural blocks and subroutine bodies that declare
/// `procedural`: each such block's imports, from its first import to its end,
/// with the names the block declares (IEEE 1800-2023 26.3, A.2.8).
fn procedural_scopes(procedural: &[ProceduralImport], tree: &SyntaxTree) -> Vec<GenerateScope> {
    if procedural.is_empty() {
        return Vec::new();
    }
    let mut blocks: Vec<GenerateScope> = Vec::new();
    for import in procedural {
        if let Some(block) = blocks.iter_mut().find(|block| block.end == import.end) {
            block.start = block.start.min(import.offset);
            block.explicit.extend(import.explicit.iter().cloned());
            block.wildcard.extend(
                import
                    .wildcard
                    .iter()
                    .map(|package| (package.clone(), import.offset)),
            );
            continue;
        }
        blocks.push(GenerateScope {
            parent: None,
            id: ScopeOwner::Procedural(import.offset),
            start: import.offset,
            end: import.end,
            explicit: import.explicit.clone(),
            wildcard: import
                .wildcard
                .iter()
                .map(|package| (package.clone(), import.offset))
                .collect(),
            declared: HashSet::default(),
        });
    }
    let declarations = nested_declarations(tree);
    for block in &mut blocks {
        block.id = ScopeOwner::Procedural(block.start);
        // The innermost block or body that ends where the imports' block does.
        if let Some((_, _, names)) = declarations
            .iter()
            .filter(|(start, end, _)| *end == block.end && *start <= block.start)
            .max_by_key(|(start, _, _)| *start)
        {
            block.declared = names.clone();
        }
    }
    blocks
}
fn generate_scopes(tree: &SyntaxTree) -> Converted<Vec<GenerateScope>> {
    use celox_sv_syntax::{BodyItemKind, PackageBindingItemKind, PackageBindingKind};
    let native = tree.declarations();
    let mut scopes: Vec<GenerateScope> = Vec::new();
    let mut seen = HashSet::default();
    let mut loop_variables = HashMap::default();
    let mut pending: Vec<(celox_sv_syntax::BodyItemId, Option<usize>, bool)> = tree
        .body_membership()?
        .into_iter()
        .map(|id| (id, None, false))
        .collect();
    while let Some((id, parent, force_scope)) = pending.pop() {
        if !seen.insert(id) {
            return Err(AnalyzerError::Parse(
                "repeated native generate scope".into(),
            ));
        }
        let item = native.body_item(id);
        validate_children(item, native)?;
        if let BodyItemKind::Block {
            label,
            leading_label,
            ..
        } = &item.kind
            && let Some(parent) = parent
            && let Some(label) = label.as_ref().or(leading_label.as_ref())
        {
            // A loop body label is declared beside the loop, not in its
            // implicit genvar scope.
            let parent = if matches!(
                native.body_item(scopes[parent].generate_block()).kind,
                BodyItemKind::Loop { .. }
            ) {
                scopes[parent].parent
            } else {
                Some(parent)
            };
            if let Some(parent) = parent {
                scopes[parent]
                    .declared
                    .insert(normalize_identifier(&label.spelling));
            }
        }
        let owner = if force_scope
            || matches!(
                item.kind,
                BodyItemKind::Block { .. } | BodyItemKind::Loop { .. }
            ) {
            scopes.push(GenerateScope {
                parent,
                id: ScopeOwner::Generate(id),
                start: item.tokens.start,
                end: item.tokens.end,
                explicit: Vec::new(),
                wildcard: Vec::new(),
                declared: HashSet::default(),
            });
            Some(scopes.len() - 1)
        } else {
            parent
        };
        if let Some(owner) = owner {
            scopes[owner].declared.extend(item_names(id, tree));
            if let Some(variable) = loop_variables.remove(&id) {
                scopes[owner].declared.insert(variable);
            }
        }
        match &item.kind {
            BodyItemKind::Region(items)
            | BodyItemKind::Block { items, .. }
            | BodyItemKind::Unconverted { items, .. } => {
                pending.extend(items.iter().map(|id| (*id, owner, false)))
            }
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => pending.extend(std::iter::once(then_body).chain(otherwise).map(|id| {
                (
                    *id,
                    owner,
                    !matches!(native.body_item(*id).kind, BodyItemKind::Conditional { .. }),
                )
            })),
            BodyItemKind::Case { arms, .. } => pending.extend(arms.iter().map(|arm| {
                (
                    arm.body,
                    owner,
                    !matches!(
                        native.body_item(arm.body).kind,
                        BodyItemKind::Conditional { .. }
                    ),
                )
            })),
            BodyItemKind::Loop { variable, body, .. } => {
                scopes[owner.expect("loop owns a scope")]
                    .declared
                    .insert(normalize_identifier(&variable.spelling));
                // Each generated body owns its genvar localparam, ahead of
                // wildcard imports authored in that same body.
                loop_variables.insert(*body, normalize_identifier(&variable.spelling));
                pending.push((*body, owner, true));
            }
            BodyItemKind::PackageBinding(id) => {
                let binding = native.package_binding(*id);
                if binding.kind == PackageBindingKind::Import
                    && let Some(owner) = owner
                {
                    for item in &binding.items {
                        match &item.kind {
                            PackageBindingItemKind::Named { package, name } => {
                                scopes[owner].explicit.push((
                                    normalize_identifier(&package.spelling),
                                    normalize_identifier(&name.spelling),
                                ))
                            }
                            PackageBindingItemKind::Wildcard(package) => scopes[owner]
                                .wildcard
                                .push((normalize_identifier(&package.spelling), item.tokens.start)),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(scopes)
}

/// That the references to `name` on the two sides of the wildcard import
/// that makes it visible, which denote `earlier` and `later`, denote one
/// declaration: a scope binds a name once, so they cannot denote two
/// (IEEE 1800-2023 26.3 binds each reference by its position).
fn one_declaration(
    name: &str,
    earlier: Option<&String>,
    later: Option<&String>,
) -> Result<(), AnalyzerError> {
    if earlier == later {
        return Ok(());
    }
    Err(AnalyzerError::Unsupported(format!(
        "references to `{name}` both before and after the wildcard import that makes it \
         visible, which denote different declarations"
    )))
}

/// What a reference in a generate block names.
enum ScopeLookup {
    /// A declaration of a block around it.
    Declared,
    /// The declaration an import of a block around it binds: that block's
    /// source offset, and the declaration.
    Imported(ScopeOwner, String),
    /// Nothing in the blocks around it: the module's scope decides.
    Outside,
}

/// Look `name`, referenced at `offset`, up in the generate blocks around the
/// reference, innermost first: in each, its declarations, then its explicit
/// imports, then the candidate an earlier reference made locally visible
/// there (`visible`), then its wildcard imports (IEEE 1800-2023 26.3). A
/// candidate the reference finds becomes locally visible in its block.
fn scope_lookup(
    name: &String,
    offset: usize,
    scopes: &[GenerateScope],
    provided: &dyn Fn(&String, &String) -> Result<String, AnalyzerError>,
    packages: &packages::Packages,
    visible: &mut HashMap<(ScopeOwner, String), String>,
) -> Result<ScopeLookup, AnalyzerError> {
    let mut around: Vec<&GenerateScope> = scopes
        .iter()
        .filter(|scope| scope.contains(offset))
        .collect();
    around.sort_by_key(|scope| scope.end - scope.start);
    for scope in around {
        if scope.declared.contains(name) {
            return Ok(ScopeLookup::Declared);
        }
        let mut explicit: Option<String> = None;
        for (package_name, _) in scope.explicit.iter().filter(|(_, item)| item == name) {
            let target = provided(package_name, name)?;
            match &explicit {
                Some(known) if *known != target => {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!("explicitly imported as both `{known}` and `{target}`"),
                    });
                }
                _ => explicit = Some(target),
            }
        }
        if let Some(target) = explicit {
            return Ok(ScopeLookup::Imported(scope.id, target));
        }
        if let Some(target) = visible.get(&(scope.id, name.clone())) {
            return Ok(ScopeLookup::Imported(scope.id, target.clone()));
        }
        let mut found: Option<(String, &String)> = None;
        // A wildcard import makes candidates for the references after it.
        for (package_name, _) in scope.wildcard.iter().filter(|(_, at)| *at < offset) {
            let Some(target) = packages
                .get(package_name)
                .ok_or_else(|| AnalyzerError::UnknownPackage {
                    name: package_name.clone(),
                })?
                .provides(name)
            else {
                continue;
            };
            match &found {
                Some((known, first)) if *known != target => {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!(
                            "declared by both wildcard-imported packages `{first}` and \
                             `{package_name}`"
                        ),
                    });
                }
                Some(_) => {}
                None => found = Some((target, package_name)),
            }
        }
        if let Some((target, _)) = found {
            visible.insert((scope.id, name.clone()), target.clone());
            return Ok(ScopeLookup::Imported(scope.id, target));
        }
    }
    Ok(ScopeLookup::Outside)
}

/// The token ranges of the classes of the scope of `tree` that extend
/// another class, and of their out-of-block methods (8.24), which see what
/// the classes inherit.
fn derived_class_ranges(tree: &SyntaxTree) -> Vec<(usize, usize)> {
    let native = tree.declarations();
    let derived = native
        .classes
        .iter()
        .filter(|class| class.base.is_some())
        .collect::<Vec<_>>();
    if derived.is_empty() {
        return Vec::new();
    }
    let out_of_block = out_of_block_subroutines(native);
    let mut ranges = Vec::new();
    for class in derived {
        ranges.push((class.tokens.start, class.tokens.end));
        ranges.extend(
            out_of_block
                .get(&normalize_identifier(&class.name.spelling))
                .into_iter()
                .flatten()
                .map(|sub| (sub.tokens.start, sub.tokens.end)),
        );
    }
    ranges
}

/// Lexical class members, including in out-of-block methods (8.24, 8.25).
/// For a scope prefix only type parameters can stand in for a class.
fn class_member_scopes(tree: &SyntaxTree, types_only: bool) -> NameRanges {
    use celox_sv_syntax::{BodyItemKind, DataTypeKind, ParameterKind, TypeAliasTarget};
    let native = tree.declarations();
    let mut result = NameRanges::default();
    let Ok(items) = body_items(tree) else {
        return result;
    };
    let mut out_of_block = None;
    for id in items {
        if !matches!(&native.body_item(id).kind, BodyItemKind::Unconverted { category, .. } if category == "class")
        {
            continue;
        }
        let owner = native.body_item(id).tokens;
        for class in native
            .classes
            .iter()
            .filter(|class| owner.start <= class.tokens.start && class.tokens.end <= owner.end)
        {
            let member = |name: &celox_sv_syntax::Name| {
                (normalize_identifier(&name.spelling), class.tokens.start)
            };
            let mut names: Vec<_> = class
                .parameter_ports
                .iter()
                .chain(&class.parameters)
                .flat_map(|id| &native.parameter_declaration(*id).parameters)
                .filter(|parameter| {
                    !types_only || matches!(parameter.kind, ParameterKind::Type { .. })
                })
                .map(|parameter| member(&parameter.name))
                .collect();
            // An embedded covergroup declares both a type name (which can qualify
            // `cg::get_coverage()` / `cg::type_option`) and a property of the class
            // (IEEE 1800-2023 19.4, 19.7.1, 19.8).
            names.extend(
                class
                    .covergroups
                    .iter()
                    .map(|&id| member(&native.covergroup(id).name)),
            );
            if !types_only {
                names.extend(
                    class
                        .methods
                        .iter()
                        .map(|method| member(&native.subroutine(method.subroutine).name)),
                );
                names.extend(class.properties.iter().flat_map(|property| {
                    property
                        .declaration
                        .variables
                        .iter()
                        .map(|variable| member(&variable.name))
                }));
                let aliases = class.type_aliases.iter().filter_map(|&id| {
                    match native.type_alias(id).target {
                        TypeAliasTarget::DataType(ty) => Some(ty),
                        _ => None,
                    }
                });
                let properties = class.properties.iter().map(|p| p.declaration.data_type);
                for ty in aliases.chain(properties) {
                    let ty = native.data_type(ty);
                    let DataTypeKind::Enum { items, .. } = &ty.kind else {
                        continue;
                    };
                    // An initializer can refer to earlier enumerators (6.19).
                    // The next initializer is the first possible such use.
                    let mut start = ty.tokens.end;
                    for item in items.iter().rev() {
                        names.push((normalize_identifier(&item.name.spelling), start));
                        if let Some(value) = item.value {
                            start = native.expression(value).tokens.start;
                        }
                    }
                }
            }
            if names.is_empty() {
                continue;
            }
            // Out-of-block definitions have their class's lexical scope
            // only within that class's declaring scope (8.24, 8.25.1).
            let class_scope =
                super::classes::enclosing_unit(native, class.tokens).map(|unit| unit.tokens);
            let out_of_block = out_of_block.get_or_insert_with(|| out_of_block_subroutines(native));
            for sub in out_of_block
                .get(&normalize_identifier(&class.name.spelling))
                .into_iter()
                .flatten()
            {
                if super::classes::enclosing_unit(native, sub.tokens).map(|unit| unit.tokens)
                    == class_scope
                {
                    // The return type precedes the class qualifier and
                    // resolves in the surrounding scope (8.24).
                    let start = sub
                        .return_type
                        .map_or(sub.tokens.start, |ty| native.data_type(ty).tokens.end);
                    for (name, _) in &names {
                        result.add(name.clone(), start, sub.tokens.end);
                    }
                }
            }
            for (name, start) in names {
                result.add(name, start, class.tokens.end);
            }
        }
    }
    result
}

fn nested_declarations(tree: &SyntaxTree) -> Vec<(usize, usize, HashSet<String>)> {
    use celox_sv_syntax::{
        BodyItemKind, DataTypeKind, ForInitialization, LocalDeclaration, LoopSyntax, StatementKind,
        TypeAliasTarget,
    };
    let native = tree.declarations();
    let mut result = Vec::new();
    let mut pending = Vec::new();
    let Ok(items) = body_items(tree) else {
        return result;
    };
    for id in items {
        match native.body_item(id).kind {
            BodyItemKind::Subroutine(id) => {
                let sub = native.subroutine(id);
                let mut names = HashSet::default();
                names.insert(normalize_identifier(&sub.name.spelling));
                for port in sub
                    .ports
                    .iter()
                    .flatten()
                    .chain(sub.port_declarations.iter().flat_map(|decl| &decl.ports))
                {
                    if let Some(name) = &port.name {
                        names.insert(normalize_identifier(&name.spelling));
                    }
                }
                result.push((sub.tokens.start, sub.tokens.end, names));
                // Walk lexical roots so a nested block keeps its declarations.
                pending.extend(
                    sub.items
                        .iter()
                        .copied()
                        .map(|id| (id, Some(result.len() - 1))),
                );
            }
            BodyItemKind::Procedure(id) => pending.push((native.procedure(id).body, None)),
            _ => {}
        }
    }
    let mut seen = HashSet::default();
    while let Some((id, mut owner)) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let statement = native.statement(id);
        if matches!(
            statement.kind,
            StatementKind::Block { .. }
                | StatementKind::Parallel { .. }
                | StatementKind::Loop {
                    kind: LoopSyntax::For(_),
                    ..
                }
        ) {
            result.push((
                statement.tokens.start,
                statement.tokens.end,
                HashSet::default(),
            ));
            owner = Some(result.len() - 1);
        }
        if let Some(owner) = owner {
            let names = &mut result[owner].2;
            let mut types = Vec::new();
            match &statement.kind {
                StatementKind::Declaration(
                    LocalDeclaration::Variables(decl) | LocalDeclaration::Constructed(decl),
                ) => {
                    for var in &decl.variables {
                        names.insert(normalize_identifier(&var.name.spelling));
                    }
                    types.push(decl.data_type);
                }
                StatementKind::Declaration(LocalDeclaration::Parameters(id)) => {
                    for parameter in &native.parameter_declaration(*id).parameters {
                        names.insert(normalize_identifier(&parameter.name.spelling));
                    }
                }
                StatementKind::Declaration(LocalDeclaration::TypeAlias(id)) => {
                    let alias = native.type_alias(*id);
                    names.insert(normalize_identifier(&alias.name.spelling));
                    if let TypeAliasTarget::DataType(id) = alias.target {
                        types.push(id);
                    }
                }
                StatementKind::Loop {
                    kind: LoopSyntax::For(header),
                    ..
                } => {
                    if let Some(ForInitialization::Declarations(decls)) = &header.initialization {
                        for decl in decls {
                            for var in &decl.variables {
                                names.insert(normalize_identifier(&var.name.spelling));
                            }
                        }
                    }
                }
                _ => {}
            }
            for ty in types {
                if let DataTypeKind::Enum { items, .. } = &native.data_type(ty).kind {
                    for item in items {
                        names.insert(normalize_identifier(&item.name.spelling));
                    }
                }
            }
        }
        pending.extend(statement.kind.children().map(|id| (id, owner)));
    }
    result
}

/// The symbols a scope starts from: those of every package it uses, directly
/// or through another package, and an alias for each name its imports bind.
/// `unit` is the compilation unit of the module's source file.
pub(super) fn imported_symbols(
    tree: &SyntaxTree,
    packages: &packages::Packages,
    unit: Option<&packages::Unit>,
) -> Result<ScopeSymbols, AnalyzerError> {
    Ok(resolve_imports(tree, packages, unit)?.symbols)
}

/// The imports of a scope, resolved.
pub(super) struct ResolvedImports {
    /// The symbols the scope starts from (see [`imported_symbols`]).
    pub symbols: ScopeSymbols,
    /// The names a package exports, and the qualified names of the
    /// declarations they denote (IEEE 1800-2023 26.6).
    pub exports: HashMap<String, String>,
}

/// A name an import binds: the declaration it denotes, and the imported
/// packages it is imported through.
struct Binding {
    name: String,
    target: String,
    through: Vec<String>,
}

pub(super) fn resolve_imports(
    tree: &SyntaxTree,
    packages: &packages::Packages,
    unit: Option<&packages::Unit>,
) -> Result<ResolvedImports, AnalyzerError> {
    resolve_nested_imports(tree, packages, unit, None)
}

pub(super) fn resolve_nested_imports(
    tree: &SyntaxTree,
    packages: &packages::Packages,
    unit: Option<&packages::Unit>,
    enclosing: Option<&EnclosingScope>,
) -> Result<ResolvedImports, AnalyzerError> {
    let mut resolved = resolve_scope_imports(tree, packages, unit, enclosing)?;
    resolved.symbols.design_subroutines = packages.design_subroutines.clone();
    // Every scope may reach the interface instances through virtual
    // interfaces (IEEE 1800-2023 25.9), but those of an interface would be
    // bound into each instance of it.
    if packages.virtual_interfaces.is_some()
        && !tree
            .root_unit()
            .is_ok_and(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface)
    {
        let symbols = &mut resolved.symbols;
        for signal in packages.virtual_interface_signals.iter().cloned() {
            if !symbols
                .state_signals
                .iter()
                .any(|known| known.name == signal.name)
            {
                symbols.state_signals.push(signal);
            }
        }
        // The subroutines that call interface tasks and functions through
        // virtual interfaces, which a scope copies when it calls them.
        virtual_interface_calls::import(symbols, &packages.virtual_interface_calls);
    }
    Ok(resolved)
}

fn resolve_scope_imports(
    tree: &SyntaxTree,
    packages: &packages::Packages,
    unit: Option<&packages::Unit>,
    enclosing: Option<&EnclosingScope>,
) -> Result<ResolvedImports, AnalyzerError> {
    let imports = ScopeImports::from_scope(tree)?;
    // A module sees the compilation-unit items declared before it, which are
    // also those declared before any reference in it.
    let start = tree.scope_start()?;
    let package = |name: &String| {
        packages
            .get(name)
            .ok_or_else(|| AnalyzerError::UnknownPackage { name: name.clone() })
    };
    // A package scope may also be a class scope, but an import or an export
    // names a package.
    for name in imports
        .explicit
        .iter()
        .map(|(package, _)| package)
        .chain(&imports.wildcard)
        .chain(imports.exports.iter().filter_map(|export| match export {
            Export::All => None,
            Export::Wildcard(package) | Export::Item(package, _) => Some(package),
        }))
    {
        package(name)?;
    }
    // So does an import of a generate block, whether or not a reference uses
    // it.
    // So does one of a procedural block: blocks are looked up as generate
    // blocks are.
    let mut all_scopes = generate_scopes(tree)?;
    all_scopes.extend(procedural_scopes(&imports.procedural, tree));
    for scope in &all_scopes {
        for name in scope
            .explicit
            .iter()
            .map(|(package, _)| package)
            .chain(scope.wildcard.iter().map(|(package, _)| package))
        {
            package(name)?;
        }
    }
    // A package may name its own items through its scope.
    let own = tree
        .root_unit()
        .ok()
        .filter(|unit| unit.kind == celox_sv_syntax::UnitKind::Package)
        .map(|unit| normalize_identifier(&unit.name.spelling))
        .or_else(|| {
            (tree.scope_handle() == crate::source_tree::ScopeHandle::Compilation)
                .then(|| "$unit".into())
        });
    let mut own_names = None;
    let mut exported_references = Vec::new();
    let mut own_exported: Vec<String> = Vec::new();
    // Whether the scope uses an item of its compilation unit.
    let mut uses_unit = false;
    for ((package_name, name), in_derived) in
        imports.qualified.iter().zip(&imports.qualified_in_derived)
    {
        // A type parameter a class inherits may name the class whose member
        // the reference names; binding resolves it.
        if *in_derived
            && package_name != packages::UNIT
            && packages.get(package_name).is_none()
            && own.as_ref() != Some(package_name)
        {
            continue;
        }
        if own.as_ref() == Some(package_name) {
            // The package names one of its own items.
            if own_names.is_none() {
                own_names = Some(scope_names(tree)?);
            }
            let own_names = own_names.as_ref().expect("populated scope names");
            // A name the package exports is known once its imports are.
            if !own_names.contains(name) && !own_exported.contains(name) {
                own_exported.push(name.clone());
            }
            continue;
        }
        // Defer the implicit std fallback until all user packages are known,
        // including packages declared in another source file (26.7).
        if package_name == "process"
            && packages.get(package_name).is_none()
            && matches!(
                name.as_str(),
                "self" | "state" | "FINISHED" | "RUNNING" | "WAITING" | "SUSPENDED" | "KILLED"
            )
        {
            continue;
        }
        if package_name == packages::UNIT {
            // `$unit` does not reach items declared later (IEEE 1800-2023
            // 3.12.1).
            if !unit.is_some_and(|unit| unit.visibility.declares_before(name, start)) {
                return Err(AnalyzerError::UnknownPackageItem {
                    package: package_name.clone(),
                    name: name.clone(),
                });
            }
            uses_unit = true;
            continue;
        }
        // A qualified name names a declaration of the package, or one it
        // exports: `q::x` then denotes the declaration `x` denotes in `q`
        // (IEEE 1800-2023 26.6).
        // `C::x` names a member of a class `C` that an import of the scope,
        // or of its compilation unit before it, makes visible (IEEE
        // 1800-2023 8.23, 26.3).
        let unit_imports = unit
            .iter()
            .flat_map(|unit| &unit.visibility.imports)
            .filter(|(offset, ..)| *offset < start)
            .map(|(_, package, item)| (package, item.as_ref()));
        if packages.get(package_name).is_none()
            && imports
                .explicit
                .iter()
                .map(|(package, item)| (package, Some(item)))
                .chain(imports.wildcard.iter().map(|package| (package, None)))
                .chain(unit_imports)
                .any(|(imported, item)| match item {
                    Some(item) => item == package_name,
                    None => packages
                        .get(imported)
                        .is_some_and(|imported| imported.provides(package_name).is_some()),
                })
        {
            continue;
        }
        let package_symbols = package(package_name)?;
        if !package_symbols.declares(name) {
            let target = package_symbols.provides(name).ok_or_else(|| {
                AnalyzerError::UnknownPackageItem {
                    package: package_name.clone(),
                    name: name.clone(),
                }
            })?;
            let reference = (format!("{package_name}::{name}"), target);
            if !exported_references.contains(&reference) {
                exported_references.push(reference);
            }
        }
    }
    let mut symbols = ScopeSymbols {
        package_scopes: packages
            .names()
            .map(str::to_owned)
            .chain(own.iter().cloned())
            .collect(),
        ..ScopeSymbols::default()
    };
    let mut used = Vec::new();
    for package in imports.packages.iter().chain(
        unit.iter()
            .flat_map(|unit| &unit.visibility.imports)
            .map(|(_, package, _)| package),
    ) {
        packages.closure(package, &mut used);
    }
    if used.is_empty() && unit.is_none() && enclosing.is_none() {
        if let (Some(own), Some(name)) = (&own, own_exported.first()) {
            return Err(AnalyzerError::UnknownPackageItem {
                package: own.clone(),
                name: name.clone(),
            });
        }
        return Ok(ResolvedImports {
            symbols,
            exports: HashMap::default(),
        });
    }
    for package in used.iter().filter_map(|package| packages.get(package)) {
        symbols.extend(&package.symbols);
    }
    symbols.alias_many(
        exported_references
            .iter()
            .map(|(name, target)| (name.as_str(), target.as_str())),
    );
    let mut local = scope_declarations(tree)?;
    // The declaration `package_name::name` denotes, for an import.
    let provided = |package_name: &String, name: &String| -> Result<String, AnalyzerError> {
        package(package_name)?
            .provides(name)
            .ok_or_else(|| AnalyzerError::UnknownPackageItem {
                package: package_name.clone(),
                name: name.clone(),
            })
    };
    let mut bindings: Vec<Binding> = Vec::new();
    // An explicit import of a name the scope declares, or imports from
    // another declaration, is illegal (IEEE 1800-2023 26.3); importing one
    // declaration through several packages is not (26.6).
    let bind_explicitly = |bindings: &mut Vec<Binding>,
                           package_name: &String,
                           name: &String,
                           form: &str|
     -> Result<(), AnalyzerError> {
        let target = provided(package_name, name)?;
        if local.contains_key(name) {
            return Err(AnalyzerError::ImportConflict {
                name: name.clone(),
                detail: format!(
                    "`{form} {package_name}::{name};` names an item the scope declares"
                ),
            });
        }
        if let Some(binding) = bindings.iter_mut().find(|binding| binding.name == *name) {
            if binding.target != target {
                return Err(AnalyzerError::ImportConflict {
                    name: name.clone(),
                    detail: format!(
                        "explicitly imported as both `{}` and `{target}`",
                        binding.target
                    ),
                });
            }
            if !binding.through.contains(package_name) {
                binding.through.push(package_name.clone());
            }
            return Ok(());
        }
        bindings.push(Binding {
            name: name.clone(),
            target,
            through: vec![package_name.clone()],
        });
        Ok(())
    };
    for (package_name, name) in &imports.explicit {
        bind_explicitly(&mut bindings, package_name, name, "import")?;
    }
    // The packages a wildcard import before `offset` makes `name` a
    // candidate through for a reference there, and the one declaration they
    // provide (IEEE 1800-2023 26.3).
    let candidates = |name: &String,
                      offset: usize|
     -> Result<Option<(String, Vec<String>)>, AnalyzerError> {
        let mut found: Option<(String, Vec<String>)> = None;
        for package_name in imports.wildcard.iter().filter(|package| {
            imports
                .wildcard_at
                .get(*package)
                .is_none_or(|at| *at < offset)
        }) {
            let Some(target) = package(package_name)?.provides(name) else {
                continue;
            };
            match &mut found {
                None => found = Some((target, vec![package_name.clone()])),
                Some((known, through)) if *known == target => through.push(package_name.clone()),
                Some((_, through)) => {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!(
                            "declared by both wildcard-imported packages `{}` and `{package_name}`",
                            through[0]
                        ),
                    });
                }
            }
        }
        Ok(found)
    };
    let scoped_imports = all_scopes
        .iter()
        .any(|scope| !scope.explicit.is_empty() || !scope.wildcard.is_empty());
    let mut referenced = if imports.wildcard.is_empty() && unit.is_none() && !scoped_imports {
        HashMap::default()
    } else {
        unqualified_names(tree)
    };
    // The scope of `p::x` that names a package refers to no item.
    let qualifiers = qualifier_offsets(tree);
    referenced.retain(|name, offsets| {
        if packages.get(name).is_some() {
            offsets.retain(|offset| !qualifiers.contains(offset));
        }
        !offsets.is_empty()
    });
    // A reference in a generate block is looked up in that block and the
    // blocks around it first (IEEE 1800-2023 26.3): the references the
    // imports of a block bind, by name, with the block and the declaration.
    let mut scoped: HashMap<String, Vec<(celox_sv_syntax::BodyItemId, String)>> =
        HashMap::default();
    let mut block_imports: HashMap<usize, HashMap<String, String>> = HashMap::default();
    // The references an import of a block resolves, with the declaration
    // each denotes at its position (checked against the aliases below).
    let mut block_resolved: Vec<(String, usize, String)> = Vec::new();
    if scoped_imports {
        for scope in &all_scopes {
            let mut explicit: HashMap<&String, String> = HashMap::default();
            for (package_name, name) in &scope.explicit {
                // Every explicit import names an item of its package, and one
                // declaration per name, whether or not a reference uses it.
                let target = provided(package_name, name)?;
                if let Some(known) = explicit.get(name)
                    && *known != target
                {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!("explicitly imported as both `{known}` and `{target}`"),
                    });
                }
                explicit.insert(name, target);
                if scope.declared.contains(name) {
                    let block = match scope.id {
                        ScopeOwner::Generate(_) => "generate block",
                        ScopeOwner::Procedural(_) => "block",
                    };
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!(
                            "`import {package_name}::{name};` names an item the {block} declares"
                        ),
                    });
                }
            }
        }
        // The candidates references made locally visible in each block.
        let mut visible = HashMap::default();
        for (name, offsets) in &mut referenced {
            let mut outer = Vec::new();
            for &offset in offsets.iter() {
                match scope_lookup(name, offset, &all_scopes, &provided, packages, &mut visible)? {
                    ScopeLookup::Declared => {}
                    ScopeLookup::Imported(ScopeOwner::Generate(block), target) => {
                        block_resolved.push((name.clone(), offset, target.clone()));
                        scoped
                            .entry(name.clone())
                            .or_default()
                            .push((block, target));
                    }
                    // The builder of the block's body binds it there, from
                    // the block's first import on.
                    ScopeLookup::Imported(ScopeOwner::Procedural(block), target) => {
                        block_resolved.push((name.clone(), offset, target.clone()));
                        block_imports
                            .entry(block)
                            .or_default()
                            .insert(name.clone(), target);
                    }
                    ScopeLookup::Outside => outer.push(offset),
                }
            }
            *offsets = outer;
        }
        referenced.retain(|_, offsets| !offsets.is_empty());
    }
    // The first reference of the module's scope to a name that a wildcard
    // import before it provides imports that declaration, which is locally
    // visible to the references after it (IEEE 1800-2023 26.3): they bind
    // it even after another wildcard import that also declares the name.
    // A declaration of the scope and an explicit import come first, and a
    // reference after `export p::x;` binds the export: wildcard candidates
    // do not take part there.
    let exported_before = |name: &String, offset: usize| {
        imports.exports.iter().any(|export| match export {
            Export::Item(package_name, item) => {
                item == name
                    && imports
                        .export_offsets
                        .get(&(package_name.clone(), name.clone()))
                        .is_some_and(|at| *at < offset)
            }
            _ => false,
        })
    };
    let mut module_visible: HashMap<String, (usize, (String, Vec<String>))> = HashMap::default();
    if !imports.wildcard.is_empty() {
        let derived = derived_class_ranges(tree);
        for (name, offsets) in &referenced {
            if let Some(&declared) = local.get(name) {
                // An earlier reference that resolved through a wildcard
                // makes the imported name local. A later declaration of
                // that name is then illegal (IEEE 1800-2023 26.3).
                for &offset in offsets.iter().take_while(|&&at| at < declared) {
                    // A base class can provide the name (8.13). Its
                    // members are resolved only when the class binds.
                    if derived
                        .iter()
                        .any(|&(start, end)| (start..end).contains(&offset))
                    {
                        continue;
                    }
                    if !all_scopes
                        .iter()
                        .any(|scope| scope.contains(offset) && scope.declared.contains(name))
                        && let Some((target, _)) = candidates(name, offset)?
                    {
                        return Err(AnalyzerError::ImportConflict {
                            name: name.clone(),
                            detail: format!(
                                "declared after a reference imported `{target}` through a wildcard"
                            ),
                        });
                    }
                }
                continue;
            }
            if bindings.iter().any(|binding| binding.name == *name) {
                continue;
            }
            for &offset in offsets {
                if exported_before(name, offset) {
                    break;
                }
                if let Some(found) = candidates(name, offset)? {
                    module_visible.insert(name.clone(), (offset, found));
                    break;
                }
            }
        }
    }
    // `export p::x;` refers to `x`: it imports a candidate the scope does
    // not otherwise reference, like an explicit import (IEEE 1800-2023 26.6),
    // before other references bind names through wildcard imports.
    for export in &imports.exports {
        let Export::Item(package_name, name) = export else {
            continue;
        };
        if local.contains_key(name) {
            return Err(AnalyzerError::ImportConflict {
                name: name.clone(),
                detail: format!(
                    "`export {package_name}::{name};` names an item the package declares"
                ),
            });
        }
        let target = provided(package_name, name)?;
        let imported_through = imports
            .explicit
            .iter()
            .any(|(explicit, item)| explicit == package_name && item == name)
            || imports.wildcard.contains(package_name);
        if !imported_through {
            return Err(AnalyzerError::ImportConflict {
                name: name.clone(),
                detail: format!(
                    "`export {package_name}::{name};` exports a name the package does not \
                     import from `{package_name}`"
                ),
            });
        }
        match bindings.iter_mut().find(|binding| binding.name == *name) {
            Some(binding) if binding.target != target => {
                return Err(AnalyzerError::ImportConflict {
                    name: name.clone(),
                    detail: format!(
                        "`export {package_name}::{name};` exports `{target}`, but the package \
                         imports `{}`",
                        binding.target
                    ),
                });
            }
            Some(binding) => {
                if !binding.through.contains(package_name) {
                    binding.through.push(package_name.clone());
                }
            }
            None => {
                // A reference before the export resolves without it.
                if let Some(export_offset) = imports
                    .export_offsets
                    .get(&(package_name.clone(), name.clone()))
                    && let Some(&reference) =
                        referenced.get(name).and_then(|offsets| offsets.first())
                    && reference < *export_offset
                    && let Some((earlier, _)) = candidates(name, reference)?
                    && earlier != target
                {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!(
                            "referenced as `{earlier}` before `export {package_name}::{name};`"
                        ),
                    });
                }
                bind_explicitly(&mut bindings, package_name, name, "export")?
            }
        }
    }
    // The unit's imports before the module (IEEE 1800-2023 26.3).
    let unit_imports: Vec<_> = unit
        .iter()
        .flat_map(|unit| &unit.visibility.imports)
        .filter(|(offset, ..)| *offset < start)
        .collect();
    // The declaration that `name` denotes in the compilation unit around the
    // scope, when the scope neither declares nor imports it: an item of the
    // unit declared before the scope, or one the unit's imports before it
    // import, explicitly or through a wildcard.
    let outer_target = |name: &String| -> Result<Option<String>, AnalyzerError> {
        let Some(unit) = unit else {
            return Ok(None);
        };
        if unit.visibility.declares_before(name, start) {
            return Ok(Some(format!("{}::{name}", packages::UNIT)));
        }
        // Several explicit imports of `name` must import one declaration.
        let mut explicit: Option<String> = None;
        for (_, package_name, _) in unit_imports
            .iter()
            .filter(|(_, _, item)| item.as_ref() == Some(name))
        {
            let provided = provided(package_name, name)?;
            match &explicit {
                Some(known) if *known != provided => {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!("explicitly imported as both `{known}` and `{provided}`"),
                    });
                }
                Some(_) => {}
                None => explicit = Some(provided),
            }
        }
        if explicit.is_some() {
            return Ok(explicit);
        }
        let mut found: Option<(String, &String)> = None;
        for (_, package_name, _) in unit_imports.iter().filter(|(_, _, item)| item.is_none()) {
            let Some(target) = package(package_name)?.provides(name) else {
                continue;
            };
            match &found {
                Some((known, first)) if *known != target => {
                    return Err(AnalyzerError::ImportConflict {
                        name: name.clone(),
                        detail: format!(
                            "declared by both wildcard-imported packages `{first}` and \
                             `{package_name}`"
                        ),
                    });
                }
                Some(_) => {}
                None => found = Some((target, package_name)),
            }
        }
        Ok(found.map(|(target, _)| target))
    };
    if !imports.wildcard.is_empty() {
        for name in referenced.keys() {
            if local.contains_key(name) {
                continue;
            }
            // An explicitly imported name is not a wildcard candidate
            // (IEEE 1800-2023 26.3).
            if bindings.iter().any(|binding| binding.name == *name) {
                continue;
            }
            // A wildcard import binds the references after the first that
            // finds it; the check below rejects the references before it
            // that denote another declaration.
            if let Some((_, (target, through))) = module_visible.get(name) {
                bindings.push(Binding {
                    name: name.clone(),
                    target: target.clone(),
                    through: through.clone(),
                });
            }
        }
    }
    // Inside a nested declaration, the parent precedes the compilation
    // unit in lexical lookup. Child declarations and imports take priority.
    if let Some(enclosing) = enclosing {
        let hidden = local
            .keys()
            .cloned()
            .chain(bindings.iter().map(|b| b.name.clone()))
            .collect();
        let visible = enclosing.symbols().without(&hidden);
        for name in visible
            .type_aliases
            .keys()
            .chain(visible.parameter_values.keys())
            .chain(visible.constant_types.keys())
            .chain(visible.const_env.keys())
        {
            local.insert(name.clone(), 0);
        }
        symbols.extend(&visible);
    }
    // The compilation unit encloses the module: a name the module neither
    // declares nor imports is looked up among the unit's items declared
    // before it, and then through the unit's imports before it.
    if let Some(unit) = unit {
        // Explicit imports of one name into the unit must import one
        // declaration, whether or not the module uses it (IEEE 1800-2023
        // 26.3).
        let mut explicit: HashMap<&String, String> = HashMap::default();
        for (_, package_name, item) in &unit.visibility.imports {
            let Some(name) = item else {
                continue;
            };
            let target = provided(package_name, name)?;
            if unit.visibility.declared_at.contains_key(name) {
                return Err(AnalyzerError::ImportConflict {
                    name: name.clone(),
                    detail: format!(
                        "`import {target};` names an item the compilation unit declares"
                    ),
                });
            }
            if let Some(known) = explicit.get(name)
                && *known != target
            {
                return Err(AnalyzerError::ImportConflict {
                    name: name.clone(),
                    detail: format!("explicitly imported as both `{known}` and `{target}`"),
                });
            }
            explicit.insert(name, target);
        }
        for name in referenced.keys() {
            if local.contains_key(name) || bindings.iter().any(|binding| binding.name == *name) {
                continue;
            }
            let target = outer_target(name)?;
            uses_unit |= unit.visibility.declares_before(name, start);
            if let Some(target) = target {
                bindings.push(Binding {
                    name: name.clone(),
                    target,
                    through: Vec::new(),
                });
            }
        }
    }
    // A name the generate blocks import is a name of the whole module when
    // nothing else gives it a meaning; otherwise each block that imports
    // another declaration than the one visible around it names it there.
    let mut generate_imports: HashMap<celox_sv_syntax::BodyItemId, HashMap<String, String>> =
        HashMap::default();
    for (name, mut uses) in scoped {
        let outside = bindings
            .iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.target.clone());
        let first = &uses[0].1;
        // A declaration in another generate block also gives the name a
        // meaning there.
        if outside.is_none()
            && !local.contains_key(&name)
            && !referenced.contains_key(&name)
            && !all_scopes.iter().any(|scope| {
                matches!(scope.id, ScopeOwner::Generate(_)) && scope.declared.contains(&name)
            })
            && uses.iter().all(|(_, target)| target == first)
        {
            bindings.push(Binding {
                name,
                target: first.clone(),
                through: Vec::new(),
            });
            continue;
        }
        uses.sort_by_key(|(id, target)| {
            (
                all_scopes
                    .iter()
                    .find(|scope| scope.id == ScopeOwner::Generate(*id))
                    .map(|scope| scope.start),
                target.clone(),
            )
        });
        uses.dedup();
        // A block around `block` that imports another declaration, or
        // declares the name, hides the module's binding there.
        let encloses = |scope: &GenerateScope, block: celox_sv_syntax::BodyItemId| {
            all_scopes
                .iter()
                .find(|inner| inner.id == ScopeOwner::Generate(block))
                .is_some_and(|inner| scope.start < inner.start && scope.contains(inner.start))
        };
        let hidden = |block: celox_sv_syntax::BodyItemId, target: &String| {
            uses.iter().any(|(outer, other)| {
                other != target
                    && all_scopes.iter().any(|scope| {
                        scope.id == ScopeOwner::Generate(*outer) && encloses(scope, block)
                    })
            }) || all_scopes
                .iter()
                .any(|scope| scope.declared.contains(&name) && encloses(scope, block))
        };
        for (block, target) in &uses {
            if outside.as_ref() == Some(target) && !hidden(*block, target) {
                continue;
            }
            generate_imports
                .entry(*block)
                .or_default()
                .insert(name.clone(), target.clone());
        }
    }
    // Each name is bound by an alias of a scope: of the module, a generate
    // block or a procedural block (an export too binds one of the module).
    // An alias covers every reference in its scope, so every reference it
    // covers has to denote, at its own position (IEEE 1800-2023 26.3), the
    // declaration the alias binds; the bindings are not positional yet.
    {
        let module_bindings: HashMap<&String, &String> = bindings
            .iter()
            .map(|binding| (&binding.name, &binding.target))
            .collect();
        let mut aliased: HashSet<&String> = module_bindings.keys().copied().collect();
        aliased.extend(generate_imports.values().flat_map(|names| names.keys()));
        aliased.extend(block_imports.values().flat_map(|names| names.keys()));
        let mut importing: Vec<&GenerateScope> = all_scopes
            .iter()
            .filter(|scope| !scope.explicit.is_empty() || !scope.wildcard.is_empty())
            .collect();
        importing.sort_by_key(|scope| scope.end - scope.start);
        // The declaration the alias that covers the reference at `offset`
        // binds `name` to: the innermost block's that names it, or the
        // module's.
        let served = |name: &String, offset: usize| -> Option<&String> {
            for scope in importing.iter().filter(|scope| scope.contains(offset)) {
                let names = match scope.id {
                    ScopeOwner::Generate(block) => generate_imports.get(&block),
                    ScopeOwner::Procedural(start) => block_imports.get(&start),
                };
                if let Some(target) = names.and_then(|names| names.get(name)) {
                    return Some(target);
                }
            }
            module_bindings.get(name).copied()
        };
        // The declaration `name` denotes at `offset` in the module's scope:
        // an explicit import, an export before it, a wildcard import before
        // it, or the compilation unit around.
        let mut outer: HashMap<String, Option<String>> = HashMap::default();
        let mut denoted = |name: &String, offset: usize| -> Result<Option<String>, AnalyzerError> {
            if let Some((package_name, _)) = imports.explicit.iter().find(|(_, item)| item == name)
            {
                return provided(package_name, name).map(Some);
            }
            for export in &imports.exports {
                if let Export::Item(package_name, item) = export
                    && item == name
                    && imports
                        .export_offsets
                        .get(&(package_name.clone(), name.clone()))
                        .is_some_and(|at| *at < offset)
                {
                    return provided(package_name, name).map(Some);
                }
            }
            // No wildcard import before the first reference that finds one
            // provides the name.
            if let Some((at, (target, _))) = module_visible.get(name)
                && *at <= offset
            {
                return Ok(Some(target.clone()));
            }
            if let Some(target) = outer.get(name) {
                return Ok(target.clone());
            }
            let target = outer_target(name)?;
            outer.insert(name.clone(), target.clone());
            Ok(target)
        };
        for (name, offset, target) in &block_resolved {
            if aliased.contains(name) {
                one_declaration(name, served(name, *offset), Some(target))?;
            }
        }
        for (name, offsets) in &referenced {
            if local.contains_key(name) || !aliased.contains(name) {
                continue;
            }
            for &offset in offsets {
                let meaning = denoted(name, offset)?;
                one_declaration(name, served(name, offset), meaning.as_ref())?;
            }
        }
    }
    symbols.generate_imports = generate_imports;
    symbols.block_imports = block_imports;
    let mut exports = HashMap::default();
    for export in &imports.exports {
        for binding in &bindings {
            let exported = match export {
                Export::All => true,
                Export::Wildcard(package_name) => binding.through.contains(package_name),
                Export::Item(package_name, name) => {
                    binding.name == *name && binding.through.contains(package_name)
                }
            };
            if exported {
                exports.insert(binding.name.clone(), binding.target.clone());
            }
        }
    }
    // `q::x` in `q` names the declaration `q` exports as `x`.
    if let Some(own) = &own {
        for name in &own_exported {
            let target = exports
                .get(name)
                .ok_or_else(|| AnalyzerError::UnknownPackageItem {
                    package: own.clone(),
                    name: name.clone(),
                })?;
            symbols.alias(&format!("{own}::{name}"), target);
        }
    }
    if let Some(unit) = unit {
        if uses_unit {
            symbols.extend(&unit.scope.as_ref().map_err(Clone::clone)?.symbols);
        } else {
            // A specialization the scope takes may still name a class of the
            // unit, such as a class a package's factory creates: one the
            // scope sees, declared before it (3.12.1). A unit that cannot be
            // analyzed is reported when one does.
            symbols.unit = Some(Arc::new(crate::ast::scope::DeferredUnit {
                items: unit
                    .visibility
                    .declared_at
                    .keys()
                    .filter(|name| unit.visibility.declares_before(name, start))
                    .map(|name| packages::unit_item_identity(tree.compilation_path(), name))
                    .collect(),
                symbols: unit
                    .scope
                    .as_ref()
                    .map(|scope| scope.symbols.clone())
                    .map_err(Clone::clone),
            }));
        }
    }
    symbols.alias_many(
        bindings
            .iter()
            .map(|b| (b.name.as_str(), b.target.as_str())),
    );
    Ok(ResolvedImports { symbols, exports })
}
