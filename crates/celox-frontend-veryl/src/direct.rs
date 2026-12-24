//! Build an interpreter program from analyzed Veryl declarations.
//! Each combinational block retains its source order, and clocked blocks
//! sample their right-hand sides before any nonblocking writes are published.

mod access;
mod aggregate;
mod function;
mod instance;
mod latch;
mod loops;
mod numeric;
mod process;
mod system;
#[cfg(test)]
mod tests;

use celox_design::{BinaryOp, DomainKind, InitialStateValue, PortTypeKind, UnaryOp};
use celox_frontend_core::direct::{Expr, Op, Plan, Stmt};
use function::{Calls, Effects};
use veryl_analyzer::{
    ir::{self, Component, Declaration, Expression, Factor, Module, Statement, VarId, VarKind},
    symbol::Affiliation,
};
use veryl_parser::resource_table::StrId;

use crate::{
    BuildConfig, HashMap, SourceVarId, VariableInfo, VariableKind,
    artifact::project_variable,
    bitaccess::celox_value_from_comptime_in_context,
    context_width::{
        ValueContext, binary_semantics, cast_semantics, expression_signed, get_expr_width,
        resolve_binary_op,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Timed,
    Rtl,
}

/// Timed simulation schedules initial blocks alongside design events.
pub fn lower(ir: &ir::Ir, top: &StrId, config: &BuildConfig, four_state: bool) -> Option<Plan> {
    lower_design(
        ir,
        top,
        config,
        four_state,
        Mode::Timed,
        &mut Binding::default(),
    )
}

/// The untimed host resumes a callable for each Veryl initial block.
pub fn lower_rtl(ir: &ir::Ir, top: &StrId, config: &BuildConfig, four_state: bool) -> Option<Plan> {
    lower_design(
        ir,
        top,
        config,
        four_state,
        Mode::Rtl,
        &mut Binding::default(),
    )
}

/// Preserve the source diagnostic when a direct connection cannot be bound.
/// Output destinations are continuous assignments and require static selects.
pub fn check_output_connections(ir: &ir::Ir) -> Result<(), crate::ParserError> {
    fn check(component: &Component) -> Result<(), crate::ParserError> {
        if let Component::Module(module) = component {
            for declaration in &module.declarations {
                if let Declaration::Inst(inst) = declaration {
                    for output in &inst.outputs {
                        for dst in &output.dst {
                            crate::module::ports::check_output_destination(dst)?;
                        }
                    }
                    check(&inst.component)?;
                }
            }
        }
        Ok(())
    }
    ir.components.iter().try_for_each(check)
}

/// State still live when a Veryl initial block suspends on a clock or reset.
/// These are dense, instance-local declaration IDs, before layout or aliasing.
#[derive(Clone, Copy, Debug)]
pub struct LoopFrame {
    pub current: SourceVarId,
    pub limit: SourceVarId,
    pub singleton: Option<SourceVarId>,
}

mod testbench;
pub use testbench::{
    BoundInstance, Dispatch, Entry, InitialId, InstanceBindings, NativeBlock, ResumeId,
};
pub(crate) use testbench::{InitialBlock, StatementBinding};

/// Direct lowering result for an external (e.g. SystemVerilog) child module.
pub struct ExternalChildPlan {
    pub plan: Plan,
    /// Declared port order: `(slot_index_in_plan_variables, restored_path_segments)`.
    pub port_order: Vec<(usize, Vec<String>)>,
}

/// Callback resolving a `$sv::*` instantiation into an unscheduled direct `Plan`.
pub type ExternalLowerer<'a> =
    dyn FnMut(&str) -> Result<Option<ExternalChildPlan>, crate::ParserError> + 'a;

#[derive(Default)]
struct Binding {
    instances: Option<Vec<InstanceBindings>>,
    warnings: Vec<crate::FrontendDiagnostic>,
    error: Option<crate::ParserError>,
    module: Option<StrId>,
    stage: &'static str,
    declaration: Option<usize>,
}

/// Lower one analyzed Veryl module (and its descendants, delegating `$sv::*`
/// instantiations to `external`) into an unscheduled direct `Plan`.
/// Callers link any shared packages, resolve bindings, bind events, and
/// schedule the combined root `Plan`.
pub fn lower_module_with_external(
    module: &Module,
    config: &BuildConfig,
    four_state: bool,
    timed: bool,
    external: &mut ExternalLowerer<'_>,
    diagnostics_out: &mut Vec<crate::FrontendDiagnostic>,
) -> Result<Option<Plan>, crate::ParserError> {
    let mut diagnostics = Binding::default();
    let mode = if timed { Mode::Timed } else { Mode::Rtl };
    let result = lower_module(
        module,
        config,
        four_state,
        mode,
        &mut diagnostics,
        Some(external),
    );
    if let Some(error) = diagnostics.error {
        return Err(error);
    }
    let Some((plan, _)) = result else {
        return Ok(None);
    };
    for diagnostic in diagnostics.warnings {
        if !diagnostics_out.iter().any(|d| d.same_site(&diagnostic)) {
            diagnostics_out.push(diagnostic);
        }
    }
    Ok(Some(plan))
}

impl Binding {
    fn enter(&mut self, module: StrId, stage: &'static str) {
        self.module = Some(module);
        self.stage = stage;
        self.declaration = None;
    }
}

/// Return diagnostics only for a complete, schedulable design. In
/// particular, an inferred latch supersedes Veryl's branch coverage warning.
pub fn interpret(
    ir: &ir::Ir,
    top: &StrId,
    config: &BuildConfig,
    timed: bool,
) -> Result<(Plan, Vec<crate::FrontendDiagnostic>), crate::ParserError> {
    interpret_inner(ir, top, config, timed, &mut Binding::default())
}

/// Bind one direct testbench and retain the state needed by its native compiler.
/// Ordinary interpretation does not build continuation tables.
pub fn interpret_testbench(
    ir: &ir::Ir,
    top: &StrId,
    config: &BuildConfig,
    instances: &mut Vec<InstanceBindings>,
) -> Result<(Plan, Vec<crate::FrontendDiagnostic>), crate::ParserError> {
    let mut diagnostics = Binding {
        instances: Some(Vec::new()),
        ..Default::default()
    };
    let result = interpret_inner(ir, top, config, false, &mut diagnostics)?;
    *instances = diagnostics.instances.unwrap();
    // Child IDs index the plan in declaration order, before the scheduler
    // groups the ports of repeated generate instances by name.
    for (entry, child) in instances[1..].iter_mut().zip(&result.0.instances) {
        entry.path = crate::InstancePath(child.path.clone());
        entry.indexed = child.indexed;
    }
    Ok(result)
}

fn interpret_inner(
    ir: &ir::Ir,
    top: &StrId,
    config: &BuildConfig,
    timed: bool,
    diagnostics: &mut Binding,
) -> Result<(Plan, Vec<crate::FrontendDiagnostic>), crate::ParserError> {
    let mode = if timed { Mode::Timed } else { Mode::Rtl };
    let Some(plan) = lower_design(ir, top, config, config.four_state, mode, diagnostics) else {
        check_output_connections(ir)?;
        let Some(module) = diagnostics.module else {
            return Err(crate::ParserError::TopNotFound {
                name: top.to_string(),
            });
        };
        let detail = match diagnostics.declaration {
            Some(index) => format!(
                "{} #{} in module `{}`",
                diagnostics.stage,
                index + 1,
                module
            ),
            None => format!("{} in module `{}`", diagnostics.stage, module),
        };
        return Err(crate::ParserError::internal(
            "Veryl elaboration",
            detail,
            None,
        ));
    };
    let plan = plan.try_schedule_observed().map_err(|reason| {
        crate::ParserError::illegal_context("signal dependencies", reason, None)
    })?;
    Ok((plan, std::mem::take(&mut diagnostics.warnings)))
}

fn lower_design(
    ir: &ir::Ir,
    top: &StrId,
    config: &BuildConfig,
    four_state: bool,
    mode: Mode,
    diagnostics: &mut Binding,
) -> Option<Plan> {
    let mut roots = ir
        .components
        .iter()
        .filter_map(|component| match component {
            Component::Module(module) if module.name == *top => Some(module),
            _ => None,
        });
    let module = roots.next()?;
    diagnostics.enter(module.name, "ambiguous top module");
    if roots.next().is_some() {
        return None;
    }
    let (mut plan, _) = lower_module(module, config, four_state, mode, diagnostics, None)?;
    if !plan.instances.is_empty() {
        diagnostics.enter(module.name, "clock and reset connections");
        plan.bind_events(false)?;
        if mode == Mode::Rtl {
            use celox_frontend_core::direct::{Action, Request};
            for action in plan.processes.iter_mut().flat_map(|p| &mut p.actions) {
                if let Action::Testbench(Request::Reset { signal, low, .. }) = action {
                    *low = matches!(
                        plan.variables[*signal].type_kind,
                        PortTypeKind::ResetAsyncLow | PortTypeKind::ResetSyncLow
                    );
                }
            }
        }
    }
    Some(plan)
}

fn lower_module(
    module: &Module,
    config: &BuildConfig,
    four_state: bool,
    mode: Mode,
    diagnostics: &mut Binding,
    external: Option<&mut ExternalLowerer<'_>>,
) -> Option<(Plan, HashMap<VarId, usize>)> {
    diagnostics.enter(module.name, "variable types and initial values");
    if module.variables.values().any(|v| {
        // Interface capture expansion also records the modport names as
        // inputs. Preserve their declaration IDs for reflection. The
        // analyzer connects the actual bit-valued members individually.
        let view = v.kind == VarKind::Input && matches!(v.r#type.kind, ir::TypeKind::Modport(..));
        // Function inouts are ordinary copy-in/copy-out locals.
        (v.kind == VarKind::Inout && v.affiliation != Affiliation::Function)
            || (!view
                && !v.r#type.kind.is_bit_sized()
                && !v.r#type.kind.is_float()
                && !v.r#type.is_string()
                && !matches!(v.r#type.kind, ir::TypeKind::Type))
    }) {
        return None;
    }
    crate::value_type_check::check_module(module).ok()?;

    // Keep the same dense source identities as the symbolic frontend.
    let mut variables = module.variables.iter().collect::<Vec<_>>();
    variables.sort_unstable_by_key(|&(id, _)| *id);
    let mut plan = Plan {
        name: module.name.to_string(),
        variables: Vec::with_capacity(variables.len()),
        ..Default::default()
    };
    let mut ids = HashMap::default();
    for (&id, variable) in variables {
        let index = plan.variables.len();
        let source_id = SourceVarId(u32::try_from(index).ok()?);
        let info = project_variable(module, id, variable, source_id, config).ok()?;
        if info.width == 0 {
            return None;
        }
        ids.insert(id, index);
        plan.variables.push(info);
    }
    for init in crate::module::ModuleParser::initial_constants(module).ok()? {
        plan.initial.push(InitialStateValue {
            address: *ids.get(&init.address)?,
            data: init.data,
        });
    }

    let mut calls = Calls {
        locals: Some(Vec::new()),
        ..Default::default()
    };
    let adapter = Adapter {
        module,
        config,
        four_state,
        ids: &ids,
        variables: &plan.variables,
        instances: &[],
    };
    let mut has_initial = false;
    for (index, declaration) in module.declarations.iter().enumerate() {
        diagnostics.declaration = Some(index);
        diagnostics.stage = match declaration {
            Declaration::Comb(_) => "combinational declaration",
            Declaration::Ff(_) => "clocked declaration",
            Declaration::External(_) => "external component",
            _ => "declaration",
        };
        match declaration {
            Declaration::Comb(comb) => {
                let mut completed_case = false;
                let observe = !four_state && system::observes_output_calls(comb);
                let start = calls.sites.len();
                calls.allow_events = true;
                let mut body = adapter.statements_in(
                    &comb.statements,
                    None,
                    &mut calls,
                    false,
                    Some(&mut completed_case),
                )?;
                if observe {
                    // The argument's writeback and subsequent reads belong
                    // to one activation. Do not reprint on an idle settle.
                    let inputs = latch::sensitivity(&adapter, comb, &body, true)?;
                    plan.comb.push(Stmt::OnChange(inputs, body, None));
                    continue;
                }
                if calls.sites.len() != start {
                    let terms = latch::sensitivity(&adapter, comb, &body, true)?;
                    let locals = calls.locals.as_mut()?;
                    let base = adapter.variables.len() + locals.len();
                    latch::allocate(&adapter, &terms, locals);
                    plan.comb.push(Stmt::OnChange(terms, body, Some(base)));
                    continue;
                }
                access::fold_local_offsets(&mut body, adapter.variables);
                let procedural = latch::procedural(comb);
                if procedural {
                    // A procedure can write selected fields of a packed
                    // aggregate. The scheduler checks coverage of every
                    // written bit and leaves untouched fields at their defaults.
                    for stmt in &body {
                        stmt.visit(&mut |_| {}, &mut |id| plan.procedural_outputs.push(id));
                    }
                }
                let state = if procedural && config.allow_inferred_latches {
                    latch::lower(&adapter, comb, &body, calls.locals.as_mut()?)?
                } else {
                    None
                };
                if completed_case || state.is_some() {
                    let diagnostic = crate::FrontendDiagnostic::inferred_latch(
                        &crate::module::comb_token(module, comb),
                        state.is_none(),
                    );
                    if !diagnostics
                        .warnings
                        .iter()
                        .any(|d| d.same_site(&diagnostic))
                    {
                        diagnostics.warnings.push(diagnostic);
                    }
                }
                if let Some(state) = state {
                    plan.comb.push(Stmt::OnChange(state.0, body, Some(state.1)));
                    continue;
                }
                // An interface bridge can copy members in both directions.
                // Disjoint, independent copies have separate dependencies.
                if body.len() > 1 && independent_copies(&body) {
                    plan.comb.extend(body);
                    continue;
                }
                match body.len() {
                    0 => (),
                    1 => plan.comb.push(body.pop()?),
                    _ => plan.comb.push(Stmt::Block(body)),
                }
            }
            Declaration::Ff(ff) => {
                let clock = adapter.event(ff.clock.id)?;
                let reset = match &ff.reset {
                    Some(signal) => {
                        let reset = adapter.event(signal.id)?;
                        // Several clock domains may share one asynchronous reset.
                        // Keep the final clock for the reset's host metadata.
                        plan.reset_clock_map.insert(reset, clock);
                        Some(reset)
                    }
                    None => None,
                };
                calls.allow_events = true;
                let body = adapter.statements_in(&ff.statements, reset, &mut calls, false, None)?;
                if let Some(reset) = reset
                    && matches!(
                        plan.variables[reset].kind,
                        DomainKind::ResetAsyncHigh | DomainKind::ResetAsyncLow
                    )
                {
                    plan.ff.push((reset, body.clone()));
                }
                plan.ff.push((clock, body));
            }
            Declaration::Initial(_) => has_initial = true,
            Declaration::Final(_) if mode == Mode::Timed => has_initial = true,
            Declaration::Null | Declaration::Inst(_) => (),
            _ => return None,
        }
    }
    plan.procedural_outputs.sort_unstable();
    plan.procedural_outputs.dedup();
    plan.variables.extend(calls.locals?);
    plan.sites = calls.sites;
    // A testbench can read variables inside a DUT. Resolve its expressions
    // after linking the child tables, keeping parent processes first.
    let host = has_initial && mode == Mode::Rtl;
    let reserved = if host {
        plan.testbench_locals
            .extend(ids.iter().filter_map(|(id, &slot)| {
                (module.variables.get(id)?.affiliation == Affiliation::Function).then_some(slot)
            }));
        plan.testbench_locals.sort_unstable();
        process::reserve_loop_slots(module, &mut plan.variables)?
    } else {
        0..0
    };
    let instance = diagnostics.instances.as_mut().map(|instances| {
        let id = instances.len();
        instances.push(InstanceBindings {
            path: crate::InstancePath(Vec::new()),
            indexed: false,
            declarations: ids
                .iter()
                .map(|(&id, &slot)| (id, plan.variables[slot].id))
                .collect(),
            children: Vec::new(),
            blocks: Vec::new(),
        });
        id
    });
    let children = instance::append_children(
        &mut plan,
        module,
        &ids,
        config,
        four_state,
        mode,
        diagnostics,
        external,
    )?;
    if let Some(id) = instance {
        diagnostics.instances.as_mut().unwrap()[id].children = children;
    }
    if has_initial {
        diagnostics.enter(module.name, "initial or final block");
        let adapter = Adapter {
            variables: &plan.variables,
            instances: &plan.instances,
            module,
            config,
            four_state,
            ids: &ids,
        };
        let mut child_processes = std::mem::take(&mut plan.processes);
        let slots = process::lower(
            &adapter,
            mode,
            reserved,
            &mut plan.initial,
            &mut plan.processes,
            &mut plan.sites,
            process::Bounds {
                comb: &plan.comb,
                ff: &plan.ff,
                diagnostics: &mut diagnostics.warnings,
                blocks: instance.map(|id| &mut diagnostics.instances.as_mut().unwrap()[id].blocks),
            },
        )?;
        plan.variables.extend(slots);
        plan.processes.append(&mut child_processes);
    }
    Some((plan, ids))
}

struct Adapter<'a> {
    module: &'a Module,
    config: &'a BuildConfig,
    four_state: bool,
    ids: &'a HashMap<VarId, usize>,
    variables: &'a [VariableInfo],
    instances: &'a [celox_frontend_core::direct::Instance],
}

fn independent_copies(body: &[Stmt]) -> bool {
    let mut written = crate::HashSet::default();
    let mut read = crate::HashSet::default();
    for stmt in body {
        let Stmt::Assign(
            dst,
            Expr {
                op: Op::Read(src), ..
            },
        ) = stmt
        else {
            return false;
        };
        if !written.insert(*dst) {
            return false;
        }
        read.insert(*src);
    }
    written.is_disjoint(&read)
}

fn binary(op: BinaryOp, a: Expr, b: Expr, width: usize) -> Expr {
    Expr {
        width,
        signed: false,
        op: Op::Binary(op, Box::new(a), Box::new(b)),
    }
}

fn unary(op: UnaryOp, value: Expr, signed: bool) -> Expr {
    Expr {
        width: op.result_width(value.width),
        signed,
        op: Op::Unary(op, Box::new(value)),
    }
}

fn known_condition(expr: &Expr) -> Option<bool> {
    match &expr.op {
        Op::Const(value, mask) if mask.bits() == 0 => Some(value.bits() != 0),
        _ => None,
    }
}

fn width(expr: &Expression) -> Option<usize> {
    get_expr_width(expr).or_else(|| expr.comptime().r#type.total_width())
}

impl Adapter<'_> {
    fn event(&self, id: VarId) -> Option<usize> {
        let index = *self.ids.get(&id)?;
        let signal = &self.variables[index];
        (signal.width == 1).then_some(index)
    }

    fn statements_in(
        &self,
        body: &[Statement],
        reset: Option<usize>,
        active_calls: &mut Calls,
        in_loop: bool,
        mut completed_case: Option<&mut bool>,
    ) -> Option<Vec<Stmt>> {
        let mut result = Vec::with_capacity(body.len());
        for statement in body {
            let lowered = match statement {
                Statement::Assign(assign) => {
                    if let Expression::Term(factor) = &assign.expr
                        && let Factor::FunctionCall(call) = factor.as_ref()
                        && (!call.comptime.is_const || !call.outputs.is_empty())
                        && assign.hier_dst.is_none()
                    {
                        self.call(call, Some(&assign.dst), active_calls)?
                    } else {
                        let mut effects = Effects {
                            active: active_calls,
                            before: Vec::new(),
                        };
                        let stmt = self.assignment_with(assign, Some(&mut effects))?;
                        let store = self.store(&assign.dst, stmt)?;
                        if effects.before.is_empty() {
                            store
                        } else {
                            effects.before.push(store);
                            Stmt::Call(effects.before)
                        }
                    }
                }
                Statement::FunctionCall(call) => self.call(call, None, active_calls)?,
                Statement::SystemFunctionCall(call)
                    if matches!(
                        call.kind,
                        ir::SystemFunctionKind::Unsigned(_)
                            | ir::SystemFunctionKind::Signed(_)
                            | ir::SystemFunctionKind::Onehot(_)
                            | ir::SystemFunctionKind::IsUnknown(_)
                            | ir::SystemFunctionKind::Clog2(_)
                    ) =>
                {
                    // A discarded return value still evaluates its actuals,
                    // including their output arguments, at this point.
                    let mut effects = Effects {
                        active: active_calls,
                        before: Vec::new(),
                    };
                    self.system_function(call, Some(&mut effects))?;
                    Stmt::Block(effects.before)
                }
                Statement::SystemFunctionCall(call) => self.clocked_task(call, active_calls)?,
                Statement::For(stmt) => self.counted_loop(stmt, active_calls)?,
                Statement::Break if in_loop => Stmt::Break,
                Statement::Case(case) => {
                    let target = self.selector(&case.case_target, &mut result, active_calls)?;
                    if case.arms.is_empty() {
                        self.expression(&target, None)?;
                    }
                    let mut arms = case.arms.iter().rev();
                    let default = if !self.four_state
                        && let Some(completed) = completed_case.as_deref_mut()
                        && latch::exhaustive(case)
                    {
                        *completed = true;
                        &arms.next()?.body
                    } else {
                        &case.default
                    };
                    let mut otherwise = self.statements_in(
                        default,
                        reset,
                        active_calls,
                        in_loop,
                        completed_case.as_deref_mut(),
                    )?;
                    for arm in arms {
                        let test = crate::case::case_arm_condition_expr(&target, &arm.patterns);
                        // Pattern calls are evaluated only on entry into this
                        // arm. Short-circuit expressions guard later patterns.
                        let mut arm_body = Vec::new();
                        let condition = self.condition(&test, &mut arm_body, active_calls)?;
                        arm_body.push(Stmt::If(
                            condition,
                            self.statements_in(
                                &arm.body,
                                reset,
                                active_calls,
                                in_loop,
                                completed_case.as_deref_mut(),
                            )?,
                            otherwise,
                        ));
                        otherwise = arm_body;
                    }
                    result.extend(otherwise);
                    continue;
                }
                Statement::If(branch) => {
                    let cond = self.condition(&branch.cond, &mut result, active_calls)?;
                    // Unrolling can make a guarded neighbor access out of
                    // bounds on the last iteration. Only bind the live arm.
                    if let Some(take) = known_condition(&cond) {
                        let body = if take {
                            &branch.true_side
                        } else {
                            &branch.false_side
                        };
                        result.extend(self.statements_in(
                            body,
                            reset,
                            active_calls,
                            in_loop,
                            completed_case.as_deref_mut(),
                        )?);
                        continue;
                    }
                    Stmt::If(
                        cond,
                        self.statements_in(
                            &branch.true_side,
                            reset,
                            active_calls,
                            in_loop,
                            completed_case.as_deref_mut(),
                        )?,
                        self.statements_in(
                            &branch.false_side,
                            reset,
                            active_calls,
                            in_loop,
                            completed_case.as_deref_mut(),
                        )?,
                    )
                }
                Statement::IfReset(branch) => {
                    let signal = reset?;
                    let mut active = self.read(signal);
                    if matches!(
                        self.variables[signal].type_kind,
                        PortTypeKind::ResetAsyncLow | PortTypeKind::ResetSyncLow
                    ) {
                        active = unary(UnaryOp::LogicNot, active, false);
                    }
                    Stmt::If(
                        active,
                        self.statements_in(
                            &branch.true_side,
                            reset,
                            active_calls,
                            in_loop,
                            completed_case.as_deref_mut(),
                        )?,
                        self.statements_in(
                            &branch.false_side,
                            reset,
                            active_calls,
                            in_loop,
                            completed_case.as_deref_mut(),
                        )?,
                    )
                }
                Statement::Null => continue,
                _ => return None,
            };
            result.push(lowered);
        }
        Some(result)
    }

    fn read(&self, index: usize) -> Expr {
        let variable = &self.variables[index];
        Expr {
            width: variable.width,
            signed: variable.signed,
            op: Op::Read(index),
        }
    }

    fn condition(
        &self,
        expr: &Expression,
        before: &mut Vec<Stmt>,
        active: &mut Calls,
    ) -> Option<Expr> {
        let mut effects = Effects {
            active,
            before: Vec::new(),
        };
        let value = self.value(expr, None, Some(&mut effects))?;
        before.extend(effects.before);
        Some(value)
    }

    fn expression(&self, expr: &Expression, context: Option<ValueContext>) -> Option<Expr> {
        self.value(expr, context, None)
    }

    fn value(
        &self,
        expr: &Expression,
        context: Option<ValueContext>,
        mut effects: Option<&mut Effects<'_>>,
    ) -> Option<Expr> {
        use ir::Op as V;
        if expr.comptime().r#type.is_string() {
            return self.string_value(expr, effects);
        }
        let signed = expression_signed(expr);
        let context_width = context.map(|c| c.width);
        let ct = expr.comptime();
        let folded = match expr {
            Expression::Term(factor) => match factor.as_ref() {
                Factor::Value(_) => true,
                Factor::FunctionCall(call) if call.outputs.is_empty() => ct.is_const,
                // Selected constants must be addressed through initialized storage.
                Factor::Variable(id, index, select, _) if ct.is_const => {
                    index.indices.is_empty()
                        && select.is_empty()
                        && self.module.variables.get(id)?.r#type.array.is_empty()
                }
                _ => false,
            },
            _ => {
                ct.is_const
                    && !crate::float::needs_numeric_lowering(expr)
                    && crate::float::type_of(expr).kind == ct.r#type.kind
            }
        };
        let result = if folded
            && let Some((value, mask, width, signed)) =
                celox_value_from_comptime_in_context(ct, context_width)
        {
            Expr {
                width,
                signed,
                op: if self.four_state {
                    Op::Const(value, mask)
                } else {
                    // Unknown bits must become zero before the value is
                    // used in an expression, including a dynamic index.
                    Op::Const(&value ^ (&value & mask), Default::default())
                },
            }
        } else {
            match expr {
                Expression::Term(factor) => match factor.as_ref() {
                    Factor::Variable(id, index, select, _) => {
                        self.selected_value(*id, index, select, signed, effects)?
                    }
                    Factor::HierVariable(reference) => self.hierarchical_read(reference)?,
                    Factor::FunctionCall(call) => {
                        let effects = effects?;
                        let id = self.call_result(call, &mut effects.before, effects.active)?;
                        self.read(*self.ids.get(&id)?)
                    }
                    Factor::SystemFunctionCall(call) => self.system_function(call, effects)?,
                    Factor::ResetValue(kind, polarity, _) => {
                        let bit =
                            crate::config::reset_value(*kind, *polarity, self.config.reset_type);
                        Expr {
                            width: 1,
                            signed: false,
                            op: Op::Const(u8::from(bit).into(), Default::default()),
                        }
                    }
                    _ => return None,
                },
                Expression::Binary(left, op, right, _)
                    if left.comptime().r#type.is_string()
                        && right.comptime().r#type.is_string() =>
                {
                    if !matches!(
                        op,
                        V::Eq | V::Ne | V::Less | V::LessEq | V::Greater | V::GreaterEq
                    ) {
                        return None;
                    }
                    let left = self.string_value(left, effects.as_deref_mut())?;
                    let from = effects.as_ref().map_or(0, |e| e.before.len());
                    let right = self.string_value(right, effects.as_deref_mut())?;
                    if let Some(effects) = effects {
                        effects.preserve(from, &left)?;
                    }
                    Expr {
                        width: 1,
                        signed: false,
                        op: Op::StringCompare(
                            resolve_binary_op(*op, false, false),
                            Box::new(left),
                            Box::new(right),
                        ),
                    }
                }
                Expression::Binary(left, V::As, _, _)
                    if let Some(op) = crate::float::conversion(
                        crate::float::type_of(left),
                        crate::float::type_of(expr),
                    ) =>
                {
                    unary(op, self.value(left, None, effects)?, signed)
                }
                Expression::Binary(left, V::As, right, _) => {
                    let cast = cast_semantics(left, right)?;
                    let operand = ValueContext {
                        width: cast.width,
                        signed: cast.source_signed,
                    };
                    let value = self.value(left, Some(operand), effects)?;
                    if cast.result_is_2state && !cast.source_is_2state {
                        unary(UnaryOp::ToTwoState, value, cast.result_signed)
                    } else if value.signed != cast.result_signed {
                        // The operand is resized with its source signedness. Keep
                        // the cast sign for consumers such as a power exponent.
                        unary(UnaryOp::Ident, value, cast.result_signed)
                    } else {
                        value
                    }
                }
                Expression::Binary(left, op, right, _)
                    if crate::float::needs_numeric_lowering(expr) =>
                {
                    self.numeric_binary(left, *op, right, effects)?
                }
                Expression::Binary(left, op, right, _) => 'binary: {
                    let semantics = binary_semantics(
                        *op,
                        width(left)?,
                        width(right)?,
                        expression_signed(left),
                        expression_signed(right),
                        context,
                    );
                    let (base_op, invert) = match op {
                        V::BitXnor => (V::BitXor, true),
                        V::BitNor => (V::BitOr, true),
                        V::BitNand => (V::BitAnd, true),
                        _ => (*op, false),
                    };
                    let mut left =
                        self.value(left, semantics.lhs_context, effects.as_deref_mut())?;
                    if matches!(base_op, V::LogicAnd | V::LogicOr)
                        && let Some(truth) = known_condition(&left)
                        && truth == (base_op == V::LogicOr)
                    {
                        break 'binary Expr {
                            width: 1,
                            signed: false,
                            op: Op::Const(u8::from(truth).into(), Default::default()),
                        };
                    }
                    let from = effects.as_ref().map_or(0, |e| e.before.len());
                    let right = self.value(right, semantics.rhs_context, effects.as_deref_mut())?;
                    let operation = if matches!(base_op, V::Pow) {
                        if let Some(effects) = effects {
                            self.sample_if_written(effects, from, &mut left)?;
                        }
                        Op::Power(Box::new(left), Box::new(right))
                    } else {
                        let op =
                            resolve_binary_op(base_op, semantics.lhs_signed, semantics.rhs_signed);
                        if let Some(effects) = effects {
                            let size = effects.before.len();
                            self.sample_if_written(effects, from, &mut left)?;
                            if matches!(op, BinaryOp::LogicAnd | BinaryOp::LogicOr) {
                                let rhs = from + (effects.before.len() - size);
                                effects.guard(rhs, &left, op == BinaryOp::LogicOr)?;
                            }
                        }
                        Op::Binary(op, Box::new(left), Box::new(right))
                    };
                    let value = Expr {
                        width: semantics.result_width,
                        signed: semantics.result_signed,
                        op: operation,
                    };
                    if invert {
                        unary(UnaryOp::BitNot, value, signed)
                    } else {
                        value
                    }
                }
                Expression::Unary(op, inner, _)
                    if let Some(precision) =
                        crate::float::precision(crate::float::type_of(inner)) =>
                {
                    let value = self.value(inner, None, effects)?;
                    match op {
                        V::Add => value,
                        V::Sub => unary(
                            UnaryOp::Float {
                                op: celox_design::FloatUnaryOp::Neg,
                                precision,
                            },
                            value,
                            false,
                        ),
                        _ => return None,
                    }
                }
                Expression::Unary(op, inner, _) => {
                    let invert = matches!(op, V::BitNand | V::BitNor | V::BitXnor);
                    let (op, operand) = match op {
                        V::LogicNot => (UnaryOp::LogicNot, None),
                        V::BitAnd | V::BitNand => (UnaryOp::And, None),
                        V::BitOr | V::BitNor => (UnaryOp::Or, None),
                        V::BitXor | V::BitXnor => (UnaryOp::Xor, None),
                        V::BitNot => (UnaryOp::BitNot, context),
                        V::Sub => (UnaryOp::Minus, context),
                        V::Add => (UnaryOp::Ident, context),
                        _ => return None,
                    };
                    let value = unary(op, self.value(inner, operand, effects)?, signed);
                    if invert {
                        unary(UnaryOp::BitNot, value, false)
                    } else {
                        value
                    }
                }
                Expression::Ternary(cond, yes, no, _) => 'ternary: {
                    let branches = ValueContext {
                        width: width(yes)?.max(width(no)?).max(context_width.unwrap_or(0)),
                        signed: context.map_or(signed, |c| c.signed),
                    };
                    let cond = self.value(cond, None, effects.as_deref_mut())?;
                    let target = crate::float::type_of(expr);
                    // Both arms contribute to the type, but only one needs a value.
                    if let Some(take) = known_condition(&cond) {
                        let arm = if take { yes } else { no };
                        break 'ternary Expr {
                            signed: branches.signed,
                            ..self.coerce(arm, target, branches, effects)?
                        };
                    }
                    let from = effects.as_ref().map_or(0, |e| e.before.len());
                    let yes = self.coerce(yes, target, branches, effects.as_deref_mut())?;
                    if let Some(effects) = effects.as_deref_mut() {
                        effects.guard(from, &cond, false)?;
                    }
                    let from = effects.as_ref().map_or(0, |e| e.before.len());
                    let no = self.coerce(no, target, branches, effects.as_deref_mut())?;
                    if let Some(effects) = effects {
                        if self.four_state {
                            effects.preserve(from, &yes)?;
                        }
                        effects.guard(from, &cond, true)?;
                    }
                    Expr {
                        width: branches.width,
                        signed: branches.signed,
                        op: Op::Mux(Box::new(cond), Box::new(yes), Box::new(no)),
                    }
                }
                Expression::Concatenation(parts, _) => self.concat(parts, effects)?,
                Expression::StructConstructor(ty, members, _) => self.structure(ty, members)?,
                Expression::ArrayLiteral(items, _) => self.array(items, context_width, effects)?,
            }
        };
        if result.width == 0 || context_width == Some(0) {
            return None;
        }
        if let Some(context) = context
            && context.width != result.width
        {
            return Some(Expr {
                width: context.width,
                signed: context.signed,
                op: Op::Unary(UnaryOp::Ident, Box::new(result)),
            });
        }
        Some(result)
    }
}
