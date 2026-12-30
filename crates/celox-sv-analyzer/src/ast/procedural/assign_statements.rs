//! Assignment statements: the value, the target and the form of each write.
use super::*;

/// A writable member and the selection bound against its template, if
/// any. Both an assignment and a mutating string method must update the
/// instance the handle denotes (IEEE 1800-2023 6.16, 25.9).
struct VirtualWrite {
    handle: celox_sv_syntax::ExprId,
    ty: Arc<virtual_interfaces::VirtualInterface>,
    member: String,
    target: Type,
    selected: Option<(LValue, LValue)>,
}

impl VirtualWrite {
    fn lhs(&self, template: &str, signal: String) -> Converted<LValue> {
        Ok(match &self.selected {
            Some((_, lhs)) => {
                let mut lhs = lhs.clone();
                let unsupported_select = || {
                    unsupported(format!(
                        "assignment to a select of `{}` through a virtual interface",
                        self.member
                    ))
                };
                let name = match &mut lhs {
                    LValue::Ident(name) if self.target.structure_identity().is_some() => name,
                    LValue::Select { name, .. } => name,
                    _ => return Err(unsupported_select()),
                };
                *name = virtual_interfaces::instance_path(name, template, &signal)
                    .ok_or_else(unsupported_select)?;
                lhs
            }
            None => LValue::Ident(signal),
        })
    }
}

impl BodyBuilder<'_, '_, '_> {
    /// The parts of a concatenated assignment target, most significant first,
    /// before renaming.
    pub(super) fn concat_lvalue(
        &mut self,
        root: celox_sv_syntax::ExprId,
    ) -> Converted<Option<Vec<(celox_sv_syntax::ExprId, LValue)>>> {
        let native = self.syntax().declarations();
        let celox_sv_syntax::ExprKind::Concatenation(parts) = &native.expression(root).kind else {
            return Ok(None);
        };
        let mut pending = parts.iter().rev().copied().collect::<Vec<_>>();
        let mut parts = Vec::new();
        while let Some(id) = pending.pop() {
            if let celox_sv_syntax::ExprKind::Concatenation(items) = &native.expression(id).kind {
                pending.extend(items.iter().rev().copied());
            } else {
                if !unpacked_structs::member_tag_checks(id, native, &self.dims).is_empty()
                    || expression_binding::member_context(
                        id,
                        native,
                        &self.tree,
                        self.session,
                        &self.dims,
                    )?
                    .is_some_and(|(guards, _)| !guards.is_empty())
                {
                    return Err(unsupported(
                        "concatenation assignment to a tagged union member",
                    ));
                }
                expression_binding::check_chandle_array_operand(
                    id,
                    native,
                    &self.tree,
                    self.session,
                    &self.dims,
                )?;
                self.reject_tagged_integral_target(id)?;
                if unpacked_structs::native_union(id, native, &self.tree, self.session, &self.dims)?
                    .is_some()
                {
                    return Err(unsupported(
                        "unpacked union in the target of a concatenation assignment",
                    ));
                }
                let target = expression_binding::variable_lvalue(
                    id,
                    native,
                    &self.tree,
                    self.session,
                    &self.dims,
                    false,
                )?;
                virtual_interfaces::check_target(&target)?;
                parts.push((id, target));
            }
        }
        Ok(Some(parts))
    }

    pub(super) fn assignment_value(
        &mut self,
        op: &str,
        nonblocking: bool,
        native: (celox_sv_syntax::ExprId, celox_sv_syntax::ExprId),
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        self.assignment_value_with_deferred_checks(op, nonblocking, native, None)
    }

    /// Separate destination access checks when an intra-assignment control
    /// delays evaluation of the LHS. RHS access checks and conversion stay
    /// attached to the value evaluated before suspension.
    pub(super) fn assignment_value_with_deferred_checks(
        &mut self,
        op: &str,
        nonblocking: bool,
        native: (celox_sv_syntax::ExprId, celox_sv_syntax::ExprId),
        deferred_destination_checks: Option<&mut Vec<Expr>>,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let stmts =
            self.assignment_statements(op, nonblocking, native, deferred_destination_checks)?;
        reject_escaped_places(&stmts)?;
        Ok(stmts)
    }

    pub(super) fn assignment_statements(
        &mut self,
        op: &str,
        nonblocking: bool,
        native: (celox_sv_syntax::ExprId, celox_sv_syntax::ExprId),
        deferred_destination_checks: Option<&mut Vec<Expr>>,
    ) -> Result<Vec<Stmt>, AnalyzerError> {
        let (left, right) = native;
        // A compound assignment reads both operands as arithmetic or bitwise
        // values before writing the result (11.4.1).
        if op != "=" {
            for operand in [left, right] {
                virtual_interfaces::check_operator(
                    &self.tree,
                    self.session,
                    operand,
                    self.syntax().declarations(),
                    &self.dims,
                    op,
                )?;
                expression_binding::check_chandle_array_operand(
                    operand,
                    self.syntax().declarations(),
                    &self.tree,
                    self.session,
                    &self.dims,
                )?;
            }
        }
        // A pattern predicate in the value is prepared first, so the
        // conversion below substitutes its result (12.6.3).
        self.prepare_pattern_values(left)?;
        self.prepare_pattern_values(right)?;
        // A member of the options of a covergroup (IEEE 1800-2023 19.7) is
        // no variable the scope declares: its assignment is a coverage
        // operation of the covergroup.
        if let Some(covergroups::OptionAssignment {
            handle,
            mut set,
            get,
            member_type,
        }) = covergroups::option_assignment(
            &self.tree,
            self.session,
            left,
            right,
            op,
            nonblocking,
            self.syntax().declarations(),
            &self.dims,
        )? {
            let mut stmts = Vec::new();
            if let Some(mut get_expr) = get {
                // Compound assignment evaluates the receiver handle once before
                // reading the current option value and computing the update.
                if let Some((mut handle_expr, handle_ty)) = handle {
                    self.rename_expr(&mut handle_expr);
                    let handle_local = self.declare("$option_handle", handle_ty);
                    stmts.push(Stmt::Assign {
                        lhs: LValue::Ident(handle_local.clone()),
                        rhs: handle_expr,
                        nonblocking: false,
                    });
                    if let Expr::Call { args, .. } = &mut get_expr
                        && let Some(slot) = args.first_mut()
                    {
                        *slot = Some(Expr::Ident(handle_local.clone()));
                    }
                    if let Expr::Call { args, .. } = &mut set
                        && let Some(slot) = args.first_mut()
                    {
                        *slot = Some(Expr::Ident(handle_local));
                    }
                }
                if let Expr::Call { args, .. } = &mut set
                    && let Some(Some(rhs)) = args.get_mut(1)
                {
                    let rhs_expr = std::mem::replace(rhs, Expr::Literal("0".into()));
                    let mut combined = statements::assignment_op_value(
                        &self.tree,
                        self.session,
                        get_expr,
                        op,
                        rhs_expr,
                        &self.dims,
                    )?;
                    self.rename_expr(&mut combined);
                    *rhs = combined;
                }
            } else {
                self.rename_expr(&mut set);
            }
            // An `int` or `bit` member takes the value as a variable of its
            // type is assigned it (19.10): converted to the type, real
            // values rounded and x and z bits 0.
            if let Some(ty) = member_type
                && let Expr::Call { args, .. } = &mut set
                && let Some(Some(value)) = args.get_mut(1)
            {
                let local = self.declare("$option", ty);
                stmts.push(Stmt::Assign {
                    lhs: LValue::Ident(local.clone()),
                    rhs: std::mem::replace(value, Expr::Ident(local)),
                    nonblocking: false,
                });
            }
            stmts.push(Stmt::Eval(set));
            return Ok(stmts);
        }
        // Another predefined member of a covergroup is no variable either,
        // and is rejected as what it is.
        covergroups::value(
            &self.tree,
            self.session,
            left,
            self.syntax().declarations(),
            &self.dims,
            true,
        )?;
        if op != "="
            && unpacked_structs::value_struct(
                left,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
            )
            .is_some()
        {
            return Err(unsupported(format!(
                "operator `{op}` on an unpacked structure"
            )));
        }
        if op != "="
            && unpacked_structs::native_union(
                left,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
            )?
            .is_some()
        {
            return Err(unsupported(format!("operator `{op}` on an unpacked union")));
        }
        let declarations = self.syntax().declarations();
        // A chandle is only assigned (IEEE 1800-2023 6.14); the destinations
        // dispatched below write without `variable_lvalue`, so its target
        // check runs here.
        expression_binding::check_chandle_target(
            op == "=",
            left,
            &self.tree,
            declarations,
            &self.dims,
            self.session,
        )?;
        let chandle = expression_binding::native_chandle(
            &self.tree,
            left,
            declarations,
            &self.dims,
            self.session,
        );
        expression_binding::check_chandle_assignment(
            chandle,
            right,
            &self.tree,
            declarations,
            &self.dims,
            self.session,
        )?;
        // Every write to an enumerated place, whatever kind of place it
        // is, is judged before its kind writes it (6.19.3, 6.19.4).
        if op == "=" {
            assignments::check_enum_target(
                &self.tree,
                self.session,
                left,
                right,
                self.syntax().declarations(),
                &self.dims,
            )?;
        } else {
            assignments::check_enum_update(
                &self.tree,
                self.session,
                left,
                self.syntax().declarations(),
                &self.dims,
                op,
            )?;
        }
        if let Some(mut stmt) = containers::set(
            left,
            right,
            op,
            nonblocking,
            &self.tree,
            self.session,
            &self.dims,
        )? {
            if let Stmt::Eval(expr) = &mut stmt {
                self.rename_expr(expr);
            }
            return Ok(vec![stmt]);
        }
        if let Some(stmts) = self.stream_assignment(op, nonblocking, left, right)? {
            return Ok(stmts);
        }
        if let Some(parts) = self.concat_lvalue(left)? {
            if op == "=" {
                expression_binding::check_chandle_array_operand(
                    right,
                    self.syntax().declarations(),
                    &self.tree,
                    self.session,
                    &self.dims,
                )?;
            }
            let places = parts
                .iter()
                .any(|(_, part)| matches!(part, LValue::Object { .. }));
            if op != "=" && places {
                return Err(unsupported("compound assignment to a concatenation"));
            }
            if places {
                let targets = parts.into_iter().map(|(id, _)| id).collect();
                return self.concat_place_assignment(left, targets, right, nonblocking);
            }
            if op != "=" {
                for (id, part) in &parts {
                    // Each part is updated as a target of its own (IEEE
                    // 1800-2023 11.4.1), an enumerated one as one too
                    // (6.19.3, 6.19.4).
                    assignments::check_enum_update(
                        &self.tree,
                        self.session,
                        *id,
                        self.syntax().declarations(),
                        &self.dims,
                        op,
                    )?;
                    // The parts are read and then written: a select with an
                    // effectful call, a subroutine or a random function,
                    // would choose them twice.
                    if let LValue::Select { msb, lsb, .. } = part
                        && (has_effectful_call(msb) || has_effectful_call(lsb))
                    {
                        return Err(unsupported(
                            "compound assignment to a concatenation whose select has an effectful call",
                        ));
                    }
                }
            }
            let mut parts = parts.into_iter().map(|(_, part)| part).collect::<Vec<_>>();
            for part in &mut parts {
                self.rename_lvalue(part);
            }
            let value = self.native_value(right)?;
            // `{a, b} op= v` is `{a, b} = {a, b} op v` (IEEE 1800-2023
            // 11.4.1): the concatenation reads its parts (11.4.12).
            let rhs = if op == "=" {
                value
            } else {
                let read = Expr::Concat(
                    parts
                        .iter()
                        .map(|part| {
                            statements::expr_from_lvalue(
                                &self.tree,
                                &self.session.types,
                                part,
                                &self.dims,
                            )
                        })
                        .collect(),
                );
                statements::assignment_op_value(
                    &self.tree,
                    self.session,
                    read,
                    op,
                    value,
                    &self.dims,
                )?
            };
            return Ok(vec![Stmt::AssignConcat {
                parts,
                rhs,
                nonblocking,
            }]);
        }
        if op == "="
            && let Some(target) = array_compatibility::native_unpacked_shape(
                left,
                &self.tree,
                self.session,
                &self.dims,
            )
        {
            array_compatibility::check_native_unpacked_assignment(
                &self.tree,
                self.session,
                right,
                &target,
                || "assignment".into(),
                &self.dims,
            )?;
        }
        // An element of an array or a container of virtual interfaces is
        // given no target type below, so it is checked here (25.9).
        if op == "="
            && let Some(ty) = virtual_interfaces::native_type(
                &self.tree,
                self.session,
                left,
                self.syntax().declarations(),
                &self.dims,
            )
        {
            virtual_interfaces::check_assignment(
                &self.tree,
                self.session,
                right,
                self.syntax().declarations(),
                &self.dims,
                &ty,
            )?;
        }
        if let Some(stmts) = self.string_character_assignment(op, nonblocking, left, right)? {
            return Ok(stmts);
        }
        if let Some(stmts) = self.property_assignment(op, nonblocking, left, right)? {
            return Ok(stmts);
        }
        if let Some(stmt) = self.virtual_member_assignment(op, nonblocking, left, right)? {
            return Ok(vec![stmt]);
        }
        if let Some(stmt) = self.aggregate_assignment(op, nonblocking, left, right)? {
            return Ok(vec![stmt]);
        }
        if let Some(stmts) = self.element_struct_member_assignment(nonblocking, left, right)? {
            return Ok(stmts);
        }
        if op != "=" {
            self.reject_tagged_integral_target(left)?;
        }
        let (mut written, _) = self.native_lvalue(left, op == "=")?;
        if op == "="
            && !nonblocking
            && let LValue::Ident(name) = &written
            && let Some(storage) = self
                .dims
                .get(name)
                .and_then(|shape| shape.container())
                .cloned()
            && let Some(stmts) = self.fixed_array_copy(right, &storage, |this, value, _| {
                this.emit_assign(written.clone(), value, false)
            })?
        {
            return Ok(stmts);
        }
        // An assignment operator reads its target before its value is
        // evaluated, and writes the target it read: the address of a place
        // is evaluated once, before both (IEEE 1800-2023 11.4.1).
        let mut prelude = Vec::new();
        let place = matches!(written, LValue::Object { .. });
        // So is a select of a variable whose index calls a subroutine or a
        // function with effects (`m[next()] += 1`).
        let effectful_select = matches!(&written, LValue::Select { msb, lsb, .. }
            if has_effectful_call(msb) || has_effectful_call(lsb));
        let saved_effects = (
            self.dims.effect_values.clone(),
            self.dims.last_indices.clone(),
        );
        if place && op != "=" {
            self.save_destination(left, true, &mut prelude)?;
            written = self.native_lvalue(left, false)?.0;
        } else if effectful_select && op != "=" {
            self.save_runtime_destination(left, &mut prelude)?;
            written = self.native_lvalue(left, false)?.0;
        }
        if op != "="
            && expression_binding::native_string(
                &self.tree,
                self.session,
                left,
                self.syntax().declarations(),
                &self.dims,
            )
        {
            return Err(unsupported(format!("operator `{op}` on a string")));
        }
        let member_context = expression_binding::member_context(
            left,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
        )?;
        // A scalar real member or a real array uses a typed local. An
        // array of records is staged as a flat value, so selecting a real
        // from one of its records needs the same conversion as direct
        // access to a record array.
        let flat_member = member_context.as_ref().and_then(|(_, ty)| {
            (ty.unpacked_ranges().is_empty()
                && !matches!(&written, LValue::Object { place, .. }
                    if matches!(place.as_ref(), ObjectPlace::Member { r#type, .. }
                        if r#type.unpacked_struct().is_none())))
            .then_some(ty.kind())
        });
        let payload = match flat_member {
            Some(TypeKind::Real) => Some(vector_type(64, false)),
            Some(TypeKind::Shortreal | TypeKind::String) => Some(vector_type(32, false)),
            _ => None,
        };
        let mut rhs = if chandle {
            expression_binding::bind_chandle_value(
                right,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
                None,
            )?
        } else if op == "="
            && let Some((_, ty)) = &member_context
        {
            let mut shape = procedural::dimensions_from_type(ty);
            // An enumerated member of a union takes any value of its bits
            // (IEEE 1800-2023 6.19.3).
            if ty.has_enumeration()
                && assignments::union_member(
                    &self.tree,
                    self.session,
                    left,
                    self.syntax().declarations(),
                    &self.dims,
                )?
            {
                shape = shape.without_enum();
            }
            if !shape.unpacked.is_empty() {
                array_compatibility::check_native_unpacked_assignment(
                    &self.tree,
                    self.session,
                    right,
                    &shape,
                    || "assignment to a structure array member".into(),
                    &self.dims,
                )?;
                if !matches!(
                    self.tree
                        .declarations()
                        .expression(expression_binding::ungroup(
                            right,
                            self.syntax().declarations()
                        ))
                        .kind,
                    celox_sv_syntax::ExprKind::Pattern { target: None, .. }
                ) && let Some(actual) =
                    dimensions::operand_shape(right, &self.tree, self.session, &self.dims)?
                    && let Some((actual, target)) = array_compatibility::incompatible(
                        &self.tree,
                        self.session,
                        &actual,
                        &shape,
                        &self.dims,
                    )
                {
                    return Err(AnalyzerError::IncompatibleUnpackedArray {
                        context: "assignment to a structure array member".into(),
                        actual,
                        target,
                    });
                }
            }
            expression_binding::bind_value(
                right,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
                Some(&shape),
            )?
        } else if op == "="
            && matches!(written, LValue::Select { .. })
            && expression_binding::is_stream(right, self.syntax().declarations())
            && let Some(shape) =
                dimensions::operand_shape(left, &self.tree, self.session, &self.dims)?
        {
            // A stream fills the selected type, whose position may be known
            // only at run time (IEEE 1800-2023 11.4.14).
            expression_binding::bind_value(
                right,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
                Some(&shape),
            )?
        } else if op == "="
            && let Some(target) = array_compatibility::native_unpacked_shape(
                left,
                &self.tree,
                self.session,
                &self.dims,
            )
            && (matches!(
                self.tree
                    .declarations()
                    .expression(expression_binding::ungroup(
                        right,
                        self.syntax().declarations()
                    ))
                    .kind,
                celox_sv_syntax::ExprKind::Concatenation(_)
            ) || containers::held_array(
                right,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
            )
            .is_some())
        {
            // Bind an array concatenation or dynamically sized source in
            // the selected array's element type (7.6, 10.10).
            expression_binding::bind_value(
                right,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
                Some(&target),
            )?
        } else if op == "="
            && let Some(value) = expression_binding::selected_assignment(
                left,
                right,
                &written,
                &self.tree,
                self.session,
                &self.dims,
            )?
        {
            value
        } else if op == "=" {
            expression_binding::assigned(
                left,
                right,
                self.syntax().declarations(),
                &written,
                &self.tree,
                self.session,
                &self.dims,
            )?
        } else {
            // `A op= B` is `A = A op B` with the address of `A` evaluated
            // once (11.4.1): the read of a place, with its checks, comes
            // before `B`, into a local of the target's type.
            let read = if place {
                // Preserve bits until real_from_bits below, including
                // when saving the value before an effectful right side.
                let (source, unique) = match &payload {
                    Some(ty) => self.hidden(ty.clone()),
                    None => self.hidden_of(left)?,
                };
                let mut value = statements::expr_from_lvalue(
                    &self.tree,
                    &self.session.types,
                    &written,
                    &self.dims,
                );
                self.rename_expr(&mut value);
                prelude.push(Stmt::Assign {
                    lhs: LValue::Ident(unique),
                    rhs: value,
                    nonblocking: false,
                });
                Some(LValue::Ident(source))
            } else {
                None
            };
            let value = expression_binding::value(
                right,
                self.syntax().declarations(),
                &self.tree,
                self.session,
                &self.dims,
            )?;
            let lhs = statements::expr_from_lvalue(
                &self.tree,
                &self.session.types,
                read.as_ref().unwrap_or(&written),
                &self.dims,
            );
            statements::assignment_op_value(
                &self.tree,
                self.session,
                unpacked_structs::real_from_bits(flat_member, lhs),
                op,
                value,
                &self.dims,
            )?
        };
        if op == "="
            && expression_binding::native_string(
                &self.tree,
                self.session,
                left,
                self.syntax().declarations(),
                &self.dims,
            )
        {
            rhs = expression_binding::string_operand(rhs, &self.dims);
        }
        if let Some(kind @ (TypeKind::Real | TypeKind::Shortreal)) = flat_member {
            rhs = unpacked_structs::real_bits(kind == TypeKind::Shortreal, rhs);
        }
        // Preserve assignment sizing before checked accesses introduce a temporary
        // (IEEE 1800-2023 11.8.2), using the selected destination width.
        // A two-state member of a four-state packed struct also drops unknown bits.
        if matches!(
            statements::variable_view(&written, &self.dims).0,
            LValue::Select {
                is_2state: true,
                ..
            }
        ) || member_context
            .as_ref()
            .is_some_and(|(guards, _)| !guards.is_empty())
        {
            rhs = coerce_procedural_assignment_rhs(&self.tree, rhs, &written, &self.dims);
        }
        // A class property or container element is written through its
        // object. An assignment evaluates its value, into a local of the
        // target's type, before the target's address, which it evaluates
        // with the values it has when it is written (4.9.3); an assignment
        // operator evaluated the address already.
        if place {
            if nonblocking {
                return Err(unsupported(
                    "nonblocking assignment to a class property or container element",
                ));
            }
            // A selected row still has unpacked dimensions. Stage the
            // value using the selected member's type, retaining its bounds
            // and its element type while evaluating the destination.
            let (source, unique) = match (&member_context, payload) {
                (_, Some(ty)) => self.hidden(ty),
                (Some((_, ty)), _) if !ty.unpacked_ranges().is_empty() => self.hidden(ty.clone()),
                _ => self.hidden_of(left)?,
            };
            self.rename_expr(&mut rhs);
            prelude.push(Stmt::Assign {
                lhs: LValue::Ident(unique),
                rhs,
                nonblocking: false,
            });
            if op == "=" {
                self.save_destination(left, false, &mut prelude)?;
                written = self.native_lvalue(left, true)?.0;
            }
            prelude.extend(self.emit_assign(written, Expr::Ident(source), nonblocking)?);
            (self.dims.effect_values, self.dims.last_indices) = saved_effects;
            return Ok(prelude);
        }
        let mut guards =
            unpacked_structs::member_tag_checks(left, self.syntax().declarations(), &self.dims);
        guards.extend(member_context.into_iter().flat_map(|(guards, _)| guards));
        if let Some(deferred) = deferred_destination_checks {
            *deferred = guards;
        } else if !guards.is_empty()
            && let Some(shape) = packed_structs::real_leaf(&written, &self.dims)
        {
            rhs = packed_structs::checked_real(guards, rhs, shape.shortreal);
        } else {
            rhs = packed_structs::checked_value(guards, rhs, &self.tree, &self.dims)?;
        }
        // The operands of a select an assignment operator evaluated once,
        // before its value (11.4.1).
        prelude.extend(self.emit_assign(written, rhs, nonblocking)?);
        (self.dims.effect_values, self.dims.last_indices) = saved_effects;
        Ok(prelude)
    }

    /// The statements of `written = rhs`, both before renaming. Every
    /// assignment of a bound target is emitted here: a class property or
    /// container element, whose address the caller evaluated, is written
    /// through its object (`place_assignment`).
    pub(super) fn emit_assign(
        &mut self,
        written: LValue,
        mut rhs: Expr,
        nonblocking: bool,
    ) -> Converted<Vec<Stmt>> {
        match written {
            LValue::Object {
                place,
                select,
                guards,
                whole,
            } => self.place_assignment(*place, *select, guards, whole, rhs, nonblocking),
            mut lhs => {
                self.rename_lvalue(&mut lhs);
                if nonblocking
                    && matches!(
                        &rhs,
                        Expr::Call {
                            callee: Callee::String(StringOp::Putc),
                            ..
                        }
                    )
                    && !self.design_storage(lhs.name())
                    // Static subroutine formals are registered before their
                    // persistent storage is hoisted from the completed body.
                    && !self.owner.as_ref().and_then(|owner| self.state.subroutine_statics.get(owner))
                        .is_some_and(|statics| statics.values().any(|(name, _)| name == lhs.name()))
                {
                    return Err(unsupported(
                        "nonblocking character assignment to an automatic string",
                    ));
                }
                self.rename_expr(&mut rhs);
                Ok(vec![Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking,
                }])
            }
        }
    }

    /// An assignment to a whole variable or member of unpacked structure
    /// type, which writes each of its leaf variables (IEEE 1800-2023 7.2).
    pub(super) fn aggregate_assignment(
        &mut self,
        op: &str,
        nonblocking: bool,
        left: celox_sv_syntax::ExprId,
        right: celox_sv_syntax::ExprId,
    ) -> Result<Option<Stmt>, AnalyzerError> {
        let Ok(written) = expression_binding::variable_lvalue(
            left,
            self.syntax().declarations(),
            &self.tree,
            self.session,
            &self.dims,
            op == "=",
        ) else {
            return Ok(None);
        };
        let LValue::Ident(name) = &written else {
            return Ok(None);
        };
        let Some(mut parts) = unpacked_structs::targets(name, &self.dims) else {
            return Ok(None);
        };
        if op != "=" {
            return Err(unsupported(format!(
                "operator `{op}` on an unpacked structure"
            )));
        }
        let mut rhs = expression_binding::expression(
            right,
            self.syntax().declarations(),
            &written,
            &self.tree,
            self.session,
            &self.dims,
        )?;
        unpacked_structs::check_assignment(name, right, &self.tree, self.session, &self.dims)?;
        let guards =
            unpacked_structs::member_tag_checks(left, self.syntax().declarations(), &self.dims);
        rhs = packed_structs::checked_value(guards, rhs, &self.tree, &self.dims)?;
        parts.iter_mut().for_each(|part| self.rename_lvalue(part));
        self.rename_expr(&mut rhs);
        Ok(Some(Stmt::AssignConcat {
            parts,
            rhs,
            nonblocking,
        }))
    }

    /// `str[i] = c`, which replaces one character like `str.putc(i, c)`
    /// (IEEE 1800-2023 6.16.2).
    pub(super) fn string_character_assignment(
        &mut self,
        op: &str,
        nonblocking: bool,
        left: celox_sv_syntax::ExprId,
        right: celox_sv_syntax::ExprId,
    ) -> Result<Option<Vec<Stmt>>, AnalyzerError> {
        let native = self.syntax().declarations();
        let celox_sv_syntax::ExprKind::Select {
            expression,
            dimension,
        } = &native
            .expression(expression_binding::ungroup(left, native))
            .kind
        else {
            return Ok(None);
        };
        if !expression_binding::native_string(
            &self.tree,
            self.session,
            *expression,
            native,
            &self.dims,
        ) {
            return Ok(None);
        }
        let celox_sv_syntax::DimensionKind::Index(index) = dimension.kind else {
            return Err(unsupported("part-select of a string"));
        };
        if op != "=" {
            return Err(unsupported(format!(
                "operator `{op}` on a string character"
            )));
        }
        for (id, op) in [(index, "index"), (right, "character assignment")] {
            virtual_interfaces::check_operator(
                &self.tree,
                self.session,
                id,
                native,
                &self.dims,
                op,
            )?;
        }
        let index = expression_binding::value(index, native, &self.tree, self.session, &self.dims)?;
        let character =
            expression_binding::value(right, native, &self.tree, self.session, &self.dims)?;
        self.string_update(
            *expression,
            StringOp::Putc,
            vec![index, character],
            nonblocking,
        )
        .map(Some)
    }

    /// A dynamic array or queue can replace a stored fixed-size array only
    /// when their lengths match (7.6). Capture the source before looking up
    /// its size, and execute the destination store only on the matching path.
    fn fixed_array_copy(
        &mut self,
        right: celox_sv_syntax::ExprId,
        target: &ContainerType,
        store: impl FnOnce(&mut Self, Expr, &mut Vec<Stmt>) -> Converted<Vec<Stmt>>,
    ) -> Converted<Option<Vec<Stmt>>> {
        let Some(size) = target.fixed_size() else {
            return Ok(None);
        };
        let native = self.syntax().declarations();
        let Some(source) =
            containers::native_type(right, native, &self.tree, self.session, &self.dims)?
                .filter(|source| source.fixed.is_none())
        else {
            return Ok(None);
        };
        containers::check_fixed_compatible(
            right,
            &self.tree,
            self.session,
            &self.dims,
            target,
            "fixed-size array assignment",
        )?;
        let value = self.native_value(right)?;
        let (_, saved) = self.hidden(containers::of((*source).clone()));
        let handle = Expr::Ident(saved.clone());
        let mut body = vec![Stmt::Local {
            name: saved,
            init: Some(value),
        }];
        let assigned = store(self, containers::convert(handle.clone(), target), &mut body)?;
        body.push(containers::guard_fixed_size(
            handle,
            &source.layout,
            size,
            assigned,
            Vec::new(),
        ));
        Ok(Some(body))
    }

    /// An assignment to a property of a class object: `h.p = v`, or `p = v`
    /// inside a method of its class (IEEE 1800-2023 8.5).
    pub(super) fn property_assignment(
        &mut self,
        op: &str,
        nonblocking: bool,
        left: celox_sv_syntax::ExprId,
        right: celox_sv_syntax::ExprId,
    ) -> Result<Option<Vec<Stmt>>, AnalyzerError> {
        let native = self.syntax().declarations();
        let Some((property, receiver)) = expression_binding::object_property(
            &self.tree,
            self.session,
            left,
            native,
            &self.dims,
        )?
        else {
            return Ok(None);
        };
        // A property of integral type is a place of the ordinary target
        // (`expression_binding::object_place`).
        if property.field.handle.is_none()
            && property.r#type.container().is_none()
            && !property.r#type.is_unpacked_struct_in(&self.session.types)
        {
            return Ok(None);
        }
        if nonblocking {
            return Err(unsupported("nonblocking assignment to a class property"));
        }
        // An embedded covergroup is assigned in the `new` method of its
        // class alone (IEEE 1800-2023 19.4). There the subroutine that
        // constructs it takes the object being constructed, so only `this`
        // names the variable: through another handle of the class, which
        // the standard does not exclude, it is not supported.
        if let Some(receiver) = receiver
            && !matches!(
                &native.expression(expression_binding::ungroup(receiver, native)).kind,
                celox_sv_syntax::ExprKind::Name(name) if name.spelling == classes::THIS
            )
            && covergroups::embedded_property(&property, &self.session.types)
        {
            if self.dims.constructor
                && self.dims.class_scope.as_deref() == Some(property.owner.as_str())
            {
                return Err(unsupported(
                    "covergroup embedded in a class assigned through another handle than `this` (IEEE 1800-2023 19.4)",
                ));
            }
            return Err(AnalyzerError::CovergroupAssignment {
                owner: property.owner.clone(),
                name: property.name.clone(),
            });
        }
        let handle = expression_binding::object_receiver(
            &self.tree,
            self.session,
            receiver,
            native,
            &self.dims,
        )?;
        let target = dimensions_from_type(&property.r#type);
        let bind = |session: &mut Session, right| {
            expression_binding::bind_value(
                right,
                native,
                &self.tree,
                session,
                &self.dims,
                Some(&target),
            )
        };
        if let Some(storage) = property.storage.as_deref() {
            if op != "=" {
                return Err(unsupported(
                    "compound assignment to an unpacked array property",
                ));
            }
            if let Some(stmts) = self.fixed_array_copy(right, storage, |this, value, before| {
                // The assignment evaluates a receiver with side effects once,
                // even when its fixed property cannot take the source length.
                let receiver = if inlining::effectful(&handle) {
                    let ty = classes::handle(&mut this.session.types, &property.owner);
                    let (_, name) = this.hidden(ty);
                    let mut receiver = handle.clone();
                    this.rename_expr(&mut receiver);
                    before.push(Stmt::Local {
                        name: name.clone(),
                        init: Some(receiver),
                    });
                    Expr::Ident(name)
                } else {
                    handle.clone()
                };
                Ok(vec![this.property_store(&property, receiver, op, value)?])
            })? {
                return Ok(Some(stmts));
            }
            let value =
                containers::fixed_assignment(right, &self.tree, self.session, &self.dims, storage)?;
            return Ok(Some(vec![
                self.property_store(&property, handle, op, value)?,
            ]));
        }
        if let Some(container) = property.r#type.container().map(|c| &**c) {
            if op != "=" {
                return Err(unsupported("compound assignment to a container property"));
            }
            let value =
                containers::assignment(right, &self.tree, self.session, &self.dims, container)?;
            return Ok(Some(vec![
                self.property_store(&property, handle, op, value)?,
            ]));
        }
        let mut value = match property.r#type.class_in(&self.session.types) {
            Some(class) if op == "=" => {
                match expression_binding::object_constructor(
                    &self.tree,
                    self.session,
                    right,
                    native,
                    &self.dims,
                    &class,
                )? {
                    Some(call) => call,
                    None => {
                        expression_binding::check_handle_assignment(
                            &self.tree,
                            self.session,
                            right,
                            native,
                            &self.dims,
                            &class,
                            || format!("assignment to property `{}`", property.name),
                        )?;
                        bind(self.session, right)?
                    }
                }
            }
            _ if op == "=" => bind(self.session, right)?,
            _ => expression_binding::value(right, native, &self.tree, self.session, &self.dims)?,
        };
        if property.field.handle == Some(system_functions::HandleProperty::String)
            && !property.string_array_field()
        {
            if op != "=" {
                return Err(unsupported(format!("operator `{op}` on a string")));
            }
            value = expression_binding::string_operand(value, &self.dims);
        }
        Ok(Some(vec![
            self.property_store(&property, handle, op, value)?,
        ]))
    }

    fn virtual_write(&mut self, left: celox_sv_syntax::ExprId) -> Converted<Option<VirtualWrite>> {
        let native = self.syntax().declarations();
        let (handle, ty, member, selected) = match virtual_interfaces::native_member(
            &self.tree,
            self.session,
            left,
            native,
            &self.dims,
        )
        .transpose()?
        {
            Some((handle, ty, member)) => (handle, ty, member, None),
            None => match virtual_interfaces::native_selected_member(
                &self.tree,
                self.session,
                left,
                native,
                &self.dims,
            )? {
                // The select is bound against the member's template.
                Some((handle, ty, member)) => {
                    let lowered = expression_binding::variable_lvalue(
                        left,
                        native,
                        &self.tree,
                        self.session,
                        &self.dims,
                        false,
                    )?;
                    let mut renamed = lowered.clone();
                    self.rename_lvalue(&mut renamed);
                    (handle, ty, member, Some((lowered, renamed)))
                }
                None => return Ok(None),
            },
        };
        clocking::reject_write(left, native, &self.tree, self.session, &self.dims)?;
        let (found, _) = virtual_interfaces::member(self.session, &ty, &member)?;
        let found = found.clone();
        virtual_interfaces::check_write(self.session, &ty, &member)?;
        if found.is_net {
            return Err(unsupported(format!(
                "procedural assignment to net `{member}` through a virtual interface"
            )));
        }
        let target = found.type_in(&mut self.session.types);
        Ok(Some(VirtualWrite {
            handle,
            ty,
            member,
            target,
            selected,
        }))
    }

    pub(super) fn virtual_string_update(
        &mut self,
        string: celox_sv_syntax::ExprId,
        op: &StringOp,
        args: &[Expr],
        nonblocking: bool,
    ) -> Converted<Option<Stmt>> {
        let Some(write) = self.virtual_write(string)? else {
            return Ok(None);
        };
        let handle = self.native_value(write.handle)?;
        let template = virtual_interfaces::template(&write.ty.key(), &write.member);
        let mut args = args.to_vec();
        for arg in &mut args {
            self.rename_expr(arg);
        }
        virtual_interfaces::dispatch(
            self.session,
            handle,
            &write.ty,
            &write.member,
            |_, signal| {
                let lhs = write.lhs(&template, signal)?;
                let LValue::Ident(name) = &lhs else {
                    return Err(unsupported(format!(
                        "string method `{op}` on an array element"
                    )));
                };
                let receiver = (*op == StringOp::Putc).then(|| Expr::Ident(name.clone()));
                let rhs = expression_binding::string_call(
                    op.clone(),
                    receiver.into_iter().chain(args.iter().cloned()).collect(),
                );
                Ok(vec![Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking,
                }])
            },
        )
        .map(Some)
    }

    /// An assignment to a member of the interface instance that a virtual
    /// interface denotes, `h.m = v` or `h.m <= v` (IEEE 1800-2023 25.9).
    pub(super) fn virtual_member_assignment(
        &mut self,
        op: &str,
        nonblocking: bool,
        left: celox_sv_syntax::ExprId,
        right: celox_sv_syntax::ExprId,
    ) -> Result<Option<Stmt>, AnalyzerError> {
        let Some(write) = self.virtual_write(left)? else {
            return Ok(None);
        };
        if op != "=" {
            self.reject_tagged_integral_target(left)?;
        }
        let VirtualWrite {
            handle,
            ty,
            member,
            target,
            selected,
        } = &write;
        let native = self.syntax().declarations();
        // As on a local variable, a field supplies the assignment context
        // and a write through a tagged union must check the active tag.
        let (mut guards, context) = if selected.is_none() {
            (Vec::new(), Some(dimensions_from_type(target)))
        } else if (target.has_packed_members() || target.structure_identity().is_some())
            && let Some((guards, ty)) = expression_binding::member_context(
                left,
                native,
                &self.tree,
                self.session,
                &self.dims,
            )?
        {
            let mut shape = dimensions_from_type(&ty);
            if ty.has_enumeration()
                && assignments::union_member(&self.tree, self.session, left, native, &self.dims)?
            {
                shape = shape.without_enum();
            }
            (guards, Some(shape))
        } else {
            (Vec::new(), None)
        };
        for guard in &mut guards {
            self.rename_expr(guard);
        }
        let mut value = match (selected, op) {
            (Some((written, _)), "=") if context.is_none() => expression_binding::expression(
                right,
                native,
                written,
                &self.tree,
                self.session,
                &self.dims,
            )?,
            (_, "=") => expression_binding::bind_value(
                right,
                native,
                &self.tree,
                self.session,
                &self.dims,
                context.as_ref(),
            )?,
            _ => expression_binding::value(right, native, &self.tree, self.session, &self.dims)?,
        };
        let mut handle =
            expression_binding::value(*handle, native, &self.tree, self.session, &self.dims)?;
        self.rename_expr(&mut handle);
        self.rename_expr(&mut value);
        let template = virtual_interfaces::template(&ty.key(), member);
        let stmt =
            virtual_interfaces::dispatch(self.session, handle, ty, member, |session, signal| {
                let checks: Vec<_> = guards
                    .iter()
                    .cloned()
                    .map(|guard| virtual_interfaces::rename(guard, &template, &signal))
                    .collect();
                let lhs = write.lhs(&template, signal)?;
                // A write of an entire record updates all the leaves of
                // the selected instance, using a single evaluation of rhs.
                if let LValue::Ident(name) = &lhs
                    && let Some(parts) = unpacked_structs::targets(name, &self.dims)
                {
                    if op != "=" {
                        return Err(unsupported(format!(
                            "operator `{op}` on an unpacked structure"
                        )));
                    }
                    unpacked_structs::check_assignment(
                        name, right, &self.tree, session, &self.dims,
                    )?;
                    return Ok(vec![Stmt::AssignConcat {
                        parts,
                        rhs: value.clone(),
                        nonblocking,
                    }]);
                }
                let rhs = if op == "=" {
                    value.clone()
                } else {
                    assignment_op_expr(&self.tree, session, &lhs, op, value.clone(), &self.dims)?
                };
                // A checked expression has a fixed width. Supply the
                // selected field's context first, just as on a local write.
                let rhs = if !checks.is_empty()
                    || matches!(
                        lhs,
                        LValue::Select {
                            is_2state: true,
                            ..
                        }
                    ) {
                    coerce_procedural_assignment_rhs(&self.tree, rhs, &lhs, &self.dims)
                } else {
                    rhs
                };
                let rhs = packed_structs::checked_value(checks, rhs, &self.tree, &self.dims)?;
                Ok(vec![Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking,
                }])
            })?;
        Ok(Some(stmt))
    }

    /// `h.p op value`: a store of `value` into property `property` of the
    /// object `handle`, combined with its old value by a compound `op`.
    pub(super) fn property_store(
        &self,
        property: &classes::Property,
        handle: Expr,
        op: &str,
        mut value: Expr,
    ) -> Result<Stmt, AnalyzerError> {
        expression_binding::check_writable(property, &self.dims, &self.session.types)?;
        if op != "=" {
            let operator = match op.strip_suffix('=') {
                Some("+") => BinaryOp::Add,
                Some("-") => BinaryOp::Sub,
                Some("*") => BinaryOp::Mul,
                Some("/") => BinaryOp::Div,
                Some("%") => BinaryOp::Mod,
                Some("&") => BinaryOp::BitAnd,
                Some("|") => BinaryOp::BitOr,
                Some("^") => BinaryOp::BitXor,
                Some("<<") | Some("<<<") => BinaryOp::Shl,
                Some(">>") => BinaryOp::Shr,
                Some(">>>") => BinaryOp::Sar,
                _ => return Err(unsupported(format!("assignment operator `{op}`"))),
            };
            value = Expr::Binary {
                left: Box::new(classes::object_call(
                    system_functions::ObjectOp::Load(property.field),
                    vec![handle.clone()],
                )),
                op: operator,
                right: Box::new(value),
            };
        }
        let mut store = classes::object_call(
            system_functions::ObjectOp::Store(property.field),
            vec![handle, value],
        );
        self.rename_expr(&mut store);
        Ok(Stmt::Eval(store))
    }
}

/// Whether `expr` calls a subroutine or another function whose calls have
/// effects, such as `$urandom` (see [`Callee::is_effectful`]).
fn has_effectful_call(expr: &ConstExpr) -> bool {
    match expr {
        ConstExpr::Function { callee, args, .. } => {
            callee.is_effectful() || args.iter().any(has_effectful_call)
        }
        ConstExpr::Literal(_) | ConstExpr::Ident(_) => false,
        ConstExpr::Select { expr, bit } => has_effectful_call(expr) || has_effectful_call(bit),
        ConstExpr::SelectRange { expr, msb, lsb, .. } => {
            has_effectful_call(expr) || has_effectful_call(msb) || has_effectful_call(lsb)
        }
        ConstExpr::Resize { expr, .. } | ConstExpr::Unary { expr, .. } => has_effectful_call(expr),
        ConstExpr::Binary { left, right, .. } => {
            has_effectful_call(left) || has_effectful_call(right)
        }
        ConstExpr::Mux {
            condition,
            then_expr,
            else_expr,
        } => {
            has_effectful_call(condition)
                || has_effectful_call(then_expr)
                || has_effectful_call(else_expr)
        }
    }
}
