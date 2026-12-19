//! Counted loops sample their bounds once. Arithmetic on the iterator wraps
//! at its declared width before checking progress, even for a wider bound.

use super::*;
use celox_design::BinaryOp;
use celox_frontend_core::direct::ForLoop;
use num_bigint::BigInt;

use celox_frontend_core::direct::{FunctionStep, LoopTest};

pub(super) enum Flow {
    Next,
    Disable(u64),
    Break,
    Continue,
    Return,
}

impl Eval<'_> {
    pub(super) fn function_steps(&mut self, steps: &[FunctionStep]) -> Exec<Flow> {
        for step in steps {
            match step {
                FunctionStep::Execute(stmt) => {
                    self.statement(stmt, None)?;
                }
                FunctionStep::Named(id, body) => match self.function_steps(body)? {
                    Flow::Disable(target) if target == *id => {}
                    Flow::Next => {}
                    exit => return Ok(exit),
                },
                FunctionStep::Disable(id) => return Ok(Flow::Disable(*id)),
                FunctionStep::Return => return Ok(Flow::Return),
                FunctionStep::Break => return Ok(Flow::Break),
                FunctionStep::Continue => return Ok(Flow::Continue),
                FunctionStep::If(condition, yes, no) => {
                    let arm = if self.test(condition)? { yes } else { no };
                    match self.function_steps(arm)? {
                        Flow::Next => {}
                        exit => return Ok(exit),
                    }
                }
                FunctionStep::Case(selector, arms, default) => {
                    let selected = self.sample_value(selector, 0)?;
                    let mut branch = default;
                    'arms: for (labels, body) in arms {
                        for label in labels {
                            if selected.same_bits(&self.sample_value(label, 0)?) {
                                branch = body;
                                break 'arms;
                            }
                        }
                    }
                    match self.function_steps(branch)? {
                        Flow::Next => {}
                        exit => return Ok(exit),
                    }
                }
                FunctionStep::Loop(test, body, advance) => {
                    let flow = self.run_loop(test, |eval, step| {
                        eval.function_steps(if step { advance } else { body })
                    })?;
                    if !matches!(flow, Flow::Next) {
                        return Ok(flow);
                    }
                }
            }
        }
        Ok(Flow::Next)
    }

    pub(super) fn run_loop(
        &mut self,
        test: &LoopTest,
        mut run: impl FnMut(&mut Self, bool) -> Exec<Flow>,
    ) -> Exec<Flow> {
        // A repeat samples its count once, even if the body
        // modifies a variable used in the count expression.
        let limit = if let LoopTest::Repeat(e) = test {
            let count = self.expr(e)?;
            if !count.mask.is_zero() || e.signed && count.payload.bit(e.width as u64 - 1) {
                return Ok(Flow::Next);
            }
            count.payload.to_usize().unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        for _ in 0..limit {
            if let LoopTest::Before(e) = test
                && !self.test(e)?
            {
                break;
            }
            match run(self, false)? {
                exit @ (Flow::Return | Flow::Disable(_)) => return Ok(exit),
                Flow::Break => break,
                Flow::Continue | Flow::Next => {}
            }
            match run(self, true)? {
                exit @ (Flow::Return | Flow::Disable(_)) => return Ok(exit),
                Flow::Break => break,
                Flow::Continue | Flow::Next => {}
            }
            if let LoopTest::After(e) = test
                && !self.test(e)?
            {
                break;
            }
        }
        Ok(Flow::Next)
    }

    pub(super) fn for_loop(
        &mut self,
        spec: &ForLoop,
        mut pending: Option<&mut Vec<Write>>,
    ) -> Exec {
        let mut cursor = self.for_cursor(
            &spec.start,
            &spec.end,
            spec.op == BinaryOp::Sub,
            spec.inclusive,
        )?;
        while let Some(current) = cursor.current(spec.op == BinaryOp::Sub, spec.inclusive) {
            self.store(spec.counter, SIRValue::new(current as u32));
            for stmt in &spec.body {
                if matches!(self.statement(stmt, pending.as_deref_mut())?, Flow::Break) {
                    return Ok(());
                }
            }
            cursor.advance(spec.op, spec.step, &spec.variable_name, spec.clocked)?;
        }
        Ok(())
    }

    pub(super) fn for_cursor(
        &mut self,
        start_expr: &Expr,
        end_expr: &Expr,
        reverse: bool,
        inclusive: bool,
    ) -> Exec<ForCursor> {
        let start = self.expr(start_expr)?;
        let end = self.expr(end_expr)?;

        let (init, limit, bound) = if reverse {
            (end, start, start_expr)
        } else {
            (start, end, end_expr)
        };
        let mut current = init.payload.iter_u32_digits().next().unwrap_or_default() as i32;
        if reverse && !inclusive {
            current = current.wrapping_sub(1);
        }

        let modulus = BigInt::from(1u8) << start_expr.width.max(end_expr.width);
        let negative = bound.signed && limit.payload.bit(bound.width as u64 - 1);
        let mut limit = BigInt::from(limit.payload);
        if negative {
            limit -= BigInt::from(1u8) << bound.width;
        }
        Ok(ForCursor {
            current,
            modulus,
            limit,
            signed: bound.signed,
        })
    }
}

pub(super) struct ForCursor {
    current: i32,
    modulus: BigInt,
    limit: BigInt,
    signed: bool,
}

impl ForCursor {
    pub(super) fn current(&self, reverse: bool, inclusive: bool) -> Option<i32> {
        let i = self.current;
        // Sign extend the iterator before comparing to an unsigned bound.
        let value = if !self.signed && i < 0 {
            &self.modulus + i
        } else {
            BigInt::from(i)
        };
        (if reverse {
            value >= self.limit
        } else if inclusive {
            value <= self.limit
        } else {
            value < self.limit
        })
        .then_some(i)
    }

    pub(super) fn advance(
        &mut self,
        op: BinaryOp,
        amount: usize,
        name: &str,
        clocked: bool,
    ) -> Exec {
        let step = amount as i32;
        let current = self.current;
        let reverse = op == BinaryOp::Sub;
        let next = match op {
            BinaryOp::Add => current.wrapping_add(step),
            BinaryOp::Sub => current.wrapping_sub(step),
            BinaryOp::Mul => current.wrapping_mul(step),
            BinaryOp::Or => current | step,
            BinaryOp::Xor => current ^ step,
            BinaryOp::Shl if amount < 32 => current << amount,
            BinaryOp::Shl => 0,
            _ => return Err(SimulatorErrorCode::InternalError),
        };
        if (reverse && next >= current) || (!reverse && next <= current) {
            if !clocked {
                return Err(SimulatorErrorCode::DetectedTrueLoopCode(1));
            }
            return Err(SimulatorErrorCode::Runtime {
                message: format!("Non-progressing for loop in always_ff (loop variable `{name}`)"),
                signals: vec![name.to_owned()],
            });
        }
        self.current = next;
        Ok(())
    }
}
