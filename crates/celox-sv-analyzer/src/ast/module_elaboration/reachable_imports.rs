//! The subroutines of the packages a scope uses that the scope can call.
//!
//! A scope carries a copy of each package subroutine it calls, directly or
//! through other package subroutines. A virtual method is called through its
//! dispatcher, whose arms call every override, so the overrides are reached
//! as calls too; so are the randomization hooks a `randomize` calls.

use super::*;

/// The names of the subroutines `expr` calls.
pub(super) fn expr_calls<'a>(expr: &'a Expr, calls: &mut Vec<&'a str>) {
    match expr {
        Expr::Ident(_) | Expr::Literal(_) => {}
        Expr::Select { expr, msb, lsb, .. } => {
            expr_calls(expr, calls);
            const_calls(msb, calls);
            const_calls(lsb, calls);
        }
        Expr::Concat(parts) => parts.iter().for_each(|part| expr_calls(part, calls)),
        Expr::RepeatConcat { count, parts } => {
            const_calls(count, calls);
            parts.iter().for_each(|part| expr_calls(part, calls));
        }
        Expr::Resize { expr, .. } | Expr::Unary { expr, .. } => expr_calls(expr, calls),
        Expr::Binary { left, right, .. } => {
            expr_calls(left, calls);
            expr_calls(right, calls);
        }
        Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            expr_calls(condition, calls);
            expr_calls(then_expr, calls);
            expr_calls(else_expr, calls);
        }
        Expr::Call { callee, args, .. } => {
            calls.extend(callee.subroutine());
            args.iter().flatten().for_each(|arg| expr_calls(arg, calls));
        }
        Expr::Inside { expr, items } => {
            expr_calls(expr, calls);
            for item in items {
                match item {
                    InsideItem::Value(value) => expr_calls(value, calls),
                    InsideItem::Range { low, high } => {
                        expr_calls(low, calls);
                        expr_calls(high, calls);
                    }
                }
            }
        }
    }
}

/// The names of the subroutines a constant expression, such as a run-time
/// select position, calls.
pub(super) fn const_calls<'a>(expr: &'a ConstExpr, calls: &mut Vec<&'a str>) {
    match expr {
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => {}
        ConstExpr::Select { expr, bit } => {
            const_calls(expr, calls);
            const_calls(bit, calls);
        }
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            const_calls(expr, calls);
            const_calls(msb, calls);
            const_calls(lsb, calls);
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => const_calls(expr, calls),
        ConstExpr::Function { callee, args, .. } => {
            calls.extend(callee.subroutine());
            args.iter().for_each(|arg| const_calls(arg, calls));
        }
        ConstExpr::Binary { left, right, .. } => {
            const_calls(left, calls);
            const_calls(right, calls);
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            const_calls(condition, calls);
            const_calls(then_expr, calls);
            const_calls(else_expr, calls);
        }
    }
}

/// The names of the subroutines the positions, handles and guards of an
/// assignment target call.
pub(super) fn lvalue_calls<'a>(lvalue: &'a LValue, calls: &mut Vec<&'a str>) {
    match lvalue {
        LValue::Ident(_) => {}
        LValue::Select {
            msb,
            lsb,
            array_slice_width,
            ..
        } => {
            const_calls(msb, calls);
            const_calls(lsb, calls);
            array_slice_width
                .iter()
                .for_each(|width| const_calls(width, calls));
        }
        LValue::Object {
            place,
            select,
            guards,
            ..
        } => {
            for expr in place.exprs() {
                expr_calls(expr, calls);
            }
            lvalue_calls(select, calls);
            guards.iter().for_each(|guard| expr_calls(guard, calls));
        }
    }
}

/// The names of the subroutines `stmts` call, those that only describe the
/// reads of an `@*` included.
pub(in crate::ast) fn stmt_calls<'a>(stmts: &'a [Stmt], calls: &mut Vec<&'a str>) {
    let mut exprs = Vec::new();
    let mut lvalues = Vec::new();
    for stmt in stmts {
        stmt.visit(
            &mut |expr| exprs.push(expr),
            &mut |lvalue| lvalues.push(lvalue),
            &mut |name| calls.push(name),
        );
    }
    exprs.into_iter().for_each(|expr| expr_calls(expr, calls));
    lvalues
        .into_iter()
        .for_each(|lvalue| lvalue_calls(lvalue, calls));
}

/// The names of the subroutines a subroutine calls, in its body, in the
/// statements that describe its reads and in the defaults of its formals.
pub(in crate::ast) fn subroutine_calls<'a>(subroutine: &'a Subroutine, calls: &mut Vec<&'a str>) {
    stmt_calls(&subroutine.body, calls);
    stmt_calls(&subroutine.sensitivity_body, calls);
    for param in &subroutine.params {
        param
            .default
            .iter()
            .for_each(|default| expr_calls(default, calls));
    }
}

impl ScopeElaboration<'_> {
    /// The names of the subroutines the scope's own processes, subroutines,
    /// instances and declarations call.
    fn own_calls(&self) -> Vec<&str> {
        self.own_calls_except(|_| false)
    }

    /// [`Self::own_calls`], but those of the own subroutines `skip` is true
    /// of left out.
    pub(super) fn own_calls_except(&self, skip: impl Fn(&Subroutine) -> bool) -> Vec<&str> {
        let mut calls = Vec::new();
        for process in &self.comb_processes {
            process
                .condition
                .iter()
                .for_each(|condition| const_calls(condition, &mut calls));
            stmt_calls(&process.body, &mut calls);
            stmt_calls(&process.sensitivity_body, &mut calls);
            for assignment in &process.assignments {
                lvalue_calls(&assignment.lhs, &mut calls);
                expr_calls(&assignment.rhs, &mut calls);
            }
        }
        for process in &self.ff_processes {
            stmt_calls(&process.body, &mut calls);
        }
        for process in &self.initial_processes {
            process
                .condition
                .iter()
                .for_each(|condition| const_calls(condition, &mut calls));
            stmt_calls(&process.body, &mut calls);
            stmt_calls(&process.validation_body, &mut calls);
        }
        for subroutine in self
            .subroutines
            .iter()
            .filter(|subroutine| !skip(subroutine))
        {
            subroutine_calls(subroutine, &mut calls);
        }
        calls.extend(
            self.generated_parameters
                .subroutine_targets()
                .map(String::as_str),
        );
        for instance in &self.instances {
            instance
                .condition()
                .iter()
                .for_each(|condition| const_calls(condition, &mut calls));
            for parameter in instance.parameter_overrides() {
                parameter
                    .value()
                    .iter()
                    .for_each(|value| const_calls(value, &mut calls));
                if let Some(pattern) = parameter.bound_pattern() {
                    pattern.expressions(&mut |expr| expr_calls(expr, &mut calls));
                }
            }
            for connection in instance.port_connections() {
                connection
                    .actual_expr()
                    .iter()
                    .for_each(|expr| expr_calls(expr, &mut calls));
                if let Some(pattern) = connection.bound_pattern() {
                    pattern.expressions(&mut |expr| expr_calls(expr, &mut calls));
                }
            }
        }
        for port in &self.ports {
            port.default
                .iter()
                .for_each(|default| const_calls(default, &mut calls));
        }
        for parameter in &self.parameters {
            parameter
                .value()
                .iter()
                .for_each(|value| const_calls(value, &mut calls));
        }
        calls
    }

    /// The subroutines of covergroup types among the scope's own that its
    /// other code can call: those its processes, declarations and other
    /// subroutines call, and those they call in turn.
    pub(super) fn reached_covergroup_subroutines(&self) -> HashSet<String> {
        let own: HashMap<&str, &Subroutine> = self
            .subroutines
            .iter()
            .filter(|subroutine| covergroups::is_class(&subroutine.name))
            .map(|subroutine| (subroutine.name.as_str(), subroutine))
            .collect();
        let mut reached = HashSet::default();
        let mut pending =
            self.own_calls_except(|subroutine| covergroups::is_class(&subroutine.name));
        while let Some(name) = pending.pop() {
            if let Some(subroutine) = own.get(name)
                && reached.insert(name.to_owned())
            {
                subroutine_calls(subroutine, &mut pending);
            }
        }
        reached
    }

    /// Rejects a procedural assignment to a net of the scope in one of its
    /// subroutines, whether anything calls it or not: the left-hand side of
    /// a procedural assignment shall be a variable (IEEE 1800-2023 10.4).
    /// The lowering of the processes checks those they reach too, with the
    /// writes of the subroutines they call.
    pub(super) fn reject_procedural_net_assignments(&self) -> Result<(), AnalyzerError> {
        if self.subroutines.is_empty() {
            return Ok(());
        }
        let nets: HashSet<&str> = self
            .signals
            .iter()
            .filter(|signal| signal.is_net && signal.hierarchical.is_none())
            .map(|signal| signal.name.as_str())
            .chain(
                self.ports
                    .iter()
                    .filter(|port| port.is_net)
                    .map(|port| port.name.as_str()),
            )
            .collect();
        if nets.is_empty() {
            return Ok(());
        }
        let mut found = None;
        for subroutine in &self.subroutines {
            for stmt in &subroutine.body {
                stmt.walk(&mut |stmt| {
                    let targets: &[LValue] = match stmt {
                        Stmt::Assign { lhs, .. } => std::slice::from_ref(lhs),
                        Stmt::AssignConcat { parts, .. } => parts,
                        _ => &[],
                    };
                    for target in targets {
                        if let LValue::Ident(name) | LValue::Select { name, .. } = target
                            && nets.contains(name.as_str())
                            && found.is_none()
                        {
                            found = Some(name.clone());
                        }
                    }
                });
            }
        }
        match found {
            Some(name) => Err(AnalyzerError::ProceduralNetAssignment { name }),
            None => Ok(()),
        }
    }

    /// Rejects a declaration of a package or the compilation unit whose
    /// initializer constructs an instance of a covergroup with a clocking
    /// event, itself or through the subroutines it calls, such as the `new`
    /// of a class that embeds one (IEEE 1800-2023 19.3, 19.4): the process
    /// that samples such an instance would run in the state of the package,
    /// whose processes are its declaration initializers alone. The same
    /// constructions in a module, a program or a procedure are supported.
    pub(super) fn reject_package_samplers(&self) -> Result<(), AnalyzerError> {
        if !self.is_package
            || !self
                .subroutines
                .iter()
                .chain(self.imported.subroutines.iter().map(AsRef::as_ref))
                .any(|subroutine| covergroups::is_spawner(&subroutine.name))
        {
            return Ok(());
        }
        let subroutines: HashMap<&str, &Subroutine> = self
            .imported
            .subroutines
            .iter()
            .map(AsRef::as_ref)
            .chain(&self.subroutines)
            .map(|subroutine| (subroutine.name.as_str(), subroutine))
            .collect();
        let mut pending = Vec::new();
        for process in &self.initial_processes {
            process
                .condition
                .iter()
                .for_each(|condition| const_calls(condition, &mut pending));
            stmt_calls(&process.body, &mut pending);
        }
        let mut reached = HashSet::default();
        while let Some(name) = pending.pop() {
            if covergroups::is_spawner(name) {
                return Err(unsupported(
                    "covergroup sampling event of an instance that a declaration of a package or the compilation unit constructs (IEEE 1800-2023 19.3)",
                ));
            }
            if let Some(subroutine) = subroutines.get(name)
                && reached.insert(name)
            {
                subroutine_calls(subroutine, &mut pending);
            }
        }
        Ok(())
    }

    /// The names of the subroutines of `imported` that the scope can call:
    /// those its own code calls, and those they call in turn. The functions
    /// the types of its header may call are apart
    /// (`declaration_subroutines`): they call each other only.
    ///
    /// A name the imports do not have is looked up in `design`, the
    /// subroutines of every package, unless the scope has it (`known`).
    ///
    /// A subroutine of a covergroup type of an interface that neither has
    /// is one a task or function of the interface calls through a virtual
    /// interface, whose copy runs for whatever instance the handle denotes
    /// (see `virtual_interface_calls`): the subroutines of the type are
    /// those of each instance, which the copy does not name, and the call
    /// is rejected.
    pub(super) fn reachable_imports<'a>(
        &self,
        imported: &HashMap<&'a str, &'a Subroutine>,
        design: Option<&'a packages::DesignSubroutines>,
        known: &HashSet<&str>,
    ) -> Converted<HashSet<&'a str>> {
        let mut reached = HashSet::default();
        let mut pending: Vec<&'a Subroutine> = Vec::new();
        let mut dangling = false;
        let mut visit = |name: &str, reached: &mut HashSet<&'a str>, pending: &mut Vec<_>| {
            let found = imported
                .get_key_value(name)
                .map(|(&name, &subroutine)| (name, subroutine))
                .or_else(|| {
                    design
                        .filter(|_| !known.contains(name))
                        .and_then(|design| design.subroutines.get_key_value(name))
                        .map(|(name, subroutine)| (name.as_str(), subroutine.as_ref()))
                });
            match found {
                Some((name, subroutine)) => {
                    if reached.insert(name) {
                        pending.push(subroutine);
                    }
                }
                None => {
                    dangling |= !known.contains(name) && covergroups::is_instance_subroutine(name);
                }
            }
        };
        for name in self.own_calls() {
            visit(name, &mut reached, &mut pending);
        }
        let mut calls = Vec::new();
        while let Some(subroutine) = pending.pop() {
            subroutine_calls(subroutine, &mut calls);
            for name in calls.drain(..) {
                visit(name, &mut reached, &mut pending);
            }
        }
        if dangling {
            return Err(covergroups::through_a_virtual_interface());
        }
        Ok(reached)
    }
}
