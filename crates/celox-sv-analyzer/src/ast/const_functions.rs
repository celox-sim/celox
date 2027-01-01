//! Constant function calls (IEEE 1800-2023 13.4.3).
//!
//! A function called with constant arguments inside a constant expression,
//! such as a parameter initializer or a range bound, is evaluated during
//! elaboration. The functions of the module being analyzed are installed for
//! the duration of its analysis; the constant evaluator consults them for
//! calls that are not system functions. Bodies are interpreted from their
//! procedural statements.

mod value;
use value::Value;
mod runtime;
pub(in crate::ast) use runtime::persistent_state_is_unobservable;
pub use runtime::{RuntimeConstantFunctions, RuntimeConstantTable};

use celox_design::FloatPrecision;
use num_bigint::BigUint;

use super::*;
use crate::procedural::{CaseKind, CaseLabel, LoopKind};
use crate::typecheck::ConstantEnvironment;

/// Bounds on one evaluation, so a non-terminating constant function fails
/// instead of hanging the analyzer.
const MAX_ITERATIONS: usize = 1_000_000;
const MAX_DEPTH: usize = 64;

/// A function whose calls in constant expressions are evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ConstantFunction {
    declared_result: Option<Arc<Type>>,
    params: Vec<(String, crate::ir::Type)>,
    argument_names: Vec<String>,
    argument_defaults: Vec<Option<Expr>>,
    return_var: Option<(String, crate::ir::Type)>,
    body: Vec<Stmt>,
}

pub(super) type ConstantFunctionTable = HashMap<String, ConstantFunction>;

/// Why functions are not constant functions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FunctionErrors {
    /// Every function of the module, when their declarations could not be
    /// converted at all.
    all: Option<AnalyzerError>,
    by_name: HashMap<String, AnalyzerError>,
}

/// What one constant evaluation has spent and may still spend, owned by the
/// evaluation and lent to each frame it opens.
#[derive(Default)]
pub(crate) struct Budget {
    /// How many calls the frame being evaluated is nested in.
    depth: usize,
    /// How many statements and loop iterations a runtime evaluation may
    /// still run; `None` outside one.
    fuel: Option<usize>,
    /// Whether a runtime evaluation runs a two-state build; `None` outside
    /// one.
    two_state: Option<bool>,
}

impl Budget {
    /// Spend one step of a runtime evaluation's fuel.
    fn charge(&mut self) -> Option<()> {
        if let Some(fuel) = &mut self.fuel {
            *fuel = fuel.checked_sub(1)?;
        }
        Some(())
    }
}

/// A numeric environment together with the functions visible at its call site.
pub(crate) struct Environment<'a> {
    pub(crate) constants: &'a dyn ConstantEnvironment,
    pub(crate) functions: &'a ConstantFunctions,
}

impl ConstantEnvironment for Environment<'_> {
    fn get(&self, name: &str) -> Option<&i128> {
        self.constants.get(name)
    }
    fn functions(&self) -> Option<&ConstantFunctions> {
        Some(self.functions)
    }
    fn literal(&self, name: &str) -> Option<&typecheck::IntegralLiteral> {
        self.constants.literal(name)
    }
}

/// Scalar real variables store IEEE bits in the frame. At expression boundaries
/// they read back as floating-point operands, including signed zero and NaN.
fn precision(ty: &crate::ir::Type) -> Option<FloatPrecision> {
    if !ty.unpacked_ranges().is_empty() {
        return None;
    }
    match ty.kind() {
        crate::ir::TypeKind::Real => Some(FloatPrecision::F64),
        crate::ir::TypeKind::Shortreal => Some(FloatPrecision::F32),
        _ => None,
    }
}

fn real_operand(value: &Value, precision: FloatPrecision) -> Option<ConstExpr> {
    let bits = *value.number()?;
    let (function, bits) = match precision {
        FloatPrecision::F64 => (SystemFunction::Bitstoreal, format!("64'h{:x}", bits as u64)),
        FloatPrecision::F32 => (
            SystemFunction::Bitstoshortreal,
            format!("32'h{:x}", bits as u32),
        ),
    };
    Some(ConstExpr::Function {
        callee: Callee::System(function),
        args: vec![ConstExpr::Literal(bits)],
        site: None,
    })
}

/// The functions of a module and the types of their locals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ConstantFunctions {
    functions: Arc<ConstantFunctionTable>,
    locals: Arc<HashMap<String, crate::ir::Type>>,
    /// Why the module's functions, or one of them by name, could not be
    /// converted: a call of such a function reports this.
    errors: Arc<FunctionErrors>,
    /// The names of the functions the scan of the sources found constant
    /// expressions may call, of which alone these are lowered (see
    /// [`constant_call_names`]); `None` when all are.
    scanned: Option<Arc<HashSet<String>>>,
    /// The file the cross-check of the scan reports to, when all functions
    /// are lowered to check it (see [`Self::check_scanned`]).
    report: Option<Arc<std::path::Path>>,
    /// Whether a call the scan missed fails the analysis also in a debug
    /// build (see [`Self::check_scanned`]).
    misses_fail: bool,
}

/// Why function `name` of `functions` could not be converted for constant
/// evaluation.
pub(super) fn conversion_error(functions: &ConstantFunctions, name: &str) -> Option<AnalyzerError> {
    functions
        .errors
        .by_name
        .get(name)
        .or(functions.errors.all.as_ref())
        .cloned()
}

/// The names of the formal arguments of each function of `functions`.
pub(super) fn argument_names(functions: &ConstantFunctions) -> HashMap<String, Vec<String>> {
    functions
        .functions
        .iter()
        .map(|(name, function)| (name.clone(), function.argument_names.clone()))
        .collect()
}

impl ConstantFunctions {
    /// The result declaration is available while binding parameter
    /// expressions, before the module's ordinary signatures are complete.
    pub(super) fn result_type(&self, name: &str) -> Option<&Type> {
        self.functions.get(name)?.declared_result.as_deref()
    }

    pub(crate) fn returns_real(&self, name: &str) -> bool {
        self.functions
            .get(name)
            .and_then(|f| precision(&f.return_var.as_ref()?.1))
            .is_some()
    }

    /// The integral width and signedness of constant function `name`'s return
    /// type, when it returns a packed integral value.
    pub(crate) fn return_type_in_env(
        &self,
        name: &str,
        constants: &dyn ConstantEnvironment,
    ) -> Option<(usize, bool)> {
        let (_, result) = self.functions.get(name)?.return_var.as_ref()?;
        if !result.unpacked_ranges().is_empty()
            || result.is_chandle()
            || matches!(
                result.kind(),
                crate::ir::TypeKind::Real
                    | crate::ir::TypeKind::Shortreal
                    | crate::ir::TypeKind::String
                    | crate::ir::TypeKind::Object
                    | crate::ir::TypeKind::Process
                    | crate::ir::TypeKind::Event
            )
        {
            return None;
        }
        let width = result.resolved_width().or_else(|| {
            let env = Environment {
                constants,
                functions: self,
            };
            typecheck::resolve_packed_width_in_env(result.packed_ranges(), &env)
        })?;
        Some((width, result.is_signed()))
    }

    /// The integral width and signedness of constant function `name`'s return
    /// type, when it returns a packed integral value.
    pub(super) fn return_type(&self, name: &str, const_env: &ConstEnv) -> Option<ExprType> {
        let (width, signed) = self.return_type_in_env(name, const_env)?;
        Some(ExprType { width, signed })
    }

    /// Check a real-valued call before retaining it as a symbolic initializer.
    pub(super) fn eval_real_expression(&self, expr: &Expr, constants: &ConstEnv) -> Option<f64> {
        let env = Environment {
            constants,
            functions: self,
        };
        Frame::new(&env, &mut Budget::default()).eval_real(expr)
    }

    /// Two empty environments can be built independently during parameter
    /// binding. Check their scan policy too, without comparing function ASTs.
    pub(super) fn same_for_generate(&self, other: &Self) -> bool {
        self.same(other)
            || (self.functions.is_empty()
                && self.locals.is_empty()
                && self.errors.all.is_none()
                && self.errors.by_name.is_empty()
                && self == other)
    }

    /// Whether `other` is these functions, not only equal ones.
    pub(super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.functions, &other.functions)
            && Arc::ptr_eq(&self.locals, &other.locals)
            && Arc::ptr_eq(&self.errors, &other.errors)
    }
}

pub(super) fn is_constant_function(functions: &ConstantFunctions, name: &str) -> bool {
    functions.check_scanned(name);
    functions.functions.contains_key(name)
}

/// The module-scope functions of a module, for constant evaluation. When
/// their bodies cannot be converted, there are none, and the reason is kept
/// for the calls of them.
impl ConstantFunctions {
    pub(crate) fn warnings(&self) -> Vec<super::warnings::AnalyzerWarning> {
        let mut warnings = Vec::new();
        for function in self.functions.values() {
            for statement in &function.body {
                statement.walk(&mut |statement| {
                    if let Stmt::SystemTask {
                        task: crate::system_functions::SystemTask::Exit,
                        site,
                        ..
                    } = statement
                    {
                        super::warnings::append(
                            &mut warnings,
                            [super::warnings::AnalyzerWarning::ExitOutsideProgram {
                                site: site.clone(),
                            }],
                        );
                    }
                });
            }
        }
        warnings.sort_by(|left, right| match (left, right) {
            (
                super::warnings::AnalyzerWarning::ExitOutsideProgram { site: left },
                super::warnings::AnalyzerWarning::ExitOutsideProgram { site: right },
            ) => left.cmp(right),
            (
                super::warnings::AnalyzerWarning::MixedTimescale { element: left, .. },
                super::warnings::AnalyzerWarning::MixedTimescale { element: right, .. },
            ) => left.cmp(right),
            (super::warnings::AnalyzerWarning::MixedTimescale { .. }, _) => {
                std::cmp::Ordering::Less
            }
            (_, super::warnings::AnalyzerWarning::MixedTimescale { .. }) => {
                std::cmp::Ordering::Greater
            }
            // This collector emits only ExitOutsideProgram warnings.
            _ => std::cmp::Ordering::Equal,
        });
        warnings
    }

    fn unconverted(error: AnalyzerError) -> Self {
        Self {
            errors: Arc::new(FunctionErrors {
                all: Some(error),
                by_name: HashMap::default(),
            }),
            ..Self::default()
        }
    }
}

impl ConstantFunctions {
    /// No function, of a scope whose functions no constant expression of
    /// the sources calls (see [`constant_call_names`]).
    fn none_called(scanned: Arc<HashSet<String>>, misses_fail: bool) -> Self {
        Self {
            scanned: Some(scanned),
            misses_fail,
            ..Self::default()
        }
    }

    /// Check that the scan of the sources found function `name`, which a
    /// constant expression calls (see [`constant_call_names`]): otherwise it
    /// was not lowered for constant evaluation. Every call of a constant
    /// expression is checked here, by the validation of constant
    /// expressions, before any is evaluated. A call the evaluator only tries
    /// to fold, in code that runs at simulation time, is not checked: a
    /// function no constant expression calls is not folded, and runs.
    ///
    /// A debug build stops with an internal error at a miss, so that the
    /// tests find it. A release build, or a test with
    /// `crate::AnalysisOptions::constant_call_scan_miss`, goes on: the call
    /// fails as one of a function that is not constant, the analysis fails,
    /// and the frontend analyzes the design again with every function
    /// lowered (`crate::AnalysisOptions::lower_all_constant_functions`),
    /// warning that the scan missed one.
    ///
    /// With a cross-check file (`crate::AnalysisOptions::constant_call_check`,
    /// `CELOX_SV_CONSTANT_CALL_CHECK`), all functions are lowered as if there
    /// were no scan, and such a call is reported to the file as a `MISS`
    /// instead; so is each function the evaluator evaluates that the scan
    /// did not find, as an `EVAL`, which a runtime fold may be.
    pub(super) fn check_scanned(&self, name: &str) {
        if !self.scanned_or_unknown(name) {
            if let Some(report) = &self.report {
                record_unscanned(report, "MISS", name);
            } else if cfg!(debug_assertions) && !self.misses_fail {
                panic!(
                    "internal error: constant evaluation calls `{name}`, which the scan of the \
                     constant calls of the sources did not find, so it was not lowered for \
                     constant evaluation"
                );
            }
        }
    }

    /// Report an evaluation of function `name` that the scan did not find,
    /// when the scan is cross-checked (see [`Self::check_scanned`]).
    fn check_evaluated(&self, name: &str) {
        if let Some(report) = &self.report
            && !self.scanned_or_unknown(name)
        {
            record_unscanned(report, "EVAL", name);
        }
    }

    /// Whether the scan found a function of name `name`, or there was none.
    fn scanned_or_unknown(&self, name: &str) -> bool {
        let Some(scanned) = &self.scanned else {
            return true;
        };
        // The scan compares names without their scopes. An escaped
        // identifier may itself hold `::`, so the name and each suffix that
        // follows a `::` may be the simple name. So may each suffix that
        // follows a `$` or a `:` of the name of the copy an instance of an
        // interface or a generate block makes (`h$width`, `g:width`). The
        // dispatcher of a virtual method is named after the method; a
        // function may itself have such a name.
        std::iter::once(name)
            .chain(
                name.match_indices(['$', ':'])
                    .filter(|&(at, _)| at > 0)
                    .map(|(at, _)| &name[at + 1..]),
            )
            .any(|candidate| {
                scanned.contains(candidate)
                    || candidate
                        .strip_suffix("$virtual")
                        .is_some_and(|method| scanned.contains(method))
            })
    }

    /// The first function that constant expression `expression` calls and
    /// the scan of the sources did not find, if any (see
    /// [`Self::check_scanned`]): it was not lowered for constant evaluation,
    /// so the expression has no value.
    pub(super) fn missed_call(&self, expression: &ConstExpr) -> Option<String> {
        let mut missed = None;
        if self.scanned.is_some() {
            visit_const_calls(expression, &mut |callee, _| {
                if let Callee::Subroutine(name) = callee
                    && missed.is_none()
                    && !self.scanned_or_unknown(name)
                {
                    missed = Some(name.clone());
                }
            });
        }
        missed
    }

    /// [`Self::missed_call`] of the bounds of type `ty`.
    pub(super) fn missed_call_in_type(&self, ty: &Type) -> Option<String> {
        ty.shape
            .packed_ranges
            .iter()
            .flat_map(|range| [&range.left, &range.right])
            .chain(
                ty.shape
                    .unpacked_ranges
                    .iter()
                    .flat_map(|range| [&range.left, &range.right]),
            )
            .find_map(|bound| self.missed_call(bound))
    }

    /// Fail if constant expression `expression` calls a function the scan
    /// of the sources missed: a consumer that does something else when a
    /// constant has no value fails instead, so that the frontend analyzes
    /// the design again with every function lowered (see
    /// [`Self::check_scanned`]).
    pub(super) fn reject_missed(&self, expression: &ConstExpr) -> Converted<()> {
        self.missed_call(expression)
            .map_or(Ok(()), |name| Err(missed_call_error(&name)))
    }

    /// [`Self::reject_missed`] of the bounds and widths of shape `shape`.
    pub(super) fn reject_missed_in_shape(&self, shape: &VariableDimensions) -> Converted<()> {
        shape
            .packed
            .iter()
            .flat_map(|d| [&d.left, &d.right, &d.width])
            .chain(
                shape
                    .unpacked
                    .iter()
                    .flat_map(|d| [&d.left, &d.right, &d.width]),
            )
            .try_for_each(|bound| self.reject_missed(bound))
    }

    /// [`Self::reject_missed`] of the bounds of type `ty`.
    pub(super) fn reject_missed_in_type(&self, ty: &Type) -> Converted<()> {
        self.missed_call_in_type(ty)
            .map_or(Ok(()), |name| Err(missed_call_error(&name)))
    }

    /// [`Self::check_scanned`] for each function constant expression
    /// `expression` calls.
    pub(super) fn check_scanned_calls(&self, expression: &ConstExpr) {
        if self.scanned.is_some() {
            visit_const_calls(expression, &mut |callee, _| {
                if let Callee::Subroutine(name) = callee {
                    self.check_scanned(name);
                }
            });
        }
    }

    /// Whether expression `expression` calls a function that runs a system
    /// task, itself or through a function it calls. A constant function call
    /// ignores its system tasks (IEEE 1800-2023 13.4.3), but a call in code
    /// that runs at simulation time runs them, so it is not folded to its
    /// value there.
    pub(super) fn calls_system_tasks(&self, expression: &Expr) -> bool {
        let mut called = Vec::new();
        visit_expr_calls(expression, &mut |callee, _| {
            if let Callee::Subroutine(name) = callee {
                called.push(name.clone());
            }
        });
        self.run_system_tasks(called)
    }

    /// [`Self::calls_system_tasks`] of a constant expression.
    pub(super) fn constant_calls_system_tasks(&self, expression: &ConstExpr) -> bool {
        let mut called = Vec::new();
        visit_const_calls(expression, &mut |callee, _| {
            if let Callee::Subroutine(name) = callee {
                called.push(name.clone());
            }
        });
        self.run_system_tasks(called)
    }

    /// Whether one of the functions `pending` runs a system task, itself or
    /// through a function it calls.
    fn run_system_tasks(&self, mut pending: Vec<String>) -> bool {
        let called = |callee: &Callee, pending: &mut Vec<String>| {
            if let Callee::Subroutine(name) = callee {
                pending.push(name.clone());
            }
        };
        let mut seen = HashSet::default();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(function) = self.functions.get(&name) else {
                continue;
            };
            let mut runs = false;
            for default in function.argument_defaults.iter().flatten() {
                visit_expr_calls(default, &mut |callee, _| called(callee, &mut pending));
            }
            for stmt in &function.body {
                stmt.walk(&mut |stmt| match stmt {
                    Stmt::SystemTask { .. } => runs = true,
                    other => {
                        if let Stmt::Call { name, .. } = other {
                            pending.push(name.clone());
                        }
                        for expr in lifetimes::stmt_exprs(other) {
                            visit_expr_calls(expr, &mut |callee, _| called(callee, &mut pending));
                        }
                    }
                });
            }
            if runs {
                return true;
            }
        }
        false
    }
}

impl ConstantFunctions {
    /// Add the functions of `other` that are not known already.
    pub(super) fn extend_missing(&mut self, other: &ConstantFunctions) {
        if self.scanned.is_none() {
            self.scanned.clone_from(&other.scanned);
        }
        if self.report.is_none() {
            self.report.clone_from(&other.report);
        }
        self.misses_fail |= other.misses_fail;
        let functions = Arc::make_mut(&mut self.functions);
        for (name, function) in other.functions.iter() {
            functions
                .entry(name.clone())
                .or_insert_with(|| function.clone());
        }
        let locals = Arc::make_mut(&mut self.locals);
        for (name, r#type) in other.locals.iter() {
            locals.entry(name.clone()).or_insert_with(|| r#type.clone());
        }
        let errors = Arc::make_mut(&mut self.errors);
        if errors.all.is_none() {
            errors.all.clone_from(&other.errors.all);
        }
        for (name, error) in &other.errors.by_name {
            errors
                .by_name
                .entry(name.clone())
                .or_insert_with(|| error.clone());
        }
    }

    /// Keep the functions and locals whose names satisfy `keep`.
    pub(super) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        Arc::make_mut(&mut self.functions).retain(|name, _| keep(name));
        Arc::make_mut(&mut self.locals).retain(|name, _| keep(name));
        Arc::make_mut(&mut self.errors)
            .by_name
            .retain(|name, _| keep(name));
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.functions.contains_key(name) || self.errors.by_name.contains_key(name)
    }

    /// Make the function `target` callable as `name` too.
    pub(super) fn alias(&mut self, name: &str, target: &str) {
        if let Some(function) = self.functions.get(target).cloned() {
            Arc::make_mut(&mut self.functions).insert(name.to_string(), function);
        }
        if let Some(error) = self.errors.by_name.get(target).cloned() {
            Arc::make_mut(&mut self.errors)
                .by_name
                .insert(name.to_string(), error);
        }
    }

    /// These functions with their names, parameter and local names, and
    /// bodies renamed.
    pub(super) fn renamed(
        &self,
        name: &mut impl FnMut(&str) -> String,
        stmt: &mut impl FnMut(Stmt) -> Stmt,
    ) -> Self {
        let functions = self
            .functions
            .iter()
            .map(|(function_name, function)| {
                (
                    name(function_name),
                    ConstantFunction {
                        declared_result: function.declared_result.clone(),
                        argument_names: function.argument_names.clone(),
                        argument_defaults: function
                            .argument_defaults
                            .iter()
                            .map(|default| {
                                default.clone().map(|expr| {
                                    let Stmt::Eval(expr) = stmt(Stmt::Eval(expr)) else {
                                        unreachable!("renaming preserves statement variants")
                                    };
                                    expr
                                })
                            })
                            .collect(),
                        params: function
                            .params
                            .iter()
                            .map(|(param, r#type)| (name(param), r#type.clone()))
                            .collect(),
                        return_var: function
                            .return_var
                            .as_ref()
                            .map(|(var, r#type)| (name(var), r#type.clone())),
                        body: function.body.iter().cloned().map(&mut *stmt).collect(),
                    },
                )
            })
            .collect();
        let locals = self
            .locals
            .iter()
            .map(|(local, r#type)| (name(local), r#type.clone()))
            .collect();
        Self {
            scanned: self.scanned.clone(),
            report: self.report.clone(),
            misses_fail: self.misses_fail,
            functions: Arc::new(functions),
            locals: Arc::new(locals),
            errors: Arc::new(FunctionErrors {
                all: self.errors.all.clone(),
                by_name: self
                    .errors
                    .by_name
                    .iter()
                    .map(|(function, error)| (name(function), error.clone()))
                    .collect(),
            }),
        }
    }

    pub(super) fn declarations(&self) -> Vec<crate::ir::Subroutine> {
        self.functions
            .iter()
            .map(|(name, function)| crate::ir::Subroutine {
                name: name.clone(),
                sensitivity_body: Vec::new(),
                is_task: false,
                automatic: false,
                automatic_locals: Vec::new(),
                result_leaves: Vec::new(),
                persistent_locals: Vec::new(),
                return_type: function.return_var.as_ref().map(|(_, ty)| ty.clone()),
                return_var: function.return_var.as_ref().map(|(name, _)| name.clone()),
                params: function
                    .params
                    .iter()
                    .enumerate()
                    .map(|(position, (name, ty))| crate::ir::SubroutineParam {
                        name: name.clone(),
                        source_name: function.argument_names[position].clone(),
                        direction: crate::procedural::ParamDirection::Input,
                        r#type: ty.clone(),
                        default: function.argument_defaults[position].clone().map(Into::into),
                        leaves: Vec::new(),
                    })
                    .collect(),
                body: function
                    .body
                    .iter()
                    .cloned()
                    .map(|statement| statement.map(&mut |expr| expr.into(), &mut |lhs| lhs.into()))
                    .collect(),
                class_member: false,
            })
            .collect()
    }

    /// The names of the locals of these functions.
    pub(super) fn local_names(&self) -> impl Iterator<Item = &String> {
        self.locals.keys()
    }
}

/// Whether the scope has a function body to collect, including functions
/// nested under generate controls. Imported functions are already bound.
pub(super) fn has_local_functions(tree: &AnalysisContext<'_>) -> bool {
    scope_flags(tree).0
}

fn scope_flags(tree: &AnalysisContext<'_>) -> (bool, bool) {
    use celox_sv_syntax::{BodyItemKind, SubroutineKind};
    let native = tree.declarations();
    let mut pending = tree.body_membership().unwrap_or_default();
    let mut seen = HashSet::default();
    let (mut functions, mut controls) = (false, false);
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        match &native.body_item(id).kind {
            BodyItemKind::Subroutine(id) => {
                functions |= native.subroutine(*id).kind == SubroutineKind::Function
            }
            BodyItemKind::Region(items)
            | BodyItemKind::Block { items, .. }
            | BodyItemKind::Unconverted { items, .. } => pending.extend(items),
            BodyItemKind::Unit(id) => pending.extend(&native.unit(*id).items),
            BodyItemKind::Conditional {
                then_body,
                otherwise,
                ..
            } => {
                controls = true;
                pending.push(*then_body);
                pending.extend(otherwise);
            }
            BodyItemKind::Case { arms, .. } => {
                controls = true;
                pending.extend(arms.iter().map(|arm| arm.body));
            }
            BodyItemKind::Loop { body, .. } => {
                controls = true;
                pending.push(*body);
            }
            _ => {}
        }
    }
    (functions, controls)
}

/// The names of the functions that constant expressions of the sources
/// `trees` may call, through any chain of calls (IEEE 1800-2023 11.2.1,
/// 13.4.3). A call is in a constant expression unless it runs at simulation
/// time: in a subroutine, a procedural statement, or the initializer of a
/// variable, a net or a class property, or the arguments of a class's base;
/// the constant values those hold, such as the dimensions of a local
/// variable, the width of an indexed select or a replication count (see
/// `validation::Facts::constant_nodes`), are constant expressions too. A
/// method called on an object is no constant function. The names the bodies
/// of the functions of these names call are added. A function of another
/// name is called by no constant expression of the sources, and is not
/// lowered for constant evaluation (see [`ConstantFunctions::check_scanned`]).
/// Names are compared without their scopes: a function of the name in any
/// scope may be the one called.
pub(super) fn constant_call_names<'a>(
    trees: impl Iterator<Item = &'a SyntaxTree>,
) -> HashSet<String> {
    use celox_sv_syntax::{CoverageItem, CoverpointItem, DataDeclaration, ExprKind};
    let mut names = HashSet::default();
    // Of each function declared in the sources, by its name, the names its
    // body calls.
    let mut bodies: HashMap<&str, HashSet<&str>> = HashMap::default();
    // A call by name alone may refer to a function declared in a later
    // file. Find all such names before scanning expressions (13.5.5).
    let trees: Vec<_> = trees.collect();
    let mut without_arguments: HashSet<&str> = HashSet::default();
    for tree in &trees {
        let native = tree.declarations();
        without_arguments.extend(
            native
                .subroutines
                .iter()
                // Formals in the header or declared in the body (13.4,
                // 13.5.3), all with defaults.
                .filter(|subroutine| {
                    subroutine
                        .ports
                        .iter()
                        .flatten()
                        .chain(
                            subroutine
                                .port_declarations
                                .iter()
                                .flat_map(|declaration| &declaration.ports),
                        )
                        .all(|port| port.default.is_some())
                })
                .map(|subroutine| instances::identifier_key(&subroutine.name.spelling)),
        );
    }
    for tree in trees {
        let native = tree.declarations();
        let constant = super::validation::Facts::of(tree).constant_nodes();
        // A method of an object is no constant function (13.4.3): only a
        // function of a scope, by its name or through `::`, is.
        let callee = |id| match &native
            .expression(super::expression_binding::ungroup(id, native))
            .kind
        {
            ExprKind::Name(name) => Some(instances::identifier_key(&name.spelling)),
            ExprKind::Member {
                separator, name, ..
            } if separator == "::" => Some(instances::identifier_key(&name.spelling)),
            _ => None,
        };
        // Each call, with whether it is a constant value itself, and whether
        // it is a name alone: a function with defaults for all its formals
        // may be called by its name (13.5.5).
        // A bare name that cannot call a function never adds a
        // call-graph edge. Preserve explicit constant nodes and names
        // outside runtime code, even if they have no declaration here.
        // For the latter only the union of the runtime ranges matters.
        let mut bare_values = Vec::new();
        let calls: Vec<(celox_sv_syntax::TokenRange, &str, bool, bool)> = native
            .expression_nodes()
            .filter_map(|(id, expression)| match &expression.kind {
                ExprKind::Call {
                    expression: called, ..
                } => Some((
                    expression.tokens,
                    callee(*called)?,
                    constant.contains(&id),
                    false,
                )),
                ExprKind::Name(name) => Some((
                    expression.tokens,
                    instances::identifier_key(&name.spelling),
                    constant.contains(&id),
                    true,
                )),
                // A class method named through `::` without parentheses
                // (13.5.5).
                ExprKind::Member {
                    separator, name, ..
                } if separator == "::" => Some((
                    expression.tokens,
                    instances::identifier_key(&name.spelling),
                    constant.contains(&id),
                    true,
                )),
                _ => None,
            })
            .filter(|&(tokens, name, is_constant, bare)| {
                if !bare || without_arguments.contains(name) {
                    return true;
                }
                if is_constant {
                    names.insert(name);
                } else {
                    bare_values.push((tokens.start, name));
                }
                false
            })
            .collect();
        // Only build nesting events around possible calls.
        let mut positions: Vec<usize> = calls.iter().map(|(t, ..)| t.start).collect();
        positions.sort_unstable();
        let mut runtime = Vec::new();
        // What runs at simulation time: the subroutines, with the defaults of
        // their formals, the procedural statements, declarations among them,
        // and the initializers of variables, nets and class properties.
        // Their constant values, such as the dimensions of a local variable,
        // are constant nodes.
        let initializers = native
            .data_declarations
            .iter()
            .filter_map(|declaration| match declaration {
                DataDeclaration::Variables(declaration)
                | DataDeclaration::Constructed(declaration) => Some(&declaration.variables),
                DataDeclaration::Unconverted(_) => None,
            })
            .flatten()
            .chain(
                native
                    .net_declarations
                    .iter()
                    .flat_map(|declaration| &declaration.variables),
            )
            .chain(
                native
                    .classes
                    .iter()
                    .flat_map(|class| &class.properties)
                    .flat_map(|property| &property.declaration.variables),
            )
            .filter_map(|variable| variable.value)
            // So are the arguments the bases of classes are constructed
            // with (8.15).
            .chain(
                native
                    .classes
                    .iter()
                    .filter_map(|class| class.base.as_ref()?.arguments.as_ref())
                    .flatten()
                    .filter_map(|argument| argument.value),
            )
            .map(|value| native.expression(value).tokens)
            .collect::<Vec<_>>();
        // A sweep over the tokens finds the innermost of these around each
        // call, and the subroutine it is in: statements, initializers and
        // subroutines nest.
        #[derive(Clone, Copy)]
        enum Region {
            Statement,
            Initializer,
            Subroutine(usize),
            // A constraint or a covergroup: solved or sampled at simulation
            // time, but for its constant parts.
            Solved,
            // A constant part of a constraint or a covergroup: an item of a
            // distribution (18.5.3), or a bin or an option of a covergroup
            // (19.5, 19.7).
            Constant,
            // A select dimension or the argument of a system function: in a
            // constraint, a constant (18.5.3, 20.9).
            ConstantInSolved,
            // The argument of a query of a type (20.6, 20.7): typed, not
            // evaluated. A call in it is a constant; a name alone is no call
            // there (a function is no operand of `$bits`).
            Query,
            // The dimension of a query of an array (20.7): evaluated. A call
            // in it is a constant, also a class method named alone (13.5.5).
            QueryDimension,
        }
        // (position, order, outer first, event): regions open before the
        // calls at their first token and close after those at their end.
        enum Event {
            Open(Region, usize),
            Close,
            Call(usize),
        }
        let mut events: Vec<(usize, u8, std::cmp::Reverse<usize>, Event)> = Vec::new();
        let mut region = |tokens: celox_sv_syntax::TokenRange, region: Region| {
            if matches!(
                region,
                Region::Statement | Region::Initializer | Region::Subroutine(_) | Region::Solved
            ) {
                runtime.push(tokens);
            }
            let first = positions.partition_point(|&at| at < tokens.start);
            if positions.get(first).is_none_or(|&at| at >= tokens.end) {
                return;
            }
            events.push((
                tokens.start,
                1,
                std::cmp::Reverse(tokens.end),
                Event::Open(region, tokens.end),
            ));
            events.push((tokens.end, 0, std::cmp::Reverse(0), Event::Close));
        };
        for statement in &native.statements {
            region(statement.tokens, Region::Statement);
        }
        for tokens in initializers {
            region(tokens, Region::Initializer);
        }
        for (index, subroutine) in native.subroutines.iter().enumerate() {
            region(subroutine.tokens, Region::Subroutine(index));
        }
        let constraints = native
            .classes
            .iter()
            .flat_map(|class| &class.constraints)
            .flat_map(|constraint| constraint.expressions.iter().flatten())
            .chain(
                native
                    .expression_nodes()
                    .filter_map(|(_, expression)| match &expression.kind {
                        ExprKind::RandomizeWith { constraints, .. } => constraints.as_ref(),
                        _ => None,
                    })
                    .flatten(),
            );
        for &constraint in constraints {
            region(native.expression(constraint).tokens, Region::Solved);
        }
        // A data type is a constant in code that runs at simulation time
        // too: its dimensions, enum values and class parameters (6.9, 6.19,
        // 8.25). So are the unpacked dimensions of variables and formals,
        // and the parameters and type aliases a body declares (6.20, 7.4,
        // 13.3).
        for (_, data_type) in native.type_nodes() {
            region(data_type.tokens, Region::Constant);
        }
        for declaration in &native.parameter_declarations {
            region(declaration.tokens, Region::Constant);
        }
        // The delay of a timing control (9.4.1), such as that of a
        // nonblocking assignment.
        for control in &native.timing_controls {
            if let celox_sv_syntax::TimingControlKind::Delay { value, .. } = control.kind
                && control.cycle_delay(native).is_none()
            {
                region(native.expression(value).tokens, Region::Constant);
            }
        }
        for alias in &native.type_aliases {
            region(alias.tokens, Region::Constant);
        }
        let local_variables =
            native
                .statements
                .iter()
                .filter_map(|statement| match &statement.kind {
                    celox_sv_syntax::StatementKind::Declaration(
                        celox_sv_syntax::LocalDeclaration::Variables(declaration)
                        | celox_sv_syntax::LocalDeclaration::Constructed(declaration),
                    ) => Some(&declaration.variables),
                    _ => None,
                });
        let declarators = native
            .data_declarations
            .iter()
            .filter_map(|declaration| match declaration {
                DataDeclaration::Variables(declaration)
                | DataDeclaration::Constructed(declaration) => Some(&declaration.variables),
                DataDeclaration::Unconverted(_) => None,
            })
            .chain(local_variables)
            .flatten()
            .chain(
                native
                    .net_declarations
                    .iter()
                    .flat_map(|declaration| &declaration.variables),
            )
            .chain(
                native
                    .classes
                    .iter()
                    .flat_map(|class| &class.properties)
                    .flat_map(|property| &property.declaration.variables),
            );
        for declarator in declarators {
            for dimension in &declarator.dimensions {
                region(dimension.tokens, Region::Constant);
            }
        }
        for subroutine in &native.subroutines {
            let ports = subroutine.ports.iter().flatten().chain(
                subroutine
                    .port_declarations
                    .iter()
                    .flat_map(|declaration| &declaration.ports),
            );
            for port in ports {
                for dimension in &port.dimensions {
                    region(dimension.tokens, Region::Constant);
                }
            }
        }
        for covergroup in &native.covergroups {
            region(covergroup.tokens, Region::Solved);
            for item in &covergroup.items {
                match item {
                    CoverageItem::Option(option) => region(option.tokens, Region::Constant),
                    CoverageItem::Cross(cross) => region(cross.tokens, Region::Constant),
                    CoverageItem::Coverpoint(coverpoint) => {
                        for item in &coverpoint.items {
                            match item {
                                CoverpointItem::Option(option) => {
                                    region(option.tokens, Region::Constant)
                                }
                                CoverpointItem::Bins(bins) => region(bins.tokens, Region::Constant),
                            }
                        }
                    }
                }
            }
        }
        // The names of instances and generate blocks, whose array elements
        // a select names (23.6, 27.4), and of clocking blocks, whose
        // clockvars a select drives (14.16): their indices are constants in
        // code that runs at simulation time too.
        let instance_names: HashSet<String> = native
            .instantiations
            .iter()
            .flat_map(|instantiation| &instantiation.instances)
            .map(|instance| &instance.name)
            .chain(
                native
                    .body_items
                    .iter()
                    .flat_map(|item| match &item.kind {
                        celox_sv_syntax::BodyItemKind::Block {
                            leading_label,
                            label,
                            ..
                        } => [leading_label.as_ref(), label.as_ref()],
                        _ => [None, None],
                    })
                    .flatten(),
            )
            .map(|name| instances::normalize_identifier(&name.spelling))
            .collect();
        let clocking_names: HashSet<String> = native
            .clockings
            .iter()
            .filter_map(|clocking| clocking.name.as_ref())
            .map(|name| instances::normalize_identifier(&name.spelling))
            .collect();
        // A generate block without a name is named `genblk` and its number
        // (27.6).
        let instance_names = |name: &str| {
            instance_names.contains(name)
                || name.strip_prefix("genblk").is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
                })
        };
        // A select of a select names a scope when the innermost base does,
        // as `grid[0][i]` of a two-dimensional interface array.
        let names_scope = |id: celox_sv_syntax::ExprId| -> bool {
            let mut id = super::expression_binding::ungroup(id, native);
            while let ExprKind::Select {
                expression: base, ..
            } = &native.expression(id).kind
            {
                id = super::expression_binding::ungroup(*base, native);
            }
            match &native.expression(id).kind {
                ExprKind::Name(name) => {
                    instance_names(&instances::normalize_identifier(&name.spelling))
                }
                ExprKind::Member {
                    expression, name, ..
                } => {
                    instance_names(&instances::normalize_identifier(&name.spelling))
                        || matches!(&native.expression(*expression).kind,
                            ExprKind::Name(clocking)
                                if clocking_names.contains(&instances::normalize_identifier(&clocking.spelling)))
                }
                _ => false,
            }
        };
        // The targets of procedural forces and releases (10.6.2).
        for statement in &native.statements {
            match &statement.kind {
                celox_sv_syntax::StatementKind::ProceduralForce(id) => {
                    for assignment in &native.assign_statement(*id).assignments {
                        region(native.expression(assignment.left).tokens, Region::Constant);
                    }
                }
                celox_sv_syntax::StatementKind::ProceduralRelease(target) => {
                    region(native.expression(*target).tokens, Region::Constant)
                }
                _ => {}
            }
        }
        // The dimensions of covergroup formals (19.3).
        for covergroup in &native.covergroups {
            if let celox_sv_syntax::CovergroupKind::Declared { ports, event } = &covergroup.kind {
                let sample = match event {
                    Some(celox_sv_syntax::CoverageEvent::Sample(ports)) => Some(ports),
                    _ => None,
                };
                for port in ports.iter().chain(sample).flatten() {
                    for dimension in &port.dimensions {
                        region(dimension.tokens, Region::Constant);
                    }
                }
            }
        }
        for (_, expression) in native.expression_nodes() {
            match &expression.kind {
                ExprKind::Dist { items, .. } => {
                    for item in items {
                        region(item.value.tokens, Region::Constant);
                        if let Some(weight) = item.weight {
                            region(native.expression(weight.value).tokens, Region::Constant);
                        }
                    }
                }
                // A select is a constant in a constraint. Its range bounds
                // and the width of an indexed select are constants anywhere
                // (11.5.1), as are those of a stream's `with` range
                // (11.4.14.4).
                ExprKind::Select {
                    expression: base,
                    dimension,
                } => {
                    region(dimension.tokens, Region::ConstantInSolved);
                    if names_scope(*base) {
                        region(dimension.tokens, Region::Constant);
                    }
                    for part in constant_dimension_parts(dimension) {
                        region(native.expression(part).tokens, Region::Constant);
                    }
                }
                // The range of a stream's `with` (11.4.14.4).
                ExprKind::StreamSelect { dimension, .. } => {
                    region(dimension.tokens, Region::Constant)
                }
                // The dimension of the index query of an iterator (7.12.4).
                ExprKind::Call {
                    expression: called,
                    arguments,
                } if matches!(&native.expression(*called).kind,
                    ExprKind::Member { separator, name, .. }
                        if separator == "." && name.spelling == "index") =>
                {
                    for value in arguments.iter().filter_map(|argument| argument.value) {
                        region(native.expression(value).tokens, Region::Constant);
                    }
                }
                // The slice size of a stream (11.4.14), the count of a
                // replication (11.4.12.1), and the keys and the type of an
                // assignment pattern (10.9).
                ExprKind::Streaming {
                    slice: Some(slice), ..
                } => region(native.expression(*slice).tokens, Region::Constant),
                ExprKind::Replication { count, .. } => {
                    region(native.expression(*count).tokens, Region::Constant)
                }
                ExprKind::Pattern { target, items } => {
                    for key in target
                        .iter()
                        .chain(items.iter().filter_map(|item| item.key.as_ref()))
                    {
                        region(native.expression(*key).tokens, Region::Constant);
                    }
                }
                // The value parameters of a class specialization (8.25) and
                // the type of a cast (6.24.1).
                ExprKind::Parameterized { arguments, .. } => {
                    for value in arguments.iter().filter_map(|argument| argument.value) {
                        region(native.expression(value).tokens, Region::Constant);
                    }
                }
                ExprKind::Cast { target, .. } => {
                    region(native.expression(*target).tokens, Region::Constant)
                }
                // The arguments of a query of a type or its dimensions
                // (20.6, 20.7), which are not evaluated but typed.
                ExprKind::Call {
                    expression: called,
                    arguments,
                } if matches!(&native.expression(*called).kind,
                    ExprKind::Name(name) if DATA_QUERIES.contains(&name.spelling.as_str())) =>
                {
                    for (index, argument) in arguments.iter().enumerate() {
                        if let Some(value) = argument.value {
                            region(
                                native.expression(value).tokens,
                                if index == 0 {
                                    Region::Query
                                } else {
                                    Region::QueryDimension
                                },
                            );
                        }
                    }
                }
                // The other system functions: in a constraint, their
                // arguments are constants; anywhere, those the function takes
                // as constants (see [`system_argument_is_constant`]).
                ExprKind::Call {
                    expression: called,
                    arguments,
                } if matches!(&native.expression(*called).kind,
                    ExprKind::Name(name) if name.spelling.starts_with('$')) =>
                {
                    let ExprKind::Name(name) = &native.expression(*called).kind else {
                        unreachable!()
                    };
                    for (index, argument) in arguments.iter().enumerate() {
                        if let Some(value) = argument.value {
                            let tokens = native.expression(value).tokens;
                            region(tokens, Region::ConstantInSolved);
                            if system_argument_is_constant(&name.spelling, index) {
                                region(tokens, Region::Constant);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let runtime = crate::source_tree::Ranges::new(runtime);
        for (at, name) in bare_values {
            if !runtime.covers(at) {
                names.insert(name);
            }
        }
        for (index, (tokens, ..)) in calls.iter().enumerate() {
            events.push((tokens.start, 2, std::cmp::Reverse(0), Event::Call(index)));
        }
        events.sort_by_key(|(at, order, end, _)| (*at, *order, *end));
        let mut open: Vec<(Region, usize)> = Vec::new();
        for (at, _, _, event) in events {
            match event {
                Event::Open(region, end) => open.push((region, end)),
                Event::Close => {
                    while open.last().is_some_and(|&(_, end)| end <= at) {
                        open.pop();
                    }
                }
                Event::Call(index) => {
                    let (_, name, constant, bare) = calls[index];
                    // Outside the code that runs at simulation time, in a
                    // constant part of it, or in a select or a system
                    // function argument of a constraint.
                    let mut in_constant = false;
                    let mut counted = true;
                    for (region, _) in open.iter().rev() {
                        match region {
                            Region::Constant => break,
                            Region::Query if !bare => break,
                            Region::Query => {}
                            Region::QueryDimension => break,
                            Region::ConstantInSolved => in_constant = true,
                            Region::Solved => {
                                counted = in_constant;
                                break;
                            }
                            Region::Statement | Region::Initializer | Region::Subroutine(_) => {
                                counted = false;
                                break;
                            }
                        }
                    }
                    if constant || counted {
                        names.insert(name);
                    }
                    if let Some(subroutine) = open.iter().rev().find_map(|(region, _)| match region
                    {
                        Region::Subroutine(subroutine) => Some(*subroutine),
                        _ => None,
                    }) {
                        bodies
                            .entry(instances::identifier_key(
                                &native.subroutines[subroutine].name.spelling,
                            ))
                            .or_default()
                            .insert(name);
                    }
                }
            }
        }
    }
    let mut pending: Vec<_> = names.iter().copied().collect();
    while let Some(name) = pending.pop() {
        for &called in bodies.get(name).into_iter().flatten() {
            if names.insert(called) {
                pending.push(called);
            }
        }
    }
    #[cfg(test)]
    if let Some(missed) = SCAN_MISSES.with(|missed| missed.get()) {
        names.remove(missed);
    }
    names.into_iter().map(str::to_owned).collect()
}

/// The error of a constant expression that calls `name`, a function the
/// scan of the constant calls of the sources missed (see
/// [`ConstantFunctions::reject_missed`]).
pub(super) fn missed_call_error(name: &str) -> AnalyzerError {
    unsupported(format!(
        "constant expression that calls `{name}`, which the scan of the constant calls of the sources missed"
    ))
}

/// Append a line to the cross-check report `report` of the scan of
/// constant calls (see [`ConstantFunctions::check_scanned`]): the kind, the
/// function, and what is analyzed, the test or the command.
fn record_unscanned(report: &std::path::Path, kind: &str, name: &str) {
    use std::io::Write;
    let context = std::thread::current()
        .name()
        .filter(|name| *name != "main")
        .map(str::to_owned)
        .unwrap_or_else(|| std::env::args().skip(1).collect::<Vec<_>>().join(" "));
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(report)
    {
        let _ = writeln!(file, "{kind}\t{name}\t{context}");
    }
}

/// The parts of a dimension that are constants wherever it is (11.5.1): the
/// bounds of a range, the width of an indexed select and the bound of a
/// queue; and the start of an indexed select, which a select of more than
/// one packed dimension, a force and a clocking drive take as a constant
/// (10.6.2, 14.16). An index is a value in code that runs at simulation
/// time.
fn constant_dimension_parts(
    dimension: &celox_sv_syntax::Dimension,
) -> impl Iterator<Item = celox_sv_syntax::ExprId> {
    use celox_sv_syntax::DimensionKind;
    match dimension.kind {
        DimensionKind::Range { left, right } => vec![left, right],
        DimensionKind::Indexed { base, width, .. } => vec![base, width],
        DimensionKind::Queue(Some(bound)) => vec![bound],
        _ => Vec::new(),
    }
    .into_iter()
}

/// Whether argument `index` of a call of system function `name` is a
/// constant, also in code that runs at simulation time: the number of ticks
/// of `$past` (16.9.3), and every argument of a system function this does
/// not know to take values. The queries of types and dimensions are
/// [`DATA_QUERIES`].
fn system_argument_is_constant(name: &str, index: usize) -> bool {
    match name {
        "$past" => index == 1,
        // The display, file and string tasks and functions (21), the
        // severity tasks (20.10), conversions (20.5), arithmetic (20.8),
        // bit vectors but `$countbits`'s controls (20.9), sampled values
        // (16.9.3), random numbers (18.13, 20.14), plusargs (21.6), and
        // `$cast` (6.24.2) take values.
        "$display" | "$displayb" | "$displayh" | "$displayo" | "$write" | "$writeb" | "$writeh"
        | "$writeo" | "$strobe" | "$strobeb" | "$strobeh" | "$strobeo" | "$monitor"
        | "$monitorb" | "$monitorh" | "$monitoro" | "$fdisplay" | "$fdisplayb" | "$fdisplayh"
        | "$fdisplayo" | "$fwrite" | "$fwriteb" | "$fwriteh" | "$fwriteo" | "$fstrobe"
        | "$fstrobeb" | "$fstrobeh" | "$fstrobeo" | "$fmonitor" | "$fmonitorb" | "$fmonitorh"
        | "$fmonitoro" | "$swrite" | "$swriteb" | "$swriteh" | "$swriteo" | "$sformat"
        | "$sformatf" | "$psprintf" | "$fopen" | "$fclose" | "$fgetc" | "$ungetc" | "$fgets"
        | "$fscanf" | "$sscanf" | "$fread" | "$ftell" | "$fseek" | "$rewind" | "$fflush"
        | "$feof" | "$ferror" | "$readmemb" | "$readmemh" | "$writememb" | "$writememh"
        | "$info" | "$warning" | "$error" | "$fatal" | "$signed" | "$unsigned" | "$itor"
        | "$rtoi" | "$bitstoreal" | "$realtobits" | "$bitstoshortreal" | "$shortrealtobits"
        | "$clog2" | "$ln" | "$log10" | "$exp" | "$sqrt" | "$pow" | "$floor" | "$ceil" | "$sin"
        | "$cos" | "$tan" | "$asin" | "$acos" | "$atan" | "$atan2" | "$hypot" | "$sinh"
        | "$cosh" | "$tanh" | "$asinh" | "$acosh" | "$atanh" | "$countones" | "$onehot"
        | "$onehot0" | "$isunknown" | "$sampled" | "$rose" | "$fell" | "$stable" | "$changed"
        | "$random" | "$urandom" | "$urandom_range" | "$dist_uniform" | "$dist_normal"
        | "$dist_exponential" | "$dist_poisson" | "$dist_chi_square" | "$dist_t"
        | "$dist_erlang" | "$test$plusargs" | "$value$plusargs" | "$cast" => false,
        "$countbits" => index > 0,
        _ => true,
    }
}

/// The system functions that query a type or its dimensions (IEEE 1800-2023
/// 20.6, 20.7): their arguments are typed, not evaluated.
const DATA_QUERIES: &[&str] = &[
    "$bits",
    "$typename",
    "$isunbounded",
    "$left",
    "$right",
    "$low",
    "$high",
    "$increment",
    "$size",
    "$dimensions",
    "$unpacked_dimensions",
];

#[cfg(test)]
thread_local! {
    /// A name the scan of constant calls leaves out, to test what a call it
    /// missed does (see [`ConstantFunctions::check_scanned`]).
    pub(super) static SCAN_MISSES: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod scan_tests {
    use super::SCAN_MISSES;

    const SOURCE: &str = "package p;
            function automatic int width(); return 4; endfunction
        endpackage
        module Top(output logic [p::width()-1:0] x);
            assign x = '1;
        endmodule";

    #[test]
    fn constant_function_callees_must_resolve_even_when_the_result_is_unused() {
        let source = "module M;
            function logic [31:0] f(input logic [31:0] x); return missing(x); endfunction
            localparam X = f(1);
        endmodule";
        let error = crate::analyze_source(source, std::path::Path::new("callee.sv")).unwrap_err();
        assert!(
            matches!(error.source_error(), crate::AnalyzerError::UndeclaredIdentifier { name, .. } if name == "missing"),
            "{error}"
        );
        let source = source.replace(
            "localparam",
            "function int missing(input int x); return x; endfunction localparam",
        );
        crate::analyze_source(&source, std::path::Path::new("declared.sv")).unwrap();
    }

    #[test]
    fn constant_calls_lower_the_functions_they_call() {
        let ir = crate::analyze_source(SOURCE, std::path::Path::new("scan.sv")).unwrap();
        assert_eq!(
            ir.modules()[0].ports()[0].r#type().resolved_width(),
            Some(4)
        );
    }

    #[test]
    #[should_panic(expected = "which the scan of the constant calls of the sources did not find")]
    fn a_constant_call_the_scan_missed_is_an_internal_error() {
        // Were the scan to miss a constant call, the function would not be
        // lowered for constant evaluation: the call stops with an internal
        // error, not with a different error or a different value.
        SCAN_MISSES.with(|missed| missed.set(Some("width")));
        let _ = crate::analyze_source(SOURCE, std::path::Path::new("missed.sv"));
    }

    fn scanned(source: &str) -> crate::ast::HashSet<String> {
        let tree =
            crate::source_tree::parse_source(source, std::path::Path::new("scan.sv")).unwrap();
        super::constant_call_names(std::iter::once(&tree))
    }

    #[test]
    fn bare_calls_use_formal_defaults_from_later_sources() {
        let parse = |source| {
            crate::source_tree::parse_source(source, std::path::Path::new("scan.sv")).unwrap()
        };
        let caller = parse(
            r"module M;
                function int outer(); return K::\helper  + K::value; endfunction
                localparam int WIDTH = outer() + WIDTH_OVERRIDE;
                initial $display(uncalled);
            endmodule",
        );
        let callee = parse(
            "class K;
                static int value;
                static function int helper(int n = 2); return twice(n); endfunction
                static function int twice(int n); return 2*n; endfunction
            endclass",
        );
        let names = super::constant_call_names([&caller, &callee].into_iter());
        assert_eq!(
            names,
            super::constant_call_names([&callee, &caller].into_iter())
        );
        for name in ["outer", "helper", "twice", "WIDTH_OVERRIDE"] {
            assert!(names.contains(name), "{name}");
        }
        for name in ["value", "uncalled", "n"] {
            assert!(!names.contains(name), "{name}");
        }
    }

    #[test]
    fn functions_called_without_parentheses_are_scanned() {
        // A class method that needs no arguments may be called by its name
        // alone (13.5.5); a body that names a variable alone calls nothing.
        let names = scanned(
            "class K;
                static int v;
                static function int helper(); return 4; endfunction
                static function int needs(int x); return x; endfunction
                static function int outer(); return helper + v + needs; endfunction
            endclass
            module Top;
                localparam int W = K::outer();
            endmodule",
        );
        assert!(names.contains("outer") && names.contains("helper"));
        assert!(!names.contains("needs") && !names.contains("v"));
    }

    #[test]
    fn constant_operands_of_procedural_code_are_scanned() {
        // Each function is called in one constant operand of code that runs
        // at simulation time; `run` and `value` are called as values.
        let names = scanned(
            "module Top;
                logic clk;
                int a, q, x;
                int m[4];
                function automatic int lp(); return 1; endfunction
                function automatic int rep(); return 2; endfunction
                function automatic int dly(); return 3; endfunction
                function automatic int ticks(); return 1; endfunction
                function automatic int slice(); return 4; endfunction
                function automatic int key(); return 0; endfunction
                function automatic int start(); return 0; endfunction
                function automatic int run(); return 0; endfunction
                function automatic int value(); return 0; endfunction
                function automatic int body();
                    localparam int K = lp();
                    return K;
                endfunction
                always @(posedge clk) q <= $past(a, ticks());
                initial begin
                    x = {rep(){1'b1}} + {<<slice(){8'h12}};
                    #(dly()) m = '{key(): value(), default: 0};
                    x = x[start() +: 2] + m[run()];
                    $display(\"%0d\", value());
                end
            endmodule",
        );
        for name in ["lp", "rep", "dly", "ticks", "slice", "key", "start"] {
            assert!(names.contains(name), "{name}");
        }
        assert!(!names.contains("run") && !names.contains("value"));
    }

    #[test]
    fn methods_with_body_formals_that_have_defaults_are_called_without_parentheses() {
        // A method whose formals, declared in its body, all have defaults
        // needs no arguments (13.5.5): named alone as the dimension of a
        // `$size` in procedural code, it is a constant call.
        let names = scanned(
            "class K;
                static function int helper;
                    input int a = 2;
                    return a;
                endfunction
                static function int needs;
                    input int a;
                    return a;
                endfunction
            endclass
            module Top;
                int m[4][4];
                int x, y;
                initial begin
                    x = $size(m, K::helper);
                    y = $size(m, K::needs);
                end
            endmodule",
        );
        assert!(names.contains("helper"));
        assert!(!names.contains("needs"));
    }

    #[test]
    fn scoped_methods_called_without_parentheses_are_scanned() {
        let names = scanned(
            "class C;
                static function int width(); return 4; endfunction
            endclass
            module Top;
                localparam int W = C::width;
            endmodule",
        );
        assert!(names.contains("width"));
    }

    #[test]
    fn types_and_class_parameters_of_procedural_code_are_scanned() {
        let names = scanned(
            "class C #(int N = 1);
                static function int n(); return N; endfunction
            endclass
            module Top;
                function automatic int a(); return 1; endfunction
                function automatic int b(); return 2; endfunction
                function automatic int c(); return 3; endfunction
                function automatic int d(); return 4; endfunction
                function automatic int e(); return 5; endfunction
                function automatic int run(); return 6; endfunction
                function automatic int q(); return 7; endfunction
                initial begin
                    typedef logic [a():0] t;
                    logic [b():0] v;
                    int x, w;
                    x = C#(c())::n() + $bits(logic [d():0]) + type(v)'(e()) + run()
                        + $bits(q()) + $bits(w);
                end
            endmodule",
        );
        for name in ["a", "b", "c", "d", "q"] {
            assert!(names.contains(name), "{name}");
        }
        // A cast's operand and a call in a statement run at simulation time;
        // a variable a query names alone is no call.
        assert!(!names.contains("e") && !names.contains("run") && !names.contains("w"));
    }

    #[test]
    fn a_function_named_like_a_dispatcher_is_constant_evaluated() {
        let ir = crate::analyze_source(
            "module Top(output logic [width$virtual()-1:0] x);
                function automatic int width$virtual(); return 4; endfunction
                assign x = '1;
            endmodule",
            std::path::Path::new("scan.sv"),
        )
        .unwrap();
        assert_eq!(
            ir.modules()[0].ports()[0].r#type().resolved_width(),
            Some(4)
        );
    }

    #[test]
    #[should_panic(expected = "which the scan of the constant calls of the sources did not find")]
    fn a_distribution_weight_call_the_scan_missed_is_an_internal_error() {
        SCAN_MISSES.with(|missed| missed.set(Some("weight")));
        let _ = crate::analyze_source(
            "package p;
                function automatic int weight(); return 3; endfunction
            endpackage
            class C;
                rand int b;
                constraint c { b dist {7 := p::weight(), 8 := 1}; }
            endclass
            module Top;
                C c;
                initial begin
                    c = new;
                    void'(c.randomize());
                end
            endmodule",
            std::path::Path::new("missed.sv"),
        );
    }

    #[test]
    #[should_panic(expected = "which the scan of the constant calls of the sources did not find")]
    fn a_parameter_call_the_scan_missed_is_an_internal_error() {
        SCAN_MISSES.with(|missed| missed.set(Some("twice")));
        let _ = crate::analyze_source(
            "module Top(output int x);
                function automatic int twice(int v); return 2 * v; endfunction
                localparam int W = twice(3);
                assign x = W;
            endmodule",
            std::path::Path::new("missed.sv"),
        );
    }
}

/// Whether the scope of `tree` may declare a function that a constant
/// expression calls (see [`constant_call_names`]).
fn declares_constant_callee(tree: &AnalysisContext<'_>, session: &Session) -> bool {
    let Some(names) = session.foreign.constant_calls() else {
        return true;
    };
    if session.foreign.constant_calls_report().is_some() {
        return true;
    }
    let native = tree.declarations();
    let called = |subroutine: &celox_sv_syntax::Subroutine| names.contains(subroutine.name.value());
    if native.classes.is_empty()
        && session.classes.is_empty()
        && let Ok(unit) = tree.root_unit()
    {
        // A single compilation unit can contain a package's constant
        // functions and hundreds of unrelated design elements. Only the
        // declarations of this element could be lowered by the collector.
        return tree
            .spans()
            .subroutines
            .within(&[unit.tokens])
            .into_iter()
            .any(|id| called(&native.subroutines[id]));
    }
    native.subroutines.iter().any(called)
}

/// The constant functions of the scope of `tree`. `constant_types` holds the
/// declaration types of the scope's parameters and enum constants, which the
/// bodies' expressions have (IEEE 1800-2023 6.19.3, 13.4.3).
pub(super) fn module_constant_functions(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    constant_types: &ConstantTypes,
    parameter_literals: &HashMap<String, Expr>,
) -> ConstantFunctions {
    module_constant_functions_with_variables(
        tree,
        session,
        const_env,
        type_aliases,
        constant_types,
        parameter_literals,
        &HashMap::default(),
    )
}

/// [`module_constant_functions`] whose bodies may read the module variables
/// `variables`, such as the variables that hold its unpacked array
/// parameters, by their shapes.
pub(super) fn module_constant_functions_with_variables(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    constant_types: &ConstantTypes,
    parameter_literals: &HashMap<String, Expr>,
    variables: &HashMap<String, VariableDimensions>,
) -> ConstantFunctions {
    let (has_functions, has_controls) = scope_flags(tree);
    if !has_functions {
        return ConstantFunctions::default();
    }
    if !declares_constant_callee(tree, session)
        && let Some(scanned) = session.foreign.constant_calls()
    {
        return ConstantFunctions::none_called(
            scanned,
            session.foreign.constant_call_misses_fail(),
        );
    }
    let symbolic_parameters = HashSet::default();
    let collect = |tree: &AnalysisContext<'_>, session: &mut Session| {
        let outer = std::mem::replace(&mut session.constant_calls_only, true);
        let functions = collect_module_constant_functions(
            tree,
            session,
            const_env,
            type_aliases,
            constant_types,
            parameter_literals,
            &symbolic_parameters,
            procedural::ClassMethods::StaticFunctions,
            variables,
        );
        session.constant_calls_only = outer;
        functions
    };
    bootstrapped(tree, session, has_controls, collect)
}

pub(super) fn symbolic_module_constant_functions(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    constant_types: &ConstantTypes,
    parameter_literals: &HashMap<String, Expr>,
    symbolic_parameters: &HashSet<String>,
    class_methods: procedural::ClassMethods,
) -> ConstantFunctions {
    let (has_functions, has_controls) = scope_flags(tree);
    if !has_functions {
        return ConstantFunctions::default();
    }
    let variables = HashMap::default();
    let collect = |tree: &AnalysisContext<'_>, session: &mut Session| {
        collect_module_constant_functions(
            tree,
            session,
            const_env,
            type_aliases,
            constant_types,
            parameter_literals,
            symbolic_parameters,
            class_methods,
            &variables,
        )
    };
    bootstrapped(tree, session, has_controls, collect)
}

/// The functions that `collect` collects in `tree`, whose generate
/// conditions may call them: those of the scope itself are collected
/// first, before the generate scopes select their items.
fn bootstrapped(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    has_controls: bool,
    collect: impl Fn(&AnalysisContext<'_>, &mut Session) -> ConstantFunctions,
) -> ConstantFunctions {
    let needs_bootstrap = !tree.root_subroutines && has_controls;
    if !needs_bootstrap {
        return collect(tree, session);
    }
    // Seed the module's functions before conditions need to call them:
    // generate scopes still select their items, but their subroutines are
    // left for the full pass.
    let mut roots = collect(
        &AnalysisContext {
            root_subroutines: true,
            ..tree.clone()
        },
        session,
    );
    roots.extend_missing(&scope::imported(tree).constant_functions);
    let tree = &tree.with_functions(roots);
    collect(tree, session)
}

#[allow(clippy::too_many_arguments)]
fn collect_module_constant_functions(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    const_env: &ConstEnv,
    type_aliases: &TypeAliases,
    constant_types: &ConstantTypes,
    parameter_literals: &HashMap<String, Expr>,
    symbolic_parameters: &HashSet<String>,
    class_methods: procedural::ClassMethods,
    variables: &HashMap<String, VariableDimensions>,
) -> ConstantFunctions {
    let (has_functions, _) = scope_flags(tree);
    if !has_functions {
        return ConstantFunctions::default();
    }
    // Native evaluation uses concrete types. Declaration dependency metadata
    // must also retain parameters appearing only in typedef dimensions.
    let symbolic_aliases;
    let type_aliases = if symbolic_parameters.is_empty() {
        type_aliases
    } else {
        let constants = const_env
            .iter()
            .filter(|(name, _)| !symbolic_parameters.contains(*name))
            .map(|(name, value)| (name.clone(), *value))
            .collect();
        symbolic_aliases = match type_aliases_from_scope_with_env(tree, session, &constants) {
            Ok(aliases) => aliases,
            Err(error) => return ConstantFunctions::unconverted(error),
        };
        &symbolic_aliases
    };
    let (subroutine_params, subroutine_shapes, subroutine_directions) =
        match procedural::subroutine_argument_names(
            tree,
            session,
            const_env,
            &type_aliases.clone().into(),
        ) {
            Ok(names) => names,
            Err(error) => return ConstantFunctions::unconverted(error),
        };
    let mut dimensions = PackedDimensions::new(variables.clone(), const_env, type_aliases);
    dimensions.constant_types = constant_types.clone();
    let mut returns = scope::imported(tree).function_return_types.clone();
    match procedural::function_returns(tree, session, &type_aliases.clone().into(), const_env) {
        Ok(own) => returns.extend(own),
        Err(error) => return ConstantFunctions::unconverted(error),
    }
    dimensions.function_return_types = returns.into();
    dimensions.subroutine_param_names = Arc::new(subroutine_params.clone());
    dimensions.subroutine_param_shapes = Arc::new(
        subroutine_shapes
            .into_iter()
            .map(|(name, shapes)| (name, Arc::new(shapes)))
            .collect(),
    );
    dimensions.subroutine_directions = Arc::new(subroutine_directions.clone());
    dimensions.constant_function_bodies = true;
    let mut locals = Vec::new();
    let mut counter = 0usize;
    let mut state = procedural::BodyState {
        locals: &mut locals,
        counter: &mut counter,
        subroutine_params: &subroutine_params,
        subroutine_directions: &subroutine_directions,
        automatic: lifetimes::automatic_by_default(tree),
        statics: Vec::new(),
        const_locals: Vec::new(),
        explicit_statics: HashSet::default(),
        subroutine_statics: HashMap::default(),
        static_initializers: Vec::new(),
        constant_evaluation: true,
        assertion_callees: Vec::new(),
        disables: Default::default(),
    };
    let mut rejected = HashMap::default();
    let subroutines = match procedural::subroutines_with_symbolic_parameters(
        tree,
        session,
        const_env,
        &dimensions,
        parameter_literals,
        &mut state,
        Some(&mut rejected),
        symbolic_parameters,
        class_methods,
    ) {
        Ok(subroutines) => subroutines,
        Err(error) => return ConstantFunctions::unconverted(error),
    };
    let imported = scope::imported(tree);
    let readers = invalid_constant_functions(&subroutines, |callee| {
        subroutine_params.contains_key(callee)
            || imported.subroutine_params.contains_key(callee)
            || imported.constant_functions.functions.contains_key(callee)
            || imported.functions.contains_key(callee)
            || imported.aliases.contains_key(callee)
            || tree.functions.functions.contains_key(callee)
            || rejected.contains_key(callee)
    });
    let functions: ConstantFunctionTable = subroutines
        .into_iter()
        .filter(|subroutine| !subroutine.is_task)
        .filter_map(|subroutine| {
            let return_var = subroutine
                .return_var
                .clone()
                .zip(subroutine.return_type.clone());
            let params = subroutine
                .params
                .iter()
                .map(|param| (param.name.clone(), param.r#type.clone()))
                .collect();
            Some((
                subroutine.name.clone(),
                ConstantFunction {
                    declared_result: dimensions
                        .function_return_types
                        .get(&subroutine.name)
                        .and_then(|metadata| metadata.declared_result.clone()),
                    argument_names: subroutine
                        .params
                        .iter()
                        .map(|param| param.source_name.clone())
                        .collect(),
                    argument_defaults: subroutine
                        .params
                        .iter()
                        .map(|param| param.default.clone())
                        .collect(),
                    params,
                    return_var: Some(return_var?),
                    body: subroutine.body,
                },
            ))
        })
        .collect();
    let mut functions = functions;
    for (name, error) in readers {
        functions.remove(&name);
        rejected.entry(name).or_insert(error);
    }
    ConstantFunctions {
        scanned: session
            .constant_calls_only
            .then(|| session.foreign.constant_calls())
            .flatten(),
        report: session.foreign.constant_calls_report(),
        misses_fail: session.foreign.constant_call_misses_fail(),
        errors: Arc::new(FunctionErrors {
            all: None,
            by_name: rejected,
        }),
        functions: Arc::new(functions),
        locals: Arc::new(
            locals
                .into_iter()
                .map(|local| (local.name, local.r#type))
                .collect(),
        ),
    }
}

/// A constant function may only call other constant functions or suitable
/// system functions. Reject unresolved callees and simulation-state readers
/// even in unexecuted branches, propagating the error to callers (13.4.3).
fn invalid_constant_functions(
    functions: &[Subroutine],
    declared: impl Fn(&str) -> bool,
) -> HashMap<String, AnalyzerError> {
    let mut readers: HashMap<String, AnalyzerError> = HashMap::default();
    let mut callees: HashMap<&str, Vec<&str>> = HashMap::default();
    for function in functions.iter().filter(|function| !function.is_task) {
        let name = &function.name;
        let mut exprs: Vec<&Expr> = function
            .params
            .iter()
            .filter_map(|param| param.default.as_ref())
            .collect();
        let mut calls = Vec::new();
        let mut selectors = Vec::new();
        // Constant-folded branches still constrain whether a declaration is
        // a constant function. Void callees also matter for discarded calls.
        for stmt in function.body.iter().chain(&function.sensitivity_body) {
            // A constant function ignores its system task calls (13.4.3), so
            // their arguments call nothing.
            stmt.walk(&mut |stmt| {
                if let Stmt::Call { name, .. } = stmt {
                    calls.push(name.as_str());
                }
                let targets = match stmt {
                    Stmt::Assign { lhs, .. } => std::slice::from_ref(lhs),
                    Stmt::AssignConcat { parts, .. } => parts.as_slice(),
                    _ => &[],
                };
                for lhs in targets {
                    if let LValue::Select {
                        msb,
                        lsb,
                        array_slice_width,
                        ..
                    } = lhs
                    {
                        selectors.extend([msb, lsb]);
                        selectors.extend(array_slice_width);
                    }
                }
                if !matches!(stmt, Stmt::SystemTask { .. }) {
                    exprs.extend(lifetimes::stmt_exprs(stmt));
                }
            });
        }
        let mut callees_in_exprs = Vec::new();
        for expr in exprs {
            visit_expr_calls(expr, &mut |callee, _| callees_in_exprs.push(callee));
        }
        for selector in selectors {
            visit_const_calls(selector, &mut |callee, _| callees_in_exprs.push(callee));
        }
        let mut reads = None;
        for callee in callees_in_exprs {
            match callee {
                Callee::System(system) if system.reads_simulation_state() => {
                    reads.get_or_insert(*system);
                }
                Callee::System(_)
                | Callee::String(_)
                | Callee::Object(_)
                | Callee::Checked { .. }
                | Callee::Stream(_)
                | Callee::ElementConditional(_)
                | Callee::Lookup { .. } => {}
                Callee::Subroutine(callee) => calls.push(callee.as_str()),
            }
        }
        if let Some(system) = reads {
            readers.insert(
                name.clone(),
                AnalyzerError::InvalidSystemTfCall {
                    name: system.name().into(),
                    detail: format!("not permitted in constant function `{name}`"),
                },
            );
        }
        callees.insert(name, calls);
    }
    for (&caller, calls) in &callees {
        if let Some(&missing) = calls
            .iter()
            .find(|&&callee| !callees.contains_key(callee) && !declared(callee))
        {
            readers.entry(caller.to_owned()).or_insert_with(|| {
                AnalyzerError::UndeclaredIdentifier {
                    name: missing.to_owned(),
                    context: format!("call in constant function `{caller}`"),
                }
            });
        }
    }
    // A caller of an invalid constant function is itself invalid.
    loop {
        let found: Vec<(String, AnalyzerError)> = callees
            .iter()
            .filter(|(name, _)| !readers.contains_key(**name))
            .filter_map(|(name, calls)| {
                let error = calls.iter().find_map(|callee| readers.get(*callee))?;
                Some((name.to_string(), error.clone()))
            })
            .collect();
        if found.is_empty() {
            return readers;
        }
        readers.extend(found);
    }
}

/// Actual argument presence, including explicit holes in procedural calls.
#[derive(Clone, Copy)]
pub(in crate::ast) enum CallArguments<'a> {
    Expressions(&'a [Option<Expr>]),
    Constants(&'a [ConstExpr]),
}

impl CallArguments<'_> {
    pub(in crate::ast) fn is_present(self, index: usize) -> bool {
        match self {
            Self::Expressions(args) => args.get(index).is_some_and(Option::is_some),
            Self::Constants(args) => index < args.len(),
        }
    }
}

/// Calls in an expression, including the index expressions represented by
/// ConstExpr. Those indices can contain runtime calls in procedural code.
pub(in crate::ast) fn visit_expr_calls<'a>(
    expr: &'a Expr,
    f: &mut impl FnMut(&'a Callee, CallArguments<'a>),
) {
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => {}
        Expr::Call { callee, args, .. } => {
            f(callee, CallArguments::Expressions(args));
            for arg in args.iter().flatten() {
                visit_expr_calls(arg, f);
            }
        }
        Expr::Select { expr, msb, lsb, .. } => {
            visit_expr_calls(expr, f);
            visit_const_calls(msb, f);
            visit_const_calls(lsb, f);
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => visit_expr_calls(expr, f),
        Expr::Concat(parts) => {
            for part in parts {
                visit_expr_calls(part, f);
            }
        }
        Expr::RepeatConcat { count, parts } => {
            visit_const_calls(count, f);
            for part in parts {
                visit_expr_calls(part, f);
            }
        }
        Expr::Binary { left, right, .. } => {
            visit_expr_calls(left, f);
            visit_expr_calls(right, f);
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            visit_expr_calls(condition, f);
            visit_expr_calls(then_expr, f);
            visit_expr_calls(else_expr, f);
        }
        Expr::Inside { expr, items } => {
            visit_expr_calls(expr, f);
            for item in items {
                for expr in item.exprs() {
                    visit_expr_calls(expr, f);
                }
            }
        }
    }
}

pub(in crate::ast) fn visit_const_calls<'a>(
    expr: &'a ConstExpr,
    f: &mut impl FnMut(&'a Callee, CallArguments<'a>),
) {
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => {}
        ConstExpr::Function { callee, args, .. } => {
            f(callee, CallArguments::Constants(args));
            for arg in args {
                visit_const_calls(arg, f);
            }
        }
        ConstExpr::Select { expr, bit } => {
            visit_const_calls(expr, f);
            visit_const_calls(bit, f);
        }
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            visit_const_calls(expr, f);
            visit_const_calls(msb, f);
            visit_const_calls(lsb, f);
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => {
            visit_const_calls(expr, f)
        }
        ConstExpr::Binary { left, right, .. } => {
            visit_const_calls(left, f);
            visit_const_calls(right, f);
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            visit_const_calls(condition, f);
            visit_const_calls(then_expr, f);
            visit_const_calls(else_expr, f);
        }
    }
}

/// Fill defaults in the declaration's bound scope; runtime IR keeps its holes.
pub(super) fn resolved_arguments(
    functions: &ConstantFunctions,
    callee: &Callee,
    args: &[Option<Expr>],
) -> Option<Vec<Expr>> {
    let functions = &functions.functions;
    let Some(function) = callee.subroutine().and_then(|name| functions.get(name)) else {
        return args.iter().cloned().collect();
    };
    if args.len() > function.params.len() {
        return None;
    }
    (0..function.params.len())
        .map(|position| {
            args.get(position)
                .cloned()
                .flatten()
                .or_else(|| function.argument_defaults[position].clone())
        })
        .collect()
}

/// Check arity and defaults without evaluating any actual argument.
pub(super) fn validate_argument_bindings(
    functions: &ConstantFunctions,
    name: &str,
    present: &[bool],
) -> Converted<()> {
    {
        let functions = &functions.functions;
        let Some(function) = functions.get(name) else {
            // The raw syntax validator reports functions that cannot be used
            // in constant expressions, including conversion errors.
            return Ok(());
        };
        if present.len() > function.params.len() {
            return Err(unsupported(format!("too many arguments of `{name}`")));
        }
        for (position, default) in function.argument_defaults.iter().enumerate() {
            if !present.get(position).copied().unwrap_or(false) && default.is_none() {
                return Err(unsupported(format!(
                    "omitted argument {} of `{name}`",
                    position + 1
                )));
            }
        }
        Ok(())
    }
}

/// A named constant call can be folded only when its body and actuals evaluate.
pub(super) fn eval_expression_literal(
    functions: &ConstantFunctions,
    expr: &Expr,
    constants: &ConstEnv,
) -> Option<typecheck::IntegralLiteral> {
    let Expr::Call {
        callee: Callee::Subroutine(_),
        ..
    } = expr
    else {
        return None;
    };
    let env = Environment {
        constants,
        functions,
    };
    let constants: &dyn ConstantEnvironment = &env;
    Frame::new(constants, &mut Budget::default())
        .eval(expr)
        .map(Value::into_literal)
}

/// The value of a call of an installed constant function.
#[cfg(test)]
fn eval_call(
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &dyn ConstantEnvironment,
) -> Option<i128> {
    eval_ir_call(name, args, constants, &mut Budget::default())?
        .number()
        .copied()
}

/// The value of a call of a constant function inside an evaluation that
/// spends `budget`.
pub(crate) fn eval_call_budgeted(
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<i128> {
    eval_ir_call(name, args, constants, budget)?
        .number()
        .copied()
}

/// The sized four-state value of a call of a constant function inside an
/// evaluation that spends `budget`.
pub(crate) fn eval_call_literal_budgeted(
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<typecheck::IntegralLiteral> {
    eval_ir_call(name, args, constants, budget).map(Value::into_literal)
}

fn eval_ir_call(
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<Value> {
    Frame::new(constants, budget).eval(&ir_call_expr(name, args))
}

pub(crate) fn eval_real_call(
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<f64> {
    Frame::new(constants, budget).eval_real(&ir_call_expr(name, args))
}

fn ir_call_expr(name: &str, args: &[crate::ir::ConstExpr]) -> Expr {
    Expr::Call {
        callee: Callee::Subroutine(name.into()),
        args: args
            .iter()
            .cloned()
            .map(|arg| Some(parameters::const_expr_to_expr(arg)))
            .collect(),
        arg_order: Vec::new(),
    }
}

/// Preserve the declared result type when freezing a caller's function value.
pub(super) fn eval_call_literal(
    functions: &ConstantFunctions,
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &ConstEnv,
) -> Option<typecheck::IntegralLiteral> {
    let env = Environment {
        constants,
        functions,
    };
    eval_ir_call(name, args, &env, &mut Budget::default()).map(Value::into_literal)
}

/// The constants of a scope with the values of its unpacked array
/// parameters, each of which a function reads as one wide value.
struct WithArrays<'a> {
    constants: &'a ConstEnv,
    arrays: &'a HashMap<String, typecheck::IntegralLiteral>,
}

impl ConstantEnvironment for WithArrays<'_> {
    fn get(&self, name: &str) -> Option<&i128> {
        self.constants.get(name)
    }
    fn literal(&self, name: &str) -> Option<&typecheck::IntegralLiteral> {
        self.arrays.get(name)
    }
}

/// [`eval_call_literal`] of a function that may read the unpacked array
/// parameters `arrays` of the caller's scope.
pub(super) fn eval_call_literal_with_arrays(
    functions: &ConstantFunctions,
    name: &str,
    args: &[crate::ir::ConstExpr],
    constants: &ConstEnv,
    arrays: &HashMap<String, typecheck::IntegralLiteral>,
) -> Option<typecheck::IntegralLiteral> {
    let constants = WithArrays { constants, arrays };
    let env = Environment {
        constants: &constants,
        functions,
    };
    eval_ir_call(name, args, &env, &mut Budget::default()).map(Value::into_literal)
}

/// The value of a call of function `name` of `constants`, whose frame sees
/// the constants of the caller's scope but not the caller's locals.
fn call_value(
    name: &str,
    args: &[Value],
    constants: &dyn ConstantEnvironment,
    budget: &mut Budget,
) -> Option<Value> {
    budget.charge()?;
    let functions = constants.functions()?;
    functions.check_evaluated(name);
    let function = functions.functions.get(name)?;
    if budget.depth >= MAX_DEPTH {
        return None;
    }
    budget.depth += 1;
    let value = call_in_frame(function, args, Frame::new(constants, budget));
    budget.depth -= 1;
    value
}

#[cfg(test)]
fn call(
    function: &ConstantFunction,
    args: &[i128],
    constants: &dyn ConstantEnvironment,
) -> Option<i128> {
    let args = args.iter().copied().map(Value::integer).collect::<Vec<_>>();
    call_in_frame(
        function,
        &args,
        Frame::new(constants, &mut Budget::default()),
    )?
    .number()
    .copied()
}

fn call_in_frame(
    function: &ConstantFunction,
    args: &[Value],
    mut frame: Frame<'_>,
) -> Option<Value> {
    if args.len() > function.params.len() {
        return None;
    }
    #[cfg(test)]
    FUNCTION_CALLS.with(|count| count.set(count.get() + 1));
    for (position, (name, r#type)) in function.params.iter().enumerate() {
        frame.declare(name, r#type)?;
        let value = match args.get(position) {
            Some(value) => value.clone(),
            None => {
                let width = frame.type_of(name)?.0;
                frame.assignment_value(
                    function.argument_defaults[position].as_ref()?,
                    width,
                    precision(r#type),
                )?
            }
        };
        frame.set(name, value)?;
    }
    let (return_name, return_type) = function.return_var.as_ref()?;
    frame.declare(return_name, return_type)?;
    frame.return_target = Some((frame.type_of(return_name)?.0, precision(return_type)));
    let initial = frame.initial_value(return_name, return_type)?;
    frame.set(return_name, initial)?;
    match frame.block(&function.body)? {
        Flow::Return(Some(value)) => {
            frame.set(return_name, value)?;
        }
        Flow::Next | Flow::Return(None) => {}
        Flow::Break | Flow::Continue | Flow::Disable(_) => return None,
    }
    frame.scope.values.remove(return_name)
}

enum Flow {
    Next,
    Break,
    Continue,
    Return(Option<Value>),
    /// Leave the named block of this id (9.6.2).
    Disable(u64),
}

/// Calls borrow their caller's values; only parameters, locals, the return
/// variable, and typed temporaries are owned here. Nested calls borrow this
/// overlay, preserving the former copied environment's lookup precedence.
struct Frame<'a> {
    scope: Locals<'a>,
    budget: &'a mut Budget,
    return_target: Option<(usize, Option<FloatPrecision>)>,
    temporaries: usize,
    iterations: usize,
}

/// What names in a frame denote: its own values over those of the
/// environment it was called in.
struct Locals<'a> {
    constants: &'a dyn ConstantEnvironment,
    values: HashMap<String, Value>,
    types: HashMap<String, (usize, bool)>,
    /// The declared range `(left, right)` of each variable with one packed
    /// dimension, whose selects name declared indices.
    ranges: HashMap<String, (i128, i128)>,
    two_state: HashSet<String>,
    floating: HashMap<String, FloatPrecision>,
}

impl Locals<'_> {
    fn type_of(&self, name: &str) -> Option<(usize, bool)> {
        self.types.get(name).copied().or_else(|| {
            dimensions::parameter_type_from_lookup(name, &|marker| {
                self.constants.get(marker).copied()
            })
            .map(|ty| (ty.width, ty.signed))
        })
    }
}

/// `value` as a `width`-bit value of the given signedness.
fn fit(value: i128, width: usize, signed: bool) -> i128 {
    if width == 0 || width >= 128 {
        return value;
    }
    let mask = (1u128 << width) - 1;
    let truncated = (value as u128) & mask;
    if signed && truncated & (1u128 << (width - 1)) != 0 {
        (truncated | !mask) as i128
    } else {
        truncated as i128
    }
}

impl ConstantEnvironment for Locals<'_> {
    fn functions(&self) -> Option<&ConstantFunctions> {
        self.constants.functions()
    }
    fn get(&self, name: &str) -> Option<&i128> {
        match self.values.get(name) {
            Some(value) => value.number(),
            None => self.constants.get(name),
        }
    }
    fn literal(&self, name: &str) -> Option<&typecheck::IntegralLiteral> {
        match self.values.get(name) {
            Some(value) => value.wide(),
            None => self.constants.literal(name),
        }
    }
}

impl<'a> Frame<'a> {
    fn new(constants: &'a dyn ConstantEnvironment, budget: &'a mut Budget) -> Self {
        Self {
            scope: Locals {
                constants,
                values: HashMap::default(),
                types: HashMap::default(),
                ranges: HashMap::default(),
                two_state: HashSet::default(),
                floating: HashMap::default(),
            },
            budget,
            return_target: None,
            temporaries: 0,
            iterations: 0,
        }
    }

    fn type_of(&self, name: &str) -> Option<(usize, bool)> {
        self.scope.type_of(name)
    }

    /// The value of `expr`, whose calls spend this frame's budget.
    fn eval_lowered(&mut self, expr: &crate::ir::ConstExpr) -> Option<i128> {
        let scope = &self.scope;
        crate::typecheck::eval_const_expr_with_types_in_env_budgeted(
            expr,
            scope,
            &|name| scope.type_of(name),
            self.budget,
        )
    }

    fn declare(&mut self, name: &str, r#type: &crate::ir::Type) -> Option<()> {
        if self.budget.two_state.is_some()
            && matches!(
                r#type.kind(),
                crate::ir::TypeKind::Real
                    | crate::ir::TypeKind::Shortreal
                    | crate::ir::TypeKind::String
                    | crate::ir::TypeKind::Object
            )
        {
            return None;
        }
        if !r#type.unpacked_ranges().is_empty() {
            self.scope.constants.functions()?;
        }
        // Resolved runtime types already include unpacked dimensions.
        // Elaboration types still need their dimensions evaluated here.
        let width = if let Some(width) = r#type.resolved_width() {
            width.max(1)
        } else {
            let mut width = crate::typecheck::resolve_packed_width_in_env_budgeted(
                r#type.packed_ranges(),
                &self.scope,
                self.budget,
            )?
            .max(1);
            for range in r#type.unpacked_ranges() {
                let (left, right) = range.resolved_bounds().or_else(|| {
                    Some((
                        self.eval_lowered(range.left())?,
                        self.eval_lowered(range.right())?,
                    ))
                })?;
                let count = usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?;
                width = width.checked_mul(count)?;
            }
            width
        };
        if width > constant_folding::MAX_CONSTANT_CONCAT_BITS {
            return None;
        }
        if let Some(precision) = precision(r#type) {
            self.scope.floating.insert(name.into(), precision);
        }
        if r#type.kind() == crate::ir::TypeKind::Bit {
            self.scope.two_state.insert(name.to_string());
        }
        self.scope
            .types
            .insert(name.to_string(), (width, r#type.is_signed()));
        // The bounds the lowering of a process maps selects by.
        self.scope.ranges.remove(name);
        let range = match r#type.packed_bounds() {
            Some(&[bounds]) => Some(bounds),
            Some(_) => None,
            None => match r#type.packed_ranges() {
                [range] => self
                    .eval_lowered(range.left())
                    .zip(self.eval_lowered(range.right())),
                _ => None,
            },
        };
        if let Some(range) = range
            && r#type.unpacked_ranges().is_empty()
        {
            self.scope.ranges.insert(name.to_string(), range);
        }
        Some(())
    }

    /// The bit position of declared index `index` of variable `name`: a
    /// select of a variable with one packed dimension names declared
    /// indices, counted from its right bound towards its left one (IEEE
    /// 1800-2023 7.4.1, 11.5.1), as the lowering of a process maps them.
    fn position(&self, name: &str, index: i128) -> Option<i128> {
        match self.scope.ranges.get(name) {
            Some(&(left, right)) if left >= right => index.checked_sub(right),
            Some(&(_, right)) => right.checked_sub(index),
            None => Some(index),
        }
    }

    fn initial_value(&self, name: &str, ty: &crate::ir::Type) -> Option<Value> {
        if ty.is_unpacked_union()
            && let Some(literal) = ty.union_initial_value(self.type_of(name)?.0)
        {
            let value = Value::from_literal(literal);
            return Some(if self.budget.two_state == Some(true) {
                value.into_two_state()
            } else {
                value
            });
        }
        if self.budget.two_state == Some(true)
            || ty.kind() == crate::ir::TypeKind::Bit
            || precision(ty).is_some()
        {
            return Some(Value::integer(0));
        }
        let (width, _) = self.type_of(name)?;
        typecheck::parse_integral_literal(&format!("{width}'bx")).map(Value::from_literal)
    }

    fn set(&mut self, name: &str, value: Value) -> Option<()> {
        let value = match self.type_of(name) {
            Some((width, signed)) => value.resize(width, signed)?,
            None => value,
        };
        let value = if self.scope.two_state.contains(name) || self.budget.two_state == Some(true) {
            value.into_two_state()
        } else {
            value
        };
        self.scope.values.insert(name.to_string(), value);
        Some(())
    }

    fn tick(&mut self) -> Option<()> {
        self.budget.charge()?;
        self.iterations += 1;
        (self.iterations <= MAX_ITERATIONS).then_some(())
    }

    fn eval(&mut self, expr: &Expr) -> Option<Value> {
        let lowered: crate::ir::ConstExpr = self.lower(expr)?;
        self.integral_value(&lowered)
    }

    fn condition_value(&mut self, expr: &Expr) -> Option<Value> {
        let lowered = self.lower(expr)?;
        if typecheck::const_expr_has_real_type(&lowered) {
            let value = self.real_value(lowered)?;
            return Some(Value::integer(i128::from(value != 0.0)));
        }
        self.integral_value(&lowered)
    }

    fn integral_value(&mut self, lowered: &crate::ir::ConstExpr) -> Option<Value> {
        let scope = &self.scope;
        if let Some(literal) = typecheck::eval_const_integral_literal_in_env_budgeted(
            lowered,
            scope,
            &|name| scope.type_of(name),
            self.budget,
        ) {
            return Some(Value::from_literal(literal));
        }
        self.eval_lowered(lowered).map(Value::integer)
    }

    fn eval_real(&mut self, expr: &Expr) -> Option<f64> {
        let lowered = self.lower(expr)?;
        self.real_value(lowered)
    }

    fn real_value(&mut self, expr: crate::ir::ConstExpr) -> Option<f64> {
        let scope = &self.scope;
        let expr = typecheck::substitute_typed_constants_with_lookup(expr, scope, &|name| {
            scope.type_of(name)
        });
        typecheck::eval_real_const_expr_budgeted(&expr, scope, self.budget)
    }

    fn assignment_value(
        &mut self,
        expr: &Expr,
        width: usize,
        precision: Option<FloatPrecision>,
    ) -> Option<Value> {
        if let Some(precision) = precision {
            let value = self.eval_real(expr)?;
            return Some(Value::integer(match precision {
                FloatPrecision::F32 => i128::from((value as f32).to_bits()),
                FloatPrecision::F64 => i128::from(value.to_bits()),
            }));
        }
        if width > constant_folding::MAX_CONSTANT_CONCAT_BITS {
            return None;
        }
        if let Expr::Literal(text) = expr
            && text.trim_start().starts_with('\'')
            && let Some(text) = resize_unbased_fill_literal_for_cast(text, width, false)
        {
            return typecheck::parse_integral_literal(&text).map(Value::from_literal);
        }
        let lowered: crate::ir::ConstExpr = self.lower(expr)?;
        if typecheck::const_expr_has_real_type(&lowered) {
            return self
                .real_value(lowered)
                .map(typecheck::round_real_to_i128)
                .map(Value::integer);
        }
        let scope = &self.scope;
        if let Some(literal) = typecheck::eval_const_assignment_in_env_budgeted(
            &lowered,
            scope,
            &|name| scope.type_of(name),
            width,
            self.budget,
        ) {
            return Some(Value::from_literal(literal));
        }
        self.eval_lowered(&lowered).map(Value::integer)
    }

    fn case_operand(&mut self, expr: &Expr, context: ExprType) -> Option<Value> {
        if context.width > constant_folding::MAX_CONSTANT_CONCAT_BITS {
            return None;
        }
        let lowered = self.lower(expr)?;
        let scope = &self.scope;
        typecheck::eval_case_operand_in_env_budgeted(
            &lowered,
            scope,
            &|name| scope.type_of(name),
            context.width,
            context.signed,
            self.budget,
        )
        .map(Value::from_literal)
    }

    /// Type queries must not execute a case label or select a conditional arm.
    fn expression_type(&mut self, expr: &Expr) -> Option<ExprType> {
        infer_const_expr_type(&self.type_placeholder(expr)?, &HashMap::default())
    }

    fn type_placeholder(&mut self, expr: &Expr) -> Option<ConstExpr> {
        let ty = |(width, signed)| ExprType { width, signed };
        let real = || ConstExpr::Literal("0.0".into());
        let placeholder = |ty: ExprType| ConstExpr::Resize {
            expr: Box::new(ConstExpr::Literal("0".into())),
            width: ty.width,
            signed: ty.signed,
        };
        let expression = match expr {
            Expr::Ident(name) if self.scope.floating.contains_key(name) => return Some(real()),
            Expr::Ident(name) => {
                return self
                    .type_of(name)
                    .map(ty)
                    .or_else(|| {
                        self.scope
                            .constants
                            .literal(name)
                            .map(|value| ty((value.width, value.signed)))
                    })
                    .map(placeholder);
            }
            Expr::Literal(text) => {
                // An unbased unsized fill is one bit in a self-determined
                // type query; its value fills the eventual case context.
                if matches!(
                    text.trim().to_ascii_lowercase().as_str(),
                    "'0" | "'1" | "'x" | "'z" | "'?"
                ) {
                    return Some(placeholder(ty((1, false))));
                }
                if typecheck::const_expr_has_real_type(&crate::ir::ConstExpr::Literal(text.clone()))
                {
                    return Some(real());
                }
                return typecheck::integral_literal_type_metadata(text)
                    .map(ty)
                    .map(placeholder);
            }
            Expr::Resize { width, signed, .. } => return Some(placeholder(ty((*width, *signed)))),
            Expr::Inside { .. } => return Some(placeholder(ty((1, false)))),
            Expr::Select {
                msb, lsb, signed, ..
            } => {
                // Indexed selects have a constant width even when their base
                // calls a function. Cancel the common base without executing it.
                let width = typecheck::select_range_width(msb, lsb, &ConstEnv::default()).or_else(
                    || {
                        let msb = self.eval_lowered(msb)?;
                        let lsb = self.eval_lowered(lsb)?;
                        usize::try_from(msb.abs_diff(lsb)).ok()?.checked_add(1)
                    },
                )?;
                return Some(placeholder(ty((width, *signed))));
            }
            Expr::Concat(parts) | Expr::RepeatConcat { parts, .. } => {
                let width = parts.iter().try_fold(0usize, |width, part| {
                    width.checked_add(self.expression_type(part)?.width)
                })?;
                let count = if let Expr::RepeatConcat { count, .. } = expr {
                    usize::try_from(self.eval_lowered(count)?).ok()?
                } else {
                    1
                };
                return Some(placeholder(ty((width.checked_mul(count)?, false))));
            }
            Expr::Call {
                callee: Callee::Subroutine(name),
                ..
            } => {
                let functions = self.scope.constants.functions()?;
                let (_, result) = functions.functions.get(name)?.return_var.as_ref()?;
                if precision(result).is_some() {
                    return Some(real());
                }
                let width = result.resolved_width().or_else(|| {
                    typecheck::resolve_packed_width_in_env_budgeted(
                        result.packed_ranges(),
                        &self.scope,
                        self.budget,
                    )
                })?;
                return Some(placeholder(ty((width, result.is_signed()))));
            }
            Expr::Call { callee, args, .. } => ConstExpr::Function {
                callee: callee.clone(),
                args: args
                    .iter()
                    .map(|arg| self.type_placeholder(arg.as_ref()?))
                    .collect::<Option<_>>()?,
                site: None,
            },
            Expr::Unary { op, expr } => ConstExpr::Unary {
                op: *op,
                expr: Box::new(self.type_placeholder(expr)?),
            },
            Expr::Binary { left, op, right } => ConstExpr::Binary {
                left: Box::new(self.type_placeholder(left)?),
                op: *op,
                right: Box::new(self.type_placeholder(right)?),
            },
            // The guard of a division by zero has the operation's type.
            Expr::Mux {
                then_expr,
                else_expr,
                ..
            } if division_guard(then_expr) => return self.type_placeholder(else_expr),
            Expr::Mux {
                then_expr,
                else_expr,
                ..
            } => ConstExpr::Mux {
                condition: Box::new(ConstExpr::Literal("0".into())),
                then_expr: Box::new(self.type_placeholder(then_expr)?),
                else_expr: Box::new(self.type_placeholder(else_expr)?),
            },
        };
        if typecheck::const_expr_has_real_type(&expression) {
            return Some(real());
        }
        if typecheck::is_real_predicate(&expression, None) {
            return Some(placeholder(ty((1, false))));
        }
        infer_const_expr_type(&expression, &HashMap::default()).map(placeholder)
    }

    fn truth(&mut self, expr: &Expr) -> Option<bool> {
        // An unknown procedural condition does not select the then branch.
        Some(self.condition_value(expr)?.truth() == Some(true))
    }

    fn temporary(&mut self, value: Value) -> Option<ConstExpr> {
        let (width, signed) = value.r#type();
        let name = format!("\0constant_function_temporary{}", self.temporaries);
        self.temporaries += 1;
        self.scope
            .types
            .insert(name.clone(), (width.max(1), signed));
        self.set(&name, value)?;
        Some(ConstExpr::Ident(name))
    }

    /// `expr` as a constant expression, with the parts the constant
    /// evaluator does not model replaced by typed temporaries.
    fn lower(&mut self, expr: &Expr) -> Option<ConstExpr> {
        let lowered = match expr {
            Expr::Ident(name) if let Some(&precision) = self.scope.floating.get(name) => {
                real_operand(self.scope.values.get(name)?, precision)?
            }
            Expr::Ident(name) => ConstExpr::Ident(name.clone()),
            Expr::Literal(value) => ConstExpr::Literal(value.clone()),
            Expr::Unary { op, expr } => ConstExpr::Unary {
                op: *op,
                expr: Box::new(self.lower(expr)?),
            },
            Expr::Binary { left, op, right } => ConstExpr::Binary {
                left: Box::new(self.lower(left)?),
                op: *op,
                right: Box::new(self.lower(right)?),
            },
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => self.lower_mux(condition, then_expr, else_expr)?,

            Expr::Call {
                callee: Callee::Subroutine(name),
                args,
                ..
            } => {
                let functions = self.scope.constants.functions()?.functions.clone();
                let function = functions.get(name)?;
                let actuals = resolved_arguments(
                    self.scope.constants.functions()?,
                    &Callee::Subroutine(name.clone()),
                    args,
                )?;
                let mut values = Vec::with_capacity(actuals.len());
                for (arg, (_, ty)) in actuals.iter().zip(&function.params) {
                    let width = ty.resolved_width().or_else(|| {
                        typecheck::resolve_packed_width_in_env_budgeted(
                            ty.packed_ranges(),
                            &self.scope,
                            self.budget,
                        )
                    })?;
                    values.push(self.assignment_value(arg, width, precision(ty))?);
                }
                if actuals.len() > function.params.len() {
                    return None;
                }
                let value = call_value(name, &values, self.scope.constants, self.budget)?;
                match precision(&function.return_var.as_ref()?.1) {
                    Some(precision) => real_operand(&value, precision)?,
                    None => self.temporary(value)?,
                }
            }
            Expr::Call { callee, args, .. } => ConstExpr::Function {
                callee: callee.clone(),
                args: resolved_arguments(self.scope.constants.functions()?, callee, args)?
                    .iter()
                    .map(|arg| self.lower(arg))
                    .collect::<Option<_>>()?,
                site: None,
            },
            Expr::Select {
                expr,
                msb,
                lsb,
                signed,
            } => {
                let mut msb = self.eval_lowered(msb)?;
                let mut lsb = self.eval_lowered(lsb)?;
                if let Expr::Ident(name) = &**expr {
                    msb = self.position(name, msb)?;
                    lsb = self.position(name, lsb)?;
                }
                ConstExpr::SelectRange {
                    expr: Box::new(self.lower(expr)?),
                    msb: Box::new(const_expr_from_i128(msb)),
                    lsb: Box::new(const_expr_from_i128(lsb)),
                    signed: *signed,
                }
            }
            Expr::Resize {
                expr,
                width,
                signed,
            } => ConstExpr::Resize {
                expr: Box::new(self.lower(expr)?),
                width: *width,
                signed: *signed,
            },
            Expr::Inside { expr, items } => self.lower_inside(expr, items)?,

            Expr::Concat(_) | Expr::RepeatConcat { .. } => {
                let literal = self.concat_literal(expr)?;
                if literal.width == 0 {
                    return None;
                }
                self.temporary(Value::from_literal(literal))?
            }
        };
        // Runtime two-state evaluation discards X/Z at operation boundaries.
        // This interpreter uses four-state expression rules. Only reuse a
        // result when every intermediate is known; otherwise runtime lowering
        // supplies the state-mode semantics (including out-of-range selects).
        if self.budget.two_state == Some(true) {
            let scope = &self.scope;
            let literal = typecheck::eval_const_integral_literal_in_env_budgeted(
                &lowered,
                scope,
                &|name| scope.type_of(name),
                self.budget,
            )?;
            if literal.mask != BigUint::default() {
                return None;
            }
        }
        Some(lowered)
    }

    fn skipped_operand(&mut self, expr: &Expr) -> Option<ConstExpr> {
        let operand = self.type_placeholder(expr)?;
        if matches!(&operand, ConstExpr::Resize { width, .. } if *width > constant_folding::MAX_CONSTANT_CONCAT_BITS)
        {
            return None;
        }
        Some(operand)
    }

    #[inline(never)]
    fn lower_mux(
        &mut self,
        condition: &Expr,
        then_expr: &Expr,
        else_expr: &Expr,
    ) -> Option<ConstExpr> {
        // The guard of a division or modulus by an operand that may be zero
        // (see `guard_zero_divisions`): the operation itself, or for a zero
        // divisor the operation by an unknown one, every bit of whose result
        // is unknown at the width its context gives it (IEEE 1800-2023
        // 11.4.2, 11.8.2).
        if division_guard(then_expr) {
            if self.condition_value(condition)?.truth() == Some(false) {
                return self.lower(else_expr);
            }
            let Expr::Binary { left, op, right } = else_expr else {
                return None;
            };
            let ExprType { width, signed } = self.expression_type(right)?;
            return Some(ConstExpr::Binary {
                left: Box::new(self.lower(left)?),
                op: *op,
                right: Box::new(ConstExpr::Literal(format!(
                    "{width}'{}b{}",
                    if signed { "s" } else { "" },
                    "x".repeat(width.max(1))
                ))),
            });
        }
        let condition = self.condition_value(condition)?;
        let truth = condition.truth();
        let condition = self.temporary(condition)?;
        // The skipped arm still contributes its type (11.8.1), but its value
        // and calls must not be evaluated (11.4.11). Keep the mux so an outer
        // size context can reach arithmetic inside the selected arm (11.8.2).
        let (then_expr, else_expr) = match truth {
            Some(true) => {
                let skipped = self.skipped_operand(else_expr)?;
                (self.lower(then_expr)?, skipped)
            }
            Some(false) => {
                let skipped = self.skipped_operand(then_expr)?;
                (skipped, self.lower(else_expr)?)
            }
            None => (self.lower(then_expr)?, self.lower(else_expr)?),
        };
        Some(ConstExpr::Mux {
            condition: Box::new(condition),
            then_expr: Box::new(then_expr),
            else_expr: Box::new(else_expr),
        })
    }

    #[inline(never)]
    fn lower_inside(&mut self, expr: &Expr, items: &[InsideItem]) -> Option<ConstExpr> {
        // Keep comparisons as four-state expressions. Procedural truth
        // would turn an unknown membership result into a known zero.
        let selector = self.lower(expr)?;
        let mut result = Some(false);
        for item in items {
            let comparison = match item {
                InsideItem::Value(item) => constant_folding::inside_value(
                    &selector,
                    self.lower(item)?,
                    self.scope.constants.functions(),
                ),
                InsideItem::Range { low, high } => {
                    let mut bound = |expr: &Expr| {
                        if matches!(expr, Expr::Literal(text) if text == "$") {
                            Some(None)
                        } else {
                            self.lower(expr).map(Some)
                        }
                    };
                    constant_folding::inside_range(&selector, bound(low)?, bound(high)?)
                }
            };
            let scope = &self.scope;
            let comparison = typecheck::eval_const_integral_literal_in_env_budgeted(
                &comparison,
                scope,
                &|name| scope.type_of(name),
                self.budget,
            )?;
            result = match (result, typecheck::integral_literal_truth(&comparison)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            };
        }
        Some(ConstExpr::Literal(
            match result {
                Some(true) => "1'b1",
                Some(false) => "1'b0",
                None => "1'bx",
            }
            .into(),
        ))
    }

    /// Fold concatenations with each operand's own width before the surrounding
    /// assignment can resize the value.
    fn concat_literal(&mut self, expr: &Expr) -> Option<crate::typecheck::IntegralLiteral> {
        self.tick()?;
        let (parts, count) = match expr {
            Expr::Concat(parts) => (parts, 1),
            Expr::RepeatConcat { count, parts } => {
                let count = usize::try_from(self.eval_lowered(count)?).ok()?;
                (parts, count)
            }
            _ => {
                let lowered: crate::ir::ConstExpr = self.lower(expr)?;
                let scope = &self.scope;
                return crate::typecheck::eval_const_integral_literal_in_env_budgeted(
                    &lowered,
                    scope,
                    &|name| scope.type_of(name),
                    self.budget,
                );
            }
        };
        let mut width = 0usize;
        let mut value = BigUint::default();
        let mut mask = BigUint::default();
        for part in parts {
            let literal = self.concat_literal(part)?;
            width = width.checked_add(literal.width)?;
            if width > constant_folding::MAX_CONSTANT_CONCAT_BITS {
                return None;
            }
            value = (value << literal.width) | literal.value;
            mask = (mask << literal.width) | literal.mask;
        }
        let total = width.checked_mul(count)?;
        if total > constant_folding::MAX_CONSTANT_CONCAT_BITS {
            return None;
        }
        let mut result_value = BigUint::default();
        let mut result_mask = BigUint::default();
        // A zero-width group remains empty for any count, without iterating.
        for _ in 0..if width == 0 { 0 } else { count } {
            result_value = (result_value << width) | &value;
            result_mask = (result_mask << width) | &mask;
        }
        Some(crate::typecheck::IntegralLiteral {
            width: total,
            signed: false,
            value: result_value,
            mask: result_mask,
        })
    }

    fn block(&mut self, stmts: &[Stmt]) -> Option<Flow> {
        for stmt in stmts {
            match self.stmt(stmt)? {
                Flow::Next => {}
                flow => return Some(flow),
            }
        }
        Some(Flow::Next)
    }

    /// A structure result is a single flat value. Local initializers
    /// and argument copy-in unpack it into the members, most significant
    /// first. Read the entire right-hand side before changing any local.
    fn assign_members(&mut self, parts: &[LValue], rhs: &Expr) -> Option<()> {
        let mut targets = Vec::with_capacity(parts.len());
        let mut width = 0usize;
        for part in parts {
            let LValue::Ident(name) = part else {
                return None;
            };
            // Input members have no separate declaration statement.
            if !self.scope.types.contains_key(name) {
                let ty = self.scope.constants.functions()?.locals.get(name)?.clone();
                self.declare(name, &ty)?;
            }
            let bits = self.type_of(name)?.0;
            width = width.checked_add(bits)?;
            if width > constant_folding::MAX_CONSTANT_CONCAT_BITS {
                return None;
            }
            targets.push((name, bits));
        }
        let row = self
            .assignment_value(rhs, width, None)?
            .resize(width, false)?
            .into_literal();
        for (name, bits) in targets {
            width -= bits;
            let keep = (BigUint::from(1u8) << bits) - BigUint::from(1u8);
            let part = typecheck::IntegralLiteral {
                width: bits,
                signed: false,
                value: (&row.value >> width) & &keep,
                mask: (&row.mask >> width) & keep,
            };
            self.set(name, Value::from_literal(part))?;
        }
        Some(())
    }

    fn assign(&mut self, lhs: &LValue, value: Value) -> Option<()> {
        match lhs {
            LValue::Object { .. } => crate::ast::lowered_object(),
            LValue::Ident(name) => {
                if self.type_of(name).is_none() {
                    let ty = self
                        .scope
                        .constants
                        .functions()?
                        .locals
                        .get(name)
                        .cloned()?;
                    self.declare(name, &ty)?;
                }
                self.set(name, value)?;
            }
            LValue::Select {
                name,
                msb,
                lsb,
                array_slice_width,
                array_slice_reversed,
                ..
            } => {
                // Aggregate slice ordering needs element-aware assignment;
                // leave that call to the ordinary runtime lowering.
                if array_slice_width.is_some() || *array_slice_reversed {
                    return None;
                }
                let msb = self.eval_lowered(msb)?;
                let lsb = self.eval_lowered(lsb)?;
                let (msb, lsb) = (self.position(name, msb)?, self.position(name, lsb)?);
                let old = self.scope.values.get(name)?.clone();
                let value = old.write(msb.max(lsb), msb.min(lsb), value)?;
                self.set(name, value)?;
            }
        }
        Some(())
    }

    #[inline(never)]
    fn case_statement(
        &mut self,
        kind: CaseKind,
        selector: &Expr,
        items: &[crate::procedural::CaseItemBase<Expr, LValue>],
        default: Option<&[Stmt]>,
    ) -> Option<Flow> {
        if matches!(kind, CaseKind::Z | CaseKind::X) {
            return None;
        }
        // All labels contribute to the common type, including labels
        // after the first match (12.5). Query their types without
        // executing them; labels are evaluated only in source order.
        let mut context = self.expression_type(selector)?;
        if kind == CaseKind::Exact {
            for item in items {
                for label in &item.labels {
                    let CaseLabel::Value(value) = label else {
                        return None;
                    };
                    let ty = self.expression_type(value)?;
                    context.width = context.width.max(ty.width);
                    context.signed &= ty.signed;
                }
            }
        }
        let selector = if kind == CaseKind::Exact {
            self.case_operand(selector, context)?
        } else {
            self.eval(selector)?
        };
        let ConstExpr::Ident(selector) = self.temporary(selector)? else {
            return None;
        };
        for item in items {
            for label in &item.labels {
                let comparison = match (&kind, label) {
                    (CaseKind::Inside, label) => Expr::Inside {
                        expr: Box::new(Expr::Ident(selector.clone())),
                        items: vec![match label {
                            CaseLabel::Value(value) => InsideItem::Value(value.clone()),
                            CaseLabel::Range { low, high } => InsideItem::Range {
                                low: low.clone(),
                                high: high.clone(),
                            },
                        }],
                    },
                    (_, CaseLabel::Value(value)) => {
                        let value = self.case_operand(value, context)?;
                        let ConstExpr::Ident(value) = self.temporary(value)? else {
                            return None;
                        };
                        Expr::Binary {
                            left: Box::new(Expr::Ident(selector.clone())),
                            op: BinaryOp::EqCase,
                            right: Box::new(Expr::Ident(value)),
                        }
                    }
                    (_, CaseLabel::Range { .. }) => return None,
                };
                if self.truth(&comparison)? {
                    return self.block(&item.body);
                }
            }
        }
        if let Some(default) = default {
            return self.block(default);
        }
        Some(Flow::Next)
    }

    fn stmt(&mut self, stmt: &Stmt) -> Option<Flow> {
        self.budget.charge()?;
        match stmt {
            Stmt::Assign { lhs, rhs, .. } => {
                let width = match lhs {
                    LValue::Object { .. } => crate::ast::lowered_object(),
                    LValue::Ident(name) => self.type_of(name)?.0,
                    LValue::Select { msb, lsb, .. } => {
                        usize::try_from(self.eval_lowered(msb)?.abs_diff(self.eval_lowered(lsb)?))
                            .ok()?
                            .checked_add(1)?
                    }
                };
                let floating = match lhs {
                    LValue::Ident(name) => self.scope.floating.get(name).copied(),
                    _ => None,
                };
                let value = self.assignment_value(rhs, width, floating)?;
                self.assign(lhs, value)?;
            }
            Stmt::AssignConcat {
                parts,
                rhs,
                nonblocking: false,
            } if self.budget.two_state.is_none() => {
                self.assign_members(parts, rhs)?;
            }
            Stmt::Local { name, init } => {
                let r#type = self
                    .scope
                    .constants
                    .functions()?
                    .locals
                    .get(name)
                    .cloned()?;
                self.declare(name, &r#type)?;
                let value = match init {
                    Some(init) => {
                        self.assignment_value(init, self.type_of(name)?.0, precision(&r#type))?
                    }
                    None => self.initial_value(name, &r#type)?,
                };
                self.set(name, value)?;
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                return if self.truth(condition)? {
                    self.block(then_body)
                } else {
                    self.block(else_body)
                };
            }
            Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => {
                return self.case_statement(*kind, selector, items, default.as_deref());
            }

            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => {
                if !matches!(self.block(init)?, Flow::Next) {
                    return None;
                }
                let mut remaining = match kind {
                    LoopKind::Repeat(count) => Some(*self.eval(count)?.number()?),
                    _ => None,
                };
                let mut first = true;
                loop {
                    self.tick()?;
                    let check = !(first && matches!(kind, LoopKind::DoWhile));
                    first = false;
                    if let Some(remaining) = &mut remaining {
                        if *remaining <= 0 {
                            break;
                        }
                        *remaining -= 1;
                    }
                    if check
                        && let Some(condition) = condition
                        && !self.truth(condition)?
                    {
                        break;
                    }
                    match self.block(body)? {
                        Flow::Next | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Some(Flow::Return(value)),
                        flow @ Flow::Disable(_) => return Some(flow),
                    }
                    if !matches!(self.block(step)?, Flow::Next) {
                        return None;
                    }
                }
            }
            Stmt::Break => return Some(Flow::Break),
            Stmt::Continue => return Some(Flow::Continue),
            Stmt::Block { id, body } => {
                return match self.block(body)? {
                    Flow::Disable(disabled) if disabled == *id => Some(Flow::Next),
                    flow => Some(flow),
                };
            }
            Stmt::DisableBlock(id) => return Some(Flow::Disable(*id)),
            Stmt::Return(value) => {
                let value = match value {
                    Some(value) => {
                        let (width, precision) = self.return_target?;
                        Some(self.assignment_value(value, width, precision)?)
                    }
                    None => None,
                };
                return Some(Flow::Return(value));
            }
            // A discarded value must still be a constant.
            Stmt::Eval(expr) => {
                self.eval(expr)?;
            }
            // Messages have no effect on the value. Unknown and unsupported
            // system tasks are rejected before elaboration. `$exit` is
            // ignored outside a program block (IEEE 1800-2023 24.7). Its
            // diagnostic belongs to the declaration, not to evaluation.
            Stmt::SystemTask { .. } => {}
            // A function has no timing controls (IEEE 1800-2023 13.4).
            Stmt::DelayedNonblocking { .. }
            | Stmt::Delay { .. }
            | Stmt::WaitEvent(_)
            | Stmt::WaitImplicit { .. }
            | Stmt::Wait(_) => {
                return None;
            }
            Stmt::Fork { .. }
            | Stmt::DeferActive
            | Stmt::AssertionRegion { .. }
            | Stmt::WaitFork
            | Stmt::DisableFork
            | Stmt::AssignConcat { .. }
            | Stmt::ProceduralAssign { .. }
            | Stmt::Deassign { .. }
            | Stmt::Force { .. }
            | Stmt::Release { .. }
            | Stmt::ForceStore { .. }
            | Stmt::Call { .. }
            | Stmt::Postponed(_) => return None,
        }
        Some(Flow::Next)
    }
}

#[cfg(test)]
use std::cell::Cell;
#[cfg(test)]
thread_local! {
    static FUNCTION_CALLS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
mod tests;

/// Whether `expr` is the unknown arm of the guard of a division by zero.
fn division_guard(expr: &Expr) -> bool {
    matches!(expr, Expr::Literal(text) if text == crate::DIV_ZERO_UNKNOWN_LITERAL)
}
