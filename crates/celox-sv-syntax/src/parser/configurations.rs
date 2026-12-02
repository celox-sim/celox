//! Configuration declarations (IEEE 1800-2023 33.4.1).
use super::*;

impl Parser<'_> {
    pub(super) fn configuration(&mut self) -> Result<Configuration> {
        let start = self.at;
        self.expect("config")?;
        let name = self.name()?;
        self.expect(";")?;
        let mut localparams = Vec::new();
        loop {
            while self.directive()? {}
            if self.peek() != "localparam" {
                break;
            }
            localparams.push(self.parameter_declaration()?);
        }
        self.expect("design")?;
        let mut design = Vec::new();
        while !self.eat(";") {
            design.push(self.library_cell()?);
        }
        let mut rules = Vec::new();
        let mut default_liblist = false;
        while !self.eat("endconfig") {
            if self.directive()? {
                continue;
            }
            let selector = if self.eat("default") {
                ConfigSelector::Default
            } else if self.eat("cell") {
                ConfigSelector::Cell(self.library_cell()?)
            } else {
                self.expect("instance")?;
                let mut path = vec![self.name()?];
                while self.eat(".") {
                    path.push(self.name()?);
                }
                ConfigSelector::Instance(path)
            };
            let binding = if self.eat("liblist") {
                if matches!(selector, ConfigSelector::Default) {
                    if default_liblist {
                        return Err(self.error("duplicate default liblist in a configuration"));
                    }
                    default_liblist = true;
                }
                if matches!(&selector, ConfigSelector::Cell(cell) if cell.library.is_some()) {
                    return Err(self.error(
                        "a cell selection with liblist cannot qualify the cell with a library",
                    ));
                }
                let mut libraries = Vec::new();
                while self.peek() != ";" {
                    libraries.push(self.name()?);
                }
                ConfigBinding::Libraries(libraries)
            } else {
                if selector == ConfigSelector::Default {
                    return Err(self.error("a default configuration clause requires liblist"));
                }
                self.expect("use")?;
                let cell = if matches!(self.peek(), "." | "#") {
                    None
                } else {
                    Some(self.library_cell()?)
                };
                let parameters = if self.eat("#") {
                    self.expect("(")?;
                    let values = if self.peek() == ")" {
                        Vec::new()
                    } else {
                        self.config_arguments()?
                    };
                    self.expect(")")?;
                    Some(values)
                } else if self.peek() == "." {
                    Some(self.config_arguments()?)
                } else {
                    None
                };
                let configuration = self.eat(":");
                if configuration {
                    self.expect("config")?;
                }
                ConfigBinding::Use {
                    cell,
                    parameters,
                    configuration,
                }
            };
            self.expect(";")?;
            rules.push((selector, binding));
        }
        self.end_label(Some(&name))?;
        Ok(Configuration {
            name,
            localparams,
            design,
            rules,
            tokens: self.range(start),
        })
    }

    fn config_arguments(&mut self) -> Result<Vec<Argument>> {
        let mut arguments = Vec::new();
        loop {
            self.expect(".")?;
            let name = self.name()?;
            self.expect("(")?;
            let value = if self.peek() == ")" {
                None
            } else {
                Some(self.parameter_expression()?)
            };
            self.expect(")")?;
            arguments.push(Argument {
                name: Some(name),
                value,
            });
            if !self.eat(",") {
                return Ok(arguments);
            }
        }
    }

    fn library_cell(&mut self) -> Result<LibraryCell> {
        let first = self.name()?;
        // In a use clause, a dot followed by a parameter and '(' starts
        // the overrides of the cell just read.
        if self.peek() == "." && self.nth(2) != "(" {
            self.at += 1;
            Ok(LibraryCell {
                library: Some(first),
                cell: self.name()?,
            })
        } else {
            Ok(LibraryCell {
                library: None,
                cell: first,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_design_libraries_and_hierarchical_rules_in_order() {
        let tree = Declarations::parse(
            r#"
            config c;
              localparam int W = 8;
              design rtl.cpu bus;
              default liblist rtl gates;
              cell flop liblist;
              instance cpu.core use gates.core:config;
              cell rtl.ram use sram.W(W);
            endconfig
            "#,
            std::path::Path::new("design.sv"),
        )
        .unwrap();
        let config = &tree.configurations[0];
        assert_eq!(config.name.value(), "c");
        assert_eq!(config.localparams.len(), 1);
        assert_eq!(config.design[0].library.as_ref().unwrap().value(), "rtl");
        assert_eq!(config.design[0].cell.value(), "cpu");
        assert!(config.design[1].library.is_none());
        assert_eq!(config.design[1].cell.value(), "bus");
        assert!(
            matches!(&config.rules[0], (ConfigSelector::Default, ConfigBinding::Libraries(libs))
            if libs.iter().map(Name::value).collect::<Vec<_>>() == ["rtl", "gates"])
        );
        assert!(
            matches!(&config.rules[1], (ConfigSelector::Cell(cell), ConfigBinding::Libraries(libs))
            if cell.cell.value() == "flop" && libs.is_empty())
        );
        assert!(
            matches!(&config.rules[2], (ConfigSelector::Instance(path), ConfigBinding::Use { cell: Some(cell), configuration: true, .. })
            if path.iter().map(Name::value).collect::<Vec<_>>() == ["cpu", "core"]
                && cell.library.as_ref().unwrap().value() == "gates")
        );
        assert!(
            matches!(&config.rules[3], (ConfigSelector::Cell(source), ConfigBinding::Use { cell: Some(target), parameters: Some(args), .. })
            if source.cell.value() == "ram" && target.cell.value() == "sram"
                && args[0].name.as_ref().unwrap().value() == "W")
        );
    }

    #[test]
    fn optional_overrides_preserve_explicit_resets() {
        let tree = Declarations::parse(
            r#"
            config c; design work.top;
              cell A use B;
              instance top.a use #();
              instance top.b use work.B #(.W(), .S(3));
              cell C use .P(4);
            endconfig : c
        "#,
            std::path::Path::new("overrides.sv"),
        )
        .unwrap();
        let rules = &tree.configurations[0].rules;
        let args = |i: usize| match &rules[i].1 {
            ConfigBinding::Use { parameters, .. } => parameters.as_deref(),
            _ => panic!("expected use clause"),
        };
        assert!(args(0).is_none());
        assert!(args(1).unwrap().is_empty());
        assert_eq!(args(2).unwrap()[0].name.as_ref().unwrap().value(), "W");
        assert!(args(2).unwrap()[0].value.is_none());
        assert!(args(2).unwrap()[1].value.is_some());
        assert_eq!(args(3).unwrap().len(), 1);
    }

    #[test]
    fn overrides_preserve_min_typ_max_parameter_expressions() {
        let tree = Declarations::parse(
            "config c; design top; cell A use B.P(1:2:3); instance top.a use #(.P(4:5:6)); endconfig",
            std::path::Path::new("config.sv"),
        )
        .unwrap();
        for ((_, binding), expected) in tree.configurations[0]
            .rules
            .iter()
            .zip([["1", "2", "3"], ["4", "5", "6"]])
        {
            let ConfigBinding::Use {
                parameters: Some(arguments),
                ..
            } = binding
            else {
                panic!("expected named parameter assignment");
            };
            let ExprKind::MinTypMax {
                minimum,
                typical,
                maximum,
            } = tree.expression(arguments[0].value.unwrap()).kind
            else {
                panic!("expected min/typ/max expression");
            };
            for (id, expected) in [minimum, typical, maximum].into_iter().zip(expected) {
                assert!(
                    matches!(&tree.expression(id).kind, ExprKind::Literal(value) if value == expected)
                );
            }
        }
    }

    #[test]
    fn compiler_directives_between_configuration_items() {
        let tree = Declarations::parse(
            r#"config c;
               `line 20 "mapped.sv" 0
               localparam int N = 2;
               `line 30 "mapped.sv" 0
               design top;
               `line 40 "mapped.sv" 0
               default liblist work;
               `line 50 "mapped.sv" 0
               cell A use B;
               `line 60 "mapped.sv" 0
               endconfig"#,
            std::path::Path::new("config.sv"),
        )
        .unwrap();
        let config = &tree.configurations[0];
        assert_eq!(tree.directives.len(), 5);
        assert_eq!(config.localparams.len(), 1);
        assert_eq!(config.design[0].cell.value(), "top");
        assert_eq!(config.rules.len(), 2);
    }

    #[test]
    fn configuration_clauses_and_end_labels_are_checked() {
        for (body, message) in [
            (
                "config c; default liblist work; endconfig",
                "expected `design`",
            ),
            (
                "config c; design x; default use x; endconfig",
                "requires liblist",
            ),
            (
                "config c; design x; default liblist; default liblist work; endconfig",
                "duplicate default",
            ),
            (
                "config c; design x; cell work.x liblist work; endconfig",
                "cannot qualify",
            ),
            ("config c; design x; endconfig : other", "end label"),
            (
                "module x; config c; design x; endconfig endmodule",
                "compilation-unit scope",
            ),
        ] {
            let error = Declarations::parse(body, std::path::Path::new("rules.sv")).unwrap_err();
            assert!(error.to_string().contains(message), "{body}: {error}");
        }
    }
}
