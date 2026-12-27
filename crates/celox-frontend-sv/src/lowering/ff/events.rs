//! Event controls (IEEE 1800-2023 9.4.2): the terms a process waits on,
//! their `iff` gates, and the `$event[k]` variables of event expressions.

use super::*;

/// The shared base of a direct indexed read. Its writers must publish
/// each update to the waiting activations (9.4.2).
pub(in crate::lowering) fn selected_variable(expr: &sv::ir::Expr) -> Option<&str> {
    if let sv::ir::Expr::Select { expr, .. } = expr
        && let sv::ir::Expr::Ident(name) = expr.as_ref()
    {
        Some(name)
    } else {
        None
    }
}

impl Ff<'_, '_> {
    /// `@(items)` (IEEE 1800-2023 9.4.2): the process waits for an
    /// occurrence of any item, which the runtime detects on the watched
    /// signals themselves, so nothing is left to check when it resumes.
    ///
    /// An item other than a variable of the module is watched through the
    /// variable `$event[k]` of a continuous assignment of the expression:
    /// each update of its value is an occurrence, and an edge is one of the
    /// least significant bit of the expression (Table 9-2). Before it
    /// suspends, the process copies the process-local operands the
    /// assignment reads and stores the expression's value, which the event
    /// control samples as it begins.
    pub(super) fn wait_event(
        &mut self,
        items: &[sv::ir::EventItem],
    ) -> Result<(), sv::AnalyzerError> {
        if items.iter().any(|item| named_item(&item.expr).is_some()) {
            let (named_items, ordinary): (Vec<_>, Vec<_>) = items
                .iter()
                .cloned()
                .partition(|item| named_item(&item.expr).is_some());
            if self.property_event(&ordinary, &named_items)? {
                return Ok(());
            }
            if self.kernel.is_none() && self.can_suspend_unit() {
                return self.unit_sampled_event(&ordinary, &named_items);
            }
            let mut terms = Vec::new();
            let mut gates = Vec::new();
            let mut samples = Vec::new();
            self.event_terms(&ordinary, &mut terms, &mut gates, &mut samples)?;
            let named =
                self.named_terms(&named_items, &mut terms, &mut gates, &mut samples, false)?;
            return self.suspend_on_events(terms, gates, samples, named);
        }
        if self.property_event(items, &[])? {
            return Ok(());
        }
        if self.kernel.is_none() && self.can_suspend_unit() {
            return self.unit_wait_event(items);
        }
        let mut terms = Vec::new();
        let mut gates = Vec::new();
        let mut samples = Vec::new();
        self.event_terms(items, &mut terms, &mut gates, &mut samples)?;
        self.suspend_on(terms, gates, samples)
    }

    pub(in crate::lowering::ff) fn named_terms(
        &mut self,
        items: &[sv::ir::EventItem],
        terms: &mut Vec<(SourceVarId, CounterKind)>,
        gates: &mut Vec<Option<WaitGate<SourceVarId>>>,
        samples: &mut Vec<(String, sv::ir::Expr)>,
        sample_gates: bool,
    ) -> Result<Vec<usize>, sv::AnalyzerError> {
        let mut named = Vec::new();
        for item in items {
            let handle = named_item(&item.expr).expect("named event item");
            named.push(terms.len());
            let (id, name) = self
                .m
                .temp("event_handle", celox_design::HANDLE_WIDTH, false, false);
            let value = self.hoist(handle)?;
            samples.push((name, value));
            terms.push((id, CounterKind::Changes));
            // A sampled wait tests its own gates at the trigger with
            // the invocation's frame and heap, before its writer resumes.
            let signal = if sample_gates {
                if let Some(iff) = &item.iff
                    && let Some(name) = impure_call_reading(
                        self.m,
                        iff,
                        |name| self.m.id(name).is_some_and(|id| self.m.is_hidden(id)),
                        super::waits::property_read,
                    )
                {
                    return Err(unsupported(format!(
                        "impure call `{name}` in a named event gate"
                    )));
                }
                None
            } else if let Some(iff) = &item.iff {
                let iff = self.propagate(iff);
                let direct = matches!(&iff, sv::ir::Expr::Ident(name) if self.m.id(name).is_some_and(|id| self.m.var(id).width == 1));
                Some(if direct {
                    self.event_gate(&iff, samples)?.0
                } else {
                    // The trigger may immediately follow writes to the
                    // condition. Evaluate it on the event itself (9.4.2.3).
                    self.check_event_purity(&iff)?;
                    self.activation_event_expression(&calls::iff_truth(iff), 1, false, None, true)?
                })
            } else {
                None
            };
            gates.push(signal.map(|signal| WaitGate {
                signal,
                at_write: false,
                counters: None,
            }));
        }
        Ok(named)
    }

    pub(in crate::lowering) fn event_value_kind(expr: &sv::ir::Expr) -> celox_design::ValueKind {
        if matches!(expr, sv::ir::Expr::Call { callee: sv::ir::Callee::Object(op), .. } if matches!(**op, sv::ir::ObjectOp::ContainerValue))
        {
            celox_design::ValueKind::ObjRef
        } else {
            celox_design::ValueKind::default()
        }
    }
}

pub(in crate::lowering) struct ImplicitSensitivity {
    pub terms: Vec<(SourceVarId, CounterKind)>,
    pub selected: Vec<sv::ir::EventItem>,
    has_cells: bool,
}

impl ProcModule<'_> {
    fn watches_elements(&self, id: SourceVarId) -> bool {
        let declaration = self
            .activation_bindings
            .iter()
            .rev()
            .find_map(|(_, original, copy)| (*copy == Some(id)).then_some(*original))
            .unwrap_or(id);
        self.queue_events.contains(&declaration)
    }

    fn queue_event(&self, id: SourceVarId) -> Option<sv::ir::EventItem> {
        if !self.watches_elements(id) {
            return None;
        }
        let name = self.var(id).path[0].clone();
        Some(sv::ir::EventItem {
            expr: sv::ir::Expr::Ident(name).container_value(),
            edge: sv::ir::EventEdge::Any,
            iff: None,
        })
    }

    /// Bind the signal counters and selected expressions of an implicit
    /// event control before either backend emits its wait operation.
    pub(in crate::lowering) fn implicit_sensitivity(
        &self,
        reads: &[sv::ir::Stmt],
        always_comb: bool,
    ) -> Result<ImplicitSensitivity, sv::AnalyzerError> {
        // The expressions of timing controls are not part of the event list.
        let reads = without_timing_controls(reads);
        let reads = reads.as_slice();
        let mut cells = Vec::new();
        let mut handles = HashSet::default();
        let sources = self.implicit_reads_observing(reads, always_comb, &mut |expr| {
            if let sv::ir::Expr::Call {
                callee: sv::ir::Callee::Object(op),
                args,
                ..
            } = expr
                && let sv::ir::ObjectOp::Load(field) = op.as_ref()
                && field.key == sv::ir::ChangeKey::Property(super::waits::QUEUE_CELL_CHANGES)
                && let [Some(sv::ir::Expr::Ident(handle))] = args.as_slice()
                && handles.insert(handle.clone())
            {
                let expr = if field.handle == Some(sv::ir::HandleProperty::Object) {
                    expr.clone().container_value()
                } else {
                    expr.clone()
                };
                cells.push(sv::ir::EventItem {
                    edge: sv::ir::EventEdge::Any,
                    expr,
                    iff: None,
                });
            }
        });
        let has_cells = !cells.is_empty();
        if always_comb {
            let mut writes = Vec::new();
            super::super::comb::static_writes(
                self,
                reads,
                &mut HashSet::default(),
                &mut writes,
                &mut HashSet::default(),
                true,
            );
            let writes = writes
                .into_iter()
                .map(|(id, access)| VarAtomBase::new(id, access.lsb, access.msb))
                .collect::<Vec<_>>();
            let sources = super::super::comb::subtract_written_sensitivity(sources, &writes);
            let mut sources: Vec<_> = sources
                .into_iter()
                .filter(|atom| !self.is_hidden(atom.id))
                .collect();
            sources.sort_by_key(|atom| (atom.id.0, atom.access.lsb, atom.access.msb));
            let mut terms = Vec::new();
            let mut selected = cells;
            for source in sources {
                if let Some(item) = self.queue_event(source.id) {
                    selected.push(item);
                    continue;
                }
                if source.access.lsb == 0 && source.access.msb + 1 == self.var(source.id).width {
                    terms.push((source.id, CounterKind::Changes));
                    continue;
                }
                let name = self
                    .name_to_id
                    .iter()
                    .filter_map(|(name, id)| (*id == source.id).then_some(name))
                    .min()
                    .cloned()
                    .ok_or_else(|| unsupported("implicit sensitivity variable"))?;
                selected.push(sv::ir::EventItem {
                    edge: sv::ir::EventEdge::Any,
                    expr: sv::ir::Expr::Select {
                        // Sensitivity ranges are storage offsets. A concatenation
                        // normalizes shifted, ascending and multidimensional
                        // declarations to a zero-based packed value.
                        expr: Box::new(sv::ir::Expr::Concat(vec![sv::ir::Expr::Ident(name)])),
                        msb: sv::ir::ConstExpr::Literal(source.access.msb.to_string()),
                        lsb: sv::ir::ConstExpr::Literal(source.access.lsb.to_string()),
                        signed: false,
                    },
                    iff: None,
                });
            }
            return Ok(ImplicitSensitivity {
                terms,
                selected,
                has_cells,
            });
        }
        let mut ids: Vec<SourceVarId> = sources.into_iter().map(|atom| atom.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut queues = cells;
        let terms: Vec<_> = ids
            .into_iter()
            .filter(|id| {
                if let Some(event) = self.queue_event(*id) {
                    queues.push(event);
                    false
                } else {
                    true
                }
            })
            .map(|id| (id, CounterKind::Changes))
            .collect();
        let mut names = HashSet::default();
        for stmt in reads {
            stmt.clone().visit_mut(
                &mut |expr: &mut sv::ir::Expr| expr_idents(expr, &mut names),
                &mut |_: &mut sv::ir::LValue| {},
                &mut |_: &mut String| {},
            );
        }
        let mut locals: Vec<String> = names
            .into_iter()
            .filter(|name| {
                !handles.contains(name) && self.id(name).is_some_and(|id| self.is_hidden(id))
            })
            .collect();
        locals.sort_unstable();
        let locals: Vec<_> = locals
            .into_iter()
            .map(|name| {
                // Keep the binding selected by the enclosing scope. A
                // local's public path may also name a different declaration.
                let queue = self.id(&name).is_some_and(|id| self.watches_elements(id));
                let value = sv::ir::Expr::Ident(name);
                sv::ir::EventItem {
                    edge: sv::ir::EventEdge::Any,
                    expr: if queue {
                        value.container_value()
                    } else {
                        value
                    },
                    iff: None,
                }
            })
            .collect();
        queues.extend(locals);
        Ok(ImplicitSensitivity {
            terms,
            selected: queues,
            has_cells,
        })
    }
}

impl Ff<'_, '_> {
    /// `@*` (IEEE 1800-2023 9.4.2.2): wait for a change of a variable that
    /// `reads` read. The module variables are those a combinational
    /// `always @*` is sensitive to, from the same analysis, so folded
    /// branches and the defaults of omitted subroutine arguments count. A
    /// process-local variable it reads is sampled like an operand of an
    /// event expression.
    pub(super) fn wait_implicit(
        &mut self,
        reads: &[sv::ir::Stmt],
        always_comb: bool,
    ) -> Result<(), sv::AnalyzerError> {
        let events = self.m.implicit_sensitivity(reads, always_comb)?;
        self.implicit_events(events.terms, events.selected, events.has_cells)
    }

    fn implicit_events(
        &mut self,
        mut terms: Vec<(SourceVarId, CounterKind)>,
        mut selected: Vec<sv::ir::EventItem>,
        has_cells: bool,
    ) -> Result<(), sv::AnalyzerError> {
        if has_cells {
            for &(id, _) in &terms {
                selected.push(sv::ir::EventItem {
                    edge: sv::ir::EventEdge::Any,
                    expr: sv::ir::Expr::Ident(self.m.var(id).path[0].clone()),
                    iff: None,
                });
            }
            return self.wait_event(&selected);
        }
        let mut gates = vec![None; terms.len()];
        let mut samples = Vec::new();
        self.event_terms(&selected, &mut terms, &mut gates, &mut samples)?;
        self.suspend_on(terms, gates, samples)
    }

    /// Reject an edge of event expression `expr` when it is real: an edge
    /// is of the least significant bit of an integral value (IEEE 1800-2023
    /// 9.4.2).
    pub(in crate::lowering) fn check_event_edge(
        &self,
        edge: sv::ir::EventEdge,
        expr: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        let edge = match edge {
            sv::ir::EventEdge::Any => return Ok(()),
            sv::ir::EventEdge::Pos => "posedge",
            sv::ir::EventEdge::Neg => "negedge",
            sv::ir::EventEdge::Both => "edge",
        };
        if self.m.expr_float_precision(expr).is_some() {
            return Err(sv::AnalyzerError::RealEdgeEvent { edge });
        }
        Ok(())
    }

    /// A module signal or a static task formal has one address for all
    /// callers. Count its changes at the store: a second copy-in can undo
    /// the first before continuous event expressions settle (9.4.2).
    fn shared_event_operand(&self, id: SourceVarId) -> bool {
        !self.m.is_hidden(id)
            || (self.m.var(id).array_dims.is_empty() && self.is_static_task_formal(id))
    }

    /// The counter terms of `items`, their `iff` gates, and the samples the
    /// process takes of their expressions before it suspends.
    pub(super) fn event_terms(
        &mut self,
        items: &[sv::ir::EventItem],
        terms: &mut Vec<(SourceVarId, CounterKind)>,
        gates: &mut Vec<Option<WaitGate<SourceVarId>>>,
        samples: &mut Vec<(String, sv::ir::Expr)>,
    ) -> Result<(), sv::AnalyzerError> {
        for item in items {
            let expr = self.propagate(&item.expr);
            self.check_event_edge(item.edge, &expr)?;
            let mut variable = false;
            let id = match &expr {
                sv::ir::Expr::Ident(name) => match self.m.id(name) {
                    Some(id)
                        if self.shared_event_operand(id)
                            || (self.activation.forked
                                && self.activation.frame_locals.contains(&id)) =>
                    {
                        variable = self.m.var(id).array_dims.is_empty();
                        id
                    }
                    Some(_) => self.event_expression(&expr, samples)?,
                    // A constant never changes.
                    None if self.m.constants.contains_key(name) => continue,
                    None => return Err(unsupported(format!("event expression `{name}`"))),
                },
                _ => self.event_expression(&expr, samples)?,
            };
            let gate = match &item.iff {
                Some(iff) => Some(self.event_gate(iff, samples)?),
                None => None,
            };
            let kinds: &[CounterKind] = match item.edge {
                sv::ir::EventEdge::Any => &[CounterKind::Changes],
                sv::ir::EventEdge::Pos => &[CounterKind::Rises],
                sv::ir::EventEdge::Neg => &[CounterKind::Falls],
                sv::ir::EventEdge::Both => &[CounterKind::Rises, CounterKind::Falls],
            };
            for &kind in kinds {
                terms.push((id, kind));
                gates.push(gate.map(|(signal, gate_variable)| {
                    WaitGate {
                        signal,
                        at_write: variable && gate_variable,
                        // Shared module storage has counters; activation-local
                        // operands are read at each process assignment boundary.
                        counters: (variable
                            && gate_variable
                            && self.shared_event_operand(id)
                            && self.shared_event_operand(signal))
                        .then(|| self.gate_counters()),
                    }
                }));
            }
        }
        Ok(())
    }

    /// Suspend until one of `terms` counts while its gate in `gates` holds,
    /// after taking `samples`.
    pub(super) fn suspend_on(
        &mut self,
        terms: Vec<(SourceVarId, CounterKind)>,
        gates: Vec<Option<WaitGate<SourceVarId>>>,
        samples: Vec<(String, sv::ir::Expr)>,
    ) -> Result<(), sv::AnalyzerError> {
        self.suspend_on_events(terms, gates, samples, Vec::new())
    }

    fn suspend_on_events(
        &mut self,
        terms: Vec<(SourceVarId, CounterKind)>,
        mut gates: Vec<Option<WaitGate<SourceVarId>>>,
        samples: Vec<(String, sv::ir::Expr)>,
        named: Vec<usize>,
    ) -> Result<(), sv::AnalyzerError> {
        let probe = if samples.is_empty() {
            None
        } else {
            self.unit_sample_entry()?
        };
        if self.kernel.is_none() {
            self.unit_samples(samples)?;
        } else {
            for (target, value) in samples {
                self.assign(&sv::ir::LValue::Ident(target), &value)?;
            }
        }
        if gates.iter().all(Option::is_none) {
            gates.clear();
        }
        let site = self.wait_event_site(terms, gates, named);
        if self.kernel.is_none() {
            if let Some(entry) = probe {
                self.sites.locations.sample(site, entry);
            }
            let point = self.unit_wait(u64::from(site))?;
            self.sites.event_entry = Some((point as usize, site as usize, false));
            self.unit_flush_point();
            return Ok(());
        }
        let point = self.suspend_at(site, false)?;
        let woken = self.b.alloc_bit(1, false);
        self.b.emit(SIRInstruction::Imm(woken, SIRValue::new(1u8)));
        self.wake_at(point, woken)
    }

    /// The signal whose least significant bit is the `iff` condition `iff`
    /// of an event item (IEEE 1800-2023 9.4.2.3): a one-bit variable itself,
    /// or the variable `$event[k]` of the condition's truth value. Its
    /// operands are not terms of the wait; the runtime reads it when it
    /// detects an occurrence.
    pub(super) fn event_gate(
        &mut self,
        iff: &sv::ir::Expr,
        samples: &mut Vec<(String, sv::ir::Expr)>,
    ) -> Result<(SourceVarId, bool), sv::AnalyzerError> {
        let iff = self.propagate(iff);
        if let sv::ir::Expr::Ident(name) = &iff
            && let Some(id) = self.m.id(name)
            && (self.shared_event_operand(id)
                || self.activation.forked && self.activation.frame_locals.contains(&id))
            && self.m.var(id).width == 1
            && self.m.var(id).float.is_none()
            && self.m.var(id).array_dims.is_empty()
        {
            return Ok((id, true));
        }
        Ok((
            self.event_operand(&calls::iff_truth(iff), samples, true)?,
            false,
        ))
    }

    /// The counters of a new gated term ([`GateCounters`]): `$event[k]`
    /// counts the occurrences while the gate holds, `$event[k].all` all
    /// of them.
    pub(in crate::lowering) fn gate_counters(&mut self) -> GateCounters<SourceVarId> {
        let index = self.m.next_event_index();
        let counter = SvVariable {
            float: None,
            path: Vec::new(),
            width: EVENT_COUNTER_WIDTH,
            signed: false,
            is_4state: false,
            is_unpacked_struct: false,
            embedded_strings: None,
            union_default: None,
            packed_ranges: vec![(EVENT_COUNTER_WIDTH as i128 - 1, 0)],
            array_dims: Vec::new(),
            unpacked_ranges: Vec::new(),
            domain_kind: DomainKind::Other,
            kind: VariableKind::Variable,
            type_kind: PortTypeKind::Bit,
            source: None,
            hidden: true,
            force_control: None,
            value_kind: Default::default(),
            sampled_from: None,
            history_of: None,
            activation_scratch: false,
        };
        let (gated, _) = self.m.event_variable(index, None, counter.clone());
        let (all, _) = self
            .m
            .event_variable(index, Some("all".to_string()), counter);
        GateCounters { gated, all }
    }

    /// The variable `$event[k]` of a new event expression `expr`, with its
    /// continuous assignment added to the module. `samples` gets the
    /// assignments the process makes before it suspends: the copies of the
    /// process-local operands, then `$event[k]` itself.
    pub(super) fn event_expression(
        &mut self,
        expr: &sv::ir::Expr,
        samples: &mut Vec<(String, sv::ir::Expr)>,
    ) -> Result<SourceVarId, sv::AnalyzerError> {
        self.event_operand(expr, samples, false)
    }

    // Only the event expression subscribes to changes. A gate is
    // evaluated against the same activation at the occurrence (9.4.2.3).
    fn event_operand(
        &mut self,
        expr: &sv::ir::Expr,
        samples: &mut Vec<(String, sv::ir::Expr)>,
        at_trigger: bool,
    ) -> Result<SourceVarId, sv::AnalyzerError> {
        let (hoisted_expr, hoisted_vars) = self.hoist_invariant_plusargs(expr, samples);
        let expr = &hoisted_expr;
        self.check_event_purity(expr)?;
        // A real expression keeps its payload bits, so a change too small
        // to survive an integer conversion still wakes the process.
        let float = self.m.expr_float_precision(expr);
        let width = match float {
            Some(celox_sir::FloatPrecision::F64) => 64,
            Some(celox_sir::FloatPrecision::F32) => 32,
            None => sv_expr_natural_width(
                &self.m.typed_calls(expr),
                self.m.variables,
                self.m.name_to_id,
                self.m.constants,
                self.m.parameter_types,
            )
            .ok_or_else(|| unsupported("event expression of unknown width"))?,
        };
        let signed = self.expr_signed(expr);
        let mut names = HashSet::default();
        expr_idents(expr, &mut names);
        // The continuous assignment outlives the inlined call. Retain
        // the actual variable of each ref while its binding is active.
        let mut renames = HashMap::default();
        let mut locals = Vec::new();
        for name in names {
            if hoisted_vars.contains(&name) {
                continue;
            }
            let Some(id) = self.m.id(&name) else { continue };
            if self.m.is_hidden(id) {
                locals.push((name, id));
            } else if self
                .m
                .activation_bindings
                .iter()
                .any(|(formal, _, copy)| copy.is_none() && formal == &name)
            {
                renames.insert(name, self.m.var(id).path[0].clone());
            }
        }
        locals.sort_unstable();
        if self.activation.forked
            && locals
                .iter()
                .any(|(_, id)| self.activation.frame_locals.contains(id))
        {
            return self.activation_event_expression(expr, width, signed, float, at_trigger);
        }
        // A static task formal is shared storage (6.21). A concurrent
        // call can change it while this caller waits. Keep its live name
        // in the continuous expression and sample only private operands.
        locals.retain(|&(_, id)| !self.is_static_task_formal(id));
        let index = self.m.next_event_index();
        let (event, event_name) = self.m.event_variable(
            index,
            None,
            SvVariable {
                float,
                path: Vec::new(),
                width,
                signed,
                is_4state: float.is_none(),
                is_unpacked_struct: false,
                embedded_strings: None,
                union_default: None,
                packed_ranges: vec![(width as i128 - 1, 0)],
                array_dims: Vec::new(),
                unpacked_ranges: Vec::new(),
                domain_kind: DomainKind::Other,
                kind: VariableKind::Variable,
                type_kind: if float.is_some() {
                    PortTypeKind::Bit
                } else {
                    PortTypeKind::Logic
                },
                source: None,
                hidden: true,
                force_control: None,
                sampled_from: None,
                history_of: None,
                activation_scratch: false,
                value_kind: Self::event_value_kind(expr),
            },
        );
        for (position, (name, id)) in locals.into_iter().enumerate() {
            let variable = self.m.var(id).clone();
            let (copy, copy_name) =
                self.m
                    .event_variable(index, Some(format!("arg[{position}]")), variable);
            if let Some(width) = self.element_widths.get(&stable(id)).copied() {
                self.element_widths.insert(stable(copy), width);
                self.element_widths.insert(working(copy), width);
            }
            if self.sites.locations.enabled() {
                self.sites.captures.push((self.m.declared(id), copy));
            }
            samples.push((copy_name.clone(), sv::ir::Expr::Ident(name.clone())));
            renames.insert(name, copy_name);
        }
        let value = rename_idents(expr, &renames);
        samples.push((event_name.clone(), value.clone()));
        self.m.event_assignments.push((
            event,
            vec![sv::ir::Stmt::Assign {
                lhs: sv::ir::LValue::Ident(event_name),
                rhs: value,
                nonblocking: false,
            }],
        ));
        Ok(event)
    }

    /// Replace simulation-invariant plusargs calls inside an event expression
    /// (such as `$test$plusargs("NO_ASSERT")` or a pure helper function that
    /// only queries plusargs) with hidden variables sampled in the suspending
    /// process before it waits.
    fn hoist_invariant_plusargs(
        &mut self,
        expr: &sv::ir::Expr,
        samples: &mut Vec<(String, sv::ir::Expr)>,
    ) -> (sv::ir::Expr, HashSet<String>) {
        if !self.can_request() || !self.m.calls(expr) {
            return (expr.clone(), HashSet::default());
        }
        let mut hoisted = HashSet::default();
        let rewritten = self.hoist_invariant_plusargs_expr(expr, samples, &mut hoisted);
        (rewritten, hoisted)
    }

    fn hoist_invariant_plusargs_expr(
        &mut self,
        expr: &sv::ir::Expr,
        samples: &mut Vec<(String, sv::ir::Expr)>,
        hoisted: &mut HashSet<String>,
    ) -> sv::ir::Expr {
        use sv::ir::Expr;
        match expr {
            Expr::Call {
                callee: sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs),
                args,
                ..
            } if args
                .iter()
                .flatten()
                .all(|arg| self.is_invariant_plusargs_expr(arg)) =>
            {
                let index = self.m.next_event_index();
                let (_, name) = self.m.event_variable(
                    index,
                    Some("plusarg".to_string()),
                    SvVariable {
                        float: None,
                        path: Vec::new(),
                        width: 32,
                        signed: true,
                        is_4state: false,
                        is_unpacked_struct: false,
                        embedded_strings: None,
                        union_default: None,
                        packed_ranges: vec![(31, 0)],
                        array_dims: Vec::new(),
                        unpacked_ranges: Vec::new(),
                        domain_kind: DomainKind::Other,
                        kind: VariableKind::Variable,
                        type_kind: PortTypeKind::Bit,
                        source: None,
                        hidden: true,
                        force_control: None,
                        sampled_from: None,
                        history_of: None,
                        activation_scratch: false,
                        value_kind: Default::default(),
                    },
                );
                samples.push((name.clone(), expr.clone()));
                hoisted.insert(name.clone());
                Expr::Ident(name)
            }
            Expr::Call {
                callee: sv::ir::Callee::Subroutine(sub_name),
                args,
                ..
            } if !self.m.expr_is_string(expr)
                && args
                    .iter()
                    .flatten()
                    .all(|arg| self.is_invariant_plusargs_expr(arg))
                && self.is_invariant_plusargs_subroutine(sub_name) =>
            {
                let float = self.m.expr_float_precision(expr);
                let width = match float {
                    Some(celox_sir::FloatPrecision::F64) => Some(64),
                    Some(celox_sir::FloatPrecision::F32) => Some(32),
                    None => sv_expr_natural_width(
                        &self.m.typed_calls(expr),
                        self.m.variables,
                        self.m.name_to_id,
                        self.m.constants,
                        self.m.parameter_types,
                    ),
                };
                if let Some(width) = width {
                    let signed = self.expr_signed(expr);
                    let index = self.m.next_event_index();
                    let (_, name) = self.m.event_variable(
                        index,
                        Some("plusarg".to_string()),
                        SvVariable {
                            float,
                            path: Vec::new(),
                            width,
                            signed,
                            is_4state: float.is_none(),
                            is_unpacked_struct: false,
                            embedded_strings: None,
                            union_default: None,
                            packed_ranges: vec![(width as i128 - 1, 0)],
                            array_dims: Vec::new(),
                            unpacked_ranges: Vec::new(),
                            domain_kind: DomainKind::Other,
                            kind: VariableKind::Variable,
                            type_kind: if float.is_some() {
                                PortTypeKind::Bit
                            } else {
                                PortTypeKind::Logic
                            },
                            source: None,
                            hidden: true,
                            force_control: None,
                            sampled_from: None,
                            history_of: None,
                            activation_scratch: false,
                            value_kind: Default::default(),
                        },
                    );
                    samples.push((name.clone(), expr.clone()));
                    hoisted.insert(name.clone());
                    Expr::Ident(name)
                } else {
                    expr.clone()
                }
            }
            Expr::Ident(_) | Expr::Literal(_) => expr.clone(),
            Expr::Select {
                expr: inner,
                msb,
                lsb,
                signed,
            } => Expr::Select {
                expr: Box::new(self.hoist_invariant_plusargs_expr(inner, samples, hoisted)),
                msb: msb.clone(),
                lsb: lsb.clone(),
                signed: *signed,
            },
            Expr::Concat(parts) => Expr::Concat(
                parts
                    .iter()
                    .map(|part| self.hoist_invariant_plusargs_expr(part, samples, hoisted))
                    .collect(),
            ),
            Expr::RepeatConcat { count, parts } => Expr::RepeatConcat {
                count: count.clone(),
                parts: parts
                    .iter()
                    .map(|part| self.hoist_invariant_plusargs_expr(part, samples, hoisted))
                    .collect(),
            },
            Expr::Resize {
                expr: inner,
                width,
                signed,
            } => Expr::Resize {
                expr: Box::new(self.hoist_invariant_plusargs_expr(inner, samples, hoisted)),
                width: *width,
                signed: *signed,
            },
            Expr::Unary { op, expr: inner } => Expr::Unary {
                op: *op,
                expr: Box::new(self.hoist_invariant_plusargs_expr(inner, samples, hoisted)),
            },
            Expr::Binary { left, op, right } => Expr::Binary {
                left: Box::new(self.hoist_invariant_plusargs_expr(left, samples, hoisted)),
                op: *op,
                right: Box::new(self.hoist_invariant_plusargs_expr(right, samples, hoisted)),
            },
            Expr::Mux {
                condition,
                then_expr,
                else_expr,
            } => Expr::Mux {
                condition: Box::new(
                    self.hoist_invariant_plusargs_expr(condition, samples, hoisted),
                ),
                then_expr: Box::new(
                    self.hoist_invariant_plusargs_expr(then_expr, samples, hoisted),
                ),
                else_expr: Box::new(
                    self.hoist_invariant_plusargs_expr(else_expr, samples, hoisted),
                ),
            },
            Expr::Call {
                callee,
                args,
                arg_order,
            } => Expr::Call {
                callee: callee.clone(),
                args: args
                    .iter()
                    .map(|arg| {
                        arg.as_ref()
                            .map(|arg| self.hoist_invariant_plusargs_expr(arg, samples, hoisted))
                    })
                    .collect(),
                arg_order: arg_order.clone(),
            },
            Expr::Inside { expr: inner, items } => Expr::Inside {
                expr: Box::new(self.hoist_invariant_plusargs_expr(inner, samples, hoisted)),
                items: items
                    .iter()
                    .map(|item| {
                        item.map(&mut |operand| {
                            self.hoist_invariant_plusargs_expr(operand, samples, hoisted)
                        })
                    })
                    .collect(),
            },
        }
    }

    fn reads_only_invariant_storage(&self, expr: &sv::ir::Expr) -> bool {
        let mut names = HashSet::default();
        expr_idents(expr, &mut names);
        !names.iter().any(|name| {
            self.m.id(name).is_some_and(|id| {
                !self.m.is_hidden(id)
                    || self.is_static_task_formal(id)
                    || (self.activation.forked && self.activation.frame_locals.contains(&id))
            })
        })
    }

    fn is_invariant_plusargs_expr(&self, expr: &sv::ir::Expr) -> bool {
        if !self.reads_only_invariant_storage(expr) {
            return false;
        }
        let mut calls = Vec::new();
        collect_calls(expr, &mut calls);
        calls.into_iter().all(|(callee, _)| match callee {
            sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs) => true,
            sv::ir::Callee::System(function) => !function.reads_simulation_state(),
            sv::ir::Callee::String(_)
            | sv::ir::Callee::Lookup { .. }
            | sv::ir::Callee::Stream(_) => true,
            sv::ir::Callee::Subroutine(name) => self.is_invariant_plusargs_subroutine(&name),
            _ => false,
        })
    }

    fn is_invariant_plusargs_subroutine(&self, root: &str) -> bool {
        fn target_names(expr: &sv::ir::Expr) -> Vec<&str> {
            match expr {
                sv::ir::Expr::Ident(name) => vec![name.as_str()],
                sv::ir::Expr::Select { expr, .. } | sv::ir::Expr::Resize { expr, .. } => {
                    target_names(expr)
                }
                sv::ir::Expr::Concat(parts) => parts.iter().flat_map(target_names).collect(),
                _ => Vec::new(),
            }
        }
        let local_name = |name: &str| {
            self.m.id(name).is_some_and(|id| {
                self.m.is_hidden(id)
                    && !self.is_static_task_formal(id)
                    && !(self.activation.forked && self.activation.frame_locals.contains(&id))
            })
        };
        let mut pending = vec![root.to_string()];
        let mut visited = HashSet::default();
        let mut uses_plusargs = false;
        while let Some(name) = pending.pop() {
            if !visited.insert(name.clone()) {
                continue;
            }
            if self.m.dpi_imports.contains_key(&name) {
                return false;
            }
            let Some(subroutine) = self.m.subroutine(&name) else {
                return false;
            };
            if subroutine.is_task
                || !subroutine.persistent_locals.is_empty()
                || subroutine
                    .params
                    .iter()
                    .any(|param| param.direction.is_written())
            {
                return false;
            }
            let mut exprs: Vec<sv::ir::Expr> = subroutine
                .params
                .iter()
                .filter_map(|param| param.default.clone())
                .collect();
            let mut invalid = false;
            for stmt in &subroutine.body {
                stmt.walk(&mut |stmt| match stmt {
                    sv::ir::Stmt::Assign {
                        lhs, nonblocking, ..
                    } => invalid |= *nonblocking || !local_name(lhs.name()),
                    sv::ir::Stmt::AssignConcat {
                        parts, nonblocking, ..
                    } => {
                        invalid |= *nonblocking || !parts.iter().all(|lhs| local_name(lhs.name()));
                    }
                    sv::ir::Stmt::Call { name, .. } => pending.push(name.clone()),
                    sv::ir::Stmt::DelayedNonblocking { .. }
                    | sv::ir::Stmt::ProceduralAssign { .. }
                    | sv::ir::Stmt::Deassign { .. }
                    | sv::ir::Stmt::Force { .. }
                    | sv::ir::Stmt::Release { .. }
                    | sv::ir::Stmt::ForceStore { .. }
                    | sv::ir::Stmt::DisableFork
                    | sv::ir::Stmt::WaitFork
                    | sv::ir::Stmt::Fork { .. }
                    | sv::ir::Stmt::SystemTask { .. }
                    | sv::ir::Stmt::Delay { .. }
                    | sv::ir::Stmt::WaitEvent(_)
                    | sv::ir::Stmt::WaitImplicit { .. }
                    | sv::ir::Stmt::Wait(_)
                    | sv::ir::Stmt::DeferActive
                    | sv::ir::Stmt::AssertionRegion { .. } => invalid = true,
                    _ => {}
                });
                stmt.clone().visit_mut(
                    &mut |expr| exprs.push(expr.clone()),
                    &mut |_| {},
                    &mut |_| {},
                );
            }
            if invalid {
                return false;
            }
            for expr in exprs {
                if !self.reads_only_invariant_storage(&expr) {
                    return false;
                }
                let mut calls = Vec::new();
                collect_calls(&expr, &mut calls);
                for (callee, args) in calls {
                    match callee {
                        sv::ir::Callee::System(sv::ir::SystemFunction::TestPlusargs) => {
                            uses_plusargs = true;
                        }
                        sv::ir::Callee::System(sv::ir::SystemFunction::ValuePlusargs) => {
                            let Some(Some(dest)) = args.get(1) else {
                                return false;
                            };
                            let written = target_names(dest);
                            if written.is_empty() || !written.into_iter().all(local_name) {
                                return false;
                            }
                            uses_plusargs = true;
                        }
                        sv::ir::Callee::System(function) => {
                            if function.reads_simulation_state() {
                                return false;
                            }
                        }
                        sv::ir::Callee::String(_)
                        | sv::ir::Callee::Lookup { .. }
                        | sv::ir::Callee::Stream(_) => {}
                        sv::ir::Callee::Subroutine(callee) => pending.push(callee),
                        sv::ir::Callee::Object(_)
                        | sv::ir::Callee::Checked { .. }
                        | sv::ir::Callee::ChandleConditional { .. } => {
                            return false;
                        }
                    }
                }
            }
        }
        uses_plusargs
    }

    /// An event expression is evaluated whenever the host looks for its
    /// occurrences, as often as it likes: one that calls something with an
    /// effect is unsupported, in a kernel and in a unit alike.
    pub(in crate::lowering) fn check_event_purity(
        &self,
        expr: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        match impure_call(self.m, expr) {
            Some(name) => Err(unsupported(format!(
                "impure call `{name}` in an event expression"
            ))),
            None => Ok(()),
        }
    }

    /// An activation-local expression cannot use a module-wide continuous
    /// proxy. Give it a pure dispatch entry and retain only its sampled result
    /// in the waiter's existing baseline.
    pub(super) fn activation_event_expression(
        &mut self,
        expr: &sv::ir::Expr,
        width: usize,
        signed: bool,
        float: Option<celox_sir::FloatPrecision>,
        at_trigger: bool,
    ) -> Result<SourceVarId, sv::AnalyzerError> {
        let names = level_reads(self.m, expr);
        if names.iter().any(|name| {
            self.m
                .id(name)
                .is_some_and(|id| self.is_static_task_formal(id))
        }) {
            return Err(unsupported(
                "event expression reading a static task argument",
            ));
        }
        // Explicit shared operands can be read from stable storage at
        // every assignment. A function might change and restore one before
        // that boundary, so exclude such writers even in other callers.
        let mut names_in_expression = HashSet::default();
        expr_idents(expr, &mut names_in_expression);
        let mut shared = HashSet::default();
        for name in names_in_expression {
            if let Some(id) = self.m.id(&name)
                && self.m.armed_inputs.contains(&name)
                && !self.m.is_hidden(id)
                && (self.m.var(id).array_dims.is_empty()
                    || selected_variable(expr) == Some(name.as_str()))
                && !self.m.subroutines.values().any(|sub| {
                    !sub.is_task && self.m.written_names.writes(&sub.name, &name) == Some(true)
                })
            {
                shared.insert(id);
            }
        }
        if !at_trigger
            && names.iter().filter_map(|name| self.m.id(name)).any(|id| {
                !shared.contains(&id)
                    && !self.m.is_hidden(id)
                    && !self.activation.frame_locals.contains(&id)
            })
        {
            return Err(unsupported(
                "activation-local event expression reading a non-automatic variable",
            ));
        }
        let (result, name) = self.m.temp("event_probe", width, signed, float.is_none());
        let variable = self.m.variables.get_mut(&result).unwrap();
        variable.float = float;
        variable.value_kind = Self::event_value_kind(expr);
        // Isolate expression code so every clobbered scratch slot can be
        // audited, including function formals declared before this kernel.
        let saved_builder = std::mem::take(&mut self.b);
        let kernel = self.kernel.take();
        let direct = std::mem::replace(&mut self.direct, true);
        // The probe may not call (see below).
        let inline_calls = std::mem::replace(&mut self.inline_calls, true);
        let lowered = self.assign(&sv::ir::LValue::Ident(name.clone()), expr);
        self.inline_calls = inline_calls;
        self.direct = direct;
        self.kernel = kernel;
        let expression_builder = std::mem::replace(&mut self.b, saved_builder);
        lowered?;
        let mut unit = seal_builder(expression_builder);
        // An observed queue projects out element-reference metadata. Only
        // this heap read may run while sampling a waiter's private frame.
        let projection_codes: HashSet<_> = unit
            .blocks
            .values()
            .flat_map(|b| &b.instructions)
            .filter_map(|instruction| match instruction {
                SIRInstruction::Imm(reg, value)
                    if value.mask.bits() == 0
                        && value.payload.bits() <= 64
                        && value
                            .payload
                            .iter_u64_digits()
                            .next()
                            .is_some_and(|v| v & 0xff == celox_heap::containers::REF_VALUE) =>
                {
                    Some(*reg)
                }
                _ => None,
            })
            .collect();
        let mut scratch = Vec::new();
        for instruction in unit.blocks.values().flat_map(|block| &block.instructions) {
            match instruction {
                SIRInstruction::Store(address, _, _, _, triggers, captures) => {
                    if address.region != STABLE_REGION
                        || !triggers.is_empty()
                        || !captures.is_empty()
                    {
                        return Err(unsupported("event expression with observable stores"));
                    }
                    scratch.push(address.var_id);
                }
                SIRInstruction::ExternCall {
                    func: celox_sir::extern_abi::HEAP_HELPER_ID,
                    args,
                    ..
                } if args
                    .first()
                    .is_some_and(|code| projection_codes.contains(code)) => {}
                SIRInstruction::Commit(..)
                | SIRInstruction::RuntimeEvent { .. }
                | SIRInstruction::CombCaptureEvent { .. }
                | SIRInstruction::CombCaptureEnableIfChanged { .. }
                | SIRInstruction::ExternCall { .. }
                | SIRInstruction::Call { .. } => {
                    return Err(unsupported("event expression with runtime effects"));
                }
                SIRInstruction::Imm(..)
                | SIRInstruction::Binary(..)
                | SIRInstruction::Unary(..)
                | SIRInstruction::Load(..)
                | SIRInstruction::Concat(..)
                | SIRInstruction::Slice(..)
                | SIRInstruction::Mux(..) => {}
            }
        }
        scratch.sort_unstable();
        scratch.dedup();
        // Function formals and temporaries may predate this process frame.
        // Give the probe exclusive storage, so instrumentation of the normal
        // function cannot add observable counters or capture hooks here.
        let mut copies = HashMap::default();
        for id in &mut scratch {
            if *id == result {
                continue;
            }
            if !self.m.is_hidden(*id) || self.activation.frame_locals.contains(id) {
                return Err(unsupported("event expression modifying persistent state"));
            }
            let variable = self.m.var(*id).clone();
            let (copy, copy_name) = self.m.temp(
                "event_scratch",
                variable.width,
                variable.signed,
                variable.is_4state,
            );
            self.m.variables.insert(
                copy,
                SvVariable {
                    path: vec![copy_name],
                    activation_scratch: true,
                    ..variable
                },
            );
            copies.insert(*id, copy);
            *id = copy;
        }
        for block in unit.blocks.values_mut() {
            for instruction in &mut block.instructions {
                *instruction = instruction.map_addr(|address| Addr {
                    var_id: copies
                        .get(&address.var_id)
                        .copied()
                        .unwrap_or(address.var_id),
                    ..*address
                });
            }
        }
        // AST names alone cannot expose implicit receivers or generated
        // aliases. Validate the complete lowered read set after remapping.
        for instruction in unit.blocks.values().flat_map(|block| &block.instructions) {
            if let SIRInstruction::Load(_, address, _, _) = instruction
                && (address.region != STABLE_REGION
                    || !(at_trigger && !self.m.is_hidden(address.var_id)
                        || shared.contains(&address.var_id)
                        || self.activation.frame_locals.contains(&address.var_id)
                        || scratch.contains(&address.var_id)))
            {
                return Err(unsupported(
                    "activation-local event expression reading non-automatic storage",
                ));
            }
        }
        let mut inputs: Vec<_> = unit
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .filter_map(|instruction| match instruction {
                SIRInstruction::Load(_, address, _, _)
                    if !at_trigger
                        && (shared.contains(&address.var_id)
                            || self.activation.frame_locals.contains(&address.var_id)) =>
                {
                    Some(address.var_id)
                }
                _ => None,
            })
            .collect();
        inputs.sort_unstable();
        inputs.dedup();
        let targets: Vec<_> = scratch
            .iter()
            .map(|&id| VarAtomBase::new(id, 0, self.m.var(id).width - 1))
            .collect();
        let widths = scratch
            .iter()
            .map(|&id| (id, self.m.var(id).width))
            .collect();
        if super::super::comb_retention::reads_prior_state(&unit, &targets, &widths) {
            return Err(unsupported(
                "activation-local event expression retaining function scratch state",
            ));
        }
        if super::super::comb_retention::retains_state(
            &unit,
            &[VarAtomBase::new(result, 0, width - 1)],
            &widths,
        ) {
            return Err(unsupported(
                "activation-local event expression without a definite result",
            ));
        }
        let (previous, resume) = self
            .with_kernel(ProcessKernelBuilder::begin_event_probe)
            .map_err(kernel_error)?;
        self.b.inline_execution_unit(&unit);
        self.with_kernel(|kernel| kernel.end_event_probe(previous));
        self.sites
            .event_probes
            .push(celox_design::ProcessEventProbe {
                result,
                resume,
                inputs,
                scratch,
            });
        // Use the identical pure code for the initial baseline too. Lowering
        // the call again as ordinary process code could allocate activation
        // cells or suspend inside a function's temporary declarations.
        self.b.inline_execution_unit(&unit);
        Ok(result)
    }

    /// Whether `id` is a static formal of a task, which keeps one
    /// module-wide address for every call.
    pub(in crate::lowering) fn is_static_task_formal(&self, id: SourceVarId) -> bool {
        self.m.subroutines.values().any(|subroutine| {
            subroutine.is_task
                && subroutine.params.iter().any(|param| {
                    !subroutine.automatic_locals.contains(&param.name)
                        && self.m.id(&param.name) == Some(id)
                })
        })
    }
}

/// `stmts` without their delays, event controls and waits, at any depth.
pub(super) fn without_timing_controls(stmts: &[sv::ir::Stmt]) -> Vec<sv::ir::Stmt> {
    use sv::ir::Stmt;
    stmts
        .iter()
        .filter(|stmt| {
            !matches!(
                stmt,
                Stmt::Delay { .. } | Stmt::WaitEvent(_) | Stmt::WaitImplicit { .. } | Stmt::Wait(_)
            )
        })
        .map(|stmt| match stmt {
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => Stmt::If {
                condition: condition.clone(),
                then_body: without_timing_controls(then_body),
                else_body: without_timing_controls(else_body),
            },
            Stmt::Case {
                kind,
                selector,
                items,
                default,
            } => Stmt::Case {
                kind: *kind,
                selector: selector.clone(),
                items: items
                    .iter()
                    .map(|item| sv::ir::CaseItem {
                        labels: item.labels.clone(),
                        body: without_timing_controls(&item.body),
                    })
                    .collect(),
                default: default.as_deref().map(without_timing_controls),
            },
            Stmt::Loop {
                kind,
                init,
                condition,
                step,
                body,
            } => Stmt::Loop {
                kind: kind.clone(),
                init: without_timing_controls(init),
                condition: condition.clone(),
                step: without_timing_controls(step),
                body: without_timing_controls(body),
            },
            Stmt::Block { id, body } => Stmt::Block {
                id: *id,
                body: without_timing_controls(body),
            },
            stmt => stmt.clone(),
        })
        .collect()
}

/// The name of a call in `expr` that has an effect or reads the state of the
/// simulation, directly or through the functions it calls: an event
/// expression must be a value of the variables it reads.
pub(super) fn impure_call(pm: &ProcModule<'_>, expr: &sv::ir::Expr) -> Option<String> {
    impure_call_reading(
        pm,
        expr,
        |name| pm.id(name).is_some_and(|id| pm.is_hidden(id)),
        |_| false,
    )
}

/// [`impure_call`], where object operation `op` is a value of what it
/// reads when `reads(op)`, besides container element reads.
pub(in crate::lowering) fn impure_call_reading(
    pm: &impl CallDefinitions,
    expr: &sv::ir::Expr,
    hidden: impl Fn(&str) -> bool,
    reads: impl Fn(&sv::ir::ObjectOp) -> bool,
) -> Option<String> {
    impure_call_except(pm, expr, hidden, reads, |_| false)
}

/// Level waits can also observe some read-only system calls. Event
/// expressions have no subscription to those changes.
pub(super) fn impure_call_except(
    pm: &impl CallDefinitions,
    expr: &sv::ir::Expr,
    hidden: impl Fn(&str) -> bool,
    reads: impl Fn(&sv::ir::ObjectOp) -> bool,
    observed: impl Fn(&sv::ir::SystemFunction) -> bool,
) -> Option<String> {
    let mut pending = vec![expr.clone()];
    let mut visited = HashSet::default();
    while let Some(expr) = pending.pop() {
        let mut callees = Vec::new();
        expr_calls(&expr, &mut |callee| {
            callees.push(callee.clone());
            false
        });
        for callee in callees {
            let name = match callee {
                sv::ir::Callee::System(function) => {
                    if function.reads_simulation_state() && !observed(&function) {
                        return Some(function.name().to_string());
                    }
                    continue;
                }
                // A string operation or lookup is a value of its operands.
                sv::ir::Callee::String(_)
                | sv::ir::Callee::ChandleConditional { .. }
                | sv::ir::Callee::Lookup { .. }
                | sv::ir::Callee::Stream(_) => continue,
                // Container contents are immutable: reading an element is a
                // value of the container handle and index, unlike a class
                // property that can change without its handle changing.
                // A record of a structure element is immutable as well.
                sv::ir::Callee::Object(op)
                    if matches!(
                        *op,
                        sv::ir::ObjectOp::Container {
                            op: sv::ir::ContainerOp::Get | sv::ir::ContainerOp::Position { .. },
                            ..
                        } | sv::ir::ObjectOp::ContainerValue
                            | sv::ir::ObjectOp::Unbox(_)
                            | sv::ir::ObjectOp::RecordArrayBits(_)
                    ) || matches!(*op, sv::ir::ObjectOp::Load(field) if field.nullable)
                        || reads(&op) =>
                {
                    continue;
                }
                // A property can change without the handle changing.
                sv::ir::Callee::Object(op) => return Some(op.to_string()),
                // A read through a virtual interface is a value of the
                // handle and the member; when the handle is `null` it is
                // an error (IEEE 1800-2023 25.9), which an extra evaluation
                // may report again, after which the standard leaves the
                // simulation's course to the tool.
                sv::ir::Callee::Checked {
                    check: sv::ir::AccessCheck::VirtualInterface,
                    ..
                } => continue,
                sv::ir::Callee::Checked { .. } => return Some("tagged union access".into()),
                sv::ir::Callee::Subroutine(name) => name,
            };
            if !visited.insert(name.clone()) {
                continue;
            }
            if let Some(import) = pm.dpi_import(&name) {
                if !import.is_pure() {
                    return Some(name);
                }
                continue;
            }
            let Some(subroutine) = pm.subroutine(&name) else {
                return Some(name);
            };
            if subroutine.is_task
                || subroutine
                    .params
                    .iter()
                    .any(|param| param.direction.is_written())
            {
                return Some(name);
            }
            pending.extend(
                subroutine
                    .params
                    .iter()
                    .filter_map(|param| param.default.clone()),
            );
            // Only the function's own variables may be written.
            let local = |lvalue: &sv::ir::LValue| hidden(lvalue.name());
            let mut effect = false;
            for stmt in &subroutine.body {
                stmt.walk(&mut |stmt| match stmt {
                    sv::ir::Stmt::Assign { lhs, .. } => effect |= !local(lhs),
                    sv::ir::Stmt::AssignConcat { parts, .. } => effect |= !parts.iter().all(local),
                    sv::ir::Stmt::Call {
                        name,
                        args,
                        arg_order,
                    } => pending.push(sv::ir::Expr::Call {
                        callee: sv::ir::Callee::Subroutine(name.clone()),
                        args: args.clone(),
                        arg_order: arg_order.clone(),
                    }),
                    sv::ir::Stmt::DisableFork
                    | sv::ir::Stmt::WaitFork
                    | sv::ir::Stmt::Fork { .. }
                    | sv::ir::Stmt::SystemTask { .. }
                    | sv::ir::Stmt::Delay { .. }
                    | sv::ir::Stmt::WaitEvent(_)
                    | sv::ir::Stmt::WaitImplicit { .. }
                    | sv::ir::Stmt::Wait(_) => effect = true,
                    _ => {}
                });
                stmt.clone().visit_mut(
                    &mut |expr| pending.push(expr.clone()),
                    &mut |_| {},
                    &mut |_| {},
                );
            }
            if effect {
                return Some(name);
            }
        }
    }
    None
}

/// Event object retained by this item until its first qualifying trigger.
pub(in crate::lowering) fn named_item(expr: &sv::ir::Expr) -> Option<&sv::ir::Expr> {
    let sv::ir::Expr::Call {
        callee:
            sv::ir::Callee::System(sv::ir::SystemFunction::Process(celox_design::ProcessOp::WaitEvent)),
        args,
        ..
    } = expr
    else {
        return None;
    };
    args.first()?.as_ref()
}
