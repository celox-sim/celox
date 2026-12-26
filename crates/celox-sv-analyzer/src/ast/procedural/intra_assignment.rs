//! Intra-assignment controls (IEEE 1800-2023 9.4.5, 10.4.1, 10.4.2).
use super::*;
use celox_sv_syntax::{ExprId, TimingControlId};

impl BodyBuilder<'_, '_, '_> {
    /// Each execution needs fresh lexical cells for the indices of a
    /// pending write. Reusing the locals would retarget earlier writes
    /// in a loop (10.4.2, 14.16).
    pub(super) fn capture_pending_indices(
        &mut self,
        target: ExprId,
        output: &mut Vec<Stmt>,
    ) -> Converted<()> {
        let (_, indices, _) = self.destination_operands(target, true, false);
        for index in indices.into_iter().rev() {
            let (name, value) = self.saved_operand(index)?;
            output.push(Stmt::Local {
                name,
                init: Some(value),
            });
        }
        Ok(())
    }

    pub(super) fn intra_assignment(
        &mut self,
        operator: &str,
        nonblocking: bool,
        left: ExprId,
        right: ExprId,
        control: Option<TimingControlId>,
        repeat_count: Option<ExprId>,
    ) -> Converted<Vec<Stmt>> {
        if operator != "=" && !nonblocking {
            return Err(unsupported("compound assignment with a timing control"));
        }
        let control = control.ok_or_else(crate::ast::timing::disagreement)?;
        let native = self.syntax().declarations();
        if native.timing_control(control).cycle_delay(native).is_some() {
            return Err(AnalyzerError::InvalidClocking(
                "an intra-assignment cycle delay requires a synchronous drive of a clockvar (IEEE 1800-2023 14.11, 14.16)".into()
            ));
        }
        // A nonblocking assignment with an intra-assignment delay evaluates
        // its right-hand side now and schedules the update for later; it
        // does not suspend, so an `always` body may contain it (IEEE
        // 1800-2023 9.4.5, 10.4.2).
        let delayed = nonblocking
            && repeat_count.is_none()
            && matches!(
                self.syntax().declarations().timing_control(control).kind,
                celox_sv_syntax::TimingControlKind::Delay { .. }
            );
        if !delayed {
            self.allow_timing("intra-assignment timing control")?;
        }
        if self.implicit_event_control(control)? {
            return Err(unsupported("implicit intra-assignment event control"));
        }
        // A nonblocking event control can outlive the task activation
        // (IEEE 1800-2023 13.3.2). The repeat count and RHS, in contrast,
        // are sampled by the issuing task and can read its locals.
        if nonblocking && !delayed && self.subroutine && self.automatic {
            let native = self.syntax().declarations();
            let event = native.timing_control(control);
            for id in self.tree.spans().expressions.within(&[event.tokens]) {
                if let celox_sv_syntax::ExprKind::Name(name) = &native.expression(id).kind
                    && let Some(local) = self
                        .names
                        .lookup(&instances::normalize_identifier(&name.spelling))
                    && !self.design_storage(local)
                {
                    return Err(AnalyzerError::Parse(format!(
                        "automatic task variable `{}` in a nonblocking assignment event control (IEEE 1800-2023 13.3.2)",
                        name.value()
                    )));
                }
            }
        }
        let mut output = self.effects(&[right])?;
        self.prepare_pattern_values(right)?;
        output.append(&mut self.pattern_prelude);
        let mut target_effects = self.effects(&[left])?;
        self.prepare_pattern_values(left)?;
        target_effects.append(&mut self.pattern_prelude);
        let shape = if let Some(shape) =
            dimensions::operand_shape(left, &self.tree, self.session, &self.dims)?
        {
            shape
        } else if matches!(
            self.syntax()
                .declarations()
                .expression(expression_binding::ungroup(
                    left,
                    self.syntax().declarations()
                ))
                .kind,
            celox_sv_syntax::ExprKind::Concatenation(_)
        ) {
            // A dynamic unpacked index need not have a static shape. The
            // packed concatenation still determines the sampled value type.
            let native = self.syntax().declarations();
            let ty = expression_types::type_of(&self.tree, self.session, left, native, &self.dims)?;
            let semantic_types::TyData::Packed(packed) = self.session.types.data(ty) else {
                return Err(unsupported("nonintegral intra-assignment concatenation"));
            };
            let width = usize::try_from(packed.bits())
                .map_err(|_| unsupported("intra-assignment concatenation width"))?;
            dimensions_from_type(&vector_type(width, false))
        } else {
            return Err(unsupported("intra-assignment target type"));
        };
        let target_type = shape
            .type_id(
                &mut self.session.types,
                &self.tree.functions,
                &self.dims.const_env,
            )
            .ok_or_else(|| unsupported("intra-assignment target type"))?;
        let integral = self.session.types.is_integral(target_type);
        let scalar_value = matches!(
            self.session.types.data(target_type),
            semantic_types::TyData::Real
                | semantic_types::TyData::Shortreal
                | semantic_types::TyData::String
        );
        if type_names::declared_type(&shape)
            .is_some_and(|ty| matches!(ty.kind, TypeKind::Process | TypeKind::Event))
            || !(integral || scalar_value)
        {
            return Err(unsupported("nonintegral intra-assignment target"));
        }
        if delayed {
            self.delayed_nonblocking = true;
            let delay = self.native_timing_control(control);
            self.delayed_nonblocking = false;
            let delay = delay?;
            output.extend(target_effects);
            let (indices, assignment) =
                timed_target(self.assignment_value("=", true, (left, right))?)?;
            output.extend(indices);
            output.push(Stmt::DelayedNonblocking {
                control: Box::new(delay),
                assignment: Box::new(assignment),
                drive: None,
            });
            return Ok(output);
        }
        if nonblocking {
            output.append(&mut target_effects);
            // Sample indices before the event, including those in individual
            // parts of a concatenated target (IEEE 1800-2023 10.4.2).
            let mut targets = vec![left];
            while let Some(target) = targets.pop() {
                let native = self.syntax().declarations();
                if let celox_sv_syntax::ExprKind::Concatenation(parts) = &native
                    .expression(expression_binding::ungroup(target, native))
                    .kind
                {
                    targets.extend(parts.iter().rev());
                    continue;
                }
                self.capture_pending_indices(target, &mut output)?;
            }
        }
        let mut destination_checks = Vec::new();
        let (indices, mut assignment) = timed_target(self.assignment_value_with_deferred_checks(
            "=",
            nonblocking,
            (left, right),
            (!nonblocking).then_some(&mut destination_checks),
        )?)?;
        let rhs = match &mut assignment {
            Stmt::Assign { rhs, .. } | Stmt::AssignConcat { rhs, .. } => rhs,
            _ => return Err(unsupported("complex intra-assignment target")),
        };
        // Sample the byte at issue. Keep the character operation so publication
        // edits the string value that is current when the event fires.
        let rhs = match rhs {
            Expr::Call {
                callee: Callee::String(StringOp::Putc),
                args,
                ..
            } => args
                .last_mut()
                .and_then(Option::as_mut)
                .expect("putc has a byte argument"),
            value => value,
        };
        let (saved_source, saved) = if scalar_value {
            self.hidden_of(left)?
        } else {
            let ty = shape
                .pattern_type(&self.tree.functions, &self.dims)
                .ok_or_else(|| unsupported("intra-assignment target type"))?;
            self.hidden(ty)
        };
        // A blocking assignment checks destination tags at the eventual write.
        // Nonblocking assignment destination checks were captured at issue.
        let mut sampled = packed_structs::checked_value(
            destination_checks,
            Expr::Ident(saved_source),
            &self.tree,
            &self.dims,
        )?;
        self.rename_expr(&mut sampled);
        let source = std::mem::replace(rhs, sampled);
        if nonblocking {
            // A new cell on every execution, retained by this observer even
            // if its issuer returns or issues the same assignment again.
            output.push(Stmt::Local {
                name: saved,
                init: Some(source),
            });
        } else {
            output.push(Stmt::Assign {
                lhs: LValue::Ident(saved),
                rhs: source,
                nonblocking: false,
            });
        }
        let mut after = self.repeated_control(control, repeat_count, nonblocking, &mut output)?;
        after.extend(target_effects);
        after.extend(indices);
        after.push(assignment);
        if nonblocking {
            output.push(super::timing::arm(after));
        } else {
            output.extend(after);
        }
        Ok(output)
    }
}

/// Fixed string elements capture their array indices in a prelude before
/// the final character assignment. Other timed targets have one assignment.
fn timed_target(mut statements: Vec<Stmt>) -> Converted<(Vec<Stmt>, Stmt)> {
    let Some(assignment) = statements.pop() else {
        return Err(unsupported("complex intra-assignment target"));
    };
    if !statements.is_empty()
        && !matches!(
            &assignment,
            Stmt::Assign {
                rhs: Expr::Call {
                    callee: Callee::String(StringOp::Putc),
                    ..
                },
                ..
            }
        )
    {
        return Err(unsupported("complex intra-assignment target"));
    }
    Ok((statements, assignment))
}

#[cfg(test)]
mod tests {
    use crate::{AnalyzerError, analyze_source};
    use std::path::Path;

    #[test]
    fn keeps_unimplemented_assignment_controls_explicit() {
        for (declarations, statement, diagnostic) in [
            (
                "bit a,b,clk; string n=\"x\";",
                "a = repeat(n) @(posedge clk) b;",
                "nonnumeric intra-assignment repeat count",
            ),
            (
                "bit a,b,clk; event e;",
                "a = repeat(e) @(posedge clk) b;",
                "nonnumeric intra-assignment repeat count",
            ),
            (
                "bit a,b,clk; process p;",
                "a = repeat(p) @(posedge clk) b;",
                "nonnumeric intra-assignment repeat count",
            ),
            (
                "bit a,b;",
                "a = @* b;",
                "implicit intra-assignment event control",
            ),
        ] {
            let source =
                format!("module Top; {declarations} initial begin {statement} end endmodule");
            let error = analyze_source(&source, Path::new("intra-unsupported.sv")).unwrap_err();
            assert!(
                error.to_string().contains(diagnostic),
                "{statement}: {error}"
            );
        }
    }

    #[test]
    fn automatic_task_variables_cannot_outlive_a_nonblocking_assignment() {
        let check = |body| {
            let source = format!(
                "module M; bit q, clk; task automatic t(input bit en);
                 begin : scope bit tmp; static bit s; {body} end endtask endmodule"
            );
            analyze_source(&source, Path::new("automatic-event.sv"))
        };
        for body in ["q <= @(tmp) 0;", "q <= @(posedge clk iff en) 0;"] {
            let error = check(body).unwrap_err();
            assert!(
                error.to_string().contains("automatic task variable"),
                "{body}: {error}"
            );
        }
        for body in [
            "q = @(tmp) en;",
            "q <= @(s) en;",
            "q <= repeat(en) @(clk) tmp;",
        ] {
            check(body).unwrap_or_else(|error| panic!("{body}: {error}"));
        }
    }

    #[test]
    fn controls_still_require_a_process_that_can_suspend() {
        for body in [
            "always_comb a = #1 b;",
            "always_ff @(posedge clk) a = #1 b;",
            "function automatic bit f(); f = #1 b; endfunction initial a=f();",
            "final begin if(0) a = #1 b; end",
        ] {
            let source = format!("module Top; bit clk,a,b; {body} endmodule");
            let error = analyze_source(&source, Path::new("intra-context.sv")).unwrap_err();
            if body.starts_with("final") {
                assert!(
                    matches!(&error, AnalyzerError::Unsupported(text) if text == "timing control in a final procedure"),
                    "{body}: {error}"
                );
            } else {
                assert!(
                    matches!(
                        error.source_error(),
                        AnalyzerError::TimingControlOutsideProcess { .. }
                    ),
                    "{body}: {error}"
                );
            }
        }
    }
}
