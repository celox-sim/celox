//! Statement-structured procedural bodies.
//!
//! `always`, `initial`, and subroutine bodies are converted statement by
//! statement into [`Stmt`] trees. Variables declared inside a body are
//! lexically scoped (IEEE 1800-2023 6.21): each receives a module-unique name
//! (`name@n`) and is collected as a [`LocalVariable`], so a local may shadow a
//! module signal or share its name with a local of another process.

use super::*;
mod assertions;
mod assign_statements;
mod call_statements;
mod class_methods;
mod control;
pub(in crate::ast) mod covergroup_sites;
pub(super) mod covergroup_subroutines;
mod disable_target;
mod display_formats;
mod effects;
mod embedded;
pub(super) mod external_disables;
mod final_procedures;
mod foreach;
mod global_future;
mod initial_processes;
mod intra_assignment;
mod leaf_statements;
pub(super) mod locals;
mod loops;
mod multiclock;
mod ordering;
mod pattern_match;
use foreach::ForeachLoop;
pub(super) mod dpi_reports;
mod pla;
mod places;
pub(super) mod randomization;
mod randsequence;
pub(super) mod references;
mod repetition;
mod sequence_event;
mod sequence_windows;
pub(crate) mod static_references;
pub(in crate::ast) mod subroutines;
mod synchronous_drives;
pub(super) mod timed_tasks;
mod timing;
mod until;
use crate::procedural::{
    CaseItemBase, CaseKind, CaseLabel, EventEdge, EventItemBase, LoopKind, ParamDirection,
    SystemTaskArg,
};
use assertions::{assertion_failure, attribute_reports, deferred_action};
pub(super) use class_methods::*;
use display_formats::*;
pub(super) use embedded::{ClockSelections, assertion_clock_uses};
pub(crate) use initial_processes::process_site;
pub(super) use initial_processes::*;
pub(super) use places::*;
pub(super) use subroutines::*;

/// One lexical scope: the locals it declares and the bindings they shadow.
#[derive(Clone)]
struct Scope {
    entries: Vec<ScopeEntry>,
    /// The types that the typedefs of the scope shadow, in declaration
    /// order.
    shadowed_types: Vec<(String, Option<Type>)>,
}

#[derive(Clone)]
struct ScopeEntry {
    source: String,
    unique: Option<String>,
    shadowed_dimensions: Option<VariableDimensions>,
    /// The marker of the clocking block of the name, which a declaration
    /// of the name hides with the block (see `clocking::is_block`).
    shadowed_marker: Option<VariableDimensions>,
    shadowed_constant_type: Option<semantic_types::ConstantType>,
    shadowed_constants: Vec<(String, Option<i128>)>,
    shadowed_literal: Option<String>,
    shadowed_parameter_value: Option<Expr>,
    shadowed_array_parameter_value: Option<Expr>,
    shadowed_signedness: Option<bool>,
    /// Whether the name was one of `class_static_members` before this
    /// entry bound it: restored when the scope ends; `None` when the entry
    /// left the set as it was.
    shadowed_static_member: Option<bool>,
}

/// Default storage must exist before a declaration initializer can use it.
#[derive(Clone, Debug)]
pub(super) enum StaticInitializer {
    StorageDefault(Stmt),
    Declaration(Stmt),
}

/// Per-module state shared by every body converted in that module.
pub(super) struct BodyState<'a> {
    pub locals: &'a mut Vec<LocalVariable>,
    pub counter: &'a mut usize,
    /// Positional argument names of each subroutine, for named arguments.
    pub subroutine_params: &'a HashMap<String, Vec<String>>,
    /// The argument directions of each subroutine.
    pub subroutine_directions: &'a lifetimes::Directions,
    /// Whether the variables of the scope's subroutines and blocks are
    /// automatic by default (IEEE 1800-2023 6.21).
    pub automatic: bool,
    /// The locals declared with a static lifetime: their unique names and
    /// types.
    pub statics: Vec<(String, Type)>,
    /// Bound and source names of local constants, including automatic ones.
    pub const_locals: Vec<(String, String)>,
    /// The statics declared with the `static` keyword.
    pub explicit_statics: HashSet<String>,
    /// The variables with a static lifetime of each subroutine lowered so
    /// far, by its owner name (see `BodyBuilder::set_owner`): by the names
    /// they are declared with, their unique names and types, which a
    /// hierarchical name `f.v` reaches (IEEE 1800-2023 23.6, see
    /// `static_references`).
    pub subroutine_statics: HashMap<String, HashMap<String, (String, Type)>>,
    /// Function static declarations initialized once at time zero.
    pub static_initializers: Vec<StaticInitializer>,
    /// Constant calls get a fresh frame, even for static declarations (13.4.3).
    pub constant_evaluation: bool,
    /// The functions called in concurrent assertion operands, whose bodies
    /// `timed_tasks::classify` checks against IEEE 1800-2023 16.6 once
    /// every subroutine of the scope is known.
    pub assertion_callees: Vec<String>,
    /// The named blocks a `disable` ends from outside them (9.6.2).
    pub disables: external_disables::ExternalDisables,
}

/// The methods of the classes of a scope that a pass over its subroutines
/// lowers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClassMethods {
    /// Every method, with the dispatchers, constructors and helpers of each
    /// class, to execute them.
    All,
    /// The static functions: a constant function call has no object to call
    /// another method on (IEEE 1800-2023 8.10, 13.4.3).
    StaticFunctions,
    /// None: the pass describes the subroutines of the scope itself.
    None,
}

/// What a pass over the classes of a package lowered, which the next
/// analysis of the package takes over for the classes that cannot have
/// changed: a package is analyzed again for each scope that asks for
/// specializations of its classes (IEEE 1800-2023 8.25).
#[derive(Debug, Default)]
pub(in crate::ast) struct Lowered {
    /// By the names of the classes.
    classes: HashMap<String, std::sync::Arc<LoweredClass>>,
    /// The classes the pass saw, of the package and of its imports.
    known: HashSet<String>,
    /// The number after those of the locals the pass named.
    pub counter: usize,
}

#[cfg(test)]
thread_local! {
    /// Classes whose methods a pass over the classes of a scope lowered,
    /// rather than took over from the last analysis.
    pub(in crate::ast) static CLASS_LOWERINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Lower every class in every analysis, to compare with the analyses
    /// that take classes over.
    pub(in crate::ast) static LOWER_EVERY_CLASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a test asked for [`LOWER_EVERY_CLASS`].
fn lower_every_class() -> bool {
    #[cfg(test)]
    return LOWER_EVERY_CLASS.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// What lowering the methods of one class made.
struct LoweredClass {
    methods: Converted<Vec<Subroutine>>,
    locals: Vec<LocalVariable>,
    statics: Vec<(String, Type)>,
    const_locals: Vec<(String, String)>,
    explicit_statics: Vec<String>,
    static_initializers: Vec<StaticInitializer>,
    inline_randomizations: Vec<classes::constraints::Inline>,
}

impl std::fmt::Debug for LoweredClass {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LoweredClass")
            .field("methods", &self.methods.as_ref().map(Vec::len))
            .finish_non_exhaustive()
    }
}

/// Where the records of a pass stand before a class is lowered.
struct Mark {
    locals: usize,
    statics: usize,
    const_locals: usize,
    explicit_statics: HashSet<String>,
    static_initializers: usize,
    inline_randomizations: usize,
}

impl Mark {
    fn of(session: &Session, state: &BodyState<'_>) -> Self {
        Self {
            locals: state.locals.len(),
            statics: state.statics.len(),
            const_locals: state.const_locals.len(),
            explicit_statics: state.explicit_statics.clone(),
            static_initializers: state.static_initializers.len(),
            inline_randomizations: session.inline_randomizations.len(),
        }
    }
}

impl LoweredClass {
    /// What lowering a class to `methods` recorded since `mark`.
    fn since(
        mark: Mark,
        methods: Converted<Vec<Subroutine>>,
        session: &Session,
        state: &BodyState<'_>,
    ) -> Self {
        Self {
            methods,
            locals: state.locals[mark.locals..].to_vec(),
            statics: state.statics[mark.statics..].to_vec(),
            const_locals: state.const_locals[mark.const_locals..].to_vec(),
            explicit_statics: state
                .explicit_statics
                .difference(&mark.explicit_statics)
                .cloned()
                .collect(),
            static_initializers: state.static_initializers[mark.static_initializers..].to_vec(),
            inline_randomizations: session.inline_randomizations[mark.inline_randomizations..]
                .to_vec(),
        }
    }

    /// Record again what lowering the class recorded.
    fn replay(&self, session: &mut Session, state: &mut BodyState<'_>) {
        state.locals.extend(self.locals.iter().cloned());
        state.statics.extend(self.statics.iter().cloned());
        state.const_locals.extend(self.const_locals.iter().cloned());
        state
            .explicit_statics
            .extend(self.explicit_statics.iter().cloned());
        state
            .static_initializers
            .extend(self.static_initializers.iter().cloned());
        session
            .inline_randomizations
            .extend(self.inline_randomizations.iter().cloned());
    }
}

/// The package whose classes a pass over `tree` lowers for every scope
/// that uses them, when it is one: the first analysis of a package that
/// other scopes may ask for specializations.
fn reused_package(
    tree: &AnalysisContext<'_>,
    session: &Session,
    state: &BodyState<'_>,
    symbolic_parameters: &HashSet<String>,
    class_methods: ClassMethods,
) -> Option<String> {
    (class_methods == ClassMethods::All
        && !state.constant_evaluation
        && symbolic_parameters.is_empty()
        && !lower_every_class())
    .then_some(tree.package.as_deref())
    .flatten()
    .map(|package| classes::foreign::owner_key(package, tree.syntax_tree))
    .filter(|owner| session.foreign.owns(owner))
}

/// The number the locals of the scope of `tree` are named from: after
/// those of the classes its analysis may take over from the last one.
pub(super) fn first_local(tree: &AnalysisContext<'_>, session: &Session) -> usize {
    tree.package
        .as_deref()
        .map(|package| classes::foreign::owner_key(package, tree.syntax_tree))
        .and_then(|owner| session.foreign.lowered(&owner))
        .map_or(0, |lowered| lowered.counter)
}

/// The classes that a class which `previous` did not know is or extends:
/// their dispatchers, casts and randomization are over classes that pass
/// did not see (IEEE 1800-2023 8.20), so they are lowered again. None when
/// a class cannot be made, whose bases are not known then.
fn outdated_classes(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    previous: &Lowered,
    known: &HashSet<String>,
) -> Option<HashSet<String>> {
    let mut outdated = HashSet::default();
    let mut pending = known
        .iter()
        .filter(|name| !previous.known.contains(*name))
        .cloned()
        .collect::<Vec<_>>();
    while let Some(name) = pending.pop() {
        if !outdated.insert(name.clone()) {
            continue;
        }
        let class = classes::class(tree, session, &name, const_env, type_aliases).ok()?;
        pending.extend(class.base.iter().chain(&class.interfaces).cloned());
    }
    Some(outdated)
}

/// The statements and condition of a `for` loop header. A condition with
/// increment or decrement operators is the `prologue` of each iteration
/// instead (see [`BodyBuilder::loop_condition`]).
struct ForHeader {
    init: Vec<Stmt>,
    condition: Option<Expr>,
    prologue: Vec<Stmt>,
    steps: Vec<Stmt>,
}

/// The context a body is analyzed in, which a [`BodyBuilder`] holds and
/// passes on: copying it copies no context.
#[derive(Clone)]
enum BodyContext<'t> {
    /// The context of the scope the body belongs to.
    Scope(&'t AnalysisContext<'t>),
    /// The context of a block that imports packages: an enclosing one with
    /// the block's imports (IEEE 1800-2023 26.3).
    Block(std::sync::Arc<AnalysisContext<'t>>),
}

impl<'t> std::ops::Deref for BodyContext<'t> {
    type Target = AnalysisContext<'t>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Scope(tree) => tree,
            Self::Block(tree) => tree,
        }
    }
}

/// The identity of a named block in a subroutine, including its own
/// task body when a caller can end the whole task.
fn subroutine_block_id(owner: &str, declaration: usize) -> u64 {
    fxhash::hash64(&(owner, declaration)) | 1 << 63
}

/// Converts the statements of one procedural body.
pub(super) struct BodyBuilder<'s, 't, 'a> {
    /// The context the body is analyzed in.
    tree: BodyContext<'t>,
    /// The contexts that the imports of the blocks being lowered replaced,
    /// each with the depth of the block's scope, innermost last.
    outer_contexts: Vec<(usize, BodyContext<'t>)>,
    pub(super) session: &'s mut Session,
    dims: PackedDimensions,
    names: Names,
    state: &'s mut BodyState<'a>,
    type_aliases: TypeAliases,
    /// The kind of body, for the system tasks it may call.
    body: system_functions::Body,
    /// Whether the body is a subroutine's, whatever `body` a detached
    /// fork has made of it while its branches are converted.
    subroutine: bool,
    /// Whether the body's variables are automatic by default.
    automatic: bool,
    /// Whether the process runs its body again, as an `always` process
    /// does: a fork it starts can start again in its next run, which the
    /// `body` a detached branch changes cannot show.
    repeating: bool,
    task_timing: bool,
    /// While a delayed nonblocking assignment's delay control is being
    /// converted: that delay schedules an update without suspending, so a
    /// delay control is allowed in an `always` body for it (IEEE
    /// 1800-2023 9.4.5).
    delayed_nonblocking: bool,
    /// The shape of the function's result, the target of its return values:
    /// patterns take their shape from it (10.9) and streams align to it
    /// (11.4.14).
    return_shape: Option<VariableDimensions>,
    /// Fixed arrays of this body whose static storage has an implicit default.
    static_array_locals: HashSet<String>,
    /// The formals of the subroutine that are references (`ref`), which
    /// name the actual's storage rather than a local of their own (IEEE
    /// 1800-2023 13.5.2).
    reference_formals: HashSet<String>,
    /// Whether the function's result is a chandle, `None` without a result.
    return_chandle: Option<bool>,
    /// The bodies of the processes that a concurrent assertion needs beside
    /// the process the builder lowers: those that record a disable condition
    /// becoming true between the ticks of its clock (see
    /// `assertions::DisableHistory`), and sequence endpoint notifications.
    pub(super) disable_watchers: Vec<Vec<Stmt>>,
    /// The ticks and sampled value functions of each explicit clock
    /// of a multiclocked sequence (see `multiclock`).
    pub(super) multiclock_watchers: Vec<Vec<Stmt>>,
    /// Final procedures that resolve pending concurrent assertion attempts.
    pub(super) assertion_finals: Vec<Vec<Stmt>>,
    /// Whether the body is that of a module's concurrent assertion, whose
    /// process runs the assertion's actions; an `expect` is a statement of
    /// the procedure that holds it (16.17).
    pub(super) concurrent_assertion: bool,
    /// Procedural concurrent assertions queued by this always procedure.
    embedded: Option<embedded::EmbeddedAssertions>,
    pub(super) sensitivity_body: Vec<Stmt>,
    /// Only edge-triggered processes need to distinguish calls within
    /// immediate assertions from calls in the rest of the body.
    pub(super) clock_assertion_calls: Option<Vec<(String, Vec<bool>)>>,
    /// The name of the subroutine whose body this is, which the names of
    /// its variables carry (see [`Self::declare_static`], [`Self::declare`]).
    owner: Option<String>,
    /// The variables of the subroutine [`Self::declare`] named so far.
    owned_locals: usize,
    /// The named blocks enclosing the current statement that a `disable`
    /// can leave (9.6.2): their labels and block ids, innermost last, and
    /// whether a `disable` in the body has named the block. Only such a
    /// block stays a block in the statement tree.
    pub(super) named_blocks: Vec<(String, u64, bool)>,
    /// The named fork-branch blocks a `disable` in a sibling branch can
    /// kill (9.6.2): their labels, the hidden variables holding each
    /// branch's process handle and whether it is armed, and whether a
    /// `disable` has named the branch. Only such a branch takes a handle.
    pub(super) fork_blocks: Vec<(String, String, String, bool)>,
    /// The `randsequence` statements being expanded around the statement
    /// being lowered (see `randsequence`).
    pub(super) randsequence_depth: usize,
    /// The productions the outermost `randsequence` statement being
    /// expanded has expanded so far (see `randsequence`).
    pub(super) randsequence_expanded: usize,
    /// The `break` and `return` statements of the `randsequence` code
    /// block being lowered that leave the statement or a production, and
    /// how each leaves (see `randsequence`).
    pub(super) randsequence_exits: HashMap<celox_sv_syntax::StatementId, randsequence::Exit>,
    /// Statements a pattern predicate in a value context generated, to
    /// run before the statement that holds the value (see
    /// `pattern_match::pattern_value`), and the hidden result variable of
    /// each such expression, by its syntax id.
    pub(super) pattern_prelude: Vec<Stmt>,
    pub(super) pattern_results: HashMap<celox_sv_syntax::ExprId, Expr>,
    pattern_truth: HashMap<celox_sv_syntax::ExprId, String>,
    /// The determined-true tests of the conditional arms a pattern
    /// value is being converted inside, innermost last: a nested
    /// pattern's setup runs only where its arm is selected.
    pub(super) pattern_guards: Vec<Expr>,
}

/// The names a body declares: its scopes of locals, innermost last, and
/// the values of its local parameters.
/// The tables of a body of a method of a class once it entered the
/// class's scope (see [`BodyBuilder::enter_class_scope`]), which every
/// method of the class starts from: the names of the class's properties
/// and methods hide those of the design element (IEEE 1800-2023 8.5,
/// 23.9). Hiding them takes the same work for each method, so a class's
/// methods share it.
pub(super) struct ClassScope {
    dims: PackedDimensions,
    names: Names,
    type_aliases: TypeAliases,
    /// The constants of the scope that declares the class, which ending
    /// the class's scope would restore.
    pub(super) outer_env: SharedEnv,
}

impl ClassScope {
    /// The tables of a body of a method of `class` with the tables `dims`
    /// of the scope that declares it.
    pub(super) fn new(
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dims: &PackedDimensions,
        state: &mut BodyState<'_>,
        class: &classes::Class,
    ) -> Self {
        let mut builder = BodyBuilder::new_unbound(
            tree,
            session,
            dims,
            state,
            system_functions::Body::Subroutine,
        );
        let outer_env = builder.dims.const_env.clone();
        builder.push_scope();
        builder.enter_class_members(class);
        if let Some(sink) = builder.dims.locator_locals.take() {
            sink.close(builder.session);
        }
        Self {
            dims: builder.dims.clone(),
            names: builder.names.clone(),
            type_aliases: builder.type_aliases.clone(),
            outer_env,
        }
    }
}

#[derive(Clone)]
pub(super) struct Names {
    scopes: Vec<Scope>,
    /// The values of the local parameters declared in the body.
    local_constants: HashMap<String, String>,
}

impl Names {
    fn lookup(&self, source: &str) -> Option<&str> {
        for scope in self.scopes.iter().rev() {
            if let Some(entry) = scope
                .entries
                .iter()
                .rev()
                .find(|entry| entry.source == source)
            {
                // A parameter in an inner block also hides an outer variable.
                return entry.unique.as_deref();
            }
        }
        None
    }

    /// Whether a scope of the body declares `source`: a variable or a local
    /// parameter.
    fn binds(&self, source: &str) -> bool {
        self.scopes
            .iter()
            .any(|scope| scope.entries.iter().any(|entry| entry.source == source))
    }

    fn rename_name(&self, name: &mut String) {
        if name.starts_with(scope::QUALIFIED_MODULE_SIGNAL) {
            name.drain(..scope::QUALIFIED_MODULE_SIGNAL.len());
        } else if let Some(unique) = self.lookup(name) {
            *name = unique.to_string();
        }
    }

    /// The literal value of a local parameter that `name` refers to.
    fn local_constant(&self, name: &str) -> Option<&String> {
        if self.lookup(name).is_some() {
            return None;
        }
        self.local_constants.get(name)
    }

    fn rename_const(&self, expr: &mut ConstExpr) {
        rename_const_idents(expr, &mut |name| self.rename_ident(name));
    }

    fn rename_expr(&self, expr: &mut Expr) {
        rename_expr_idents(expr, &mut |name| self.rename_ident(name));
    }

    /// Rename a referenced local, or return the value of a local parameter.
    fn rename_ident(&self, name: &mut String) -> Option<String> {
        match self.local_constant(name) {
            Some(value) => Some(value.clone()),
            None => {
                self.rename_name(name);
                None
            }
        }
    }

    fn rename_lvalue(&self, lvalue: &mut LValue) {
        match lvalue {
            // `OBJECT_VALUE` names no local, and keeps its name.
            LValue::Object {
                place,
                select,
                guards,
                ..
            } => {
                for expr in place.exprs_mut().into_iter().chain(guards) {
                    self.rename_expr(expr);
                }
                self.rename_lvalue(select);
            }
            LValue::Ident(name) => self.rename_name(name),
            LValue::Select {
                name,
                msb,
                lsb,
                array_slice_width,
                window,
                ..
            } => {
                self.rename_name(name);
                self.rename_const(msb);
                self.rename_const(lsb);
                if let Some(width) = array_slice_width {
                    self.rename_const(width);
                }
                // The position of a run-time element names the index.
                if let Some(at) = window.as_mut().and_then(|window| window.at.as_mut()) {
                    self.rename_const(at);
                }
            }
        }
    }
}

/// The packed and unpacked shape of a declared type, as selects see it,
/// bound to the semantic type the type was bound to.
pub(super) fn dimensions_from_type(r#type: &Type) -> VariableDimensions {
    VariableDimensions::bound_to(
        VariableShape {
            chandle: r#type.is_chandle(),
            randomizable: r#type.container().is_none() && !r#type.holds_chandle(),
            real: matches!(r#type.kind(), TypeKind::Real | TypeKind::Shortreal),
            shortreal: matches!(r#type.kind(), TypeKind::Shortreal),
            string: matches!(r#type.kind(), TypeKind::String),
            packed: dimensions::signal_packed_dimension_widths(r#type.packed_ranges()),
            unpacked: unpacked_dimension_widths(r#type.unpacked_ranges()),
            signed: r#type.is_signed(),
            is_2state: matches!(
                r#type.kind(),
                TypeKind::Bit
                    | TypeKind::Chandle
                    | TypeKind::Real
                    | TypeKind::Shortreal
                    | TypeKind::String
                    | TypeKind::Object
                    | TypeKind::Process
                    | TypeKind::Event
            ),
            members: r#type.members.clone(),
            signed_element_depth: r#type.signed_element_depth,
            declared: type_names::Declared::new(r#type),
        },
        r#type,
    )
}

/// A declaration whose type can be resolved in its own lexical environment.
pub(super) fn bound_dimensions_from_type(
    ty: &Type,
    functions: &const_functions::ConstantFunctions,
    table: &mut semantic_types::TyTable,
    env: &ConstEnv,
) -> VariableDimensions {
    let mut shape = dimensions_from_type(ty);
    shape.bind_type(table, functions, env);
    shape
}

/// `r#type` with the constants of its declaration scope substituted into its
/// ranges, so it keeps its meaning outside that scope.
pub(super) fn scoped_type(mut r#type: Type, const_env: &ConstEnv) -> Type {
    // The constants of the declaring scope become their values, which keeps
    // the semantic type.
    let shape = r#type.shape_keeping_binding();
    for range in &mut shape.packed_ranges {
        range.left = substitute_dimension_constants(range.left.clone(), const_env);
        range.right = substitute_dimension_constants(range.right.clone(), const_env);
    }
    for range in &mut shape.unpacked_ranges {
        range.left = substitute_dimension_constants(range.left.clone(), const_env);
        range.right = substitute_dimension_constants(range.right.clone(), const_env);
        range.size = range
            .size
            .take()
            .map(|size| substitute_dimension_constants(size, const_env));
    }
    r#type
}

/// Apply `rename` to each identifier of `expr`; one for which it returns a
/// literal is replaced by that literal.
pub(super) fn rename_const_idents(
    expr: &mut ConstExpr,
    rename: &mut impl FnMut(&mut String) -> Option<String>,
) {
    match expr {
        ConstExpr::Ident(name) => {
            if let Some(value) = rename(name) {
                *expr = ConstExpr::Literal(value);
            }
        }
        ConstExpr::Literal(_) => {}
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            rename_const_idents(expr, rename);
            rename_const_idents(msb, rename);
            rename_const_idents(lsb, rename);
        }
        ConstExpr::Select { expr, bit } => {
            rename_const_idents(expr, rename);
            rename_const_idents(bit, rename);
        }
        ConstExpr::Function { args, .. } => {
            args.iter_mut()
                .for_each(|arg| rename_const_idents(arg, rename));
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
            rename_const_idents(expr, rename)
        }
        ConstExpr::Binary { left, right, .. } => {
            rename_const_idents(left, rename);
            rename_const_idents(right, rename);
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            rename_const_idents(condition, rename);
            rename_const_idents(then_expr, rename);
            rename_const_idents(else_expr, rename);
        }
    }
}

/// [`rename_const_idents`] for an expression and the positions it selects.
pub(super) fn rename_expr_idents(
    expr: &mut Expr,
    rename: &mut impl FnMut(&mut String) -> Option<String>,
) {
    match expr {
        Expr::Ident(name) => {
            if let Some(value) = rename(name) {
                *expr = Expr::Literal(value);
            }
        }
        Expr::Literal(_) => {}
        Expr::Select { expr, msb, lsb, .. } => {
            rename_expr_idents(expr, rename);
            rename_const_idents(msb, rename);
            rename_const_idents(lsb, rename);
        }
        Expr::Concat(parts) => parts
            .iter_mut()
            .for_each(|part| rename_expr_idents(part, rename)),
        Expr::RepeatConcat { count, parts } => {
            rename_const_idents(count, rename);
            parts
                .iter_mut()
                .for_each(|part| rename_expr_idents(part, rename));
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => rename_expr_idents(expr, rename),
        Expr::Binary { left, right, .. } => {
            rename_expr_idents(left, rename);
            rename_expr_idents(right, rename);
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            rename_expr_idents(condition, rename);
            rename_expr_idents(then_expr, rename);
            rename_expr_idents(else_expr, rename);
        }
        Expr::Call { args, .. } => args
            .iter_mut()
            .flatten()
            .for_each(|arg| rename_expr_idents(arg, rename)),
        Expr::Inside { expr, items } => {
            rename_expr_idents(expr, rename);
            for item in items {
                match item {
                    InsideItem::Value(value) => rename_expr_idents(value, rename),
                    InsideItem::Range { low, high } => {
                        rename_expr_idents(low, rename);
                        rename_expr_idents(high, rename);
                    }
                }
            }
        }
    }
}

/// The `int` type of a loop variable declared by `foreach`.
pub(super) fn int_type() -> Type {
    Type::from(TypeShape {
        kind: TypeKind::Bit,
        is_signed: true,
        packed_ranges: vec![PackedRange::new(
            ConstExpr::Literal("31".to_string()),
            ConstExpr::Literal("0".to_string()),
        )],
        unpacked_ranges: Vec::new(),
        members: Default::default(),
        signed_element_depth: None,
        keyword: type_names::Keyword::new("int"),
    })
}

impl Drop for BodyBuilder<'_, '_, '_> {
    fn drop(&mut self) {
        self.flush_locator_locals();
        if let Some(sink) = &self.dims.locator_locals {
            sink.close(self.session);
        }
    }
}

impl<'s, 't, 'a> BodyBuilder<'s, 't, 'a> {
    /// The syntax tree of the body's scope, for as long as the scope's
    /// context lives, whichever context the builder holds.
    fn syntax(&self) -> &'t SyntaxTree {
        self.tree.syntax_tree
    }

    pub(super) fn new(
        tree: &'t AnalysisContext<'t>,
        session: &'s mut Session,
        dims: &PackedDimensions,
        state: &'s mut BodyState<'a>,
        body: system_functions::Body,
    ) -> Self {
        let mut builder = Self::new_unbound(tree, session, dims, state, body);
        // A class whose layout fails is rejected where it is used.
        let _ = builder.bind_static_references();
        builder
    }

    /// [`Self::new`] without the bindings of the static variables of
    /// subroutines (see [`Self::bind_static_references`]).
    fn new_unbound(
        tree: &'t AnalysisContext<'t>,
        session: &'s mut Session,
        dims: &PackedDimensions,
        state: &'s mut BodyState<'a>,
        body: system_functions::Body,
    ) -> Self {
        let type_aliases = (*dims.type_aliases).clone();
        Self::with_tables(
            tree,
            session,
            dims.clone(),
            Names {
                scopes: vec![Scope {
                    entries: Vec::new(),
                    shadowed_types: Vec::new(),
                }],
                local_constants: HashMap::default(),
            },
            type_aliases,
            state,
            body,
        )
    }

    /// A builder of a body of a method of a class whose names `scope` holds
    /// (see [`ClassScope`]), as [`Self::new`] and [`Self::enter_class_scope`]
    /// in a scope of its own make it when they bind no static variable of a
    /// subroutine.
    pub(super) fn in_class_scope(
        tree: &'t AnalysisContext<'t>,
        session: &'s mut Session,
        scope: &ClassScope,
        state: &'s mut BodyState<'a>,
        body: system_functions::Body,
    ) -> Self {
        Self::with_tables(
            tree,
            session,
            scope.dims.clone(),
            scope.names.clone(),
            scope.type_aliases.clone(),
            state,
            body,
        )
    }

    fn with_tables(
        tree: &'t AnalysisContext<'t>,
        session: &'s mut Session,
        mut dims: PackedDimensions,
        names: Names,
        type_aliases: TypeAliases,
        state: &'s mut BodyState<'a>,
        body: system_functions::Body,
    ) -> Self {
        let automatic = state.automatic;
        dims.locator_locals = Some(locators::LocalSink::new(session, *state.counter));
        Self {
            automatic,
            repeating: body == system_functions::Body::Process,
            subroutine: body == system_functions::Body::Subroutine,
            task_timing: false,
            delayed_nonblocking: false,
            return_shape: None,
            static_array_locals: HashSet::default(),
            reference_formals: HashSet::default(),
            return_chandle: None,
            sensitivity_body: Vec::new(),
            clock_assertion_calls: None,
            disable_watchers: Vec::new(),
            multiclock_watchers: Vec::new(),
            assertion_finals: Vec::new(),
            concurrent_assertion: false,
            embedded: None,
            owner: None,
            owned_locals: 0,
            named_blocks: Vec::new(),
            fork_blocks: Vec::new(),
            randsequence_depth: 0,
            randsequence_expanded: 0,
            randsequence_exits: HashMap::default(),
            pattern_prelude: Vec::new(),
            pattern_results: HashMap::default(),
            pattern_truth: HashMap::default(),
            pattern_guards: Vec::new(),
            tree: BodyContext::Scope(tree),
            outer_contexts: Vec::new(),
            session,
            dims,
            names,
            state,
            type_aliases,
            body,
        }
    }

    /// Declare the locals that the array locator methods of the bound
    /// expressions use (see [`locators`]).
    pub(super) fn flush_locator_locals(&mut self) {
        if let Some(sink) = &self.dims.locator_locals {
            for local in sink.take(self.session) {
                // A call bound again declares the same locals.
                if !self
                    .state
                    .locals
                    .iter()
                    .any(|known| known.name == local.name)
                {
                    self.state.locals.push(local);
                }
            }
        }
    }

    fn push_scope(&mut self) {
        self.names.scopes.push(Scope {
            entries: Vec::new(),
            shadowed_types: Vec::new(),
        });
    }

    /// `bind` in the scope of the design element, as if none of the
    /// body's blocks and formals were declared: the bindings of a named
    /// sequence or property body are those of its declaration (IEEE
    /// 1800-2023 16.8).
    fn in_declaration_scope<T>(&mut self, bind: impl FnOnce(&mut Self) -> T) -> T {
        let dims = self.dims.clone();
        let type_aliases = self.type_aliases.clone();
        let names = self.names.clone();
        let tree = self.tree.clone();
        let outer_contexts = self.outer_contexts.clone();
        while !self.names.scopes.is_empty() {
            self.pop_scope();
        }
        let result = bind(self);
        self.dims = dims;
        self.type_aliases = type_aliases;
        self.names = names;
        self.tree = tree;
        self.outer_contexts = outer_contexts;
        result
    }

    /// Analyze the rest of the current block with the bindings of the
    /// import at source offset `offset` (see `ScopeSymbols::block_imports`):
    /// the block's context is the enclosing one with them, until the block
    /// ends. A block that imports nothing keeps the enclosing context.
    fn import_into_block(&mut self, offset: usize) {
        let imported = scope::imported(&self.tree);
        let Some(bound) = imported
            .block_imports
            .get(&offset)
            .filter(|bound| !bound.is_empty())
        else {
            return;
        };
        let mut layered = (*imported).clone();
        for (name, target) in bound {
            layered.alias(name, target);
            // A call of the name calls the package's subroutine or DPI
            // import, as a call of a name the scope imports does (see
            // `ScopeElaboration::rename_imported_calls`).
            if layered
                .subroutines
                .iter()
                .any(|subroutine| subroutine.name == *target)
                || layered
                    .dpi_imports
                    .iter()
                    .any(|import| import.name() == target.as_str())
            {
                layered.block_calls.insert(name.clone(), target.clone());
            }
            // The name denotes the package's constant or variable in the block:
            // a parameter or enumeration member, whose values `alias` copied
            // under the name, or a package state variable / constant array
            // signal whose qualified signal already lives in the module.
            let constants: Vec<(String, i128)> = layered
                .const_env
                .iter()
                .filter(|(key, _)| {
                    *key == name
                        || scope::split_marker(key).is_some_and(|(_, marked)| marked == name)
                })
                .map(|(key, value)| (key.clone(), *value))
                .collect();
            let signal = layered
                .state_signals
                .iter()
                .chain(&layered.signals)
                .find(|signal| signal.name == *target);
            let aggregate = signal
                .is_none()
                .then(|| self.dims.get(target).cloned())
                .flatten()
                .filter(|shape| shape.structure_declaration().is_some());
            if signal.is_some()
                || aggregate.is_some()
                || !constants.is_empty()
                || layered.parameter_values.contains_key(name)
            {
                let unique = (signal.is_some() || aggregate.is_some()).then(|| target.clone());
                let packed_count = signal.map_or(0, |signal| signal.r#type().packed_ranges.len());
                let entry = self.take_binding(name, unique, packed_count);
                if let Some(signal) = signal {
                    let shape = self.dims.get(target).cloned().unwrap_or_else(|| {
                        bound_dimensions_from_type(
                            signal.r#type(),
                            &self.tree.functions,
                            &mut self.session.types,
                            &self.dims.const_env,
                        )
                    });
                    self.dims.insert(name.clone(), shape);
                    self.dims
                        .expression_signedness
                        .insert(name.clone(), signal.r#type().is_signed());
                    if let Some(value) = self.dims.array_parameter_values.get(target).cloned() {
                        self.dims.array_parameter_values.insert(name.clone(), value);
                    }
                } else if let Some(shape) = aggregate {
                    let signed = self.dims.expression_signedness.get(target).copied();
                    let leaves = shape
                        .structure_declaration()
                        .map(|decl| decl.leaves())
                        .unwrap_or_default();
                    self.dims.insert(name.clone(), shape);
                    if let Some(signed) = signed {
                        self.dims.expression_signedness.insert(name.clone(), signed);
                    }
                    self.names
                        .scopes
                        .last_mut()
                        .expect("a body always has a scope")
                        .entries
                        .push(entry);
                    for leaf in leaves {
                        let local_leaf = leaf.name(name);
                        let target_leaf = leaf.name(target);
                        if let Some(leaf_shape) = self.dims.get(&target_leaf).cloned() {
                            let leaf_signed =
                                self.dims.expression_signedness.get(&target_leaf).copied();
                            let leaf_entry = self.take_binding(
                                &local_leaf,
                                Some(target_leaf),
                                leaf_shape.packed.len(),
                            );
                            self.dims.insert(local_leaf.clone(), leaf_shape);
                            if let Some(signed) = leaf_signed {
                                self.dims.expression_signedness.insert(local_leaf, signed);
                            }
                            self.names
                                .scopes
                                .last_mut()
                                .expect("a body always has a scope")
                                .entries
                                .push(leaf_entry);
                        }
                    }
                    continue;
                }
                for (key, value) in constants {
                    self.dims.const_env.insert(key, value);
                }
                if let Some(value) = layered.parameter_values.get(name) {
                    // A reference to it is its value, as one to a local
                    // parameter is: the scope's constants do not have it.
                    if let Expr::Literal(text) = value {
                        self.names
                            .local_constants
                            .insert(name.clone(), text.clone());
                    }
                    self.dims
                        .parameter_values
                        .insert(name.clone(), value.clone());
                }
                if let Some(binding) = layered.constant_types.get(name) {
                    self.dims
                        .constant_types
                        .insert(name.clone(), binding.clone());
                }
                self.names
                    .scopes
                    .last_mut()
                    .expect("a body always has a scope")
                    .entries
                    .push(entry);
            }
            // The name denotes the package's type in the block.
            if let Some(ty) = self.type_aliases.get(target).cloned() {
                let shadowed = self.type_aliases.insert(name.clone(), ty.clone());
                self.dims.type_aliases.insert(name.clone(), ty);
                self.names
                    .scopes
                    .last_mut()
                    .expect("a body always has a scope")
                    .shadowed_types
                    .push((name.clone(), shadowed));
            }
        }
        let context = self.tree.importing(Arc::new(layered));
        let outer = std::mem::replace(
            &mut self.tree,
            BodyContext::Block(std::sync::Arc::new(context)),
        );
        self.outer_contexts.push((self.names.scopes.len(), outer));
    }

    fn pop_scope(&mut self) {
        // The block's imports bind until the block ends.
        while let Some((depth, _)) = self.outer_contexts.last()
            && *depth >= self.names.scopes.len()
        {
            let (_, outer) = self.outer_contexts.pop().expect("an outer context");
            self.tree = outer;
        }
        let Some(scope) = self.names.scopes.pop() else {
            return;
        };
        for (name, shadowed) in scope.shadowed_types.into_iter().rev() {
            match shadowed {
                Some(ty) => {
                    self.type_aliases.insert(name.clone(), ty.clone());
                    self.dims.type_aliases.insert(name, ty);
                }
                None => {
                    self.type_aliases.remove(&name);
                    self.dims.type_aliases.remove(&name);
                }
            }
        }
        for entry in scope.entries.into_iter().rev() {
            match entry.shadowed_constant_type {
                Some(binding) => {
                    self.dims
                        .constant_types
                        .insert(entry.source.clone(), binding);
                }
                None if self.dims.constant_types.contains_key(&entry.source) => {
                    self.dims.constant_types.remove(&entry.source);
                }
                None => {}
            }
            for (key, value) in entry.shadowed_constants {
                if let Some(value) = value {
                    self.dims.const_env.insert(key, value);
                } else if self.dims.const_env.contains_key(&key) {
                    self.dims.const_env.remove(&key);
                }
            }
            match entry.shadowed_literal {
                Some(value) => {
                    self.names
                        .local_constants
                        .insert(entry.source.clone(), value);
                }
                None => {
                    self.names.local_constants.remove(&entry.source);
                }
            }
            match entry.shadowed_parameter_value {
                Some(value) => {
                    self.dims
                        .parameter_values
                        .insert(entry.source.clone(), value);
                }
                None if self.dims.parameter_values.contains_key(&entry.source) => {
                    self.dims.parameter_values.remove(&entry.source);
                }
                None => {}
            }
            match entry.shadowed_array_parameter_value {
                Some(value) => {
                    self.dims
                        .array_parameter_values
                        .insert(entry.source.clone(), value);
                }
                None if self.dims.array_parameter_values.contains_key(&entry.source) => {
                    self.dims.array_parameter_values.remove(&entry.source);
                }
                None => {}
            }
            match entry.shadowed_dimensions {
                Some(dimensions) => {
                    self.dims.insert(entry.source.clone(), dimensions);
                }
                None => {
                    self.dims.remove(&entry.source);
                }
            }
            if let Some(marker) = entry.shadowed_marker {
                self.dims
                    .insert(super::clocking::marker(&entry.source), marker);
            }
            let signedness = &mut self.dims.expression_signedness;
            match entry.shadowed_static_member {
                Some(true) => {
                    Arc::make_mut(&mut self.dims.class_static_members).insert(entry.source.clone());
                }
                Some(false) => {
                    Arc::make_mut(&mut self.dims.class_static_members).remove(&entry.source);
                }
                None => {}
            }
            match entry.shadowed_signedness {
                Some(signed) => {
                    signedness.insert(entry.source, signed);
                }
                None => {
                    signedness.remove(&entry.source);
                }
            }
        }
    }

    /// Declare a local in the innermost scope and return its unique name.
    /// One of a subroutine is named by the subroutine and the order of its
    /// declaration in it: every analysis that lowers the subroutine names it
    /// the same, and none names a variable of another subroutine so (see
    /// [`Self::declare_owned`]). The counter of the analysis names the
    /// others.
    pub(super) fn declare(&mut self, source: &str, r#type: Type) -> String {
        let unique = match &self.owner {
            Some(owner) => {
                let ordinal = self.owned_locals;
                self.owned_locals += 1;
                format!(
                    "{source}%{:016x}@{ordinal}",
                    fxhash::hash64(&(owner.as_str(), "local", ordinal))
                )
            }
            None => format!("{source}@{}", *self.state.counter),
        };
        let owned = self.owner.is_some();
        self.declare_as(source, r#type, unique, owned)
    }

    /// Name the variables of the body after subroutine `owner` (see
    /// [`Self::declare`]).
    pub(super) fn set_owner(&mut self, owner: String) {
        // The body is named anew: what its old sink collected is dropped
        // with it.
        if let Some(sink) = &self.dims.locator_locals {
            sink.close(self.session);
        }
        self.dims.locator_locals = Some(locators::LocalSink::owned(self.session, &owner));
        self.owner = Some(owner);
        self.owned_locals = 0;
    }

    /// Declare a local with a static lifetime, declared at token
    /// `declaration` of its syntax tree. A static variable is one object per
    /// declaration and owner (IEEE 1800-2023 6.21, 8.25): in a subroutine,
    /// its unique name is keyed by the subroutine's qualified name, which
    /// tells apart the package, class specialization and method, and by the
    /// declaration, so every analysis that declares it, of the package, of
    /// its state or of a module importing it, names the same variable, and
    /// no other owner's. A counter numbers the declarations of one analysis
    /// only. The key is a hash, since a name with `::` would read as a
    /// package item: `x%<key>@<declaration>`.
    pub(super) fn declare_static(
        &mut self,
        source: &str,
        r#type: Type,
        declaration: usize,
    ) -> String {
        let unique = self.declare_owned(source, r#type.clone(), declaration);
        self.register_static(source, &unique, r#type);
        unique
    }

    /// Record static variable `source` of the subroutine being lowered,
    /// named `unique`, of type `r#type`, for the hierarchical names that
    /// reach it (see `static_references`). The first of a name is the
    /// subroutine's own, before any of its nested blocks.
    pub(super) fn register_static(&mut self, source: &str, unique: &str, r#type: Type) {
        if let Some(owner) = &self.owner {
            self.state
                .subroutine_statics
                .entry(owner.clone())
                .or_default()
                .entry(source.to_owned())
                .or_insert_with(|| (unique.to_owned(), r#type));
        }
    }

    /// Declare a variable of the subroutine being lowered, declared at
    /// token `declaration`, and return its unique name: keyed by the
    /// subroutine's qualified name and the declaration, as a static
    /// variable is (see [`Self::declare_static`]), so that every analysis
    /// lowering the subroutine names it the same, whatever it counted
    /// before. Outside a subroutine, the counter names it.
    pub(super) fn declare_owned(
        &mut self,
        source: &str,
        r#type: Type,
        declaration: usize,
    ) -> String {
        let unique = match &self.owner {
            Some(owner) => format!(
                "{source}%{:016x}@{declaration}",
                fxhash::hash64(&(owner.as_str(), declaration))
            ),
            None => format!("{source}@{}", *self.state.counter),
        };
        let owned = self.owner.is_some();
        self.declare_as(source, r#type, unique, owned)
    }

    /// The identifier of the named block declared at token `declaration`
    /// of its syntax tree, which names the variables its `disable` shares
    /// between the activations of the block. A module lowers the
    /// subroutines of the packages it imports with its own, and each
    /// analysis numbers its declarations from zero, so a block of a
    /// subroutine is keyed as a static variable of it is (see
    /// [`Self::declare_static`]): by the subroutine's qualified name and
    /// the declaration, with the top bit set. A block of a process body
    /// takes the next number of its module's analysis, top bit clear.
    pub(super) fn block_id(&mut self, declaration: usize) -> u64 {
        let id = match &self.owner {
            Some(owner) => subroutine_block_id(owner, declaration),
            None => *self.state.counter as u64,
        };
        *self.state.counter += 1;
        id
    }

    fn declare_as(
        &mut self,
        source: &str,
        mut r#type: Type,
        unique: String,
        owned: bool,
    ) -> String {
        *self.state.counter += 1;
        // The local is declared in the scope the body binds in, which a
        // type made for it, such as a hidden temporary's or a `foreach`
        // index's, names (IEEE 1800-2023 6.18).
        semantic_types::bind_declared(
            &mut self.session.types,
            &self.tree.functions,
            &mut r#type,
            &self.dims.const_env,
        );
        self.bind_as(source, &r#type, &unique);
        self.state.locals.push(LocalVariable {
            name: unique.clone(),
            source_name: source.to_string(),
            r#type: super::ir_type(
                self.session,
                &self.tree.functions,
                scoped_type(r#type, &self.dims.const_env),
                &self.dims.const_env,
            ),
            owned,
        });
        unique
    }

    /// Bind `source` in the innermost scope to the local `unique` of type
    /// `r#type`, declared already.
    fn bind_as(&mut self, source: &str, r#type: &Type, unique: &str) {
        let shape = bound_dimensions_from_type(
            r#type,
            &self.tree.functions,
            &mut self.session.types,
            &self.dims.const_env,
        );
        let entry = self.take_binding(source, Some(unique.to_owned()), r#type.packed_ranges.len());
        self.dims.insert(source.to_string(), shape);
        self.dims
            .expression_signedness
            .insert(source.to_string(), r#type.is_signed());
        self.names
            .scopes
            .last_mut()
            .expect("a body always has a scope")
            .entries
            .push(entry);
    }

    /// Detach every view of a declaration before publishing the shadowing
    /// binding. Save only keys for this name, without copying a growing scope.
    fn take_binding(
        &mut self,
        source: &str,
        unique: Option<String>,
        packed_count: usize,
    ) -> ScopeEntry {
        // A qualified reference can still select the enclosing module signal
        // after this declaration hides its simple name (IEEE 1800-2023 23.6).
        if (!self.tree.imported.local_aliases.is_empty()
            || !self.syntax().declarations().clockings.is_empty())
            && let Some(shape) = self.dims.get(source)
            && !self.names.binds(source)
        {
            let qualified = format!("{}{source}", scope::QUALIFIED_MODULE_SIGNAL);
            let shape = shape.clone();
            if let Some(signed) = self.dims.expression_signedness.get(source).copied() {
                self.dims
                    .expression_signedness
                    .insert(qualified.clone(), signed);
            }
            self.dims.insert(qualified, shape);
        }
        let keys = parameters::binding_keys(source, &self.dims.const_env, packed_count);
        ScopeEntry {
            source: source.to_string(),
            unique,
            shadowed_constants: keys
                .into_iter()
                .map(|key| {
                    // Most names hide no constant: the shared tables are
                    // edited, and so copied, only for those that do.
                    let value = if self.dims.const_env.contains_key(&key) {
                        self.dims.const_env.remove(&key)
                    } else {
                        None
                    };
                    (key, value)
                })
                .collect(),
            shadowed_literal: self.names.local_constants.remove(source),
            shadowed_parameter_value: if self.dims.parameter_values.contains_key(source) {
                self.dims.parameter_values.remove(source)
            } else {
                None
            },
            shadowed_array_parameter_value: if self.dims.array_parameter_values.contains_key(source)
            {
                self.dims.array_parameter_values.remove(source)
            } else {
                None
            },
            shadowed_dimensions: self.dims.remove(source),
            shadowed_marker: {
                let marker = super::clocking::marker(source);
                if self.dims.get(&marker).is_some() {
                    self.dims.remove(&marker)
                } else {
                    None
                }
            },
            shadowed_constant_type: if self.dims.constant_types.contains_key(source) {
                self.dims.constant_types.remove(source)
            } else {
                None
            },
            shadowed_signedness: self.dims.expression_signedness.remove(source),
            // Any binding of the name hides a static property of it.
            shadowed_static_member: self
                .dims
                .class_static_members
                .contains(source)
                .then(|| Arc::make_mut(&mut self.dims.class_static_members).remove(source)),
        }
    }

    /// Hide the module-scope names that the properties and methods of
    /// `class` shadow inside its methods (IEEE 1800-2023 8.5, 23.9), until
    /// the scope ends.
    /// A static property's name is renamed to the module variable that holds
    /// it (IEEE 1800-2023 8.9).
    fn enter_class_scope(&mut self, class: &classes::Class) {
        self.enter_class_members(class);
        // `m.v` of a static variable of a method `m` of the class (23.6). A
        // class whose layout fails is rejected where it is used.
        let _ = self.bind_static_references();
    }

    /// [`Self::enter_class_scope`] without the bindings of the static
    /// variables of subroutines.
    fn enter_class_members(&mut self, class: &classes::Class) {
        self.dims.class_scope = Some(class.name.clone());
        let constants =
            classes::specializations::constant_types(&self.tree, self.session, &class.name);
        self.dims.constant_types.extend(constants);
        // The name of a property of unpacked structure type, whose members
        // are properties named by their member paths, is hidden too.
        let aggregates = class
            .aggregates
            .iter()
            .filter(|aggregate| !aggregate.name.contains('.'))
            .map(|aggregate| aggregate.name.as_str());
        // A method's name hides a module variable too, so that an
        // unqualified call names the method.
        let methods = class.methods.iter().map(|method| method.name.as_str());
        let default_hooks = classes::RANDOMIZATION_HOOKS
            .into_iter()
            .filter(|name| class.method(name).is_none());
        for name in class
            .properties
            .iter()
            .map(|property| property.name.as_str())
            .chain(aggregates)
            .chain(methods)
            .chain(default_hooks)
        {
            let entry = self.take_binding(name, None, 0);
            self.names
                .scopes
                .last_mut()
                .expect("a body always has a scope")
                .entries
                .push(entry);
        }
        for property in &class.statics {
            // A base's local static is not visible in the derived class (8.18).
            // Keep it out of the alias table so binding can diagnose its use.
            if property.local && property.owner != class.name {
                continue;
            }
            let shape = bound_dimensions_from_type(
                &property.r#type,
                &self.tree.functions,
                &mut self.session.types,
                &self.dims.const_env,
            );
            let mut entry = self.take_binding(
                &property.name,
                Some(property.variable.clone()),
                property.r#type.packed_ranges.len(),
            );
            // The name denotes the static property until the scope ends or
            // a local hides it.
            entry.shadowed_static_member.get_or_insert(false);
            Arc::make_mut(&mut self.dims.class_static_members).insert(property.name.clone());
            self.dims.insert(property.name.clone(), shape);
            self.dims
                .expression_signedness
                .insert(property.name.clone(), property.r#type.is_signed());
            self.names
                .scopes
                .last_mut()
                .expect("a body always has a scope")
                .entries
                .push(entry);
        }
    }

    fn rename_expr(&self, expr: &mut Expr) {
        self.names.rename_expr(expr);
    }

    fn rename_lvalue(&self, lvalue: &mut LValue) {
        self.names.rename_lvalue(lvalue);
    }

    fn native_value(&mut self, id: celox_sv_syntax::ExprId) -> Result<Expr, AnalyzerError> {
        self.native_value_in(id, None)
    }

    fn native_value_in(
        &mut self,
        id: celox_sv_syntax::ExprId,
        target: Option<&VariableDimensions>,
    ) -> Result<Expr, AnalyzerError> {
        self.prepare_pattern_values(id)?;
        if let Some(value) = self.pattern_value(id)? {
            return Ok(value);
        }
        let mut value = expression_binding::bind_value(
            id,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
            target,
        )?;
        self.rename_expr(&mut value);
        Ok(value)
    }

    /// [`Self::native_value`] of a value that may be a chandle: a condition
    /// tested as a Boolean, or a value compared or assigned as a chandle
    /// (IEEE 1800-2023 6.14).
    fn native_chandle_value(&mut self, id: celox_sv_syntax::ExprId) -> Result<Expr, AnalyzerError> {
        let mut value = expression_binding::bind_chandle_value(
            id,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
            None,
        )?;
        self.rename_expr(&mut value);
        Ok(value)
    }

    /// A scalar operand of a wait or concurrent assertion. Keep the
    /// ordinary value binder for patterns and legal handle comparisons.
    fn native_scalar_value(&mut self, id: celox_sv_syntax::ExprId) -> Converted<Expr> {
        expression_binding::check_chandle_array_operand(
            id,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
        )?;
        virtual_interfaces::check_operator(
            &self.tree,
            self.session,
            id,
            self.syntax().declarations(),
            &self.dims,
            "condition",
        )?;
        self.native_value(id)
    }

    fn native_condition(&mut self, id: celox_sv_syntax::ExprId) -> Converted<Expr> {
        let mut value = expression_binding::condition(id, &self.tree, self.session, &self.dims)?;
        self.rename_expr(&mut value);
        Ok(value)
    }

    /// The target `id` of a write, which may be a chandle if `chandle`.
    fn native_lvalue(
        &mut self,
        id: celox_sv_syntax::ExprId,
        chandle: bool,
    ) -> Result<(LValue, LValue), AnalyzerError> {
        let lowered = expression_binding::variable_lvalue(
            id,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
            chandle,
        )?;
        virtual_interfaces::check_target(&lowered)?;
        let mut renamed = lowered.clone();
        self.rename_lvalue(&mut renamed);
        Ok((lowered, renamed))
    }
}

/// Qualify the module-scope names of a statement for its generate scope.
pub(super) fn qualify_stmt(item: &generate::Item, stmt: &mut Stmt) {
    stmt.visit_mut(
        &mut |expr| item.expr(expr),
        &mut |lvalue| item.lvalue(lvalue),
        &mut |name| {
            if !name.contains('@') {
                *name = item.name(name);
            }
        },
    );
}

/// Replace parameters and genvars by their values.
pub(super) fn substitute_stmt_constants(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    stmt: &mut Stmt,
    const_env: &ConstEnv,
    literals: &HashMap<String, Expr>,
) {
    stmt.visit_mut(
        &mut |expr| {
            *expr = substitute_expr_constants_with_parameter_literals(
                tree,
                session,
                expr.clone(),
                const_env,
                literals,
            );
        },
        &mut |lvalue| {
            *lvalue = substitute_lvalue_constants(lvalue.clone(), const_env, literals);
        },
        &mut |_| {},
    );
}

/// Original invocation span of a native token range, when it belongs to one file.
pub(crate) fn source_span_in(
    tokens: celox_sv_syntax::TokenRange,
    native: &celox_sv_syntax::Declarations,
) -> Option<crate::procedural::SourceSpan> {
    let mut spans = native
        .token_slice()
        .get_range(tokens.range())?
        .filter(|token| !token.is_trivia())
        .map(|token| native.sources.invocation(token.origin));
    let first = spans.next()?;
    let path = &native.sources.file(first.file).path;
    let (mut start, mut end) = (first.start, first.end);
    for span in spans {
        // Multiple inclusions can give the same source path different IDs.
        if span.file != first.file && native.sources.file(span.file).path != *path {
            return None;
        }
        start = start.min(span.start);
        end = end.max(span.end);
    }
    let (logical_path, line, _) = native.sources.logical_location(first);
    Some(crate::procedural::SourceSpan {
        logical_path: logical_path.to_owned(),
        line,
        path: path.clone(),
        start,
        end,
    })
}

/// Original invocation span of a native token range, when it belongs to one file.
pub(crate) fn source_span(
    tokens: celox_sv_syntax::TokenRange,
    tree: &SyntaxTree,
) -> Option<crate::procedural::SourceSpan> {
    source_span_in(tokens, tree.declarations())
}

/// A `logic` vector of `width` bits.
pub(in crate::ast) fn vector_type(width: usize, signed: bool) -> Type {
    let mut r#type = Type::new(TypeKind::Logic);
    r#type.is_signed = signed;
    if width > 1 {
        r#type.packed_ranges = vec![PackedRange::new(
            ConstExpr::Literal((width - 1).to_string()),
            ConstExpr::Literal("0".into()),
        )];
    }
    r#type
}

#[cfg(test)]
mod enum_binding_tests;
