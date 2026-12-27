//! Functions and class methods run within one process activation.
//! Bind the body once per instance and evaluate actual arguments at the call.
use super::*;
use celox_frontend_core::direct::{
    ContainerMethod, Function, FunctionStep as Step, Input, Invocation, LoopTest,
};
use sv::ir::{ParamDirection, Subroutine};

struct Effects {
    // External effects covered by an earlier full assignment in the caller.
    // Recheck these on every use of a cached function body.
    owned: Vec<usize>,
    observable: bool,
    random: Option<bool>,
    signed_random: bool,
    dependencies: Vec<Expr>,
}

/// Determine whether a void function can settle with its caller.
/// Tasks and calls with observable arguments need their own activation.
pub(super) fn combinational_call(
    module: &sv::ir::Module,
    name: &str,
    args: &[Option<SourceExpr>],
    standalone: bool,
) -> bool {
    use ParamDirection::{Inout, Input, Output};
    let Some(sub) = module.subroutines().iter().find(|s| s.name == name) else {
        return false;
    };
    if sub.is_task
        || sub.class_member
        || !sub.automatic
        || sub.return_var.is_some()
        || !sub.persistent_locals.is_empty()
        || sub.params.len() != args.len()
        || !sub.params.iter().zip(args).all(|(p, arg)| {
            matches!(p.direction, Input | Output | Inout)
                && match arg {
                    Some(SourceExpr::Ident(_)) => true,
                    Some(SourceExpr::Literal(_)) => p.direction == Input,
                    // The analyzer passes an unpacked record as its leaves.
                    Some(SourceExpr::Concat(parts)) => {
                        parts.iter().all(|e| matches!(e, SourceExpr::Ident(_)))
                    }
                    _ => false,
                }
        })
        || !procedural::ProcModule::is_pure(&sub.body)
    {
        return false;
    }
    let mut writes = HashSet::default();
    procedural::written_names(&sub.body, &mut writes);
    if sub
        .params
        .iter()
        .any(|p| matches!(p.direction, Output | Inout))
    {
        // Only the copy-outs can be visible outside this call.
        return writes
            .iter()
            .all(|name| sub.automatic_locals.contains(name));
    }
    // A standalone call that unconditionally drives each destination
    // once is equivalent to the corresponding always_comb assignments.
    // Queuing it for later can miss a pulse between two blocking writes.
    // Exclude feedback through either a formal or a captured signal.
    let written = |name: &str| writes.contains(name);
    standalone
        && !writes.is_empty()
        && writes.len() == sub.body.len()
        && !args.iter().flatten().any(|arg| arg.reads_any(&written))
        && sub.body.iter().all(|stmt| {
            matches!(stmt,
                SourceStmt::Assign {
                    lhs: sv::ir::LValue::Ident(name),
                    rhs,
                    nonblocking: false,
                    ..
                } if !sub.automatic_locals.contains(name) && !rhs.reads_any(&written)
            )
        })
}

#[derive(Default)]
pub(super) struct Calls {
    pub(super) functions: HashMap<usize, Function>,
    pub(super) nullary: HashMap<String, usize>,
    // Include draws made in nested calls when binding another caller.
    effects: HashMap<usize, Effects>,
    active: Vec<usize>,
    // Argument binding precedes the call body, so body recursion checks
    // alone cannot detect a cycle through omitted arguments.
    defaults: Vec<(usize, usize, bool)>,
    pub(super) writes: Vec<usize>,
    // A copy-out into a variable already fully assigned in this block
    // changes neither its driver nor the block's input dependencies.
    pub(super) initialized: Vec<usize>,
    pub(super) in_index: bool,
    // Whole stores preceding the current statement also dominate reports
    // in its branches. Keep these separate from index evaluation, where
    // the enclosing expression can repeat a selector.
    report_stores: Vec<usize>,
    pub(super) in_report: bool,
    pub(super) index_values: HashMap<SourceVarId, Expr>,
    pub(super) continuous: bool,
    pub(super) observable: bool,
    // A retained result in a continuous driver must not be shared
    // with another call site, including clocked and timed callers.
    retained: HashSet<usize>,
}

pub(in crate::lowering) struct Arguments {
    pub(in crate::lowering) inputs: Vec<SourceStmt>,
    pub(in crate::lowering) outputs: Vec<SourceStmt>,
    /// Work at copy-out, indexed by the number of preceding output statements.
    pub(in crate::lowering) deferred: Vec<(usize, DeferredOutput)>,
    /// Formal position and input statement index, in argument order.
    defaults: Vec<(usize, usize)>,
    pub(in crate::lowering) refs: HashMap<String, String>,
    /// Number of input assignments preceding each captured actual.
    pub(in crate::lowering) captures: Vec<(usize, String, SourceExpr)>,
}

pub(in crate::lowering) enum DeferredOutput {
    Element(Box<(SourceExpr, SourceExpr)>),
    /// Resolve this member selection before loading the enclosing record.
    Member(Box<[SourceStmt; 3]>),
}

/// The callee result is saved before restoring its caller. Scratch slots
/// hold the current destination record and its indices during copy-out.
pub(in crate::lowering) enum CopySlot<'a> {
    Result(&'a str),
    Receiver,
    Scratch { width: usize, signed: bool },
}

impl Arguments {
    /// Remove the caller's default expressions, preserving each automatic
    /// formal's local cell. The callee evaluates only the omitted defaults.
    pub(in crate::lowering) fn omit_inputs(&mut self, positions: &[usize]) -> u64 {
        let mut bits = 0u64;
        for (position, i) in self.defaults.drain(..).rev() {
            if positions.contains(&position) {
                bits |= 1 << position;
                if let SourceStmt::Local { init, .. } = &mut self.inputs[i] {
                    *init = None;
                } else {
                    self.inputs.remove(i);
                    for (before, _, _) in &mut self.captures {
                        if *before > i {
                            *before -= 1;
                        }
                    }
                }
            }
        }
        bits
    }
}

// The analyzer inserts member copies in the body for by-value arguments
// and results. A reference instead aliases each member of the actual.
fn reference_members<'a>(
    param: &'a sv::ir::SubroutineParam,
    actual: &'a SourceExpr,
) -> Option<impl Iterator<Item = (&'a String, &'a SourceExpr)>> {
    let (names, parts) = if param.leaves.is_empty() {
        (
            std::slice::from_ref(&param.name),
            std::slice::from_ref(actual),
        )
    } else {
        let SourceExpr::Concat(parts) = actual else {
            return None;
        };
        (param.leaves.as_slice(), parts.as_slice())
    };
    (names.len() == parts.len()).then(|| names.iter().zip(parts))
}

/// Merge a typed element into the current bits of an array property.
fn replace_element(
    field: &SourceExpr,
    value: SourceExpr,
    width: usize,
    bits: usize,
    offset: SourceExpr,
) -> SourceExpr {
    use sv::ir::{BinaryOp, UnaryOp};
    let binary = |left, op, right| SourceExpr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    let shift = |expr| {
        binary(
            SourceExpr::Resize {
                expr: Box::new(expr),
                width,
                signed: false,
            },
            BinaryOp::Shl,
            offset.clone(),
        )
    };
    let mask = shift(SourceExpr::Literal(format!("{bits}'b{}", "1".repeat(bits))));
    let keep = SourceExpr::Unary {
        op: UnaryOp::BitNot,
        expr: Box::new(mask),
    };
    binary(
        binary(field.clone(), BinaryOp::BitAnd, keep),
        BinaryOp::BitOr,
        shift(value),
    )
}

impl<'a> Context<'a> {
    // A row's concatenation protects its payload on a value read. References
    // need the underlying variable before the process captures the index.
    fn array_reference(&self, actual: &SourceExpr) -> Option<SourceExpr> {
        let SourceExpr::Select { signed, .. } = actual else {
            return None;
        };
        let sv::ir::LValue::Select { name, msb, lsb, .. } =
            floating::array_target(actual, self.variables, self.names)?
        else {
            return None;
        };
        Some(SourceExpr::Select {
            expr: Box::new(SourceExpr::Ident(name)),
            msb,
            lsb,
            signed: *signed,
        })
    }

    pub(in crate::lowering) fn bind_arguments(
        &mut self,
        task: &Subroutine,
        args: &[Option<SourceExpr>],
        order: &[usize],
    ) -> Option<Arguments> {
        self.bind_outputs(
            task,
            args,
            order,
            |_, slot| {
                let CopySlot::Result(name) = slot else {
                    return None;
                };
                Some(SourceExpr::Ident(name.to_owned()))
            },
            |_| false,
        )
    }

    fn capture_record_owner(
        &mut self,
        owner: &SourceExpr,
        statements: &mut Vec<SourceStmt>,
        result: &mut impl FnMut(&mut Self, CopySlot<'_>) -> Option<SourceExpr>,
    ) -> Option<SourceExpr> {
        let saved = result(self, CopySlot::Receiver)?;
        let SourceExpr::Ident(name) = &saved else {
            return None;
        };
        statements.push(SourceStmt::Assign {
            lhs: sv::ir::LValue::Ident(name.clone()),
            rhs: owner.clone(),
            nonblocking: false,
        });
        Some(saved)
    }

    pub(in crate::lowering) fn bind_outputs(
        &mut self,
        task: &Subroutine,
        args: &[Option<SourceExpr>],
        order: &[usize],
        mut result: impl FnMut(&mut Self, CopySlot<'_>) -> Option<SourceExpr>,
        mut defer: impl FnMut(&SourceExpr) -> bool,
    ) -> Option<Arguments> {
        use sv::ir::LValue;
        if args.len() > task.params.len() || (!order.is_empty() && order.len() != task.params.len())
        {
            return None;
        }
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut deferred = Vec::new();
        let mut refs = HashMap::default();
        let mut captures = Vec::new();
        let mut defaults = Vec::new();
        for position in 0..task.params.len() {
            let i = order.get(position).copied().unwrap_or(position);
            let param = task.params.get(i)?;
            use ParamDirection::*;
            let actual = task
                .actual(
                    i,
                    args,
                    task.class_member
                        && args
                            .first()
                            .is_some_and(|v| matches!(v, Some(SourceExpr::Ident(_)))),
                )
                .ok()?;
            let mut actual = actual;
            let mut record_input = None;
            // References bind each leaf to the same receiver at entry.
            // A DPI wrapper also needs it at copy-out. Other value-result
            // arguments resolve it anew at return.
            if !param.leaves.is_empty()
                && let Some(record) = actual.as_ref().and_then(ff::PropertyRecord::from_actual)
                && (param.r#type.is_dpi_scalar_output()
                    || (param.direction.is_read() && !matches!(record.owner, SourceExpr::Ident(_))))
            {
                let handle = self.capture_record_owner(record.owner, &mut inputs, &mut result)?;
                let bound = record.read(&handle);
                if param.r#type.is_dpi_scalar_output() || param.direction.is_reference() {
                    actual = Some(bound);
                } else {
                    record_input = Some(bound);
                }
            }
            let arg = actual.as_ref();
            let init = match param.direction {
                Input | Inout => Some(procedural::argument_value(
                    param,
                    record_input.as_ref().or(arg)?.clone(),
                )),
                Output => None,
                Ref | ConstRef => {
                    for (name, part) in reference_members(param, arg?)? {
                        if let SourceExpr::Ident(actual) = part {
                            refs.insert(name.clone(), actual.clone());
                        } else {
                            let place = self.array_reference(part).unwrap_or_else(|| part.clone());
                            captures.push((inputs.len(), name.clone(), place));
                        }
                    }
                    continue;
                }
            };
            if param.direction == Input && matches!(args.get(i), None | Some(None)) {
                defaults.push((i, inputs.len()));
            }
            // Only automatic formals acquire a private activation. Static
            // output formals keep their previous value if the task leaves
            // them unwritten, including across overlapping suspended calls.
            if task.automatic_locals.contains(&param.name) {
                inputs.push(SourceStmt::Local {
                    name: param.name.clone(),
                    init,
                });
            } else if let Some(rhs) = init {
                inputs.push(SourceStmt::Assign {
                    lhs: LValue::Ident(param.name.clone()),
                    rhs,
                    nonblocking: false,
                });
            }
            if matches!(param.direction, Output | Inout)
                && let Some(actual) = arg
            {
                let output = result(self, CopySlot::Result(&param.name))?;
                let value = procedural::argument_value(param, output.clone());
                let (actual, value) = ff::slice_output(actual, value);
                let (target, decoder) = ff::scalar_selection(actual);
                // Update a typed field in a temporary copy of the record.
                // Masking the whole record with bitwise operators would
                // turn neighboring high-impedance bits into unknowns.
                let property = matches!(target, SourceExpr::Select { expr, .. }
                    if ff::process::property_load(expr).is_some());
                if let Some((_, ty)) = decoder
                    && !property
                {
                    use sv::ir::{Callee, DpiType, SystemFunction};
                    let value = match ty {
                        DpiType::Real | DpiType::Shortreal => SourceExpr::Call {
                            callee: Callee::System(if ty == DpiType::Real {
                                SystemFunction::Realtobits
                            } else {
                                SystemFunction::Shortrealtobits
                            }),
                            args: vec![Some(value)],
                            arg_order: Vec::new(),
                        },
                        DpiType::String => value,
                        _ => unreachable!(),
                    };
                    self.copy_member(target, value, &mut outputs, &mut deferred, &mut result)?;
                    continue;
                }
                // A plain member of an immutable record can be an output
                // even without a real or string conversion around it.
                if ff::process::record_member(actual).is_some()
                    || ff::PropertyRecord::fixed_slice(actual)
                    || property && !param.r#type.unpacked_ranges().is_empty()
                {
                    self.copy_member(actual, value, &mut outputs, &mut deferred, &mut result)?;
                    continue;
                }
                if defer(actual) {
                    deferred.push((
                        outputs.len(),
                        DeferredOutput::Element(Box::new((actual.clone(), value))),
                    ));
                    continue;
                }
                if let Some(record) = ff::PropertyRecord::from_output(param, actual) {
                    let owner = if matches!(record.owner, SourceExpr::Ident(_)) {
                        record.owner.clone()
                    } else {
                        self.capture_record_owner(record.owner, &mut outputs, &mut result)?
                    };
                    outputs.extend(
                        record
                            .stores(&owner, &value)
                            .into_iter()
                            .map(SourceStmt::Eval),
                    );
                    continue;
                }
                if let Some(store) = self.place_output(actual, &value) {
                    outputs.push(SourceStmt::Eval(store));
                    continue;
                }
                let parts = floating::array_target(actual, self.variables, self.names)
                    .map(|target| vec![target])
                    .or_else(|| procedural::lvalue_from_expr(actual))?;
                let guards = procedural::tagged_actual_guards(actual);
                if !guards.is_empty() {
                    outputs.push(SourceStmt::Eval(actual.clone()));
                }
                if parts.len() > 1
                    || !param.leaves.is_empty()
                        && parts.len() == param.leaves.len()
                        && parts.iter().all(|p| matches!(p, LValue::Ident(_)))
                {
                    outputs.push(SourceStmt::AssignConcat {
                        parts,
                        rhs: output,
                        nonblocking: false,
                    });
                    continue;
                }
                let [lhs] = parts.as_slice() else {
                    return None;
                };
                // Copy out at return, as for property outputs above (13.5).
                // The assignment resolves a dynamic select in the caller,
                // including an index the subroutine may have changed.
                outputs.push(SourceStmt::Assign {
                    lhs: lhs.clone(),
                    rhs: value,
                    nonblocking: false,
                });
            }
        }
        Some(Arguments {
            defaults,
            inputs,
            outputs,
            deferred,
            refs,
            captures,
        })
    }

    // A typed field in a flat record has a raw-bit destination. In an
    // immutable heap record, update a temporary copy of the current
    // element, then replace it. Other outputs may already have changed it.
    fn copy_member(
        &mut self,
        target: &SourceExpr,
        value: SourceExpr,
        outputs: &mut Vec<SourceStmt>,
        deferred: &mut Vec<(usize, DeferredOutput)>,
        result: &mut impl FnMut(&mut Self, CopySlot<'_>) -> Option<SourceExpr>,
    ) -> Option<()> {
        use sv::ir::{Callee, ContainerOp, LValue, ObjectOp};
        let assign = |lhs, rhs| SourceStmt::Assign {
            lhs,
            rhs,
            nonblocking: false,
        };
        let mut target = target.clone();
        let mut base = &mut target;
        let mut stage = false;
        while let SourceExpr::Select { expr, lsb, msb, .. } = base {
            stage |= procedural::const_may_write(lsb) || procedural::const_may_write(msb);
            base = expr;
        }
        let mut update = None;
        // Materialize the fixed array after capturing its owner and
        // indices. A call in the slice position may change a sibling.
        if let Some((record, _, width)) =
            ff::PropertyRecord::fixed_array(base).or_else(|| ff::PropertyRecord::flat_array(base))
        {
            let owner = self.capture_record_owner(record.owner, outputs, result)?;
            let local = result(
                self,
                CopySlot::Scratch {
                    width,
                    signed: false,
                },
            )?;
            let SourceExpr::Ident(name) = &local else {
                return None;
            };
            let [store]: [_; 1] = record.stores(&owner, &local).try_into().ok()?;
            let load = assign(LValue::Ident(name.clone()), record.read(&owner));
            *base = local;
            update = Some((load, SourceStmt::Eval(store)));
        } else if let SourceExpr::Call {
            callee: Callee::Object(unbox),
            args,
            ..
        } = base
            && let ObjectOp::Unbox(record) = unbox.as_ref()
        {
            let record = record.clone();
            let [
                Some(SourceExpr::Call {
                    callee: Callee::Object(get),
                    args,
                    ..
                }),
            ] = args.as_mut_slice()
            else {
                return None;
            };
            let ObjectOp::Container {
                op: ContainerOp::Get,
                layout,
            } = get.as_ref()
            else {
                return None;
            };
            let layout = layout.clone();
            // The load and store share one evaluation of each index.
            let first = outputs.len();
            let mut receiver = &mut *args;
            loop {
                let [Some(outer), Some(index)] = receiver.as_mut_slice() else {
                    return None;
                };
                // An inner selector can also change a plain outer index.
                if !matches!(index, SourceExpr::Literal(_))
                    && (stage || outputs.len() > first || !matches!(index, SourceExpr::Ident(_)))
                {
                    let (width, signed) = self.natural(index)?;
                    let local = result(self, CopySlot::Scratch { width, signed })?;
                    let SourceExpr::Ident(name) = &local else {
                        return None;
                    };
                    outputs.push(assign(
                        LValue::Ident(name.clone()),
                        std::mem::replace(index, local),
                    ));
                }
                let SourceExpr::Call {
                    callee: Callee::Object(op),
                    args,
                    ..
                } = outer
                else {
                    break;
                };
                match op.as_ref() {
                    ObjectOp::Container {
                        op: ContainerOp::Get,
                        ..
                    } => receiver = args,
                    ObjectOp::Load(_) => {
                        // Both the read and the replacement use the same
                        // property, even when a call selects its owner.
                        let [Some(owner)] = args.as_mut_slice() else {
                            return None;
                        };
                        if stage || !matches!(owner, SourceExpr::Ident(_)) || outputs.len() > first
                        {
                            *owner = self.capture_record_owner(owner, outputs, result)?;
                        }
                        break;
                    }
                    _ => break,
                }
            }
            // Resolve the receiver and enclosing arrays before their indices.
            outputs[first..].reverse();
            let local = result(
                self,
                CopySlot::Scratch {
                    width: record.width(),
                    signed: false,
                },
            )?;
            let SourceExpr::Ident(name) = &local else {
                return None;
            };
            let mut parts = args.clone();
            parts.push(Some(SourceExpr::Call {
                callee: Callee::Object(Box::new(ObjectOp::Box(record))),
                args: vec![Some(local.clone())],
                arg_order: vec![],
            }));
            let store = SourceStmt::Eval(SourceExpr::Call {
                callee: Callee::Object(Box::new(ObjectOp::Container {
                    op: ContainerOp::Set,
                    layout,
                })),
                args: parts,
                arg_order: vec![],
            });
            let load = assign(LValue::Ident(name.clone()), std::mem::replace(base, local));
            update = Some((load, store));
        }
        let [lhs]: [LValue; 1] = procedural::lvalue_from_expr(&target)?.try_into().ok()?;
        let write = assign(lhs, value);
        if let Some((load, store)) = update {
            if stage {
                deferred.push((
                    outputs.len(),
                    DeferredOutput::Member(Box::new([load, write, store])),
                ));
            } else {
                outputs.extend([load, write, store]);
            }
        } else {
            outputs.push(write);
        }
        Some(())
    }

    // Resolve output actuals at return, including a receiver or index
    // changed by the callee. Real elements cross the heap as raw bits.
    pub(in crate::lowering) fn place_output(
        &self,
        actual: &SourceExpr,
        value: &SourceExpr,
    ) -> Option<SourceExpr> {
        use sv::ir::{Callee, ContainerOp, ObjectOp};
        let mut rhs = value.clone();
        let mut target = actual;
        if let Some((element, record)) = ff::process::unboxed_element(actual) {
            rhs = record.updated(None, rhs, false)?;
            target = element;
        }
        let decoded = floating::decoded_element(actual);
        if let Some((place, encode)) = decoded {
            target = place;
            rhs = SourceExpr::Call {
                callee: Callee::System(encode),
                args: vec![Some(rhs)],
                arg_order: vec![],
            };
        }
        let string = match ff::scalar_selection(actual) {
            (place @ SourceExpr::Select { expr, .. }, Some((_, sv::ir::DpiType::String)))
                if ff::process::property_load(expr).is_some() =>
            {
                target = place;
                true
            }
            _ => false,
        };
        let row = ff::row_place(actual);
        if (decoded.is_some() || row.is_some() || string)
            && let SourceExpr::Select { expr, lsb, .. } = target
        {
            let expr = row.unwrap_or(expr);
            // The field is a flat payload. Replace the element or row at the
            // return-time index. An invalid index shifts past the field.
            let width = self.natural(expr)?.0;
            let bits = self.natural(&rhs)?.0;
            let offset = expr_from_const_expr(lsb)?;
            rhs = replace_element(expr, rhs, width, bits, offset);
            if let Some((get, member)) = ff::process::record_member(expr) {
                rhs = member.updated(Some(get.clone()), rhs, false)?;
                target = get;
            } else {
                target = expr;
            }
        }
        if let SourceExpr::Select { expr, msb, lsb, .. } = target {
            let width = self.natural(expr)?.0;
            let low = usize::try_from(self.constant(lsb)?).ok()?;
            let high = usize::try_from(self.constant(msb)?).ok()?;
            if high < low || high >= width {
                return None;
            }
            let slice = |a: usize, b: usize| SourceExpr::Select {
                expr: expr.clone(),
                msb: sv::ir::ConstExpr::Literal(a.to_string()),
                lsb: sv::ir::ConstExpr::Literal(b.to_string()),
                signed: false,
            };
            let mut parts = Vec::new();
            if high + 1 < width {
                parts.push(slice(width - 1, high + 1));
            }
            parts.push(SourceExpr::Resize {
                expr: Box::new(rhs),
                width: high - low + 1,
                signed: false,
            });
            if low > 0 {
                parts.push(slice(low - 1, 0));
            }
            rhs = SourceExpr::Concat(parts);
            target = expr;
        }
        let SourceExpr::Call {
            callee: Callee::Object(op),
            args,
            ..
        } = target
        else {
            return None;
        };
        let store = match op.as_ref() {
            ObjectOp::Load(field) => ObjectOp::Store(*field),
            ObjectOp::Container {
                op: read @ (ContainerOp::Get | ContainerOp::RefValue),
                layout,
            } => ObjectOp::Container {
                op: if *read == ContainerOp::Get {
                    ContainerOp::Set
                } else {
                    ContainerOp::RefStore
                },
                layout: layout.clone(),
            },
            _ => return None,
        };
        let mut args = args.clone();
        args.push(Some(rhs));
        Some(SourceExpr::Call {
            callee: Callee::Object(Box::new(store)),
            args,
            arg_order: vec![],
        })
    }

    pub(in crate::lowering) fn function_decl(&self, name: &str) -> Option<&'a Subroutine> {
        self.declaration(name)
            .map(|(_, sub)| sub)
            .filter(|sub| !sub.is_task)
    }

    // A combinational block can evaluate a function repeatedly while
    // settling. Its only visible result must be the value it returns.
    pub(super) fn expression_function(&self, sub: &Subroutine) -> bool {
        !sub.class_member
            && (sub.persistent_locals.is_empty()
                || self.calls.continuous
                    && self.calls.active.is_empty()
                    && sub.persistent_locals.as_slice() == sub.return_var.as_slice())
            && sub.return_var.is_some()
            && sub.params.iter().all(|p| {
                matches!(
                    p.direction,
                    ParamDirection::Input | ParamDirection::ConstRef
                )
            })
    }

    /// Only whole, unconditional assignments establish ownership. A
    /// conditional assignment cannot prove that an older value is dead.
    pub(in crate::lowering) fn owned_assignment(
        &mut self,
        statement: &SourceStmt,
        driver: Driver,
        initialized: &mut Vec<usize>,
    ) -> Option<Stmt> {
        std::mem::swap(&mut self.calls.initialized, initialized);
        let stmt = self.statement(statement, driver);
        std::mem::swap(&mut self.calls.initialized, initialized);
        stmt
    }

    pub(super) fn ordered_body(
        &mut self,
        body: &[SourceStmt],
        driver: Driver,
    ) -> Option<Vec<Stmt>> {
        let mut statements = Vec::with_capacity(body.len());
        let mut initialized = Vec::new();
        for statement in body {
            // Permit index copy-outs only where the caller evaluates
            // that position once. Case selectors and split right-hand
            // sides can appear more than once in the bound statements.
            if driver == Driver::Comb
                && let SourceStmt::Assign {
                    lhs: sv::ir::LValue::Ident(dest),
                    rhs:
                        SourceExpr::Call {
                            callee: sv::ir::Callee::Subroutine(name),
                            args,
                            arg_order,
                        },
                    nonblocking: false,
                } = statement
                && args
                    .iter()
                    .flatten()
                    .any(|a| !procedural::tagged_actual_guards(a).is_empty())
                && let Some(sub) = self.function_decl(name)
                && sub
                    .params
                    .iter()
                    .any(|p| p.direction == ParamDirection::Output)
                && let [body @ .., SourceStmt::Return(Some(result))] = sub.body.as_slice()
            {
                let bound = self.bind_arguments(sub, args, arg_order)?;
                if !bound.refs.is_empty() || !bound.captures.is_empty() {
                    return None;
                }
                statements.extend(self.body(&bound.inputs, driver)?);
                statements.extend(self.body(body, driver)?);
                let (slot, value) = self.assignment(dest, result, driver)?;
                statements.extend(self.body(&bound.outputs, driver)?);
                statements.push(Stmt::Assign(slot, value));
                initialized.push(slot);
                continue;
            }
            let once = match statement {
                SourceStmt::SystemTask {
                    task: sv::ir::SystemTask::Readmem(_) | sv::ir::SystemTask::Sreadmem(_),
                    ..
                } => true,
                SourceStmt::Assign {
                    lhs: sv::ir::LValue::Ident(_),
                    rhs:
                        SourceExpr::Select { .. }
                        | SourceExpr::Unary { .. }
                        | SourceExpr::Mux { .. }
                        | SourceExpr::Binary { .. }
                        | SourceExpr::Call {
                            callee:
                                sv::ir::Callee::System(
                                    sv::ir::SystemFunction::Random
                                    | sv::ir::SystemFunction::DistUniform,
                                ),
                            ..
                        },
                    ..
                } => true,
                // A fixed, in-range store evaluates one RHS. Keep the
                // caller's established ownership when that RHS calls a
                // function. A reversed slice can repeat the RHS, and a
                // completely invalid select can discard it.
                SourceStmt::Assign {
                    lhs:
                        lhs @ sv::ir::LValue::Select {
                            msb,
                            lsb,
                            window: None,
                            array_slice_reversed: false,
                            ..
                        },
                    rhs:
                        SourceExpr::Binary { .. }
                        | SourceExpr::Unary { .. }
                        | SourceExpr::Mux { .. }
                        | SourceExpr::Select { .. },
                    nonblocking: false,
                } if driver == Driver::Comb
                    && let (Some(msb), Some(lsb)) = (self.constant(msb), self.constant(lsb))
                    && let Some(var) = self
                        .names
                        .get(lhs.name())
                        .and_then(|id| self.variables.get(id))
                    && matches!(
                        constant_select_write(var, msb, lsb, None),
                        Some((Some(_), _))
                    ) =>
                {
                    true
                }
                SourceStmt::Assign {
                    lhs: sv::ir::LValue::Select { .. },
                    rhs,
                    ..
                }
                | SourceStmt::AssignConcat { rhs, .. } => {
                    !procedural::expr_calls(rhs, &mut |_| true)
                }
                _ => false,
            };
            let once = once
                || matches!(
                    statement,
                    SourceStmt::Assign {
                        lhs: sv::ir::LValue::Ident(_),
                        rhs: SourceExpr::Call {
                            callee: sv::ir::Callee::System(_),
                            ..
                        },
                        ..
                    }
                );
            let stmt = if once {
                self.owned_assignment(statement, driver, &mut initialized)?
            } else {
                std::mem::swap(&mut self.calls.report_stores, &mut initialized);
                let stmt = self.statement_after(statement, driver, statements.last())?;
                std::mem::swap(&mut self.calls.report_stores, &mut initialized);
                stmt
            };
            // NBA destinations are not defined until the update region.
            let immediate = match &stmt {
                Stmt::Active(inner) => Some(inner.as_ref()),
                s if driver == Driver::Comb => Some(s),
                _ => None,
            };
            if let Some(Stmt::Assign(id, _)) = immediate {
                initialized.push(*id);
            }
            self.append_branch(&mut statements, stmt, driver);
        }
        Some(statements)
    }

    pub(super) fn copy_out_function(&self, sub: &Subroutine) -> bool {
        (self.calls.in_index && !self.calls.initialized.is_empty()
            || self.calls.in_report && !self.calls.report_stores.is_empty())
            && self.calls.active.is_empty()
            && !sub.class_member
            && sub.persistent_locals.is_empty()
            && sub.return_var.is_some()
            && sub.params.iter().all(|p| {
                matches!(
                    p.direction,
                    ParamDirection::Input | ParamDirection::Output | ParamDirection::Inout
                )
            })
    }

    pub(super) fn result_shape(&self, name: &str) -> Option<(usize, bool)> {
        if let Some(import) = self.dpi_import(name) {
            let ty = import.return_type()?;
            return Some((ty.width(), ty.is_signed()));
        }
        let sub = self.function_decl(name)?;
        let id = self.names.get(sub.return_var.as_ref()?)?;
        let storage = self.variables.get(id)?;
        Some((storage.width, storage.signed))
    }

    /// Keep automatic argument temporaries private to the block. Only
    /// the copy-outs are drivers in the caller, including selected slices.
    pub(super) fn call_statement(
        &mut self,
        name: &str,
        args: &[Option<SourceExpr>],
        order: &[usize],
        driver: Driver,
    ) -> Option<Stmt> {
        let (declaration, sub) = self.declaration(name)?;
        if driver == Driver::Ff
            && !sub.is_task
            && (sub.class_member || !sub.persistent_locals.is_empty())
        {
            return Some(Stmt::Eval(self.invoke(name, args, order)?));
        }
        if sub.class_member
            || !sub.persistent_locals.is_empty()
            || self.active_tasks.len() >= procedural::MAX_CALL_DEPTH
            || self.active_tasks.contains(&declaration)
        {
            return None;
        }
        // A clocked call with reference inputs (including a generated
        // covergroup sampler) needs the invocation's bindings. Copying
        // just its value arguments would leave the references unbound.
        if self.clocked
            && !sub.is_task
            && sub
                .params
                .iter()
                .any(|p| p.direction == ParamDirection::ConstRef)
        {
            return Some(Stmt::Eval(self.invoke(name, args, order)?));
        }
        self.active_tasks.push(declaration);
        let args = self.bind_arguments(sub, args, order)?;
        if !args.refs.is_empty() || !args.captures.is_empty() {
            return None;
        }
        let mut body = self.body(&args.inputs, Driver::Comb)?;
        body.extend(self.body(&sub.body, Driver::Comb)?);
        let mut private = true;
        for stmt in &body {
            stmt.visit(&mut |_| {}, &mut |i| {
                private &= self
                    .variables
                    .get(&SourceVarId(i as u32))
                    .is_some_and(|v| v.hidden);
            });
        }

        self.active_tasks.pop();
        // Only private stores can be hidden from the combinational
        // dependency graph. Imported functions may drive interface nets.
        let mut statements = if private {
            vec![Stmt::Blocking(Box::new(Stmt::Block(body)))]
        } else if driver == Driver::Ff {
            vec![Stmt::Active(Box::new(Stmt::Block(body)))]
        } else {
            body
        };
        statements.extend(self.body(&args.outputs, driver)?);
        Some(Stmt::Call(statements))
    }

    fn bind_references(
        &mut self,
        param: &sv::ir::SubroutineParam,
        arg: &SourceExpr,
        references: &mut Vec<(usize, Expr)>,
    ) -> Option<()> {
        for (member, part) in reference_members(param, arg)? {
            let formal = self.lookup(member)?;
            let b = self.variables.get(&SourceVarId(formal as u32))?;
            let SourceExpr::Ident(name) = part else {
                self.process_random?;
                let width = b.width;
                let row = self.array_reference(part);
                let part = ff::element_place(row.as_ref().unwrap_or(part));
                let mut place = self.place_operand(part)?;
                if place.width != width {
                    return None;
                }
                let mut target = &mut place;
                while let Op::Checked(_, _, ref mut inner) = target.op {
                    target = inner;
                }
                match &mut target.op {
                    Op::Object(method, _)
                        if matches!(
                            **method,
                            celox_frontend_core::direct::ObjectMethod::Load(_)
                        ) => {}
                    Op::Slice(base, _) | Op::Select(base, _) if matches!(base.op, Op::Read(_)) => {}
                    Op::Container(
                        method @ (ContainerMethod::Element { .. } | ContainerMethod::Reference),
                        _,
                        args,
                    ) => {
                        if matches!(method, ContainerMethod::Element { fixed_row: false })
                            && let Some(counter) = self.cell_counter()
                        {
                            // A reference binds a cell in place of reading
                            // the element or evaluating its default row.
                            args.truncate(2);
                            args.push(counter.clone());
                        }
                        self.container_receiver(&place, part)?;
                    }
                    _ => return None,
                }
                references.push((formal, place));
                continue;
            };
            let actual = self.lookup(name)?;
            let a = self.variables.get(&SourceVarId(actual as u32))?;
            if a.width != b.width
                || a.value_kind != b.value_kind
                || a.array_dims != b.array_dims
                || a.is_4state != b.is_4state
            {
                return None;
            }
            if param.direction == ParamDirection::Ref {
                self.target(name, Driver::Comb)?;
                self.calls.writes.push(actual);
            }
            references.push((
                formal,
                Expr {
                    width: a.width,
                    signed: a.signed,
                    op: Op::Read(actual),
                },
            ));
        }
        Some(())
    }

    fn copy_out(
        &mut self,
        param: &sv::ir::SubroutineParam,
        actual: &SourceExpr,
        combinational: bool,
        outputs: &mut Vec<(usize, Expr)>,
    ) -> Option<()> {
        let source = procedural::argument_value(param, SourceExpr::Ident(param.name.clone()));
        let start = outputs.len();
        if let SourceExpr::Ident(name) = actual {
            outputs.push(self.assignment(name, &source, Driver::Comb)?);
        } else if !param.leaves.is_empty() {
            // The callee assembled the result in declaration order.
            // Stage all slices before restoring the caller's locals.
            let value = self.operand(&source)?;
            let mut high = value.width;
            for (_, part) in reference_members(param, actual)? {
                let SourceExpr::Ident(name) = part else {
                    return None;
                };
                let (dest, width) = self.target(name, Driver::Comb)?;
                high = high.checked_sub(width)?;
                outputs.push((
                    dest,
                    Expr {
                        width,
                        signed: false,
                        op: Op::Select(Box::new(value.clone()), high),
                    },
                ));
            }
            if high != 0 {
                return None;
            }
        } else {
            return None;
        }
        for (dest, _) in &outputs[start..] {
            if self.calls.in_report
                && self.calls.active.is_empty()
                && self.calls.report_stores.contains(dest)
            {
                continue;
            }
            if combinational {
                if !self.calls.initialized.contains(dest) {
                    return None;
                }
            } else {
                self.calls.writes.push(*dest);
            }
        }
        Some(())
    }

    fn default_input(
        &mut self,
        param: &sv::ir::SubroutineParam,
        default: &SourceExpr,
        only_argument: bool,
    ) -> Option<(usize, Expr)> {
        let formal = self.lookup(&param.name)?;

        // A chain of unconditional calls with no other operands
        // cannot terminate or change state before the next call.
        // Report it only when this argument is actually evaluated.
        let unconditional = matches!(default, SourceExpr::Call {
                        callee: sv::ir::Callee::Subroutine(_), args, ..
                    } if args.iter().all(Option::is_none))
            && only_argument;
        if let Some(start) = self
            .calls
            .defaults
            .iter()
            .position(|&(slot, depth, _)| slot == formal && depth == self.calls.active.len())
        {
            if !self.calls.defaults[start..]
                .iter()
                .all(|&(_, _, direct)| direct)
                && self.process_random.is_some()
            {
                return None;
            }
            let v = self.variables.get(&SourceVarId(formal as u32))?;
            return Some((
                formal,
                Expr {
                    width: v.width,
                    signed: v.signed,
                    op: Op::Error("call depth exceeds the limit in a recursive default argument"),
                },
            ));
        }
        self.calls
            .defaults
            .push((formal, self.calls.active.len(), unconditional));
        let result = self.assignment(&param.name, default, Driver::Comb);
        self.calls.defaults.pop();
        result
    }

    pub(in crate::lowering) fn invoke(
        &mut self,
        name: &str,
        args: &[Option<SourceExpr>],
        order: &[usize],
    ) -> Option<Expr> {
        if let Some(import) = self.module.dpi_imports().iter().find(|i| i.name() == name) {
            if import.builtin().is_none() {
                return self.external_call(import, args, order);
            }
            return self.heap_builtin(import, args, order);
        }
        let (declaration, sub) = self.declaration(name).filter(|(_, sub)| !sub.is_task)?;
        // A clock edge evaluates each call once, so static locals may
        // retain their values between calls and between edges.
        let combinational = self.process_random.is_none() && !self.clocked;
        if combinational && !self.expression_function(sub) && !self.copy_out_function(sub) {
            return None;
        }
        if args.len() > sub.params.len() || (!order.is_empty() && order.len() != sub.params.len()) {
            return None;
        }
        let id = match sub
            .automatic_locals
            .first()
            .or(sub.return_var.as_ref())
            .or_else(|| sub.params.first().map(|p| &p.name))
        {
            Some(local) => self.lookup(local)?,
            None => *self.calls.nullary.get(name)?,
        };
        let retained = combinational && !sub.persistent_locals.is_empty();
        if self.calls.retained.contains(&id) || retained && self.calls.functions.contains_key(&id) {
            return None;
        }
        if retained {
            self.calls.retained.insert(id);
        }
        let referenced = procedural::subroutine_referenced_names(sub);
        let mut references = Vec::new();
        let mut outputs = Vec::new();
        let mut actuals = Vec::new();
        let mut parameters = Vec::new();
        // Named actuals are bound by formal index but evaluated in source
        // order. Different callers of the same body can use different orders.
        for position in 0..sub.params.len() {
            let i = order.get(position).copied().unwrap_or(position);
            let param = sub.params.get(i)?;
            use ParamDirection::*;
            let default;
            let arg = if let Some(expr) = args.get(i).and_then(Option::as_ref) {
                Some(expr)
            } else {
                default = sub
                    .actual(
                        i,
                        args,
                        sub.class_member
                            && args
                                .first()
                                .is_some_and(|v| matches!(v, Some(SourceExpr::Ident(_)))),
                    )
                    .ok()?;
                default.as_ref()
            };
            if matches!(param.direction, Output | Inout)
                && let Some(actual) = arg
            {
                self.copy_out(param, actual, combinational, &mut outputs)?;
            }
            if param.direction == Input
                && param.leaves.is_empty()
                && (!sub.class_member || i > 0)
                && sub.automatic_locals.contains(&param.name)
                && self.hidden(&param.name)
                && !referenced.contains(&param.name)
                && let Some(actual) = arg
                && !procedural::expr_calls(actual, &mut |_| true)
                && !matches!(actual, SourceExpr::Call { .. })
            {
                continue;
            }
            let (slot, value) = match param.direction {
                Input if args.get(i).is_none_or(Option::is_none) => {
                    self.default_input(param, arg?, sub.params.len() == 1)?
                }
                Input | Inout if procedural::copies_elements(param) => {
                    self.assignment(&param.name, &arg?.clone().container_value(), Driver::Comb)?
                }
                Input | Inout => self.assignment(&param.name, arg?, Driver::Comb)?,
                // Static output formals keep their last value between calls.
                Output if sub.persistent_locals.contains(&param.name) => continue,
                Output => {
                    let Stmt::Assign(slot, value) = self.statement(
                        &SourceStmt::Local {
                            name: param.name.clone(),
                            init: None,
                        },
                        Driver::Comb,
                    )?
                    else {
                        return None;
                    };
                    (slot, value)
                }
                Ref | ConstRef => {
                    self.bind_references(param, arg?, &mut references)?;
                    continue;
                }
            };
            parameters.push(slot);
            actuals.push(value);
        }
        if sub.body.iter().any(|s| {
            matches!(
                s,
                SourceStmt::Fork {
                    join: celox_design::ForkJoin::None,
                    ..
                }
            )
        }) {
            if self.process_random.is_none()
                || !sub.automatic
                || !order.is_sorted()
                || !outputs.is_empty()
                || !references.is_empty()
                || !self.calls.active.is_empty()
                || self.expanding.contains(&id)
            {
                return None;
            }
            let (width, signed) = self.result_shape(name)?;
            self.detached.insert(id, declaration);
            self.pending_forks += 1;
            return Some(Expr {
                width,
                signed,
                op: Op::Invoke(Box::new(Invocation {
                    function: id,
                    parameters,
                    references,
                    arguments: actuals,
                    outputs,
                    dependencies: Vec::new(),
                })),
            });
        }
        // Bind a recursive edge to the enclosing declaration. The outer
        // invocation collects the reads and stores of the complete body.
        if self.calls.active.contains(&id) {
            if !sub.automatic {
                return None;
            }
            let (width, signed) = if sub.return_var.is_some() {
                self.result_shape(name)?
            } else {
                (1, false)
            };
            return Some(Expr {
                width,
                signed,
                op: Op::Invoke(Box::new(Invocation {
                    function: id,
                    parameters,
                    references,
                    arguments: actuals,
                    outputs,
                    dependencies: Vec::new(),
                })),
            });
        }
        if !self.calls.functions.contains_key(&id) {
            {
                let active = &mut self.calls.active;
                if active.len() >= procedural::MAX_CALL_DEPTH {
                    return None;
                }
                active.push(id);
            }
            let locals = sub
                .automatic_locals
                .iter()
                .map(|name| self.lookup(name))
                .collect::<Option<Vec<_>>>()?;
            let writes = self.calls.writes.len();
            let caller_observable = std::mem::take(&mut self.calls.observable);
            let caller_draws = std::mem::take(&mut self.rtl_random);
            let caller_signed = std::mem::take(&mut self.signed_random);
            let caller_random = self.process_random;
            self.process_random = caller_random.map(|_| false);
            let mut body = Vec::new();
            let mut result = None;
            if let Some(name) = &sub.return_var {
                let slot = self.lookup(name)?;
                result = Some(slot);
                if !sub.persistent_locals.contains(name) {
                    body.push(Step::Execute(self.statement(
                        &SourceStmt::Local {
                            name: name.clone(),
                            init: None,
                        },
                        Driver::Comb,
                    )?));
                }
            }
            self.call_body(&sub.body, sub.return_var.as_deref(), &mut body)?;
            self.calls.active.pop();
            // Account for nonlocal stores in the same driver checks as
            // assignments issued by the caller.
            // Static formals and scratch variables which the analyzer
            // proved unobservable on entry belong to this invocation for
            // dependency analysis. Their storage still has static lifetime.
            let mut scratch = Vec::new();
            if !sub.automatic {
                for name in out_of_line::static_names(sub) {
                    if !sub.persistent_locals.contains(name)
                        && let Some(slot) = self.lookup(name)
                    {
                        scratch.push(slot);
                    }
                }
            }
            let private = |slot| locals.contains(&slot) || scratch.contains(&slot);
            // Nested calls have already registered ref and copy-out destinations.
            // Apply the same ownership test as for stores in the body, without
            // touching writes issued earlier by the caller.
            self.calls
                .writes
                .extract_if(writes.., |slot| private(*slot))
                .for_each(drop);
            let mut owned = Vec::new();
            let mut signals = std::collections::BTreeSet::new();
            let mut time = false;
            for stmt in &body {
                stmt.accesses(
                    &mut |input| match input {
                        Input::Signal(slot) if !private(slot) => {
                            signals.insert(slot);
                        }
                        Input::Time => time = true,
                        _ => {}
                    },
                    &mut |slot| {
                        if !private(slot) {
                            if self.calls.active.is_empty()
                                && self.calls.initialized.contains(&slot)
                            {
                                owned.push(slot);
                            } else {
                                self.calls.writes.push(slot);
                            }
                        }
                    },
                );
            }
            // A partial store may keep bits of the preceding result. An
            // explicit read could instead accumulate on every settle pass.
            if retained && signals.contains(&result?) {
                return None;
            }
            let mut dependencies = Vec::new();
            for slot in signals {
                let width = self
                    .variables
                    .get(&SourceVarId(slot as u32))
                    .map_or(32, |v| v.width);
                dependencies.push(Expr {
                    width,
                    signed: false,
                    op: Op::Read(slot),
                });
            }
            if time {
                dependencies.push(Expr {
                    width: 64,
                    signed: false,
                    op: Op::Time(1),
                });
            }
            if self.process_random.is_none()
                && !(self.clocked && self.calls.in_index)
                && !self.comb_random
                // A single-evaluation continuous driver with automatic
                // calls runs under an input-change observer (see lower_with).
                && !(self.calls.continuous && !retained)
                && self.calls.writes[writes..].iter().any(|i| {
                    combinational && !retained
                        || (result != Some(*i)
                            && !sub
                                .persistent_locals
                                .iter()
                                .any(|name| self.lookup(name) == Some(*i)))
                })
            {
                return None;
            }
            let random = std::mem::replace(&mut self.process_random, caller_random);
            let draws = std::mem::replace(&mut self.rtl_random, caller_draws);
            let signed_random = std::mem::replace(&mut self.signed_random, caller_signed);
            // A retained result is private to this call site. Its stores
            // alone need no observer, but reports still run once per event.
            let observable = std::mem::replace(&mut self.calls.observable, caller_observable)
                || (!retained && self.calls.writes.len() != writes);
            self.calls.effects.insert(
                id,
                Effects {
                    owned,
                    observable,
                    random: random.or(draws.then_some(true)),
                    signed_random,
                    dependencies,
                },
            );
            self.calls.functions.insert(
                id,
                Function {
                    locals,
                    result,
                    body,
                },
            );
        }
        let (width, signed) = if sub.return_var.is_some() {
            self.result_shape(name)?
        } else {
            (1, false)
        };
        let effects = &self.calls.effects;
        let Effects {
            owned,
            observable,
            random,
            signed_random,
            dependencies,
        } = effects.get(&id)?;
        self.calls.observable |= *observable;
        if !owned.is_empty()
            && (!self.calls.active.is_empty()
                || owned
                    .iter()
                    .any(|slot| !self.calls.initialized.contains(slot)))
        {
            return None;
        }
        if *signed_random {
            if !self.clocked && !self.comb_random && self.process_random.is_none() {
                return None;
            }
            self.signed_random = true;
        }
        if combinational && random.is_some() && !self.comb_random {
            return None;
        }
        if *random == Some(true) {
            if self.clocked || self.comb_random {
                self.rtl_random = true;
            } else {
                self.process_random = Some(true);
            }
        }
        Some(Expr {
            width,
            signed,
            op: Op::Invoke(Box::new(Invocation {
                function: id,
                parameters,
                arguments: actuals,
                references,
                outputs,
                dependencies: dependencies.clone(),
            })),
        })
    }

    pub(super) fn loop_test(
        &mut self,
        kind: &sv::ir::LoopKind<SourceExpr>,
        condition: Option<&SourceExpr>,
    ) -> Option<LoopTest> {
        use sv::ir::LoopKind;
        Some(match kind {
            LoopKind::Repeat(e) => LoopTest::Repeat(self.repeat_count(e)?),
            LoopKind::DoWhile => LoopTest::After(self.condition(condition?)?),
            _ => match condition {
                Some(e) => LoopTest::Before(self.condition(e)?),
                None => LoopTest::Always,
            },
        })
    }

    fn call_body(
        &mut self,
        stmts: &[SourceStmt],
        ret: Option<&str>,
        out: &mut Vec<Step>,
    ) -> Option<()> {
        for s in stmts {
            let statement = match s {
                SourceStmt::Return(value) => {
                    if let Some(value) = value {
                        let (slot, value) = self.assignment(ret?, value, Driver::Comb)?;
                        out.push(Step::Execute(Stmt::Assign(slot, value)));
                    }
                    out.push(Step::Return);
                    continue;
                }
                SourceStmt::SystemTask {
                    task:
                        task @ (sv::ir::SystemTask::Display(_)
                        | sv::ir::SystemTask::Write(_)
                        | sv::ir::SystemTask::Severity(_)
                        | sv::ir::SystemTask::Fatal),
                    args,
                    site,
                    assertion,
                    home,
                } => {
                    if !self.clocked && !self.comb_random && !self.calls.continuous {
                        self.process_random?;
                    }
                    let celox_frontend_core::direct::Action::Emit(index, operands) =
                        super::super::direct_process::event(
                            self,
                            *task,
                            args,
                            site.as_ref(),
                            home.as_ref(),
                        )?
                    else {
                        return None;
                    };
                    if let Some(assertion) = assertion {
                        let report = &mut self.sites[index];
                        report.assertion = Some(assertion.clone());
                        if assertion.deferral != celox_design::AssertionDeferral::None {
                            self.flush_site?;
                            report.deferred = Some(celox_design::DeferredSite::ProcessAction {
                                region: assertion.deferral,
                            });
                        }
                    }
                    self.calls.observable = true;
                    Stmt::Emit(index, operands)
                }
                SourceStmt::Eval(e) => Stmt::Eval(self.expr(e, None)?),
                SourceStmt::Call {
                    name,
                    args,
                    arg_order,
                } => Stmt::Eval(self.invoke(name, args, arg_order)?),
                SourceStmt::Block { id, body } => {
                    let mut steps = Vec::new();
                    self.call_body(body, ret, &mut steps)?;
                    out.push(Step::Named(*id, steps));
                    continue;
                }
                SourceStmt::DisableBlock(id) => {
                    out.push(Step::Disable(*id));
                    continue;
                }
                SourceStmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let mut yes = Vec::new();
                    let mut no = Vec::new();
                    self.call_body(then_body, ret, &mut yes)?;
                    self.call_body(else_body, ret, &mut no)?;
                    out.push(Step::If(self.condition(condition)?, yes, no));
                    continue;
                }
                SourceStmt::Case {
                    kind,
                    selector,
                    items,
                    default,
                } => {
                    if *kind == sv::ir::CaseKind::Exact {
                        let (selector, labels) = self.case_operands(selector, items, false)?;
                        let mut arms = Vec::with_capacity(items.len());
                        for (item, labels) in items.iter().zip(labels) {
                            let mut body = Vec::new();
                            self.call_body(&item.body, ret, &mut body)?;
                            arms.push((labels, body));
                        }
                        let mut otherwise = Vec::new();
                        self.call_body(
                            default.as_deref().unwrap_or_default(),
                            ret,
                            &mut otherwise,
                        )?;
                        out.push(Step::Case(selector, arms, otherwise));
                        continue;
                    }
                    let conditions = self.case_conditions(*kind, selector, items, false, Some)?;
                    let mut tail = Vec::new();
                    self.call_body(default.as_deref().unwrap_or_default(), ret, &mut tail)?;
                    for (item, condition) in items.iter().zip(conditions).rev() {
                        let mut yes = Vec::new();
                        self.call_body(&item.body, ret, &mut yes)?;
                        tail = vec![Step::If(condition, yes, tail)];
                    }
                    out.extend(tail);
                    continue;
                }
                SourceStmt::Loop {
                    kind,
                    init,
                    condition,
                    body,
                    step,
                } => {
                    self.call_body(init, ret, out)?;
                    let test = self.loop_test(kind, condition.as_ref())?;
                    let mut iterations = Vec::new();
                    let mut advance = Vec::new();
                    self.call_body(body, ret, &mut iterations)?;
                    self.call_body(step, ret, &mut advance)?;
                    out.push(Step::Loop(test, iterations, advance));
                    continue;
                }
                SourceStmt::Break | SourceStmt::Continue => {
                    out.push(if matches!(s, SourceStmt::Break) {
                        Step::Break
                    } else {
                        Step::Continue
                    });
                    continue;
                }
                _ => self.statement(s, Driver::Comb)?,
            };
            out.push(Step::Execute(statement));
        }
        Some(())
    }
}
