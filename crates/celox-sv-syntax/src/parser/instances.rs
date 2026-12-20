//! Authored instance grammar; declaration lookahead only determines the item
//! boundary. Parameter and connection values reuse the flat expression parser.
use super::*;
impl Parser<'_> {
    pub(super) fn instantiation_start(&self) -> bool {
        if matches!(
            self.peek(),
            "assert"
                | "assume"
                | "cover"
                | "restrict"
                | "modport"
                | "bind"
                | "let"
                | "checker"
                | "covergroup"
                | "class"
                | "property"
                | "sequence"
                | "clocking"
                | "input"
                | "output"
                | "inout"
                | "ref"
                | "nettype"
                | "and"
                | "nand"
                | "or"
                | "nor"
                | "xor"
                | "xnor"
                | "buf"
                | "not"
                | "bufif0"
                | "bufif1"
                | "notif0"
                | "notif1"
                | "nmos"
                | "pmos"
                | "rnmos"
                | "rpmos"
                | "cmos"
                | "rcmos"
                | "tran"
                | "rtran"
                | "tranif0"
                | "tranif1"
                | "rtranif0"
                | "rtranif1"
                | "pullup"
                | "pulldown"
        ) || self.net_start()
            || super::expressions::builtin(self.peek())
        {
            return false;
        }
        let Some(name) = self.declaration_name_cursor() else {
            return false;
        };
        self.instance_arguments_follow(name)
    }

    fn instance_arguments_follow(&self, name: usize) -> bool {
        let word = |at: usize| {
            self.indices
                .get(at)
                .map_or("", |index| self.tokens.at(*index).text)
        };
        let mut at = name + 1;
        while word(at) == "[" {
            let mut depth = 1usize;
            at += 1;
            while depth != 0 {
                match word(at) {
                    "[" => depth += 1,
                    "]" => depth -= 1,
                    "" => return false,
                    _ => {}
                }
                at += 1;
            }
        }
        word(at) == "("
    }
    /// A checker instantiation and a local variable declaration can start
    /// with the same two names. Only the former has a port list following
    /// the instance name and its optional unpacked dimensions (17.3).
    pub(super) fn procedural_checker_start(&self) -> bool {
        let scoped = self.nth(1) == "::";
        let name = if scoped { 3 } else { 1 };
        if !matches!(self.nth(name + 1), "(" | "[") {
            return false;
        }
        let identifier = |offset: usize| {
            self.indices.get(self.at + offset).is_some_and(|&index| {
                let token = self.tokens.at(index);
                matches!(
                    token.kind,
                    TokenKind::Identifier | TokenKind::EscapedIdentifier
                ) && !self.reserved_identifier(token)
            })
        };
        (identifier(0) || scoped && self.peek() == "$unit")
            && (!scoped || identifier(2))
            && identifier(name)
            && self.instance_arguments_follow(self.at + name)
    }

    pub(super) fn procedural_checker(&mut self) -> Result<StatementKind> {
        let start = self.at;
        if self.eat("$unit") {
            self.expect("::")?;
        } else if self.nth(1) == "::" {
            self.name()?;
            self.expect("::")?;
        }
        self.name()?;
        self.name()?;
        let dimensions = self.dimensions()?;
        self.validate_unpacked_dimensions(&dimensions)?;
        let connections = self.instance_connections()?;
        let mut wildcard = false;
        for connection in connections {
            if matches!(connection.kind, InstanceConnectionKind::Wildcard) {
                if wildcard {
                    return Err(self.error_at(
                        connection.tokens,
                        "repeated wildcard checker port connection",
                    ));
                }
                wildcard = true;
            }
        }
        self.expect(";")?;
        let tokens = self.range(start);
        // Execution needs a pending procedural assertion queue (17.3).
        // A static checker expansion would monitor the wrong clock ticks.
        if !self.syntax_only {
            return Err(self.unsupported_at(tokens, "procedural checker instantiation"));
        }
        Ok(StatementKind::Unconverted {
            category: "procedural checker instantiation".into(),
            tokens,
            items: Vec::new(),
        })
    }

    pub(super) fn instantiation(&mut self) -> Result<InstantiationId> {
        let start = self.at;
        let name = self.name()?;
        let parameters = if self.eat("#") {
            self.expect("(")?;
            let mut parameters = Vec::new();
            if !self.eat(")") {
                let named = self.peek() == ".";
                loop {
                    let name = if named {
                        self.expect(".")?;
                        Some(self.name()?)
                    } else {
                        None
                    };
                    let value = if named {
                        self.expect("(")?;
                        if self.eat(")") {
                            None
                        } else {
                            let value = self.parameter_expression()?;
                            self.expect(")")?;
                            Some(value)
                        }
                    } else {
                        Some(self.parameter_expression()?)
                    };
                    parameters.push(Argument { name, value });
                    if self.eat(")") {
                        break;
                    }
                    self.expect(",")?;
                }
            }
            Some(parameters)
        } else {
            None
        };
        let mut instances = Vec::new();
        loop {
            let start = self.at;
            let name = self.name()?;
            let dimensions = self.dimensions()?;
            self.validate_unpacked_dimensions(&dimensions)?;
            let connections = self.instance_connections()?;
            instances.push(InstanceDeclarator {
                name,
                dimensions,
                connections,
                tokens: self.range(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")?;
        let id = InstantiationId(self.instantiations.len());
        self.instantiations.push(Instantiation {
            name,
            parameters,
            instances,
            tokens: self.range(start),
        });
        Ok(id)
    }
    fn instance_connections(&mut self) -> Result<Vec<InstanceConnection>> {
        self.expect("(")?;
        if self.eat(")") {
            return Ok(Vec::new());
        }
        let mut connections = Vec::new();
        let mut named = None;
        loop {
            let start = self.at;
            self.attributes()?;
            let is_named = matches!(self.peek(), "." | ".*");
            if named.is_some_and(|named| named != is_named) {
                return Err(self.error("mixed named and ordered port connections"));
            }
            named = Some(is_named);
            let kind = if self.eat(".*") {
                InstanceConnectionKind::Wildcard
            } else if self.eat(".") {
                let name = self.name()?;
                let value = if self.eat("(") {
                    if self.eat(")") {
                        ConnectionValue::Empty
                    } else {
                        let expression = self.checker_actual()?;
                        self.expect(")")?;
                        ConnectionValue::Expression(expression)
                    }
                } else {
                    ConnectionValue::Implicit
                };
                InstanceConnectionKind::Named { name, value }
            } else {
                InstanceConnectionKind::Ordered(if matches!(self.peek(), "," | ")") {
                    None
                } else {
                    Some(self.checker_actual()?)
                })
            };
            connections.push(InstanceConnection {
                kind,
                tokens: self.range(start),
            });
            if self.eat(")") {
                break;
            }
            self.expect(",")?;
        }
        Ok(connections)
    }
}
