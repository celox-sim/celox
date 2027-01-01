//! Inlined subroutine calls: the body is lowered where the call is, with
//! the formals bound to the actuals.

use super::actuals::SystemActual;
use super::*;

/// Output assignments waiting for a call to return. An ordinary place
/// is evaluated at return, while a DPI selection already has a target.
#[derive(Default)]
struct CallOutputs {
    targets: Vec<(sv::ir::Expr, SystemActual, Vec<sv::ir::Expr>, bool)>,
    places: Vec<(sv::ir::Expr, sv::ir::Expr)>,
    properties: Vec<sv::ir::Stmt>,
    /// Each out-of-line formal and the caller's temporary that receives it.
    copies: Vec<(SourceVarId, SourceVarId)>,
}

/// The subroutine bodies being lowered, innermost last: the calls being
/// inlined, under the function of a unit when one is lowered.
#[derive(Default)]
pub(super) struct CallStack {
    pub(super) active_calls: Vec<String>,
    // Detached children have their own function timing context.
    pub(super) timing_call_boundary: usize,
    /// The subroutines whose inlined calls are binding a default argument
    /// that calls, innermost last: such a call reached again inside its own
    /// default would bind that default again, forever, so it is a
    /// recursive call, which inlining cannot expand.
    pub(super) binding_defaults: Vec<String>,
    /// The variables of the bodies being lowered into a unit that a fork
    /// shares with its parent and siblings, each in a box (see
    /// [`calls::SharedBox`]), innermost body last.
    pub(super) shared_boxes: Vec<calls::SharedBox>,
}

impl Ff<'_, '_> {
    /// A variable of the type of property `field`, through which an
    /// assignment to part of a property formal writes (see
    /// [`references::Alias::rewrite`]). One that a unit's lowering makes is
    /// a slot of the unit's frame, so each activation has its own.
    pub(super) fn part_scratch(&mut self, field: &sv::ir::ObjectField) -> String {
        self.m
            .temp(
                "ref_part",
                field.width as usize,
                field.signed,
                field.four_state,
            )
            .1
    }

    /// The input `value` of formal `id`, or with `keep` the name of a
    /// temporary of the formal's type that holds it across a later host
    /// request.
    pub(super) fn kept_input(
        &mut self,
        id: SourceVarId,
        value: RegisterId,
        keep: bool,
    ) -> Result<RegisterId, String> {
        if !keep {
            return Ok(value);
        }
        let formal = self.m.var(id);
        let (width, signed, value_kind, float) =
            (formal.width, formal.signed, formal.value_kind, formal.float);
        let four_state = matches!(self.b.register(&value), RegisterType::Logic { .. });
        let (temp, name) = self.m.temp("input", width, signed, four_state);
        let variable = self.m.variables.get_mut(&temp).unwrap();
        variable.value_kind = value_kind;
        variable.float = float;
        self.store(temp, SIROffset::Static(0), width, value);
        Err(name)
    }

    /// Inline a call. Returns the name of the variable holding the result.
    // A function using unbounded machine recursion can create children
    // which outlive the stack frame. Use the same explicit loops as its
    // direct counterpart when that representation is available.
    fn expand_recursive(
        &mut self,
        declaration: crate::lowering::procedural::SubroutineId,
        sub: &mut sv::ir::Subroutine,
    ) -> bool {
        use sv::ir::{Expr, LValue, Stmt};
        if !self.sites.locations.enabled()
            || !self.m.out_of_line().is_some_and(|functions| {
                functions.retained.contains(&declaration)
                    && !functions.framed.contains(&declaration)
                    && functions.recursive.contains(&sub.name)
            })
        {
            return false;
        }
        if let Some(plan) = procedural::recursion::descent(self.m, sub)
            && let Expr::Ident(counter) = plan.count
            && let Some(formal) = self.m.id(counter)
        {
            let variable = self.m.var(formal);
            if variable.float.is_some() || variable.width > 64 {
                return false;
            }
            let (_, name) = self.m.temp(
                "recursion_count",
                variable.width,
                variable.signed,
                variable.is_4state,
            );
            let save = Stmt::Assign {
                lhs: LValue::Ident(name.clone()),
                rhs: plan.count.clone(),
                nonblocking: false,
            };
            let mut body = plan.expand(name);
            body.insert(0, save);
            sub.body = body;
            return true;
        }
        let Some(std::borrow::Cow::Owned(body)) = procedural::recursion::task_body(sub, None)
        else {
            return false;
        };
        sub.body = if sub.automatic
            && sub.body.iter().any(|s| {
                matches!(
                    s,
                    Stmt::Fork {
                        join: celox_design::ForkJoin::None,
                        ..
                    }
                )
            }) {
            let [param] = sub.params.as_slice() else {
                return false;
            };
            let Some(formal) = self.m.id(&param.name) else {
                return false;
            };
            let variable = self.m.var(formal);
            let (_, name) = self.m.temp(
                "tail_input",
                variable.width,
                variable.signed,
                variable.is_4state,
            );
            let Some(body) = procedural::recursion::task_body(sub, Some(&Expr::Ident(name))) else {
                return false;
            };
            body.into_owned()
        } else {
            body
        };
        true
    }

    pub(super) fn call(
        &mut self,
        name: &str,
        args: &[Option<sv::ir::Expr>],
        arg_order: &[usize],
    ) -> Result<Option<String>, sv::AnalyzerError> {
        let (declaration, body) = self
            .m
            .subroutines
            .resolve(name)
            .ok_or_else(|| unsupported(format!("call of `{name}`")))?;
        let mut subroutine = body.as_ref().clone();
        self.m.record_call(&self.call_stack.active_calls, name);
        if args.len() > subroutine.params.len() {
            return Err(unsupported(format!(
                "function call `{name}` with too many arguments"
            )));
        }
        // A sequence needs the original heap layout until the helper
        // import runs. A writable selection also needs one frozen place
        // shared by copy-in and copy-out. An input pattern still takes
        // its value in the context of the fixed formal.
        for (param, actual) in subroutine.params.iter_mut().zip(args) {
            if param.r#type.is_dpi_sized_formal()
                && let Some(expr) = actual
                && match expr {
                    sv::ir::Expr::Ident(name) => self.m.id(name).is_some_and(|id| {
                        self.m
                            .dpi_sequence_layouts
                            .contains_key(&self.m.declared(id))
                            || param.r#type.container().is_some()
                                && !self.m.var(id).unpacked_ranges.is_empty()
                    }),
                    _ => {
                        param.direction.is_written()
                            || param.r#type.container().is_some()
                                && matches!(
                                    dpi_arrays::array_payload(expr).0,
                                    sv::ir::Expr::Select { .. }
                                )
                    }
                }
            {
                param.direction = if param.direction.is_written() {
                    sv::ir::ParamDirection::Ref
                } else {
                    sv::ir::ParamDirection::ConstRef
                };
            }
        }
        // A default that uses the object reads the receiver as the call
        // evaluated it, kept before the other arguments are evaluated
        // (IEEE 1800-2023 13.5.3).
        let receiver_kept =
            matches!(args.first(), Some(Some(_))) && subroutine.defaults_read_object(args);
        let kept_args;
        let args = match args.split_first() {
            Some((Some(receiver), rest)) if receiver_kept => {
                let this = self
                    .m
                    .id(&subroutine.params[0].name)
                    .ok_or_else(|| unsupported(format!("object of `{name}`")))?;
                let value = self.eval(receiver, None)?;
                let Err(kept) = self.kept_input(this, value, true) else {
                    unreachable!("a kept input is kept")
                };
                kept_args = std::iter::once(Some(sv::ir::Expr::Ident(kept)))
                    .chain(rest.iter().cloned())
                    .collect::<Vec<_>>();
                &kept_args[..]
            }
            _ => args,
        };
        // Evaluate every input before any formal is written: an argument may
        // read a formal of an enclosing call of another subroutine.
        let mut outputs = CallOutputs::default();
        let mut inputs = Vec::new();
        let mut references = Vec::new();
        let mut aliases = Vec::new();
        // The name of each `ref` formal's actual that is a variable.
        let mut actual_names: HashMap<String, String> = HashMap::default();
        let positions: Vec<_> = if arg_order.is_empty() {
            (0..subroutine.params.len()).collect()
        } else {
            arg_order.to_vec()
        };
        // The objects and positions that references capture come first (the
        // order of evaluation of arguments is undefined, IEEE 1800-2023
        // 13.5): keeping one in a forked activation's frame starts a new
        // resume point, which no evaluated input may span.
        for &position in &positions {
            let Some(param) = subroutine
                .params
                .get(position)
                .filter(|param| param.direction.is_reference())
            else {
                continue;
            };
            let id = self
                .m
                .id(&param.name)
                .ok_or_else(|| unsupported(format!("argument `{}`", param.source_name)))?;
            let actual = subroutine
                .actual(position, args, receiver_kept)
                .map_err(unsupported)?;
            if param.leaves.is_empty() {
                if let Some(expr) = &actual
                    && let Some((target, temp)) =
                        self.capture_dpi_reference(param, id, expr, &mut outputs)?
                {
                    actual_names.insert(param.name.clone(), temp);
                    references.push((param.name.clone(), id, target));
                    continue;
                }
                if let Some(sv::ir::Expr::Ident(actual)) = &actual {
                    actual_names.insert(param.name.clone(), actual.clone());
                }
                match self.reference(name, param, actual)? {
                    Reference::Variable(target) => {
                        references.push((param.name.clone(), id, target));
                    }
                    Reference::Alias(alias) => aliases.push(*alias),
                }
                continue;
            }
            // Each member of a formal of unpacked structure type refers to
            // the matching member of the actual, which the analyzer binds as
            // the concatenation of its members.
            let actual = if let Some(record) = actual.as_ref().and_then(PropertyRecord::from_actual)
                && !matches!(record.owner, sv::ir::Expr::Ident(_))
            {
                Some(record.read(&self.capture_handle(record.owner)?))
            } else {
                actual
            };
            let parts = match actual {
                Some(sv::ir::Expr::Concat(parts)) if parts.len() == param.leaves.len() => parts,
                _ => {
                    return Err(unsupported(format!(
                        "ref argument `{}` of `{name}`",
                        param.source_name
                    )));
                }
            };
            for (leaf, part) in param.leaves.iter().zip(parts) {
                let id = self
                    .m
                    .id(leaf)
                    .ok_or_else(|| unsupported(format!("argument `{}`", param.source_name)))?;
                let member = sv::ir::SubroutineParam {
                    name: leaf.clone(),
                    leaves: Vec::new(),
                    default: None,
                    ..param.clone()
                };
                match self.reference(name, &member, Some(part))? {
                    Reference::Variable(target) => references.push((leaf.clone(), id, target)),
                    Reference::Alias(alias) => aliases.push(*alias),
                }
            }
        }
        // An out-of-line call passes what each `ref` formal refers to as a
        // place (see `out_of_line::Place`), whose static part selects the
        // function.
        let places = self.ref_places(&subroutine, &references, &aliases, &actual_names);
        let out_of_line = if self.expand_recursive(declaration, &mut subroutine) {
            None
        } else {
            self.out_of_line_callee(
                declaration,
                name,
                &subroutine,
                args,
                places.as_deref(),
                !aliases.is_empty(),
            )?
        };
        if out_of_line.is_none()
            && self
                .call_stack
                .active_calls
                .iter()
                .any(|active| active == name)
        {
            self.m
                .record_argument_calls(&self.call_stack.active_calls, &subroutine, args);
            return Err(unsupported(format!("recursive call of `{name}`")));
        }
        if out_of_line.is_none() && self.call_stack.active_calls.len() >= MAX_CALL_DEPTH {
            return Err(unsupported("subroutine call depth limit exceeded"));
        }
        // Each inlined automatic task activation owns persistent storage, so
        // another process can enter the same task while this one is suspended.
        // Static formals/locals deliberately keep their module-wide addresses.
        // An out-of-line call keeps its automatic storage in its frame.
        let mut activation = Vec::new();
        let bindings_before = self.m.activation_bindings.len();
        let referenced = out_of_line
            .is_none()
            .then(|| procedural::subroutine_referenced_names(&subroutine));
        if out_of_line.is_none()
            && self.kernel.is_some()
            && (subroutine.is_task || self.activation.forked)
        {
            for name in &subroutine.automatic_locals {
                // A reference formal, or a member of one, has no storage of
                // its own.
                if subroutine.params.iter().any(|param| {
                    param.direction.is_reference()
                        && (&param.name == name || param.leaves.contains(name))
                }) {
                    continue;
                }
                if !self.sites.locations.enabled()
                    && referenced
                        .as_ref()
                        .is_some_and(|names| !names.contains(name))
                {
                    continue;
                }
                let original = self
                    .m
                    .id(name)
                    .ok_or_else(|| unsupported(format!("task local `{name}`")))?;
                if self.activation.forked && self.sites.locations.enabled() {
                    // One declaration in both layouts. The runtime assigns
                    // each invocation its own cell and saves inherited cells
                    // when it forks, just as for a lexical local.
                    self.open_cell(original)?;
                    continue;
                }
                let variable = self.m.var(original).clone();
                let (copy, copy_name) = self.m.temp(
                    "task_local",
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
                if let Some(width) = self.element_widths.get(&stable(original)).copied() {
                    self.element_widths.insert(stable(copy), width);
                    self.element_widths.insert(working(copy), width);
                }
                if self.sites.locations.enabled() {
                    self.sites.captures.push((self.m.declared(original), copy));
                }
                self.m.bind_name(name.clone(), copy);
                self.m
                    .activation_bindings
                    .push((name.clone(), original, Some(copy)));
                if self.activation.forked {
                    let slot = self.activation.frame_locals.len();
                    self.activation.frame_locals.push(copy);
                    self.with_kernel(|kernel| kernel.local(slot))
                        .map_err(kernel_error)?;
                }
                activation.push((name.clone(), original));
            }
        }
        // Keep earlier inputs in temporaries if a later argument or a
        // default can suspend and discard the caller's registers.
        let last_suspension = positions.iter().rposition(|&position| {
            subroutine.params.get(position).is_some_and(|param| {
                param.direction.is_read()
                    && !param.direction.is_reference()
                    && subroutine
                        .actual(position, args, receiver_kept)
                        .ok()
                        .flatten()
                        .is_some_and(|actual| self.m.argument_may_suspend(&actual))
            })
        });
        // An out-of-line call passes the arguments it omits for the unit to
        // evaluate their defaults (see `out_of_line::Function::omitted`).
        let omitted = out_of_line.and_then(|index| {
            self.m
                .out_of_line()
                .and_then(|functions| functions.functions[index].omitted.clone())
        });
        let mut omitted_bits = 0u64;
        for (index, position) in positions.into_iter().enumerate() {
            let keep = last_suspension.is_some_and(|last| index < last);
            let param = subroutine
                .params
                .get(position)
                .ok_or_else(|| unsupported(format!("argument position of `{name}`")))?;
            if param.direction.is_reference() {
                continue;
            }
            if let Some((_, defaulted)) = &omitted
                && defaulted.contains(&position)
                && matches!(args.get(position), None | Some(None))
            {
                omitted_bits |= 1 << position;
                continue;
            }
            let id = self
                .m
                .id(&param.name)
                .ok_or_else(|| unsupported(format!("argument `{}`", param.source_name)))?;
            let mut actual = subroutine
                .actual(position, args, receiver_kept)
                .map_err(unsupported)?;
            // A value-result formal and its caller have separate queue elements
            // (IEEE 1800-2023 7.10.3 and 13.5). Preserve element references
            // on neither copy, including when the callee leaves the queue alone.
            if param.direction.is_written() {
                self.capture_call_output(name, param, id, out_of_line, &mut actual, &mut outputs)?;
            }
            if param.direction.is_read() {
                let actual = actual.ok_or_else(|| {
                    unsupported(format!(
                        "missing argument `{}` of `{name}`",
                        param.source_name
                    ))
                })?;
                let actual = if !param.leaves.is_empty()
                    && !param.r#type.is_dpi_scalar_output()
                    && let Some(record) = PropertyRecord::from_actual(&actual)
                    && !matches!(record.owner, sv::ir::Expr::Ident(_))
                {
                    record.read(&self.capture_handle(record.owner)?)
                } else {
                    actual
                };
                let actual = if param.direction.is_written() {
                    procedural::argument_value(param, actual)
                } else {
                    actual
                };
                if out_of_line.is_none()
                    && !param.direction.is_written()
                    && param.leaves.is_empty()
                    && (!subroutine.class_member || position > 0)
                    && subroutine.automatic_locals.contains(&param.name)
                    && self.m.is_hidden(id)
                    && referenced
                        .as_ref()
                        .is_some_and(|names| !names.contains(&param.name))
                    && !procedural::expr_calls(&actual, &mut |_| true)
                    && tagged_actual_guards(&actual).is_empty()
                {
                    continue;
                }
                let actual = self.string_conversion(id, actual);
                let defaulted = matches!(args.get(position), None | Some(None));
                let actual = if self.m.calls(&actual) {
                    if defaulted {
                        if self
                            .call_stack
                            .binding_defaults
                            .iter()
                            .any(|active| active == name)
                        {
                            return Err(unsupported(format!("recursive call of `{name}`")));
                        }
                        self.call_stack.binding_defaults.push(name.to_string());
                    }
                    let hoisted = self.hoist(&actual);
                    if defaulted {
                        self.call_stack.binding_defaults.pop();
                    }
                    hoisted?
                } else {
                    actual
                };
                let width = self.m.var(id).width;
                let signed = self.expr_signed(&actual);
                // Only scalar arguments undergo numeric conversion. In an
                // unpacked array the precision describes each element and
                // the whole value already holds their IEEE 754 payloads,
                // even when the actual selects a row of another array.
                let formal = self.m.var(id);
                let (from, to) = if formal.array_dims.is_empty() {
                    (
                        floating::precision(&actual, self.m.variables, self.m.name_to_id),
                        formal.float,
                    )
                } else {
                    (None, None)
                };
                let mut arena = SLTNodeArena::new();
                let node = self.expr_slt(
                    &actual,
                    if from.is_some() || to.is_some() {
                        None
                    } else {
                        Some((width, signed))
                    },
                    &mut arena,
                )?;
                let node = floating::convert(
                    &mut arena,
                    node,
                    from,
                    to,
                    width,
                    if from.is_none() {
                        signed
                    } else {
                        self.m.var(id).signed
                    },
                    true,
                )
                .ok_or_else(|| unsupported("real argument conversion"))?;
                let mut node =
                    coerce_node_width(&mut arena, node, Some(width), signed).map_err(slt_error)?;
                if !self.m.var(id).is_4state {
                    node = arena
                        .alloc(SLTNode::Unary(UnaryOp::ToTwoState, node))
                        .map_err(slt_error)?;
                }
                let value = self.lower_slt(&arena, node)?;
                inputs.push((id, self.kept_input(id, value, keep)));
            } else if !subroutine.persistent_locals.contains(&param.name)
                && (out_of_line.is_some()
                    || self.kernel.is_none()
                    || !subroutine.is_task
                    || subroutine.automatic_locals.contains(&param.name))
            {
                let value = self.default_reg(id);
                inputs.push((id, self.kept_input(id, value, keep)));
            }
        }
        if let (Some(index), Some((slot, _))) = (out_of_line, &omitted) {
            let functions = self.m.out_of_line().expect("calling out of line");
            let id = functions.functions[index].slots[*slot].id;
            let bits = self.b.alloc_bit(64, false);
            self.b
                .emit(SIRInstruction::Imm(bits, SIRValue::new(omitted_bits)));
            inputs.push((id, Ok(bits)));
        }
        // The dynamic parts of the places pass through the frame: the
        // handle of a property, the positions of an element, and the value
        // of an automatic of the calling unit, which also comes back.
        if let (Some(index), Some(places)) = (out_of_line, &places) {
            let functions = self.m.out_of_line().expect("calling out of line");
            let function = &functions.functions[index];
            let slots: Vec<Vec<SourceVarId>> = function
                .places
                .iter()
                .map(|own| own.iter().map(|&slot| function.slots[slot].id).collect())
                .collect();
            for (place, ids) in places.iter().zip(slots) {
                use super::super::out_of_line::Place;
                match place {
                    Place::Variable(_) => {}
                    Place::Property { handle, .. } => inputs.push((ids[0], Err(handle.clone()))),
                    Place::Element { positions, .. } => {
                        for (&id, position) in ids.iter().zip(positions) {
                            inputs.push((id, Err(position.clone())));
                        }
                    }
                    Place::Frame { id, name } => {
                        inputs.push((ids[0], Err(name.clone())));
                        outputs.copies.push((ids[0], *id));
                    }
                }
            }
        }
        let called = match out_of_line {
            Some(index) => Some(self.call_out_of_line(
                index,
                declaration,
                &subroutine,
                inputs,
                &outputs.copies,
            )?),
            None => {
                for (id, value) in inputs {
                    let value = match value {
                        Ok(value) => value,
                        Err(name) => self.eval(&sv::ir::Expr::Ident(name), None)?,
                    };
                    let width = self.m.var(id).width;
                    let offset = sv_memory_offset(self.m.var(id), 0, width);
                    self.store(id, offset, width, value);
                }
                // The body names each reference formal's actual itself, so its reads
                // and writes are those of the actual, also across suspensions of a
                // task and through any other name of it (IEEE 1800-2023 13.5.2).
                let prior = self.m.activation_bindings.len();
                for (formal, _, target) in &references {
                    self.m.bind_reference(formal, *target);
                }
                if let Some(return_var) = &subroutine.return_var {
                    let id = self
                        .m
                        .id(return_var)
                        .ok_or_else(|| unsupported(format!("result of `{name}`")))?;
                    if !subroutine.persistent_locals.contains(return_var) {
                        self.init_default(id);
                    }
                }
                let return_block = self.b.new_block();
                self.scope.functions.push(FunctionBlocks {
                    return_block,
                    return_var: subroutine.return_var.clone(),
                    loop_depth: self.scope.loops.len(),
                    block_depth: self.scope.blocks.len(),
                });
                let mut body = std::mem::take(&mut subroutine.body);
                let (constants, parameter_types) = (self.m.constants, self.m.parameter_types);
                let constant = |position: &sv::ir::ConstExpr| {
                    sv::typecheck::eval_const_expr_with_types(position, constants, parameter_types)
                };
                self.split_property_concats(&mut body, &aliases);
                for alias in &aliases {
                    body = alias
                        .rewrite(body, &constant, &mut |field| Some(self.part_scratch(field)))?;
                }
                // A fork of a body inlined into a unit shares variables as
                // the unit's own body does.
                let mut copy_out = Vec::new();
                let (body, shared) = self.share_forked(&subroutine, body, &mut copy_out)?;
                let body = if self.kernel.is_none()
                    && self.frame.is_none()
                    && !self.staged_nbas.is_empty()
                {
                    nba_stage::stage_inlined_nonblocking(&body, &self.staged_nbas, self.m)
                } else {
                    body
                };
                let built = self.b.built();
                self.call_stack.active_calls.push(name.to_string());
                let parent = self.sites.locations.enter(&body);
                // The call is hoisted before its enclosing expression. Its
                // own statements may publish shared writes just like those
                // in a task. Restore the caller's depth before copy-out.
                let implicit = std::mem::take(&mut self.observation.implicit_write_depth);
                let falls = self.exec_block(&body);
                self.observation.implicit_write_depth = implicit;
                self.sites.locations.leave(parent, declaration);
                self.call_stack
                    .shared_boxes
                    .truncate(self.call_stack.shared_boxes.len() - shared);
                self.call_stack.active_calls.pop();
                let after = self.b.built();
                self.m.expanded_call(
                    name,
                    super::super::recursion::Expansion {
                        instructions: after.instructions - built.instructions,
                        blocks: after.blocks - built.blocks,
                        nodes: 0,
                    },
                );
                self.scope.functions.pop();
                self.m.activation_bindings.truncate(prior);
                for (formal, original, _) in references {
                    self.m.bind_name(formal, original);
                }
                if falls? {
                    self.jump(return_block);
                }
                self.b.switch_to_block(return_block);
                self.exec_block(&copy_out)?;
                None
            }
        };
        for (value, target, guards, concat) in outputs.targets {
            self.check_tagged_guards(&guards)?;
            let value = self.hoist(&value)?;
            if concat {
                self.assign_concat(&target.parts, &value)?;
            } else {
                self.write_system_actual(&target, &value)?;
            }
            self.observe_assignment(&target.parts)?;
        }
        for (value, actual) in outputs.places {
            let value = self.hoist(&value)?;
            let (captured, _, _) = if let Some(record) =
                PropertyRecord::from_actual(&actual).or_else(|| PropertyRecord::from_array(&actual))
            {
                self.capture_record_property(record)?
            } else if fixed_slice(&actual) {
                // An ordinary formal computes the destination at copy-out.
                self.capture_dpi_array_actual(&sv::ir::Expr::Concat(vec![actual]))?
            } else if scalar_selection(&actual).1.is_some() {
                self.capture_scalar_actual(&actual, false)?
            } else {
                self.capture_system_actual(&actual)?
            };
            self.write_system_actual(&captured, &value)?;
        }
        for store in outputs.properties {
            self.exec_block(&[store])?;
        }
        let result = match called {
            Some(result) => result,
            None => subroutine.return_var.as_ref().map(|name| {
                if activation.iter().any(|(local, _)| local == name) {
                    self.m.var(self.m.id(name).unwrap()).path[0].clone()
                } else {
                    name.clone()
                }
            }),
        };
        for (name, original) in activation {
            self.m.bind_name(name, original);
        }
        self.m.activation_bindings.truncate(bindings_before);
        Ok(result)
    }

    /// Bind a DPI array to its copy-in temporary and remember any
    /// copy-out. Keep selection and permutation temporaries off the
    /// recursive call stack while lowering the body of a nested import.
    fn capture_dpi_reference(
        &mut self,
        param: &sv::ir::SubroutineParam,
        id: SourceVarId,
        expr: &sv::ir::Expr,
        outputs: &mut CallOutputs,
    ) -> Result<Option<(SourceVarId, String)>, sv::AnalyzerError> {
        use sv::ir::{Expr, LValue};
        if let Expr::Ident(actual) = expr
            && self.m.id(actual).is_some()
        {
            let Some(copy) = self.dpi_sequence_copy(param, actual)? else {
                return Ok(None);
            };
            outputs.targets.push((
                copy.output,
                SystemActual::variables(vec![LValue::Ident(actual.clone())]),
                Vec::new(),
                false,
            ));
            return Ok(Some((copy.id, copy.name)));
        }
        let sized = param.r#type.is_dpi_sized_formal().then_some(id);
        let Some(rank) = param.r#type.dpi_open_rank().or_else(|| {
            sized.map(|_| {
                // A fixed array of records may be a heap handle. Its
                // dimensions still belong to the wrapper's formal. Rank
                // zero would bypass capture of the property layout.
                param
                    .r#type
                    .container()
                    .and_then(sv::ast::Type::fixed_sequence_type)
                    .map_or_else(
                        || param.r#type.unpacked_ranges().len(),
                        |ty| ty.unpacked_ranges().len(),
                    )
            })
        }) else {
            return Ok(None);
        };
        let (mut read, target) = if param.direction.is_written() {
            let (target, read, guards) = self.capture_dpi_array_actual(expr)?;
            (read, Some((target, guards)))
        } else {
            (expr.clone(), None)
        };
        self.record_array_read(expr, &mut read)?;
        // A stored formal is only a handle. The selected bits need
        // the actual's dimensions until the helper applies the fixed
        // bounds from its own signature (7.7, H.7.6).
        let flat = sized.filter(|_| param.r#type.container().is_none());
        let value = self.selected_dpi_array_value(rank, expr, &read, flat)?;
        let Expr::Ident(temp) = &value else {
            unreachable!()
        };
        let binding = (self.m.id(temp).unwrap(), temp.clone());
        if let Some((target, guards)) = target {
            let (_, value) = slice_output(expr, value);
            outputs.targets.push((value, target, guards, false));
        }
        Ok(Some(binding))
    }

    /// Prepare copy-out before lowering the body. Keep the temporary
    /// selection expressions off the stack of nested inlined calls.
    fn capture_call_output(
        &mut self,
        name: &str,
        param: &sv::ir::SubroutineParam,
        id: SourceVarId,
        out_of_line: Option<usize>,
        actual: &mut Option<sv::ir::Expr>,
        outputs: &mut CallOutputs,
    ) -> Result<(), sv::AnalyzerError> {
        let reference = actual
            .as_ref()
            .ok_or_else(|| unsupported("missing output argument"))?;
        // An out-of-line call copies a formal of its frame back from
        // a temporary of the caller.
        let declared = self.m.declared(id);
        let formal = match out_of_line {
            Some(index)
                if self.m.out_of_line().is_some_and(|functions| {
                    functions.functions[index].slot(declared).is_some()
                }) =>
            {
                let (temp, name) = self.call_result_temp(id);
                outputs.copies.push((id, temp));
                name
            }
            _ => param.name.clone(),
        };
        // Ordinary SV calls locate a property or element when assigning
        // the returned value (IEEE 1800-2023 13.5). A generated DPI
        // wrapper must use the same selection as a direct import,
        // including when its inout value is read before a callback.
        let value = procedural::argument_value(param, sv::ir::Expr::Ident(formal.clone()));
        let (reference, value) = slice_output(reference, value);
        let record = super::process::unboxed_element(reference).is_some();
        if let Some(property) = PropertyRecord::from_output(param, reference) {
            if param.r#type.is_dpi_scalar_output() {
                let (target, read, guards) = self.capture_record_property(property)?;
                outputs.targets.push((value, target, guards, false));
                *actual = Some(read);
            } else {
                outputs.places.push((value, reference.clone()));
            }
        } else if param.r#type.is_dpi_scalar_output() && (param.leaves.is_empty() || record) {
            let (target, read, guards) =
                self.capture_scalar_actual(reference, param.direction.is_read())?;
            outputs.targets.push((value, target, guards, false));
            *actual = Some(read);
        } else if record
            || reference.virtual_member_read().is_some()
            || place_actual(reference)
            || fixed_slice(reference)
            || scalar_selection(reference).1.is_some()
        {
            outputs.places.push((value, reference.clone()));
        } else if let Some(store) = forwarded_property(reference, value.clone()) {
            outputs.properties.push(store);
        } else if let Some(stores) = forwarded_members(reference, &formal) {
            outputs.properties.extend(stores);
        } else {
            let lvalues = self.argument_lvalues(reference).ok_or_else(|| {
                unsupported(format!(
                    "output argument `{}` of `{name}`",
                    param.source_name
                ))
            })?;
            let guards = tagged_actual_guards(reference);
            self.check_tagged_guards(&guards)?;
            // The members of an unpacked structure take the formal's
            // bits, even a single string or handle member.
            let concat = matches!(reference, sv::ir::Expr::Concat(_));
            outputs
                .targets
                .push((value, SystemActual::variables(lvalues), guards, concat));
        }
        Ok(())
    }

    /// Rewrite each assignment in `body` to a concatenation that has members
    /// of a structure reference formal bound to a class property, which
    /// [`references::Alias::rewrite`] stores one property at a time: the
    /// concatenation writes temporaries in their place, so every position
    /// of its other parts is taken before any write, and each property is
    /// then stored from its temporary.
    pub(super) fn split_property_concats(
        &mut self,
        body: &mut [sv::ir::Stmt],
        aliases: &[references::Alias],
    ) {
        let properties: HashMap<_, _> = aliases
            .iter()
            .filter_map(|alias| match &alias.target {
                references::Target::Property { field, .. }
                | references::Target::RecordArray { bits: field, .. } => {
                    Some((alias.formal.as_str(), field))
                }
                references::Target::QueueRow { .. } | references::Target::Element { .. } => None,
            })
            .collect();
        if properties.is_empty() {
            return;
        }
        for stmt in body {
            stmt.walk_mut(&mut |stmt| {
                let sv::ir::Stmt::AssignConcat {
                    parts, nonblocking, ..
                } = stmt
                else {
                    return;
                };
                let nonblocking = *nonblocking;
                let mut stores = Vec::new();
                for part in parts.iter_mut() {
                    // A select still needs the property's read-modify-write.
                    let sv::ir::LValue::Ident(formal) = part else {
                        continue;
                    };
                    let Some(field) = properties.get(formal.as_str()) else {
                        continue;
                    };
                    let (id, temp) = self.m.temp(
                        "ref_member",
                        field.width as usize,
                        field.signed,
                        self.m.four_state && field.four_state,
                    );
                    // The concatenation writes a raw slice. Its later whole-field
                    // store reads that slice at the member's declared precision.
                    self.m.variables.get_mut(&id).unwrap().float = floating::field_precision(field);
                    let member = std::mem::replace(part, sv::ir::LValue::Ident(temp.clone()));
                    stores.push(sv::ir::Stmt::Assign {
                        lhs: member,
                        rhs: sv::ir::Expr::Ident(temp),
                        nonblocking,
                    });
                }
                if stores.is_empty() {
                    return;
                }
                let assignment = std::mem::replace(stmt, sv::ir::Stmt::Break);
                stores.insert(0, assignment);
                *stmt = sv::ir::Stmt::If {
                    condition: sv::ir::Expr::Literal("1'b1".into()),
                    then_body: stores,
                    else_body: Vec::new(),
                };
            });
        }
    }

    fn argument_lvalues(&self, actual: &sv::ir::Expr) -> Option<Vec<sv::ir::LValue>> {
        floating::array_target(actual, self.m.variables, self.m.name_to_id)
            .map(|target| vec![target])
            .or_else(|| lvalue_from_expr(actual))
    }

    /// What reference formal `param` of `name` refers to for a call with
    /// `actual`. The object of a property is evaluated here, at the call.
    pub(super) fn reference(
        &mut self,
        name: &str,
        param: &sv::ir::SubroutineParam,
        actual: Option<sv::ir::Expr>,
    ) -> Result<Reference, sv::AnalyzerError> {
        let mut actual = actual.map(into_element_place);
        let array = actual.as_mut().and_then(references::take_array);
        match actual {
            Some(sv::ir::Expr::Ident(actual)) => self
                .m
                .id(&actual)
                .map(Reference::Variable)
                .ok_or_else(|| unsupported(format!("reference to `{actual}`"))),
            Some(sv::ir::Expr::Call {
                callee: sv::ir::Callee::Object(ref object),
                args,
                ..
            }) if let sv::ir::ObjectOp::Container { op, layout } = &**object
                && matches!(op, sv::ir::ContainerOp::Get | sv::ir::ContainerOp::RefValue) =>
            {
                let [Some(queue), Some(index)] = args.as_slice() else {
                    return Err(unsupported("queue element reference receiver"));
                };
                // The interpreter records these slots in evaluation order
                // under the reference formal (direct_process::tasks::capture_alias).
                // A suspended call may need both the property owner and
                // the selected row position or live element cell.
                let formal = self
                    .sites
                    .locations
                    .enabled()
                    .then(|| self.m.id(&param.name).expect("a formal"));
                // Capture the object before evaluating the index. Ref writes
                // follow the original property even if the caller rebinds it.
                let queue = match queue {
                    sv::ir::Expr::Call {
                        callee: sv::ir::Callee::Object(op),
                        args,
                        ..
                    } if matches!(op.as_ref(), sv::ir::ObjectOp::Load(_)) => {
                        let [Some(owner)] = args.as_slice() else {
                            return Err(unsupported("array property reference receiver"));
                        };
                        let mut slots = Vec::new();
                        let owner =
                            self.capture_request_handle(owner, formal.map(|_| &mut slots))?;
                        if let Some(formal) = formal {
                            for slot in slots {
                                self.sites.locations.reference(formal, slot);
                            }
                        }
                        sv::ir::Expr::Call {
                            callee: sv::ir::Callee::Object(op.clone()),
                            args: vec![Some(owner)],
                            arg_order: Vec::new(),
                        }
                    }
                    sv::ir::Expr::Ident(_) => queue.clone(),
                    sv::ir::Expr::Call {
                        callee: sv::ir::Callee::Object(op),
                        ..
                    } if matches!(
                        op.as_ref(),
                        sv::ir::ObjectOp::Container {
                            op: sv::ir::ContainerOp::RefValue | sv::ir::ContainerOp::Get,
                            ..
                        }
                    ) =>
                    {
                        queue.clone()
                    }
                    _ => return Err(unsupported("array element reference receiver")),
                };
                // Both fixed and dynamic arrays use Dynamic storage. Only
                // a fixed row stays at its position on whole-array assignment.
                // A dynamic row needs a reference cell like any other element.
                if *op == sv::ir::ContainerOp::Get
                    && matches!(layout.kind, sv::ir::ContainerKind::Dynamic)
                    && param
                        .r#type
                        .container()
                        .and_then(|ty| ty.queue_layout())
                        .is_some()
                    && fixed_row_position(index)
                {
                    let (id, captured_index) = self.request_temp(
                        ROW_INDEX_TEMP,
                        64,
                        true,
                        false,
                        celox_design::ValueKind::Bits,
                    )?;
                    if let Some(formal) = formal {
                        self.sites.locations.reference(formal, id);
                    }
                    let position = self.integer_of_width(index, 64, true)?;
                    self.store(id, SIROffset::Static(0), 64, position);
                    return Ok(Reference::Alias(Box::new(references::Alias {
                        formal: param.name.clone(),
                        source_name: param.source_name.clone(),
                        target: references::Target::QueueRow {
                            array: Box::new(queue),
                            index: captured_index,
                            layout: Box::new(layout.clone()),
                        },
                    })));
                }
                let handle = if *op == sv::ir::ContainerOp::Get {
                    let cell = self.capture_element_cell(&queue, index, layout)?;
                    if let Some(formal) = formal {
                        let slot = self.m.id(&cell).expect("a captured element");
                        self.sites.locations.reference(formal, slot);
                    }
                    cell
                } else if let sv::ir::Expr::Ident(cell) = index {
                    cell.clone()
                } else {
                    return Err(unsupported("forwarded queue element reference"));
                };
                Ok(Reference::Alias(Box::new(references::Alias {
                    formal: param.name.clone(),
                    source_name: param.source_name.clone(),
                    target: references::Target::Property {
                        handle,
                        field: super::containers::cell_field(layout),
                        array_precision: None,
                        queue: Some((Box::new(queue), Box::new(layout.clone()))),
                    },
                })))
            }
            Some(sv::ir::Expr::Call {
                callee: sv::ir::Callee::Object(op),
                args,
                ..
            }) if matches!(*op, sv::ir::ObjectOp::Load(_)) => {
                let sv::ir::ObjectOp::Load(field) = *op else {
                    unreachable!()
                };
                let [Some(object)] = args.as_slice() else {
                    return Err(unsupported("class property receiver"));
                };
                let handle_name = if let Some(handle) = self.fork_box(object) {
                    handle.to_string()
                } else {
                    let (handle, handle_name) =
                        self.m.temp(references::OBJECT_TEMP, 32, false, false);
                    self.m.variables.get_mut(&handle).unwrap().value_kind =
                        celox_design::ValueKind::ObjRef;
                    // The receiver itself is a value private to this call.
                    // A staged kernel inherits the captured value in its frame.
                    if self.sites.locations.enabled() {
                        let formal = self.m.id(&param.name).expect("a formal");
                        self.sites.locations.reference(formal, handle);
                    } else if self.activation.forked {
                        let slot = self.activation.frame_locals.len();
                        self.activation.frame_locals.push(handle);
                        self.with_kernel(|kernel| kernel.local(slot))
                            .map_err(kernel_error)?;
                    }
                    let object = self.handle(object)?;
                    self.store(handle, SIROffset::Static(0), 32, object);
                    handle_name
                };
                Ok(Reference::Alias(Box::new(references::Alias {
                    formal: param.name.clone(),
                    source_name: param.source_name.clone(),
                    target: references::Target::property(
                        handle_name,
                        field,
                        self.m
                            .id(&param.name)
                            .and_then(|id| floating::array_precision(self.m.var(id))),
                        array,
                    ),
                })))
            }
            // An element of a fixed-size unpacked array, which the analyzer
            // has checked: its index is evaluated at the call.
            Some(actual @ sv::ir::Expr::Select { .. }) => {
                let signed = self.expr_signed(&actual);
                let element = match self.argument_lvalues(&actual).as_deref() {
                    Some([element @ sv::ir::LValue::Select { .. }]) => element.clone(),
                    _ => {
                        return Err(unsupported(format!(
                            "ref argument `{}` of `{name}`",
                            param.source_name
                        )));
                    }
                };
                let formal = self.m.id(&param.name).expect("a formal");
                let width = self.m.var(formal).width;
                let element = self.hoist_lvalue(&element)?;
                let element = if self.sites.locations.enabled()
                    && let sv::ir::LValue::Select { name, lsb, .. } = &element
                {
                    let index = references::element_index(
                        lsb,
                        width,
                        self.m.constants,
                        self.m.parameter_types,
                    );
                    let offset = expr_from_const_expr_with_calls(&index, true)
                        .ok_or_else(|| unsupported("reference element position"))?;
                    let value = self.eval(&offset, None)?;
                    let bits = self.b.register(&value).width();
                    let (slot, position) = self.m.temp("ref_position", bits, false, true);
                    self.store(slot, SIROffset::Static(0), bits, value);
                    self.sites.locations.reference(formal, slot);
                    references::frozen_element(name.clone(), position, self.m.var(formal))
                } else {
                    self.activation.frame_positions = true;
                    let frozen = self.freeze_lvalue(element);
                    self.activation.frame_positions = false;
                    frozen?
                };
                let total = self
                    .m
                    .var(self.m.id(element.name()).expect("an array"))
                    .width;
                Ok(Reference::Alias(Box::new(references::Alias {
                    formal: param.name.clone(),
                    source_name: param.source_name.clone(),
                    target: references::Target::Element {
                        element: Box::new(element),
                        signed,
                        width,
                        total,
                    },
                })))
            }
            Some(_) => Err(unsupported(format!(
                "ref argument `{}` of `{name}` bound to a structure member",
                param.source_name
            ))),
            None => Err(unsupported(format!(
                "missing argument `{}` of `{name}`",
                param.source_name
            ))),
        }
    }
}

const ROW_INDEX_TEMP: &str = "ref_row_index";

/// Fixed array subscripts carry the declared range in `Position`. A
/// forwarded row already has its position in the first call's temporary.
pub(in crate::lowering) fn fixed_row_position(index: &sv::ir::Expr) -> bool {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    match index {
        Expr::Call {
            callee: Callee::Object(op),
            ..
        } => matches!(
            op.as_ref(),
            ObjectOp::Container {
                op: ContainerOp::Position { .. },
                ..
            }
        ),
        Expr::Ident(name) => name
            .strip_prefix(ROW_INDEX_TEMP)
            .is_some_and(|rest| rest.starts_with('@')),
        _ => false,
    }
}

/// What a reference formal names during an inlined call.
pub(super) enum Reference {
    Variable(SourceVarId),
    Alias(Box<references::Alias>),
}

/// Whether output actual `actual` is a place that the analyzer bound: a
/// class property, a select of one, or a container element, under the
/// checks of the tags its selection crosses (see `capture_place_actual`).
/// A property of the object of a reference formal is forwarded instead.
pub(super) fn place_actual(actual: &sv::ir::Expr) -> bool {
    use sv::ir::{Callee, ContainerOp, Expr, ObjectOp};
    let mut place = actual;
    while let Expr::Call {
        callee: Callee::Checked { .. },
        args,
        ..
    } = place
        && let [Some(_), Some(value)] = args.as_slice()
    {
        place = value;
    }
    if row_place(place).is_some() || super::process::record_member(place).is_some() {
        return true;
    }
    let storage = element_place(place);
    // The decoded element can name a captured property or a member of
    // an unboxed record. Both are written back through their owner.
    if matches!(storage, Expr::Select { .. }) && matches!(place, Expr::Call { .. }) {
        return true;
    }
    place = storage;
    if let Expr::Select { expr, .. } = place {
        place = expr;
    }
    match place {
        Expr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } => match (&**op, args.as_slice()) {
            (ObjectOp::Load(_), [Some(Expr::Ident(handle))])
                if handle.starts_with(references::OBJECT_TEMP) =>
            {
                false
            }
            (ObjectOp::Load(_), [Some(_)]) => true,
            (
                ObjectOp::Container {
                    op: ContainerOp::Get,
                    ..
                },
                [Some(_), Some(_)],
            ) => true,
            _ => false,
        },
        _ => false,
    }
}

/// The store of `value` into the property that `actual` reads through a
/// hidden variable holding its object for the whole call (see
/// [`references::holds_object_for_calls`]): a property of the object of a
/// reference formal, or the box of a variable a fork shares.
pub(super) fn forwarded_property(
    actual: &sv::ir::Expr,
    value: sv::ir::Expr,
) -> Option<sv::ir::Stmt> {
    let sv::ir::Expr::Call {
        callee: sv::ir::Callee::Object(op),
        args,
        ..
    } = actual
    else {
        return None;
    };
    if let sv::ir::ObjectOp::Container {
        op: sv::ir::ContainerOp::RefValue,
        layout,
    } = &**op
    {
        let mut args = args.clone();
        args.push(Some(value));
        return Some(sv::ir::Stmt::Eval(sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Container {
                op: sv::ir::ContainerOp::RefStore,
                layout: layout.clone(),
            })),
            args,
            arg_order: Vec::new(),
        }));
    }
    let (sv::ir::ObjectOp::Load(field), [Some(sv::ir::Expr::Ident(handle))]) =
        (&**op, args.as_slice())
    else {
        return None;
    };
    references::holds_object_for_calls(handle).then(|| {
        sv::ir::Stmt::Eval(sv::ir::Expr::Call {
            callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Store(*field))),
            args: vec![Some(sv::ir::Expr::Ident(handle.clone())), Some(value)],
            arg_order: Vec::new(),
        })
    })
}

/// The stores that copy the members of formal `formal` of unpacked
/// structure type back into the class properties that `actual`, the members
/// of a structure reference formal bound to a property, read.
pub(super) fn forwarded_members(actual: &sv::ir::Expr, formal: &str) -> Option<Vec<sv::ir::Stmt>> {
    let sv::ir::Expr::Concat(parts) = actual else {
        return None;
    };
    let fields = parts
        .iter()
        .map(|part| super::process::property_load(part).map(|(_, field)| field))
        .collect::<Option<Vec<_>>>()?;
    let mut lsb = fields
        .iter()
        .map(|field| field.width as usize)
        .sum::<usize>();
    parts
        .iter()
        .zip(fields)
        .map(|(part, field)| {
            let width = field.width as usize;
            lsb -= width;
            let value = property_member(&sv::ir::Expr::Ident(formal.to_owned()), lsb, &field);
            forwarded_property(part, value)
        })
        .collect()
}
