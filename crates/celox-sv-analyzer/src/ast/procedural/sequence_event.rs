use super::*;
use celox_sv_syntax::{
    AssertionDeclarationKind, EventControl, TimingControlId, TimingControlKind, TimingEdge,
};
use num_bigint::BigUint;

impl BodyBuilder<'_, '_, '_> {
    /// A sequence instance is monitored even before a process begins waiting
    /// for its endpoint (IEEE 1800-2023 9.4.2.4). Its clock runs independently
    /// of the waiting process and of assertion enable/disable controls.
    pub(super) fn sequence_event(&mut self, control: TimingControlId) -> Converted<Option<Stmt>> {
        let native = self.syntax().declarations();
        if native.assertion_declarations.is_empty() {
            return Ok(None);
        }
        let expression = match &native.timing_control(control).kind {
            TimingControlKind::Event(EventControl::Named(id)) => *id,
            TimingControlKind::Event(EventControl::Items(items)) => match items.as_slice() {
                [item] if item.edge == TimingEdge::Any && item.iff.is_none() => item.expression,
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let Some(declaration) = self.assertion_declaration(expression) else {
            return Ok(None);
        };
        if declaration.kind != AssertionDeclarationKind::Sequence {
            return Err(unsupported("property used as a sequence event"));
        }
        if self.subroutine {
            return Err(unsupported("sequence event in a subroutine"));
        }
        let spec = declaration.body;
        let clock = spec
            .clock
            .ok_or_else(|| unsupported("sequence event without a clock"))?;
        let (clock, mut steps) = self.in_declaration_scope(|this| -> Converted<_> {
            Ok((
                this.native_timing_control(clock)?,
                this.expect_steps(&spec)?,
            ))
        })?;
        let end = steps
            .last()
            .expect("a sequence has at least one step")
            .0
            .clone();
        // A leading delay also requires that an attempt existed at its start.
        if steps[0].0 != BigUint::ZERO {
            steps.insert(0, (BigUint::ZERO, Expr::Literal("1'b1".into()), false));
        }
        let mut registers = Vec::new();
        let mut conditions = Vec::new();
        for (offset, value, _) in steps {
            if offset == end {
                conditions.push(value);
            } else {
                let idx = registers.len();
                registers.push(assertions::SequenceRegister {
                    now: value,
                    ty: Type::new(TypeKind::Bit),
                    chain: Default::default(),
                });
                conditions.push(Expr::Ident(self.sequence_register(
                    &mut registers,
                    idx,
                    &end - offset,
                )));
            }
        }
        let endpoint = self.declare("endpoint@sequence", Type::new(TypeKind::Bit));
        // The endpoint is shared between the monitor and all activations
        // waiting at this site; it needs a module change counter.
        self.state
            .statics
            .push((endpoint.clone(), Type::new(TypeKind::Bit)));
        let matched = self.declare("matched@sequence", Type::new(TypeKind::Bit));
        let assign = |name: String, rhs: Expr| Stmt::Assign {
            lhs: LValue::Ident(name),
            rhs,
            nonblocking: false,
        };
        let mut body = vec![
            clock,
            Stmt::AssertionRegion { reactive: false },
            assign(matched.clone(), assertions::all(conditions)),
        ];
        body.extend(self.register_updates(registers)?);
        body.push(Stmt::If {
            condition: Expr::Ident(matched),
            then_body: vec![
                Stmt::AssertionRegion { reactive: true },
                assign(
                    endpoint.clone(),
                    Expr::Unary {
                        op: UnaryOp::LogicNot,
                        expr: Box::new(Expr::Ident(endpoint.clone())),
                    },
                ),
            ],
            else_body: Vec::new(),
        });
        self.state.explicit_statics.insert(endpoint.clone());
        self.disable_watchers.push(vec![
            Stmt::Local {
                name: endpoint.clone(),
                init: Some(Expr::Literal("1'b0".into())),
            },
            Stmt::Loop {
                kind: LoopKind::Forever,
                init: Vec::new(),
                condition: None,
                step: Vec::new(),
                body,
            },
        ]);
        Ok(Some(Stmt::WaitEvent(vec![EventItemBase {
            edge: EventEdge::Any,
            expr: Expr::Ident(endpoint),
            iff: None,
        }])))
    }
}
