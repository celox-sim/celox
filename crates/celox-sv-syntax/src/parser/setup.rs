//! System timing checks in specify blocks (IEEE 1800-2023 31.2, 31.5).
use super::*;

impl Parser<'_> {
    pub(super) fn timing_check(&mut self, checks: &mut Vec<SetupCheck>) -> Result<()> {
        let start = self.at;
        let combined = matches!(self.peek(), "$setuphold" | "$recrem");
        // Only $setup takes the data event first (31.3).
        let data_first = self.peek() == "$setup";
        self.at += 1;
        self.expect("(")?;
        let first = self.timing_check_event()?;
        self.expect(",")?;
        let second = self.timing_check_event()?;
        let (data, reference) = if data_first {
            (first, second)
        } else {
            (second, first)
        };
        self.expect(",")?;
        let limit = self.constant_parameter_expression()?;
        let second_limit = if combined {
            self.expect(",")?;
            Some(self.constant_parameter_expression()?)
        } else {
            None
        };
        let notifier = if self.eat(",") && !matches!(self.peek(), ")" | ",") {
            Some(self.name()?)
        } else {
            None
        };
        if combined {
            // Empty optional arguments have no effect (31.3.3, 31.3.6).
            // Keep the entire item unsupported if an argument supplies a
            // timestamp or timecheck condition, or a delayed terminal.
            for _ in 0..4 {
                if !self.eat(",") {
                    break;
                }
                if !matches!(self.peek(), ")" | ",") {
                    return Err(self.unsupported("specify block with an extended timing check"));
                }
            }
        }
        self.expect(")")?;
        self.expect(";")?;
        let first = SetupCheck {
            data,
            reference,
            limit,
            notifier,
            tokens: self.range(start),
        };
        if let Some(limit) = second_limit {
            checks.push(first.clone());
            checks.push(SetupCheck { limit, ..first });
        } else {
            checks.push(first);
        }
        Ok(())
    }

    fn timing_check_event(&mut self) -> Result<TimingCheckEvent> {
        use EdgeDescriptor::*;
        let edges = if self.eat("posedge") {
            vec![ZeroOne, ZeroX, XOne]
        } else if self.eat("negedge") {
            vec![OneZero, OneX, XZero]
        } else if self.eat("edge") {
            if self.eat("[") {
                let mut edges = vec![self.edge_descriptor()?];
                while self.eat(",") {
                    if edges.len() == 6 {
                        return Err(self.error("at most six edge descriptors are allowed"));
                    }
                    edges.push(self.edge_descriptor()?);
                }
                self.expect("]")?;
                edges
            } else {
                vec![ZeroOne, ZeroX, XOne, OneZero, OneX, XZero]
            }
        } else {
            Vec::new()
        };
        let start = self.at;
        let name = self.name()?;
        let mut terminal = self.node(start, ExprKind::Name(name))?;
        if self.peek() == "[" {
            let dimension = self.dimension()?;
            if !matches!(
                dimension.kind,
                DimensionKind::Index(_) | DimensionKind::Range { .. }
            ) {
                return Err(
                    self.error_at(dimension.tokens, "expected a constant timing check select")
                );
            }
            terminal = self.node(
                start,
                ExprKind::Select {
                    expression: terminal,
                    dimension: Box::new(dimension),
                },
            )?;
        }
        if matches!(self.peek(), "." | "[") {
            return Err(self.unsupported("hierarchical or multidimensional timing check terminal"));
        }
        let condition = self.eat("&&&").then(|| self.expression(0)).transpose()?;
        Ok(TimingCheckEvent {
            edges,
            terminal,
            condition,
        })
    }

    fn edge_descriptor(&mut self) -> Result<EdgeDescriptor> {
        use EdgeDescriptor::*;
        // A leading decimal digit followed by X or Z lexes as two tokens.
        // The spelling spans must touch (Syntax 31-15, footnote 38).
        let first = self
            .token()
            .ok_or_else(|| self.error("expected an edge descriptor"))?;
        let descriptor = match first.text {
            "01" => ZeroOne,
            "10" => OneZero,
            "x0" | "X0" | "z0" | "Z0" => XZero,
            "x1" | "X1" | "z1" | "Z1" => XOne,
            "0" | "1" if matches!(self.nth(1), "x" | "X" | "z" | "Z") => {
                let next = self.tokens.at(self.indices[self.at + 1]);
                let span = first.origin.spelling;
                if span.file != next.origin.spelling.file || span.end != next.origin.spelling.start
                {
                    return Err(self.error("embedded whitespace in an edge descriptor"));
                }
                let edge = if first.text == "0" { ZeroX } else { OneX };
                self.at += 1;
                edge
            }
            _ => return Err(self.error("invalid edge descriptor")),
        };
        self.at += 1;
        Ok(descriptor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_checks_keep_their_event_roles_and_limit_order() {
        let code = "module M(input d,clk); specify
                        $setup(d, posedge clk, 2);
                        $hold(posedge clk, d, 2,);
                        $recovery(posedge clk, d, 2);
                        $removal(posedge clk, d, 2);
                        $setuphold(posedge clk, d, 3, 4,,,,,);
                        $recrem(posedge clk, d, 5, 6);
                    endspecify endmodule";
        let syntax = Declarations::parse(code, Path::new("checks.sv")).unwrap();
        let BodyItemKind::Specify(block) = &syntax.body_item(syntax.units[0].items[0]).kind else {
            panic!("expected a specify block");
        };
        let names = [
            "$setup",
            "$hold",
            "$recovery",
            "$removal",
            "$setuphold",
            "$setuphold",
            "$recrem",
            "$recrem",
        ];
        assert_eq!(block.setup_checks.len(), names.len());
        assert_eq!(block.setup_checks[4].tokens, block.setup_checks[5].tokens);
        assert_eq!(block.setup_checks[6].tokens, block.setup_checks[7].tokens);
        for ((check, name), limit) in block
            .setup_checks
            .iter()
            .zip(names)
            .zip(["2", "2", "2", "2", "3", "4", "5", "6"])
        {
            assert_eq!(
                syntax.token_text(syntax.expression(check.limit).tokens),
                limit
            );
            assert_eq!(check.name(&syntax), name);
            assert_eq!(
                syntax.token_text(syntax.expression(check.data.terminal).tokens),
                "d"
            );
            assert_eq!(
                syntax.token_text(syntax.expression(check.reference.terminal).tokens),
                "clk"
            );
            assert!(check.notifier.is_none());
        }
    }

    #[test]
    fn setup_edge_descriptors_require_a_single_transition() {
        for descriptor in ["0 x", "1 Z", "00", "11", "ZZ", "xz", "x1,"] {
            let code = format!(
                "module M(input a,b); specify $setup(a, edge[{descriptor}] b, 1); endspecify endmodule"
            );
            Declarations::parse(&code, Path::new("setup.sv")).unwrap_err();
        }
    }

    #[test]
    fn setup_edge_descriptors_treat_z_like_x() {
        use EdgeDescriptor::*;
        let code = "module M(input a,b); specify $setup(posedge a, edge[01,0Z,x1,1x,10,Z0] b, 1,); endspecify endmodule";
        let syntax = Declarations::parse(code, Path::new("setup.sv")).unwrap();
        let BodyItemKind::Specify(block) = &syntax.body_item(syntax.units[0].items[0]).kind else {
            panic!("expected a specify block");
        };
        let check = &block.setup_checks[0];
        assert_eq!(check.data.edges, [ZeroOne, ZeroX, XOne]);
        assert_eq!(
            check.reference.edges,
            [ZeroOne, ZeroX, XOne, OneX, OneZero, XZero]
        );
        assert_eq!(check.notifier, None);
    }
}
