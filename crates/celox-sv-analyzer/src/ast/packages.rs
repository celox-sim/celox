//! Packages (IEEE 1800-2023 26) and compilation units (3.12.1).
//!
//! A package is analyzed after the packages it depends on, with the
//! collectors that analyze a module: its declarations form a scope of their
//! own. Its symbols are exported under their qualified names `p::x`, with the
//! references among them bound to those names (see the `scope` module). A
//! module or package that uses packages starts from their symbols, and from
//! an alias for each name its imports bind (see the `imports` module). Importing
//! scopes can request additional class specializations; their declarations and
//! bodies are bound in the retained package scope (see `classes::foreign`).
//!
//! Each source file is a compilation unit of its own. Its declarations
//! outside any module or package form the compilation-unit scope `$unit`,
//! which is analyzed like a package: the scope can hold any item a package
//! can (3.12.1). A module of the file sees the items of its unit declared
//! before it, and every subroutine of the unit, after its own scope.

use std::path::PathBuf;

use super::module_elaboration::link;
use super::scope::ScopeSymbols;
use super::*;

/// The subroutines and their locals of every package of a design, by name,
/// with what their bodies may name of their packages: the packages'
/// variables and DPI imports; and the classes of the packages, whose
/// objects any scope may handle.
#[derive(Debug, Default)]
pub(crate) struct DesignSubroutines {
    pub(super) subroutines: HashMap<String, Arc<Subroutine>>,
    pub(super) classes: HashMap<String, Arc<classes::Class>>,
    pub(super) locals: HashMap<String, Arc<LocalVariable>>,
    pub(super) state_signals: HashMap<String, Signal>,
    pub(super) dpi_imports: HashMap<String, crate::ir::DpiImport>,
}

/// [`DesignSubroutines`] shared by the scopes of a design, equal when they
/// are the same.
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedDesignSubroutines(pub(super) Option<Arc<DesignSubroutines>>);

impl PartialEq for SharedDesignSubroutines {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for SharedDesignSubroutines {}

/// The analyzed packages of a design.
#[derive(Debug, Clone, Default)]
pub struct Packages {
    /// What analyzing the packages made that modules analyzed with them
    /// continue from.
    design: Design,
    pub(crate) interface_plan: Arc<interfaces::NativeInterfacePlan>,
    /// All interface declaration names, including unsupported non-ANSI bodies.
    /// Namespace validation must not depend on sources selected for binding.
    pub(crate) interface_names: HashSet<String>,
    /// Original syntax shared with interface instances; never generated source.
    pub(crate) interface_sources: HashMap<String, (std::sync::Arc<SyntaxTree>, PathBuf)>,
    pub(super) timescales: Arc<timescales::Timescales>,
    packages: HashMap<String, Arc<Package>>,
    /// The packages whose state the analysis of the packages could not be
    /// linked into, which were analyzed again, with why (see
    /// `link_package`).
    analyzed_again: Vec<(String, &'static str)>,
    /// The compilation unit of each source file that declares items outside
    /// its modules and packages.
    units: HashMap<PathBuf, Arc<Unit>>,
    /// What analyzing each interface that no source references found wrong
    /// with it, by its name (see [`Self::check_unreferenced_interfaces`]).
    unreferenced_interfaces: Vec<(String, AnalyzerError)>,
    /// What analyzing the packages warned about.
    warnings: Vec<super::warnings::AnalyzerWarning>,
    /// The virtual interfaces of the design, which the modules that use the
    /// packages are analyzed with.
    pub(crate) virtual_interfaces: Option<Arc<virtual_interfaces::VirtualInterfaces>>,
    /// The signals through which every scope reaches the interface
    /// instances of the design (see [`virtual_interfaces::member_signals`]),
    /// with types bound in the table the modules start from.
    pub(super) virtual_interface_signals: Arc<[Signal]>,
    /// The subroutines that call the tasks and functions of interfaces
    /// through virtual interfaces (see [`Self::build_virtual_interface_calls`]).
    pub(super) virtual_interface_calls: Arc<virtual_interface_calls::Subroutines>,
    /// The subroutines of all the packages (see [`Self::build_design_subroutines`]).
    pub(super) design_subroutines: SharedDesignSubroutines,
    /// The assertion control state of the design, when a source calls
    /// `$asserton` or `$assertoff` (IEEE 1800-2023 20.11): the state module
    /// of a package no source declares, whose variable every module shares.
    assertion_control: Option<crate::ir::Module>,
    /// Only designs with an SDF task need writable path delay tables.
    pub(super) annotates_paths: bool,
}

/// What the analyses of the modules of a design add to the packages they
/// use: the specializations of package class templates the modules request,
/// the semantic types of the design and its call sites. Each analysis takes
/// it as `&mut`, starting from [`Packages::design`].
#[derive(Clone, Debug, Default)]
pub struct Design {
    pub(super) foreign: classes::foreign::Registry,
    /// Source-call identities shared with modules importing these package bodies.
    pub(super) call_sites: usize,
    pub(super) types: semantic_types::TyTable,
    /// What the analyses keep of the bodies of imported subroutines (see
    /// `Session::body_facts`).
    pub(super) body_facts: procedural::timed_tasks::BodyFactsCache,
    /// The subroutines published so far (see `Session::published`).
    pub(super) published: super::PublishedSubroutines,
    /// The declarations of the interfaces virtual interface types name,
    /// with the specializations of parameterized ones the analyses have
    /// named so far (25.9).
    pub(super) virtual_interfaces: Option<Arc<virtual_interfaces::VirtualInterfaces>>,
    /// The subroutines that call the tasks and functions of those
    /// specializations through virtual interfaces.
    pub(super) virtual_interface_calls: virtual_interface_calls::Specializations,
}

/// A completed discovery with private type IDs. Only the design can
/// publish its IR, after interning those types in discovery order.
#[doc(hidden)]
pub struct IndependentModule {
    ir: crate::ir::Ir,
    types: semantic_types::TyTable,
}

impl Packages {
    /// No shared packages, unit declarations or interface definitions.
    #[doc(hidden)]
    pub fn independent_modules(&self) -> bool {
        self.packages.is_empty()
            && self.units.is_empty()
            && self.interface_names.is_empty()
            && self.interface_sources.is_empty()
    }
}

impl Design {
    /// A preceding module may have introduced a nominal declaration or
    /// a class specialization. Those designs need the full shared session.
    #[doc(hidden)]
    pub fn can_fork(&self) -> bool {
        self.foreign.revision() == 0
            && self
                .virtual_interfaces
                .as_ref()
                .is_none_or(|v| v.interfaces.is_empty())
            && self.virtual_interface_calls.is_empty()
            && self.types.structural()
    }

    /// Analyze a sibling against the interned prefix. Keep only successful,
    /// self-contained results. In particular, allocating an effectful call
    /// site needs the count after all earlier siblings have been analyzed.
    #[doc(hidden)]
    pub fn independent(
        &self,
        run: impl FnOnce(&mut Design) -> Option<crate::ir::Ir>,
    ) -> Option<IndependentModule> {
        let mut branch = Self {
            types: self.types.fork_structural(),
            call_sites: self.call_sites,
            ..Self::default()
        };
        let ir = run(&mut branch)?;
        if branch.call_sites != self.call_sites || !branch.can_fork() || !ir.structural() {
            return None;
        }
        Some(IndependentModule {
            ir,
            types: branch.types,
        })
    }

    /// A prior sibling that needed shared state can invalidate the rest
    /// of a batch. Recheck before publishing any of the private IDs.
    #[doc(hidden)]
    pub fn accept_independent(&mut self, mut module: IndependentModule) -> Option<crate::ir::Ir> {
        if !self.can_fork() {
            return None;
        }
        self.types.incorporate(module.types, &mut module.ir);
        Some(module.ir)
    }
}

impl Design {
    /// The declarations of the interfaces virtual interface types name, and
    /// of the specializations the analyses of the design named, whose
    /// instances the frontend numbers.
    pub fn virtual_interfaces(&self) -> Option<&Arc<virtual_interfaces::VirtualInterfaces>> {
        self.virtual_interfaces.as_ref()
    }

    /// The interfaces and specializations, by key, whose tasks and functions
    /// called through virtual interfaces use hierarchical names they do not
    /// declare, with the components of those names, which each instance
    /// finds from its parent (IEEE 1800-2023 23.8) once the hierarchy is
    /// elaborated (see [`Self::resolve_virtual_interface_outward`]).
    pub fn virtual_interface_outward(&self) -> Vec<(String, Vec<Vec<String>>)> {
        let mut outward = self
            .virtual_interfaces
            .iter()
            .flat_map(|declarations| &declarations.interfaces)
            .filter(|(_, declaration)| !declaration.outward.is_empty())
            .map(|(key, declaration)| (key.clone(), declaration.outward.clone()))
            .collect::<Vec<_>>();
        outward.sort();
        outward
    }

    /// Build the tasks and functions of interface or specialization `key`
    /// called through virtual interfaces, whose hierarchical names denote,
    /// in every instance, an object of `objects`: by the components of the
    /// name, its type and whether it is a net. The analyses of the design
    /// that call them are made after this.
    pub fn resolve_virtual_interface_outward(
        &mut self,
        packages: &Packages,
        key: &str,
        objects: &[(Vec<String>, Type, bool)],
    ) -> Result<(), AnalyzerError> {
        virtual_interface_calls::resolve_outward(packages, self, key, objects)
    }

    /// Take back the types that an analysis of the design moved into its
    /// [`Source`](super::Source) and published the IR with.
    pub(crate) fn restore_publication(&mut self, publication: super::Publication) {
        self.types = publication.0;
        self.published = publication.1;
    }

    /// Distributing over one instance dimension consumes one array
    /// dimension, even for an array of one instance (23.3.3.5).
    pub fn record_port_array_element(
        &self,
        array: crate::ir::RecordArrayPortType,
    ) -> Option<crate::ir::RecordArrayPortType> {
        let element = self.types.unpacked_element(array.0, 1)?;
        self.types.unpacked_element(element, 1)?;
        Some(crate::ir::RecordArrayPortType(element))
    }

    /// As for [`crate::ir::Type::fixed_record_array`], the declaration and
    /// lengths matter, while the bounds and index directions may differ.
    pub fn record_port_array_shape(
        &self,
        array: crate::ir::RecordArrayPortType,
    ) -> Option<(&str, Vec<u128>)> {
        let declaration = self.types.unpacked_struct(array.0)?;
        let lengths = self
            .types
            .array_dimensions(array.0)
            .map(|kind| {
                let semantic_types::ArrayKind::Fixed(range) = kind else {
                    return None;
                };
                range.left.abs_diff(range.right).checked_add(1)
            })
            .collect::<Option<Vec<_>>>()?;
        Some((declaration.identity(), lengths))
    }

    /// Element type of a fixed-size union array distributed across module instances.
    pub fn union_port_array_element(
        &self,
        array: crate::ir::UnionPortType,
    ) -> Option<crate::ir::UnionPortType> {
        match self.types.data(array.0) {
            semantic_types::TyData::Array {
                kind: semantic_types::ArrayKind::Fixed(_),
                element,
            } => Some(crate::ir::UnionPortType(*element)),
            _ => None,
        }
    }

    /// Whether the actual and formal of an untagged union port have equivalent
    /// types, including their member declarations and any array dimensions.
    pub fn equivalent_union_ports(
        &self,
        actual: crate::ir::UnionPortType,
        formal: crate::ir::UnionPortType,
    ) -> bool {
        self.types.equivalent(actual.0, formal.0)
    }

    /// Check whether `actual` and `formal` have equivalent types for binding a
    /// `ref` port (IEEE 1800-2023 6.22.2, 23.3.3.2), and identical queue bounds.
    pub fn check_ref_port_type_equivalent(
        &self,
        actual: &crate::ir::Type,
        formal: &crate::ir::Type,
    ) -> Result<(), RefPortTypeError> {
        let equivalent = match (actual.semantic_type(), formal.semantic_type()) {
            (Some(actual_id), Some(formal_id)) => self.types.equivalent(actual_id, formal_id),
            (None, None) => {
                actual.kind() == formal.kind()
                    && actual.is_signed() == formal.is_signed()
                    && actual.class() == formal.class()
                    && actual.is_chandle() == formal.is_chandle()
                    && actual.tagged_identity() == formal.tagged_identity()
                    && actual.resolved_width() == formal.resolved_width()
                    && actual.packed_bounds() == formal.packed_bounds()
                    && actual.unpacked_ranges().len() == formal.unpacked_ranges().len()
                    && actual
                        .unpacked_ranges()
                        .iter()
                        .zip(formal.unpacked_ranges())
                        .all(|(a, b)| {
                            unpacked_range_len(a).is_some()
                                && unpacked_range_len(a) == unpacked_range_len(b)
                        })
            }
            (Some(_), None) | (None, Some(_)) => false,
        };
        if !equivalent {
            return Err(RefPortTypeError::NotEquivalent);
        }
        let queue_bounds_ok = match (actual.semantic_type(), formal.semantic_type()) {
            (Some(actual_id), Some(formal_id)) => {
                self.types.queue_bounds_match(actual_id, formal_id)
            }
            _ => true,
        } && match (
            actual
                .container()
                .and_then(|c| c.container().map(|ct| &**ct)),
            formal
                .container()
                .and_then(|c| c.container().map(|ct| &**ct)),
        ) {
            (Some(actual_container), Some(formal_container)) => {
                container_queue_bounds_match(actual_container, formal_container)
            }
            _ => true,
        };
        if !queue_bounds_ok {
            return Err(RefPortTypeError::QueueBoundsDiffer);
        }
        Ok(())
    }

    /// Whether distributing `actual` across an instance array of `count`
    /// elements yields an element type equivalent to `formal`
    /// (IEEE 1800-2023 7.4.1, 23.3.2.3, 23.3.3.5).
    pub fn check_implicit_array_port_type_equivalent(
        &self,
        actual: &crate::ir::Type,
        formal: &crate::ir::Type,
        count: usize,
    ) -> bool {
        match (actual.semantic_type(), formal.semantic_type()) {
            (Some(actual_id), Some(formal_id)) => self
                .types
                .distributed_element_equivalent(actual_id, formal_id, count),
            (None, None) => {
                let same_kind = actual.kind() == formal.kind()
                    && actual.class() == formal.class()
                    && actual.is_chandle() == formal.is_chandle()
                    && actual.tagged_identity() == formal.tagged_identity();
                if !same_kind {
                    return false;
                }
                let actual_dims = actual.unpacked_ranges();
                let formal_dims = formal.unpacked_ranges();
                if actual_dims.len() == formal_dims.len() + 1 {
                    return unpacked_range_len(&actual_dims[0]) == Some(count as u128)
                        && actual_dims[1..].iter().zip(formal_dims).all(|(a, b)| {
                            unpacked_range_len(a).is_some()
                                && unpacked_range_len(a) == unpacked_range_len(b)
                        })
                        && actual.is_signed() == formal.is_signed()
                        && actual.signed_element_depth() == formal.signed_element_depth()
                        && actual.packed_bounds() == formal.packed_bounds()
                        && match (actual.resolved_width(), formal.resolved_width()) {
                            (Some(a), Some(f)) => f.checked_mul(count) == Some(a),
                            (None, None) => true,
                            _ => false,
                        };
                }
                if actual_dims.is_empty() && formal_dims.is_empty() {
                    let widths_match = actual.resolved_width().is_some()
                        && formal.resolved_width().and_then(|w| w.checked_mul(count))
                            == actual.resolved_width();
                    if !widths_match {
                        return false;
                    }
                    let mut peeled = 0usize;
                    let mut product = 1u128;
                    if let Some(bounds) = actual.packed_bounds() {
                        for &(left, right) in bounds {
                            let Some(next) = product.checked_mul(left.abs_diff(right) + 1) else {
                                break;
                            };
                            product = next;
                            peeled += 1;
                            if product >= count as u128 {
                                break;
                            }
                        }
                    }
                    let peels_dims = (product == count as u128 && peeled > 0).then_some(peeled);
                    let element_signed =
                        peels_dims.is_some() && actual.signed_element_depth() == peels_dims;
                    return element_signed == formal.is_signed();
                }
                false
            }
            (Some(_), None) | (None, Some(_)) => false,
        }
    }
}

fn container_queue_bounds_match(actual: &ContainerType, formal: &ContainerType) -> bool {
    if let (
        crate::system_functions::ContainerKind::Queue {
            capacity: actual_cap,
        },
        crate::system_functions::ContainerKind::Queue {
            capacity: formal_cap,
        },
    ) = (actual.layout.kind, formal.layout.kind)
        && actual_cap != formal_cap
    {
        return false;
    }
    if let (Some(actual_key), Some(formal_key)) = (&actual.key, &formal.key)
        && let (Some(actual_kc), Some(formal_kc)) = (actual_key.container(), formal_key.container())
        && !container_queue_bounds_match(actual_kc, formal_kc)
    {
        return false;
    }
    match (actual.element.container(), formal.element.container()) {
        (Some(actual_ec), Some(formal_ec)) => container_queue_bounds_match(actual_ec, formal_ec),
        _ => true,
    }
}

fn unpacked_range_len(range: &crate::ir::UnpackedRange) -> Option<u128> {
    let (left, right) = match range.resolved_bounds() {
        Some(bounds) => bounds,
        None => {
            let empty = HashMap::default();
            (
                crate::typecheck::eval_const_expr(range.left(), &empty)?,
                crate::typecheck::eval_const_expr(range.right(), &empty)?,
            )
        }
    };
    Some(left.abs_diff(right) + 1)
}

/// Why connecting an actual variable to a `ref` port fails the compatibility
/// check in [`Design::check_ref_port_type_equivalent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefPortTypeError {
    /// The actual and formal types are not equivalent per IEEE 1800-2023 6.22.2.
    NotEquivalent,
    /// Equivalent queue types differ in declared bound, which Celox cannot alias.
    QueueBoundsDiffer,
}

/// The compilation-unit scope of a source file.
#[derive(Debug)]
pub(super) struct Unit {
    pub visibility: UnitVisibility,
    /// The scope analyzed as a package. A module needs it only when it uses
    /// an item of the unit, so an item no module uses that cannot be
    /// analyzed is reported only then.
    pub scope: Result<Package, AnalyzerError>,
    /// Private names for references that leave the unit with the body
    /// of one of its interfaces (IEEE 1800-2023 3.12.1, 25.3).
    interface_names: HashMap<String, String>,
}

impl Unit {
    fn interface_names(package: &Package, path: &Path) -> HashMap<String, String> {
        let symbols = &package.symbols;
        symbols
            .subroutines
            .iter()
            .filter(|sub| !sub.class_member)
            .map(|sub| sub.name.as_str())
            .chain(symbols.locals.iter().map(|local| local.name.as_str()))
            .chain(
                symbols
                    .state_signals
                    .iter()
                    .map(|signal| signal.name.as_str()),
            )
            .chain(symbols.dpi_imports.iter().map(|import| import.name()))
            .filter_map(|name| {
                let item = name.strip_prefix("$unit::")?;
                Some((name.to_owned(), unit_item_identity(path, item)))
            })
            .collect()
    }

    /// Both a simple name that resolved to a unit item and the qualified
    /// name of that item must keep the same meaning at the instance.
    pub(super) fn bind_interface(&self, aliases: &mut HashMap<String, String>) {
        if self.interface_names.is_empty() {
            return;
        }
        for target in aliases.values_mut() {
            if let Some(bound) = self.interface_names.get(target) {
                target.clone_from(bound);
            }
        }
        aliases.extend(self.interface_names.clone());
    }

    /// Index only the unit's own items by these names. A scope importing
    /// a method through a port or virtual interface takes its callees
    /// from the design, as it does for calls into packages. Changing a
    /// signal's name preserves the identity of its state module.
    fn index_interface_items(&self, package: &Package, design: &mut DesignSubroutines) {
        let names = &self.interface_names;
        if names.is_empty() {
            return;
        }
        let rename = scope::Renamer { names };
        for sub in &package.symbols.subroutines {
            if let Some(name) = names.get(&sub.name) {
                design
                    .subroutines
                    .insert(name.clone(), Arc::new(rename.subroutine((**sub).clone())));
            }
        }
        for local in &package.symbols.locals {
            if let Some(name) = names.get(&local.name) {
                let mut local = (**local).clone();
                local.name.clone_from(name);
                design.locals.insert(name.clone(), Arc::new(local));
            }
        }
        for signal in &package.symbols.state_signals {
            if let Some(name) = names.get(&signal.name) {
                let mut signal = signal.clone();
                signal.name.clone_from(name);
                design.state_signals.insert(name.clone(), signal);
            }
        }
        for import in &package.symbols.dpi_imports {
            if let Some(name) = names.get(import.name()) {
                design
                    .dpi_imports
                    .insert(name.clone(), import.renamed(name.clone()));
            }
        }
    }
}

impl UnitVisibility {
    /// Whether a native scope position `offset` sees the item `name`
    /// of the unit: one declared before it, or a subroutine (IEEE 1800-2023
    /// 3.12.1).
    pub fn declares_before(&self, name: &str, offset: usize) -> bool {
        self.subroutines.contains(name)
            || self
                .declared_at
                .get(name)
                .is_some_and(|declared| *declared < offset)
    }
}

/// The name of the compilation-unit scope.
pub(super) const UNIT: &str = "$unit";

/// The identity of item `name` of the compilation unit of source `path`:
/// each source file's unit is a scope of its own (IEEE 1800-2023 3.12.1).
pub(super) fn unit_item_identity(path: &std::path::Path, name: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = fxhash::FxHasher::default();
    path.hash(&mut hasher);
    format!("{UNIT}::{name}@{:016x}", hasher.finish())
}

/// The foreign-template owner key for the compilation unit of source `path`.
pub(super) fn unit_owner(path: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = fxhash::FxHasher::default();
    path.hash(&mut hasher);
    format!("{UNIT}@{:016x}", hasher.finish())
}

/// What a module of a compilation unit sees of it (IEEE 1800-2023 3.12.1).
#[derive(Debug, Default)]
pub(super) struct UnitVisibility {
    /// The native token position of the item that declares each name.
    pub declared_at: HashMap<String, usize>,
    /// The subroutines of the unit, which are visible anywhere in it.
    subroutines: HashSet<String>,
    /// The package imports of the unit: their native token positions, packages, and
    /// imported items, with no item for a wildcard import.
    pub imports: Vec<(usize, String, Option<String>)>,
}

#[derive(Clone, Debug)]
pub(super) struct Package {
    name: String,
    /// The names the package declares.
    own: HashSet<String>,
    /// The imported names the package exports, and the qualified names of
    /// the declarations they denote (IEEE 1800-2023 26.6).
    exports: HashMap<String, String>,
    /// The packages it imports or refers to.
    dependencies: Vec<String>,
    /// Its symbols and those of its dependencies, by qualified name.
    pub symbols: ScopeSymbols,
    /// The package as a module, when it has variables: the module the
    /// package's one instance holds them in.
    pub(super) state_module: Option<crate::ir::Module>,
    /// The module of the package's state that the analysis of the packages
    /// made, which is published once the full specializations are made:
    /// linked with what the scopes that asked for specializations hand over
    /// (see [`Module::link_package`]), or as it is.
    pub(super) pending_state: Option<Arc<PendingState>>,
}

/// See [`Package::pending_state`].
#[derive(Clone, Debug)]
pub(super) struct PendingState {
    /// The module of its state, if it has variables.
    module: Option<Module>,
    /// Of a package without variables whose class templates other scopes
    /// specialize, the module of its scope, which the state the
    /// specializations give it is linked from (see `link_specializations`).
    scope: Option<Module>,
    /// The same laid-out classes that the package exports. Linking only
    /// reads them, including when later requests extend the list.
    classes: Vec<Arc<classes::Class>>,
    /// The inline randomizations the analysis lowered, its own and those
    /// other scopes asked for (see `randomization::inline_subroutines`).
    pub(super) inline_randomizations: Vec<classes::constraints::InlineRequest>,
    /// Whether the analysis was the second one of a package that names
    /// its own items with their qualified names where a local hides them
    /// (see `analyze_package`).
    second: bool,
}

impl Package {
    /// The package with its pending state published as it is.
    fn published(mut self, session: &mut Session) -> Result<Self, AnalyzerError> {
        if let Some(pending) = self.pending_state.take()
            && let Some(module) = Arc::unwrap_or_clone(pending).module
        {
            self.state_module = Some(publish_state(module, session)?);
        }
        Ok(self)
    }
}

/// The state of package `name`, whose syntax is `tree`, as the analysis of
/// the package left it, `own`, with what the specializations of its class
/// templates add, `specialized` (see `Module::of_specializations`): their
/// statics, static initializers and methods, linked with what the package
/// imports, `imported`, and the specializations made (see
/// [`Module::link_package`]).
pub(super) fn link_specializations(
    name: &str,
    tree: &SyntaxTree,
    timescales: Arc<timescales::Timescales>,
    own: &PendingState,
    specialized: &PendingState,
    imported: &ScopeSymbols,
    session: &mut Session,
) -> Result<Result<Option<crate::ir::Module>, link::Unlinkable>, AnalyzerError> {
    // A package without variables has a state only with the statics of its
    // specializations, which its scope's code then names.
    let mut module = match (&own.module, &specialized.module) {
        (Some(own), Some(specialized)) => {
            let mut module = own.clone();
            module.merge_specializations(specialized);
            module
        }
        (Some(module), None) => module.clone(),
        (None, Some(specialized)) => match &own.scope {
            Some(scope) => {
                let mut module = scope.clone();
                module.merge_specializations(specialized);
                module
            }
            None => specialized.clone(),
        },
        (None, None) => return Ok(Ok(None)),
    };
    let context = package_context(tree);
    let timed = AnalysisContext {
        timescale: timescales::for_tree(timescales, &context)?,
        ..context.clone()
    };
    let tree = &timed.in_package(name);
    let view = Module::with_specializations(tree, session, imported)?;
    let view = Module::with_interface_specializations(session, Arc::new(view));
    let mut classes = own.classes.clone();
    for class in &specialized.classes {
        if !classes.iter().any(|known| known.name == class.name) {
            classes.push(class.clone());
        }
    }
    let mut inline_randomizations = own.inline_randomizations.clone();
    inline_randomizations.extend(specialized.inline_randomizations.iter().cloned());
    if let Err(unlinkable) =
        module.link_package(tree, session, &classes, &inline_randomizations, &view)
    {
        return Ok(Err(unlinkable));
    }
    Ok(Ok(Some(publish_state(module, session)?)))
}

/// `made`, the state of specializations made from facts, with what the full
/// analysis of the package for the specializations `leaving` adds,
/// `analyzed` (see `classes::foreign::specialize_from_facts`): the methods,
/// statics and initializers of those alone.
pub(super) fn with_full_analysis(
    made: Option<&PendingState>,
    analyzed: &PendingState,
    leaving: &HashSet<String>,
) -> PendingState {
    let statics: HashSet<String> = analyzed
        .classes
        .iter()
        .filter(|class| leaving.contains(&class.name))
        .flat_map(|class| class.statics.iter())
        .filter(|property| leaving.contains(&property.owner))
        .map(|property| property.variable.clone())
        .collect();
    let part = analyzed
        .module
        .as_ref()
        .or(analyzed.scope.as_ref())
        .map(|module| {
            let mut module = module.clone();
            module.keep_only_classes(leaving, &statics);
            module
        });
    let mut combined = made.cloned().unwrap_or(PendingState {
        module: None,
        scope: None,
        classes: Vec::new(),
        inline_randomizations: Vec::new(),
        second: false,
    });
    combined.module = match (combined.module.take(), part) {
        (Some(mut module), Some(part)) => {
            module.merge_specializations(&part);
            Some(module)
        }
        (module, part) => module.or(part),
    };
    for class in analyzed
        .classes
        .iter()
        .filter(|class| leaving.contains(&class.name))
    {
        if !combined
            .classes
            .iter()
            .any(|known| known.name == class.name)
        {
            combined.classes.push(class.clone());
        }
    }
    combined
}

/// The IR of the module of a package's state, with only the subroutines
/// its processes and initializers reach (see [`Module::keep_reached_state`]).
fn publish_state(
    mut module: Module,
    session: &mut Session,
) -> Result<crate::ir::Module, AnalyzerError> {
    let pruned = module.keep_reached_state();
    let (ir, publication) = crate::analyze::analyze_source_keeping(Source {
        modules: vec![module],
        diagnostics: Vec::new(),
        types: std::mem::take(&mut session.types),
        published: std::mem::take(&mut session.published),
    });
    session.types = publication.0;
    session.published = publication.1;
    Ok(ir?
        .into_modules()
        .into_iter()
        .next()
        .expect("the source has the module")
        .with_pruned(pruned.subroutines, pruned.locals))
}

impl Package {
    /// Whether the package declares `name`.
    pub fn declares(&self, name: &str) -> bool {
        self.own.contains(name)
    }

    /// The qualified name of the declaration an import of `name` from the
    /// package denotes: one the package declares or exports.
    pub fn provides(&self, name: &str) -> Option<String> {
        if self.declares(name) {
            Some(format!("{}::{name}", self.name))
        } else {
            self.exports.get(name).cloned()
        }
    }
}

impl Packages {
    /// The authored name of module `name`, which differs for a
    /// specialization of a module with generic interface ports.
    pub fn authored_module_name<'a>(&'a self, name: &'a str) -> &'a str {
        self.interface_plan
            .modules
            .get(name)
            .map_or(name, |plan| plan.original.as_str())
    }

    /// Authored cell name for a path-specific configuration specialization.
    pub fn configured_module_name(&self, name: &str) -> Option<&str> {
        self.interface_plan
            .configured_children
            .contains_key(name)
            .then(|| self.interface_plan.modules.get(name))
            .flatten()
            .map(|plan| plan.original.as_str())
    }

    /// The virtual interfaces the packages were analyzed with.
    pub fn virtual_interfaces(&self) -> Option<&Arc<virtual_interfaces::VirtualInterfaces>> {
        self.virtual_interfaces.as_ref()
    }

    /// Global simulation precision, as a power of ten seconds (IEEE 1800-2023 3.14.3).
    pub fn global_time_precision(&self) -> i32 {
        self.timescales.global_precision()
    }

    /// Resolved local time unit and precision of a module or package.
    pub fn scope_time_scale(&self, name: &str) -> Option<(i32, i32)> {
        self.timescales
            .scope_scale(self.configured_module_name(name).unwrap_or(name))
    }

    /// Use interface bindings supplied by the hierarchy's selected roots.
    pub fn set_interface_plan(&mut self, plan: interfaces::NativeInterfacePlan) {
        if !plan.configured_children.is_empty() {
            Arc::make_mut(&mut self.timescales).bind_configuration(&plan);
        }
        self.interface_plan = Arc::new(plan);
    }

    pub(crate) fn with_warnings(mut self, warnings: Vec<super::warnings::AnalyzerWarning>) -> Self {
        super::warnings::append(&mut self.warnings, warnings);
        self
    }

    /// What analyzing the packages warned about, such as constant functions
    /// that call `$exit`.
    pub fn warnings(&self) -> &[super::warnings::AnalyzerWarning] {
        &self.warnings
    }

    /// The first error that analyzing a compilation unit found. A unit is
    /// otherwise analyzed only when a module uses one of its items, and a
    /// design of compilation-unit items alone is checked through this.
    pub fn compilation_unit_error(&self) -> Option<&AnalyzerError> {
        let mut paths = self.units.keys().collect::<Vec<_>>();
        paths.sort();
        paths
            .into_iter()
            .find_map(|path| self.units[path].scope.as_ref().err())
            .or_else(|| self.unreferenced_interfaces.first().map(|(_, error)| error))
    }

    /// The first error analyzing a compilation unit found that makes the
    /// design illegal, not a construct Celox does not support: an illegal
    /// declaration is an error even where no module uses it (IEEE 1800-2023
    /// 3.12.1), while an unsupported one waits for a use, as
    /// [`Self::compilation_unit_error`] says.
    pub fn compilation_unit_illegality(&self) -> Option<&AnalyzerError> {
        let mut paths = self.units.keys().collect::<Vec<_>>();
        paths.sort();
        paths
            .into_iter()
            .find_map(|path| {
                self.units[path]
                    .scope
                    .as_ref()
                    .err()
                    .filter(|error| !error.is_unsupported())
            })
            .or_else(|| {
                self.unreferenced_interfaces
                    .iter()
                    .map(|(_, error)| error)
                    .find(|error| !error.is_unsupported())
            })
    }

    /// Collect the subroutines and locals of every package, with the
    /// package variables and DPI imports their bodies may name, which a
    /// scope copies when its calls reach them without its importing their
    /// package: a specialization of a package's class template for a class
    /// of another package, which every scope may receive, as UVM's
    /// `uvm_object_registry#(T)` for a user's `T`, calls `T::new`.
    pub(crate) fn build_design_subroutines(&mut self) {
        let mut design = DesignSubroutines::default();
        for package in self.packages.values() {
            for subroutine in &package.symbols.subroutines {
                design
                    .subroutines
                    .entry(subroutine.name.clone())
                    .or_insert_with(|| subroutine.clone());
            }
            for class in &package.symbols.classes {
                design
                    .classes
                    .entry(class.name.clone())
                    .or_insert_with(|| class.clone());
            }
            for local in &package.symbols.locals {
                design
                    .locals
                    .entry(local.name.clone())
                    .or_insert_with(|| local.clone());
            }
            for signal in &package.symbols.state_signals {
                design
                    .state_signals
                    .entry(signal.name.clone())
                    .or_insert_with(|| signal.clone());
            }
            for import in &package.symbols.dpi_imports {
                design
                    .dpi_imports
                    .entry(import.name().to_owned())
                    .or_insert_with(|| import.clone());
            }
        }
        // An interface can call subroutines in its compilation unit even
        // if its host imports no names from that unit (3.12.1, 25.3).
        // Covergroup methods already carry their unit identity (19.3).
        for unit in self.units.values() {
            let Ok(package) = &unit.scope else {
                continue;
            };
            unit.index_interface_items(package, &mut design);
            for subroutine in &package.symbols.subroutines {
                if !covergroups::is_class(&subroutine.name) {
                    continue;
                }
                for local in subroutine_local_names(subroutine) {
                    if let Some(local) = package
                        .symbols
                        .locals
                        .iter()
                        .find(|known| known.name == local)
                    {
                        design
                            .locals
                            .entry(local.name.clone())
                            .or_insert_with(|| local.clone());
                    }
                }
                design
                    .subroutines
                    .entry(subroutine.name.clone())
                    .or_insert_with(|| subroutine.clone());
            }
        }
        self.design_subroutines = SharedDesignSubroutines(Some(Arc::new(design)));
    }

    /// Build the subroutines through which classes and modules call the
    /// tasks and functions of the interfaces virtual interfaces name, with
    /// the analyzed packages (IEEE 1800-2023 25.9); every scope analyzed
    /// with the packages imports them.
    pub(crate) fn build_virtual_interface_calls(&mut self) -> Result<(), AnalyzerError> {
        if let Some(declarations) = self.virtual_interfaces.clone() {
            let mut declarations = (*declarations).clone();
            // The imported bodies and static variables retain type IDs.
            // Allocate them in one table and keep it for module analysis.
            let mut design = self.design();
            self.virtual_interface_calls = Arc::new(virtual_interface_calls::build(
                self,
                &mut declarations,
                &mut design,
            )?);
            self.design = design;
            // The modules analyzed with the packages see which interfaces'
            // subroutines wait for the hierarchy.
            let declarations = Some(Arc::new(declarations));
            self.design.virtual_interfaces = declarations.clone();
            self.virtual_interfaces = declarations;
        }
        Ok(())
    }

    /// Analyze each interface of `trees` that no source instantiates or
    /// names, with the defaults of its parameters, for what is wrong with
    /// it: no hierarchy elaborates one (IEEE 1800-2023 3.12.1), though its
    /// body is compiled, and data are declared before they are used (6.6),
    /// so a value its body reads that is not declared is reported (see
    /// [`AnalysisContext::declared_values`]). One with a parameter without
    /// a default, which only an instance can give, is left alone.
    pub(crate) fn check_unreferenced_interfaces(
        &mut self,
        trees: &[(&SyntaxTree, &Path)],
    ) -> Result<(), AnalyzerError> {
        let referenced = trees
            .iter()
            .flat_map(|(tree, _)| {
                let mut references = interfaces::body_component_references(tree);
                for unit in tree.declarations().all_units() {
                    references.extend(
                        unit.interface_references(tree.declarations())
                            .map(|name| name.spelling.clone()),
                    );
                }
                references
            })
            .map(|name| normalize_identifier(&name))
            .collect::<HashSet<_>>();
        let mut found = Vec::new();
        for (tree, path) in trees {
            for handle in tree.root_scopes()? {
                let scoped = tree.scoped(handle)?;
                let unit = scoped.root_unit()?;
                let defaulted = |parameter: &celox_sv_syntax::Parameter| match &parameter.kind {
                    celox_sv_syntax::ParameterKind::Type { default } => default.is_some(),
                    celox_sv_syntax::ParameterKind::Value { default, .. } => default.is_some(),
                };
                if unit.kind != celox_sv_syntax::UnitKind::Interface
                    || unit.port_style != celox_sv_syntax::PortStyle::Ansi
                    || !unit
                        .parameters
                        .iter()
                        .flatten()
                        .chain(&unit.body_parameters)
                        .all(defaulted)
                {
                    continue;
                }
                let name = normalize_identifier(&scoped.root_name()?);
                if referenced.contains(&name) {
                    continue;
                }
                let overrides = HashMap::default();
                let context = AnalysisContext {
                    declared_values: true,
                    interface_port_view: true,
                    ..AnalysisContext::unspecialized(&scoped)
                };
                let session = &mut Session::with_packages(self, &mut self.design());
                if let Err(error) = interface_ast::analyze(
                    &context.child(&scoped, &overrides),
                    session,
                    path,
                    self,
                    interface_binding::Bindings {
                        values: &overrides,
                        types: &[],
                        export_symbols: true,
                        plan: self.interface_plan.modules.get(&name),
                    },
                    &ModuleInterfaces::default(),
                    false,
                    &[],
                ) {
                    // The hierarchical names of the tasks and functions of
                    // an interface that virtual interface types name are
                    // resolved from each instance's parent (23.8), of which
                    // there is none.
                    let named = self
                        .virtual_interfaces
                        .as_ref()
                        .is_some_and(|declarations| declarations.interfaces.contains_key(&name));
                    if !(named && interface_ast::hierarchical_reference(&error)) {
                        found.push((name, error));
                    }
                }
            }
        }
        self.unreferenced_interfaces = found;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.packages.keys().map(String::as_str)
    }

    /// The packages that declare variables, as modules named after them.
    /// The design holds one instance of each, outside the instance
    /// hierarchy; a signal with a [`package
    /// variable`](crate::ir::Signal::package_variable) denotes a signal of
    /// one of them.
    /// The packages whose state could not be linked with what the scopes
    /// hand over, which were analyzed again, with why.
    pub fn analyzed_again(&self) -> &[(String, &'static str)] {
        &self.analyzed_again
    }

    pub fn state_modules(&self) -> impl Iterator<Item = &crate::ir::Module> {
        self.packages
            .values()
            .map(|package| &**package)
            .chain(
                self.units
                    .values()
                    .filter_map(|unit| unit.scope.as_ref().ok()),
            )
            .filter_map(|package| package.state_module.as_ref())
            .chain(&self.assertion_control)
    }

    /// Whether a source of the design calls an assertion control task, so
    /// that its assertions check the assertion control state.
    pub(crate) fn controls_assertions(&self) -> bool {
        self.assertion_control.is_some()
    }

    /// Package state after specialization requests made by importing scopes.
    /// The state of the design that analyzing the packages left, which the
    /// analyses of its modules continue.
    pub fn design(&self) -> Design {
        self.design.clone()
    }

    /// Finish specialization after every instance has an IR body. Port
    /// binding still needs the design's type IDs and package lowering
    /// needs the final state modules, names and time scales. Neither needs
    /// the template scopes or the caches for analyzing another module.
    #[doc(hidden)]
    pub fn finish_analysis(&self, design: &mut Design) -> Self {
        design.foreign = std::mem::take(&mut design.foreign).into_states();
        design.published = Default::default();
        design.body_facts = Default::default();
        let packages = self
            .packages
            .iter()
            .map(|(name, package)| {
                let state = Package {
                    name: package.name.clone(),
                    own: Default::default(),
                    exports: Default::default(),
                    dependencies: Vec::new(),
                    symbols: Default::default(),
                    state_module: package.state_module.clone(),
                    pending_state: None,
                };
                (name.clone(), Arc::new(state))
            })
            .collect();
        Self {
            packages,
            timescales: self.timescales.clone(),
            interface_plan: self.interface_plan.clone(),
            units: self.units.clone(),
            assertion_control: self.assertion_control.clone(),
            ..Self::default()
        }
    }

    /// Whether the state of a package, the initializers of its variables,
    /// can construct a covergroup (see
    /// [`crate::ir::Module::constructs_covergroup`]): of the modules
    /// [`Self::specialized_state_modules`] gives.
    pub fn states_construct_covergroups(&self, design: &Design) -> bool {
        self.specialized_state_modules_unordered(design)
            .any(crate::ir::Module::constructs_covergroup)
    }

    /// The modules [`Self::specialized_state_modules`] gives, borrowed, in
    /// no particular order.
    pub fn specialized_state_modules_unordered<'a>(
        &'a self,
        design: &'a Design,
    ) -> impl Iterator<Item = &'a crate::ir::Module> {
        let specialized = design.foreign.states();
        self.state_modules()
            .filter(|module| !specialized.contains_key(module.name()))
            .chain(specialized.values().map(|module| &**module))
    }

    pub fn specialized_state_modules(&self, design: &Design) -> Vec<crate::ir::Module> {
        let specialized = design.foreign.states();
        let mut states = self
            .state_modules()
            .filter(|module| !specialized.contains_key(module.name()))
            .cloned()
            .collect::<Vec<_>>();
        states.extend(specialized.values().map(|module| (**module).clone()));
        states.sort_by(|left, right| {
            left.name().cmp(right.name()).then_with(|| {
                left.signals()
                    .first()
                    .map(|signal| signal.name())
                    .cmp(&right.signals().first().map(|signal| signal.name()))
            })
        });
        states
    }

    pub(super) fn get(&self, name: &str) -> Option<&Package> {
        self.packages.get(name).map(|package| &**package)
    }

    /// The compilation unit of the source file `path`, if it declares items.
    pub(super) fn unit(&self, path: &Path) -> Option<&Unit> {
        self.units.get(path).map(|unit| &**unit)
    }

    /// Add `name` and, before it, the packages it depends on, each once.
    /// Names that are not packages, such as classes, are left out.
    pub(super) fn closure(&self, name: &str, order: &mut Vec<String>) {
        if order.iter().any(|known| known == name) {
            return;
        }
        let Some(package) = self.packages.get(name) else {
            return;
        };
        for dependency in &package.dependencies {
            self.closure(dependency, order);
        }
        order.push(name.to_string());
    }

    /// Analyze the packages declared in the source files `trees`, each after
    /// the packages it depends on, and then their compilation units.
    pub(crate) fn analyze(trees: &[(&SyntaxTree, &Path)]) -> Result<Self, AnalyzerError> {
        Self::analyze_with_roots(trees, None)
    }

    pub(crate) fn analyze_with_roots(
        trees: &[(&SyntaxTree, &Path)],
        roots: Option<&[&str]>,
    ) -> Result<Self, AnalyzerError> {
        Self::analyze_with_options(trees, roots, crate::AnalysisOptions::default(), None)
    }

    pub(crate) fn analyze_with_options(
        trees: &[(&SyntaxTree, &Path)],
        roots: Option<&[&str]>,
        options: crate::AnalysisOptions,
        plan: Option<&interfaces::NativeInterfacePlan>,
    ) -> Result<Self, AnalyzerError> {
        let mut warnings = Vec::new();
        for (tree, _) in trees {
            super::warnings::append(&mut warnings, super::warnings::packages(tree));
        }
        match Self::analyze_with_roots_impl(trees, roots, None, options, false, plan) {
            Ok(packages) => Ok(packages.with_warnings(warnings)),
            Err(error) => Err(error.with_warnings(warnings)),
        }
    }

    /// The packages `needed` of `trees` and those they depend on, with the
    /// compilation units of the sources at `units`: what the declarations
    /// that name only those need, such as the interfaces whose prototypes
    /// are built before the types of virtual interfaces are known (see
    /// `interfaces::interface_prototypes_with_options`). The other packages
    /// and units, whose classes may use those types or import packages not
    /// analyzed, are not analyzed.
    ///
    /// With `declarations_only`, the packages' declarations are analyzed, but
    /// no executable body: no subroutine, class method or process.
    pub(crate) fn analyze_needed(
        trees: &[(&SyntaxTree, &Path)],
        needed: &HashSet<String>,
        units: &HashSet<std::path::PathBuf>,
        options: crate::AnalysisOptions,
        declarations_only: bool,
    ) -> Result<Self, AnalyzerError> {
        let mut warnings = Vec::new();
        for (tree, _) in trees {
            super::warnings::append(&mut warnings, super::warnings::packages(tree));
        }
        match Self::analyze_with_roots_impl(
            trees,
            None,
            Some((needed, units)),
            options,
            declarations_only,
            None,
        ) {
            Ok(packages) => Ok(packages.with_warnings(warnings)),
            Err(error) => Err(error.with_warnings(warnings)),
        }
    }

    fn analyze_with_roots_impl(
        trees: &[(&SyntaxTree, &Path)],
        roots: Option<&[&str]>,
        needed: Option<(&HashSet<String>, &HashSet<std::path::PathBuf>)>,
        options: crate::AnalysisOptions,
        declarations_only: bool,
        plan: Option<&interfaces::NativeInterfacePlan>,
    ) -> Result<Self, AnalyzerError> {
        let mut timescales = timescales::Timescales::collect_with_options(trees, options.clone())?;
        if let Some(roots) = roots {
            timescales.select_roots(roots);
        }
        let defaulted_timescales = timescales.defaulted_elements();
        if let Some(plan) = plan.filter(|plan| !plan.configured_children.is_empty()) {
            timescales.bind_configuration(plan);
        }
        let timescales = Arc::new(timescales);
        let session = &mut Session {
            virtual_interfaces: options.virtual_interfaces.clone(),
            declarations_only,
            ..Session::default()
        };
        if !options.lower_all_constant_functions {
            let mut names =
                const_functions::constant_call_names(trees.iter().map(|(tree, _)| *tree));
            if let Some(missed) = &options.constant_call_scan_miss {
                names.remove(&**missed);
            }
            session.foreign.set_constant_calls(
                names,
                options.constant_call_check.clone(),
                options.constant_call_scan_miss.is_some(),
            );
        }
        let mut packages =
            Self::analyze_packages(trees, timescales, needed.map(|(needed, _)| needed), session)?;
        // With the specializations the packages name (25.9).
        if let Some(declarations) = session.virtual_interfaces.clone() {
            packages.virtual_interface_signals =
                virtual_interfaces::member_signals(&declarations, &mut session.types).into();
        }
        packages.virtual_interfaces = session.virtual_interfaces.clone();
        if trees
            .iter()
            .any(|(tree, _)| assertion_control::called(tree.declarations()))
        {
            packages.assertion_control = Some(assertion_control::state());
        }
        packages.annotates_paths = trees.iter().any(|(tree, _)| {
            tree.declarations().expressions.iter().any(|expression| {
                matches!(&expression.kind, celox_sv_syntax::ExprKind::Name(name)
                    if name.spelling.as_str() == "$sdf_annotate")
            })
        });
        packages
            .warnings
            .extend(
                defaulted_timescales
                    .into_iter()
                    .map(|(element, unit, precision)| {
                        super::warnings::AnalyzerWarning::MixedTimescale {
                            element,
                            unit,
                            precision,
                        }
                    }),
            );
        let units: Vec<_> = trees
            .iter()
            .map(|(tree, path)| (tree.compilation_scope(), *path))
            .collect();
        let mut analyzed_units = Vec::new();
        for (file, (tree, path)) in units.iter().enumerate() {
            if tree.body_membership()?.is_empty()
                || needed.is_some_and(|(_, units)| !units.contains(*path))
            {
                continue;
            }
            let visibility = unit_visibility(tree)?;
            // The classes of each compilation unit are its own, though those
            // of two sources may share a name.
            session.classes.clear();
            session.class_specializations.clear();
            session.class_specialization_names.clear();
            session.class_declaration_scopes.clear();
            session.class_declarations_repeated.clear();
            let scope = analyze_package(UNIT, tree, &packages, session);
            // Modules find their unit by the path of their source.
            if trees.iter().filter(|(_, other)| other == path).count() > 1 {
                return Err(AnalyzerError::Unsupported(format!(
                    "compilation-unit declarations in a source whose path `{}` another source \
                     shares",
                    path.display()
                )));
            }
            let has_interface = tree
                .declarations()
                .all_units()
                .any(|unit| unit.kind == celox_sv_syntax::UnitKind::Interface);
            let interface_names = match &scope {
                Ok(package) if has_interface => Unit::interface_names(package, path),
                _ => HashMap::default(),
            };
            analyzed_units.push((
                file,
                path.to_path_buf(),
                Unit {
                    visibility,
                    scope,
                    interface_names,
                },
            ));
        }
        // A source always spells its own scope $unit. Only the storage
        // owner needs a design-wide identity (3.12.1). Preserve the public
        // $unit::name paths when just one file owns state or can lazily create
        // state while specializing compilation-unit class templates.
        let multiple = analyzed_units
            .iter()
            .filter(|(_, path, unit)| {
                unit.scope
                    .as_ref()
                    .is_ok_and(|scope| scope.state_module.is_some())
                    || session.foreign.owns(&unit_owner(path))
            })
            .nth(1)
            .is_some();
        for (file, path, mut unit) in analyzed_units {
            if multiple {
                let owner = format!("{UNIT}[{file}]");
                session
                    .foreign
                    .set_unit_state_owner(&unit_owner(&path), owner.clone());
                if let Ok(scope) = &mut unit.scope
                    && let Some(state) = &mut scope.state_module
                {
                    for signal in &mut scope.symbols.state_signals {
                        if let Some((package, _)) = &mut signal.package_variable
                            && package == UNIT
                        {
                            package.clone_from(&owner);
                        }
                    }
                    state.set_unit_owner(owner);
                }
            }
            packages.units.insert(path, Arc::new(unit));
        }
        // Modules analyzed with the packages start from what analyzing
        // them made.
        packages.design = Design {
            call_sites: session.next_call_site,
            foreign: std::mem::take(&mut session.foreign),
            types: std::mem::take(&mut session.types),
            body_facts: std::mem::take(&mut session.body_facts),
            published: std::mem::take(&mut session.published),
            virtual_interfaces: session.virtual_interfaces.clone(),
            virtual_interface_calls: session.virtual_interface_calls.clone(),
        };
        Ok(packages)
    }

    /// The packages of `trees`, only those `needed` and those they depend
    /// on if given.
    fn analyze_packages(
        trees: &[(&SyntaxTree, &Path)],
        timescales: Arc<timescales::Timescales>,
        needed: Option<&HashSet<String>>,
        session: &mut Session,
    ) -> Result<Self, AnalyzerError> {
        let mut declarations: Vec<(String, SyntaxTree)> = Vec::new();
        for (tree, _) in trees {
            for handle in tree.root_scopes()? {
                if handle
                    .unit(tree.declarations())
                    .is_none_or(|unit| unit.kind != celox_sv_syntax::UnitKind::Package)
                {
                    continue;
                }
                let scoped = tree.scoped(handle)?;
                let name = instances::normalize_identifier(&scoped.root_name()?);
                if declarations.iter().any(|(known, ..)| *known == name) {
                    return Err(AnalyzerError::DuplicatePackage { name });
                }
                declarations.push((name, scoped));
            }
        }
        if declarations.is_empty() {
            return Ok(Self {
                timescales,
                ..Self::default()
            });
        }
        let names: HashSet<&str> = declarations
            .iter()
            .map(|(name, ..)| name.as_str())
            .collect();
        let dependencies: Vec<Vec<String>> = declarations
            .iter()
            .map(|(name, tree)| {
                Ok(imports::ScopeImports::from_scope(tree)?
                    .packages
                    .into_iter()
                    .filter(|package| package != name && names.contains(package.as_str()))
                    .collect())
            })
            .collect::<Result<_, AnalyzerError>>()?;
        let mut order = Vec::new();
        let mut active = Vec::new();
        for index in 0..declarations.len() {
            visit(index, &declarations, &dependencies, &mut order, &mut active)?;
        }
        if let Some(needed) = needed {
            // Those needed, and what they depend on.
            let mut kept = HashSet::default();
            let mut pending = needed.iter().cloned().collect::<Vec<_>>();
            while let Some(name) = pending.pop() {
                if let Some(index) = declarations.iter().position(|(known, _)| *known == name)
                    && kept.insert(index)
                {
                    pending.extend(dependencies[index].iter().cloned());
                }
            }
            order.retain(|index| kept.contains(index));
        }
        // Package bodies can query selected hierarchy roots while they are
        // collected, before any module is analyzed.
        // Each package is analyzed once, after those it uses: the
        // declarations of the specializations it asks of the class templates
        // of others are made at once (see `classes::foreign::declare`). The
        // full analyses of those are made once all are analyzed, with the
        // symbols every package hands over, and the state of each package is
        // then linked with them. A package analyzed before any request keeps
        // its analysis.
        let mut kept: HashMap<usize, Arc<Package>> = HashMap::default();
        // The analysis of each package, which the last step links (see
        // `link_package`).
        let mut last: HashMap<usize, Arc<Package>> = HashMap::default();
        let mut analyzed = Self {
            timescales: timescales.clone(),
            ..Self::default()
        };
        let mut first_error = None;
        session.foreign_batch = true;
        for &index in &order {
            let (name, tree) = &declarations[index];
            if !analyzed.packages.is_empty() {
                analyzed.build_design_subroutines();
            }
            let before = session.foreign.has_requests();
            // A package whose analysis fails, as for a package it uses that
            // failed, is analyzed again in the last step, which reports the
            // error.
            let package = match analyze_package(name, tree, &analyzed, session) {
                Ok(package) => package,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            let package = Package {
                dependencies: dependencies[index].clone(),
                ..package
            };
            let keep = !before && !session.foreign.has_requests();
            // The state of a package whose class templates other scopes
            // specialize is linked with the specializations once they are
            // made (see `link_specializations`).
            if session.foreign.owns(name)
                && let Some(pending) = &package.pending_state
            {
                session.foreign.keep_own_state(name, pending.clone());
            }
            // A package analyzed before any request is analyzed with what
            // the scopes hand over already.
            let package = Arc::new(if keep {
                package.published(session)?
            } else {
                package
            });
            if keep {
                kept.insert(index, package.clone());
            }
            last.insert(index, package.clone());
            analyzed.packages.insert(name.clone(), package);
        }
        session.foreign_batch = false;
        if session.foreign.has_templates() {
            analyzed.build_design_subroutines();
        }
        // A package can request a specialization and then fail before
        // handing over its argument classes. If that prevents completion,
        // report the original error. Otherwise retry failed packages below.
        let exports = order.iter().filter_map(|&index| {
            let name = declarations[index].0.as_str();
            Some((name, &analyzed.get(name)?.symbols))
        });
        classes::foreign::finish_packages(session, &analyzed.design_subroutines, exports)
            .map_err(|error| first_error.unwrap_or(error))?;
        let mut packages = Self {
            timescales,
            ..Self::default()
        };
        for index in order {
            let (name, tree) = &declarations[index];
            if let Some(package) = kept.get(&index) {
                packages.packages.insert(name.clone(), package.clone());
                continue;
            }
            // The last step of a package starts afresh, as the last pass of
            // a scope does.
            fresh_scope(session);
            // A specialization of a class template of a package analyzed
            // before, for a class of another, may call that class's
            // methods, as `uvm_object_registry#(T)` calls `T::new`: the
            // package reaches them without importing their package, as a
            // module does (see `Self::build_design_subroutines`).
            if !packages.packages.is_empty() {
                packages.build_design_subroutines();
            }
            let package = match last.get(&index) {
                Some(round) => match link_package(name, tree, round, &packages, session)? {
                    Ok(package) => {
                        #[cfg(debug_assertions)]
                        check_link(name, tree, &package, &packages, session)?;
                        package
                    }
                    Err(link::Unlinkable(why)) => {
                        packages.analyzed_again.push((name.clone(), why));
                        analyze_package(name, tree, &packages, session)?
                    }
                },
                None => analyze_package(name, tree, &packages, session)?,
            };
            packages.packages.insert(
                name.clone(),
                Arc::new(Package {
                    dependencies: dependencies[index].clone(),
                    ..package
                }),
            );
        }
        Ok(packages)
    }
}

/// Forget what the last scope analysis made of classes and their
/// specializations, as a scope analyzed again does (see
/// `Module::from_selected_scope`).
fn fresh_scope(session: &mut Session) {
    session.classes.clear();
    session.class_specializations.clear();
    session.class_specialization_names.clear();
    session.foreign_error.take();
    session.foreign_names.clear();
}

/// The variables package `name` declares: each is one object, shared by
/// every module that uses it (IEEE 1800-2023 26.2). Constant variables are
/// left out; they are copied like parameters. Package nets are rejected.
pub(super) fn package_variables(
    name: &str,
    tree: &SyntaxTree,
) -> Result<HashSet<String>, AnalyzerError> {
    use celox_sv_syntax::{BodyItemKind, DataDeclaration};
    let native = tree.declarations();
    let mut variables = HashSet::default();
    for id in tree.body_membership()? {
        match native.body_item(id).kind {
            BodyItemKind::Data(id) => {
                if let DataDeclaration::Variables(decl) | DataDeclaration::Constructed(decl) =
                    native.data_declaration(id)
                    && !decl.constant
                {
                    variables.extend(
                        decl.variables.iter().map(|variable| {
                            instances::normalize_identifier(&variable.name.spelling)
                        }),
                    );
                }
            }
            BodyItemKind::Instance(id) => variables.extend(
                native
                    .instantiation(id)
                    .instances
                    .iter()
                    .map(|instance| instances::normalize_identifier(&instance.name.spelling)),
            ),
            BodyItemKind::Net(id) => {
                let decl = native.net_declaration(id);
                return Err(AnalyzerError::Unsupported(format!(
                    "package net `{name}::{}`",
                    decl.variables
                        .first()
                        .map(|var| var.name.spelling.as_str())
                        .unwrap_or("?")
                )));
            }
            _ => {}
        }
    }
    Ok(variables)
}

fn visit(
    index: usize,
    declarations: &[(String, SyntaxTree)],
    dependencies: &[Vec<String>],
    order: &mut Vec<usize>,
    active: &mut Vec<usize>,
) -> Result<(), AnalyzerError> {
    if order.contains(&index) {
        return Ok(());
    }
    if active.contains(&index) {
        return Err(AnalyzerError::PackageCycle {
            name: declarations[index].0.clone(),
        });
    }
    active.push(index);
    for dependency in &dependencies[index] {
        if let Some(dependency) = declarations
            .iter()
            .position(|(name, ..)| name == dependency)
        {
            visit(dependency, declarations, dependencies, order, active)?;
        }
    }
    active.pop();
    order.push(index);
    Ok(())
}

fn analyze_package(
    name: &str,
    tree: &SyntaxTree,
    packages: &Packages,
    session: &mut Session,
) -> Result<Package, AnalyzerError> {
    let context = AnalysisContext {
        specify_index_checks: None,
        syntax_tree: tree,
        parameter_overrides: Cow::Owned(HashMap::default()),
        imported: Arc::default(),
        package: None,
        functions: const_functions::ConstantFunctions::default(),
        root_subroutines: false,
        active_interfaces: Arc::default(),
        timescale: Arc::default(),
        interface_instance: None,
        interface_parent: None,
        instance_scope: None,
        declared_values: true,
        interface_port_view: false,
        generate_scope: None,
    };
    let tree = &context;
    let timed = AnalysisContext {
        timescale: timescales::for_tree(packages.timescales.clone(), tree)?,
        ..tree.clone()
    };
    let tree = &timed;
    let first = {
        // Inside the package, `p::x` names its own item `x`.
        analyze_package_scope(name, &tree.in_package(name), session, packages, None)?
    };
    // No class of another package can be a base in this one, which names
    // none.
    if self_qualified_names_are_plain(name, tree, |package| packages.get(package).is_some())?
        .is_some()
    {
        return Ok(first);
    }
    // A self-qualified reference `p::x` is not hidden by a local `x` of a
    // function (IEEE 1800-2023 26.3). Analyze the package again with its
    // items from the first analysis under their qualified names.
    analyze_package_scope(name, tree, session, packages, Some(&first.symbols))
}

/// The context packages are analyzed in (see `analyze_package`).
fn package_context<'t>(tree: &'t SyntaxTree) -> AnalysisContext<'t> {
    AnalysisContext {
        specify_index_checks: None,
        syntax_tree: tree,
        parameter_overrides: Cow::Owned(HashMap::default()),
        imported: Arc::default(),
        package: None,
        functions: const_functions::ConstantFunctions::default(),
        root_subroutines: false,
        active_interfaces: Arc::default(),
        timescale: Arc::default(),
        interface_instance: None,
        interface_parent: None,
        instance_scope: None,
        declared_values: true,
        interface_port_view: false,
        generate_scope: None,
    }
}

/// Package `name`, which `round`, its analysis among those of the packages,
/// made, as an analysis with every specialization the scopes asked for
/// would make it: `round` with its state linked with what
/// the scopes hand over (see [`Module::link_package`]). What a link does not
/// do is the error.
fn link_package(
    name: &str,
    tree: &SyntaxTree,
    round: &Package,
    packages: &Packages,
    session: &mut Session,
) -> Result<Result<Package, link::Unlinkable>, AnalyzerError> {
    let Some(pending) = &round.pending_state else {
        return Ok(Err(link::Unlinkable("no round analysis")));
    };
    if pending.second {
        return Ok(Err(link::Unlinkable("second analysis")));
    }
    let context = package_context(tree);
    let timed = AnalysisContext {
        timescale: timescales::for_tree(packages.timescales.clone(), &context)?,
        ..context.clone()
    };
    let tree = &timed.in_package(name);
    let imports::ResolvedImports {
        symbols: mut imported,
        ..
    } = imports::resolve_imports(tree, packages, None)?;
    imported.declarations_only |= session.declarations_only;
    let view = Module::with_specializations(tree, session, &imported)?;
    let view = Module::with_interface_specializations(session, Arc::new(view));
    let mut symbols = round.symbols.clone();
    if let Err(unlinkable) = link::link_own(
        &mut symbols.subroutines,
        tree,
        session,
        &pending.classes,
        &pending.inline_randomizations,
        &view,
    ) {
        return Ok(Err(unlinkable));
    }
    let state_module = match &pending.module {
        Some(module) => {
            let mut module = module.clone();
            if let Err(unlinkable) = module.link_package(
                tree,
                session,
                &pending.classes,
                &pending.inline_randomizations,
                &view,
            ) {
                return Ok(Err(unlinkable));
            }
            Some(publish_state(module, session)?)
        }
        None => None,
    };
    Ok(Ok(Package {
        symbols,
        state_module,
        pending_state: None,
        ..round.clone()
    }))
}

/// Check that the state `linked` has, which [`link_package`] made, is the
/// one an analysis of package `name` makes, but for what the order of the
/// analyses names differently (see [`link::normalized`]). The registry is
/// as it was before, so that the other packages link as without the check.
#[cfg(debug_assertions)]
fn check_link(
    name: &str,
    tree: &SyntaxTree,
    linked: &Package,
    packages: &Packages,
    session: &mut Session,
) -> Result<(), AnalyzerError> {
    let foreign = session.foreign.clone();
    let analyzed = analyze_package(name, tree, packages, session)?;
    session.foreign = foreign;
    fresh_scope(session);
    let (Some(linked), Some(analyzed)) = (&linked.state_module, &analyzed.state_module) else {
        assert_eq!(
            linked.state_module.is_some(),
            analyzed.state_module.is_some(),
            "{name}: the link and the analysis disagree on the state"
        );
        return Ok(());
    };
    if let Some(difference) = link::difference(linked, analyzed) {
        panic!("{name}: the linked state differs from the analyzed one: {difference}");
    }
    Ok(())
}

/// Whether each name that package `name` qualifies with its own name,
/// `name::x`, is its item `x` also without the qualifier where it is
/// written: nothing nested in the package around the reference declares
/// `x`, and no class around it inherits a member `x` (IEEE 1800-2023 23.9,
/// 26.3). One analysis of the package, which reads `name::x` as `x`, then
/// binds them all.
///
/// A class whose base the syntax does not tell, such as a type parameter,
/// may inherit a member of any class its package can name: of its own, when
/// it names no other package, as far as the package itself makes its
/// specializations. The classes of that kind around a reference are given
/// back: a specialization that another scope asks of one of them may
/// extend a class of that scope, whose members the package does not know.
/// `is_package` tells the packages among the scopes of qualified names.
pub(super) fn self_qualified_names_are_plain(
    name: &str,
    tree: &AnalysisContext<'_>,
    is_package: impl Fn(&str) -> bool,
) -> Result<Option<HashSet<String>>, AnalyzerError> {
    use celox_sv_syntax::{DataTypeKind, TokenRange};
    let imports = imports::ScopeImports::from_scope(tree)?;
    let references = imports
        .qualified
        .iter()
        .zip(&imports.qualified_tokens)
        .filter(|((package, _), _)| package == name)
        .map(|((_, item), token)| (item.as_str(), *token))
        .collect::<Vec<_>>();
    if references.is_empty() {
        return Ok(Some(HashSet::default()));
    }
    let native = tree.declarations();
    let item = |name: &celox_sv_syntax::Name| instances::normalize_identifier(&name.spelling);
    // The members a class declares, by the name of the class. Classes of
    // one name in several scopes of the source share their members here,
    // which only hides more.
    let mut members = HashMap::<String, HashSet<String>>::default();
    for class in &native.classes {
        let names = members.entry(item(&class.name)).or_default();
        // The members of an enumeration are declared with its type (6.19).
        let enumeration = |names: &mut HashSet<String>, id| {
            if let DataTypeKind::Enum { items, .. } = &native.data_type(id).kind {
                names.extend(items.iter().map(|member| item(&member.name)));
            }
        };
        let parameters = class.parameter_ports.iter().chain(&class.parameters);
        for parameter in parameters.flat_map(|id| &native.parameter_declaration(*id).parameters) {
            names.insert(item(&parameter.name));
            if let celox_sv_syntax::ParameterKind::Value { data_type, .. } = &parameter.kind {
                enumeration(names, *data_type);
            }
        }
        for alias in &class.type_aliases {
            let alias = native.type_alias(*alias);
            names.insert(item(&alias.name));
            if let celox_sv_syntax::TypeAliasTarget::DataType(id) = alias.target {
                enumeration(names, id);
            }
        }
        for property in &class.properties {
            let declaration = &property.declaration;
            names.extend(
                declaration
                    .variables
                    .iter()
                    .map(|variable| item(&variable.name)),
            );
            enumeration(names, declaration.data_type);
        }
        for method in &class.methods {
            names.insert(item(&native.subroutine(method.subroutine).name));
        }
        // The classes it declares (8.23).
        names.extend(
            native
                .classes
                .iter()
                .filter(|nested| {
                    class.tokens.start < nested.tokens.start
                        && nested.tokens.end <= class.tokens.end
                })
                .map(|nested| item(&nested.name)),
        );
    }
    // The scopes of qualified names that are packages; others are classes
    // and types.
    let foreign = imports
        .packages
        .iter()
        .any(|package| package != name && is_package(package));
    // The classes the package itself declares, by their names, which the
    // plain name of one is in every scope of the package that declares no
    // other of the name: a class of another scope of the source may share
    // the name with a class the package imports.
    let package = tree.root_unit().ok().map(|unit| unit.tokens);
    let mut own = HashMap::<String, Option<&celox_sv_syntax::ClassDeclaration>>::default();
    for class in native.classes.iter().filter(|class| {
        classes::enclosing_unit(native, class.tokens).map(|unit| unit.tokens) == package
            && !native.classes.iter().any(|outer| {
                outer.tokens.start < class.tokens.start && class.tokens.end <= outer.tokens.end
            })
    }) {
        own.entry(item(&class.name))
            .and_modify(|known| *known = None)
            .or_insert(Some(class));
    }
    // Whether `class` declares or inherits a member `wanted`, or else the
    // classes it is or extends whose base the syntax does not tell.
    let inherits = |class: &celox_sv_syntax::ClassDeclaration, wanted: &str| {
        let mut seen = HashSet::default();
        let mut pending = vec![class];
        let mut unknown = Vec::new();
        while let Some(class) = pending.pop() {
            if members[&item(&class.name)].contains(wanted) {
                return Err(());
            }
            if !seen.insert(class.tokens.start) {
                continue;
            }
            // The class it extends; an interface class inherits the
            // parameters and types of those it extends (8.26.3).
            let parents = class.base.iter().map(|base| base.data_type).chain(
                class
                    .interface
                    .then_some(&class.interfaces)
                    .into_iter()
                    .flatten()
                    .copied(),
            );
            for parent in parents {
                let known = match &native.data_type(parent).kind {
                    DataTypeKind::Named(path) if path.len() == 1 => {
                        let base = item(&path[0].name);
                        // A parameter or type of the class hides a class of
                        // its name.
                        (!members[&item(&class.name)].contains(&base))
                            .then(|| own.get(&base).copied().flatten())
                            .flatten()
                    }
                    _ => None,
                };
                match known {
                    Some(base) => pending.push(base),
                    None if foreign || members.values().any(|names| names.contains(wanted)) => {
                        return Err(());
                    }
                    None => unknown.push(item(&class.name)),
                }
            }
        }
        Ok(unknown)
    };
    let mut open = HashSet::default();
    // The bodies of the methods declared out of their classes, which are in
    // the scopes of those (8.24), by the names of the classes.
    let methods = native
        .subroutines
        .iter()
        .filter_map(|subroutine| Some((subroutine.tokens, item(&subroutine.scope.last()?.name))))
        .collect::<Vec<_>>();
    // The array methods with a clause that declares their iterators (7.12).
    let scoped = native
        .expressions
        .iter()
        .filter(|expression| {
            matches!(
                expression.kind,
                celox_sv_syntax::ExprKind::ArrayMethodWith { .. }
            )
        })
        .map(|expression| expression.tokens)
        .collect::<Vec<_>>();
    let around = |tokens: &TokenRange, token: usize| tokens.start <= token && token < tokens.end;
    for (wanted, token) in references {
        let target = TokenRange {
            start: token,
            end: token + 1,
        };
        if scoped.iter().any(|tokens| around(tokens, token))
            || dimensions::hides_scope_item(tree, target, wanted, None)?
        {
            return Ok(None);
        }
        // The classes around the reference, and what they inherit.
        for class in native
            .classes
            .iter()
            .filter(|class| around(&class.tokens, token))
        {
            match inherits(class, wanted) {
                Ok(unknown) => open.extend(unknown),
                Err(()) => return Ok(None),
            }
        }
        for (_, class) in methods.iter().filter(|(tokens, _)| around(tokens, token)) {
            let mut declared = native
                .classes
                .iter()
                .filter(|declared| item(&declared.name) == *class);
            match (declared.next(), declared.next()) {
                (Some(class), None) => match inherits(class, wanted) {
                    Ok(unknown) => open.extend(unknown),
                    Err(()) => return Ok(None),
                },
                _ => return Ok(None),
            }
        }
    }
    Ok(Some(open))
}

#[cfg(test)]
thread_local! {
    /// Analyses of the scopes of packages and compilation units, also for
    /// the specializations other scopes ask of them.
    static SCOPE_ANALYSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn analyze_package_scope(
    name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    packages: &Packages,
    own_items: Option<&ScopeSymbols>,
) -> Result<Package, AnalyzerError> {
    let imports::ResolvedImports {
        symbols: mut imported,
        exports,
    } = imports::resolve_imports(tree, packages, None)?;
    imported.declarations_only |= session.declarations_only;
    if own_items.is_none() {
        if name == UNIT {
            session
                .foreign
                .register_unit(tree.syntax_tree, &imported, packages.timescales.clone());
        } else {
            session.foreign.register(
                name,
                tree.syntax_tree,
                &imported,
                packages.timescales.clone(),
            );
        }
    }
    analyze_package_with_symbols(name, tree, session, imported, exports, own_items)
}

pub(super) fn analyze_package_with_symbols(
    name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    imported: ScopeSymbols,
    exports: HashMap<String, String>,
    own_items: Option<&ScopeSymbols>,
) -> Result<Package, AnalyzerError> {
    analyze_package_or_specializations(
        name, tree, session, imported, exports, own_items, None, false,
    )
}

/// The scope [`analyze_package_or_specializations`] lowers the methods of
/// the specializations in: the package's scope as its analysis bound its
/// declarations, the signatures of the methods, and the specializations.
pub(super) type SpecializationScope<'a> = (
    &'a module_elaboration::ScopeSnapshot,
    &'a ScopeSymbols,
    &'a HashSet<String>,
);

/// [`analyze_package_with_symbols`], or with `specializations` the analysis
/// of package `name` for those of its class templates' specializations
/// alone: their methods, statics and static initializers in the package's
/// scope (see `Module::of_specializations`). With them, or with `pending`,
/// the state module is kept unpublished.
#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_package_or_specializations(
    name: &str,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    mut imported: ScopeSymbols,
    exports: HashMap<String, String>,
    own_items: Option<&ScopeSymbols>,
    specializations: Option<SpecializationScope<'_>>,
    pending: bool,
) -> Result<Package, AnalyzerError> {
    #[cfg(test)]
    SCOPE_ANALYSES.with(|count| count.set(count.get() + 1));
    if let Some(own_items) = own_items {
        imported.extend(own_items);
    }
    let aliases = imported.aliases.clone();
    let imported_locals = imported.local_names();
    // The subroutines of other scopes it may lower with its own: those it
    // imports, and those of the design its calls reach.
    let foreign_subroutines: HashSet<String> = imported
        .subroutines
        .iter()
        .map(|subroutine| subroutine.name.clone())
        .chain(
            imported
                .design_subroutines
                .0
                .iter()
                .flat_map(|design| design.subroutines.keys().cloned()),
        )
        .collect();
    // The names the package declares, from its syntax: an escaped name may
    // contain `::` itself.
    let own = imports::scope_names(tree)?;
    let mut variables = package_variables(name, tree)?;
    // The variables the package declares itself, and the static properties
    // of its classes below: each is a net unless it gets a signal.
    let mut declared = variables.clone();
    let mut module = match specializations {
        Some((snapshot, signatures, classes)) => Module::of_specializations(
            tree,
            session,
            snapshot,
            Arc::new(imported),
            signatures,
            classes,
        )?,
        None => Module::from_scope_with_parameter_overrides(
            tree,
            session,
            "",
            &HashMap::default(),
            &InterfaceLookup {
                configured: None,
                local: &ModuleInterfaces::default(),
                extra: &ModuleInterfaces::default(),
            },
            Arc::new(imported),
        )?,
    };
    let owner_key = classes::foreign::owner_key(name, tree.syntax_tree);
    // What the analysis made of the package's classes, which the
    // specializations of its class templates are made from.
    if specializations.is_none()
        && let Some(symbols) = &module.symbols
    {
        classes::foreign::record_facts(session, &owner_key, symbols);
    }
    // The static locals of its subroutines are variables of the package.
    // Those of the subroutines of other packages that its code reaches are
    // those packages' variables: they give it no state of its own.
    let own_prefix = format!("{name}::");
    for subroutine in module.subroutines.iter().filter(|subroutine| {
        // Specializations made after import resolution can hand over more
        // class methods. Their static storage belongs to the declaring package.
        subroutine.name.starts_with(&own_prefix)
            || !subroutine.class_member && !foreign_subroutines.contains(&subroutine.name)
    }) {
        variables.extend(subroutine.persistent_locals.iter().cloned());
    }
    let mut symbols = module
        .symbols
        .take()
        .expect("a package analysis keeps the package symbols");
    // The static properties of its classes are variables of the package,
    // shared by every scope that uses them (IEEE 1800-2023 8.9).
    for class in &symbols.classes {
        let statics = class
            .statics
            .iter()
            .filter(|property| property.owner == class.name)
            .map(|property| property.variable.clone());
        declared.extend(statics.clone());
        variables.extend(statics);
    }
    // Each scope declares its own signals for virtual interfaces.
    symbols
        .signals
        .retain(|signal| virtual_interfaces::VirtualInterfaceSignal::of(&signal.name).is_none());
    // The package's variables, and those it imports, are shared objects;
    // the other signals are constants, copied with their initializers.
    let (state, constants): (Vec<_>, Vec<_>) = std::mem::take(&mut symbols.signals)
        .into_iter()
        .partition(|signal| signal.package_variable.is_some() || variables.contains(signal.name()));
    symbols.initial_processes.retain(|process| {
        !state
            .iter()
            .any(|signal| scope::initializes(process, signal.name()))
    });
    symbols.signals = constants;
    // A declaration of a user-defined net type gives no signal. A static of
    // a subroutine is a variable, never a net: one that has no signal here,
    // such as the receiver an inline randomization of a class of another
    // package captures, which a specialization of this package's class
    // template lowers for that package, is that package's.
    if let Some(net) = declared.iter().find(|variable| {
        !state
            .iter()
            .any(|signal| signal.name() == variable.as_str())
    }) {
        return Err(AnalyzerError::Unsupported(format!(
            "package net `{name}::{net}`"
        )));
    }
    // Only variables stored in this scope require a package state module.
    // An imported routine may refer to its owner's persistent receiver.
    let owns_state = state.iter().any(|signal| {
        signal.package_variable.is_none() && variables.contains(signal.name())
            || signal
                .package_variable
                .as_ref()
                .is_some_and(|(owner, _)| owner == name)
    });
    symbols.state_signals = state
        .into_iter()
        .map(|mut signal| {
            if signal.package_variable.is_none() {
                signal.package_variable = Some((name.to_string(), signal.name().to_string()));
            }
            signal
        })
        .collect();
    // The analysis of the packages publishes the state once the full
    // specializations are made (see `Package::pending_state`).
    let mut pending_state = None;
    let state_module = if session.foreign_batch || specializations.is_some() || pending {
        let (module, scope) = if owns_state {
            (Some(module), None)
        } else if session.foreign.owns(&owner_key) && specializations.is_none() {
            (None, Some(module))
        } else {
            (None, None)
        };
        pending_state = Some(Arc::new(PendingState {
            module,
            scope,
            classes: symbols.classes.clone(),
            inline_randomizations: symbols.inline_randomizations.clone(),
            second: own_items.is_some(),
        }));
        None
    } else if !owns_state {
        None
    } else {
        Some(publish_state(module, session)?)
    };
    let qualified = |item: &String| format!("{name}::{item}");
    let mut names: HashMap<String, String> = own
        .iter()
        .map(|declared| (declared.clone(), qualified(declared)))
        .collect();
    let mut own_locals = HashSet::default();
    // The members of its classes are qualified by the classes already.
    let prefix = format!("{name}::");
    for local in symbols.local_names() {
        if !imported_locals.contains(&local) && !local.starts_with(&prefix) {
            names.insert(local.clone(), qualified(&local));
            own_locals.insert(local);
        }
    }
    // The items of the first analysis give way to those of this one.
    if own_items.is_some() {
        symbols = symbols.without(&own.iter().chain(&own_locals).map(qualified).collect());
    }
    names.extend(aliases);
    let symbols = symbols.into_renamed(&names);
    Ok(Package {
        name: name.to_string(),
        own,
        exports,
        dependencies: Vec::new(),
        symbols,
        state_module,
        pending_state,
    })
}

/// Where the items of the compilation unit `unit` are declared.
pub(super) fn unit_visibility(tree: &SyntaxTree) -> Result<UnitVisibility, AnalyzerError> {
    use celox_sv_syntax::{BodyItemKind, SourceItemKind};
    let mut visibility = UnitVisibility::default();
    for source in &tree.declarations().source_items {
        let SourceItemKind::Declaration(id) = source.kind else {
            continue;
        };
        let item = tree.declarations().body_item(id);
        let offset = source.tokens.start;
        let subroutine = matches!(item.kind, BodyItemKind::Subroutine(_));
        for name in imports::item_names(id, tree) {
            if subroutine {
                visibility.subroutines.insert(name.clone());
            }
            visibility.declared_at.entry(name).or_insert(offset);
        }
        if matches!(item.kind, BodyItemKind::PackageBinding(_)) {
            for view in package_owners::item(id, tree)? {
                for (package, name) in view.names(tree) {
                    visibility.imports.push((offset, package, name));
                }
            }
        }
    }
    Ok(visibility)
}

/// The names of the formals, the result and the variables of `subroutine`.
fn subroutine_local_names(subroutine: &Subroutine) -> Vec<String> {
    let mut names: Vec<String> = subroutine
        .params
        .iter()
        .map(|param| param.name.clone())
        .chain(subroutine.return_var.clone())
        .chain(subroutine.automatic_locals.iter().cloned())
        .chain(subroutine.persistent_locals.iter().cloned())
        .collect();
    for stmt in &subroutine.body {
        stmt.walk(&mut |stmt| {
            if let crate::procedural::StmtBase::Local { name, .. } = stmt {
                names.push(name.clone());
            }
        });
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_methods_share_declarations_until_overridden() {
        let source = "package p;
                class Base;
                    virtual function int code(); return 1; endfunction
                endclass
                class Derived extends Base; endclass
                class Revised extends Derived;
                    function int code(); return 2; endfunction
                endclass
            endpackage";
        let path = Path::new("inheritance.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let packages = Packages::analyze(&[(&tree, path)]).unwrap();
        let classes = &packages.packages["p"].symbols.classes;
        let code = |name: &str| {
            classes
                .iter()
                .find(|class| class.name == name)
                .unwrap()
                .method("code")
                .unwrap()
        };
        assert!(std::ptr::eq(code("p::Base"), code("p::Derived")));
        assert!(!std::ptr::eq(code("p::Base"), code("p::Revised")));
        assert_eq!(code("p::Revised").owner, "p::Revised");
        assert!(code("p::Revised").is_virtual);
    }

    #[test]
    fn foreign_specialization_preserves_the_callers_package_error() {
        let source = "package lib;
                class Factory #(type T);
                    static function T create(); T item; item = new; return item; endfunction
                endclass
            endpackage
            package client;
                import lib::*;
                class Item;
                    typedef Factory#(Item) type_id;
                    function void check_item(); this.missing(); endfunction
                endclass
            endpackage";
        let path = Path::new("foreign-caller-error.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let error = Packages::analyze(&[(&tree, path)]).unwrap_err();
        assert!(
            matches!(error.source_error(), AnalyzerError::UnknownClassMember { class, name }
                if class == "client::Item" && name == "missing"),
            "{error}"
        );
    }

    #[test]
    fn nested_foreign_specializations_reach_package_initializers() {
        // Lowering Wrapper#(Config)::get requests Pool#(Config) after
        // base may already have been visited for Pool#(bit). Leaf#(Config)
        // is only named inside that pool's method. Its override belongs
        // to the dispatcher the initializer calls (8.20, 8.25).
        let source = "package base;
                class Root;
                    virtual function int val(); return 1; endfunction
                endclass
                class Leaf #(type T = int) extends Root;
                    virtual function int val(); return 2; endfunction
                endclass
                class Pool #(type T = int) extends Root;
                    static function int create();
                        Leaf#(T) item = new;
                        return item.val();
                    endfunction
                endclass
            endpackage
            package middle;
                import base::*;
                class Wrapper #(type U = int);
                    static function int get(); return Pool#(U)::create(); endfunction
                    static int initialized = get();
                endclass
                Root r = new;
                int result = r.val();
                Pool#(bit) other;
            endpackage
            package last;
                import middle::*;
                class Config; endclass
                Wrapper#(Config) obj;
            endpackage";
        let path = Path::new("nested-foreign-specializations.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let packages = Packages::analyze(&[(&tree, path)]).unwrap();
        let state = packages
            .state_modules()
            .find(|m| m.name() == "middle")
            .unwrap();
        assert!(
            state
                .subroutines()
                .iter()
                .any(|s| s.name == "base::Leaf#(T=last::Config)::val")
        );
        // Imported bodies can use the qualified names. Each is a
        // reference to the variable this same state declared.
        assert!(state.signals().iter().any(|s| {
            s.name() == "middle::result" && s.package_variable() == Some(("middle", "result"))
        }));
        let specialized = packages.specialized_state_modules(&packages.design());
        let middle = specialized.iter().find(|m| m.name() == "middle").unwrap();
        assert!(
            middle
                .subroutines()
                .iter()
                .any(|s| s.name == "base::Pool#(T=last::Config)::create")
        );
    }

    #[test]
    fn foreign_specializations_keep_qualified_constant_initializers() {
        // A specialization made for client brings labels' own constant
        // back to the state of labels by its qualified name. A constant
        // is copied with its initializer (see package_variables).
        let source = r#"package lib;
                class Token #(type T = int); endclass
            endpackage
            package labels;
                const string LABEL = "proxy";
                class Wrapper #(type U = int);
                    static function string get(); return LABEL; endfunction
                endclass
                lib::Token#(bit) other;
            endpackage
            package client;
                labels::Wrapper#(byte) obj;
            endpackage"#;
        let path = Path::new("foreign-constant-initializer.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let packages = Packages::analyze(&[(&tree, path)]).unwrap();
        let state = packages
            .state_modules()
            .find(|m| m.name() == "labels")
            .unwrap();
        let name = "labels::LABEL";
        assert!(state.signals().iter().any(|signal| signal.name() == name));
        assert!(
            state
                .initial_processes()
                .iter()
                .flat_map(|p| p.body())
                .any(|stmt| {
                    matches!(stmt, crate::ir::Stmt::Assign { lhs, .. } if lhs.name() == name)
                })
        );
    }

    #[test]
    fn imported_specialized_methods_keep_their_static_locals_in_the_owner() {
        let source = "package lib;
                class Registry #(type T = int);
                    static function int next(); static int n; return ++n; endfunction
                endclass
            endpackage
            package client;
                import lib::*;
                class Item; endclass
                class Factory;
                    static function int create(); return Registry#(Item)::next(); endfunction
                endclass
            endpackage
            module Top; initial $display(client::Factory::create()); endmodule";
        let path = Path::new("foreign-method-static.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let packages = Packages::analyze(&[(&tree, path)]).unwrap();
        let states = packages.specialized_state_modules(&packages.design());
        let owner = states.iter().find(|m| m.name() == "lib").unwrap();
        assert!(owner.signals().iter().any(|s| s.name().starts_with("n%")));
        assert!(states.iter().all(|m| m.name() != "client"));
    }

    #[test]
    fn package_states_carry_only_the_subroutines_their_initializers_reach() {
        // The state of a package lowers what its initializers run: `init`
        // and what it calls, through a chain of calls. `unused` and its
        // static variable are left out, as is `helper_of_unused`; the
        // package's symbols keep them for the scopes that call them.
        let source = "package p;
                function automatic int helper(); return 3; endfunction
                function automatic int init(); return helper() + 1; endfunction
                function int unused(); static int count; count++; return helper_of_unused(); endfunction
                function automatic int helper_of_unused(); return 5; endfunction
                int x = init();
            endpackage";
        let path = std::path::Path::new("reached.sv");
        let tree = crate::source_tree::parse_source(source, path).expect("the source parses");
        let packages = Packages::analyze(&[(&tree, path)]).expect("the package analyzes");
        let state = packages
            .state_modules()
            .find(|module| module.name() == "p")
            .expect("the state of `p`");
        let names: Vec<&str> = state
            .subroutines()
            .iter()
            .map(|subroutine| subroutine.name.as_str())
            .collect();
        // The state module names the package's own items unqualified.
        assert!(
            names.contains(&"init") && names.contains(&"helper"),
            "{names:?}"
        );
        assert!(
            !names.iter().any(|name| name.contains("unused")),
            "{names:?}"
        );
        assert!(state.pruned("unused") && state.pruned("helper_of_unused"));
        assert!(!state.pruned("init"));
        assert!(
            !state
                .locals()
                .iter()
                .any(|local| local.source_name == "count"),
            "the static variable of `unused` is not the state's"
        );
        // Nor are the locals of the subroutines left out, such as the result
        // of `unused`: a lowering that names one stops (see
        // `crate::ir::Module::pruned_local`).
        assert!(
            state
                .pruned_locals()
                .iter()
                .any(|local| state.pruned_local(local) && local.starts_with("unused%")),
            "{:?}",
            state.pruned_locals()
        );
        assert!(
            !state
                .locals()
                .iter()
                .any(|local| local.name.starts_with("unused%")),
            "the result of `unused` is not the state's"
        );
        let symbols = &packages.get("p").expect("the package").symbols;
        assert!(
            symbols
                .subroutines
                .iter()
                .any(|subroutine| subroutine.name == "p::unused")
        );
    }

    /// How many times the scopes of the packages of `source` are analyzed.
    fn scope_analyses(source: &str) -> usize {
        SCOPE_ANALYSES.with(|count| count.set(0));
        crate::analyze_source(source, std::path::Path::new("self-qualified.sv"))
            .expect("the source analyzes");
        SCOPE_ANALYSES.with(|count| count.get())
    }

    #[test]
    fn package_symbols_give_the_directions_of_the_declarations() {
        // A scope binds the actuals of a call of a package subroutine by the
        // directions of its formals (IEEE 1800-2023 13.5), which the
        // package's declarations give whether or not its bodies are
        // analyzed.
        use crate::procedural::ParamDirection::{Inout, Input, Output, Ref};
        let source = "package p;
                task automatic t(input int a, output int b, inout int c, ref int d); endtask
                function automatic void f(output int o, input int i); endfunction
                class C; virtual function void m(output int o); endfunction endclass
            endpackage";
        let path = std::path::Path::new("directions.sv");
        let tree = crate::source_tree::parse_source(source, path).expect("the source parses");
        for declarations_only in [false, true] {
            let packages = Packages::analyze_needed(
                &[(&tree, path)],
                &HashSet::from_iter(["p".to_owned()]),
                &HashSet::default(),
                crate::AnalysisOptions::default(),
                declarations_only,
            )
            .expect("the package analyzes");
            let symbols = &packages.get("p").expect("the package").symbols;
            assert_eq!(symbols.subroutines.is_empty(), declarations_only);
            let directions = &symbols.subroutine_directions;
            assert_eq!(directions["p::t"], [Input, Output, Inout, Ref]);
            assert_eq!(directions["p::f"], [Output, Input]);
            // A method takes its object first.
            assert_eq!(directions["p::C::m"], [Input, Output]);
            assert_eq!(directions["p::C::m$virtual"], [Input, Output]);
        }
    }

    #[test]
    fn plain_self_qualified_names_need_one_analysis() {
        // A package that qualifies its own items where nothing hides them is
        // analyzed once: `p::x` is `x` there (IEEE 1800-2023 26.3).
        let plain = "package p;
                localparam int X = 5;
                typedef enum { NONE, LOW } level_e;
                int counter;
                function automatic int f(int a); return p::X + a + p::LOW; endfunction
                class B; int v; endclass
                class D extends B;
                    function int g(); p::counter = p::f(1); return p::X; endfunction
                endclass
                class G #(type T = B) extends T;
                    function int h(); p::B b; return p::X + p::NONE; endfunction
                endclass
            endpackage
            module Top; endmodule";
        assert_eq!(scope_analyses(plain), 1);
    }

    #[test]
    fn foreign_specializations_lower_only_the_classes_they_change() {
        // A specialization that another scope asks for lowers its own
        // methods in the package's scope, not the package again: the
        // package's classes are lowered once, by its analysis, and the
        // dispatchers over one class more are linked into its state
        // (IEEE 1800-2023 8.20, 8.25; see `Module::of_specializations`).
        use crate::ast::procedural::{CLASS_LOWERINGS, LOWER_EVERY_CLASS};
        let source = |classes: usize| {
            let others = (0..classes)
                .map(|i| {
                    format!(
                        "class K{i}; int v; function int get(); return v + {i}; endfunction endclass\n"
                    )
                })
                .collect::<String>();
            format!(
                "package p;
                    class B; virtual function int f(); return 1; endfunction endclass
                    class C #(int N = 2) extends B;
                        virtual function int f(); return N; endfunction
                    endclass
                    {others}
                endpackage
                module Top(output int o);
                    p::C#(5) c;
                    initial begin c = new; o = c.f(); end
                endmodule"
            )
        };
        let lowerings = |classes: usize, every: bool| {
            LOWER_EVERY_CLASS.with(|flag| flag.set(every));
            CLASS_LOWERINGS.with(|count| count.set(0));
            let ir = crate::analyze_source(&source(classes), std::path::Path::new("lowerings.sv"));
            LOWER_EVERY_CLASS.with(|flag| flag.set(false));
            ir.expect("the source analyzes");
            CLASS_LOWERINGS.with(|count| count.get())
        };
        // Each class of the package once, however many others there are,
        // also when every class is lowered rather than taken over.
        assert_eq!(lowerings(12, false) - lowerings(2, false), 10);
        assert_eq!(lowerings(12, true) - lowerings(2, true), 10);
    }

    #[test]
    fn classes_of_specialized_packages_keep_their_covergroup_constructors() {
        // A class with an embedded covergroup of a package whose class
        // template another scope specializes, which the specialization does
        // not lower again, still brings the subroutine that constructs the
        // covergroup to the module that constructs the class: the module is
        // known to construct a covergroup, which `$get_coverage` depends on
        // (IEEE 1800-2023 19.4, 19.11).
        use crate::ast::procedural::{CLASS_LOWERINGS, LOWER_EVERY_CLASS};
        let source = |embedded: bool| {
            let class = if embedded {
                "class K;
                    covergroup cg; endgroup
                    function new(); cg = new; endfunction
                endclass"
            } else {
                ""
            };
            let user = if embedded {
                "p::K k; initial begin k = new; k.cg.sample(); end"
            } else {
                ""
            };
            format!(
                "package p;
                    {class}
                    class P #(type T = int); T v; function T get(); return v; endfunction endclass
                endpackage
                module Top;
                    p::P#(bit) x;
                    initial x = new;
                    {user}
                endmodule"
            )
        };
        let analyzed = |embedded: bool, every: bool| {
            LOWER_EVERY_CLASS.with(|flag| flag.set(every));
            CLASS_LOWERINGS.with(|count| count.set(0));
            let ir = crate::analyze_source(&source(embedded), std::path::Path::new("taken.sv"));
            LOWER_EVERY_CLASS.with(|flag| flag.set(false));
            let ir = ir.expect("the source analyzes");
            (CLASS_LOWERINGS.with(|count| count.get()), ir)
        };
        // `K` is lowered once, by the analysis of the package; `P#(bit)`
        // lowers its own methods alone.
        let (taken, ir) = analyzed(true, false);
        let (every, lowered) = analyzed(true, true);
        assert_eq!(taken - analyzed(false, false).0, 1);
        assert_eq!(every - analyzed(false, true).0, 1);
        let constructors = |ir: &crate::Ir| {
            let top = ir
                .modules()
                .iter()
                .find(|module| module.name() == "Top")
                .expect("module Top");
            assert!(top.constructs_covergroup());
            top.subroutines()
                .iter()
                .map(|subroutine| subroutine.name.clone())
                .filter(|name| crate::ast::covergroup_constructor(name))
                .collect::<Vec<_>>()
        };
        assert_eq!(constructors(&ir), ["$covergroup::class::p::K::cg::$new"]);
        assert_eq!(constructors(&ir), constructors(&lowered));
    }

    #[test]
    fn foreign_specializations_analyze_a_plain_package_once_each() {
        // A scope that asks for a specialization of a class of the package
        // has the package analyzed for it: once, as the package itself is,
        // unless the specialization extends a class of that scope, which
        // may inherit members the package does not know that hide the names
        // it qualifies (8.25, 26.3).
        let analyses = |user: &str| {
            scope_analyses(&format!(
                "package p;
                    localparam int X = 5;
                    class B; int v; endclass
                    class C #(type T = int);
                        function int f(); return p::X; endfunction
                    endclass
                    class G #(type T = B) extends T;
                        function int g(); return p::X; endfunction
                    endclass
                endpackage
                {user}"
            ))
        };
        // The package and the compilation unit alone.
        let none = analyses("class U; int v; endclass module Top; endmodule");
        // A class of the unit as an argument that no class extends.
        let argument = analyses("class U; int v; endclass module Top; p::C#(U) c; endmodule");
        // A class of the unit that a class of the package extends.
        let base = analyses("class U; int v; endclass module Top; p::G#(U) g; endmodule");
        assert!(argument > none, "{argument}");
        assert!(base > argument, "{argument} {base}");
        // An escaped name may hold the text that starts the arguments of a
        // specialization.
        let escaped = scope_analyses(
            "package p;
                localparam int X = 5;
                class B; int v; endclass
                class \\G#(x #(type T = B) extends T;
                    function int g(); return p::X; endfunction
                endclass
            endpackage
            class U; int v; endclass
            module Top; p::\\G#(x #(U) g; endmodule",
        );
        let unescaped = scope_analyses(
            "package p;
                localparam int X = 5;
                class B; int v; endclass
                class G #(type T = B) extends T;
                    function int g(); return p::X; endfunction
                endclass
            endpackage
            class U; int v; endclass
            module Top; p::G #(U) g; endmodule",
        );
        assert_eq!(escaped, unescaped);
    }

    #[test]
    fn foreign_requests_of_a_scope_share_an_analysis_of_the_package() {
        // A scope that asks for several specializations of the class
        // templates of a package has the package analyzed for all of them
        // at once, not once more for each (IEEE 1800-2023 8.25).
        let analyses = |count: usize| {
            let classes = (0..count)
                .map(|i| format!("class U{i}; int v = {i}; endclass\n"))
                .collect::<String>();
            let handles = (0..count)
                .map(|i| format!("p::C#(U{i}) c{i};\n"))
                .collect::<String>();
            let sum = (0..count)
                .map(|i| format!(" + c{i}.get()"))
                .collect::<String>();
            let construct = (0..count)
                .map(|i| format!("c{i} = new; "))
                .collect::<String>();
            scope_analyses(&format!(
                "package p;
                    class C #(type T = int);
                        T t;
                        function int get(); t = new; return t.v; endfunction
                    endclass
                endpackage
                {classes}
                module Top(output int o);
                    {handles}
                    initial begin {construct} o = 0{sum}; end
                endmodule"
            ))
        };
        assert_eq!(analyses(6), analyses(1));
    }

    #[test]
    fn hidden_self_qualified_names_need_a_second_analysis() {
        // A declaration around the reference that gives the name to
        // something else hides the item from the plain name, not from the
        // qualified one: a formal, a variable of a block, a member of the
        // class or of a class it extends, and a member that a base which is
        // a type parameter may bring (IEEE 1800-2023 23.9, 26.3).
        for body in [
            "function automatic int f(int X); return p::X + X; endfunction",
            "function automatic int f(); int X; X = 1; return p::X + X; endfunction",
            "function automatic int f(); begin int X; X = 1; return p::X + X; end endfunction",
            "class C; int X; function int f(); return p::X + X; endfunction endclass",
            "class B; int X; endclass
             class D extends B; function int f(); return p::X + X; endfunction endclass",
            "class B; int X; endclass
             class G #(type T = B) extends T;
                 function int f(); return p::X; endfunction
             endclass",
            "class C; typedef enum { X, Z } e; function int f(); return p::X; endfunction endclass",
            // A method declared out of its class is in the scope of the
            // class (8.24).
            "class C; int X; extern function int f(); endclass
             function int C::f(); return p::X + X; endfunction",
            "class B; int X; endclass
             class D extends B; extern function int f(); endclass
             function int D::f(); return p::X + X; endfunction",
            // An interface class inherits the parameters and types of the
            // interface classes it extends (8.26.3).
            "interface class J; localparam int X = 1; endclass
             interface class I extends J;
                 pure virtual function int f(int a = p::X);
             endclass",
            // The iterator of an array method (7.12).
            "function automatic int f(int q[$]);
                 int found[$];
                 found = q.find(X) with (X == p::X);
                 return found.size();
             endfunction",
        ] {
            let source = format!(
                "package p; localparam int X = 5; {body} endpackage
                module Top; endmodule"
            );
            assert_eq!(scope_analyses(&source), 2, "{body}");
        }
    }

    #[test]
    fn independent_discovery_translates_array_elements_and_preserves_nominal_identity() {
        let source = crate::ParsedSource::parse(
            "module Narrow(input logic [2:0] n); endmodule
             module Wide(input logic [12:0] w, input logic [12:0] u[1:4]); endmodule
             module Nominal; typedef enum bit {A, B} kind; kind k; endmodule",
            Path::new("fork.sv"),
        )
        .unwrap();
        let packages = crate::ParsedSource::analyze_packages(&[&source]).unwrap();
        assert!(packages.independent_modules());
        let analyze = |design: &mut Design, name: &str| {
            source
                .analyze_module(
                    name,
                    &HashMap::default(),
                    &[],
                    &[],
                    source.module_interfaces(),
                    &packages,
                    design,
                )
                .unwrap()
        };
        let mut design = packages.design();
        let narrow = design.independent(|d| Some(analyze(d, "Narrow"))).unwrap();
        let wide = design.independent(|d| Some(analyze(d, "Wide"))).unwrap();
        let narrow = design.accept_independent(narrow).unwrap();
        let wide = design.accept_independent(wide).unwrap();
        let id = |ir: &crate::ir::Ir, n: usize| {
            ir.modules()[0].ports()[n].r#type().semantic_type().unwrap()
        };
        assert_ne!(id(&narrow, 0), id(&wide, 0));
        let semantic_types::TyData::Array { element, .. } = design.types.data(id(&wide, 1)) else {
            panic!("expected fixed array");
        };
        assert_eq!(*element, id(&wide, 0));
        assert!(
            design
                .independent(|d| Some(analyze(d, "Nominal")))
                .is_none()
        );
        let later = design.independent(|d| Some(analyze(d, "Wide"))).unwrap();
        analyze(&mut design, "Nominal");
        assert!(design.accept_independent(later).is_none());
    }

    #[test]
    fn package_and_module_select_calls_have_distinct_sites() {
        let source = r#"
            package common;
                int count;
                function automatic int draw(); count++; return count; endfunction
            endpackage
            package p;
                function automatic bit pick(input bit [7:0] x);
                    return x[common::draw()];
                endfunction
            endpackage
            module Top(input bit [7:0] x, output bit y);
                import p::*;
                function automatic bit local_pick(input bit [7:0] x);
                    return x[common::draw()];
                endfunction
                assign y = pick(x) ^ local_pick(x);
            endmodule
        "#;
        let path = Path::new("package_module_sites.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        for analyzed in [
            Source::from_syntax(&tree).unwrap(),
            Source::from_syntax_module_with_parameter_overrides(&tree, "Top", &ConstEnv::default())
                .unwrap(),
        ] {
            let module = &analyzed.modules[0];
            let mut indices = Vec::new();
            for name in ["p::pick", "local_pick"] {
                let function = module.subroutines.iter().find(|f| f.name == name).unwrap();
                let [Stmt::Return(Some(Expr::Select { msb, lsb, .. }))] = function.body.as_slice()
                else {
                    panic!("unexpected function body: {:?}", function.body);
                };
                assert_eq!(msb, lsb);
                indices.push(msb.clone());
            }
            assert_ne!(
                indices[0], indices[1],
                "different source calls must not be deduplicated"
            );
        }
    }

    #[test]
    fn effectful_select_calls_have_distinct_sites_across_packages_and_units() {
        let source = r#"
            package common;
                int count;
                function automatic int draw();
                    count++;
                    return count;
                endfunction
            endpackage
            package p;
                function automatic bit pick(input bit [7:0] x);
                    return x[common::draw()];
                endfunction
            endpackage
            package q;
                function automatic bit pick(input bit [7:0] x);
                    return x[common::draw()];
                endfunction
            endpackage
            function automatic bit pick(input bit [7:0] x);
                return x[common::draw()];
            endfunction
        "#;
        let path = Path::new("package_call_sites.sv");
        let tree = crate::source_tree::parse_source(source, path).unwrap();
        let tree = AnalysisContext::unspecialized(&tree);
        let packages = Packages::analyze(&[(&tree, path)]).unwrap();
        let scopes = [
            &packages.packages["p"].symbols,
            &packages.packages["q"].symbols,
            &packages.units[path].scope.as_ref().unwrap().symbols,
        ];
        let mut sites = HashSet::default();
        for symbols in scopes {
            let function = symbols
                .subroutines
                .iter()
                .find(|f| f.name.ends_with("::pick"))
                .unwrap();
            let [Stmt::Return(Some(Expr::Select { msb, lsb, .. }))] = function.body.as_slice()
            else {
                panic!("unexpected function body: {:?}", function.body);
            };
            assert_eq!(msb, lsb, "copies of one select index retain their identity");
            let ConstExpr::Function {
                site: Some(site), ..
            } = msb
            else {
                panic!("expected effectful index call: {msb:?}");
            };
            assert!(
                sites.insert(*site),
                "distinct source calls share site {site}"
            );
        }
    }
}
