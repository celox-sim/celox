//! Unbound declaration syntax. Names, types, dimensions and defaults retain
//! syntax and source origins; they have not acquired elaboration-time values.

use std::ops::Range;

use crate::Origin;

/// A range in [`crate::Declarations::tokens`], including intervening trivia.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TokenRange {
    pub start: usize,
    pub end: usize,
}

impl TokenRange {
    pub fn range(self) -> Range<usize> {
        self.start..self.end
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Name {
    /// Authored spelling, including an escaped identifier's leading backslash.
    pub spelling: String,
    pub origin: Origin,
}

impl Name {
    pub fn value(&self) -> &str {
        self.spelling.strip_prefix('\\').unwrap_or(&self.spelling)
    }
}

/// Stable expression handle in a declaration syntax arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ExprId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExprKind {
    MinTypMax {
        minimum: ExprId,
        typical: ExprId,
        maximum: ExprId,
    },
    Literal(String),
    Name(Name),
    Type(TypeId),
    Group(ExprId),
    Unary {
        operator: String,
        expression: ExprId,
        postfix: bool,
    },
    Binary {
        left: ExprId,
        operator: String,
        right: ExprId,
    },
    Conditional {
        condition: ExprId,
        then_expression: ExprId,
        else_expression: ExprId,
    },
    /// `expression matches pattern` in a conditional predicate
    /// (IEEE 1800-2023 12.6.2, 12.6.3).
    PatternMatch {
        expression: ExprId,
        pattern: Pattern,
    },
    /// Parenthesized assignment expression; distinct from a binary value op.
    Assignment {
        left: ExprId,
        operator: String,
        right: ExprId,
    },
    Tagged {
        member: Name,
        value: Option<ExprId>,
    },
    /// `new h`: a shallow copy of the object of handle `h` (8.12).
    Copy(ExprId),
    Member {
        expression: ExprId,
        separator: String,
        name: Name,
    },
    Call {
        expression: ExprId,
        arguments: Vec<Argument>,
    },
    /// Array manipulation method plus its iterator predicate (IEEE 1800-2023 7.12).
    /// The method expression retains optional iterator/index arguments.
    ArrayMethodWith {
        expression: ExprId,
        predicate: ExprId,
    },
    /// A constraint `foreach (array[variables]) body` (IEEE 1800-2023
    /// 18.5.8.1), one for each constraint of the body.
    ConstraintForeach {
        array: ExprId,
        variables: Vec<Option<Name>>,
        body: ExprId,
    },
    /// A soft constraint `soft expression` (IEEE 1800-2023 18.5.13), also
    /// one a guard or an implication makes conditional: the guard is part
    /// of `expression`.
    SoftConstraint {
        expression: ExprId,
    },
    /// `disable soft variable` (IEEE 1800-2023 18.5.13.2), under a guard or
    /// an implication while `condition` holds.
    DisableSoft {
        variable: ExprId,
        condition: Option<ExprId>,
    },
    /// `solve before before after` (IEEE 1800-2023 18.5.9): an order in
    /// which to choose the values of random variables, which leaves the
    /// solutions as they are.
    SolveBefore {
        before: Vec<ExprId>,
        after: Vec<ExprId>,
    },
    /// Per-call class constraints (IEEE 1800-2023 18.7).
    RandomizeWith {
        expression: ExprId,
        constraints: Option<Vec<ExprId>>,
        /// The identifier list of a restricted constraint block, `with
        /// (x, y) {...}`: only names that begin with one of them resolve
        /// into the object's class.
        restricted: Option<Vec<Name>>,
    },
    Parameterized {
        expression: ExprId,
        arguments: Vec<Argument>,
    },
    Select {
        expression: ExprId,
        dimension: Box<Dimension>,
    },
    Cast {
        target: ExprId,
        expression: ExprId,
    },
    Concatenation(Vec<ExprId>),
    Replication {
        count: ExprId,
        expressions: Vec<ExprId>,
    },
    Pattern {
        target: Option<ExprId>,
        items: Vec<PatternItem>,
    },
    Set(Vec<Dimension>),
    /// `unique { items }` of a constraint (IEEE 1800-2023 18.5.4): its
    /// members take pairwise different values.
    Unique(Vec<Dimension>),
    /// `expression dist { items }` of a constraint (IEEE 1800-2023 18.5.3).
    Dist {
        expression: ExprId,
        items: Vec<DistItem>,
    },
    Streaming {
        operator: String,
        slice: Option<ExprId>,
        expressions: Vec<ExprId>,
    },
    StreamSelect {
        expression: ExprId,
        dimension: Box<Dimension>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Argument {
    pub name: Option<Name>,
    pub value: Option<ExprId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PatternItem {
    pub key: Option<ExprId>,
    pub value: ExprId,
}

/// An item of a distribution (IEEE 1800-2023 18.5.3): a value or a range,
/// and its weight, `:= 1` without one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DistItem {
    pub value: Dimension,
    pub weight: Option<DistWeight>,
}

/// The weight of a distribution item: `:= value` for each value of a range,
/// or `:/ value` for the range as a whole.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DistWeight {
    pub per_range: bool,
    pub value: ExprId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dimension {
    pub kind: DimensionKind,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DimensionKind {
    Unsized,
    Index(ExprId),
    Range {
        left: ExprId,
        right: ExprId,
    },
    Indexed {
        base: ExprId,
        operator: String,
        width: ExprId,
    },
    Queue(Option<ExprId>),
    Wildcard,
}

/// Stable type handle in a declaration syntax arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TypeId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DataType {
    pub kind: DataTypeKind,
    pub signed: Option<bool>,
    pub packed_dimensions: Vec<Dimension>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataTypeKind {
    Implicit,
    Builtin(String),
    Named(Vec<TypeSegment>),
    Interface {
        name: Option<Name>,
        modport: Option<Name>,
    },
    VirtualInterface {
        name: Name,
        arguments: Option<Vec<Argument>>,
        modport: Option<Name>,
    },
    TypeOf(ExprId),
    Struct {
        union: bool,
        soft: bool,
        tagged: bool,
        packed: bool,
        fields: Vec<Field>,
    },
    Enum {
        base: Option<TypeId>,
        items: Vec<EnumItem>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeSegment {
    pub name: Name,
    pub arguments: Option<Vec<Argument>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RandomQualifier {
    Rand,
    Randc,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    pub name: Name,
    pub data_type: TypeId,
    pub random: Option<RandomQualifier>,
    pub dimensions: Vec<Dimension>,
    pub default: Option<ExprId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumItem {
    pub name: Name,
    pub dimensions: Vec<Dimension>,
    pub value: Option<ExprId>,
}

/// Stable identity of a native parameter, independent of source positions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ParameterId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Parameter {
    pub id: ParameterId,
    pub name: Name,
    pub local: bool,
    pub kind: ParameterKind,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ParameterKind {
    Type {
        default: Option<TypeId>,
    },
    Value {
        data_type: TypeId,
        dimensions: Vec<Dimension>,
        default: Option<ExprId>,
    },
}

/// Stable handle for authored `assign` syntax. Its enclosing body scope
/// determines whether it is continuous or procedural assignment.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct AssignId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DriveStrength {
    pub first: String,
    pub second: String,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssignmentDelay {
    pub values: Vec<ExprId>,
    pub parenthesized: bool,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssignmentSyntax {
    pub left: ExprId,
    pub right: ExprId,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssignSyntax {
    pub strength: Option<DriveStrength>,
    pub delay: Option<AssignmentDelay>,
    pub assignments: Vec<AssignmentSyntax>,
    pub tokens: TokenRange,
}

/// A user-defined primitive declaration (IEEE 1800-2023 29.3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Primitive {
    pub name: Name,
    /// The output, then the inputs (29.3.2).
    pub ports: Vec<Name>,
    /// Whether the output is a `reg`: the UDP is sequential (29.3.2).
    pub sequential: bool,
    /// The initial value of the output of a sequential UDP (29.5).
    pub initial: Option<ExprId>,
    pub rows: Vec<PrimitiveRow>,
    pub end_label: Option<Name>,
    pub tokens: TokenRange,
}

/// One entry of the state table of a UDP (29.3.6, Table 29-1): a symbol for
/// each input, `(vw)` for an edge, the current state of a sequential UDP,
/// and the output or next state, all lowercase.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrimitiveRow {
    pub inputs: Vec<String>,
    pub state: Option<String>,
    pub output: String,
    pub tokens: TokenRange,
}

/// A scalar n-input logic gate declaration (IEEE 1800-2023 28.4). The
/// instances of a user-defined primitive are gates of the primitive's name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicGate {
    pub kind: String,
    /// An escaped UDP name can spell the name of a built-in primitive.
    pub user_defined: bool,
    pub strength: Option<DriveStrength>,
    pub delay: Option<AssignmentDelay>,
    pub instances: Vec<LogicGateInstance>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogicGateInstance {
    pub name: Option<Name>,
    pub dimensions: Vec<Dimension>,
    /// Output first, followed by one or more inputs; for `buf` and `not`,
    /// one or more outputs followed by the input; for `bufif0`, `bufif1`,
    /// `notif0`, `notif1` and MOS switches, the output, data and control(s).
    /// A pull source has one output. A bidirectional switch has two net
    /// terminals and may also have a control.
    pub terminals: Vec<ExprId>,
    pub tokens: TokenRange,
}

/// One assignment of a `defparam` statement (IEEE 1800-2023 23.10.1): the
/// hierarchical name of a parameter and its new value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefparamAssignment {
    /// Whether the name starts at `$root`.
    pub rooted: bool,
    /// The scopes of the name, then the parameter.
    pub path: Vec<DefparamSegment>,
    pub value: ExprId,
    pub tokens: TokenRange,
}

/// A component of the hierarchical name of a `defparam` target: the name of
/// a scope with the index of a generate block or instance array element,
/// or the parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefparamSegment {
    pub name: Name,
    pub index: Option<ExprId>,
}

/// Stable handle for an authored parameter/localparam statement in any scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ParameterDeclarationId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParameterDeclaration {
    /// A module-body timing constant declaration (IEEE 1800-2023 6.20.5).
    pub specparam: bool,
    pub parameters: Vec<Parameter>,
    pub tokens: TokenRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Input,
    Output,
    Inout,
    Ref,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Port {
    pub kind: PortKind,
    pub constant: bool,
    pub direction: Option<Direction>,
    pub net_type: Option<String>,
    pub variable: bool,
    pub data_type: Option<TypeId>,
    pub dimensions: Vec<Dimension>,
    pub default: Option<ExprId>,
    /// The type of the port declaration of a non-ANSI port whose net or
    /// variable declaration repeats its range in other words, or gives a
    /// type keyword or name without a range. The ranges must have the same
    /// bounds, and the type the width of the range (IEEE 1800-2023
    /// 23.2.2.1), which takes parameter values to check.
    pub declared_type: Option<TypeId>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PortKind {
    Named(Name),
    Explicit {
        name: Name,
        expression: Option<ExprId>,
    },
    NonAnsi(Option<ExprId>),
    Wildcard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnitKind {
    Module,
    Interface,
    Package,
    Program,
}

impl UnitKind {
    /// A module or a program, which IEEE 1800-2023 24.3 makes a leaf module
    /// with its own scheduling: both elaborate as design units.
    pub fn is_module_like(self) -> bool {
        matches!(self, Self::Module | Self::Program)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortStyle {
    Ansi,
    NonAnsi,
    Wildcard,
}

/// A library cell in a configuration (IEEE 1800-2023 33.4.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryCell {
    pub library: Option<Name>,
    pub cell: Name,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigSelector {
    Default,
    Cell(LibraryCell),
    Instance(Vec<Name>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigBinding {
    Libraries(Vec<Name>),
    Use {
        cell: Option<LibraryCell>,
        /// None leaves parameters intact, while `#()` restores all defaults (33.4.3).
        parameters: Option<Vec<Argument>>,
        configuration: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Configuration {
    pub name: Name,
    pub localparams: Vec<ParameterDeclarationId>,
    pub design: Vec<LibraryCell>,
    pub rules: Vec<(ConfigSelector, ConfigBinding)>,
    pub tokens: TokenRange,
}

/// Stable handle for a design unit declared directly in a source file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SourceUnitId(pub(crate) usize);

/// Authored source order, including compilation-unit declarations. Payloads
/// reuse the existing flat unit/body arenas; no synthetic package is parsed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceItem {
    pub kind: SourceItemKind,
    /// Includes any declaration attributes preceding the payload.
    pub tokens: TokenRange,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SourceItemKind {
    Unit(SourceUnitId),
    Declaration(BodyItemId),
}

/// Stable nested-unit handle; roots live in `Declarations::units`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct UnitId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeValue {
    pub magnitude: String,
    pub unit: String,
    pub tokens: TokenRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TimeDeclarationId(pub(crate) usize);

/// One authored timeunit/timeprecision statement; adjacent statements remain
/// separate rather than inheriting an external parser's grouping convention.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeDeclaration {
    pub unit: Option<TimeValue>,
    pub precision: Option<TimeValue>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TimeDirectiveKind {
    Scale {
        unit: TimeValue,
        precision: TimeValue,
    },
    Reset,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeDirective {
    pub kind: TimeDirectiveKind,
    pub tokens: TokenRange,
}

/// Stable body/compilation-unit typedef declaration handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TypeAliasId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForwardType {
    Enum,
    Struct,
    Union,
    Class,
    InterfaceClass,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypeAliasTarget {
    DataType(TypeId),
    Forward(Option<ForwardType>),
    InterfaceMember(ExprId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeAlias {
    pub name: Name,
    pub target: TypeAliasTarget,
    pub dimensions: Vec<Dimension>,
    pub tokens: TokenRange,
}

/// Authored interface modport declaration with native member/header ownership.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ModportDeclarationId(pub(crate) usize);
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModportDeclaration {
    pub modports: Vec<Modport>,
    pub tokens: TokenRange,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Modport {
    pub name: Name,
    pub ports: Vec<ModportPorts>,
    pub tokens: TokenRange,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModportPorts {
    Members {
        direction: Direction,
        ports: Vec<ModportMember>,
    },
    Subroutines {
        export: bool,
        ports: Vec<ModportSubroutine>,
    },
    Clocking(Name),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModportMember {
    Named(Name),
    Expression {
        name: Name,
        expression: Option<ExprId>,
    },
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModportSubroutine {
    Named(Name),
    /// Explicit prototypes remain a distinct unsupported interface contract.
    Prototype {
        kind: SubroutineKind,
        return_type: Option<TypeId>,
        name: Name,
        ports: Option<Vec<SubroutinePort>>,
        tokens: TokenRange,
    },
}

/// A package import/export declaration, independent of its enclosing scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PackageBindingId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageBindingKind {
    Import,
    Export,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBinding {
    pub kind: PackageBindingKind,
    pub items: Vec<PackageBindingItem>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageBindingItem {
    pub kind: PackageBindingItemKind,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageBindingItemKind {
    /// `export *::*;`
    All,
    Wildcard(Name),
    Named {
        package: Name,
        name: Name,
    },
}

/// An import/export prototype in the declaration arena, including declarations
/// inside generate scopes. Elaboration selects which declarations are active.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct DpiId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DpiKind {
    Function,
    Task,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DpiProperty {
    Pure,
    Context,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DpiPort {
    pub name: Option<Name>,
    pub direction: Option<Direction>,
    pub constant: bool,
    pub variable: bool,
    pub data_type: TypeId,
    pub dimensions: Vec<Dimension>,
    pub default: Option<ExprId>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DpiDeclaration {
    pub import: bool,
    /// String literal spelling; the full grammar validates the DPI specifier.
    pub specifier: String,
    pub property: Option<DpiProperty>,
    pub c_name: Option<Name>,
    pub kind: DpiKind,
    pub return_type: Option<TypeId>,
    pub name: Name,
    pub ports: Vec<DpiPort>,
    pub tokens: TokenRange,
}

/// The active `` `unconnected_drive `` directive (IEEE 1800-2023 22.9).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum UnconnectedDrive {
    #[default]
    None,
    Pull0,
    Pull1,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unit {
    pub kind: UnitKind,
    pub name: Name,
    pub lifetime: Option<String>,
    pub external: bool,
    pub parameters: Option<Vec<Parameter>>,
    pub ports: Vec<Port>,
    pub port_style: PortStyle,
    pub imports: Vec<TokenRange>,
    pub header: TokenRange,
    /// Authored body range. Unconverted item classes still require full validation.
    pub body: TokenRange,
    /// Direct-scope projection used for positional/header metadata only.
    pub body_parameters: Vec<Parameter>,
    /// Authored parameter statements throughout this unit's body scopes.
    pub parameter_declarations: Vec<ParameterDeclarationId>,
    pub assign_statements: Vec<AssignId>,
    pub data_declarations: Vec<DataDeclarationId>,
    pub net_declarations: Vec<NetDeclarationId>,
    pub instantiations: Vec<InstantiationId>,
    pub items: Vec<BodyItemId>,
    pub procedures: Vec<ProcedureId>,
    pub subroutines: Vec<SubroutineId>,
    pub children: Vec<UnitId>,
    pub dpi_declarations: Vec<DpiId>,
    pub package_bindings: Vec<PackageBindingId>,
    pub type_aliases: Vec<TypeAliasId>,
    pub time_declarations: Vec<TimeDeclarationId>,
    /// The net type of the unit's implicit nets (IEEE 1800-2023 6.10,
    /// 22.8): the `default_nettype` in effect at the end of the unit, `None`
    /// under `default_nettype none`.
    pub default_nettype: Option<String>,
    /// The `` `unconnected_drive `` directive in effect when this unit was
    /// declared (IEEE 1800-2023 22.9).
    pub unconnected_drive: UnconnectedDrive,
    pub end_label: Option<Name>,
    pub tokens: TokenRange,
}

impl Unit {
    /// Parameters that can be bound positionally in an instance, in declaration
    /// order. Even an empty parameter-port list makes body parameters local.
    pub fn overridable_parameters(&self) -> impl Iterator<Item = &Parameter> {
        self.parameters
            .as_ref()
            .unwrap_or(&self.body_parameters)
            .iter()
            .filter(|parameter| !parameter.local)
    }

    /// Interface-typed header ports are a component-scheduling dependency.
    /// Explicit direction/net/variable declarations denote data ports instead.
    pub fn interface_references<'a>(
        &'a self,
        declarations: &'a crate::Declarations,
    ) -> impl Iterator<Item = &'a Name> {
        self.ports.iter().filter_map(|port| {
            if port.direction.is_some() || port.net_type.is_some() || port.variable {
                return None;
            }
            match &declarations.data_type(port.data_type?).kind {
                DataTypeKind::Interface { name, .. } => name.as_ref(),
                DataTypeKind::Named(path) if path.len() == 1 => {
                    path.first().map(|segment| &segment.name)
                }
                _ => None,
            }
        })
    }
}

/// A design-unit/generate body item in a flat syntax arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct BodyItemId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BodyItem {
    pub kind: BodyItemKind,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GenerateCaseArm {
    /// Empty for a default item.
    pub labels: Vec<ExprId>,
    pub colon: bool,
    pub body: BodyItemId,
}

/// A port identifier with an optional constant bit- or part-select (30.4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModulePathTerminal {
    pub name: Name,
    pub select: Option<Dimension>,
}

/// A simple or edge-sensitive module path and its transition delays (30.4, 30.5).
/// Both lists are nonempty. A parallel connection has one terminal on each
/// side. Multiple terminals specify every source/destination pair (30.4.6).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModulePath {
    pub condition: ModulePathCondition,
    pub edge: TimingEdge,
    /// Parallel (`=>`) connects corresponding bits, full (`*>`) all pairs.
    pub parallel: bool,
    pub sources: Vec<ModulePathTerminal>,
    pub destinations: Vec<ModulePathTerminal>,
    /// Describes the data flow, without driving the destination (30.4.3).
    pub data_source: Option<ExprId>,
    pub delays: Vec<ExprId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModulePathCondition {
    Unconditional,
    If(ExprId),
    IfNone,
}

/// Local control of module path pulse filtering (30.7).
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PulseControl {
    /// The optional second value of a PATHPULSE$ parameter. The parameter's
    /// initializer supplies the reject limit and, by default, the error limit.
    ErrorLimit {
        parameter: ParameterId,
        value: ExprId,
    },
    /// On-event (false) or on-detect (true) propagation of a filtered pulse.
    Style {
        on_detect: bool,
        outputs: Vec<ModulePathTerminal>,
        tokens: TokenRange,
    },
    /// Display a cancelled pulse as X or suppress it (30.7.4.2).
    Cancellation {
        show: bool,
        outputs: Vec<ModulePathTerminal>,
        tokens: TokenRange,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SpecifyBlock {
    /// The first timing item whose simulation semantics await elaborator
    /// support. An unselected module may contain such items.
    pub unsupported: Option<String>,
    pub declarations: Vec<ParameterDeclarationId>,
    pub paths: Vec<ModulePath>,
    /// Pulse controls in source order, including path-specific error limits.
    pub pulse_controls: Vec<PulseControl>,
    /// Timing windows in source order. A combined check contributes
    /// two adjacent entries with the same source range, in limit order
    /// (setup then hold or recovery then removal). See [`SetupCheck::name`].
    pub setup_checks: Vec<SetupCheck>,
}

/// The six directed edge descriptors in 31.5. Z and X are equivalent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EdgeDescriptor {
    ZeroOne,
    ZeroX,
    XOne,
    OneZero,
    OneX,
    XZero,
}

/// A signal transition, optionally qualified by a condition (31.2, 31.7).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimingCheckEvent {
    /// Empty for an unqualified change, including X to Z and Z to X.
    pub edges: Vec<EdgeDescriptor>,
    pub terminal: ExprId,
    pub condition: Option<ExprId>,
}

/// Extra arguments that depend on the kind of timing check (31.4).
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TimingCheckOptions {
    /// `$width` ignores pulses at or below this threshold (31.4.4).
    WidthThreshold(ExprId),
}

/// One timing window. Both events are named by their role regardless of
/// argument order. For `$period` both denote the same qualified edge
/// (31.4.5). Combined checks retain their authored name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SetupCheck {
    pub data: TimingCheckEvent,
    pub reference: TimingCheckEvent,
    pub limit: ExprId,
    pub options: Option<TimingCheckOptions>,
    pub notifier: Option<Name>,
    pub tokens: TokenRange,
}

impl SetupCheck {
    /// The system timing check name, including its leading `$`.
    pub fn name<'a>(&self, declarations: &'a crate::Declarations) -> &'a str {
        declarations.token_slice().at(self.tokens.start).text
    }
}

/// The kind of an elaboration system task (IEEE 1800-2023 20.11).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ElaborationTaskKind {
    Fatal,
    Error,
    Warning,
    Info,
}

impl ElaborationTaskKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fatal => "$fatal",
            Self::Error => "$error",
            Self::Warning => "$warning",
            Self::Info => "$info",
        }
    }
}

/// An elaboration-time severity system task item (IEEE 1800-2023 20.11).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ElaborationTask {
    pub kind: ElaborationTaskKind,
    /// Whether an argument list `(...)` was written.
    pub has_parens: bool,
    /// Positional argument slots (`None` for omitted comma-separated slots).
    pub arguments: Vec<Option<ExprId>>,
    /// Source tokens of the authored task call (preserved across checker expansion).
    pub site_tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BodyItemKind {
    Data(DataDeclarationId),
    Net(NetDeclarationId),
    Instance(InstantiationId),
    /// A statically bound checker with its instantiated concurrent assertions (17.3).
    CheckerInstance {
        call: InstantiationId,
        name: Name,
        items: Vec<BodyItemId>,
    },
    Dpi(DpiId),
    Parameter(ParameterDeclarationId),
    Assign(AssignId),
    LogicGate(Box<LogicGate>),
    /// `defparam` assignments (IEEE 1800-2023 23.10.1).
    Defparam(Vec<DefparamAssignment>),
    /// Specify block with its privately scoped parameters and module paths (30.3).
    Specify(SpecifyBlock),
    /// Elaboration-time severity system task (`$fatal`, `$error`, `$warning`, `$info`, 20.11).
    ElaborationTask(ElaborationTask),
    Procedure(ProcedureId),
    Subroutine(SubroutineId),
    TypeAlias(TypeAliasId),
    PackageBinding(PackageBindingId),
    Modport(ModportDeclarationId),
    Time(TimeDeclarationId),
    Unit(UnitId),
    Assertion(AssertionDeclarationId),
    /// A covergroup declaration (IEEE 1800-2023 19.3) of a design element,
    /// generate block, checker, class or the compilation unit.
    Covergroup(CovergroupId),
    /// A clocking declaration or a default clocking specification (IEEE
    /// 1800-2023 14.3, 14.12, 14.14).
    Clocking(ClockingId),
    Region(Vec<BodyItemId>),
    Block {
        leading_label: Option<Name>,
        label: Option<Name>,
        end_label: Option<Name>,
        items: Vec<BodyItemId>,
    },
    Conditional {
        condition: ExprId,
        then_body: BodyItemId,
        otherwise: Option<BodyItemId>,
    },
    Case {
        selector: ExprId,
        arms: Vec<GenerateCaseArm>,
    },
    Loop {
        declared: bool,
        variable: Name,
        initial: ExprId,
        condition: ExprId,
        step: ForStep,
        body: BodyItemId,
    },
    /// An explicitly unconverted body-item grammar class, not a validation claim.
    Unconverted {
        category: String,
        /// Captured native body ownership inside an otherwise unconverted
        /// scope. This does not claim validation or semantics for that scope.
        items: Vec<BodyItemId>,
    },
}

/// Authored design-unit data declaration in the flat syntax arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct DataDeclarationId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataDeclaration {
    Variables(VariableDeclaration),
    /// Parsed constructed declarations retain ordinary supported siblings.
    Constructed(VariableDeclaration),
    /// Constructed/dynamic variable declarations remain typed forms.
    Unconverted(TokenRange),
}

/// Authored ordinary net declaration, independent of semantic name binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NetDeclarationId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NetStrength {
    Drive(DriveStrength),
    Charge { name: String, tokens: TokenRange },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NetDeclaration {
    pub net_type: String,
    pub strength: Option<NetStrength>,
    pub vector: Option<String>,
    pub data_type: TypeId,
    pub delay: Option<AssignmentDelay>,
    pub variables: Vec<VariableDeclarator>,
    pub tokens: TokenRange,
}

/// An authored module/interface instantiation. Whether the name denotes a
/// module, interface or a type alias belongs to semantic binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct InstantiationId(pub(crate) usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Instantiation {
    pub name: Name,
    pub parameters: Option<Vec<Argument>>,
    pub instances: Vec<InstanceDeclarator>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstanceDeclarator {
    pub name: Name,
    pub dimensions: Vec<Dimension>,
    pub connections: Vec<InstanceConnection>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConnectionValue {
    Implicit,
    Empty,
    Expression(ExprId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstanceConnectionKind {
    Ordered(Option<ExprId>),
    Named { name: Name, value: ConnectionValue },
    Wildcard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstanceConnection {
    pub kind: InstanceConnectionKind,
    pub tokens: TokenRange,
}

/// A procedural body in the flat native statement arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct StatementId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ProcedureId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcedureKind {
    Initial,
    Always,
    AlwaysComb,
    AlwaysLatch,
    AlwaysFf,
    Final,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TimingControlId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum TimingEdge {
    Any,
    Pos,
    Neg,
    Both,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventItem {
    pub edge: TimingEdge,
    pub expression: ExprId,
    pub iff: Option<ExprId>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EventControl {
    Wildcard,
    Named(ExprId),
    Items(Vec<EventItem>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TimingControlKind {
    /// A time delay or a cycle delay. See [`TimingControl::cycle_delay`].
    Delay {
        value: ExprId,
        parenthesized: bool,
    },
    Event(EventControl),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimingControl {
    pub kind: TimingControlKind,
    pub tokens: TokenRange,
}

impl TimingControl {
    /// The count of a cycle delay (`##`, IEEE 1800-2023 14.11).
    pub fn cycle_delay(&self, declarations: &crate::Declarations) -> Option<ExprId> {
        if let TimingControlKind::Delay { value, .. } = self.kind
            && declarations.token_slice().at(self.tokens.start).text == "##"
        {
            return Some(value);
        }
        None
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Procedure {
    pub kind: ProcedureKind,
    pub body: StatementId,
    /// Authored body membership, independent of transformed execution children.
    /// Opaque statements own their captured descendants separately.
    pub authored_statements: Vec<StatementId>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PredicateItem {
    pub expression: ExprId,
    /// A `matches` pattern of this clause (IEEE 1800-2023 12.6.2), kept for
    /// source compatibility; new parses put it in the expression.
    pub pattern: Option<Pattern>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Predicate {
    pub items: Vec<PredicateItem>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConditionalBranch {
    pub predicate: Predicate,
    pub body: StatementId,
}

/// A pattern of a pattern-matching construct (IEEE 1800-2023 12.6).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Pattern {
    /// `( pattern )`
    Group(Box<Pattern>),
    /// `. name`: binds the corresponding value to a new variable.
    Variable(Name),
    /// `.*`: matches anything, binds nothing.
    Wildcard,
    /// A constant expression, matched by equality.
    Constant(ExprId),
    /// `tagged member [pattern]`
    Tagged {
        member: Name,
        pattern: Option<Box<Pattern>>,
    },
    /// `'{ ... }` over the members of a structure value.
    Structure(Vec<PatternField>),
}

/// One field of a structure pattern.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PatternField {
    /// The member at this position.
    Positional(Pattern),
    /// `member : pattern`; members may be named in any order or omitted.
    Named(Name, Pattern),
}

impl Pattern {
    /// This pattern with each constant expression it holds mapped by `map`.
    pub fn map_expressions(&self, map: &mut impl FnMut(ExprId) -> ExprId) -> Pattern {
        match self {
            Pattern::Group(inner) => Pattern::Group(Box::new(inner.map_expressions(map))),
            Pattern::Variable(name) => Pattern::Variable(name.clone()),
            Pattern::Wildcard => Pattern::Wildcard,
            Pattern::Constant(id) => Pattern::Constant(map(*id)),
            Pattern::Tagged { member, pattern } => Pattern::Tagged {
                member: member.clone(),
                pattern: pattern
                    .as_ref()
                    .map(|inner| Box::new(inner.map_expressions(map))),
            },
            Pattern::Structure(fields) => Pattern::Structure(
                fields
                    .iter()
                    .map(|field| match field {
                        PatternField::Positional(pattern) => {
                            PatternField::Positional(pattern.map_expressions(map))
                        }
                        PatternField::Named(name, pattern) => {
                            PatternField::Named(name.clone(), pattern.map_expressions(map))
                        }
                    })
                    .collect(),
            ),
        }
    }

    /// The constant expressions this pattern holds, in source order.
    pub fn constants(&self, found: &mut Vec<ExprId>) {
        match self {
            Pattern::Group(inner) => inner.constants(found),
            Pattern::Variable(_) | Pattern::Wildcard => {}
            Pattern::Constant(id) => found.push(*id),
            Pattern::Tagged { pattern, .. } => {
                if let Some(inner) = pattern {
                    inner.constants(found);
                }
            }
            Pattern::Structure(fields) => {
                for field in fields {
                    match field {
                        PatternField::Positional(pattern) | PatternField::Named(_, pattern) => {
                            pattern.constants(found)
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CaseMatch {
    Expression(ExprId),
    Range {
        left: ExprId,
        right: ExprId,
    },
    /// A pattern of a `case ... matches` item (IEEE 1800-2023 12.6.1).
    Pattern(Pattern),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaseArm {
    pub matches: Vec<CaseMatch>,
    pub default: bool,
    /// The `&&&` filter of a pattern-matching case item (12.6.1).
    pub filter: Option<ExprId>,
    pub body: StatementId,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoopSyntax {
    Forever,
    Repeat(ExprId),
    While(ExprId),
    DoWhile(ExprId),
    For(ForHeader),
    Foreach(ForeachHeader),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForeachHeader {
    pub array: ExprId,
    /// Slots retain their dimension positions, including empty/trailing slots.
    pub variables: Vec<Option<Name>>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForVariable {
    pub name: Name,
    pub value: ExprId,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForVariableDeclaration {
    pub var: bool,
    pub data_type: TypeId,
    pub variables: Vec<ForVariable>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ForInitialization {
    Assignments(Vec<AssignmentSyntax>),
    Declarations(Vec<ForVariableDeclaration>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ForStep {
    Assignment {
        left: ExprId,
        operator: String,
        right: ExprId,
        tokens: TokenRange,
    },
    Expression(ExprId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForHeader {
    pub initialization: Option<ForInitialization>,
    pub condition: Option<ExprId>,
    pub steps: Vec<ForStep>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalDeclaration {
    Parameters(ParameterDeclarationId),
    TypeAlias(TypeAliasId),
    PackageBinding(PackageBindingId),
    Time(TimeDeclarationId),
    Variables(VariableDeclaration),
    /// Allocation/dynamic variables remain unsupported; ordinary siblings bind.
    Constructed(VariableDeclaration),
    /// A template expression, expanded at its uses before procedural lowering (11.12).
    Let(TokenRange),
    /// Unconverted local declarations retain their authored tokens.
    Unconverted(TokenRange),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableDeclarator {
    pub name: Name,
    pub dimensions: Vec<Dimension>,
    pub value: Option<ExprId>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VariableDeclaration {
    pub constant: bool,
    pub var: bool,
    pub lifetime: Option<String>,
    pub data_type: TypeId,
    pub variables: Vec<VariableDeclarator>,
    pub tokens: TokenRange,
}

/// A named constraint block. Unsupported constraint forms retain their name
/// but no executable expressions, so randomization cannot silently ignore them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassConstraint {
    pub name: Name,
    pub expressions: Option<Vec<ExprId>>,
    /// Whether a definition supplied the body, even an unsupported one
    /// whose `expressions` are `None`; a prototype alone is not defined.
    pub defined: bool,
    /// Whether the prototype or definition was qualified `static`.
    pub is_static: bool,
}

/// A class declaration (IEEE 1800-2023 8.3). Its body also remains an
/// unconverted body item covering the same tokens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassDeclaration {
    pub name: Name,
    /// `virtual class`: abstract (8.21).
    pub virtual_class: bool,
    /// `interface class` (8.26).
    pub interface: bool,
    /// `extends` of a class, not of an interface class.
    pub base: Option<ClassBase>,
    /// The interface classes of `implements`, or those an interface class
    /// extends (8.26).
    pub interfaces: Vec<TypeId>,
    /// Whether the class declares constraints, including prototypes.
    pub has_constraints: bool,
    pub constraints: Vec<ClassConstraint>,
    /// The parameter port list `#(...)`, after which the parameters the
    /// body declares are local (8.25).
    pub parameter_ports: Option<ParameterDeclarationId>,
    /// The `parameter` and `localparam` declarations of the body.
    pub parameters: Vec<ParameterDeclarationId>,
    /// The `typedef` declarations of the body.
    pub type_aliases: Vec<TypeAliasId>,
    pub properties: Vec<ClassProperty>,
    pub methods: Vec<ClassMethod>,
    /// The embedded covergroups the class itself declares, not those of
    /// nested classes (19.4).
    pub covergroups: Vec<CovergroupId>,
    pub tokens: TokenRange,
}

/// The class a class extends, with the arguments of its constructor when
/// they are given in the `extends` clause (8.17).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassBase {
    pub data_type: TypeId,
    pub arguments: Option<Vec<Argument>>,
}

/// Qualifiers of a class item (8.3, 8.18, 8.20).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ClassQualifiers {
    pub is_static: bool,
    pub is_virtual: bool,
    pub is_pure: bool,
    pub is_extern: bool,
    pub local: bool,
    pub protected: bool,
    pub rand: bool,
    pub randc: bool,
}

/// A property declaration of a class.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassProperty {
    pub qualifiers: ClassQualifiers,
    pub declaration: VariableDeclaration,
}

/// A method of a class: a function, a task or the constructor `new`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClassMethod {
    pub qualifiers: ClassQualifiers,
    pub subroutine: SubroutineId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SubroutineId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubroutineKind {
    Function,
    Task,
    Constructor,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubroutineScope {
    pub name: Name,
    pub arguments: Option<Vec<Argument>>,
    pub separator: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// One authored formal. Absent direction/type are deliberately retained:
/// direction and datatype inheritance belongs to semantic declaration binding.
pub struct SubroutinePort {
    pub name: Option<Name>,
    pub direction: Option<Direction>,
    pub constant: bool,
    pub static_reference: bool,
    pub variable: bool,
    pub data_type: TypeId,
    pub dimensions: Vec<Dimension>,
    pub default: Option<ExprId>,
    /// The type of the port declaration of a non-ANSI formal whose variable
    /// declaration repeats its range in other words (see
    /// [`Port::declared_type`]).
    pub declared_type: Option<TypeId>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubroutinePortDeclaration {
    pub ports: Vec<SubroutinePort>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// A function/task declaration or extern/pure prototype. Statements and types
/// use flat arenas, including ordered declaration/body items. Constructors are
/// a separate class; prototype bodies are empty. Scope separators/arguments and
/// physical/macro origins remain authored syntax.
pub struct Subroutine {
    pub kind: SubroutineKind,
    pub name: Name,
    pub scope: Vec<SubroutineScope>,
    pub lifetime: Option<String>,
    pub return_type: Option<TypeId>,
    pub ports: Option<Vec<SubroutinePort>>,
    pub port_declarations: Vec<SubroutinePortDeclaration>,
    /// Declarations and statements in authored order, with flat ownership.
    pub items: Vec<StatementId>,
    /// Authored body membership retained when execution roots/children change.
    /// Opaque statements own their captured descendants separately.
    pub authored_statements: Vec<StatementId>,
    pub prototype: bool,
    pub end_label: Option<Name>,
    pub body_tokens: TokenRange,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AssertionHeader {
    Immediate {
        condition: ExprId,
        deferred: Option<AssertionDeferral>,
        tokens: TokenRange,
    },
    Concurrent {
        /// The asserted property. In a module item, instances of named
        /// sequences and properties declared in the same scope are
        /// substituted (IEEE 1800-2023 16.8, 16.12).
        property: PropertySpec,
        module_item: bool,
        tokens: TokenRange,
    },
    /// Concurrent/property/sequence and expect headers retain an explicit
    /// grammar boundary; consumers must not treat them as immediate predicates.
    Unconverted(TokenRange),
}

impl AssertionHeader {
    pub fn tokens(&self) -> TokenRange {
        match self {
            Self::Immediate { tokens, .. }
            | Self::Concurrent { tokens, .. }
            | Self::Unconverted(tokens) => *tokens,
        }
    }
}

/// A property specification (IEEE 1800-2023 16.12, Syntax 16-16) in the
/// supported subset: an optional leading clocking event and `disable iff`
/// condition, then a Boolean condition, optionally behind one single-cycle
/// overlapped implication (`|->`). An instance of a named sequence or
/// property is a `condition` or `antecedent` naming the declaration; with
/// formal arguments it will be a call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PropertySpec {
    pub clock: Option<TimingControlId>,
    pub disable: Option<ExprId>,
    /// Number of leading `not` operators on this property (16.12.3).
    pub negations: usize,
    /// A single-cycle antecedent for overlapped implication (`|->`).
    pub antecedent: Option<ExprId>,
    pub condition: ExprId,
    /// The right operand of `condition iff equivalent` (IEEE 1800-2023
    /// 16.12.8), a Boolean like `condition`: the property holds when both
    /// are true or both are false.
    pub equivalent: Option<ExprId>,
    /// A property over cycles: a linear sequence of fixed delays, or an
    /// implication of two, which `antecedent` and `condition` do not
    /// describe. `condition` is then its last step's expression.
    pub sequence: Option<SequenceId>,
    /// `condition until release` and its strong and overlapping forms
    /// (IEEE 1800-2023 16.12.12), the property or the consequent of an
    /// implication. A multi-cycle antecedent is stored in `sequence` with
    /// `condition` as its consequent and the implication timing in `UntilSpec`.
    pub until: Option<UntilSpec>,
}

/// The right operand and the form of an until property (IEEE 1800-2023
/// 16.12.12) of Boolean operands: `condition` holds at every tick from the
/// start of the attempt to `release`, the tick of `release` included in an
/// overlapping form (`until_with`, `s_until_with`), and a strong form
/// (`s_until`, `s_until_with`) requires that `release` holds at some tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UntilSpec {
    pub release: ExprId,
    pub strong: bool,
    pub overlapping: bool,
    /// Whether the property is the consequent of `|=>`, so it starts at
    /// the tick after that of the antecedent (16.12.7).
    pub next: bool,
}

/// Linear sequence handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SequenceId(pub(crate) usize);

/// A sequence (IEEE 1800-2023 16.7), or an implication with a sequence
/// antecedent and consequent (16.12.7): `|=>` is `|->` with the consequent
/// one tick later. The local variables are those its declaration declares
/// (16.10).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sequence<T = u32> {
    pub antecedent: Option<SequenceExpr<T>>,
    pub consequent: SequenceExpr<T>,
    pub locals: Vec<SequenceLocal>,
}

/// A sequence expression in the supported subset of Syntax 16-3.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SequenceExpr<T = u32> {
    /// A Boolean expression, which matches in one tick, with the match items
    /// it runs when it matches (16.10, 16.11).
    Boolean(SequenceBoolean),
    /// Consecutive, goto, or nonconsecutive repetition (16.9.2).
    Repeat {
        sequence: Box<SequenceExpr<T>>,
        range: TransitionRepeat,
    },
    /// `left ##delay right` (16.7): `right` starts `delay` ticks after the
    /// tick `left` ends its match at, or after the start of the sequence
    /// without `left`.
    Concat {
        left: Option<Box<SequenceExpr<T>>>,
        delay: CycleDelay<T>,
        right: Box<SequenceExpr<T>>,
    },
    /// `left or right` (16.9.7): a match of either.
    Or(Box<SequenceExpr<T>>, Box<SequenceExpr<T>>),
    /// `left and right` (16.9.5): both start at one tick, and the sequence
    /// matches at the later of their matches.
    And(Box<SequenceExpr<T>>, Box<SequenceExpr<T>>),
    /// `left intersect right` (16.9.6): both start at one tick and match at
    /// one tick.
    Intersect(Box<SequenceExpr<T>>, Box<SequenceExpr<T>>),
    /// `condition throughout sequence` (16.9.9): `condition` holds at each
    /// tick from the start of `sequence` to its match.
    Throughout {
        condition: SequenceBoolean,
        sequence: Box<SequenceExpr<T>>,
    },
    /// `@(event) sequence` (16.13): `sequence` clocked by `clock`, which
    /// starts at a tick of it.
    Clocked {
        clock: TimingControlId,
        sequence: Box<SequenceExpr<T>>,
    },
}

impl<T> SequenceExpr<T> {
    /// The Boolean expressions of the sequence, from left to right.
    pub fn booleans(&self) -> Vec<&SequenceBoolean> {
        let mut found = Vec::new();
        let mut pending = vec![self];
        while let Some(expr) = pending.pop() {
            match expr {
                SequenceExpr::Boolean(boolean) => found.push(boolean),
                SequenceExpr::Concat { left, right, .. } => {
                    pending.push(right);
                    if let Some(left) = left {
                        pending.push(left);
                    }
                }
                SequenceExpr::Or(left, right)
                | SequenceExpr::And(left, right)
                | SequenceExpr::Intersect(left, right) => {
                    pending.push(right);
                    pending.push(left);
                }
                SequenceExpr::Throughout {
                    condition,
                    sequence,
                } => {
                    found.push(condition);
                    pending.push(sequence);
                }
                SequenceExpr::Clocked { sequence, .. } | SequenceExpr::Repeat { sequence, .. } => {
                    pending.push(sequence)
                }
            }
        }
        found
    }

    /// The Boolean expression the sequence is, without match items.
    pub fn boolean(&self) -> Option<ExprId> {
        match self {
            SequenceExpr::Boolean(boolean) if boolean.items.is_empty() => Some(boolean.expression),
            _ => None,
        }
    }
}

/// A Boolean expression of a sequence and its match items.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SequenceBoolean {
    pub expression: ExprId,
    pub items: Vec<SequenceMatchItem>,
    pub tokens: TokenRange,
}

/// A bound as written in a sequence (IEEE 1800-2023 16.7). A decimal
/// count is already in ticks. A constant expression can depend on the
/// parameter values of the instance that uses the sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleDelayBound {
    Ticks(u32),
    Expression(ExprId),
}

/// A cycle delay `##n` or `##[min:max]` (16.7). The syntax tree holds
/// [`CycleDelayBound`]s and elaboration resolves them to ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CycleDelay<T = u32> {
    pub min: T,
    /// A missing upper bound denotes `$`.
    pub max: Option<T>,
}

/// A Boolean expression `delay` ticks after the previous step (after the
/// match of the antecedent for the first step of a consequent), and the
/// match items run when it matches (16.10, 16.11): a step of one way a
/// sequence matches, a fixed number of ticks after its start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SequenceStep {
    pub delay: u32,
    pub expression: ExprId,
    pub items: Vec<SequenceMatchItem>,
    pub tokens: TokenRange,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SequenceMatchItem {
    /// An assignment to a local variable (16.10): `target operator value`
    /// with `=` or an assignment operator such as `+=`, or `target++` and
    /// `target--` (also prefix), which have no value.
    Assign {
        target: ExprId,
        operator: String,
        value: Option<ExprId>,
    },
    /// A subroutine call.
    Call(ExprId),
}

/// Local variables of a named sequence or property, of one data type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SequenceLocal {
    pub data_type: TypeId,
    pub names: Vec<Name>,
}

/// Named sequence or property declaration handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct AssertionDeclarationId(pub(crate) usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssertionDeclarationKind {
    Sequence,
    Property,
}

/// Stable clocking declaration handle in [`crate::Declarations::clockings`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ClockingId(pub(crate) usize);

/// A `clocking_declaration` (IEEE 1800-2023 14.3, A.6.11), or the
/// `default clocking name ;` that makes a clocking block the default
/// (14.12).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClockingDeclaration {
    pub kind: ClockingKind,
    /// Only a default clocking block may be unnamed (14.3).
    pub name: Option<Name>,
    /// The clocking event; `None` for a default clocking specification.
    pub event: Option<TimingControlId>,
    pub items: Vec<ClockingItem>,
    pub end_label: Option<Name>,
    pub tokens: TokenRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockingKind {
    /// `[ default ] clocking ... endclocking`.
    Block { default: bool },
    /// `global clocking ... endclocking` (14.14).
    Global,
    /// `default clocking name ;` (14.12), naming a clocking block.
    DefaultReference,
}

/// A `clocking_item` (A.6.11).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClockingItem {
    /// `default default_skew ;`.
    DefaultSkew {
        input: Option<ClockingSkew>,
        output: Option<ClockingSkew>,
        tokens: TokenRange,
    },
    /// `clocking_direction list_of_clocking_decl_assign ;`.
    Signals {
        direction: ClockingDirection,
        signals: Vec<ClockingSignal>,
        tokens: TokenRange,
    },
    /// An `assertion_item_declaration`: a property, sequence or let
    /// declaration, kept as tokens.
    Assertion { tokens: TokenRange },
}

/// A `clocking_direction` (A.6.11) with its skews.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClockingDirection {
    Input(Option<ClockingSkew>),
    Output(Option<ClockingSkew>),
    InputOutput(Option<ClockingSkew>, Option<ClockingSkew>),
    Inout,
}

/// A `clocking_skew` (A.6.11): an edge, a delay, or an edge and a delay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClockingSkew {
    pub edge: Option<TimingEdge>,
    pub delay: Option<SkewDelay>,
    pub tokens: TokenRange,
}

/// The `delay_control` of a clocking skew.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SkewDelay {
    /// `#1step` (3.14.3).
    Step,
    /// `# delay_value` or `# ( mintypmax_expression )`.
    Value(ExprId),
}

/// A `clocking_decl_assign` (A.6.11): `signal_identifier [ = expression ]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClockingSignal {
    pub name: Name,
    pub expression: Option<ExprId>,
    pub tokens: TokenRange,
}

/// Stable covergroup handle in [`crate::Declarations::covergroups`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct CovergroupId(pub(crate) usize);

/// A covergroup declaration (IEEE 1800-2023 19.3, A.2.11
/// `covergroup_declaration`), which declares a covergroup type of its name,
/// or in a class an embedded covergroup (19.4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CovergroupDeclaration {
    pub name: Name,
    pub kind: CovergroupKind,
    /// The `coverage_spec_or_option` items in authored order.
    pub items: Vec<CoverageItem>,
    /// The name after `endgroup :`, which is that of the covergroup
    /// (9.3.4).
    pub end_label: Option<Name>,
    /// From `covergroup` through the name: the type is visible after it.
    pub header: TokenRange,
    /// From `covergroup` through `endgroup` and its label.
    pub tokens: TokenRange,
}

/// The two forms of a covergroup declaration (A.2.11).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CovergroupKind {
    /// `covergroup name [ ( [ tf_port_list ] ) ] [ coverage_event ] ;`
    Declared {
        /// `None` without a list; an empty list for `()` (19.3).
        ports: Option<Vec<SubroutinePort>>,
        event: Option<CoverageEvent>,
    },
    /// `covergroup extends name ;` (19.4.1): the name is that of a
    /// covergroup of a base class. Only in a class (A.2.11 footnote 29).
    Extends,
}

/// A `coverage_event` (19.3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoverageEvent {
    /// A `clocking_event` (A.6.5): `@name`, `@a.b`, `@(event_expression)`.
    /// Never a wildcard event.
    Clocking(TimingControlId),
    /// `with function sample ( [ tf_port_list ] )` (19.8.1).
    Sample(Vec<SubroutinePort>),
    /// `@@ ( block_event_expression )`, the alternatives of its `or`.
    Block(Vec<BlockEvent>),
}

/// `begin target` or `end target` of a block event expression (19.3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockEvent {
    /// `end` rather than `begin`.
    pub end: bool,
    /// A `hierarchical_btf_identifier`: a name, member, select or
    /// parameterized chain.
    pub target: ExprId,
    pub tokens: TokenRange,
}

/// A `coverage_spec_or_option` (A.2.11).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoverageItem {
    Option(CoverageOption),
    Coverpoint(Coverpoint),
    Cross(Cross),
}

/// `option.member = expression` or `type_option.member =
/// constant_expression` (19.7), in a covergroup, coverpoint or cross.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoverageOption {
    pub type_option: bool,
    pub member: Name,
    pub value: ExprId,
    /// From the attributes through the `;`.
    pub tokens: TokenRange,
}

/// A `cover_point` (19.5).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Coverpoint {
    pub label: Option<Name>,
    /// The `data_type_or_implicit` before the label; only with a label.
    pub data_type: Option<TypeId>,
    pub expression: ExprId,
    /// The guard `iff ( expression )`.
    pub iff: Option<ExprId>,
    pub items: Vec<CoverpointItem>,
    /// `{` through `}`; `None` for the `;` form.
    pub body: Option<TokenRange>,
    /// From the attributes through the `;` or the `}`.
    pub tokens: TokenRange,
}

/// A `bins_or_options` (A.2.11).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoverpointItem {
    Option(CoverageOption),
    Bins(Bins),
}

/// The `bins_keyword` of a bin declaration (19.5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BinsKind {
    Bins,
    IllegalBins,
    IgnoreBins,
}

/// The array form of a bin declaration (19.5.1): `[]` or `[N]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BinsArray {
    Unsized,
    Sized(ExprId),
}

/// A bin declaration of a coverpoint (19.5, Syntax 19-2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bins {
    pub wildcard: bool,
    pub kind: BinsKind,
    pub name: Name,
    pub array: Option<BinsArray>,
    pub value: BinsValue,
    /// The guard `iff ( expression )` of the bin.
    pub iff: Option<ExprId>,
    /// From the attributes through the `;`.
    pub tokens: TokenRange,
}

/// What a bin declaration of a coverpoint assigns to its name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BinsValue {
    /// `{ covergroup_range_list } [ with ( expression ) ]` (19.5.1,
    /// 19.5.1.1).
    Ranges {
        ranges: Vec<CoverageRange>,
        with: Option<ExprId>,
    },
    /// `cover_point_identifier with ( expression )` (19.5.1.1).
    CoverpointWith { coverpoint: Name, with: ExprId },
    /// A `set_covergroup_expression` (19.5.1.2).
    Set(ExprId),
    /// A `trans_list` (19.5.2), one entry per `( trans_set )`.
    Transitions(Vec<TransitionSet>),
    /// `default` (19.5).
    Default,
    /// `default sequence` (19.5.2).
    DefaultSequence,
}

/// A `covergroup_value_range` (A.2.11; 11.4.13 for the tolerance forms).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoverageRange {
    pub kind: CoverageRangeKind,
    pub tokens: TokenRange,
}

/// The forms of a `covergroup_value_range`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoverageRangeKind {
    Value(ExprId),
    /// `[low : high]`; `None` is `$` (6.20.6). Never both `None`.
    Range {
        low: Option<ExprId>,
        high: Option<ExprId>,
    },
    /// `[center +/- tolerance]`, or `[center +%- tolerance]` when
    /// `relative`.
    Tolerance {
        center: ExprId,
        tolerance: ExprId,
        relative: bool,
    },
}

/// A `trans_set`: `trans_range_list { => trans_range_list }` (19.5.2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransitionSet {
    pub steps: Vec<TransitionStep>,
    /// From `(` through `)`.
    pub tokens: TokenRange,
}

/// A `trans_range_list`: a range list and its repetition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransitionStep {
    pub ranges: Vec<CoverageRange>,
    pub repeat: Option<TransitionRepeat>,
    pub tokens: TokenRange,
}

/// The repetition a `trans_range_list` is written with (19.5.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransitionRepeatKind {
    /// `[* ... ]`
    Consecutive,
    /// `[-> ... ]`
    Goto,
    /// `[= ... ]`
    NonConsecutive,
}

/// `[* n]`, `[* a:b]`, `[-> ...]` or `[= ...]` (19.5.2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransitionRepeat {
    pub kind: TransitionRepeatKind,
    pub low: ExprId,
    pub high: Option<ExprId>,
    pub tokens: TokenRange,
}

/// A `cover_cross` (19.6).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cross {
    pub label: Option<Name>,
    /// The `cross_item`s, two or more: each a name expression
    /// ([`ExprKind::Name`]), the identifier of a coverpoint or of a
    /// variable, which a cross of a variable binds as the expression of its
    /// implicit coverpoint (19.6).
    pub items: Vec<ExprId>,
    /// The guard `iff ( expression )`.
    pub iff: Option<ExprId>,
    pub body_items: Vec<CrossItem>,
    /// `{` through `}`; `None` for the `;` form.
    pub body: Option<TokenRange>,
    /// From the attributes through the `;` or the `}`.
    pub tokens: TokenRange,
}

/// A `cross_body_item` (A.2.11).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CrossItem {
    Option(CoverageOption),
    Bins(CrossBins),
    /// A function of the cross body (19.6.1.4), visible only in it
    /// (19.6). It is in no subroutine arena and no unit list.
    Function(Box<Subroutine>),
}

/// A `bins_selection` (19.6.1): no array form and no `wildcard`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossBins {
    pub kind: BinsKind,
    pub name: Name,
    pub select: SelectId,
    /// The guard `iff ( expression )` of the bin.
    pub iff: Option<ExprId>,
    /// From the attributes through the `;`.
    pub tokens: TokenRange,
}

/// Stable select-expression handle in
/// [`crate::Declarations::coverage_selects`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SelectId(pub(crate) usize);

/// A `select_expression` (19.6.1, Syntax 19-4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectExpr {
    pub kind: SelectKind,
    pub tokens: TokenRange,
}

/// The forms of a `select_expression`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SelectKind {
    /// `[!] binsof ( target [ . bin ] ) [ intersect { ranges } ]`
    /// (19.6.1.1). `!` applies to a select condition only.
    Binsof {
        negated: bool,
        target: Name,
        bin: Option<Name>,
        intersect: Option<Vec<CoverageRange>>,
    },
    And {
        left: SelectId,
        right: SelectId,
    },
    Or {
        left: SelectId,
        right: SelectId,
    },
    Group(SelectId),
    /// `!( select_expression )` (negated parenthesized selection).
    Not(SelectId),
    /// `select with ( expression ) [ matches count ]` (19.6.1.2).
    With {
        select: SelectId,
        with: ExprId,
        matches: Option<MatchCount>,
    },
    /// A `cross_identifier` or a `cross_set_expression [ matches count ]`
    /// (19.6.1.2, 19.6.1.4); they are the same syntax.
    Expression {
        value: ExprId,
        matches: Option<MatchCount>,
    },
}

/// An `integer_covergroup_expression`: `$` or an expression (19.6.1.2).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MatchCount {
    All,
    Value(ExprId),
}

/// A user-defined nettype declaration (IEEE 1800-2023 6.6.7), `nettype
/// data_type name [with ...];` or `nettype other name;`, which declares a
/// net type of its name; the declaration stays unconverted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NettypeDeclaration {
    pub name: Name,
    pub tokens: TokenRange,
}

/// A `let` declaration (IEEE 1800-2023 11.12), `let name [(ports)] =
/// expression;`, whose item stays unconverted. Its calls are ordinary call
/// and name expressions, which the analyzer expands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LetDeclaration {
    pub name: Name,
    pub ports: Vec<LetPort>,
    pub body: ExprId,
    /// The tokens of the item, from its attributes.
    pub tokens: TokenRange,
}

/// A formal argument of a `let`: an untyped one has no type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LetPort {
    pub name: Name,
    pub data_type: Option<TypeId>,
    pub default: Option<ExprId>,
}

/// A named sequence (IEEE 1800-2023 16.8) or property (16.12) without formal
/// arguments or assertion variables. A sequence body has no `disable iff` or
/// implication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssertionDeclaration {
    pub kind: AssertionDeclarationKind,
    pub name: Name,
    pub body: PropertySpec,
    pub end_label: Option<Name>,
    pub tokens: TokenRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssertionDeferral {
    Zero,
    Final,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatementKind {
    Empty,
    Block {
        label: Option<Name>,
        end_label: Option<Name>,
        items: Vec<StatementId>,
    },
    Parallel {
        label: Option<Name>,
        end_label: Option<Name>,
        join: String,
        items: Vec<StatementId>,
    },
    Conditional {
        branches: Vec<ConditionalBranch>,
        otherwise: Option<StatementId>,
    },
    Case {
        keyword: String,
        mode: Option<String>,
        expression: Option<ExprId>,
        arms: Vec<CaseArm>,
    },
    Loop {
        kind: LoopSyntax,
        body: StatementId,
    },
    Assignment {
        left: ExprId,
        operator: String,
        right: ExprId,
        nonblocking: bool,
        timing: Option<TokenRange>,
        /// Native time, event or cycle delay payload.
        timing_control: Option<TimingControlId>,
        /// A repeat count evaluated once before an intra-assignment event wait.
        repeat_count: Option<ExprId>,
    },
    Expression(ExprId),
    Declaration(LocalDeclaration),
    /// `assign variable_assignment ;` in a procedure (IEEE 1800-2023 10.6.1).
    ProceduralAssign(AssignId),
    /// `deassign variable_lvalue ;` (10.6.1).
    ProceduralDeassign(ExprId),
    /// `force variable_assignment ;` or `force net_assignment ;` (10.6.2).
    ProceduralForce(AssignId),
    /// `release variable_lvalue ;` or `release net_lvalue ;` (10.6.2).
    ProceduralRelease(ExprId),
    Return(Option<ExprId>),
    Break,
    Continue,
    Timing {
        control: TimingControlId,
        body: StatementId,
    },
    Wait {
        condition: ExprId,
        body: StatementId,
    },
    WaitFork,
    WaitOrder {
        events: Vec<ExprId>,
        success: Option<StatementId>,
        failure: Option<StatementId>,
    },
    Assertion {
        keyword: String,
        header: AssertionHeader,
        success: Option<StatementId>,
        failure: Option<StatementId>,
    },
    Disable(TokenRange),
    /// `-> e;` or `->> [control] e;` (IEEE 1800-2023 15.5.1).
    EventTrigger {
        nonblocking: bool,
        repeat_count: Option<ExprId>,
        control: Option<TimingControlId>,
        target: ExprId,
    },
    Unconverted {
        category: String,
        tokens: TokenRange,
        /// Captured embedded statements, without semantics for the container.
        items: Vec<StatementId>,
    },
}

impl StatementKind {
    /// Immediate child statement handles in authored order. Headers and value
    /// expressions remain separate arenas; traversal does not recurse.
    pub fn children(&self) -> impl Iterator<Item = StatementId> + '_ {
        let mut sequence: &[StatementId] = &[];
        let mut branches: &[ConditionalBranch] = &[];
        let mut cases: &[CaseArm] = &[];
        let mut direct = [None, None];
        match self {
            Self::Block { items, .. }
            | Self::Parallel { items, .. }
            | Self::Unconverted { items, .. } => sequence = items,
            Self::Conditional {
                branches: items,
                otherwise,
            } => {
                branches = items;
                direct[0] = *otherwise;
            }
            Self::Case { arms, .. } => cases = arms,
            Self::Loop { body, .. } | Self::Timing { body, .. } | Self::Wait { body, .. } => {
                direct[0] = Some(*body)
            }
            Self::Assertion {
                success, failure, ..
            }
            | Self::WaitOrder {
                success, failure, ..
            } => direct = [*success, *failure],
            _ => {}
        }
        sequence
            .iter()
            .copied()
            .chain(branches.iter().map(|branch| branch.body))
            .chain(cases.iter().map(|arm| arm.body))
            .chain(direct.into_iter().flatten())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Statement {
    /// Statement label before attributes/item, separate from a begin-block label.
    pub label: Option<Name>,
    pub attributes: Option<TokenRange>,
    pub qualifier: Option<String>,
    pub kind: StatementKind,
    pub tokens: TokenRange,
}

impl Statement {
    /// A prefix statement label and a name after `begin` or `fork` denote
    /// the same block (IEEE 1800-2023 9.3.5).
    pub fn block_name(&self) -> Option<&Name> {
        match &self.kind {
            StatementKind::Block { label, .. } | StatementKind::Parallel { label, .. } => {
                label.as_ref().or(self.label.as_ref())
            }
            _ => None,
        }
    }
}

impl ExprKind {
    /// This node with each expression it holds directly mapped by `map`,
    /// in a fixed order. The types it holds are kept; see
    /// [`DataType::map_parts`].
    pub fn map_expressions(&self, mut map: impl FnMut(ExprId) -> ExprId) -> ExprKind {
        let kind = self;
        let map = &mut map;
        match kind {
            ExprKind::MinTypMax {
                minimum,
                typical,
                maximum,
            } => ExprKind::MinTypMax {
                minimum: map(*minimum),
                typical: map(*typical),
                maximum: map(*maximum),
            },
            ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Type(_) => kind.clone(),
            ExprKind::Group(inner) => ExprKind::Group(map(*inner)),
            ExprKind::Unary {
                operator,
                expression,
                postfix,
            } => ExprKind::Unary {
                operator: operator.clone(),
                expression: map(*expression),
                postfix: *postfix,
            },
            ExprKind::Binary {
                left,
                operator,
                right,
            } => ExprKind::Binary {
                left: map(*left),
                operator: operator.clone(),
                right: map(*right),
            },
            ExprKind::Conditional {
                condition,
                then_expression,
                else_expression,
            } => ExprKind::Conditional {
                condition: map(*condition),
                then_expression: map(*then_expression),
                else_expression: map(*else_expression),
            },
            ExprKind::PatternMatch {
                expression,
                pattern,
            } => ExprKind::PatternMatch {
                expression: map(*expression),
                pattern: pattern.map_expressions(map),
            },
            ExprKind::Assignment {
                left,
                operator,
                right,
            } => ExprKind::Assignment {
                left: map(*left),
                operator: operator.clone(),
                right: map(*right),
            },
            ExprKind::Tagged { member, value } => ExprKind::Tagged {
                member: member.clone(),
                value: value.map(&mut *map),
            },
            ExprKind::Copy(inner) => ExprKind::Copy(map(*inner)),
            ExprKind::Member {
                expression,
                separator,
                name,
            } => ExprKind::Member {
                expression: map(*expression),
                separator: separator.clone(),
                name: name.clone(),
            },
            ExprKind::Call {
                expression,
                arguments: given,
            } => ExprKind::Call {
                expression: map(*expression),
                arguments: map_arguments(given, map),
            },
            ExprKind::ArrayMethodWith {
                expression,
                predicate,
            } => ExprKind::ArrayMethodWith {
                expression: map(*expression),
                predicate: map(*predicate),
            },
            ExprKind::ConstraintForeach {
                array,
                variables,
                body,
            } => ExprKind::ConstraintForeach {
                array: map(*array),
                variables: variables.clone(),
                body: map(*body),
            },
            ExprKind::SoftConstraint { expression } => ExprKind::SoftConstraint {
                expression: map(*expression),
            },
            ExprKind::DisableSoft {
                variable,
                condition,
            } => ExprKind::DisableSoft {
                variable: map(*variable),
                condition: condition.map(&mut *map),
            },
            ExprKind::SolveBefore { before, after } => ExprKind::SolveBefore {
                before: before.iter().map(|id| map(*id)).collect(),
                after: after.iter().map(|id| map(*id)).collect(),
            },
            ExprKind::RandomizeWith {
                expression,
                constraints,
                restricted,
            } => ExprKind::RandomizeWith {
                expression: map(*expression),
                constraints: constraints
                    .as_ref()
                    .map(|constraints| constraints.iter().map(|id| map(*id)).collect()),
                restricted: restricted.clone(),
            },
            ExprKind::Parameterized {
                expression,
                arguments: given,
            } => ExprKind::Parameterized {
                expression: map(*expression),
                arguments: map_arguments(given, map),
            },
            ExprKind::Select {
                expression,
                dimension: selected,
            } => ExprKind::Select {
                expression: map(*expression),
                dimension: Box::new(map_dimension(selected, map)),
            },
            ExprKind::Cast { target, expression } => ExprKind::Cast {
                target: map(*target),
                expression: map(*expression),
            },
            ExprKind::Concatenation(parts) => {
                ExprKind::Concatenation(parts.iter().map(|id| map(*id)).collect())
            }
            ExprKind::Replication { count, expressions } => ExprKind::Replication {
                count: map(*count),
                expressions: expressions.iter().map(|id| map(*id)).collect(),
            },
            ExprKind::Pattern { target, items } => ExprKind::Pattern {
                target: target.map(&mut *map),
                items: items
                    .iter()
                    .map(|item| PatternItem {
                        key: item.key.map(&mut *map),
                        value: map(item.value),
                    })
                    .collect(),
            },
            ExprKind::Set(dimensions) => ExprKind::Set(
                dimensions
                    .iter()
                    .map(|selected| map_dimension(selected, map))
                    .collect(),
            ),
            ExprKind::Unique(dimensions) => ExprKind::Unique(
                dimensions
                    .iter()
                    .map(|selected| map_dimension(selected, map))
                    .collect(),
            ),
            ExprKind::Dist { expression, items } => ExprKind::Dist {
                expression: map(*expression),
                items: items
                    .iter()
                    .map(|item| DistItem {
                        value: map_dimension(&item.value, map),
                        weight: item.weight.map(|weight| DistWeight {
                            per_range: weight.per_range,
                            value: map(weight.value),
                        }),
                    })
                    .collect(),
            },
            ExprKind::Streaming {
                operator,
                slice,
                expressions,
            } => ExprKind::Streaming {
                operator: operator.clone(),
                slice: slice.map(&mut *map),
                expressions: expressions.iter().map(|id| map(*id)).collect(),
            },
            ExprKind::StreamSelect {
                expression,
                dimension: selected,
            } => ExprKind::StreamSelect {
                expression: map(*expression),
                dimension: Box::new(map_dimension(selected, map)),
            },
        }
    }
}

impl DataType {
    /// This type with each expression and type it holds directly mapped,
    /// such as the operand of `type(...)`, its dimensions and the types of
    /// its members.
    pub fn map_parts(
        &self,
        expression: &mut dyn FnMut(ExprId) -> ExprId,
        data_type: &mut dyn FnMut(TypeId) -> TypeId,
    ) -> DataType {
        let kind = match &self.kind {
            DataTypeKind::TypeOf(operand) => DataTypeKind::TypeOf(expression(*operand)),
            DataTypeKind::Named(segments) => DataTypeKind::Named(
                segments
                    .iter()
                    .map(|segment| TypeSegment {
                        name: segment.name.clone(),
                        arguments: segment
                            .arguments
                            .as_ref()
                            .map(|arguments| map_arguments(arguments, expression)),
                    })
                    .collect(),
            ),
            DataTypeKind::VirtualInterface {
                name,
                arguments,
                modport,
            } => DataTypeKind::VirtualInterface {
                name: name.clone(),
                arguments: arguments
                    .as_ref()
                    .map(|arguments| map_arguments(arguments, expression)),
                modport: modport.clone(),
            },
            DataTypeKind::Struct {
                union,
                soft,
                tagged,
                packed,
                fields,
            } => DataTypeKind::Struct {
                union: *union,
                soft: *soft,
                tagged: *tagged,
                packed: *packed,
                fields: fields
                    .iter()
                    .map(|field| Field {
                        name: field.name.clone(),
                        data_type: data_type(field.data_type),
                        random: field.random.clone(),
                        dimensions: field
                            .dimensions
                            .iter()
                            .map(|dimension| map_dimension(dimension, expression))
                            .collect(),
                        default: field.default.map(&mut *expression),
                    })
                    .collect(),
            },
            DataTypeKind::Enum { base, items } => DataTypeKind::Enum {
                base: base.map(&mut *data_type),
                items: items
                    .iter()
                    .map(|item| EnumItem {
                        name: item.name.clone(),
                        dimensions: item
                            .dimensions
                            .iter()
                            .map(|dimension| map_dimension(dimension, expression))
                            .collect(),
                        value: item.value.map(&mut *expression),
                    })
                    .collect(),
            },
            DataTypeKind::Implicit | DataTypeKind::Builtin(_) | DataTypeKind::Interface { .. } => {
                self.kind.clone()
            }
        };
        DataType {
            kind,
            signed: self.signed,
            packed_dimensions: self
                .packed_dimensions
                .iter()
                .map(|dimension| map_dimension(dimension, expression))
                .collect(),
            tokens: self.tokens,
        }
    }
}

fn map_dimension(dimension: &Dimension, map: &mut dyn FnMut(ExprId) -> ExprId) -> Dimension {
    Dimension {
        kind: match &dimension.kind {
            DimensionKind::Index(index) => DimensionKind::Index(map(*index)),
            DimensionKind::Range { left, right } => DimensionKind::Range {
                left: map(*left),
                right: map(*right),
            },
            DimensionKind::Indexed {
                base,
                operator,
                width,
            } => DimensionKind::Indexed {
                base: map(*base),
                operator: operator.clone(),
                width: map(*width),
            },
            DimensionKind::Queue(bound) => DimensionKind::Queue(bound.map(&mut *map)),
            other => other.clone(),
        },
        tokens: dimension.tokens,
    }
}

fn map_arguments(arguments: &[Argument], map: &mut dyn FnMut(ExprId) -> ExprId) -> Vec<Argument> {
    arguments
        .iter()
        .map(|argument| Argument {
            name: argument.name.clone(),
            value: argument.value.map(&mut *map),
        })
        .collect()
}

/// The productions of a `randsequence` statement (IEEE 1800-2023 18.17),
/// which stays an unconverted statement whose items are its code blocks:
/// each [`RsProd::Code`] and weight code block is one of them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Randsequence {
    pub statement: StatementId,
    /// The production `randsequence (main)` starts from; the first one
    /// without it.
    pub main: Option<Name>,
    pub productions: Vec<RsProduction>,
}

/// `[data_type_or_void] name [(tf_port_list)] : rs_rule { | rs_rule } ;`
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RsProduction {
    pub name: Name,
    /// Its result type, `void` included, if it declares one.
    pub return_type: Option<TypeId>,
    /// Its formals, if it declares them (18.17.7).
    pub formals: Option<Vec<SubroutinePort>>,
    pub rules: Vec<RsRule>,
    pub tokens: TokenRange,
}

/// `rs_production_list [:= weight [rs_code_block]]` (18.17.1).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RsRule {
    /// `rand join [(expression)]` before the items (18.17.5): `Some` with
    /// its expression, if any.
    pub join: Option<Option<ExprId>>,
    pub items: Vec<RsProd>,
    pub weight: Option<ExprId>,
    pub weight_code: Option<StatementId>,
}

/// One item of a production list: a production, which is a name or a call
/// with arguments (18.17.7), a code block, or a production control
/// (18.17.2-18.17.4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RsProd {
    Item(ExprId),
    Code(StatementId),
    If {
        condition: ExprId,
        then: ExprId,
        otherwise: Option<ExprId>,
    },
    Repeat {
        count: ExprId,
        item: ExprId,
    },
    Case {
        selector: ExprId,
        items: Vec<RsCaseItem>,
    },
}

/// An item of a `case` production control; no labels for `default`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RsCaseItem {
    pub labels: Vec<ExprId>,
    pub item: ExprId,
}
