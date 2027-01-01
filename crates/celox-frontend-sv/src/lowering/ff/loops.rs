//! Loops: unrolled when the trip count is a small constant, SIR loops otherwise.

use super::*;

impl Ff<'_, '_> {
    pub(super) fn exec_loop(
        &mut self,
        kind: &sv::ir::LoopKind<sv::ir::Expr>,
        init: &[sv::ir::Stmt],
        condition: Option<&sv::ir::Expr>,
        step: &[sv::ir::Stmt],
        body: &[sv::ir::Stmt],
    ) -> Result<bool, sv::AnalyzerError> {
        if !(self.observation.observe_blocking_assignments && self.kernel.is_some())
            // A suspended loop needs one stable continuation per control.
            // Runtime loops also retain the live induction variable.
            && (!self.sites.locations.enabled() || runs_without_others(body))
            && let sv::ir::LoopKind::For = kind
            && let Some(canonical) = canonical_for_loop(init, condition, step)
            && !self.m.armed_inputs.contains(&canonical.var)
            // A variable that other processes can read or write has its
            // value at each iteration only while none of them can run.
            && self
                .m
                .id(&canonical.var)
                .is_some_and(|id| self.m.is_hidden(id) || runs_without_others(body))
            // A real loop variable takes real values, which the integral
            // unrolling would store as its bits (6.12).
            && self
                .m
                .id(&canonical.var)
                .is_some_and(|id| self.m.var(id).float.is_none())
            && let Some((values, last)) = self.unrolled_values(&canonical, condition, step, body)?
        {
            return self.unroll(&canonical, &values, last, body);
        }
        self.runtime_loop(kind, init, condition, step, body)
    }

    /// The loop-variable values of a counted loop with constant bounds, when
    /// it is small enough to unroll, and the value that ends it.
    pub(super) fn unrolled_values(
        &mut self,
        canonical: &CanonicalLoop,
        condition: Option<&sv::ir::Expr>,
        step: &[sv::ir::Stmt],
        body: &[sv::ir::Stmt],
    ) -> Result<Option<(Vec<(String, i128)>, i128)>, sv::AnalyzerError> {
        if body_writes(&*self.m, body, &canonical.var) {
            return Ok(None);
        }
        let id = self.m.id(&canonical.var).expect("loop variable");
        let (width, signed) = (self.m.var(id).width, self.m.var(id).signed);
        let start_signed = self.expr_signed(&canonical.start);
        let Some((mut start, start_width)) = self.eval_const(&canonical.start)? else {
            return Ok(None);
        };
        // The initializer widens to the loop variable by its own signedness.
        if start_signed
            && start_width > 0
            && start_width < width
            && start.bit(start_width as u64 - 1)
        {
            start |= ((BigUint::from(1u8) << width) - BigUint::from(1u8))
                ^ ((BigUint::from(1u8) << start_width) - BigUint::from(1u8));
        }
        let Some(condition) = condition else {
            return Ok(None);
        };
        let [sv::ir::Stmt::Assign { rhs: step_rhs, .. }] = step else {
            return Ok(None);
        };
        let mask = (BigUint::from(1u8) << width) - BigUint::from(1u8);
        let mut value = start & &mask;
        let mut values = Vec::new();
        let saved = self.scope.overlay.remove(&canonical.var);
        let result = loop {
            let numeric = if signed && value.bit(width as u64 - 1) {
                (num_bigint::BigInt::from(value.clone()) - (num_bigint::BigInt::from(1u8) << width))
                    .to_i128()
            } else {
                value.to_i128()
            };
            let Some(numeric) = numeric else { break None };
            let literal = (typed_literal(&value, width, signed), numeric);
            self.scope
                .overlay
                .insert(canonical.var.clone(), literal.clone());
            let Some((proceed, _)) = self.eval_const(condition)? else {
                break None;
            };
            if proceed.is_zero() {
                break Some((values, numeric));
            }
            values.push(literal);
            if values.len() + self.unrolled > MAX_UNROLLED_ITERATIONS {
                break None;
            }
            let Some((next, _)) = self.eval_const(step_rhs)? else {
                break None;
            };
            value = next & &mask;
        };
        self.scope.overlay.remove(&canonical.var);
        if let Some(saved) = saved {
            self.scope.overlay.insert(canonical.var.clone(), saved);
        }
        Ok(result)
    }

    pub(super) fn unroll(
        &mut self,
        canonical: &CanonicalLoop,
        values: &[(String, i128)],
        last: i128,
        body: &[sv::ir::Stmt],
    ) -> Result<bool, sv::AnalyzerError> {
        self.unrolled += values.len();
        // The loop variable may be declared outside the loop, which then reads
        // its value: the one `break` left, or the one that ended the loop.
        let id = self.m.id(&canonical.var).expect("loop variable");
        let exit = self.b.new_block();
        let saved = self.scope.overlay.remove(&canonical.var);
        let mut reachable = true;
        for literal in values {
            let next = self.b.new_block();
            self.store_constant(id, literal.1);
            self.scope
                .overlay
                .insert(canonical.var.clone(), literal.clone());
            self.scope.loops.push(LoopBlocks {
                break_block: exit,
                continue_block: next,
            });
            let falls = self.exec_block(body);
            self.scope.loops.pop();
            if falls? {
                self.jump(next);
            }
            self.b.switch_to_block(next);
            reachable = true;
        }
        self.scope.overlay.remove(&canonical.var);
        if let Some(saved) = saved {
            self.scope.overlay.insert(canonical.var.clone(), saved);
        }
        let _ = reachable;
        self.store_constant(id, last);
        self.jump(exit);
        self.b.switch_to_block(exit);
        Ok(true)
    }

    /// Store `value`, truncated to the variable's width, into `id`.
    pub(super) fn store_constant(&mut self, id: SourceVarId, value: i128) {
        let width = self.m.var(id).width;
        let modulus = num_bigint::BigInt::from(1u8) << width;
        let value = ((num_bigint::BigInt::from(value) % &modulus) + &modulus) % &modulus;
        let register = self.b.alloc_bit(width, false);
        self.b.emit(SIRInstruction::Imm(
            register,
            SIRValue::new(value.to_biguint().expect("a non-negative value")),
        ));
        let offset = sv_memory_offset(self.m.var(id), 0, width);
        self.store(id, offset, width, register);
    }

    /// Evaluate a repeat count once at its full width. A negative value or
    /// any X/Z bit means zero iterations (IEEE 1800-2023 12.7.2).
    pub(super) fn repeat_count(
        &mut self,
        count: &sv::ir::Expr,
    ) -> Result<RegisterId, sv::AnalyzerError> {
        if let Some(precision) = self.m.expr_float_precision(count) {
            let mut arena = SLTNodeArena::new();
            let node = self.expr_slt(count, None, &mut arena)?;
            let bits = self.lower_slt(&arena, node)?;
            return Ok(self.real_repeat_count(bits, precision));
        }
        let value = self.eval(count, None)?;
        let value = self.zero_if_unknown(value, value);
        if !self.expr_signed(count) {
            return Ok(value);
        }
        let width = self.b.register(&value).width();
        let zero = self.b.alloc_bit(width, false);
        self.b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
        let negative = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(negative, value, BinaryOp::LtS, zero));
        let count = self.b.alloc_bit(width, false);
        self.b
            .emit(SIRInstruction::Mux(count, negative, zero, value));
        Ok(count)
    }

    /// A finite positive IEEE 754 binary32 or binary64 rounds to an unsigned
    /// integer of at most 128 or 1024 bits respectively. Preserve that whole
    /// value for both loop counters and repeated event controls (9.4.5, 12.7.2).
    fn real_repeat_count(
        &mut self,
        bits: RegisterId,
        precision: celox_sir::FloatPrecision,
    ) -> RegisterId {
        let (exponent_bits, fraction_bits) = match precision {
            celox_sir::FloatPrecision::F32 => (8, 23),
            celox_sir::FloatPrecision::F64 => (11, 52),
        };
        let count_width = 1usize << (exponent_bits - 1);
        let guard_width = count_width + 1;
        let fraction = self.b.alloc_bit(fraction_bits, false);
        self.b
            .emit(SIRInstruction::Slice(fraction, bits, 0, fraction_bits));

        // Place 1.fraction at the highest finite exponent, leaving a guard
        // bit below the units position for rounding. At subnormal exponents
        // even the implicit leading one is shifted out.
        let one = self.b.alloc_bit(1, false);
        self.b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
        let padding = self.b.alloc_bit(count_width - fraction_bits, false);
        self.b
            .emit(SIRInstruction::Imm(padding, SIRValue::new(0u8)));
        let significand = self.b.alloc_bit(guard_width, false);
        self.b.emit(SIRInstruction::Concat(
            significand,
            vec![one, fraction, padding],
        ));

        // For positive finite values the right shift is the difference of
        // biased exponents. Including the sign bit in the unsigned subtraction
        // makes negative and nonfinite encodings shift past the entire value.
        let sign_exponent = self.b.alloc_bit(exponent_bits + 1, false);
        self.b.emit(SIRInstruction::Slice(
            sign_exponent,
            bits,
            fraction_bits,
            exponent_bits + 1,
        ));
        let largest = self.b.alloc_bit(exponent_bits + 1, false);
        self.b.emit(SIRInstruction::Imm(
            largest,
            SIRValue::new((1u32 << exponent_bits) - 2),
        ));
        let distance = self.b.alloc_bit(exponent_bits + 1, false);
        self.b.emit(SIRInstruction::Binary(
            distance,
            largest,
            BinaryOp::Sub,
            sign_exponent,
        ));
        let twice = self.b.alloc_bit(guard_width, false);
        self.b.emit(SIRInstruction::Binary(
            twice,
            significand,
            BinaryOp::Shr,
            distance,
        ));

        // floor(2*x) holds the units and the first fractional bit. Adding
        // one and dropping the guard bit rounds ties up exactly (6.12.1).
        let increment = self.b.alloc_bit(guard_width, false);
        self.b
            .emit(SIRInstruction::Imm(increment, SIRValue::new(1u8)));
        let rounded = self.b.alloc_bit(guard_width, false);
        self.b.emit(SIRInstruction::Binary(
            rounded,
            twice,
            BinaryOp::Add,
            increment,
        ));
        let count = self.b.alloc_bit(count_width, false);
        self.b
            .emit(SIRInstruction::Slice(count, rounded, 1, count_width));
        count
    }

    pub(super) fn runtime_loop(
        &mut self,
        kind: &sv::ir::LoopKind<sv::ir::Expr>,
        init: &[sv::ir::Stmt],
        condition: Option<&sv::ir::Expr>,
        step: &[sv::ir::Stmt],
        body: &[sv::ir::Stmt],
    ) -> Result<bool, sv::AnalyzerError> {
        if !self.exec_block(init)? {
            return Ok(false);
        }
        // A `repeat` count is evaluated once, into a hidden counter.
        let counter = match kind {
            sv::ir::LoopKind::Repeat(count) => {
                let value = self.repeat_count(count)?;
                let width = self.b.register(&value).width();
                let (id, name) = self.m.temp("repeat", width, false, false);
                self.sites.locations.counter(kind, id);
                self.store(id, SIROffset::Static(0), width, value);
                Some(name)
            }
            _ => None,
        };
        let header = self.b.new_block();
        let body_block = self.b.new_block();
        let latch = self.b.new_block();
        let exit = self.b.new_block();
        if matches!(kind, sv::ir::LoopKind::DoWhile) {
            self.jump(body_block);
        } else {
            self.jump(header);
        }
        // Header: the loop condition.
        self.b.switch_to_block(header);
        let test = match (kind, &counter) {
            (_, Some(counter)) => Some(sv::ir::Expr::Binary {
                left: Box::new(sv::ir::Expr::Ident(counter.clone())),
                op: sv::ir::BinaryOp::Ne,
                right: Box::new(sv::ir::Expr::Literal("1'b0".to_string())),
            }),
            (sv::ir::LoopKind::Forever | sv::ir::LoopKind::EventBlock, _) => None,
            _ => condition.cloned(),
        };
        match test {
            Some(test) => {
                let (truth, _) = self.eval_truth(&test)?;
                self.b.seal_block(SIRTerminator::Branch {
                    cond: truth,
                    true_block: (body_block, Vec::new()),
                    false_block: (exit, Vec::new()),
                });
            }
            None => self.jump(body_block),
        }
        // Body.
        self.b.switch_to_block(body_block);
        if let Some(counter) = &counter {
            let decrement = sv::ir::Expr::Binary {
                left: Box::new(sv::ir::Expr::Ident(counter.clone())),
                op: sv::ir::BinaryOp::Sub,
                right: Box::new(sv::ir::Expr::Literal("1'b1".to_string())),
            };
            self.assign(&sv::ir::LValue::Ident(counter.clone()), &decrement)?;
        }
        self.scope.loops.push(LoopBlocks {
            break_block: exit,
            continue_block: latch,
        });
        // A periodic driver such as "always #1 clk = ~clk" returns
        // to the scheduler after every store. That delay already exposes
        // each edge to armed observers. A separate PublishOutput here
        // would force an otherwise compiled timer into the runtime.
        let falls = if matches!(kind, sv::ir::LoopKind::Forever)
            && step.is_empty()
            && self.kernel.is_some()
            && !self.activation.forked
            && self.scope.blocks.is_empty()
            && let [
                delay @ sv::ir::Stmt::Delay {
                    amount: sv::ir::Expr::Literal(_),
                    ..
                },
                sv::ir::Stmt::Assign {
                    lhs: lhs @ sv::ir::LValue::Ident(name),
                    rhs,
                    nonblocking: false,
                },
            ] = body
            && self.m.armed_inputs.contains(name)
        {
            self.exec(delay)?;
            self.assign(lhs, rhs).map(|()| true)
        } else {
            self.exec_block(body)
        };
        self.scope.loops.pop();
        if falls? {
            self.jump(latch);
        }
        // A kernel loop that may not suspend yields now and then, so the
        // runtime charges it against the time slot's budget instead of
        // spinning in the kernel.
        let header = if self.kernel.is_some() && !always_suspends(body) {
            self.yielding_back_edge(header)?
        } else {
            header
        };
        // Latch: the step, then the condition again. Compare a real loop
        // variable by its stored bits (6.12, 20.5). A stalled real step
        // implies that the test stays true only if the test has no calls
        // and the body cannot change its inputs, exit or let other processes run.
        self.b.switch_to_block(latch);
        let progress = match (kind, condition) {
            (sv::ir::LoopKind::For, Some(test)) => counted_for_loop(init, Some(test), step)
                .and_then(|shape| {
                    let id = self.m.id(shape.var)?;
                    let integral_step = shape.integral_step().is_some();
                    let check = if self.m.var(id).float.is_some() {
                        (integral_step || shape.has_real_step())
                            && self.real_loop_test_is_invariant(test, body)
                    } else {
                        integral_step
                    };
                    check.then_some((shape.var, id))
                }),
            _ => None,
        };
        let previous = match progress {
            Some((var, id)) => {
                let variable = self.m.var(id);
                let width = variable.width;
                let signed = variable.float.is_none() && variable.signed;
                let observed = self.sampled_value(sv::ir::Expr::Ident(var.to_owned()));
                let (temp, temp_name) = self.m.temp("progress", width, signed, false);
                let value = self.eval(&observed, Some((width, signed)))?;
                self.store(temp, SIROffset::Static(0), width, value);
                Some((id, observed, temp_name))
            }
            None => None,
        };
        if self.exec_block(step)? {
            if let Some((id, observed, previous)) = previous {
                let stalled = sv::ir::Expr::Binary {
                    left: Box::new(observed),
                    op: sv::ir::BinaryOp::EqCase,
                    right: Box::new(sv::ir::Expr::Ident(previous)),
                };
                let (stalled, _) = self.eval_truth(&stalled)?;
                let error_block = self.b.new_block();
                self.b.seal_block(SIRTerminator::Branch {
                    cond: stalled,
                    true_block: (error_block, Vec::new()),
                    false_block: (header, Vec::new()),
                });
                self.b.switch_to_block(error_block);
                let source = self.m.var(id).path[0].clone();
                let code = self.m.runtime_error(format!(
                    "Non-progressing for loop in always_ff (loop variable `{source}`)"
                ));
                if let Some(info) = self.m.runtime.errors.get_mut(&code) {
                    info.signals.push(id);
                }
                self.b.seal_block(SIRTerminator::Error(code));
            } else {
                self.jump(header);
            }
        }
        self.b.switch_to_block(exit);
        Ok(true)
    }

    fn real_loop_test_is_invariant(&self, test: &sv::ir::Expr, body: &[sv::ir::Stmt]) -> bool {
        if expr_calls(test, &mut |_| true)
            || stmts_may_jump(body, false)
            || !runs_without_others(body)
        {
            return false;
        }
        let mut reads = HashSet::default();
        expr_idents(test, &mut reads);
        let mut changes_test = !self.m.written_names(body).is_disjoint(&reads);
        for stmt in body {
            stmt.walk(&mut |stmt| {
                changes_test |= match stmt {
                    sv::ir::Stmt::ForceStore { lhs, .. } => reads.contains(lhs.name()),
                    sv::ir::Stmt::DeferActive => true,
                    _ => false,
                };
            });
        }
        !changes_test
    }

    /// The back edge of a kernel loop that may not suspend: count the
    /// iteration, yield every 2^[`LOOP_YIELD_BITS`] of them, and continue at
    /// `header`. Returns the block the loop's back edges jump to.
    pub(super) fn yielding_back_edge(
        &mut self,
        header: BlockId,
    ) -> Result<BlockId, sv::AnalyzerError> {
        let back = self.b.new_block();
        let (counter, _) = self.m.temp("loop", LOOP_YIELD_BITS, false, false);
        self.b.switch_to_block(back);
        let count = self.b.alloc_bit(LOOP_YIELD_BITS, false);
        self.b.emit(SIRInstruction::Load(
            count,
            stable(counter),
            SIROffset::Static(0),
            LOOP_YIELD_BITS,
        ));
        let one = self.b.alloc_bit(LOOP_YIELD_BITS, false);
        self.b.emit(SIRInstruction::Imm(one, SIRValue::new(1u8)));
        let next = self.b.alloc_bit(LOOP_YIELD_BITS, false);
        self.b
            .emit(SIRInstruction::Binary(next, count, BinaryOp::Add, one));
        self.store(counter, SIROffset::Static(0), LOOP_YIELD_BITS, next);
        let zero = self.b.alloc_bit(LOOP_YIELD_BITS, false);
        self.b.emit(SIRInstruction::Imm(zero, SIRValue::new(0u8)));
        let wrapped = self.b.alloc_bit(1, false);
        self.b
            .emit(SIRInstruction::Binary(wrapped, next, BinaryOp::Eq, zero));
        let yield_block = self.b.new_block();
        self.b.seal_block(SIRTerminator::Branch {
            cond: wrapped,
            true_block: (yield_block, Vec::new()),
            false_block: (header, Vec::new()),
        });
        self.b.switch_to_block(yield_block);
        self.with_kernel(ProcessKernelBuilder::yield_now)
            .map_err(kernel_error)?;
        self.jump(header);
        Ok(back)
    }
}

/// Iterations, as a power of two, between the yields of a kernel loop that
/// may not suspend.
pub(super) const LOOP_YIELD_BITS: usize = 16;

/// Whether `body` runs from its first statement to its last with no other
/// process, and nothing but its own assignments that could write a variable
/// it reads, in between: it has no timing control and calls nothing that
/// has an effect, which a subroutine, a method of a process and a system
/// function that writes an argument, as `$random(seed)`, have.
pub(in crate::lowering) fn runs_without_others(body: &[sv::ir::Stmt]) -> bool {
    let mut alone = true;
    let mut calls = Vec::new();
    for stmt in body {
        stmt.walk(&mut |stmt| {
            alone &= !matches!(
                stmt,
                sv::ir::Stmt::Delay { .. }
                    | sv::ir::Stmt::DelayedNonblocking { .. }
                    | sv::ir::Stmt::WaitEvent(_)
                    | sv::ir::Stmt::WaitImplicit { .. }
                    | sv::ir::Stmt::Wait(_)
                    | sv::ir::Stmt::Fork { .. }
                    | sv::ir::Stmt::WaitFork
                    | sv::ir::Stmt::Call { .. }
                    | sv::ir::Stmt::SystemTask { .. }
            );
            stmt_calls(stmt, &mut calls);
        });
    }
    // A sampled value is that of the start of the time slot (16.9.3), not
    // the value an iteration gives the variable.
    alone
        && calls.iter().all(|(callee, _)| {
            !callee.is_effectful()
                && !matches!(callee, sv::ir::Callee::System(function) if function.reads_sampled_values())
        })
}

/// Whether every pass through `stmts` suspends the process.
pub(super) fn always_suspends(stmts: &[sv::ir::Stmt]) -> bool {
    stmts.iter().any(|stmt| {
        matches!(
            stmt,
            sv::ir::Stmt::Delay { .. }
                | sv::ir::Stmt::WaitEvent(_)
                | sv::ir::Stmt::WaitImplicit { .. }
        )
    })
}
