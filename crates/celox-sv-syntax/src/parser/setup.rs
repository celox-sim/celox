//! System timing checks in specify blocks (IEEE 1800-2023 31.2, 31.5).
use super::*;

impl Parser<'_> {
    pub(super) fn setup_check(&mut self) -> Result<SetupCheck> {
        let start = self.at;
        self.expect("$setup")?;
        self.expect("(")?;
        let data = self.timing_check_event()?;
        self.expect(",")?;
        let reference = self.timing_check_event()?;
        self.expect(",")?;
        let limit = self.constant_parameter_expression()?;
        let notifier = if self.eat(",") && self.peek() != ")" {
            Some(self.name()?)
        } else {
            None
        };
        self.expect(")")?;
        self.expect(";")?;
        Ok(SetupCheck {
            data,
            reference,
            limit,
            notifier,
            tokens: self.range(start),
        })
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
