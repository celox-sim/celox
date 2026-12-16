//! Class grammar: the header, properties and method qualifiers are recorded
//! as a [`ClassDeclaration`]; the body also remains an unconverted item.
use super::*;

impl Parser<'_> {
    pub(super) fn class_property_start(&self) -> bool {
        let mut cursor = self.at;
        while self.indices.get(cursor).is_some_and(|index| {
            matches!(
                self.tokens.at(*index).text,
                "static" | "protected" | "local" | "rand" | "randc"
            )
        }) {
            cursor += 1;
        }
        let Some(index) = self.indices.get(cursor) else {
            return false;
        };
        let token = self.tokens.at(*index);
        let next = self
            .indices
            .get(cursor + 1)
            .map(|index| self.tokens.at(*index).text)
            .unwrap_or("");
        if token.text == "virtual" {
            // Method qualifiers may follow `virtual` (Syntax 8-1). Look
            // through them without consuming a virtual interface's type.
            let mut method = cursor + 1;
            while self.indices.get(method).is_some_and(|index| {
                matches!(
                    self.tokens.at(*index).text,
                    "protected" | "local" | "static"
                )
            }) {
                method += 1;
            }
            if next == "class"
                || self
                    .indices
                    .get(method)
                    .is_some_and(|index| matches!(self.tokens.at(*index).text, "function" | "task"))
            {
                return false;
            }
        }
        super::expressions::builtin(token.text)
            || matches!(
                token.text,
                "const"
                    | "var"
                    | "automatic"
                    | "struct"
                    | "union"
                    | "enum"
                    | "virtual"
                    | "interface"
                    | "signed"
                    | "unsigned"
            )
            || token.text == "type" && next == "("
            || matches!(
                token.kind,
                TokenKind::Identifier | TokenKind::EscapedIdentifier
            ) && !self.reserved_identifier(token)
    }

    pub(super) fn class_property(&mut self) -> Result<()> {
        let mut qualifiers = ClassQualifiers::default();
        while self.class_property_qualifier(&mut qualifiers) {}
        let qualified_const =
            self.peek() == "const" && matches!(self.nth(1), "protected" | "local" | "static");
        let mut special_const = false;
        if qualified_const {
            self.at += 1;
            while matches!(self.peek(), "static" | "protected" | "local") {
                special_const |= matches!(self.peek(), "protected" | "local");
                self.class_property_qualifier(&mut qualifiers);
            }
        }
        let declaration = self.local_declaration()?;
        if special_const
            && let LocalDeclaration::Variables(value) | LocalDeclaration::Constructed(value) =
                &declaration
        {
            if value.variables.len() != 1 || !value.variables[0].dimensions.is_empty() {
                return Err(
                    self.error("qualified const class property requires one scalar declarator")
                );
            }
            if let Some(value) = value.variables[0].value {
                self.validate_constant_operators(value)?;
            }
        }
        if let (
            Some(class),
            LocalDeclaration::Variables(mut declaration)
            | LocalDeclaration::Constructed(mut declaration),
        ) = (self.class_stack.last_mut(), declaration)
        {
            declaration.constant |= qualified_const;
            class.properties.push(ClassProperty {
                qualifiers,
                declaration,
            });
        }
        Ok(())
    }

    /// Consume one property qualifier; `virtual` belongs to the interface type.
    fn class_property_qualifier(&mut self, qualifiers: &mut ClassQualifiers) -> bool {
        let flag = match self.peek() {
            "static" => &mut qualifiers.is_static,
            "local" => &mut qualifiers.local,
            "protected" => &mut qualifiers.protected,
            "rand" => &mut qualifiers.rand,
            "randc" => &mut qualifiers.randc,
            _ => return false,
        };
        *flag = true;
        self.at += 1;
        true
    }

    /// The qualifiers written before the method keyword at `keyword`.
    fn method_qualifiers(&self, keyword: usize) -> ClassQualifiers {
        let mut qualifiers = ClassQualifiers::default();
        let mut at = keyword;
        while at > 0 {
            at -= 1;
            let flag = match self.tokens.at(self.indices[at]).text {
                "static" => &mut qualifiers.is_static,
                "virtual" => &mut qualifiers.is_virtual,
                "pure" => &mut qualifiers.is_pure,
                "extern" => &mut qualifiers.is_extern,
                "local" => &mut qualifiers.local,
                "protected" => &mut qualifiers.protected,
                _ => break,
            };
            *flag = true;
        }
        qualifiers
    }

    /// Record subroutine `id`, which starts at token `keyword`, as a method
    /// of the innermost open class. Only an abstract or interface class
    /// declares pure virtual methods (IEEE 1800-2023 8.21, 8.26).
    pub(super) fn class_method(&mut self, keyword: usize, id: SubroutineId) -> Result<()> {
        let qualifiers = self.method_qualifiers(keyword);
        let Some(class) = self.class_stack.last() else {
            return Ok(());
        };
        if qualifiers.is_pure && !class.virtual_class && !class.interface {
            return Err(self.error_at(
                self.subroutines[id.0].tokens,
                format!(
                    "pure virtual method in class `{}`, which is not declared `virtual`",
                    class.name.value()
                ),
            ));
        }
        // The lifetime of a class method is automatic; declaring it static
        // is illegal (IEEE 1800-2023 8.6).
        if self.subroutines[id.0].lifetime.as_deref() == Some("static") {
            return Err(self.error_at(
                self.subroutines[id.0].tokens,
                format!(
                    "method `{}` of class `{}` declared with a static lifetime",
                    self.subroutines[id.0].name.value(),
                    class.name.value()
                ),
            ));
        }
        if let Some(class) = self.class_stack.last_mut() {
            class.methods.push(ClassMethod {
                qualifiers,
                subroutine: id,
            });
        }
        Ok(())
    }

    /// Record a parameter or type declaration or a covergroup that is an
    /// item of the innermost open class.
    pub(super) fn class_item(&mut self, kind: &BodyItemKind) {
        let Some(class) = self.class_stack.last_mut() else {
            return;
        };
        match kind {
            BodyItemKind::Parameter(id) => class.parameters.push(*id),
            BodyItemKind::TypeAlias(id) => class.type_aliases.push(*id),
            BodyItemKind::Covergroup(id) => class.covergroups.push(*id),
            _ => {}
        }
    }

    /// Complete the innermost open class at its `endclass`; `package` is
    /// the package unit that declares it, if any.
    pub(super) fn finish_class(&mut self, package: Option<String>) -> Result<()> {
        if let Some(mut class) = self.class_stack.pop() {
            self.reject_duplicate_class_names(&class)?;
            class.tokens = TokenRange {
                start: class.tokens.start,
                end: self.indices[self.at - 1] + 1,
            };
            let mut scope = package.into_iter().collect::<Vec<_>>();
            scope.extend(
                self.class_stack
                    .iter()
                    .map(|outer| outer.name.spelling.clone()),
            );
            self.classes.push(class);
            self.class_scopes.push(scope);
        }
        Ok(())
    }

    /// Reject two declarations of one name in the scope of `class`: its
    /// parameters, typedefs, properties, the members of the enumerations
    /// they declare, and its methods (IEEE 1800-2023 8.3, 6.19, 23.9).
    fn reject_duplicate_class_names(&self, class: &ClassDeclaration) -> Result<()> {
        let mut names = Vec::<(&Name, TokenRange)>::new();
        fn enumeration<'a>(
            types: &'a [DataType],
            names: &mut Vec<(&'a Name, TokenRange)>,
            id: TypeId,
        ) {
            let data = &types[id.0];
            if let DataTypeKind::Enum { items, .. } = &data.kind {
                names.extend(items.iter().map(|item| (&item.name, data.tokens)));
            }
        }
        for id in class.parameter_ports.iter().chain(&class.parameters) {
            let declaration = &self.parameter_declarations[id.0];
            names.extend(
                declaration
                    .parameters
                    .iter()
                    .map(|parameter| (&parameter.name, parameter.tokens)),
            );
        }
        for id in &class.type_aliases {
            // A forward typedef precedes the typedef of its name (6.18).
            let alias = &self.type_aliases[id.0];
            if matches!(alias.target, TypeAliasTarget::Forward(_)) {
                continue;
            }
            names.push((&alias.name, alias.tokens));
            if let TypeAliasTarget::DataType(id) = alias.target {
                enumeration(&self.types, &mut names, id);
            }
        }
        for property in &class.properties {
            let declaration = &property.declaration;
            names.extend(
                declaration
                    .variables
                    .iter()
                    .map(|variable| (&variable.name, declaration.tokens)),
            );
            enumeration(&self.types, &mut names, declaration.data_type);
        }
        for method in &class.methods {
            let subroutine = &self.subroutines[method.subroutine.0];
            names.push((&subroutine.name, subroutine.tokens));
        }
        let mut seen = fxhash::FxHashSet::default();
        for (name, tokens) in names {
            if !seen.insert(name.value()) {
                return Err(self.error_at(
                    tokens,
                    format!(
                        "`{}` is declared more than once in class `{}`",
                        name.value(),
                        class.name.value()
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn class_header(&mut self) -> Result<Vec<BodyItemId>> {
        let mut items = Vec::new();
        let interface =
            self.at > 0 && self.tokens.at(self.indices[self.at - 1]).text == "interface";
        let virtual_class =
            self.at > 0 && self.tokens.at(self.indices[self.at - 1]).text == "virtual";
        let start = self.indices[self.at];
        self.expect("class")?;
        // Preserve the original parser's accepted pre-2023 class lifetime form.
        // IEEE 1800-2023 A.1.2 instead introduces a final specifier here.
        if !interface && matches!(self.peek(), "static" | "automatic") {
            self.at += 1;
        }
        let name = self.name()?;
        let mut base = None;
        let mut interfaces = Vec::new();
        let mut parameter_ports = None;
        if self.eat("#") {
            let start = self.at;
            self.expect("(")?;
            let parameters = self.parameters(")")?;
            let id = ParameterDeclarationId(self.parameter_declarations.len());
            self.parameter_declarations.push(ParameterDeclaration {
                specparam: false,
                parameters,
                tokens: self.range(start),
            });
            parameter_ports = Some(id);
            items.push(super::generate::Builder::node(
                self,
                start,
                BodyItemKind::Parameter(id),
            )?);
        }
        if self.eat("extends") {
            let data_type = self.class_base(interface)?;
            if interface {
                interfaces.push(data_type);
                while self.eat(",") {
                    interfaces.push(self.class_base(true)?);
                }
            } else {
                let arguments = if self.peek() == "(" {
                    match self.expression_machine(super::expressions::Job::Arguments)? {
                        super::expressions::Value::Arguments(arguments) => Some(arguments),
                        _ => return Err(self.error("class base constructor arguments")),
                    }
                } else {
                    None
                };
                base = Some(ClassBase {
                    data_type,
                    arguments,
                });
            }
        }
        if !interface && self.eat("implements") {
            interfaces.push(self.class_base(true)?);
            while self.eat(",") {
                interfaces.push(self.class_base(true)?);
            }
        }
        self.expect(";")?;
        self.class_stack.push(ClassDeclaration {
            name,
            virtual_class,
            interface,
            base,
            interfaces,
            has_constraints: false,
            constraints: Vec::new(),
            parameter_ports,
            parameters: Vec::new(),
            type_aliases: Vec::new(),
            properties: Vec::new(),
            methods: Vec::new(),
            covergroups: Vec::new(),
            tokens: TokenRange { start, end: start },
        });
        Ok(items)
    }

    fn class_base(&mut self, interface: bool) -> Result<TypeId> {
        let id = self.data_type()?;
        let datatype = &self.types[id.0];
        let DataTypeKind::Named(path) = &datatype.kind else {
            return Err(self.error("class inheritance requires a class type"));
        };
        if !datatype.packed_dimensions.is_empty()
            || interface
                && path
                    .iter()
                    .take(path.len().saturating_sub(1))
                    .any(|segment| segment.arguments.is_some())
        {
            return Err(self.error("invalid class inheritance type"));
        }
        Ok(id)
    }
}
