//! Single-pass binding of a closed, fixed-width integral scope. Only
//! already declared identifiers are visible. A scope requiring name
//! resolution, type inference or driver diagnostics uses full elaboration.
use super::*;
use crate::source_tree::SourceTree;
use celox_sv_syntax as syn;

struct Scope<'a> {
    tree: &'a SourceTree,
    data: &'a syn::Declarations,
    ticks: u64,
    variables: crate::HashMap<&'a str, bool>,
    writers: crate::HashMap<&'a str, usize>,
}

pub(crate) fn bind(tree: &SourceTree, name: &str, ticks: u64) -> Option<Module> {
    use syn::{BodyItemKind as Item, ProcedureKind};
    let data = tree.declarations();
    let [unit] = data.units.as_slice() else {
        return None;
    };
    if data.source_items.len() != 1
        || unit.kind != syn::UnitKind::Module
        || unit.name.spelling != name
        || unit.external
        || unit.parameters.is_some()
        || unit.lifetime.is_some()
        || !unit.ports.is_empty()
        || !unit.imports.is_empty()
    {
        return None;
    }
    let mut scope = Scope {
        tree,
        data,
        ticks,
        variables: Default::default(),
        writers: Default::default(),
    };
    let mut module = Module::new(
        ModuleId::synthetic(),
        name.to_owned(),
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    );
    for (order, &id) in unit.items.iter().enumerate() {
        let item = data.body_item(id);
        match item.kind {
            Item::Data(id) => {
                let syn::DataDeclaration::Variables(decl) = data.data_declaration(id) else {
                    return None;
                };
                if decl.constant || decl.lifetime.is_some() {
                    return None;
                }
                scope.declare(&mut module, order, decl.data_type, &decl.variables, false)?;
            }
            Item::Net(id) => {
                let decl = data.net_declaration(id);
                if decl.net_type != "wire"
                    || decl.strength.is_some()
                    || decl.vector.is_some()
                    || decl.delay.is_some()
                {
                    return None;
                }
                scope.declare(&mut module, order, decl.data_type, &decl.variables, true)?;
            }
            Item::Procedure(id) => {
                let procedure = data.procedure(id);
                match procedure.kind {
                    ProcedureKind::Initial => {
                        let mut body = Vec::new();
                        scope.statement(procedure.body, order, procedure.kind, &mut body, 0)?;
                        let mut process =
                            InitialProcess::new(None, body, celox_design::ProcessKind::Regular);
                        process.creation_order = order;
                        process.site = ast::procedure_site("initial", procedure.tokens, tree);
                        module.initial_processes.push(process);
                    }
                    ProcedureKind::AlwaysFf | ProcedureKind::Always => {
                        let stmt = data.statement(procedure.body);
                        let syn::StatementKind::Timing { control, body } = stmt.kind else {
                            return None;
                        };
                        if stmt.label.is_some()
                            || stmt.attributes.is_some()
                            || stmt.qualifier.is_some()
                        {
                            return None;
                        }
                        let syn::TimingControlKind::Event(syn::EventControl::Items(items)) =
                            &data.timing_control(control).kind
                        else {
                            return None;
                        };
                        let [event] = items.as_slice() else {
                            return None;
                        };
                        if event.iff.is_some() {
                            return None;
                        }
                        let signal = scope.name(event.expression)?;
                        let edge = match event.edge {
                            syn::TimingEdge::Pos => FfEdge::Pos,
                            syn::TimingEdge::Neg => FfEdge::Neg,
                            _ => return None,
                        };
                        let mut statements = Vec::new();
                        scope.statement(body, order, procedure.kind, &mut statements, 0)?;
                        if statements.is_empty() {
                            return None;
                        }
                        let mut process =
                            FfProcess::new(vec![FfEvent::new(edge, signal.to_owned())], statements);
                        process.always_ff = procedure.kind == ProcedureKind::AlwaysFf;
                        process.creation_order = order;
                        process.site = ast::procedure_site(
                            if process.always_ff {
                                "always_ff"
                            } else {
                                "always"
                            },
                            procedure.tokens,
                            tree,
                        );
                        module.ff_processes.push(process);
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    module.signals.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Some(module.number_processes())
}

impl<'a> Scope<'a> {
    fn declare(
        &mut self,
        module: &mut Module,
        order: usize,
        id: syn::TypeId,
        variables: &'a [syn::VariableDeclarator],
        net: bool,
    ) -> Option<()> {
        let ty = self.data.data_type(id);

        let (kind, atom) = match &ty.kind {
            syn::DataTypeKind::Builtin(name) if name == "logic" => (TypeKind::Logic, false),
            syn::DataTypeKind::Builtin(name) if name == "bit" && !net => (TypeKind::Bit, false),
            syn::DataTypeKind::Builtin(name)
                if name == "int" && !net && ty.packed_dimensions.is_empty() =>
            {
                (TypeKind::Bit, true)
            }
            syn::DataTypeKind::Implicit if net => (TypeKind::Implicit, false),
            _ => return None,
        };
        let mut resolved = Type::bits(if atom { 32 } else { 1 });
        resolved.kind = kind;
        resolved.is_signed = ty.signed.unwrap_or(atom);
        match ty.packed_dimensions.as_slice() {
            [] if atom => {}
            [] => {
                resolved.packed_ranges.clear();
                resolved.packed_bounds = Some(Box::new([]));
            }
            [dim] => {
                let syn::DimensionKind::Range { left, right } = dim.kind else {
                    return None;
                };
                let bound = |id| {
                    let syn::ExprKind::Literal(s) = &self.data.expression(id).kind else {
                        return None;
                    };
                    s.parse::<u16>().ok()
                };
                let (l, r) = (bound(left)?, bound(right)?);
                resolved.packed_ranges = vec![PackedRange::new(
                    ConstExpr::Literal(l.to_string()),
                    ConstExpr::Literal(r.to_string()),
                )];
                resolved.packed_bounds = Some(Box::new([(l.into(), r.into())]));
                resolved.resolved_width = Some(usize::from(l.abs_diff(r)) + 1);
            }
            _ => return None,
        }
        for variable in variables {
            let name = variable.name.spelling.as_str();
            if name.starts_with('\\')
                || !variable.dimensions.is_empty()
                || self.variables.insert(name, net).is_some()
            {
                return None;
            }
            module
                .signals
                .push(Signal::new(name.to_owned(), resolved.clone(), net));
            if let Some(value) = variable.value {
                if !net {
                    return None;
                }
                let lhs = LValue::Ident(name.to_owned());
                let rhs = self.expr(value, 0)?;
                let stmt = Stmt::Assign {
                    lhs,
                    rhs,
                    nonblocking: false,
                };
                let mut process = CombProcess::new(
                    CombProcessKind::ContinuousAssign,
                    None,
                    Some(Vec::new()),
                    vec![stmt],
                );
                process.creation_order = order;
                module.comb_processes.push(process);
            }
        }
        Some(())
    }

    fn name(&self, id: syn::ExprId) -> Option<&'a str> {
        let syn::ExprKind::Name(n) = &self.data.expression(id).kind else {
            return None;
        };
        self.variables
            .contains_key(n.spelling.as_str())
            .then_some(n.spelling.as_str())
    }

    fn expr(&self, id: syn::ExprId, depth: usize) -> Option<Expr> {
        self.value(id, depth, false)
    }

    // Only the outermost expression of a procedural assignment may
    // draw random values. Net drivers and nested operands stay pure.
    fn value(&self, id: syn::ExprId, depth: usize, allow_draw: bool) -> Option<Expr> {
        use syn::ExprKind as E;
        if depth > 384 {
            return None;
        }
        Some(match &self.data.expression(id).kind {
            E::Name(name) if allow_draw && name.spelling == "$urandom" => Expr::Call {
                callee: Callee::System(SystemFunction::Urandom),
                args: Vec::new(),
                arg_order: Vec::new(),
            },
            E::Name(_) => Expr::Ident(self.name(id)?.to_owned()),
            E::Literal(s) if !s.starts_with('"') => {
                typecheck::parse_integral_literal(s)?;
                Expr::Literal(s.clone())
            }
            E::Group(inner) => self.expr(*inner, depth + 1)?,
            E::Call {
                expression,
                arguments,
            } => {
                // Bit-vector queries take only integral expressions. They
                // need no scope lookup, type argument or writable actual.
                let E::Name(name) = &self.data.expression(*expression).kind else {
                    return None;
                };
                let tf = crate::system_functions::lookup(&name.spelling)?;
                let function = match tf.support {
                    crate::system_functions::Support::Function(
                        f @ (SystemFunction::Countbits
                        | SystemFunction::Countones
                        | SystemFunction::Isunknown
                        | SystemFunction::Onehot
                        | SystemFunction::Onehot0),
                    ) => f,
                    crate::system_functions::Support::Function(SystemFunction::Urandom)
                        if allow_draw =>
                    {
                        SystemFunction::Urandom
                    }
                    _ => return None,
                };
                if arguments.len() < tf.min_args
                    || tf.max_args.is_some_and(|max| arguments.len() > max)
                {
                    return None;
                }
                let mut args = Vec::with_capacity(arguments.len());
                for arg in arguments {
                    if arg.name.is_some() {
                        return None;
                    }
                    args.push(Some(self.expr(arg.value?, depth + 1)?));
                }
                Expr::Call {
                    callee: Callee::System(function),
                    args,
                    arg_order: Vec::new(),
                }
            }
            E::Binary {
                left,
                operator,
                right,
            } => Expr::Binary {
                left: Box::new(self.expr(*left, depth + 1)?),
                op: ast::binary_op_from_text(operator)?,
                right: Box::new(self.expr(*right, depth + 1)?),
            },
            _ => return None,
        })
    }

    fn statement(
        &mut self,
        id: syn::StatementId,
        order: usize,
        kind: syn::ProcedureKind,
        out: &mut Vec<Stmt>,
        depth: usize,
    ) -> Option<()> {
        use syn::StatementKind as S;
        let stmt = self.data.statement(id);
        if depth > 64
            || stmt.label.is_some()
            || stmt.attributes.is_some()
            || stmt.qualifier.is_some()
        {
            return None;
        }
        match &stmt.kind {
            S::Empty => (),
            S::Block {
                label: None,
                end_label: None,
                items,
            } => {
                for &child in items {
                    self.statement(child, order, kind, out, depth + 1)?;
                }
            }
            S::Assignment {
                left,
                operator,
                right,
                nonblocking,
                timing: None,
                timing_control: None,
                repeat_count: None,
            } if (*nonblocking == (kind == syn::ProcedureKind::AlwaysFf)
                || kind == syn::ProcedureKind::Always)
                && operator == if *nonblocking { "<=" } else { "=" } =>
            {
                let name = self.name(*left)?;
                if self.variables[name] || *self.writers.entry(name).or_insert(order) != order {
                    return None;
                }
                out.push(Stmt::Assign {
                    lhs: LValue::Ident(name.to_owned()),
                    rhs: self.value(*right, 0, true)?,
                    nonblocking: *nonblocking,
                });
            }
            S::Timing { control, body } if kind == syn::ProcedureKind::Initial => {
                let control = self.data.timing_control(*control);
                // A cycle delay requires the default clocking block, even
                // when the count is a plain decimal number (14.11).
                if control.cycle_delay(self.data).is_some() {
                    return None;
                }
                let syn::TimingControlKind::Delay { value, .. } = control.kind else {
                    return None;
                };
                let syn::ExprKind::Literal(delay) = &self.data.expression(value).kind else {
                    return None;
                };
                let amount = delay.parse::<u32>().ok()?;
                out.push(Stmt::Delay {
                    amount: Expr::Literal(amount.to_string()),
                    ticks_per_unit: self.ticks,
                    ticks_per_precision: 1,
                    precision_steps_per_tick: 1,
                });
                self.statement(*body, order, kind, out, depth + 1)?;
            }
            S::Conditional {
                branches,
                otherwise,
            } => {
                let [branch] = branches.as_slice() else {
                    return None;
                };
                let [condition] = branch.predicate.items.as_slice() else {
                    return None;
                };
                if condition.pattern.is_some() {
                    return None;
                }
                let condition = self.expr(condition.expression, 0)?;
                let mut then_body = Vec::new();
                let mut else_body = Vec::new();
                self.statement(branch.body, order, kind, &mut then_body, depth + 1)?;
                if let Some(id) = otherwise {
                    self.statement(*id, order, kind, &mut else_body, depth + 1)?;
                }
                out.push(Stmt::If {
                    condition,
                    then_body,
                    else_body,
                });
            }
            S::Expression(id) if kind == syn::ProcedureKind::Initial => {
                use syn::ExprKind as E;
                let (callee, args) = match &self.data.expression(*id).kind {
                    E::Call {
                        expression,
                        arguments,
                    } => (*expression, arguments.as_slice()),
                    E::Name(_) => (*id, &[][..]),
                    _ => return None,
                };
                let E::Name(name) = &self.data.expression(callee).kind else {
                    return None;
                };
                let task = match name.spelling.as_str() {
                    "$finish" if args.is_empty() => SystemTask::Finish,
                    "$display" => SystemTask::Display(Radix::Decimal),
                    "$write" => SystemTask::Write(Radix::Decimal),
                    "$fatal" => SystemTask::Fatal,
                    _ => return None,
                };
                let args = args
                    .iter()
                    .map(|arg| {
                        if arg.name.is_some() {
                            return None;
                        }
                        let id = arg.value?;
                        if let E::Literal(s) = &self.data.expression(id).kind
                            && let Some(text) =
                                s.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
                        {
                            return Some(SystemTaskArg::Str(text.to_owned()));
                        }
                        Some(SystemTaskArg::Expr(self.expr(id, 0)?))
                    })
                    .collect::<Option<_>>()?;
                let site = ast::expression_span(self.data.expression(*id).tokens, self.tree);
                out.push(Stmt::SystemTask {
                    task,
                    args,
                    site,
                    assertion: None,
                    home: None,
                });
            }
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ParsedSource;
    use std::path::Path;

    fn bind_top(code: &str) -> Option<Module> {
        let source = ParsedSource::parse(code, Path::new("flat.sv")).unwrap();
        source
            .flat_module("top", &crate::AnalysisOptions::default())
            .map(|(module, _)| module)
    }

    #[test]
    fn process_ids_survive_conversion_and_distinguish_sibling_drivers() {
        let source = "module top;
            logic clk, q;
            wire a = clk, b = clk;
            always_ff @(posedge clk) q <= b;
            initial begin clk = 0; #1; clk = 1; end
        endmodule";
        let flat = bind_top(source).unwrap();
        assert_eq!(
            flat.comb_processes()[0].creation_order(),
            flat.comb_processes()[1].creation_order()
        );
        let analyzed = crate::analyze_source(source, Path::new("full.sv")).unwrap();
        for module in [flat, analyzed.modules()[0].clone()] {
            let mut ids = vec![
                module.comb_processes()[0].process_id(),
                module.comb_processes()[1].process_id(),
                module.ff_processes()[0].process_id(),
                module.initial_processes()[0].process_id(),
            ];
            ids.sort_by_key(|id| id.0);
            ids.dedup();
            assert_eq!(ids.len(), 4);
            let expected = module.ff_processes()[0].process_id();
            let timed = module.run_edge_processes_as_processes(|_| true);
            assert!(timed.ff_processes().is_empty());
            assert_eq!(
                timed
                    .initial_processes()
                    .iter()
                    .filter(|p| p.process_id() == expected)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn fixed_width_scope_matches_the_elaborated_processes() {
        let code = r#"`timescale 1ns/1ps
            module top;
                logic clk;
                logic [15:0] x, q;
                wire [15:0] y = x + 16'd1;
                always_ff @(posedge clk) q <= y;
                initial begin
                    clk = 0; x = 35; #1; clk = 1; #1;
                    if (q !== 36) $fatal(1, "wrong sum");
                    $display("value=%d", q);
                    $finish;
                end
            endmodule"#;
        let module = bind_top(code).unwrap();
        let ir = crate::analyze_source(code, Path::new("flat.sv")).unwrap();
        let full = &ir.modules()[0];
        assert_eq!(module.signals(), full.signals());
        assert_eq!(
            module.ff_processes()[0].body(),
            full.ff_processes()[0].body()
        );
        assert_eq!(
            module.comb_processes()[0].body(),
            full.comb_processes()[0].body()
        );
        assert_eq!(
            module.initial_processes()[0].body(),
            full.initial_processes()[0].body()
        );
    }

    #[test]
    fn edge_triggered_draws_match_full_elaboration() {
        let code = "module top;
            bit clk;
            int seed;
            int unsigned a, b;
            always @(posedge clk) begin
                seed = 17;
                a = $urandom(seed);
                b = $urandom;
            end
            initial begin #1; clk = 1; #1; if (a == b) $fatal(1, \"draws\"); $finish; end
        endmodule";
        let module = bind_top(code).unwrap();
        let ir = crate::analyze_source(code, Path::new("flat.sv")).unwrap();
        let full = &ir.modules()[0];
        assert_eq!(module.signals(), full.signals());
        assert_eq!(module.ff_processes(), full.ff_processes());
        assert_eq!(
            module.initial_processes()[0].body(),
            full.initial_processes()[0].body()
        );
        for invalid in [
            "int x; initial x = 1 + $urandom;",
            "int x; initial x = $urandom(1, 2);",
            "wire [31:0] x = $urandom;",
            "bit clk; always @(clk) clk = 1;",
        ] {
            assert!(bind_top(&format!("module top; {invalid} endmodule")).is_none());
        }
    }

    #[test]
    fn bit_vector_queries_match_full_elaboration() {
        let code = "module top;
            logic [255:0] data;
            wire [31:0] bits = $countbits(data >> 3, 1'b1, 1'bx, 1'b1);
            wire [31:0] ones = $countones(data);
            wire valid = $onehot(data) || $onehot0(data);
            wire unknown = $isunknown(data);
        endmodule";
        let module = bind_top(code).unwrap();
        let ir = crate::analyze_source(code, Path::new("flat.sv")).unwrap();
        let assignments = |m: &Module| {
            m.comb_processes()
                .iter()
                .map(|p| p.body().to_vec())
                .collect::<Vec<_>>()
        };
        assert_eq!(assignments(&module), assignments(&ir.modules()[0]));
        for invalid in [
            "$countbits(data)",
            "$onehot(data, 1)",
            "$countones(other)",
            "$countbits(data,,1)",
        ] {
            assert!(
                bind_top(&format!(
                    "module top; logic data; wire x = {invalid}; endmodule"
                ))
                .is_none()
            );
        }
    }

    #[test]
    fn unknown_names_and_conflicting_writes_require_diagnostics() {
        for code in [
            "module top; logic x; initial x = y; endmodule",
            "module top; wire x; initial x = 1; endmodule",
            "module top; logic x; initial x=1; initial x=2; endmodule",
            "module top; logic x; logic x; endmodule",
            "module top #(parameter N=3); logic [N:0] x; endmodule",
        ] {
            assert!(bind_top(code).is_none(), "{code}");
        }
    }
}
