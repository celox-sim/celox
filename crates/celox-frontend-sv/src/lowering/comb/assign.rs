//! Blocking assignments: the bits a target names and the store of a value
//! into them, also under a run-time position.

use super::*;

impl Comb<'_, '_> {
    pub(super) fn target_width(
        &mut self,
        store: &Store,
        lvalue: &sv::ir::LValue,
    ) -> Result<usize, sv::AnalyzerError> {
        Ok(match self.lvalue_target(store, lvalue)? {
            Target::Static { width, .. } | Target::Dynamic { width, .. } => width,
        })
    }

    /// The bits that continuous assignment `body` writes, for each part of
    /// a concatenated target too: a variable or a constant select of one
    /// writes its bits, a select at a run-time position any bit of its
    /// variable.
    pub fn continuous_target_bits(
        &mut self,
        body: &[sv::ir::Stmt],
    ) -> Option<Vec<(SourceVarId, BitAccess)>> {
        let parts = match body {
            [sv::ir::Stmt::Assign { lhs, .. }] => std::slice::from_ref(lhs),
            [sv::ir::Stmt::AssignConcat { parts, .. }] => parts.as_slice(),
            _ => return None,
        };
        parts
            .iter()
            .map(
                |lhs| match self.lvalue_target(&Store::default(), lhs).ok()? {
                    Target::Static { id, access, .. } => Some((id, access)),
                    Target::Dynamic { id, .. } => Some((id, full(self.m.var(id).width))),
                },
            )
            .collect()
    }

    pub(super) fn lvalue_target(
        &mut self,
        store: &Store,
        lvalue: &sv::ir::LValue,
    ) -> Result<Target, sv::AnalyzerError> {
        let lvalue = self.propagate_lvalue(store, lvalue);
        let id = self
            .m
            .id(lvalue.name())
            .ok_or_else(|| unsupported(format!("assignment target `{}`", lvalue.name())))?;
        let var_width = self.m.var(id).width;
        let constants = self.m.constants;
        let parameter_types = self.m.parameter_types;
        match &lvalue {
            sv::ir::LValue::Ident(_) => Ok(Target::Static {
                id,
                access: full(var_width),
                width: var_width,
                drop: 0,
                lvalue,
            }),
            sv::ir::LValue::Select {
                msb,
                lsb,
                array_slice_width,
                window: member,
                ..
            } => {
                let msb_value =
                    sv::typecheck::eval_const_expr_with_types(msb, constants, parameter_types);
                let lsb_value =
                    sv::typecheck::eval_const_expr_with_types(lsb, constants, parameter_types);
                if let (Some(msb), Some(lsb)) = (msb_value, lsb_value) {
                    let width = usize::try_from(msb.abs_diff(lsb)).unwrap_or(0) + 1;
                    let (access, drop) = self
                        .m
                        .constant_lvalue_write(&lvalue, self.m.var(id), msb, lsb)
                        .ok_or_else(|| unsupported("assignment position"))?;
                    let Some(access) = access else {
                        // A constant select entirely outside the vector writes nothing.
                        return Ok(Target::Dynamic {
                            id,
                            offset: Offset::Nothing,
                            width,
                        });
                    };
                    return Ok(Target::Static {
                        id,
                        access,
                        width,
                        drop,
                        lvalue: lvalue.clone(),
                    });
                }
                let packed_element_write = if self.next_state.is_some() {
                    dynamic_packed_element_lvalue(
                        &lvalue,
                        self.m.variables,
                        self.m.name_to_id,
                        constants,
                        parameter_types,
                    )
                } else {
                    None
                };
                let prefer_packed_element_write =
                    packed_element_write
                        .as_ref()
                        .is_some_and(|(_, element_width, _, _)| {
                            var_width / (*element_width).max(1) >= 8
                        });
                if array_slice_width.is_none()
                    && !prefer_packed_element_write
                    && let Some(target) = self.enumerated_target(id, msb, lsb, member.as_ref())
                {
                    return Ok(target);
                }
                if let Some((_, element_width, offset, access)) = dynamic_array_element_lvalue(
                    &lvalue,
                    self.m.variables,
                    self.m.name_to_id,
                    constants,
                    parameter_types,
                )
                .or(packed_element_write)
                {
                    let element_count = var_width / element_width.max(1);
                    return Ok(Target::Dynamic {
                        id,
                        offset: Offset::Element {
                            offset,
                            element_width,
                            element_count,
                            access,
                        },
                        width: access.msb - access.lsb + 1,
                    });
                }
                if let Some(write) = dynamic_packed_write(
                    &lvalue,
                    self.m.variables,
                    self.m.name_to_id,
                    constants,
                    parameter_types,
                ) {
                    return Ok(Target::Dynamic {
                        id,
                        offset: Offset::Packed {
                            up: Box::new(write.up),
                            down: Box::new(write.down),
                            window: write.window,
                            moving: write.moving.map(Box::new),
                        },
                        width: write.select_width,
                    });
                }
                Err(unsupported(format!(
                    "assignment target `{}`",
                    lvalue.name()
                )))
            }
        }
    }

    /// A select whose position one small run-time variable decides, as the
    /// constant select at each value of it (see [`enumerated_select`]), when
    /// that costs less than placing the value by shifts of the whole vector.
    /// A select of a member writes only the member's bits at each value.
    fn enumerated_target(
        &self,
        id: SourceVarId,
        msb: &sv::ir::ConstExpr,
        lsb: &sv::ir::ConstExpr,
        member: Option<&sv::ir::SelectWindow>,
    ) -> Option<Target> {
        let variable = self.m.var(id);
        let choice = enumerated_select(
            variable,
            msb,
            lsb,
            member.and_then(|member| member.at.as_deref()),
            self.m.variables,
            self.m.name_to_id,
            self.m.constants,
            self.m.parameter_types,
            self.m.four_state,
        )?;
        let width = usize::try_from(choice.cases[0].msb.abs_diff(choice.cases[0].lsb)).ok()? + 1;
        if !enumeration_pays(choice.cases.len(), width, variable.width) {
            return None;
        }
        let mut cases = Vec::with_capacity(choice.cases.len());
        for case in &choice.cases {
            let window = match member {
                Some(member) => {
                    let base = if member.at.is_some() { case.at? } else { 0 };
                    Some((
                        base.checked_add(member.lsb.into())?,
                        base.checked_add(member.msb.into())?,
                    ))
                }
                None => None,
            };
            let (access, drop) = constant_select_write(variable, case.msb, case.lsb, window)?;
            let access = access.map(|access| (access, drop));
            cases.push(EnumeratedWrite {
                value: case.value,
                access,
            });
        }
        Some(Target::Dynamic {
            id,
            offset: Offset::Enumerated {
                selector: choice.selector,
                selector_width: choice.selector_width,
                cases,
            },
            width,
        })
    }

    /// Assign `rhs` to `lhs`.
    pub(super) fn assign(
        &mut self,
        store: &mut Store,
        frames: &[Frame],
        lhs: &sv::ir::LValue,
        rhs: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        // The subroutines the assignment calls write their own variables
        // with blocking assignments; only the target's store is nonblocking.
        let nonblocking = std::mem::take(&mut self.nonblocking_now);
        let prepared_rhs = if self.m.calls(rhs) {
            Cow::Owned(self.hoist(store, frames, rhs)?)
        } else {
            Cow::Borrowed(rhs)
        };
        let rhs = prepared_rhs.as_ref();
        let prepared_lhs = if self.m.lvalue_calls(lhs) {
            Cow::Owned(self.hoist_lvalue(store, frames, lhs)?)
        } else {
            Cow::Borrowed(lhs)
        };
        let lhs = prepared_lhs.as_ref();
        let target = self.lvalue_target(store, lhs)?;
        let width = match &target {
            Target::Static { width, .. } | Target::Dynamic { width, .. } => *width,
        };
        if self.continuous
            && matches!(
                &target,
                Target::Dynamic { id, offset, .. }
                    if !self.m.is_hidden(*id) && !matches!(offset, Offset::Nothing)
            )
        {
            return Err(unsupported(format!(
                "combinational assignment target `{}` at a run-time position",
                lhs.name()
            )));
        }
        let signed = self.expr_signed(rhs);
        let from = floating::precision(rhs, self.m.variables, self.m.name_to_id);
        let target_var = self.m.id(lhs.name()).map(|id| self.m.var(id));
        let to = target_var.and_then(|v| floating::target_precision(v, lhs, width));
        let target_signed = target_var.is_some_and(|v| v.signed);
        let (mut node, sources) = self
            .eval(
                store,
                frames,
                rhs,
                if from.is_some() || to.is_some() {
                    None
                } else {
                    Some((width, signed))
                },
            )
            .map_err(|error| match error {
                sv::AnalyzerError::Unsupported(construct)
                    if construct == "combinational expression" =>
                {
                    if let Some(missing) =
                        first_undeclared_ident(rhs, self.m.name_to_id, self.m.constants)
                    {
                        sv::AnalyzerError::UndeclaredIdentifier {
                            name: missing.to_string(),
                            context: format!(
                                "combinational expression assigned to `{}`",
                                lhs.name()
                            ),
                        }
                    } else {
                        unsupported(format!(
                            "combinational expression assigned to `{}`",
                            lhs.name()
                        ))
                    }
                }
                error => error,
            })?;
        node = floating::convert(
            self.arena,
            node,
            from,
            to,
            width,
            if from.is_none() {
                signed
            } else {
                target_signed
            },
            true,
        )
        .ok_or_else(|| unsupported("real assignment conversion"))?;
        self.nonblocking_now = nonblocking;
        self.store_value(store, frames, target, (node, sources), signed, rhs)
    }

    pub(super) fn store_value(
        &mut self,
        store: &mut Store,
        frames: &[Frame],
        target: Target,
        value: Value,
        signed: bool,
        rhs: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        // A nonblocking write of a memory element at a run-time index is a
        // write port; any other goes to the next-state variable.
        let nonblocking = std::mem::take(&mut self.nonblocking_now);
        let port = nonblocking
            && matches!(
                &target,
                Target::Dynamic {
                    offset: Offset::Element { .. },
                    ..
                }
            );
        let target = if nonblocking && !port {
            self.next_target(target)?
        } else {
            target
        };
        let (id, width) = match &target {
            Target::Static { id, width, .. } | Target::Dynamic { id, width, .. } => (*id, *width),
        };
        let (mut node, mut sources) = value;
        node = coerce_node_width(self.arena, node, Some(width), signed).map_err(slt_error)?;
        let target_two_state = !self.m.var(id).is_4state;
        if target_two_state || (!self.m.four_state && expr_is_unknown_literal(rhs)) {
            node = self.alloc(SLTNode::Unary(UnaryOp::ToTwoState, node))?;
        }
        if port {
            return self.write_port(store, frames, target, node);
        }
        match target {
            Target::Static {
                id,
                access,
                drop,
                lvalue,
                ..
            } => {
                let mut node = permute_reversed_lvalue_rhs_slt(
                    &lvalue,
                    node,
                    width,
                    self.m.constants,
                    self.m.parameter_types,
                    self.arena,
                )
                .ok_or_else(|| unsupported("assignment lvalue order"))?;
                let written = access.msb - access.lsb + 1;
                if written != width {
                    node = self.alloc(SLTNode::Slice {
                        expr: node,
                        access: BitAccess::new(drop, drop + written - 1),
                    })?;
                }
                self.write(store, id, access, (node, sources))
            }
            Target::Dynamic {
                id,
                offset:
                    Offset::Enumerated {
                        selector,
                        selector_width,
                        cases,
                    },
                width,
            } => {
                // At each value of the selector, its constant select keeps
                // what the variable holds or takes the value.
                let (selected, selected_sources) = self.eval(store, frames, &selector, None)?;
                let selected = coerce_node_width(self.arena, selected, Some(selector_width), false)
                    .map_err(slt_error)?;
                sources.extend(selected_sources);
                for case in cases {
                    let Some((access, drop)) = case.access else {
                        continue;
                    };
                    let written = access.msb - access.lsb + 1;
                    let part = if written == width {
                        node
                    } else {
                        self.alloc(SLTNode::Slice {
                            expr: node,
                            access: BitAccess::new(drop, drop + written - 1),
                        })?
                    };
                    let (current, current_sources) = self.read(store, id, access)?;
                    let mut case_sources = sources.clone();
                    case_sources
                        .extend(current_sources.into_iter().filter(|source| source.id != id));
                    let value = self.constant(case.value as u64, selector_width)?;
                    let chosen = self.alloc(SLTNode::Binary(selected, BinaryOp::Eq, value))?;
                    let chosen = self.alloc(SLTNode::Mux {
                        cond: chosen,
                        then_expr: part,
                        else_expr: current,
                    })?;
                    self.write(store, id, access, (chosen, case_sources))?;
                }
                Ok(())
            }
            Target::Dynamic { id, offset, width } => {
                let var_width = self.m.var(id).width;
                let (current, current_sources) = self.read(store, id, full(var_width))?;
                // A partial dynamic update keeps the other bits; they are not a
                // self-dependency of the variable.
                sources.extend(current_sources.into_iter().filter(|source| source.id != id));
                let mut window = None;
                let mut moving = None;
                let (up, down) = match offset {
                    Offset::Nothing => return Ok(()),
                    Offset::Enumerated { .. } => {
                        unreachable!("an enumerated select has its own arm")
                    }
                    Offset::Element {
                        offset,
                        element_width,
                        element_count,
                        access,
                    } => {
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
                        let (position, offset_sources) =
                            self.eval(store, frames, &offset_expr, None)?;
                        sources.extend(offset_sources);
                        let position = coerce_node_width(self.arena, position, Some(64), false)
                            .map_err(slt_error)?;
                        // The element index; an unknown or out-of-range one writes nothing.
                        let stride = self.constant(element_width as u64, 64)?;
                        let index = if element_index.is_some() {
                            position
                        } else {
                            self.alloc(SLTNode::Binary(position, BinaryOp::DivU, stride))?
                        };
                        let (_, valid) =
                            dynamic_array_index_guard_slt(self.arena, index, element_count)
                                .ok_or_else(|| unsupported("dynamic assignment index"))?;
                        let element_base =
                            self.alloc(SLTNode::Binary(index, BinaryOp::Mul, stride))?;
                        let lsb = self.constant(access.lsb as u64, 64)?;
                        let position =
                            self.alloc(SLTNode::Binary(element_base, BinaryOp::Add, lsb))?;
                        let outside = self.constant(var_width as u64, 64)?;
                        let position = self.alloc(SLTNode::Mux {
                            cond: valid,
                            then_expr: position,
                            else_expr: outside,
                        })?;
                        let zero = self.constant(0, 64)?;
                        (position, zero)
                    }
                    Offset::Packed {
                        up,
                        down,
                        window: packed_window,
                        moving: packed_moving,
                    } => {
                        window = packed_window;
                        let (up, up_sources) = self.eval(store, frames, &up, None)?;
                        let (down, down_sources) = self.eval(store, frames, &down, None)?;
                        sources.extend(up_sources);
                        sources.extend(down_sources);
                        if let Some(packed_moving) = packed_moving {
                            let (at, at_sources) =
                                self.eval(store, frames, &packed_moving.at, None)?;
                            sources.extend(at_sources);
                            moving = Some((at, packed_moving.lsb, packed_moving.width));
                        }
                        (up, down)
                    }
                };
                let wide = var_width
                    .max(width)
                    .max(self.width(up))
                    .max(self.width(down));
                let wide = moving.map_or(wide, |(at, _, _)| wide.max(self.width(at)));
                let mask_value = (BigUint::from(1u8) << width) - BigUint::from(1u8);
                let mask = slt_constant(self.arena, mask_value, wide, false)?;
                let value =
                    coerce_node_width(self.arena, node, Some(wide), false).map_err(slt_error)?;
                let current =
                    coerce_node_width(self.arena, current, Some(wide), false).map_err(slt_error)?;
                // Shift amounts keep their own width: one widened to the vector
                // would be compared and clamped at the vector's width.
                let up = coerce_node_width(self.arena, up, Some(64), false).map_err(slt_error)?;
                let down =
                    coerce_node_width(self.arena, down, Some(64), false).map_err(slt_error)?;
                let place = |this: &mut Self, value| -> Result<NodeId, sv::AnalyzerError> {
                    let raised = this.alloc(SLTNode::Binary(value, BinaryOp::Shl, up))?;
                    this.alloc(SLTNode::Binary(raised, BinaryOp::Shr, down))
                };
                let mut placed_mask = place(self, mask)?;
                // Only the bits of a window at a run-time position are written.
                if let Some((at, lsb, window_width)) = moving {
                    let at =
                        coerce_node_width(self.arena, at, Some(64), false).map_err(slt_error)?;
                    let window_bits = slt_constant(
                        self.arena,
                        ((BigUint::from(1u8) << window_width) - BigUint::from(1u8)) << lsb,
                        wide,
                        false,
                    )?;
                    let window_mask =
                        self.alloc(SLTNode::Binary(window_bits, BinaryOp::Shl, at))?;
                    placed_mask =
                        self.alloc(SLTNode::Binary(placed_mask, BinaryOp::And, window_mask))?;
                }
                let mut updated = if self.m.four_state && self.m.var(id).is_4state {
                    masked::dynamic_four_state(self.arena, current, value, placed_mask, up, down)?
                } else {
                    let placed_value = place(self, value)?;
                    let placed_value =
                        self.alloc(SLTNode::Binary(placed_value, BinaryOp::And, placed_mask))?;
                    let keep = self.alloc(SLTNode::Unary(UnaryOp::BitNot, placed_mask))?;
                    let kept = self.alloc(SLTNode::Binary(current, BinaryOp::And, keep))?;
                    self.alloc(SLTNode::Binary(kept, BinaryOp::Or, placed_value))?
                };
                if self.m.four_state {
                    // A write at an unknown position is ignored (IEEE 1800-2023 11.5.1).
                    let mut known = None;
                    for position in [up, down].into_iter().chain(moving.map(|(at, _, _)| at)) {
                        let two_state =
                            self.alloc(SLTNode::Unary(UnaryOp::ToTwoState, position))?;
                        let same =
                            self.alloc(SLTNode::Binary(position, BinaryOp::EqCase, two_state))?;
                        known = Some(match known {
                            None => same,
                            Some(other) => slt_and(self.arena, &mut self.consts, other, same)?,
                        });
                    }
                    if let Some(known) = known
                        && slt_bool(self.arena, &mut self.consts, known) != Some(true)
                    {
                        updated = self.alloc(SLTNode::Mux {
                            cond: known,
                            then_expr: updated,
                            else_expr: current,
                        })?;
                    }
                }
                let written = window.unwrap_or(full(var_width));
                let updated = self.slice(updated, written)?;
                self.write(store, id, written, (updated, sources))
            }
        }
    }

    pub(super) fn assign_concat(
        &mut self,
        store: &mut Store,
        frames: &[Frame],
        parts: &[sv::ir::LValue],
        rhs: &sv::ir::Expr,
    ) -> Result<(), sv::AnalyzerError> {
        let nonblocking = std::mem::take(&mut self.nonblocking_now);
        // The positions of all parts are evaluated before any part is written.
        let mut targets = Vec::with_capacity(parts.len());
        let mut widths = Vec::with_capacity(parts.len());
        for part in parts {
            let part = self.hoist_lvalue(store, frames, part)?;
            let part = if parts.len() > 1 {
                self.freeze_lvalue(store, frames, part)?
            } else {
                part
            };
            widths.push(self.target_width(store, &part)?);
            targets.push(self.lvalue_target(store, &part)?);
        }
        let total: usize = widths.iter().sum();
        let signed = self.expr_signed(rhs);
        let (node, sources) = self.eval(store, frames, rhs, Some((total, signed)))?;
        let node = coerce_node_width(self.arena, node, Some(total), signed).map_err(slt_error)?;
        let mut lsb = total;
        for (target, width) in targets.into_iter().zip(widths) {
            lsb -= width;
            let slice = self.slice(node, BitAccess::new(lsb, lsb + width - 1))?;
            self.nonblocking_now = nonblocking;
            self.store_value(store, frames, target, (slice, sources.clone()), false, rhs)?;
        }
        Ok(())
    }

    /// Write `value` (already evaluated) to an output-argument lvalue.
    pub(super) fn write_back(
        &mut self,
        store: &mut Store,
        frames: &[Frame],
        lvalues: &[sv::ir::LValue],
        value: Value,
        value_signed: bool,
    ) -> Result<(), sv::AnalyzerError> {
        // The positions of all parts are evaluated, at copy-out, before any
        // part is written.
        let mut targets = Vec::with_capacity(lvalues.len());
        let mut widths = Vec::with_capacity(lvalues.len());
        for part in lvalues {
            let part = self.hoist_lvalue(store, frames, part)?;
            let part = if lvalues.len() > 1 {
                self.freeze_lvalue(store, frames, part)?
            } else {
                part
            };
            widths.push(self.target_width(store, &part)?);
            targets.push(self.lvalue_target(store, &part)?);
        }
        let total: usize = widths.iter().sum();
        let node =
            coerce_node_width(self.arena, value.0, Some(total), value_signed).map_err(slt_error)?;
        let mut lsb = total;
        let placeholder = sv::ir::Expr::Literal("0".to_string());
        for (target, width) in targets.into_iter().zip(widths) {
            lsb -= width;
            let slice = self.slice(node, BitAccess::new(lsb, lsb + width - 1))?;
            self.store_value(
                store,
                frames,
                target,
                (slice, value.1.clone()),
                value_signed,
                &placeholder,
            )?;
        }
        Ok(())
    }
}

/// The constant select of an [`Offset::Enumerated`] write at one value of
/// its selector: the bits of the variable it writes and the low bits of the
/// value below them, none for a select outside the variable.
pub(super) struct EnumeratedWrite {
    value: u128,
    access: Option<(BitAccess, usize)>,
}

pub(super) enum Target {
    /// A constant select: the select's `width` bits of the value from
    /// `drop` up go to the bits `access` of the variable, the part of the
    /// select inside it.
    Static {
        id: SourceVarId,
        access: BitAccess,
        width: usize,
        drop: usize,
        lvalue: sv::ir::LValue,
    },
    Dynamic {
        id: SourceVarId,
        offset: Offset,
        width: usize,
    },
}

pub(super) enum Offset {
    /// A constant select outside the vector.
    Nothing,
    /// A select whose position one small run-time variable decides, at each
    /// value of it (see `Comb::enumerated_target`).
    Enumerated {
        selector: sv::ir::Expr,
        selector_width: usize,
        cases: Vec<EnumeratedWrite>,
    },
    /// An element of an unpacked array at a run-time index.
    Element {
        offset: sv::ir::ConstExpr,
        element_width: usize,
        element_count: usize,
        access: BitAccess,
    },
    /// A run-time position in a packed vector; see [`RuntimePosition`].
    /// With a window, only those bits are written.
    Packed {
        up: Box<sv::ir::Expr>,
        down: Box<sv::ir::Expr>,
        window: Option<BitAccess>,
        /// Only these bits, above a run-time position, are written.
        moving: Option<Box<MovingWindow>>,
    },
}

fn first_undeclared_ident<'a>(
    expr: &'a sv::ir::Expr,
    name_to_id: &VariableNames,
    constants: &HashMap<String, i128>,
) -> Option<&'a str> {
    match expr {
        sv::ir::Expr::Ident(name) => {
            if !name_to_id.contains_key(name) && !constants.contains_key(name) {
                Some(name.as_str())
            } else {
                None
            }
        }
        sv::ir::Expr::Unary { expr, .. }
        | sv::ir::Expr::Select { expr, .. }
        | sv::ir::Expr::Resize { expr, .. }
        | sv::ir::Expr::Inside { expr, .. } => first_undeclared_ident(expr, name_to_id, constants),
        sv::ir::Expr::Binary { left, right, .. } => {
            first_undeclared_ident(left, name_to_id, constants)
                .or_else(|| first_undeclared_ident(right, name_to_id, constants))
        }
        sv::ir::Expr::Mux {
            condition,
            then_expr,
            else_expr,
        } => first_undeclared_ident(condition, name_to_id, constants)
            .or_else(|| first_undeclared_ident(then_expr, name_to_id, constants))
            .or_else(|| first_undeclared_ident(else_expr, name_to_id, constants)),
        sv::ir::Expr::Concat(parts) | sv::ir::Expr::RepeatConcat { parts, .. } => parts
            .iter()
            .find_map(|part| first_undeclared_ident(part, name_to_id, constants)),
        sv::ir::Expr::Call { args, .. } => args
            .iter()
            .flatten()
            .find_map(|arg| first_undeclared_ident(arg, name_to_id, constants)),
        sv::ir::Expr::Literal(_) => None,
    }
}
