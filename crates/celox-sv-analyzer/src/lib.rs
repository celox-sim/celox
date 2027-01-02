#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_types,
        reason = "thread-local counters and their cells exist only in unit tests; non-test library builds enforce the bans"
    )
)]
//! SystemVerilog analyzer for Celox.
//!
//! Native syntax and source storage belong to [`celox_sv_syntax`]. This crate
//! owns semantic binding, elaboration and analyzer IR over native syntax.
//! It does not depend on `celox` and must not know about SLT or SIR.

use std::path::Path;

use fxhash::FxHashMap as HashMap;
use thiserror::Error;

pub mod analyze;
mod assignment_view;
pub mod ast;
pub mod ir;
mod parsed;
pub use parsed::configuration::ConfigurationPlan;
pub mod procedural;
mod source_tree;
pub mod symbol;
pub mod syntax;
pub mod system_functions;
pub mod typecheck;

pub use ast::const_functions::{RuntimeConstantFunctions, RuntimeConstantTable};
/// The name an identifier denotes: an escaped identifier that is a simple
/// one, `\\foo `, denotes `foo` (IEEE 1800-2023 5.6.1).
pub use ast::instances::normalize_identifier;
pub use ast::interfaces::{
    InterfaceMemberPath, InterfaceMemberPaths, NativeInterfacePlan, plan_interfaces,
    plan_interfaces_of_first_modules, plan_interfaces_with_member_paths,
};
pub use ast::interfaces::{
    InterfacePrototype, interface_prototypes, interface_prototypes_for,
    interface_prototypes_from_parsed, interface_prototypes_with_options,
};
pub use ast::packages::{Design, Packages, RefPortTypeError};
pub use ast::virtual_interfaces::{
    VirtualInterface, VirtualInterfaceDeclaration, VirtualInterfaceMember, VirtualInterfaceSignal,
    VirtualInterfaces,
};
pub use ast::{ModuleInterface, ModuleInterfaces};
pub use ir::Ir;
pub use parsed::ParsedSource;

/// Internal marker used to defer division-by-zero state handling until the
/// simulator's two-state/four-state mode is known.
pub const DIV_ZERO_UNKNOWN_LITERAL: &str = "$celox_div_zero_unknown";

/// The variable, which no source declares, that is one while `$assertoff`
/// has stopped the assertions of the design (IEEE 1800-2023 20.11). The
/// assertions of a process read it, but no expression of its source does.
pub const ASSERTIONS_OFF: &str = "%assertions_off";

/// The package, which no source declares, of [`ASSERTIONS_OFF`]. Its
/// variable is simulator state rather than a variable of the design: any
/// process may write it, so it has no driver restrictions.
pub const ASSERTION_CONTROL_PACKAGE: &str = "$assertion_control";

/// Language compatibility checks and implementation-defined timing defaults.
#[derive(Debug, Clone, Default)]
pub struct AnalysisOptions {
    pub allow_mixed_timescales: bool,
    /// Use the first of several declarations of a module of one name and
    /// ignore the others, instead of rejecting the design. Off by default;
    /// see the `duplicate_module` diagnostic.
    pub first_duplicate_module: bool,
    /// Compatibility mode: return zero for every empty array reduction,
    /// rather than the product/bitwise-AND identity. Disabled by default.
    pub legacy_empty_reductions: bool,
    /// The selected top is a module the frontend generated to instantiate
    /// several top-level modules (IEEE 1800-2023 23.3.1), see
    /// `celox_frontend_sv::top_level_root_source`. It stands for `$root`.
    pub generated_root: bool,
    /// An explicitly selected configuration for this elaboration (33.4).
    pub configuration: Option<std::sync::Arc<ConfigurationPlan>>,
    /// Treat a variable that only several `always @*` blocks write, each
    /// before it reads it, and that nothing else reads, as a temporary of
    /// each block, instead of a variable whose writes wake the other blocks
    /// (IEEE 1800-2023 9.4.2.2). Off by default; see the
    /// `shared_always_temporary` compatibility opt-in.
    pub shared_always_temporaries: bool,
    /// Default unit/precision exponents; precision also bounds global resolution.
    pub default_timescale: Option<(i32, i32)>,
    /// The virtual interfaces of the design (IEEE 1800-2023 25.9), which the
    /// frontend provides when the design declares virtual interface types.
    pub virtual_interfaces: Option<std::sync::Arc<ast::virtual_interfaces::VirtualInterfaces>>,
    /// A file to which the frontend appends the recursive call cycles of
    /// each module it lowers, a diagnostic that changes no lowering.
    pub recursion_report: Option<std::sync::Arc<std::path::Path>>,
    /// Lower every subroutine that can be into a SIR function unit and call
    /// it, instead of inlining it at each call. A test switch: designs keep
    /// inlining unless it is set, and no subroutine that cannot be lowered
    /// so is rejected for it.
    pub force_out_of_line_calls: bool,
    /// A file to which the frontend appends the next-state form of each
    /// module's `always_ff` processes, a diagnostic: the form is lowered
    /// and checked beside the units that run, which it leaves unchanged.
    pub ff_next_state_report: Option<std::sync::Arc<std::path::Path>>,
    /// A file to which the analysis reports the functions constant
    /// evaluation uses that its scan of constant calls did not find, a
    /// cross-check of the scan: all functions are lowered for constant
    /// evaluation, as without it, and such a call is reported instead of
    /// stopping with an internal error.
    pub constant_call_check: Option<std::sync::Arc<std::path::Path>>,
    /// Lower every function for constant evaluation, as without the scan of
    /// the constant calls of the sources. The frontend analyzes a design so
    /// again when its analysis with the scan fails, in case the scan missed
    /// a function a constant expression calls.
    pub lower_all_constant_functions: bool,
    /// A test switch: the scan of the constant calls leaves out the
    /// functions of this name. A constant expression that calls one fails
    /// the analysis, as in a release build, instead of stopping it with an
    /// internal error as debug builds do.
    pub constant_call_scan_miss: Option<std::sync::Arc<str>>,
    /// Keep eligible register updates in the combinational dataflow graph
    /// until the frontend schedules their edge evaluations.
    pub ff_next_state: bool,
}

/// Errors reported by the SystemVerilog analyzer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnalyzerError {
    #[error("a union cannot be the target of an assignment pattern (IEEE 1800-2023 10.9)")]
    UnionAssignmentPattern,
    #[error("recursive specialization of class `{0}` during class body discovery")]
    RecursiveClassSpecialization(String),
    /// Diagnostics discovered before a later analysis failure.
    #[error("{error}")]
    WithWarnings {
        #[source]
        error: Box<AnalyzerError>,
        warnings: Vec<ir::AnalyzerWarning>,
    },
    /// Source span where the error occurred.
    #[error("{error}")]
    WithLocation {
        #[source]
        error: Box<AnalyzerError>,
        location: ir::SourceSpan,
    },
    #[error("SystemVerilog parse error: {0}")]
    Parse(String),
    #[error("Unsupported SystemVerilog construct: {0}")]
    Unsupported(String),
    /// IEEE 1800-2023 §20.11 elaboration-time `$fatal` or `$error` failure.
    #[error("{}", format_elaboration_error(.diagnostic, .additional))]
    Elaboration {
        diagnostic: Box<ir::ElaborationDiagnostic>,
        additional: Vec<ir::ElaborationDiagnostic>,
    },
    /// Invalid arguments to an elaboration system task (IEEE 1800-2023 20.11).
    #[error("invalid {task} elaboration system task: {detail}")]
    InvalidElaborationTask { task: &'static str, detail: String },
    /// A use excluded by the rules for specify parameters (IEEE 1800-2023 6.20.5).
    #[error("specparam `{name}` {reason} (IEEE 1800-2023 6.20.5)")]
    InvalidSpecparamUse { name: String, reason: &'static str },
    #[error("invalid module path terminal `{name}`: {reason} (IEEE 1800-2023 30.4.1)")]
    InvalidModulePathTerminal { name: String, reason: &'static str },
    /// IEEE 1800-2023 Table 10-1: a procedural assignment needs a variable.
    #[error("procedural assignment to net `{name}`")]
    ProceduralNetAssignment { name: String },
    /// Multiple procedural or continuous drivers write the same variable
    /// (IEEE 1800-2023 6.5, 9.2.2.2).
    #[error("multiple variable drivers for `{signal}`{detail}")]
    MultipleVariableDrivers { signal: String, detail: String },
    /// A constant class property is written only by the initializer of its
    /// declaration or, without one, in the constructor of its class
    /// (IEEE 1800-2023 8.19).
    #[error("assignment to const class property `{owner}::{name}`")]
    ConstPropertyAssignment { owner: String, name: String },
    /// A covergroup declaration or a use of a covergroup that the standard
    /// makes illegal (IEEE 1800-2023 clause 19); the text names the rule and
    /// its clause.
    #[error("invalid covergroup: {0}")]
    InvalidCovergroup(String),
    /// A clocking block declaration or a use of a clocking block that the
    /// standard makes illegal (IEEE 1800-2023 clause 14); the text names the
    /// rule and its clause.
    #[error("invalid clocking block: {0}")]
    InvalidClocking(String),
    /// A bind directive the standard makes illegal (IEEE 1800-2023 23.11);
    /// the text names the rule.
    #[error("invalid bind directive: {0}")]
    InvalidBind(String),
    #[error("Invalid SystemVerilog configuration: {0}")]
    InvalidConfiguration(String),
    /// An embedded covergroup variable is assigned only in the `new` method
    /// of the class that declares the covergroup (IEEE 1800-2023 19.4).
    #[error(
        "assignment to embedded covergroup `{owner}::{name}` outside the constructor of `{owner}` (IEEE 1800-2023 19.4)"
    )]
    CovergroupAssignment { owner: String, name: String },
    /// A class member is inaccessible from the lexical scope (IEEE 1800-2023 8.18).
    #[error("{visibility} class member `{owner}::{name}` is not accessible from this scope")]
    InaccessibleClassMember {
        owner: String,
        name: String,
        visibility: &'static str,
    },
    /// A dotted name whose first component names no variable or interface
    /// of the scope: a hierarchical name (IEEE 1800-2023 23.6) that the
    /// caller did not resolve to a signal of another instance.
    #[error("unresolved hierarchical reference `{path}`")]
    HierarchicalReference {
        path: String,
        /// The components of the name, each an identifier as declarations
        /// spell it (an escaped one normalized), with a constant index of an
        /// instance array element: `path` split without splitting an
        /// escaped identifier.
        components: Vec<String>,
        /// The interface instance whose body has the name, which the
        /// instance's parent then resolves (23.8).
        interface: Option<Box<InterfaceBodyScope>>,
    },
    /// A call through a virtual interface of a task or function of
    /// interface `interface` whose body names objects it does not declare
    /// (IEEE 1800-2023 23.8): each instance finds them from its parent, so
    /// the subroutine is built once the hierarchy is elaborated and the
    /// caller supplies them (see [`Design::resolve_virtual_interface_outward`]).
    /// The scope that makes the call is analyzed again then.
    #[error(
        "call of a task or function of interface `{interface}` through a virtual interface before the hierarchy is elaborated"
    )]
    VirtualInterfaceOutward { interface: String },
    /// A delay, event control or wait statement in a function, an
    /// `always_comb` or an `always_ff` body (IEEE 1800-2023 9.2.2.2,
    /// 9.2.2.4, 13.4).
    #[error("{construct} in {context}: only `initial` and `always` processes may suspend")]
    TimingControlOutsideProcess {
        construct: &'static str,
        context: &'static str,
    },
    /// A memory file read by `$readmemh` or `$readmemb` is missing or invalid.
    #[error("Invalid memory file input: {0}")]
    MemoryFile(String),
    #[error("Duplicate module declaration: {name}")]
    DuplicateModule { name: String },
    #[error("Duplicate package declaration: {name}")]
    DuplicatePackage { name: String },
    #[error("Duplicate modport declaration in interface `{interface}`: {name}")]
    DuplicateModport { interface: String, name: String },
    #[error("Duplicate declaration in interface `{interface}`: {name}")]
    DuplicateInterfaceItem { interface: String, name: String },
    #[error("Interface `{interface}` has no parameter `{name}`")]
    UnknownInterfaceParameter { interface: String, name: String },
    #[error("Parameter `{name}` of interface `{interface}` is overridden more than once")]
    DuplicateInterfaceParameterOverride { interface: String, name: String },
    #[error("Modport `{modport}` of interface `{interface}` lists `{name}` more than once")]
    DuplicateModportItem {
        interface: String,
        modport: String,
        name: String,
    },
    #[error(
        "Modport `{modport}` of interface `{interface}` names `{name}`, which is not {expected}"
    )]
    UnknownModportItem {
        interface: String,
        modport: String,
        name: String,
        expected: &'static str,
    },
    #[error("Duplicate port declaration in module `{module}`: {name}")]
    DuplicatePort { module: String, name: String },
    #[error("Duplicate parameter declaration in module `{module}`: {name}")]
    DuplicateParameter { module: String, name: String },
    #[error("Duplicate instance declaration in module `{module}`: {name}")]
    DuplicateInstance { module: String, name: String },
    #[error("Generate block `{name}` in module `{module}` has the name of another declaration")]
    DuplicateGenerateScope { module: String, name: String },
    /// A package scope or an import names a package that is not declared.
    #[error("unknown package `{name}`")]
    UnknownPackage { name: String },
    /// `p::x`, or `import p::x;`, where package `p` declares no `x`.
    #[error("package `{package}` has no item `{name}`")]
    UnknownPackageItem { package: String, name: String },
    /// An import that IEEE 1800-2023 26.3 makes illegal, or a reference that
    /// matches names of two wildcard-imported packages.
    #[error("import of `{name}`: {detail}")]
    ImportConflict { name: String, detail: String },
    /// Packages that import or refer to each other.
    #[error("package `{name}` depends on itself")]
    PackageCycle { name: String },
    /// A parameter whose value depends on itself, directly or through other
    /// parameters, which no constant value satisfies (IEEE 1800-2023
    /// 6.20.2).
    #[error("parameter `{name}` depends on its own value")]
    CircularParameter { name: String },
    #[error(
        "module `{module}` requires an override for parameter `{name}` (IEEE 1800-2023 6.20.1)"
    )]
    MissingModuleParameter { module: String, name: String },
    #[error("unknown top-level parameter override `{name}`")]
    UnknownParameterOverride { name: String },
    #[error("localparam override `{name}`")]
    LocalParameterOverride { name: String },
    /// A name that nothing in the design declares (IEEE 1800-2023 6.18).
    #[error("`{name}` is not declared: {context}")]
    UndeclaredIdentifier { name: String, context: String },
    /// A variable or net read where a constant expression is required,
    /// such as a bound of a part-select (IEEE 1800-2023 11.5.1) or the
    /// value of a parameter (6.20.2).
    #[error("{construct} reads `{name}`, which is not a constant")]
    NonConstantExpression { construct: String, name: String },
    /// A method of an object called where a constant expression is
    /// required, such as a bound of a part-select (IEEE 1800-2023 11.5.1):
    /// a method of an object is no constant function (13.4.3).
    #[error("{construct} calls `{name}`, a method of an object, which is not a constant function")]
    NonConstantMethodCall { construct: String, name: String },
    /// A member of an interface instance array named without an element
    /// selection, or with a selection that is not a constant expression:
    /// a hierarchical name selects an instance with a constant expression,
    /// and the selection is required when the array name is not the last
    /// component of the name (IEEE 1800-2023 23.6).
    #[error("{detail}")]
    InvalidInterfaceSelection { detail: String },
    /// A `$name` call that is not a system task or function Celox knows.
    #[error("unknown system task or function `{name}`")]
    UnknownSystemTf { name: String },
    /// A call of a system task or function that is not valid where it is,
    /// such as a task used as a value or a wrong number of arguments.
    #[error("invalid call of `{name}`: {detail}")]
    InvalidSystemTfCall { name: String, detail: String },
    /// An unpacked array assigned, passed as a subroutine argument, connected
    /// to a port, or used as an assignment pattern item where its type is not
    /// assignment compatible with the target array (IEEE 1800-2023 7.6, 10.8).
    #[error(
        "{context}: an unpacked array of type `{actual}` is not assignment compatible with `{target}`"
    )]
    IncompatibleUnpackedArray {
        context: String,
        actual: String,
        target: String,
    },
    /// A value that is not an unpacked array where an unpacked array of type
    /// `target` is expected, such as a scalar item of an assignment pattern
    /// level that selects subarrays (IEEE 1800-2023 10.9.1, 7.6).
    #[error(
        "{context}: a value that is not an unpacked array is not assignment compatible with `{target}`"
    )]
    NotUnpackedArray { context: String, target: String },
    /// A value of type `actual` given to a place of type `target` that it is
    /// not assignment compatible with (IEEE 1800-2023 6.22.3, 10.8).
    #[error("{context}: a value of type `{actual}` is not assignment compatible with `{target}`")]
    IncompatibleAssignment {
        context: String,
        actual: String,
        target: String,
    },
    /// A handle of class `actual` assigned to a variable of class `target`
    /// that `actual` neither derives from nor implements; only `$cast` may
    /// assign it (IEEE 1800-2023 8.16, 8.26.5).
    #[error(
        "{context}: a handle of class `{actual}` is not assignment compatible with class `{target}`"
    )]
    IncompatibleClassHandle {
        context: String,
        actual: String,
        target: String,
    },
    /// A value of a type other than a class handle or `null` assigned to a
    /// variable of class `target` (IEEE 1800-2023 8.16).
    #[error("{context}: a value of type `{actual}` is no handle of class `{target}`")]
    NotClassHandle {
        context: String,
        actual: String,
        target: String,
    },
    /// A value assigned to or compared with a virtual interface that is not
    /// `null`, a virtual interface or an interface instance of its type
    /// (IEEE 1800-2023 25.9).
    #[error("{context}: {actual} is not assignment compatible with `{target}`")]
    IncompatibleVirtualInterface {
        context: String,
        actual: String,
        target: String,
    },
    /// An assignment to a member that the modport of an interface
    /// lists as an input (IEEE 1800-2023 25.5, 23.3.3.4).
    #[error("assignment to `{member}`, an input of `{target}`")]
    InputModportAssignment { member: String, target: String },
    /// `posedge`, `negedge` or `edge` of a real expression, which has no
    /// least significant bit to judge the edge on (IEEE 1800-2023 6.12).
    #[error("`{edge}` of a real expression: edge event controls do not apply to reals")]
    RealEdgeEvent { edge: &'static str },
    /// An item a program shall not contain: an `always` procedure, or a
    /// declaration or instance of a module, interface or program (IEEE
    /// 1800-2023 24.3).
    #[error("{item} in program `{program}`: a program shall not contain it (IEEE 1800-2023 24.3)")]
    IllegalProgramItem { program: String, item: String },
    /// An interface class that inherits parameters or typedefs named `name`
    /// from two different interface classes or specializations without
    /// declaring its own `name` (IEEE 1800-2023 8.26.6.2, 8.26.6.3).
    #[error(
        "interface class `{class}` inherits `{name}` from both `{first}` and `{second}` and must declare its own `{name}`"
    )]
    ConflictingInterfaceClassDeclaration {
        class: String,
        name: String,
        first: String,
        second: String,
    },
    /// The unadorned name of a parameterized class as the prefix of `::`
    /// outside the class and its out-of-block methods, where a
    /// specialization such as `C#()` is required (IEEE 1800-2023 8.25.1).
    #[error(
        "`{class}::` outside class `{class}`: a parameterized class needs a specialization such as `{class}#()::`"
    )]
    UnspecializedClassScope { class: String },
    /// A parameter value assignment of a class names a parameter that the
    /// parameter port list of the class does not declare, or declares local
    /// (IEEE 1800-2023 8.25).
    #[error("class `{class}` has no parameter `{name}` that a specialization may assign")]
    UnknownClassParameter { class: String, name: String },
    /// A member select through a handle names nothing that the class, its
    /// bases or the interface classes it implements declare (IEEE 1800-2023
    /// 8.5).
    #[error("no member named `{name}` in class `{class}`")]
    UnknownClassMember { class: String, name: String },
    /// A `ref` or `const ref` formal bound to an actual, or used in a way,
    /// that IEEE 1800-2023 13.5.2 forbids.
    /// A use of a `chandle` that IEEE 1800-2023 6.14 does not allow.
    #[error("chandle: {detail} (IEEE 1800-2023 6.14)")]
    IllegalChandleUse { detail: String },
    #[error("ref argument `{argument}` of `{subroutine}`: {detail}")]
    InvalidRefArgument {
        subroutine: String,
        argument: String,
        detail: String,
    },
    /// A write through Celox's read-only `const ref` port extension.
    #[error("const ref port `{port}` of `{module}` cannot be written")]
    ConstRefPortAssignment { module: String, port: String },
    /// Actuals that cannot be bound to the formals of a task or function:
    /// a name it has no formal for, a formal bound twice, too many actuals,
    /// a positional actual after a named one (IEEE 1800-2023 13.5.4), or
    /// none for a formal without a default (13.5.3).
    #[error("arguments of `{subroutine}`: {detail}")]
    InvalidCallArguments { subroutine: String, detail: String },
    /// A DPI export declaration that IEEE 1800-2023 35.7 forbids.
    #[error("DPI-C export of `{name}`: {detail}")]
    InvalidDpiExport { name: String, detail: String },
    /// A streaming concatenation that IEEE 1800-2023 11.4.14 forbids, such
    /// as one wider than its fixed-size target.
    #[error("streaming concatenation: {0} (IEEE 1800-2023 11.4.14)")]
    InvalidStream(String),
    /// A cast that IEEE 1800-2023 6.24 forbids, such as a bit-stream cast
    /// between types of different sizes.
    #[error("cast: {0} (IEEE 1800-2023 6.24)")]
    InvalidCast(String),
    /// A replication that IEEE 1800-2023 11.4.12.1 forbids, such as one of
    /// zero copies alone in a concatenation.
    #[error("replication: {0} (IEEE 1800-2023 11.4.12.1)")]
    InvalidReplication(String),
    /// An operand of a type that the operator does not take, such as a real
    /// operand of a wildcard equality or a concatenation, which take
    /// integral ones (IEEE 1800-2023 11.3, Table 11-1).
    #[error("operator `{operator}` takes no {operand} operand (IEEE 1800-2023 11.3)")]
    IllegalOperand {
        operator: String,
        operand: &'static str,
    },
    /// A net declared with a data type that is not integral or an unpacked
    /// aggregate of such, such as a `string` or a class (IEEE 1800-2023
    /// 6.7.1).
    #[error(
        "net `{name}` of {data_type}: a net shall have an integral type (IEEE 1800-2023 6.7.1)"
    )]
    IllegalNetDataType {
        name: String,
        data_type: &'static str,
    },
    /// A `defparam` assignment that IEEE 1800-2023 23.10.1 or 6.20.3
    /// forbids, such as one out of the generate block it is in.
    #[error("defparam: {0}")]
    InvalidDefparam(String),
    /// An enumeration declaration that IEEE 1800-2023 6.19 forbids, such
    /// as one whose base type is not an integer type or that gives two
    /// members the same value.
    #[error("enumeration: {0} (IEEE 1800-2023 6.19)")]
    InvalidEnumeration(String),
}

/// The interface instance in whose body a hierarchical name was written:
/// the scope that IEEE 1800-2023 23.8 starts its upward search from, in
/// the parent that instantiates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceBodyScope {
    /// The instance as the parent names it, with the generate scopes that
    /// hold it and the index of an element of an instance array, such as
    /// `g[1].u` or `bfm[2]`.
    pub handle: String,
    /// The generate blocks that hold the instance, outermost first, each as
    /// a hierarchical name spells it (`g[1]`). An escaped block name may
    /// contain `.` (IEEE 1800-2023 5.6.1), so these are not `handle` split.
    pub blocks: Vec<String>,
    /// The interface the instance is of.
    pub interface: String,
}

impl InterfaceBodyScope {
    /// A call in a generated interface is resolved in the scope that
    /// instantiated it. Distinguish its spelling from the same call in
    /// the host or in another interface (23.8).
    pub fn call_key(handle: &str, path: &str) -> String {
        format!("{path} (from interface {handle})")
    }
}

impl miette::Diagnostic for AnalyzerError {}

/// Roadmap issue for the SystemVerilog frontend, used for rejections that have
/// no dedicated tracking issue.
pub const SV_FRONTEND_TRACKING_ISSUE: u32 = 88;

/// Dedicated tracking issues, keyed by the leading text of the construct name
/// carried by [`AnalyzerError::Unsupported`].
const UNSUPPORTED_CONSTRUCT_ISSUES: &[(&str, u32)] = &[
    ("non-ANSI port expressions", 1953),
    ("ref port", 427),
    (
        "unpacked struct, union, or unsupported packed struct member",
        440,
    ),
    ("wildcard port connection", 442),
    ("delayed continuous assignment", 444),
    ("duplicate internal signal", 445),
    ("streaming concatenation", 447),
    ("loop-generate unroll limit exceeded", 448),
    ("genvar update operator", 455),
    ("gate primitive instantiation", 457),
    ("undriven net declaration", 460),
    ("non-integer module parameter override", 461),
    ("nonconstant module parameter override", 461),
    ("package net", 1146),
    // The umbrella of what is left of clause 19: every construct name that
    // starts with `covergroup`. A more specific entry goes before it.
    ("covergroup", 4294),
];

impl AnalyzerError {
    pub(crate) fn with_warnings(self, found: Vec<ir::AnalyzerWarning>) -> Self {
        if found.is_empty() {
            return self;
        }
        match self {
            Self::WithWarnings {
                error,
                mut warnings,
            } => {
                ast::warnings::append(&mut warnings, found);
                Self::WithWarnings { error, warnings }
            }
            error => Self::WithWarnings {
                error: Box::new(error),
                warnings: found,
            },
        }
    }

    /// Attach a source location if one is not already present.
    pub fn with_location(self, location: Option<ir::SourceSpan>) -> Self {
        let Some(location) = location else {
            return self;
        };
        if self.location().is_some() {
            return self;
        }
        match self {
            Self::WithWarnings { error, warnings } => Self::WithWarnings {
                error: Box::new(error.with_location(Some(location))),
                warnings,
            },
            error => Self::WithLocation {
                error: Box::new(error),
                location,
            },
        }
    }

    /// Source location attached to this error, if any.
    pub fn location(&self) -> Option<&ir::SourceSpan> {
        match self {
            Self::WithLocation { location, .. } => Some(location),
            Self::WithWarnings { error, .. } => error.location(),
            _ => None,
        }
    }

    /// Unpack the underlying error together with its optional source location
    /// and retained warnings.
    pub fn into_parts(self) -> (Self, Option<ir::SourceSpan>, Vec<ir::AnalyzerWarning>) {
        match self {
            Self::WithWarnings { error, warnings } => {
                let (inner, location, mut inner_warnings) = error.into_parts();
                ast::warnings::append(&mut inner_warnings, warnings);
                (inner, location, inner_warnings)
            }
            Self::WithLocation { error, location } => {
                let (inner, inner_location, warnings) = error.into_parts();
                (inner, inner_location.or(Some(location)), warnings)
            }
            error => (error, None, Vec::new()),
        }
    }

    /// Transform the underlying source error while preserving any attached
    /// source location and retained warnings.
    pub(crate) fn map_source(self, f: impl FnOnce(Self) -> Self) -> Self {
        let (inner, location, warnings) = self.into_parts();
        f(inner).with_location(location).with_warnings(warnings)
    }

    /// Diagnostics retained when semantic analysis failed.
    pub fn warnings(&self) -> &[ir::AnalyzerWarning] {
        match self {
            Self::WithWarnings { warnings, .. } => warnings,
            Self::WithLocation { error, .. } => error.warnings(),
            _ => &[],
        }
    }

    /// The underlying source error, as [`Self::into_error`] gives it.
    pub fn source_error(&self) -> &Self {
        match self {
            Self::WithWarnings { error, .. } | Self::WithLocation { error, .. } => {
                error.source_error()
            }
            error => error,
        }
    }

    /// Whether this rejects a construct Celox does not support, not an
    /// illegal design.
    pub fn is_unsupported(&self) -> bool {
        matches!(self.source_error(), Self::Unsupported(_))
    }

    /// Whether this failure came from an executed `$fatal` or `$error`
    /// elaboration system task (IEEE 1800-2023 20.11).
    pub fn is_elaboration_failure(&self) -> bool {
        matches!(self.source_error(), Self::Elaboration { .. })
    }

    /// Bind any `%m` placeholders in an elaboration failure (and any attached
    /// elaboration warnings/info) to concrete hierarchical instance path
    /// `instance_path`.
    pub fn bind_elaboration_instance_path(&mut self, instance_path: &str) {
        match self {
            Self::WithWarnings { error, warnings } => {
                error.bind_elaboration_instance_path(instance_path);
                for warning in warnings {
                    match warning {
                        ir::AnalyzerWarning::ElaborationWarning(diag)
                        | ir::AnalyzerWarning::ElaborationInfo(diag) => {
                            diag.bind_instance_path(instance_path);
                        }
                        _ => {}
                    }
                }
            }
            Self::WithLocation { error, .. } => {
                error.bind_elaboration_instance_path(instance_path);
            }
            Self::Elaboration {
                diagnostic,
                additional,
            } => {
                diagnostic.bind_instance_path(instance_path);
                for extra in additional {
                    extra.bind_instance_path(instance_path);
                }
            }
            _ => {}
        }
    }

    /// The underlying source error, without its separately reported diagnostics.
    pub fn into_error(self) -> Self {
        match self {
            Self::WithWarnings { error, .. } | Self::WithLocation { error, .. } => {
                error.into_error()
            }
            error => error,
        }
    }

    /// GitHub issue that tracks support for the construct this error rejects.
    pub fn tracking_issue(&self) -> u32 {
        match self {
            Self::WithWarnings { error, .. } | Self::WithLocation { error, .. } => {
                return error.tracking_issue();
            }
            _ => {}
        }
        let Self::Unsupported(construct) = self else {
            return SV_FRONTEND_TRACKING_ISSUE;
        };
        // A construct the parser rejects is named after its location,
        // `path:line:column: construct`.
        let construct = located(construct).unwrap_or(construct);
        UNSUPPORTED_CONSTRUCT_ISSUES
            .iter()
            .find(|(prefix, _)| construct.starts_with(prefix))
            .map_or(SV_FRONTEND_TRACKING_ISSUE, |&(_, issue)| issue)
    }
}

fn format_elaboration_error(
    diagnostic: &ir::ElaborationDiagnostic,
    additional: &[ir::ElaborationDiagnostic],
) -> String {
    let format_one = |diag: &ir::ElaborationDiagnostic| {
        let rendered = diag.render(None);
        if rendered.is_empty() {
            format!("elaboration {}", diag.severity.task_name())
        } else {
            format!("elaboration {}: {rendered}", diag.severity.task_name())
        }
    };
    let mut text = format_one(diagnostic);
    for extra in additional {
        text.push('\n');
        text.push_str(&format_one(extra));
    }
    text
}

/// What follows the first `": "` of `text` that comes right after
/// `<something>:<digits>:<digits>`, counting from the `": "` before it or
/// from the start of `text`, if one does: the text before it is taken as
/// the location `path:line:column` of a parser diagnostic. Each `": "` is
/// tried in turn, as a path may hold one itself (`C:\x: y.sv:12:1: …`).
fn located(text: &str) -> Option<&str> {
    let mut rest = text;
    while let Some(at) = rest.find(": ") {
        let (before, after) = (&rest[..at], &rest[at + 2..]);
        let mut fields = before.rsplitn(3, ':');
        let column = fields.next()?;
        let line = fields.next();
        let numeric =
            |field: &str| !field.is_empty() && field.bytes().all(|byte| byte.is_ascii_digit());
        if numeric(column) && line.is_some_and(numeric) && fields.next().is_some() {
            return Some(after);
        }
        rest = after;
    }
    None
}

/// Time declarations for synthetic foreign declaration files, preserving the
/// authored design's explicit/default settings and simulation precision.
/// Why a reference that names a variable of type `class`, a class handle
/// type, from outside the interface instance that holds it is rejected: a
/// covergroup declared in an interface is used only by the body of each
/// instance of the interface (IEEE 1800-2023 19.3, 25.3). `None` for any other
/// class.
pub fn interface_covergroup_reference(class: &str) -> Option<AnalyzerError> {
    ast::interface_covergroup_class(class).then(ast::interface_covergroup_outside)
}

/// [`interface_covergroup_reference`] for a reference to a value of type
/// `ty`, which may hold such handles in an array or an unpacked structure.
pub fn interface_covergroup_type_reference(ty: &ir::Type) -> Option<AnalyzerError> {
    ast::interface_covergroup_handles(ty).then(ast::interface_covergroup_outside)
}

pub fn generated_time_declarations(
    sources: &[(&str, &Path)],
    roots: Option<&[&str]>,
) -> Result<String, AnalyzerError> {
    ast::generated_time_declarations(sources, roots)
}

/// Generate timing declarations from already-parsed compilation units.
pub fn generated_time_declarations_from_parsed(
    parsed: &[&ParsedSource],
    roots: Option<&[&str]>,
    options: AnalysisOptions,
) -> Result<String, AnalyzerError> {
    ast::timescales::generated_source_declarations_from_parsed(parsed, roots, options)
}

/// Generate timing declarations using the selected compatibility policy.
pub fn generated_time_declarations_with_options(
    sources: &[(&str, &Path)],
    roots: Option<&[&str]>,
    options: AnalysisOptions,
) -> Result<String, AnalyzerError> {
    ast::timescales::generated_source_declarations(sources, roots, options)
}

/// Parse and analyze a SystemVerilog source string.
pub fn analyze_source(code: &str, path: &Path) -> Result<Ir, AnalyzerError> {
    let syntax_tree = source_tree::parse_source(code, path)?;
    let warnings = ast::warnings::source(&syntax_tree);
    collecting_warnings(warnings, || {
        if syntax_tree.declarations().all_units().any(|unit| {
            unit.kind == celox_sv_syntax::UnitKind::Interface
                && unit.port_style == celox_sv_syntax::PortStyle::Ansi
                && !unit.external
        }) {
            return analyze_interface_source(code, path, "", &HashMap::default());
        }
        let source = ast::Source::from_syntax(&syntax_tree)?;
        analyze::analyze_source(source)
    })
}

/// Parse and analyze a SystemVerilog source with parameter overrides applied
/// to one module before generate elaboration.
pub fn analyze_source_with_module_parameter_overrides(
    code: &str,
    path: &Path,
    module_name: &str,
    parameter_overrides: &HashMap<String, i128>,
) -> Result<Ir, AnalyzerError> {
    let syntax_tree = source_tree::parse_source(code, path)?;
    let warnings = ast::warnings::source(&syntax_tree);
    collecting_warnings(warnings, || {
        if syntax_tree.declarations().all_units().any(|unit| {
            unit.kind == celox_sv_syntax::UnitKind::Interface
                && unit.port_style == celox_sv_syntax::PortStyle::Ansi
                && !unit.external
        }) {
            return analyze_interface_source(code, path, module_name, parameter_overrides);
        }
        let source = ast::Source::from_syntax_with_module_parameter_overrides(
            &syntax_tree,
            module_name,
            &ast::ConstEnv::from(parameter_overrides),
        )?;
        analyze::analyze_source(source)
    })
}

fn analyze_interface_source(
    code: &str,
    path: &Path,
    override_module: &str,
    overrides: &HashMap<String, i128>,
) -> Result<Ir, AnalyzerError> {
    let source = ParsedSource::parse(code, path)?;
    // Standalone analysis needs the same virtual interface declarations
    // as the hierarchy frontend to check handle operands (25.9).
    let mut options = AnalysisOptions::default();
    options.virtual_interfaces = VirtualInterfaces::declarations_of(&[], &[&source], &options)?;
    let packages = ParsedSource::analyze_packages_with_options(&[&source], None, options)?;
    let plan = packages.interface_plan.clone();
    let mut names = source
        .module_names()
        .iter()
        .filter(|name| {
            plan.modules.contains_key(*name)
                || !plan
                    .modules
                    .values()
                    .any(|binding| binding.original == **name)
        })
        .cloned()
        .collect::<Vec<_>>();
    names.extend(
        plan.modules
            .keys()
            .filter(|name| !source.module_names().contains(name))
            .cloned(),
    );
    let mut modules = Vec::new();
    let mut warnings = packages.warnings().to_vec();
    for name in names {
        let values = if name == override_module
            || plan
                .modules
                .get(&name)
                .is_some_and(|binding| binding.original == override_module)
        {
            overrides
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        if *value < 0 {
                            ir::ConstExpr::Unary {
                                op: ir::UnaryOp::Minus,
                                expr: Box::new(ir::ConstExpr::Literal(
                                    value.unsigned_abs().to_string(),
                                )),
                            }
                        } else {
                            ir::ConstExpr::Literal(value.to_string())
                        },
                    )
                })
                .collect()
        } else {
            HashMap::default()
        };
        let ir = source.analyze_module(
            &name,
            &values,
            &[],
            &[],
            &ModuleInterfaces::default(),
            &packages,
            &mut packages.design(),
        )?;
        modules.extend(ir.modules().iter().cloned());
        warnings.extend(ir.warnings().iter().cloned());
    }
    Ok(Ir::new(modules).with_warnings(warnings))
}

/// Publish diagnostics as owned result data, on either exit path.
fn collecting_warnings(
    warnings: Vec<ir::AnalyzerWarning>,
    analysis: impl FnOnce() -> Result<Ir, AnalyzerError>,
) -> Result<Ir, AnalyzerError> {
    finish_analysis(analysis(), warnings)
}

pub(crate) fn finish_analysis(
    result: Result<Ir, AnalyzerError>,
    warnings: Vec<ir::AnalyzerWarning>,
) -> Result<Ir, AnalyzerError> {
    match result {
        Ok(ir) => Ok(ir.with_warnings(warnings)),
        Err(error) => Err(error.with_warnings(warnings)),
    }
}

/// Return the module names declared in a SystemVerilog source without
/// performing semantic lowering of their bodies or port declarations.
pub fn source_module_names(code: &str, path: &Path) -> Result<Vec<String>, AnalyzerError> {
    let syntax_tree = source_tree::parse_source(code, path)?;
    ast::Source::module_names_from_syntax(&syntax_tree)
}

/// Return whether implicit nets are enabled when each module is declared.
#[doc(hidden)]
pub fn source_module_implicit_net_permissions(
    code: &str,
    path: &Path,
) -> Result<Vec<(String, bool)>, AnalyzerError> {
    syntax::source_module_implicit_net_permissions(code, path)
}

/// [`source_module_implicit_net_permissions`] of the modules a source
/// declares first; see [`syntax::source_first_module_implicit_net_permissions`].
pub fn source_first_module_implicit_net_permissions(
    code: &str,
    path: &Path,
    declared: &mut fxhash::FxHashSet<String>,
) -> Result<Vec<(String, bool)>, AnalyzerError> {
    syntax::source_first_module_implicit_net_permissions(code, path, declared)
}

/// Analyze only one module from a source file, applying its parameter
/// overrides before generate elaboration.
pub fn analyze_source_module_with_parameter_overrides(
    code: &str,
    path: &Path,
    module_name: &str,
    parameter_overrides: &HashMap<String, i128>,
) -> Result<Ir, AnalyzerError> {
    let syntax_tree = source_tree::parse_source(code, path)?;
    let warnings = ast::warnings::components(&syntax_tree)
        .remove(module_name)
        .unwrap_or_default();
    collecting_warnings(warnings, || {
        let source = ast::Source::from_syntax_module_with_parameter_overrides(
            &syntax_tree,
            module_name,
            &ast::ConstEnv::from(parameter_overrides),
        )?;
        analyze::analyze_source(source)
    })
}

/// Analyze only one module from a source file while preserving the literal
/// types of its parameter override expressions.
///
/// `interfaces` describes modules declared in other sources, so that
/// positional port and parameter connections to them can be resolved.
pub fn analyze_source_module_with_parameter_expr_overrides(
    code: &str,
    path: &Path,
    module_name: &str,
    parameter_overrides: &HashMap<String, ir::ConstExpr>,
    interfaces: &ModuleInterfaces,
) -> Result<Ir, AnalyzerError> {
    ParsedSource::parse(code, path)?.analyze_module_with_parameter_expr_overrides(
        module_name,
        parameter_overrides,
        interfaces,
    )
}

/// The positional interface (ports and overridable parameters) of every
/// module declared in a source, without analyzing the module bodies.
pub fn source_module_interfaces(
    code: &str,
    path: &Path,
) -> Result<ModuleInterfaces, AnalyzerError> {
    Ok(ParsedSource::parse(code, path)?.module_interfaces().clone())
}

#[cfg(test)]
mod tests;

/// Analyze the packages declared in `sources`, each once, after the packages
/// it depends on.
pub fn analyze_packages(sources: &[(&str, &Path)]) -> Result<Packages, AnalyzerError> {
    let parsed = ParsedSource::parse_units(sources, false)?;
    ParsedSource::analyze_packages(&parsed.iter().collect::<Vec<_>>())
}

/// Analyze one module of a source with parameter overrides applied before
/// generate elaboration. The module may use `packages`, which may be
/// declared in other sources.
pub fn analyze_source_module_with_packages(
    code: &str,
    path: &Path,
    module_name: &str,
    parameter_overrides: &HashMap<String, i128>,
    packages: &Packages,
    design: &mut Design,
) -> Result<Ir, AnalyzerError> {
    let overrides = parameter_overrides
        .iter()
        .map(|(name, value)| {
            let literal = ir::ConstExpr::Literal(value.unsigned_abs().to_string());
            let value = if *value < 0 {
                ir::ConstExpr::Unary {
                    op: ir::UnaryOp::Minus,
                    expr: Box::new(literal),
                }
            } else {
                literal
            };
            (name.clone(), value)
        })
        .collect();
    ParsedSource::parse(code, path)?.analyze_module(
        module_name,
        &overrides,
        &[],
        &[],
        &ModuleInterfaces::default(),
        packages,
        design,
    )
}
