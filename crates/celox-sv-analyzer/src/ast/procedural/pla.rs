//! Programmable logic array tasks (IEEE 1800-2023 20.16).
use super::*;
use celox_sv_syntax::{ExprId, ExprKind};
use semantic_types::{ArrayKind, PackedElement, TyData};
use system_functions::{PlaFormat, PlaLogic, PlaTask, PlaTiming};

fn binary(a: Expr, op: BinaryOp, b: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(a),
        op,
        right: Box::new(b),
    }
}

fn unary(op: UnaryOp, arg: Expr) -> Expr {
    Expr::Unary {
        op,
        expr: Box::new(arg),
    }
}

fn select(name: &str, offset: usize, width: usize) -> Expr {
    Expr::Select {
        expr: Box::new(Expr::Ident(name.into())),
        msb: ConstExpr::Literal((offset + width - 1).to_string()),
        lsb: ConstExpr::Literal(offset.to_string()),
        signed: false,
    }
}

struct Pla {
    task: PlaTask,
    width: usize,
    depth: usize,
}

impl Pla {
    fn row(&self, memory: &str, input: &str, index: usize) -> Expr {
        let offset = index * self.width;
        let and = matches!(self.task.logic, PlaLogic::And | PlaLogic::Nand);
        let terms = if self.task.format == PlaFormat::Plane {
            // The first declared bit of both vectors is their MSB. A Z
            // (also written ?) contributes the reduction's identity. X
            // leaves the term unknown, even for a known input (20.16.4).
            Expr::Concat(
                (0..self.width)
                    .rev()
                    .map(|i| {
                        let mask = select(memory, offset + i, 1);
                        let ignore =
                            binary(mask.clone(), BinaryOp::EqCase, Expr::Literal("1'bz".into()));
                        let complement = binary(select(input, i, 1), BinaryOp::BitXor, mask);
                        Expr::Mux {
                            condition: Box::new(ignore),
                            then_expr: Box::new(Expr::Literal(
                                if and { "1'b1" } else { "1'b0" }.into(),
                            )),
                            else_expr: Box::new(unary(UnaryOp::BitNot, complement)),
                        }
                    })
                    .collect(),
            )
        } else {
            // In the array format only a set bit selects the input.
            let mask = select(memory, offset, self.width);
            let a = Expr::Ident(input.into());
            if and {
                binary(a, BinaryOp::BitOr, unary(UnaryOp::BitNot, mask))
            } else {
                binary(a, BinaryOp::BitAnd, mask)
            }
        };
        let value = unary(if and { UnaryOp::RedAnd } else { UnaryOp::RedOr }, terms);
        if matches!(self.task.logic, PlaLogic::Nand | PlaLogic::Nor) {
            unary(UnaryOp::BitNot, value)
        } else {
            value
        }
    }
}

impl BodyBuilder<'_, '_, '_> {
    fn pla_terms(&mut self, task: &str, id: ExprId) -> Converted<usize> {
        let native = self.syntax().declarations();
        let ty = expression_types::type_of(&self.tree, self.session, id, native, &self.dims)?;
        let TyData::Packed(bits) = self.session.types.data(ty) else {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: task.into(),
                detail: "PLA terms must be packed bits".into(),
            });
        };
        if !matches!(bits.element, PackedElement::Bits) || bits.dims.len() > 1 {
            return Err(unsupported(format!("a composite term of `{task}`")));
        }
        if matches!(
            native
                .expression(expression_binding::ungroup(id, native))
                .kind,
            ExprKind::Name(_)
        ) && bits.dims.iter().any(|r| r.left > r.right)
        {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: task.into(),
                detail: "PLA terms must be specified in ascending order".into(),
            });
        }
        usize::try_from(bits.bits()).map_err(|_| unsupported("PLA term width"))
    }

    pub(super) fn pla(
        &mut self,
        operation: PlaTask,
        [mem, input, output]: [ExprId; 3],
    ) -> Converted<Vec<Stmt>> {
        let task = operation.name();
        let invalid = |detail: &str| AnalyzerError::InvalidSystemTfCall {
            name: task.into(),
            detail: detail.into(),
        };
        let native = self.syntax().declarations();
        let ExprKind::Name(name) = &native.expression(mem).kind else {
            return Err(invalid("the PLA personality must be a memory identifier"));
        };
        let memory = instances::normalize_identifier(&name.spelling);
        let m = expression_types::type_of(&self.tree, self.session, mem, native, &self.dims)?;
        let TyData::Array {
            kind: ArrayKind::Fixed(range),
            element,
        } = self.session.types.data(m)
        else {
            return Err(invalid("the PLA personality must be a fixed-size memory"));
        };
        let TyData::Packed(word) = self.session.types.data(*element) else {
            return Err(invalid("the PLA memory must have integral words"));
        };
        if !matches!(word.element, PackedElement::Bits) || word.dims.len() > 1 {
            return Err(unsupported(format!("a composite memory word of `{task}`")));
        }
        if range.left > range.right || word.dims.iter().any(|r| r.left > r.right) {
            return Err(invalid(
                "both dimensions of the PLA memory must be ascending",
            ));
        }
        if !self
            .dims
            .get(&memory)
            .is_some_and(|shape| shape.randomizable || shape.read_only_variable)
        {
            return Err(invalid("the PLA personality must be an array of variables"));
        }
        let count = range.size();
        let bits = word.bits();
        let total = bits
            .checked_mul(count)
            .filter(|n| *n > 0 && *n <= 65536)
            .ok_or_else(|| unsupported("PLA memory of more than 65536 bits"))?
            as usize;
        let width = bits as usize;
        let depth = count as usize;
        if self.pla_terms(task, input)? != width || self.pla_terms(task, output)? != depth {
            return Err(invalid(
                "the PLA memory width and depth must match the input and output term counts",
            ));
        }
        let asynchronous = operation.timing == PlaTiming::Async;
        let mut pending = vec![output];
        while let Some(id) = pending.pop() {
            match &native
                .expression(expression_binding::ungroup(id, native))
                .kind
            {
                ExprKind::Concatenation(parts) => pending.extend(parts.iter().copied()),
                ExprKind::Name(_) | ExprKind::Select { .. } | ExprKind::Member { .. } => {}
                _ => return Err(invalid("each PLA output must be a variable")),
            }
        }
        let parts = if let Some(parts) = self.concat_lvalue(output)? {
            parts.into_iter().map(|(_, p)| p).collect::<Vec<_>>()
        } else {
            vec![self.native_lvalue(output, false)?.0]
        };
        let mut targets = Vec::new();
        for mut part in parts {
            if !self.dims.get(part.name()).is_some_and(|d| d.randomizable)
                || matches!(part, LValue::Object { .. })
            {
                return Err(invalid("each PLA output must be a variable"));
            }
            self.rename_lvalue(&mut part);
            if asynchronous && self.is_local(part.name()) {
                return Err(unsupported(format!("a local output of `{task}`")));
            }
            targets.push(part);
        }
        let source = self.native_value(input)?;
        let mut memory_value = Expr::Ident(memory);
        self.rename_expr(&mut memory_value);
        let (_, sample) = self.hidden(vector_type(width, false));
        let pla = Pla {
            task: operation,
            width,
            depth,
        };
        let assign = |name: &str, rhs: Expr| Stmt::Assign {
            lhs: LValue::Ident(name.to_owned()),
            rhs,
            nonblocking: false,
        };
        let mut evaluate = vec![assign(&sample, source.clone())];
        let mut changes = None;
        let rows = if asynchronous {
            // The statement prelude may have replaced an assignment or
            // increment by its saved value. A watcher of that temporary
            // would never see another change to the original operands.
            if self.body != system_functions::Body::Initial
                || effects::has_updates(native, &[input])
                || !virtual_interfaces::pure(&source)
            {
                return Err(unsupported(format!(
                    "a call of `{task}` outside an initial procedure or with an effectful input"
                )));
            }
            let (_, saved) = self.hidden(vector_type(total, false));
            changes = Some(binary(
                binary(source, BinaryOp::NeCase, Expr::Ident(sample.clone())),
                BinaryOp::LogicOr,
                binary(
                    memory_value.clone(),
                    BinaryOp::NeCase,
                    Expr::Ident(saved.clone()),
                ),
            ));
            evaluate.push(assign(&saved, memory_value));
            saved
        } else {
            let Expr::Ident(name) = memory_value else {
                return Err(invalid("the PLA personality must be a variable"));
            };
            name
        };
        // Fixed unpacked arrays store the lowest index at bit offset 0.
        // For ascending memory the first word drives the leftmost (MSB)
        // output term, so concatenate words in increasing offset order.
        let rhs = Expr::Concat((0..pla.depth).map(|i| pla.row(&rows, &sample, i)).collect());
        evaluate.push(Stmt::AssignConcat {
            parts: targets,
            rhs,
            nonblocking: false,
        });
        if let Some(changes) = changes {
            let mut body = vec![Stmt::Wait(changes)];
            body.extend(evaluate.clone());
            // Calling the same asynchronous task repeatedly should evaluate
            // it again, without accumulating a new watcher on each iteration.
            let (_, armed) = self.hidden(Type::new(TypeKind::Bit));
            let watcher = timing::arm(vec![Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            }]);
            evaluate.push(Stmt::If {
                condition: unary(UnaryOp::LogicNot, Expr::Ident(armed.clone())),
                then_body: vec![assign(&armed, Expr::Literal("1'b1".into())), watcher],
                else_body: Vec::new(),
            });
        }
        Ok(evaluate)
    }
}

#[cfg(test)]
mod tests {
    use crate::{AnalyzerError, analyze_source};
    use std::path::Path;

    #[test]
    fn pla_checks_the_personality_shape_and_output_variables() {
        for (declaration, call, expected) in [
            ("logic [3:1] m[1:2];", "m, i, y", "ascending"),
            ("logic [1:3] m[2:1];", "m, i, y", "ascending"),
            ("logic [1:3] m[1:2];", "m[1], i, y", "memory identifier"),
            ("wire [1:3] m[1:2];", "m, i, y", "array of variables"),
            ("logic [1:3] m[1:2];", "m, i[1], y", "term counts"),
            ("logic [1:3] m[1:2];", "m, i, y[1]", "term counts"),
            (
                "logic [1:3] m[1:2]; wire w;",
                "m, i, {y[1], w}",
                "output must be a variable",
            ),
        ] {
            let source = format!(
                "module Top; logic [1:3] i; logic [1:2] y; {declaration}
                 initial $sync$and$array({call}); endmodule"
            );
            let error = analyze_source(&source, Path::new("pla.sv"))
                .unwrap_err()
                .into_error();
            assert!(
                matches!(&error, AnalyzerError::InvalidSystemTfCall { name, detail }
                if name == "$sync$and$array" && detail.contains(expected)),
                "{source} {error}"
            );
        }
    }

    #[test]
    fn async_pla_rejects_updates_even_when_lowered_to_temporaries() {
        for input in [
            "(a = b)",
            "++a",
            "a--",
            "{x++, a[2]}",
            "b[a[1]++ +: 2]",
            "b[1] ? (a = b) : b",
        ] {
            let source = format!(
                "module Top(output logic [1:2] y);
                logic [1:2] m[1:2], a, b; bit x;
                initial $async$and$array(m, {input}, y);
            endmodule"
            );
            let error = analyze_source(&source, Path::new("pla.sv"))
                .unwrap_err()
                .into_error();
            assert!(
                matches!(&error, AnalyzerError::Unsupported(message) if message.contains("$async$and$array") && message.contains("effectful input")),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn pla_can_read_const_memory() {
        analyze_source(
            "module Top;
                const logic [1:3] m[1:2] = '{3'b110, 3'b011};
                logic [1:3] a;
                logic [1:2] y;
                initial $async$and$array(m, a, y);
             endmodule",
            Path::new("pla_const.sv"),
        )
        .unwrap();
    }
}
