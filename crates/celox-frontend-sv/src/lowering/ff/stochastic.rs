//! Procedural input capture and output copy-out for IEEE 1800-2023 20.15.
use super::*;
use celox_design::{
    HostRequestKind, HostRequestSite, HostRequestValue, StochasticQueueOp as Op, ValueKind,
};

impl Ff<'_, '_> {
    pub(super) fn stochastic_queue(
        &mut self,
        op: Op,
        args: &[Option<sv::ir::Expr>],
    ) -> Result<Option<sv::ir::Expr>, sv::AnalyzerError> {
        use sv::ir::Expr;
        if !self.can_request() {
            return Err(unsupported(format!(
                "{} outside a timed process",
                op.name()
            )));
        }
        let value = |id, width, signed| HostRequestValue {
            value_kind: ValueKind::Bits,
            id,
            width,
            signed,
            float_precision: None,
            is_string: false,
        };
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut destinations = Vec::new();
        let mut result = None;
        if op == Op::Full {
            let (id, name) = self.m.temp("queue_full", 32, true, true);
            outputs.push(value(id, 32, true));
            result = Some(Expr::Ident(name));
        }
        for (index, arg) in args.iter().enumerate() {
            let arg = arg
                .as_ref()
                .ok_or_else(|| unsupported(format!("missing argument of {}", op.name())))?;
            if op.writes(index) {
                let (parts, _, guards) = self.capture_system_actual(arg)?;
                let statistic = op == Op::Examine && index == 2;
                let width = if statistic { 64 } else { 32 };
                let (id, name) = self.m.temp("queue_output", width, !statistic, true);
                outputs.push(value(id, width, !statistic));
                destinations.push((parts, Expr::Ident(name), guards));
            } else {
                let divisor = op == Op::Examine && index == 4;
                let expr = self.hoist(arg)?;
                let expr = if divisor { expr } else { self.int_formal(expr) };
                let width = if divisor { 64 } else { 32 };
                let (id, _) = self.host_hidden("queue_input", &expr, width, !divisor, true)?;
                inputs.push(value(id, width, !divisor));
            }
        }
        let kind = HostRequestKind::StochasticQueue;
        let site = self
            .sites
            .host_request
            .iter()
            .filter(|s| s.kind == kind)
            .count() as u32;
        self.sites.host_request.push(HostRequestSite {
            process: celox_design::SiteProcess::own(0),
            kind,
            operation: op as u32,
            args: inputs,
            results: outputs,
            strings: Vec::new(),
            scope: None,
            home: None,
        });
        self.request_host(kind, site)?;
        for (parts, output, guards) in destinations {
            self.check_tagged_guards(&guards)?;
            self.write_system_actual(&parts, &output)?;
        }
        Ok(result)
    }
}
