//! The next-state form of an `always_ff`: for each bit range a nonblocking
//! assignment of the process writes, the value the range takes at the
//! process's edge, as an expression of the values before it; and for each
//! nonblocking write of a memory element at a run-time index, a write port.
//!
//! The body executes symbolically as a combinational process does, except
//! that a nonblocking assignment writes a hidden next-state variable of its
//! target instead of the target: the process keeps reading the values
//! before the edge (IEEE 1800-2023 10.4.2). A range a path does not assign
//! keeps its value, which the hidden variable reads as the target's.
//!
//! A memory element written at a run-time index would make the whole
//! memory a next-state value. Such a write is a [`RamWritePort`] instead:
//! the element, the value and the condition the write happens under, all
//! evaluated at the statement. The ports apply after the roots, in source
//! order, so a later port overrides an earlier root of the same bits; a
//! constant-index write of a memory after one of its ports is not taken.
//!
//! Blocking assignments update the symbolic store in statement order. Their
//! roots publish in Active. Independent destinations can still use the graph
//! when a sibling needs procedural execution.

use super::assign::{Offset, Target};
use super::*;

/// One bit range of a target and its next value.
pub(in crate::lowering) type NextStateRoot = celox_slt::next_state::ValueRoot<SourceVarId>;

/// A nonblocking write of an unpacked-array element at a run-time index.
pub(in crate::lowering) type RamWritePort = celox_slt::next_state::RamWritePort<SourceVarId>;

/// The next-state form of one process.
pub(in crate::lowering) type NextState = celox_slt::next_state::NextStateForm<SourceVarId>;

/// Where the nonblocking assignments of the next-state form go while the
/// body executes.
#[derive(Default)]
pub(super) struct Form {
    /// The hidden next-state variable of each target.
    shadows: HashMap<SourceVarId, SourceVarId>,
    ports: Vec<RamWritePort>,
}

impl Comb<'_, '_> {
    fn form(&mut self) -> &mut Form {
        self.next_state.as_mut().expect("the next-state form")
    }

    /// The target a nonblocking assignment of the next-state form writes:
    /// the hidden next-state variable of `target`'s variable.
    pub(super) fn next_target(&mut self, target: Target) -> Result<Target, sv::AnalyzerError> {
        let id = match &target {
            Target::Static { id, .. } | Target::Dynamic { id, .. } => *id,
        };
        if self.form().ports.iter().any(|port| port.array == id) {
            return Err(unsupported(
                "a constant-index write of a memory after its write port in the next-state form",
            ));
        }
        let shadow = match self.form().shadows.get(&id) {
            Some(&shadow) => shadow,
            None => {
                let var = self.m.var(id);
                let (width, signed, is_4state) = (var.width, var.signed, var.is_4state);
                let (shadow, _) = self.m.module_temp("$next", width, signed, is_4state);
                self.form().shadows.insert(id, shadow);
                shadow
            }
        };
        Ok(match target {
            Target::Static {
                access,
                width,
                drop,
                lvalue,
                ..
            } => Target::Static {
                id: shadow,
                access,
                width,
                drop,
                lvalue,
            },
            Target::Dynamic { offset, width, .. } => Target::Dynamic {
                id: shadow,
                offset,
                width,
            },
        })
    }

    /// Record the write port of a nonblocking write of `value` to a memory
    /// element at a run-time index.
    pub(super) fn write_port(
        &mut self,
        store: &mut Store,
        frames: &[Frame],
        target: Target,
        value: NodeId,
    ) -> Result<(), sv::AnalyzerError> {
        let Target::Dynamic {
            id,
            offset:
                Offset::Element {
                    offset,
                    element_width,
                    element_count,
                    access,
                },
            ..
        } = target
        else {
            unreachable!("a write port writes a memory element at a run-time index");
        };
        // A port records one write; a loop fold repeats its body.
        if self.folds.folding > 0 || self.folds.probing > 0 {
            return Err(unsupported("a memory write port in a loop fold"));
        }
        if self.form().shadows.contains_key(&id) {
            return Err(unsupported(
                "a write port after a root write of the same array in the next-state form",
            ));
        }
        let element_index = element_index_position(
            &offset,
            element_width,
            self.m.constants,
            self.m.parameter_types,
        );
        let offset_expr = expr_from_select_position(
            element_index.as_ref().unwrap_or(&offset),
            self.m.constants,
            self.m.parameter_types,
        )
        .ok_or_else(|| unsupported("dynamic assignment index"))?;
        let (position, _) = self.eval(store, frames, &offset_expr, None)?;
        let position =
            coerce_node_width(self.arena, position, Some(64), false).map_err(slt_error)?;
        let index = if element_index.is_some() {
            position
        } else {
            let stride = self.constant(element_width as u64, 64)?;
            self.alloc(SLTNode::Binary(position, BinaryOp::DivU, stride))?
        };
        // An unknown or out-of-range index writes nothing (IEEE 1800-2023
        // 7.4.6).
        let (safe_index, valid) = dynamic_array_index_guard_slt(self.arena, index, element_count)
            .ok_or_else(|| unsupported("dynamic assignment index"))?;
        let guard = match self.path_condition()? {
            Some((path, _)) => slt_and(self.arena, &mut self.consts, path, valid)?,
            None => valid,
        };
        self.form().ports.push(RamWritePort {
            array: id,
            index: safe_index,
            element_width,
            access,
            value,
            guard,
        });
        Ok(())
    }

    /// The next-state form of an `always_ff` body, or why the form does
    /// not take it.
    pub(in crate::lowering) fn lower_next_state(
        &mut self,
        body: &[sv::ir::Stmt],
        blocking: &HashSet<SourceVarId>,
        mut enables: Option<&mut Vec<(SourceVarId, NodeId, NodeId)>>,
    ) -> Result<NextState, sv::AnalyzerError> {
        self.allow_nonblocking = true;
        self.hold_latches = true;
        self.next_state = Some(Form::default());
        let store = self.exec_block(Store::default(), &[], body)?;
        if !self.events.sites.is_empty() || !self.events.observers.is_empty() {
            return Err(unsupported("runtime events in the next-state form"));
        }
        let Form { shadows, ports } = self.next_state.take().unwrap_or_default();
        let mut targets: HashMap<SourceVarId, SourceVarId> = shadows
            .iter()
            .map(|(&target, &shadow)| (shadow, target))
            .collect();
        // A private blocking destination uses its ordinary symbolic store:
        // later statements read that expression. Its root publishes in Active
        // and a nonblocking shadow publishes in NBA.
        targets.extend(blocking.iter().map(|&id| (id, id)));
        if store
            .keys()
            .any(|id| !targets.contains_key(id) && !self.m.is_hidden(*id))
        {
            return Err(unsupported(
                "blocking write to a module variable in the next-state form",
            ));
        }
        // A forced target keeps its forced value while the process writes
        // it (IEEE 1800-2023 10.6.2), which only its units model.
        let forced = |id: &SourceVarId| {
            self.m.forceable.contains_key(id)
                || self.m.procedurally_forced.contains(id)
                || self.m.force_holds.contains_key(id)
        };
        if shadows
            .keys()
            .chain(ports.iter().map(|port| &port.array))
            .any(forced)
        {
            return Err(unsupported(
                "a write of a forceable variable in the next-state form",
            ));
        }
        let mut memo = HashMap::default();
        let mut form = NextState::default();
        let mut shadow_ids: Vec<_> = targets.keys().copied().collect();
        shadow_ids.sort_by_key(|id| id.0);
        for shadow in shadow_ids {
            let target = targets[&shadow];
            let Some(range) = store.get(&shadow) else {
                continue;
            };
            let ranges: Vec<_> = range
                .ranges
                .iter()
                .filter_map(|(&lsb, (value, width, origin))| {
                    value
                        .as_ref()
                        .map(|(node, _)| (lsb, *node, *width, *origin))
                })
                .collect();
            for (lsb, node, width, origin) in ranges {
                // A range split off a wider value holds that value's bits
                // from where it was placed.
                let node =
                    self.slice(node, BitAccess::new(lsb - origin, lsb - origin + width - 1))?;
                if let Some(enables) = enables.as_deref_mut()
                    && !self.m.four_state
                    && target != shadow
                    && lsb == 0
                    && width == self.m.var(target).width
                    && let Some((condition, data)) = self.write_enable(node, shadow, 0)?
                    && !celox_slt::canon::reachable(self.arena, [data]).into_iter().any(|id|
                        matches!(self.arena.get(id), SLTNode::Input { variable, .. } if *variable == shadow))
                {
                    enables.push((
                        target,
                        self.read_targets(condition, &targets, &mut memo)?,
                        self.read_targets(data, &targets, &mut memo)?,
                    ));
                }
                let value = self.read_targets(node, &targets, &mut memo)?;
                form.roots.push(NextStateRoot {
                    enable: None,
                    target,
                    access: BitAccess::new(lsb, lsb + width - 1),
                    value,
                });
            }
        }
        for port in ports {
            form.ports.push(RamWritePort {
                index: self.read_targets(port.index, &targets, &mut memo)?,
                value: self.read_targets(port.value, &targets, &mut memo)?,
                guard: self.read_targets(port.guard, &targets, &mut memo)?,
                ..port
            });
        }
        Ok(form)
    }

    /// Before replacing shadow reads, a shadow arm means no assignment.
    /// An explicit nonblocking self-assignment reads the original variable.
    /// Recognize an enable, optionally nested under a reset or another selector.
    fn write_enable(
        &mut self,
        node: NodeId,
        shadow: SourceVarId,
        depth: usize,
    ) -> Result<Option<(NodeId, NodeId)>, sv::AnalyzerError> {
        let SLTNode::Mux {
            cond,
            then_expr,
            else_expr,
        } = *self.arena.get(node)
        else {
            return Ok(None);
        };
        for (inactive, active, positive) in
            [(else_expr, then_expr, true), (then_expr, else_expr, false)]
        {
            if matches!(self.arena.get(inactive), SLTNode::Input { variable, index, .. }
                if *variable == shadow && index.is_empty())
            {
                let cond = if positive {
                    cond
                } else {
                    slt_not(self.arena, &mut self.consts, cond)?
                };
                return Ok(Some((cond, active)));
            }
        }
        if depth == 0 {
            for (nested, other, positive) in
                [(else_expr, then_expr, true), (then_expr, else_expr, false)]
            {
                if let Some((inner, data)) = self.write_enable(nested, shadow, 1)? {
                    let direct = if positive {
                        cond
                    } else {
                        slt_not(self.arena, &mut self.consts, cond)?
                    };
                    let enabled = slt_or(self.arena, &mut self.consts, direct, inner)?;
                    let (then_expr, else_expr) = if positive {
                        (other, data)
                    } else {
                        (data, other)
                    };
                    let data = self.alloc(SLTNode::Mux {
                        cond,
                        then_expr,
                        else_expr,
                    })?;
                    return Ok(Some((enabled, data)));
                }
            }
        }
        Ok(None)
    }

    /// `node` with each read of a hidden next-state variable, the value a
    /// path keeps, made a read of its target.
    fn read_targets(
        &mut self,
        node: NodeId,
        targets: &HashMap<SourceVarId, SourceVarId>,
        memo: &mut HashMap<NodeId, NodeId>,
    ) -> Result<NodeId, sv::AnalyzerError> {
        if let Some(&done) = memo.get(&node) {
            return Ok(done);
        }
        let rebuilt = match self.arena.get(node).clone() {
            SLTNode::Input {
                variable,
                signed,
                index,
                access,
            } => {
                let mut entries = Vec::with_capacity(index.len());
                for mut entry in index {
                    entry.node = self.read_targets(entry.node, targets, memo)?;
                    entries.push(entry);
                }
                SLTNode::Input {
                    variable: targets.get(&variable).copied().unwrap_or(variable),
                    signed,
                    index: entries,
                    access,
                }
            }
            SLTNode::Binary(lhs, op, rhs) => SLTNode::Binary(
                self.read_targets(lhs, targets, memo)?,
                op,
                self.read_targets(rhs, targets, memo)?,
            ),
            SLTNode::Unary(op, operand) => {
                SLTNode::Unary(op, self.read_targets(operand, targets, memo)?)
            }
            SLTNode::Mux {
                cond,
                then_expr,
                else_expr,
            } => SLTNode::Mux {
                cond: self.read_targets(cond, targets, memo)?,
                then_expr: self.read_targets(then_expr, targets, memo)?,
                else_expr: self.read_targets(else_expr, targets, memo)?,
            },
            SLTNode::Slice { expr, access } => SLTNode::Slice {
                expr: self.read_targets(expr, targets, memo)?,
                access,
            },
            SLTNode::Concat(parts) => {
                let mut rebuilt = Vec::with_capacity(parts.len());
                for (part, width) in parts {
                    rebuilt.push((self.read_targets(part, targets, memo)?, width));
                }
                SLTNode::Concat(rebuilt)
            }
            SLTNode::Constant(..) => {
                memo.insert(node, node);
                return Ok(node);
            }
            _ => return Err(unsupported("a loop fold in the next-state form")),
        };
        let id = self.alloc(rebuilt)?;
        memo.insert(node, id);
        Ok(id)
    }
}
