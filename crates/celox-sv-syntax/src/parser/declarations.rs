use super::*;

struct UnitFrame {
    unit: Unit,
    start: usize,
    body_start: usize,
    end: &'static str,
    scopes: Vec<&'static str>,
    delimiters: Vec<&'static str>,
    conditional: bool,
    prototype: bool,
    item_start: bool,
    label_pending: bool,
    header_pending: bool,
    builder: super::generate::Builder,
    typed_category: Option<String>,
    checkers: Vec<CheckerFrame>,
    classes: Vec<ClassFrame>,
    /// Named sequences and properties and concurrent assertions that are
    /// items of the design element itself, for instance substitution.
    assertion_declarations: Vec<AssertionDeclarationId>,
    concurrent_assertions: Vec<ProcedureId>,
}

struct ClassFrame {
    start: usize,
    items: Vec<BodyItemId>,
}

struct CheckerFrame {
    start: usize,
    depth: usize,
    builder: super::generate::Builder,
    raw: Option<(usize, String)>,
}

impl UnitFrame {
    fn checker_ready(&self) -> bool {
        self.checkers.last().is_some_and(|checker| {
            !self.scopes[checker.depth..].iter().any(|scope| {
                matches!(
                    *scope,
                    "endclass" | "endclocking" | "endproperty" | "endsequence" | "endspecify"
                )
            })
        })
    }
    /// Whether the next item is an item of the design element itself,
    /// outside generate blocks, checkers, classes and other scopes.
    fn element_item(&self) -> bool {
        self.scopes.iter().all(|scope| *scope == "endgenerate")
            && self.checkers.is_empty()
            && self.classes.is_empty()
            && self.builder.element_scope()
    }
    fn parses_items(&self) -> bool {
        !self.typed_scope() || self.checker_ready()
    }
    fn pending(&mut self, start: usize) {
        if self.checker_ready() {
            self.checkers
                .last_mut()
                .unwrap()
                .builder
                .pending
                .get_or_insert(start);
        } else {
            self.builder.pending.get_or_insert(start);
        }
    }
    fn boundary(&mut self, parser: &mut Parser<'_>) -> Result<bool> {
        if self.checker_ready() {
            self.checkers
                .last_mut()
                .unwrap()
                .builder
                .boundary(parser, &mut self.scopes)
        } else {
            self.builder.boundary(parser, &mut self.scopes)
        }
    }
    fn typed_scope(&self) -> bool {
        self.scopes.iter().any(|scope| {
            matches!(
                *scope,
                "endclass"
                    | "endchecker"
                    | "endclocking"
                    | "endproperty"
                    | "endsequence"
                    | "endspecify"
            )
        })
    }
    fn record(&mut self, parser: &mut Parser<'_>, start: usize, kind: BodyItemKind) -> Result<()> {
        if self.checker_ready() {
            let checker = self.checkers.last_mut().unwrap();
            checker.raw = None;
            checker.builder.complete(parser, start, kind)?;
        } else if let Some(class) = self.classes.last_mut() {
            if self.scopes.last() == Some(&"endclass") {
                parser.class_item(&kind);
            }
            class
                .items
                .push(super::generate::Builder::node(parser, start, kind)?);
        } else if !self.typed_scope() {
            self.builder.complete(parser, start, kind)?;
            self.typed_category = None;
            self.conditional = self.builder.active();
        }
        self.item_start = true;
        Ok(())
    }
}

impl Parser<'_> {
    fn checker_header(&mut self) -> Result<usize> {
        let start = self.at;
        self.expect("checker")?;
        while self.directive()? {}
        let name = self.name()?;
        let mut ports = Vec::new();
        let mut output = false;
        let mut ty = checkers::FormalType::Untyped;
        while self.directive()? {}
        if self.eat("(") && !self.eat(")") {
            loop {
                while self.directive()? {}
                self.attributes()?;
                let direction = matches!(self.peek(), "input" | "output");
                if direction {
                    output = self.peek() == "output";
                    self.at += 1;
                }
                if self.eat("event") {
                    ty = checkers::FormalType::Event;
                } else if self.eat("untyped") {
                    ty = checkers::FormalType::Untyped;
                } else if matches!(self.peek(), "property" | "sequence") {
                    self.at += 1;
                    ty = checkers::FormalType::Other;
                } else if self.starts_type() {
                    ty = checkers::FormalType::Data(self.data_type()?);
                } else if direction && !self.syntax_only {
                    // A property formal may have an empty implicit data type.
                    // The direction rule in 17.2 is a semantic restriction.
                    return Err(self.error("an explicit checker port direction requires a formal type (IEEE 1800-2023 17.2)"));
                }
                let formal = self.name()?;
                if ports
                    .iter()
                    .any(|port: &checkers::Formal| port.name.value() == formal.value())
                {
                    return Err(
                        self.error(format!("duplicate checker formal `{}`", formal.value()))
                    );
                }
                let array = !self.dimensions()?.is_empty();
                while self.directive()? {}
                let default = self.eat("=");
                if default {
                    self.checker_default()?;
                }
                ports.push(checkers::Formal {
                    name: formal,
                    ty,
                    output,
                    array,
                    default,
                });
                while self.directive()? {}
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        while self.directive()? {}
        self.expect(";")?;
        self.checker_headers.push(checkers::Header {
            name,
            ports,
            tokens: self.range(start),
        });
        Ok(start)
    }
    // SVA actuals remain an explicit opaque header class. Validate their
    // delimiter/termination boundary without narrowing them to data expressions.
    fn checker_default(&mut self) -> Result<()> {
        let start = self.at;
        let mut delimiters = Vec::new();
        loop {
            match self.peek() {
                "," | ")" if delimiters.is_empty() => {
                    if self.at == start {
                        return Err(self.error("expected a checker port default"));
                    }
                    return Ok(());
                }
                "" | ";" if delimiters.is_empty() => {
                    return Err(self.error("unterminated checker port default"));
                }
                "(" => delimiters.push(")"),
                "[" => delimiters.push("]"),
                "{" => delimiters.push("}"),
                word if delimiters.last().copied() == Some(word) => {
                    delimiters.pop();
                }
                ")" | "]" | "}" | "" => return Err(self.error("unbalanced checker port default")),
                _ => {}
            }
            self.at += 1;
        }
    }

    fn source_declaration(&mut self, start: usize, kind: BodyItemKind) -> Result<()> {
        let id = super::generate::Builder::node(self, start, kind)?;
        self.source_items.push(SourceItem {
            kind: SourceItemKind::Declaration(id),
            tokens: self.range(start),
        });
        Ok(())
    }
    pub(super) fn units(&mut self) -> Result<Vec<Unit>> {
        let mut units = Vec::new();
        let mut delimiters = Vec::new();
        let mut scopes = Vec::new();
        let mut blocked_subroutines = 0usize;
        let mut prototype = false;
        let mut class_boundary = false;
        let mut captured: Vec<(usize, String, Vec<BodyItemId>)> = Vec::new();
        // Start, first grammar token, declared opaque category. Metadata inside
        // unconverted scopes remains available without becoming global items.
        let mut pending: Option<(usize, usize, String)> = None;
        while !self.peek().is_empty() {
            if self.directive()? {
                continue;
            }
            if pending.is_none() && scopes.is_empty() && delimiters.is_empty() {
                let start = self.at;
                self.attributes()?;
                if self.peek().is_empty() {
                    return Err(self.error("attribute without a source declaration"));
                }
                // `virtual class` declares a class (IEEE 1800-2023 8.21), as
                // `class` does.
                let category = if self.peek() == "virtual" && self.nth(1) == "class" {
                    "class"
                } else {
                    self.peek()
                };
                pending = Some((start, self.at, category.to_owned()));
            }
            if class_boundary
                && scopes.last() == Some(&"endclass")
                && delimiters.is_empty()
                && self.peek() == "(*"
            {
                self.attributes()?;
                continue;
            }
            let root = scopes.is_empty() && delimiters.is_empty();
            let start = pending.as_ref().map_or(self.at, |value| value.0);
            if root
                && self.peek() == "config"
                && self.token().is_some_and(|t| self.reserved_identifier(t))
            {
                let configuration = self.configuration()?;
                self.configurations.push(configuration);
                pending = None;
                continue;
            }
            if root && self.peek() == "primitive" {
                let primitive = self.primitive()?;
                self.primitives.push(primitive);
                pending = None;
                continue;
            }
            if self.unit_start() {
                let id = SourceUnitId(units.len());
                units.push(self.unit()?);
                if root {
                    self.source_items.push(SourceItem {
                        kind: SourceItemKind::Unit(id),
                        tokens: self.range(start),
                    });
                    pending = None;
                }
                continue;
            }
            let item_start = self.at;
            let in_checker = captured
                .last()
                .is_some_and(|(_, category, _)| category == "checker")
                && scopes.last() == Some(&"endchecker");
            let checker_assertion = in_checker
                && (self.concurrent_checker_item(0)
                    || self.nth(1) == ":" && self.concurrent_checker_item(2));
            let checker_elaboration_task = in_checker
                && delimiters.is_empty()
                && matches!(self.peek(), "$fatal" | "$error" | "$warning" | "$info");
            if root
                && delimiters.is_empty()
                && matches!(self.peek(), "$fatal" | "$error" | "$warning" | "$info")
            {
                return Err(self.error(
                    "elaboration system task outside a module, interface, program, or checker (IEEE 1800-2023 20.11)",
                ));
            }
            let kind = if checker_assertion {
                Some(BodyItemKind::Procedure(self.module_assertion(true)?))
            } else if checker_elaboration_task {
                Some(BodyItemKind::ElaborationTask(self.elaboration_task()?))
            } else if self.dpi_start() {
                Some(BodyItemKind::Dpi(self.dpi_declaration()?))
            } else if self.package_binding_start() {
                Some(BodyItemKind::PackageBinding(self.package_binding()?))
            } else if self.peek() == "typedef" {
                Some(BodyItemKind::TypeAlias(self.type_alias()?))
            } else if matches!(self.peek(), "timeunit" | "timeprecision") {
                Some(BodyItemKind::Time(self.time_declaration()?))
            } else if delimiters.is_empty() && self.peek() == "specparam" {
                return Err(self.error("specparam declaration outside a module"));
            } else if delimiters.is_empty() && matches!(self.peek(), "parameter" | "localparam") {
                Some(BodyItemKind::Parameter(self.parameter_declaration()?))
            } else if root
                && pending.as_ref().is_some_and(|value| value.1 == self.at)
                && (self.logic_gate_start() || self.primitive_instance_start())
            {
                Some(BodyItemKind::LogicGate(Box::new(self.logic_gate()?)))
            } else if delimiters.is_empty() && self.peek() == "assign" {
                Some(BodyItemKind::Assign(self.assign_statement()?))
            } else if delimiters.is_empty() && self.peek() == "covergroup" {
                let in_class = scopes.last() == Some(&"endclass");
                Some(BodyItemKind::Covergroup(
                    self.covergroup_declaration(in_class, false)?,
                ))
            } else if delimiters.is_empty()
                && blocked_subroutines == 0
                && matches!(self.peek(), "function" | "task")
            {
                let keyword = self.at;
                let id = self.subroutine(prototype)?;
                self.class_method(keyword, id)?;
                prototype = false;
                Some(BodyItemKind::Subroutine(id))
            } else if delimiters.is_empty() && self.external_constraint_start() {
                let scope = self.lexical_scope(Vec::new());
                self.external_constraint(&scope)?;
                Some(BodyItemKind::Unconverted {
                    category: "constraint".to_string(),
                    items: Vec::new(),
                })
            } else if root
                && pending.as_ref().is_some_and(|value| value.1 == self.at)
                && self.net_start()
            {
                Some(BodyItemKind::Net(self.net_declaration()?))
            } else if root
                && pending.as_ref().is_some_and(|value| value.1 == self.at)
                && self.body_data_start()
            {
                Some(BodyItemKind::Data(self.body_data_declaration()?))
            } else {
                None
            };
            if let Some(kind) = kind {
                if scopes.last() == Some(&"endclass") && delimiters.is_empty() {
                    self.class_item(&kind);
                }
                if root {
                    self.source_declaration(start, kind)?;
                    pending = None;
                } else if let Some((_, _, items)) = captured.last_mut() {
                    items.push(super::generate::Builder::node(self, item_start, kind)?);
                }
                if scopes.last() == Some(&"endclass") && delimiters.is_empty() {
                    class_boundary = true;
                }
                continue;
            }
            if class_boundary && scopes.last() == Some(&"endclass") && delimiters.is_empty() {
                if self.class_constraint_start() {
                    self.class_constraint()?;
                    continue;
                }
                if self.class_property_start() {
                    self.class_property()?;
                    continue;
                }
                class_boundary = false;
            }
            if root
                && pending.as_ref().is_some_and(|value| value.1 == self.at)
                && self.token().is_some_and(|token| {
                    matches!(
                        token.kind,
                        TokenKind::Identifier | TokenKind::EscapedIdentifier
                    ) && !self.reserved_identifier(token)
                })
            {
                return Err(self.error("unrecognized source declaration"));
            }
            let word = self.peek();
            let mut complete = false;
            let mut closed = false;
            let mut completed_children = Vec::new();
            let opening = delimiters.is_empty()
                && matches!(word, "class" | "checker" | "clocking" | "sequence")
                || delimiters.is_empty()
                    && word == "property"
                    && (self.at == 0
                        || !matches!(
                            self.tokens.at(self.indices[self.at - 1]).text,
                            "assert" | "assume" | "cover" | "restrict"
                        ));
            if opening {
                captured.push((self.at, word.to_owned(), Vec::new()));
                if word == "class" {
                    let items = self.class_header()?;
                    captured.last_mut().unwrap().2.extend(items);
                    scopes.push("endclass");
                    class_boundary = true;
                    continue;
                }
                if word == "checker" {
                    self.checker_header()?;
                    scopes.push("endchecker");
                    continue;
                }
            }
            let closing = delimiters.is_empty() && scopes.last().copied() == Some(word);
            match word {
                "extern" | "pure" if delimiters.is_empty() => prototype = true,
                ";" if delimiters.is_empty() => {
                    prototype = false;
                    complete = scopes.is_empty();
                }
                "class" if delimiters.is_empty() => scopes.push("endclass"),
                "checker" if delimiters.is_empty() => scopes.push("endchecker"),
                "clocking" if delimiters.is_empty() => scopes.push("endclocking"),
                "property"
                    if delimiters.is_empty()
                        && (self.at == 0
                            || !matches!(
                                self.tokens.at(self.indices[self.at - 1]).text,
                                "assert" | "assume" | "cover" | "restrict"
                            )) =>
                {
                    scopes.push("endproperty");
                    blocked_subroutines += 1;
                }
                "sequence" if delimiters.is_empty() => {
                    scopes.push("endsequence");
                    blocked_subroutines += 1;
                }
                word if delimiters.is_empty() && scopes.last().copied() == Some(word) => {
                    let ended = scopes.pop().unwrap();
                    if matches!(ended, "endproperty" | "endsequence") {
                        blocked_subroutines -= 1;
                    }
                    closed = scopes.is_empty();
                }
                "(" => delimiters.push(")"),
                "[" => delimiters.push("]"),
                "{" => delimiters.push("}"),
                word if delimiters.last().copied() == Some(word) => {
                    delimiters.pop();
                }
                ")" | "]" | "}" => {
                    return Err(self.error("mismatched source declaration delimiter"));
                }
                _ => {}
            }
            if delimiters.is_empty()
                && scopes.last() == Some(&"endclass")
                && (word == ";" || word == "}" || closing)
            {
                class_boundary = true;
            }
            self.at += 1;
            if closing && let Some((start, category, items)) = captured.pop() {
                if category == "class" {
                    self.finish_class(Vec::new())?;
                }
                if let Some((_, _, parent)) = captured.last_mut() {
                    parent.push(super::generate::Builder::node(
                        self,
                        start,
                        BodyItemKind::Unconverted { category, items },
                    )?);
                } else {
                    completed_children = items;
                }
            }
            if closed {
                if self.eat(":") {
                    self.name()?;
                }
                complete = true;
            }
            if complete {
                let (start, _, category) = pending
                    .take()
                    .ok_or_else(|| self.error("source declaration has no owner"))?;
                self.source_declaration(
                    start,
                    BodyItemKind::Unconverted {
                        category,
                        items: completed_children,
                    },
                )?;
            }
        }
        if pending.is_some() || !scopes.is_empty() || !delimiters.is_empty() {
            return Err(self.error("unterminated source declaration"));
        }
        Ok(units)
    }

    fn unit_start(&self) -> bool {
        let word = if self.peek() == "extern" {
            self.nth(1)
        } else {
            self.peek()
        };
        matches!(word, "module" | "macromodule" | "package" | "program")
            || (word == "interface"
                && self.nth(1) != "class"
                && (self.at == 0 || self.tokens.at(self.indices[self.at - 1]).text != "virtual"))
    }

    fn unit_header(&mut self) -> Result<UnitFrame> {
        let start = self.at;
        let external = self.eat("extern");
        let (kind, end) = match self.peek() {
            "module" | "macromodule" => (UnitKind::Module, "endmodule"),
            "interface" => (UnitKind::Interface, "endinterface"),
            "package" => (UnitKind::Package, "endpackage"),
            "program" => (UnitKind::Program, "endprogram"),
            _ => return Err(self.error("expected a design unit")),
        };
        self.at += 1;
        let lifetime = if matches!(self.peek(), "automatic" | "static") {
            let word = self.peek().to_owned();
            self.at += 1;
            Some(word)
        } else {
            None
        };
        let name = self.name()?;
        let mut imports = Vec::new();
        let mut package_bindings = Vec::new();
        while self.peek() == "import" {
            let id = self.package_binding()?;
            imports.push(self.package_bindings[id.0].tokens);
            package_bindings.push(id);
        }
        let parameters = if self.eat("#") {
            self.expect("(")?;
            Some(self.parameters(")")?)
        } else {
            None
        };
        let (ports, port_style) = if self.eat("(") {
            self.ports()?
        } else {
            (Vec::new(), PortStyle::Ansi)
        };
        self.expect(";")?;
        let header = self.range(start);
        Ok(UnitFrame {
            start,
            body_start: self.at,
            end,
            unit: Unit {
                kind,
                name,
                lifetime,
                external,
                parameters,
                ports,
                port_style,
                imports,
                header,
                body: TokenRange::default(),
                body_parameters: Vec::new(),
                parameter_declarations: Vec::new(),
                assign_statements: Vec::new(),
                data_declarations: Vec::new(),
                net_declarations: Vec::new(),
                instantiations: Vec::new(),
                items: Vec::new(),
                procedures: Vec::new(),
                subroutines: Vec::new(),
                children: Vec::new(),
                dpi_declarations: Vec::new(),
                package_bindings,
                type_aliases: Vec::new(),
                time_declarations: Vec::new(),
                default_nettype: self.default_nettype.clone(),
                unconnected_drive: self.unconnected_drive,
                end_label: None,
                tokens: header,
            },
            scopes: Vec::new(),
            delimiters: Vec::new(),
            conditional: false,
            prototype: false,
            item_start: true,
            label_pending: false,
            header_pending: false,
            builder: super::generate::Builder::default(),
            typed_category: None,
            checkers: Vec::new(),
            classes: Vec::new(),
            assertion_declarations: Vec::new(),
            concurrent_assertions: Vec::new(),
        })
    }

    fn unit(&mut self) -> Result<Unit> {
        let mut frames = vec![self.unit_header()?];
        while let Some(mut frame) = frames.pop() {
            if frame.unit.external || self.peek() == frame.end {
                if !frame.checkers.is_empty() || !frame.builder.finished() {
                    return Err(self.error("unfinished generate body item"));
                }
                if !self.syntax_only {
                    self.substitute_assertion_instances(
                        &frame.assertion_declarations,
                        &frame.concurrent_assertions,
                        &frame.builder.roots,
                    )?;
                }
                frame.unit.items = std::mem::take(&mut frame.builder.roots);
                self.adopt_non_ansi_ports(&mut frame.unit)?;
                self.declare_implicit_nets(&mut frame.unit)?;
                self.reject_variable_loop_indices(&frame.unit)?;
                self.reject_duplicate_block_names(&frame.unit)?;
                self.reject_circular_typedefs(&frame.unit)?;
                frame.unit.body = self.range(frame.body_start);
                if !frame.unit.external {
                    self.expect(frame.end)?;
                    frame.unit.end_label = self.end_label(Some(&frame.unit.name))?;
                }
                frame.unit.tokens = self.range(frame.start);
                if let Some(parent) = frames.last_mut() {
                    let id = UnitId(self.nested_units.len());
                    self.nested_units.push(frame.unit);
                    let start = frame.start;
                    parent.unit.children.push(id);
                    parent.record(self, start, BodyItemKind::Unit(id))?;
                    continue;
                }
                if !self.syntax_only {
                    self.apply_default_disables(&frame.unit.items)?;
                }
                return Ok(frame.unit);
            }
            if self.peek().is_empty() {
                return Err(self.error(format!("expected `{}`", frame.end)));
            }
            // IEEE 1800-2023 22.3 permits resetall only outside design elements.
            if self.peek() == "`" && self.nth(1) == "resetall" {
                return Err(self.error("resetall directive inside a design element"));
            }
            if self.directive()? {
                frames.push(frame);
                continue;
            }
            if frame.parses_items()
                && frame.delimiters.is_empty()
                && self.peek() == "config"
                && self.token().is_some_and(|t| self.reserved_identifier(t))
            {
                return Err(self.error("config declarations belong at compilation-unit scope"));
            }
            if frame.parses_items() && frame.delimiters.is_empty() && self.peek() == "checker" {
                if frame.checkers.len() >= 1_000_000 {
                    return Err(self.unsupported(
                        "native checker continuation stack exceeds one million scopes",
                    ));
                }
                let start = self.checker_header()?;
                frame.scopes.push("endchecker");
                frame.checkers.push(CheckerFrame {
                    start,
                    depth: frame.scopes.len(),
                    builder: super::generate::Builder::default(),
                    raw: None,
                });
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if self.peek() == "endchecker"
                && frame.scopes.last() == Some(&"endchecker")
                && !frame.checkers.is_empty()
            {
                let checker = frame.checkers.pop().unwrap();
                if !checker.builder.finished() || checker.raw.is_some() {
                    return Err(self.error("unfinished checker body item"));
                }
                frame.scopes.pop();
                self.at += 1;
                if self.eat(":") {
                    self.name()?;
                }
                frame.record(
                    self,
                    checker.start,
                    BodyItemKind::Unconverted {
                        category: "checker".into(),
                        items: checker.builder.roots,
                    },
                )?;
                frames.push(frame);
                continue;
            }
            if frame.item_start && frame.delimiters.is_empty() && frame.parses_items() {
                if self.peek() == "(*" {
                    frame.pending(self.at);
                    self.attributes()?;
                    frames.push(frame);
                    continue;
                }
                if frame.boundary(self)? {
                    frame.item_start = true;
                    frame.conditional = frame.builder.active();
                    frames.push(frame);
                    continue;
                }
            }
            if frame.item_start
                && frame.delimiters.is_empty()
                && frame.parses_items()
                && matches!(self.peek(), "$fatal" | "$error" | "$warning" | "$info")
            {
                if !frame.checker_ready() && frame.unit.kind == UnitKind::Package {
                    return Err(self.error(
                        "elaboration system task is not allowed in a package (IEEE 1800-2023 20.11)",
                    ));
                }
                let start = self.at;
                let task = self.elaboration_task()?;
                frame.record(self, start, BodyItemKind::ElaborationTask(task))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.item_start
                && frame.delimiters.is_empty()
                && frame.parses_items()
                && self.peek() == "modport"
            {
                let start = self.at;
                let id = self.modport_declaration()?;
                frame.record(self, start, BodyItemKind::Modport(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            // Other declarations, and those in checkers and clocking blocks,
            // keep their captured grammar boundary.
            if frame.item_start
                && frame.delimiters.is_empty()
                && frame.parses_items()
                && frame.checkers.is_empty()
                && frame
                    .scopes
                    .iter()
                    .all(|scope| matches!(*scope, "endgenerate" | "end" | "endcase"))
                && matches!(self.peek(), "property" | "sequence")
            {
                let start = self.at;
                if let Some(id) = self.assertion_declaration()? {
                    if frame.element_item() {
                        frame.assertion_declarations.push(id);
                    }
                    frame.record(self, start, BodyItemKind::Assertion(id))?;
                    frame.conditional = frame.builder.active();
                    frame.prototype = false;
                    frame.item_start = true;
                    frames.push(frame);
                    continue;
                }
            }
            if self.dpi_start() {
                let start = self.at;
                let id = self.dpi_declaration()?;
                frame.unit.dpi_declarations.push(id);
                frame.record(self, start, BodyItemKind::Dpi(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty() && matches!(self.peek(), "timeunit" | "timeprecision") {
                let start = self.at;
                let id = self.time_declaration()?;
                frame.unit.time_declarations.push(id);
                frame.record(self, start, BodyItemKind::Time(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty() && self.peek() == "typedef" {
                let start = self.at;
                let id = self.type_alias()?;
                frame.unit.type_aliases.push(id);
                frame.record(self, start, BodyItemKind::TypeAlias(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            // A clocking declaration is one item, read through its
            // `endclocking` (IEEE 1800-2023 14.3).
            if frame.delimiters.is_empty() && !frame.typed_scope() && self.clocking_start() {
                let start = self.at;
                let id = self.clocking_declaration()?;
                frame.record(self, start, BodyItemKind::Clocking(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            // A covergroup is one item, whose parser reads it through its
            // `endgroup` (IEEE 1800-2023 19.3).
            if frame.delimiters.is_empty() && self.peek() == "covergroup" {
                let start = self.at;
                let in_class = frame.scopes.last() == Some(&"endclass");
                let id = self.covergroup_declaration(in_class, true)?;
                frame.record(self, start, BodyItemKind::Covergroup(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty() && self.package_binding_start() {
                let start = self.at;
                let id = self.package_binding()?;
                frame.unit.package_bindings.push(id);
                frame.record(self, start, BodyItemKind::PackageBinding(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if self.unit_start() {
                if frames.len() >= 1_000_000 {
                    return Err(self.unsupported(
                        "native unit continuation stack exceeds one million entries",
                    ));
                }
                frame.conditional = frame.builder.active();
                frames.push(frame);
                frames.push(self.unit_header()?);
                continue;
            }
            if frame.item_start && frame.delimiters.is_empty() && self.peek() == "specify" {
                if frame.unit.kind != UnitKind::Module
                    || !frame.element_item()
                    || !frame.scopes.is_empty()
                {
                    return Err(self.error("specify block outside a module body"));
                }
                let start = self.at;
                self.expect("specify")?;
                let block = self.specify_block()?;
                frame.record(self, start, BodyItemKind::Specify(block))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            let specparam = self.peek() == "specparam" && !frame.scopes.contains(&"endspecify");
            if frame.delimiters.is_empty()
                && (specparam || matches!(self.peek(), "parameter" | "localparam"))
            {
                if specparam {
                    if !frame.builder.element_scope() {
                        return Err(self.error("specparam declaration in a generate block"));
                    }
                    if frame.unit.kind != UnitKind::Module || !frame.element_item() {
                        return Err(self.error("specparam declaration outside a module body"));
                    }
                }
                let direct = frame.scopes.is_empty() && !frame.conditional;
                let start = self.at;
                let id = self.parameter_declaration()?;
                frame.unit.parameter_declarations.push(id);
                if direct {
                    let mut parameters = self.parameter_declarations[id.0].parameters.clone();
                    if frame.unit.parameters.is_some() {
                        for parameter in &mut parameters {
                            parameter.local = true;
                        }
                    }
                    frame.unit.body_parameters.extend(parameters);
                }
                frame.record(self, start, BodyItemKind::Parameter(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty()
                && frame.item_start
                && (self.logic_gate_start() || self.primitive_instance_start())
            {
                let start = self.at;
                let gate = self.logic_gate()?;
                frame.record(self, start, BodyItemKind::LogicGate(Box::new(gate)))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty() && self.peek() == "defparam" {
                let start = self.at;
                let assignments = self.defparam()?;
                frame.record(self, start, BodyItemKind::Defparam(assignments))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty() && self.peek() == "assign" {
                let start = self.at;
                let id = self.assign_statement()?;
                frame.unit.assign_statements.push(id);
                frame.record(self, start, BodyItemKind::Assign(id))?;
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.delimiters.is_empty()
                && !frame
                    .scopes
                    .iter()
                    .any(|scope| matches!(*scope, "endproperty" | "endsequence"))
                && matches!(self.peek(), "function" | "task")
            {
                let parameters = self.parameter_declarations.len();
                let aliases = self.type_aliases.len();
                let packages = self.package_bindings.len();
                let times = self.time_declarations.len();
                let assigns = self.assign_statements.len();
                let start = self.at;
                let id = self.subroutine(frame.prototype)?;
                self.class_method(start, id)?;
                frame.unit.subroutines.push(id);
                frame.record(self, start, BodyItemKind::Subroutine(id))?;
                frame.unit.parameter_declarations.extend(
                    (parameters..self.parameter_declarations.len()).map(ParameterDeclarationId),
                );
                frame
                    .unit
                    .type_aliases
                    .extend((aliases..self.type_aliases.len()).map(TypeAliasId));
                frame
                    .unit
                    .package_bindings
                    .extend((packages..self.package_bindings.len()).map(PackageBindingId));
                frame
                    .unit
                    .time_declarations
                    .extend((times..self.time_declarations.len()).map(TimeDeclarationId));
                frame
                    .unit
                    .assign_statements
                    .extend((assigns..self.assign_statements.len()).map(AssignId));
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            // A deferred immediate assertion as a module item is the same
            // assertion in an `always_comb` (IEEE 1800-2023 16.4.3).
            let deferred_assertion = |at: usize| {
                matches!(self.nth(at), "assert" | "assume" | "cover")
                    && matches!(self.nth(at + 1), "#" | "final" | "property")
            };
            // A module item, also in a generate region or block.
            let static_deferred = frame.item_start
                && frame.delimiters.is_empty()
                && frame
                    .scopes
                    .iter()
                    .all(|scope| matches!(*scope, "endgenerate" | "end" | "endcase"))
                && (deferred_assertion(0) || self.nth(1) == ":" && deferred_assertion(2))
                || frame.checker_ready()
                    && frame.item_start
                    && frame.delimiters.is_empty()
                    && (self.concurrent_checker_item(0)
                        || self.nth(1) == ":" && self.concurrent_checker_item(2));
            if frame.item_start
                && frame.delimiters.is_empty()
                && !frame
                    .scopes
                    .iter()
                    .any(|scope| matches!(*scope, "endproperty" | "endsequence"))
                && (static_deferred
                    || matches!(
                        self.peek(),
                        "initial"
                            | "always"
                            | "always_comb"
                            | "always_latch"
                            | "always_ff"
                            | "final"
                    ))
            {
                let parameters = self.parameter_declarations.len();
                let aliases = self.type_aliases.len();
                let packages = self.package_bindings.len();
                let times = self.time_declarations.len();
                let assigns = self.assign_statements.len();
                let start = self.at;
                let id = if static_deferred {
                    let element = frame.element_item();
                    let id = self.module_assertion(element || frame.checker_ready())?;
                    if element && self.procedures[id.0].kind == ProcedureKind::Always {
                        frame.concurrent_assertions.push(id);
                    }
                    id
                } else {
                    self.procedure()?
                };
                frame.unit.procedures.push(id);
                frame.record(self, start, BodyItemKind::Procedure(id))?;
                frame.unit.parameter_declarations.extend(
                    (parameters..self.parameter_declarations.len()).map(ParameterDeclarationId),
                );
                frame
                    .unit
                    .type_aliases
                    .extend((aliases..self.type_aliases.len()).map(TypeAliasId));
                frame
                    .unit
                    .package_bindings
                    .extend((packages..self.package_bindings.len()).map(PackageBindingId));
                frame
                    .unit
                    .time_declarations
                    .extend((times..self.time_declarations.len()).map(TimeDeclarationId));
                frame
                    .unit
                    .assign_statements
                    .extend((assigns..self.assign_statements.len()).map(AssignId));
                frame.conditional = frame.builder.active();
                frame.prototype = false;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.item_start
                && frame.delimiters.is_empty()
                && frame.scopes.last() == Some(&"endclass")
                && self.class_constraint_start()
            {
                self.class_constraint()?;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.item_start
                && frame.delimiters.is_empty()
                && frame.scopes.last() != Some(&"endclass")
                && self.external_constraint_start()
            {
                let start = self.at;
                let units = frames
                    .iter()
                    .chain(std::iter::once(&frame))
                    .map(|frame| (frame.unit.kind, frame.unit.name.spelling.clone()))
                    .collect();
                let scope = self.lexical_scope(units);
                self.external_constraint(&scope)?;
                frame.record(
                    self,
                    start,
                    BodyItemKind::Unconverted {
                        category: "constraint".to_string(),
                        items: Vec::new(),
                    },
                )?;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.item_start
                && frame.delimiters.is_empty()
                && frame.scopes.last() == Some(&"endclass")
                && self.class_property_start()
            {
                self.class_property()?;
                frame.item_start = true;
                frames.push(frame);
                continue;
            }
            if frame.label_pending {
                frame.label_pending = false;
                if self.eat(":") {
                    self.name()?;
                    frame.item_start = true;
                    frames.push(frame);
                    continue;
                }
            }
            if frame.item_start && frame.delimiters.is_empty() {
                if self.peek() == "(*" {
                    self.attributes()?;
                    frames.push(frame);
                    continue;
                }
                if !frame.typed_scope() && self.instantiation_start() {
                    let start = self.at;
                    let id = self.instantiation()?;
                    frame.unit.instantiations.push(id);
                    frame.record(self, start, BodyItemKind::Instance(id))?;
                    frames.push(frame);
                    continue;
                }
                if !frame.typed_scope() && self.net_start() {
                    let start = self.at;
                    let id = self.net_declaration()?;
                    frame.unit.net_declarations.push(id);
                    frame.record(self, start, BodyItemKind::Net(id))?;
                    frames.push(frame);
                    continue;
                }
                if !frame.scopes.iter().any(|scope| {
                    matches!(
                        *scope,
                        "endclass"
                            | "endchecker"
                            | "endclocking"
                            | "endproperty"
                            | "endsequence"
                            | "endspecify"
                    )
                }) && self.body_data_start()
                {
                    let start = self.at;
                    let id = self.body_data_declaration()?;
                    frame.unit.data_declarations.push(id);
                    frame.record(self, start, BodyItemKind::Data(id))?;
                    frame.item_start = true;
                    frame.conditional = frame.builder.active();
                    frames.push(frame);
                    continue;
                }
            }
            if frame.item_start
                && frame.delimiters.is_empty()
                && !frame.typed_scope()
                && self.token().is_some_and(|token| {
                    matches!(
                        token.kind,
                        TokenKind::Identifier | TokenKind::EscapedIdentifier
                    ) && !self.reserved_identifier(token)
                })
            {
                return Err(self.error("unrecognized body declaration"));
            }
            if frame.checker_ready() && frame.checkers.last().unwrap().raw.is_none() {
                frame.checkers.last_mut().unwrap().raw = Some((self.at, self.peek().to_owned()));
            }
            let checker_was_ready = frame.checker_ready();
            if !frame.typed_scope() && frame.typed_category.is_none() {
                frame.typed_category = Some(if self.peek() == "const" && self.nth(1) == "ref" {
                    "const ref".to_owned()
                } else {
                    self.peek().to_owned()
                });
            }
            let was_typed = frame.typed_scope();
            let item_word = self.peek();
            let closing_class = item_word == "endclass" && frame.scopes.last() == Some(&"endclass");
            if frame.delimiters.is_empty() {
                // The `:` of a bind directive's instance list is no label
                // (IEEE 1800-2023 23.11).
                frame.item_start = matches!(
                    item_word,
                    "begin" | "end" | "generate" | "endgenerate" | "else" | ":" | ";"
                ) && !(item_word == ":"
                    && frame.typed_category.as_deref() == Some("bind"));
                frame.label_pending = matches!(item_word, "begin" | "end");
                if matches!(item_word, "if" | "for" | "case" | "casex" | "casez") {
                    frame.header_pending = true;
                }
            } else if item_word == ")" && frame.delimiters.len() == 1 && frame.header_pending {
                frame.item_start = true;
                frame.header_pending = false;
            }
            let scopes = &mut frame.scopes;
            let delimiters = &mut frame.delimiters;
            let word = self.peek();
            let forward_class = self.at > 0
                && (self.tokens.at(self.indices[self.at - 1]).text == "typedef"
                    || (self.tokens.at(self.indices[self.at - 1]).text == "interface"
                        && self.at > 1
                        && self.tokens.at(self.indices[self.at - 2]).text == "typedef"));
            match word {
                "(" => delimiters.push(")"),
                "[" => delimiters.push("]"),
                "{" => delimiters.push("}"),
                ")" | "]" | "}" if delimiters.last().copied() == Some(word) => {
                    delimiters.pop();
                }
                "extern" | "pure" | "import" if delimiters.is_empty() => frame.prototype = true,
                "function" | "task"
                    if delimiters.is_empty()
                        && !frame.prototype
                        && !scopes
                            .iter()
                            .any(|scope| matches!(*scope, "endproperty" | "endsequence")) =>
                {
                    scopes.push(if word == "function" {
                        "endfunction"
                    } else {
                        "endtask"
                    })
                }
                "class" if delimiters.is_empty() && self.nth(1) != ";" && !forward_class => {
                    frame.classes.push(ClassFrame {
                        start: self.at,
                        items: Vec::new(),
                    });
                    scopes.push("endclass");
                    let items = self.class_header()?;
                    frame.classes.last_mut().unwrap().items.extend(items);
                    frame.item_start = true;
                    frames.push(frame);
                    continue;
                }
                "generate" => scopes.push("endgenerate"),
                "begin" => scopes.push("end"),
                "case" | "casex" | "casez" => scopes.push("endcase"),
                "fork" => scopes.push("join"),
                "clocking" if self.nth(2) != ";" => scopes.push("endclocking"),
                "checker" => scopes.push("endchecker"),
                "property"
                    if delimiters.is_empty()
                        && self.at > 0
                        && !matches!(
                            self.tokens.at(self.indices[self.at - 1]).text,
                            "assert" | "assume" | "cover" | "restrict"
                        ) =>
                {
                    scopes.push("endproperty")
                }
                "sequence" => scopes.push("endsequence"),
                "specify" => scopes.push("endspecify"),
                "if" | "for" | "else" if scopes.is_empty() && delimiters.is_empty() => {
                    frame.conditional = true
                }
                ";" if delimiters.is_empty() => {
                    frame.conditional = frame.builder.active();
                    frame.prototype = false;
                    frame.item_start = true;
                }
                word if scopes.last().copied() == Some(word)
                    || (matches!(word, "join_any" | "join_none")
                        && scopes.last() == Some(&"join")) =>
                {
                    scopes.pop();
                    frame.conditional = frame.builder.active();
                    frame.item_start = true;
                    frame.label_pending = matches!(
                        word,
                        "end"
                            | "endclass"
                            | "endchecker"
                            | "endclocking"
                            | "endproperty"
                            | "endsequence"
                    );
                }
                _ => {}
            }
            if word == "}"
                && frame.delimiters.is_empty()
                && frame.scopes.last() == Some(&"endclass")
            {
                frame.item_start = true;
            }
            let semicolon = word == ";";
            self.at += 1;
            if closing_class {
                let units = frames
                    .iter()
                    .chain(std::iter::once(&frame))
                    .map(|frame| (frame.unit.kind, frame.unit.name.spelling.clone()))
                    .collect();
                self.finish_class(units)?;
                let class = frame
                    .classes
                    .pop()
                    .ok_or_else(|| self.error("class scope has no captured owner"))?;
                if self.eat(":") {
                    self.name()?;
                }
                frame.record(
                    self,
                    class.start,
                    BodyItemKind::Unconverted {
                        category: "class".into(),
                        items: class.items,
                    },
                )?;
                if !frame.typed_scope() {
                    frame.typed_category = None;
                }
                frames.push(frame);
                continue;
            }
            if frame.checker_ready()
                && frame.delimiters.is_empty()
                && (semicolon || !checker_was_ready)
            {
                if !checker_was_ready && self.eat(":") {
                    self.name()?;
                    frame.label_pending = false;
                }
                if let Some((start, category)) = frame.checkers.last_mut().unwrap().raw.take() {
                    frame.record(
                        self,
                        start,
                        BodyItemKind::Unconverted {
                            category,
                            items: Vec::new(),
                        },
                    )?;
                }
                frames.push(frame);
                continue;
            }
            if (was_typed && !frame.typed_scope())
                || (semicolon && frame.delimiters.is_empty() && !frame.typed_scope())
            {
                if was_typed && self.eat(":") {
                    self.name()?;
                    frame.label_pending = false;
                }
                if let Some(category) = frame.typed_category.take() {
                    let start = frame.builder.pending.unwrap_or(self.at - 1);
                    if category == "nettype" {
                        self.record_nettype(start);
                    }
                    if category == "let" {
                        self.record_let(start)?;
                    }
                    frame.builder.complete(
                        self,
                        start,
                        BodyItemKind::Unconverted {
                            category,
                            items: Vec::new(),
                        },
                    )?;
                    frame.item_start = true;
                    frame.conditional = frame.builder.active();
                }
            }
            frames.push(frame);
        }
        unreachable!("unit parser begins with a header")
    }

    fn elaboration_task(&mut self) -> Result<ElaborationTask> {
        let start = self.at;
        let kind = match self.peek() {
            "$fatal" => ElaborationTaskKind::Fatal,
            "$error" => ElaborationTaskKind::Error,
            "$warning" => ElaborationTaskKind::Warning,
            "$info" => ElaborationTaskKind::Info,
            _ => return Err(self.error("expected an elaboration system task")),
        };
        self.at += 1;
        let mut has_parens = false;
        let mut arguments = Vec::new();
        if self.eat("(") {
            has_parens = true;
            if !self.eat(")") {
                loop {
                    if self.peek() == "." {
                        return Err(self.error(
                            "named arguments are not allowed in an elaboration system task (IEEE 1800-2023 20.11)",
                        ));
                    }
                    if matches!(self.peek(), "," | ")") {
                        arguments.push(None);
                    } else {
                        arguments.push(Some(self.expression(0)?));
                    }
                    if self.eat(",") {
                        continue;
                    }
                    self.expect(")")?;
                    break;
                }
            }
        }
        self.expect(";")?;
        Ok(ElaborationTask {
            kind,
            has_parens,
            arguments,
            site_tokens: self.range(start),
        })
    }

    fn specify_block(&mut self) -> Result<SpecifyBlock> {
        let mut block = SpecifyBlock::default();
        while !self.eat("endspecify") {
            if self.directive()? {
                continue;
            }
            let start = self.at;
            let item = match self.peek() {
                "specparam" => self
                    .parameter_declaration_in_scope(Some(&mut block.pulse_controls))
                    .map(|id| block.declarations.push(id)),
                "(" | "if" | "ifnone" => self.module_path().map(|path| block.paths.push(path)),
                "pulsestyle_onevent"
                | "pulsestyle_ondetect"
                | "showcancelled"
                | "noshowcancelled" => self
                    .pulse_control()
                    .map(|control| block.pulse_controls.push(control)),
                "$setup" | "$hold" | "$setuphold" | "$recovery" | "$removal" | "$recrem"
                | "$skew" | "$period" | "$width" => self.timing_check(&mut block.setup_checks),
                token if token.starts_with('$') => {
                    Err(self.unsupported("specify block with a system timing check"))
                }
                _ => return Err(self.error("expected a specify item or endspecify")),
            };
            if let Err(error) = item {
                if error.kind != ParseErrorKind::UnsupportedSyntax {
                    return Err(error);
                }
                block.unsupported.get_or_insert(error.diagnostic.message);
                self.at = start;
                self.skip_specify_item()?;
            }
        }
        Ok(block)
    }

    fn pulse_control(&mut self) -> Result<PulseControl> {
        let start = self.at;
        let show = match self.peek() {
            "showcancelled" => Some(true),
            "noshowcancelled" => Some(false),
            _ => None,
        };
        let on_detect = self.peek() == "pulsestyle_ondetect";
        self.at += 1;
        let mut outputs = vec![self.module_path_terminal()?];
        while self.eat(",") {
            outputs.push(self.module_path_terminal()?);
        }
        self.expect(";")?;
        let tokens = self.range(start);
        Ok(match show {
            Some(show) => PulseControl::Cancellation {
                show,
                outputs,
                tokens,
            },
            None => PulseControl::Style {
                on_detect,
                outputs,
                tokens,
            },
        })
    }

    /// Retain an unsupported timing item for an elaboration-time diagnostic.
    /// An unused library module must still have parseable declaration syntax.
    fn skip_specify_item(&mut self) -> Result<()> {
        let mut closing = Vec::new();
        loop {
            match self.peek() {
                ";" if closing.is_empty() => {
                    self.at += 1;
                    return Ok(());
                }
                "(" => closing.push(")"),
                "[" => closing.push("]"),
                "{" => closing.push("}"),
                token if closing.last().copied() == Some(token) => {
                    closing.pop();
                }
                ")" | "]" | "}" | "" | "endspecify" | "endmodule" => {
                    return Err(self.error("unterminated specify item"));
                }
                _ => {}
            }
            self.at += 1;
        }
    }

    fn module_path_terminal(&mut self) -> Result<ModulePathTerminal> {
        let name = self.name()?;
        let select = if self.peek() == "[" {
            let dimension = self.dimension()?;
            if !matches!(
                dimension.kind,
                DimensionKind::Index(_)
                    | DimensionKind::Range { .. }
                    | DimensionKind::Indexed { .. }
            ) {
                return Err(self.error("expected a bit- or part-select on a path terminal"));
            }
            Some(dimension)
        } else {
            None
        };
        if self.peek() == "." {
            return Err(self.unsupported("module path with an interface terminal"));
        }
        Ok(ModulePathTerminal { name, select })
    }

    fn module_path(&mut self) -> Result<ModulePath> {
        let condition = if self.eat("if") {
            self.expect("(")?;
            let condition = self.expression(0)?;
            self.expect(")")?;
            ModulePathCondition::If(condition)
        } else if self.eat("ifnone") {
            ModulePathCondition::IfNone
        } else {
            ModulePathCondition::Unconditional
        };
        self.expect("(")?;
        let edge = if self.eat("posedge") {
            TimingEdge::Pos
        } else if self.eat("negedge") {
            TimingEdge::Neg
        } else if self.eat("edge") {
            TimingEdge::Both
        } else {
            TimingEdge::Any
        };
        let mut sources = vec![self.module_path_terminal()?];
        while self.eat(",") {
            sources.push(self.module_path_terminal()?);
        }
        // Polarity describes the data path, without changing event
        // propagation or the delay table (30.4.7).
        if matches!(self.peek(), "+" | "-") {
            self.at += 1;
        }
        let parallel = self.eat("=>");
        if !parallel {
            self.expect("*>")?;
        }
        let has_data_source = self.eat("(");
        if condition == ModulePathCondition::IfNone && (edge != TimingEdge::Any || has_data_source)
        {
            return Err(self.error("ifnone requires a simple module path"));
        }
        let mut destinations = vec![self.module_path_terminal()?];
        while self.eat(",") {
            destinations.push(self.module_path_terminal()?);
        }
        if parallel && (sources.len() != 1 || destinations.len() != 1) {
            return Err(self.error("parallel module paths require one source and one destination"));
        }
        let data_source = if has_data_source {
            // The optional polarity can be adjacent to the colon (30.4.3).
            if !self.eat("+:") && !self.eat("-:") {
                if matches!(self.peek(), "+" | "-") {
                    self.at += 1;
                }
                self.expect(":")?;
            }
            if self.peek() == ")" {
                return Err(self.error("expected a module path data source expression"));
            }
            let expression = self.expression(0)?;
            self.expect(")")?;
            Some(expression)
        } else {
            None
        };
        self.expect(")")?;
        self.expect("=")?;
        // Parentheses around one expression are ordinary expression syntax.
        // Strip the outer pair only for a list, so (A+B)*C still parses.
        let mut grouped_list = false;
        if self.peek() == "(" {
            let mut depth = 0;
            for &index in &self.indices[self.at..] {
                match self.tokens.at(index).text {
                    "(" | "{" | "[" => depth += 1,
                    ")" | "}" | "]" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    "," if depth == 1 => {
                        grouped_list = true;
                        break;
                    }
                    ";" => break,
                    _ => {}
                }
            }
        }
        if grouped_list {
            self.expect("(")?;
        }
        let mut delays = vec![self.constant_parameter_expression()?];
        while self.eat(",") {
            delays.push(self.constant_parameter_expression()?);
        }
        if grouped_list {
            self.expect(")")?;
        }
        if !matches!(delays.len(), 1 | 2 | 3 | 6 | 12) {
            return Err(self.error("module path requires 1, 2, 3, 6 or 12 delay expressions"));
        }
        self.expect(";")?;
        Ok(ModulePath {
            condition,
            edge,
            parallel,
            sources,
            destinations,
            data_source,
            delays,
        })
    }

    pub(super) fn parameter_declaration(&mut self) -> Result<ParameterDeclarationId> {
        self.parameter_declaration_in_scope(None)
    }

    fn parameter_declaration_in_scope(
        &mut self,
        controls: Option<&mut Vec<PulseControl>>,
    ) -> Result<ParameterDeclarationId> {
        let start = self.at;
        let specparam = self.eat("specparam");
        let parameters = if specparam {
            self.specparam_assignments(controls)?
        } else {
            self.parameters(";")?
        };
        // Only a parameter port list may omit a default value (IEEE
        // 1800-2023 6.20.1, Syntax 6-6).
        if let Some(parameter) = parameters.iter().find(|parameter| {
            matches!(
                parameter.kind,
                ParameterKind::Value { default: None, .. } | ParameterKind::Type { default: None }
            )
        }) {
            return Err(self.error_at(
                parameter.tokens,
                format!(
                    "parameter `{}` declared without a value outside a parameter port list",
                    parameter.name.value()
                ),
            ));
        }
        let id = ParameterDeclarationId(self.parameter_declarations.len());
        self.parameter_declarations.push(ParameterDeclaration {
            specparam,
            parameters,
            tokens: self.range(start),
        });
        Ok(id)
    }

    /// specparam [packed_dimension] name = constant_mintypmax_expression, ...
    fn specparam_assignments(
        &mut self,
        mut controls: Option<&mut Vec<PulseControl>>,
    ) -> Result<Vec<Parameter>> {
        let start = self.at;
        let data_type = self.implicit_type()?;
        if self.peek() == "[" {
            let range = self.dimension()?;
            if !matches!(range.kind, DimensionKind::Range { .. }) {
                return Err(self.error_at(range.tokens, "expected a packed range for specparam"));
            }
            self.types[data_type.0].tokens = self.range(start);
            self.types[data_type.0].packed_dimensions.push(range);
        }
        let mut parameters = Vec::new();
        loop {
            let start = self.at;
            let name = self.name()?;
            let pulse = name.value().starts_with("PATHPULSE$");
            if pulse
                && (controls.is_none() || !self.types[data_type.0].packed_dimensions.is_empty())
            {
                return Err(self.unsupported("PATHPULSE$ specify parameter"));
            }
            self.expect("=")?;
            let mut error_limit = None;
            let value = if pulse {
                self.expect("(")?;
                let value = self.constant_parameter_expression()?;
                if self.eat(",") {
                    error_limit = Some(self.constant_parameter_expression()?);
                }
                self.expect(")")?;
                value
            } else {
                self.constant_parameter_expression()?
            };
            let id = ParameterId(self.next_parameter_id);
            self.next_parameter_id += 1;
            if let (Some(controls), Some(value)) = (controls.as_deref_mut(), error_limit) {
                controls.push(PulseControl::ErrorLimit {
                    parameter: id,
                    value,
                });
            }
            parameters.push(Parameter {
                id,
                name,
                local: true,
                kind: ParameterKind::Value {
                    data_type,
                    dimensions: Vec::new(),
                    default: Some(value),
                },
                tokens: self.range(start),
            });
            if self.eat(";") {
                break;
            }
            self.expect(",")?;
        }
        Ok(parameters)
    }

    pub(super) fn parameters(&mut self, end: &str) -> Result<Vec<Parameter>> {
        let mut parameters = Vec::new();
        let mut local = false;
        let mut type_parameter = false;
        let mut inherited = self.implicit_type()?;
        if self.eat(end) {
            return Ok(parameters);
        }
        loop {
            let start = self.at;
            self.attributes()?;
            let explicit = if self.eat("parameter") {
                local = false;
                true
            } else if self.eat("localparam") {
                local = true;
                true
            } else {
                false
            };
            if self.peek() == "type" && self.nth(1) != "(" {
                self.at += 1;
                type_parameter = true;
            } else if explicit || self.starts_type() {
                type_parameter = false;
                inherited = if self.starts_type() {
                    self.data_type()?
                } else {
                    self.implicit_type()?
                };
            }
            let name = self.name()?;
            let kind = if type_parameter {
                let default = if self.eat("=") {
                    Some(self.data_type()?)
                } else {
                    None
                };
                ParameterKind::Type { default }
            } else {
                let dimensions = self.dimensions()?;
                self.validate_unpacked_dimensions(&dimensions)?;
                let default = if self.eat("=") {
                    Some(self.constant_parameter_expression()?)
                } else {
                    None
                };
                ParameterKind::Value {
                    data_type: inherited,
                    dimensions,
                    default,
                }
            };
            let id = ParameterId(self.next_parameter_id);
            self.next_parameter_id += 1;
            parameters.push(Parameter {
                id,
                name,
                local,
                kind,
                tokens: self.range(start),
            });
            if self.eat(end) {
                break;
            }
            self.expect(",")?;
        }
        Ok(parameters)
    }

    fn ports(&mut self) -> Result<(Vec<Port>, PortStyle)> {
        let mut ports = Vec::new();
        let mut ansi = false;
        let mut inherited: Option<Port> = None;
        if self.eat(")") {
            return Ok((ports, PortStyle::Ansi));
        }
        loop {
            let start = self.at;
            self.attributes()?;
            let constant = self.eat("const");
            let direction = match self.peek() {
                "input" => Some(Direction::Input),
                "output" => Some(Direction::Output),
                "inout" => Some(Direction::Inout),
                "ref" => Some(Direction::Ref),
                _ => None,
            };
            if direction.is_some() {
                self.at += 1;
            }
            if constant && direction != Some(Direction::Ref) {
                return Err(self.error("expected `ref` after `const`"));
            }
            let net_type = if matches!(
                self.peek(),
                "wire"
                    | "tri"
                    | "tri0"
                    | "tri1"
                    | "supply0"
                    | "supply1"
                    | "wand"
                    | "triand"
                    | "wor"
                    | "trior"
                    | "trireg"
                    | "uwire"
                    | "interconnect"
            ) {
                let word = self.peek().to_owned();
                self.at += 1;
                Some(word)
            } else {
                None
            };
            if direction == Some(Direction::Ref) && net_type.is_some() {
                return Err(
                    self.error("a `ref` port cannot have a net type (IEEE 1800-2023 23.2.2.3)")
                );
            }
            let variable = self.eat("var");
            let typed = self.starts_type();
            let fresh = direction.is_some() || net_type.is_some() || variable || typed;
            let data_type = if typed {
                Some(self.data_type()?)
            } else if fresh {
                Some(self.implicit_type()?)
            } else {
                inherited.as_ref().and_then(|port| port.data_type)
            };
            ansi |= fresh;
            let kind = if self.eat(".*") {
                PortKind::Wildcard
            } else if self.eat(".") {
                let name = self.name()?;
                self.expect("(")?;
                let expression = if self.peek() == ")" {
                    None
                } else {
                    Some(self.expression(0)?)
                };
                self.expect(")")?;
                PortKind::Explicit { name, expression }
            } else if matches!(self.peek(), "," | ")") {
                PortKind::NonAnsi(None)
            } else if !fresh && (matches!(self.peek(), "{" | "(") || !ansi && self.nth(1) == "[") {
                // A port expression of a non-ANSI header: a concatenation,
                // or a bit- or part-select (23.2.2.1).
                PortKind::NonAnsi(Some(self.expression(0)?))
            } else {
                PortKind::Named(self.name()?)
            };
            let dimensions = self.dimensions()?;
            let default = if self.eat("=") {
                Some(self.expression(0)?)
            } else {
                None
            };
            let inherited_direction = if fresh {
                direction
            } else {
                inherited.as_ref().and_then(|port| port.direction)
            };
            let inherited_net = if fresh {
                net_type
            } else {
                inherited.as_ref().and_then(|port| port.net_type.clone())
            };
            let inherited_variable =
                variable || (!fresh && inherited.as_ref().is_some_and(|port| port.variable));
            let constant =
                constant || (!fresh && inherited.as_ref().is_some_and(|port| port.constant));
            let port = Port {
                kind,
                constant,
                direction: inherited_direction,
                net_type: inherited_net,
                variable: inherited_variable,
                data_type,
                dimensions,
                default,
                declared_type: None,
                tokens: self.range(start),
            };
            inherited = Some(port.clone());
            ports.push(port);
            if self.eat(")") {
                break;
            }
            self.expect(",")?;
        }
        let style = if ports
            .iter()
            .any(|port| matches!(port.kind, PortKind::Wildcard))
        {
            PortStyle::Wildcard
        } else if ansi {
            PortStyle::Ansi
        } else {
            PortStyle::NonAnsi
        };
        Ok((ports, style))
    }

    // Preprocessing intentionally retains active compiler directives. Fixed
    // arity directives may be followed by source on the same physical line.
    pub(super) fn directive(&mut self) -> Result<bool> {
        if self.peek() != "`" {
            return Ok(false);
        }
        let start = self.at;
        self.at += 1;
        let name = self.peek().to_owned();
        self.at += 1;
        if self.keyword_directive(&name)? {
            self.directives.push(self.range(start));
            return Ok(true);
        }
        if name == "timescale" {
            let unit = self.time_value()?;
            self.expect("/")?;
            let precision = self.time_value()?;
            self.time_directives.push(TimeDirective {
                kind: TimeDirectiveKind::Scale { unit, precision },
                tokens: self.range(start),
            });
            self.directives.push(self.range(start));
            return Ok(true);
        }
        if name == "resetall" {
            self.default_nettype = Some("wire".to_string());
            self.unconnected_drive = UnconnectedDrive::None;
            self.time_directives.push(TimeDirective {
                kind: TimeDirectiveKind::Reset,
                tokens: self.range(start),
            });
        }
        match name.as_str() {
            "default_nettype"
                if !matches!(
                    self.peek(),
                    "wire"
                        | "tri"
                        | "tri0"
                        | "tri1"
                        | "wand"
                        | "triand"
                        | "wor"
                        | "trior"
                        | "trireg"
                        | "uwire"
                        | "none"
                ) =>
            {
                return Err(self.error("invalid default_nettype value"));
            }
            "default_nettype" => {
                self.default_nettype = (self.peek() != "none").then(|| self.peek().to_string());
            }
            "unconnected_drive" => {
                self.unconnected_drive = match self.peek() {
                    "pull0" => UnconnectedDrive::Pull0,
                    "pull1" => UnconnectedDrive::Pull1,
                    _ => return Err(self.error("unconnected_drive requires pull0 or pull1")),
                };
            }
            "nounconnected_drive" => {
                self.unconnected_drive = UnconnectedDrive::None;
            }
            _ => {}
        }
        let arity = match name.as_str() {
            "default_nettype"
            | "unconnected_drive"
            | "begin_keywords"
            | "default_decay_time"
            | "default_trireg_strength" => Some(1),
            "line" => Some(3),
            "resetall"
            | "celldefine"
            | "endcelldefine"
            | "nounconnected_drive"
            | "end_keywords"
            | "delay_mode_distributed"
            | "delay_mode_path"
            | "delay_mode_unit"
            | "delay_mode_zero"
            | "accelerate"
            | "noaccelerate"
            | "expand_vectornets"
            | "noexpand_vectornets"
            | "autoexpand_vectornets"
            | "remove_gatenames"
            | "noremove_gatenames"
            | "remove_netnames"
            | "noremove_netnames"
            | "protect"
            | "endprotect"
            | "protected"
            | "endprotected" => Some(0),
            _ => None,
        };
        if let Some(arity) = arity {
            for _ in 0..arity {
                if self.peek().is_empty() {
                    return Err(self.error("incomplete compiler directive"));
                }
                self.at += 1;
            }
        } else {
            let previous = self
                .indices
                .get(self.at - 1)
                .copied()
                .unwrap_or(self.tokens.len());
            while self.at < self.indices.len()
                && !self
                    .tokens
                    .range(previous + 1..self.indices[self.at])
                    .any(|token| token.kind == TokenKind::Newline)
            {
                self.at += 1;
            }
        }
        self.directives.push(self.range(start));
        Ok(true)
    }
}
