//! Array locator methods (IEEE 1800-2023 7.12.1), lowered as a loop over the
//! array where the call is evaluated, so the `with` expression runs once per
//! element after the operands before it and only when the call is reached.
use super::*;
use sv::ir::{
    AggregatePattern, BinaryOp, Callee, ContainerKind, ContainerLayout, ContainerOp, Expr, LValue,
    Locator, LocatorKey, LocatorMethod, LocatorSource, LoopKind, ObjectOp, Stmt, UnaryOp,
};

pub(super) fn container(op: ContainerOp, layout: ContainerLayout, args: Vec<Expr>) -> Expr {
    object(ObjectOp::Container { op, layout }, args)
}

fn object(op: ObjectOp, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Object(Box::new(op)),
        args: args.into_iter().map(Some).collect(),
        arg_order: Vec::new(),
    }
}

pub(super) fn system(function: sv::ir::SystemFunction, value: Expr) -> Expr {
    Expr::Call {
        callee: Callee::System(function),
        args: vec![Some(value)],
        arg_order: Vec::new(),
    }
}

fn ident(name: &str) -> Expr {
    Expr::Ident(name.to_string())
}

fn local(name: &str, init: Option<Expr>) -> Stmt {
    Stmt::Local {
        name: name.to_string(),
        init,
    }
}

fn assign(name: &str, rhs: Expr) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.to_string()),
        rhs,
        nonblocking: false,
    }
}

fn binary(left: Expr, op: BinaryOp, right: Expr) -> Expr {
    Expr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    }
}

fn literal(value: &str) -> Expr {
    Expr::Literal(value.to_string())
}

fn row_selectors(captures: &[Option<Expr>]) -> Result<Vec<Stmt>, sv::AnalyzerError> {
    captures
        .chunks(2)
        .map(|pair| {
            let [Some(Expr::Ident(name)), Some(value)] = pair else {
                return Err(unsupported("invalid fixed subarray selector"));
            };
            Ok(local(name, Some(value.clone())))
        })
        .collect()
}

impl Ff<'_, '_> {
    /// Sum the current string widths across the flattened fixed array or
    /// selected subarray. Use the ordinary counted-loop lowering so large
    /// arrays do not introduce one heap call per element at compile time.
    pub(super) fn fixed_string_array_bits(
        &mut self,
        array: &Expr,
        elements: usize,
    ) -> Result<Expr, sv::AnalyzerError> {
        use sv::ir::{ConstExpr, StringOp};
        let (_, offset) = self.m.temp("string_array_offset", 64, false, false);
        let (_, sum) = self.m.temp("string_array_bits", 32, true, false);
        let width = celox_design::HANDLE_WIDTH;
        let lsb = ConstExpr::Ident(offset.clone());
        let element = Expr::Select {
            expr: Box::new(array.clone()),
            msb: ConstExpr::Binary {
                left: Box::new(lsb.clone()),
                op: BinaryOp::Add,
                right: Box::new(ConstExpr::Literal((width - 1).to_string())),
            },
            lsb,
            signed: false,
        };
        let bits = Expr::Call {
            callee: Callee::String(StringOp::BitSize { elements: 1 }),
            args: vec![Some(element)],
            arg_order: Vec::new(),
        };
        let stmts = [
            local(&sum, Some(literal("0"))),
            Stmt::Loop {
                kind: LoopKind::For,
                init: vec![local(&offset, Some(literal("0")))],
                condition: Some(binary(
                    ident(&offset),
                    BinaryOp::Lt,
                    literal(&format!("64'd{}", elements * width)),
                )),
                step: vec![assign(
                    &offset,
                    binary(ident(&offset), BinaryOp::Add, literal(&width.to_string())),
                )],
                body: vec![assign(&sum, binary(ident(&sum), BinaryOp::Add, bits))],
            },
        ];
        if !self.exec_block(&stmts)? {
            return Err(unsupported(
                "$bits of a string array that does not complete",
            ));
        }
        Ok(ident(&sum))
    }
}

/// Locators and reductions evaluate their projection in the loop body.
/// A projection can issue a host request and suspend the enclosing process.
pub(in crate::lowering) trait Queries: Traversal {
    fn four_state(&self) -> bool;
    fn locator_copy(&mut self, name: &str) -> Result<String, sv::AnalyzerError>;
    fn key_slot(
        &mut self,
        width: usize,
        signed: bool,
        four_state: bool,
        kind: celox_design::ValueKind,
    ) -> String;
    /// The queue that locator call `locator` returns, as a temporary. The
    /// arguments are the array, the `with` expression, and the element and
    /// index locals it reads.
    fn locator(
        &mut self,
        locator: Locator,
        args: &[Option<Expr>],
    ) -> Result<Expr, sv::AnalyzerError> {
        let [
            Some(array),
            Some(with),
            Some(Expr::Ident(item)),
            Some(Expr::Ident(index)),
            Some(Expr::Ident(position)),
            captures @ ..,
        ] = args
        else {
            return Err(unsupported("invalid array locator call"));
        };
        let method = locator.method;
        let handle = |this: &mut Self, purpose: &str| {
            this.scratch(purpose, 32, false, celox_design::ValueKind::ObjRef)
        };
        let mut stmts = row_selectors(captures)?;
        let result = handle(self, "locator");
        stmts.push(local(
            &result,
            Some(container(
                ContainerOp::Literal,
                locator.result.clone(),
                Vec::new(),
            )),
        ));
        // What a match contributes to the result.
        let found = if method.returns_index() { index } else { item };
        let push = |value: &str| {
            let value = match &locator.box_result {
                Some(record) => Expr::Call {
                    callee: Callee::Object(Box::new(ObjectOp::Box(record.clone()))),
                    args: vec![Some(ident(value))],
                    arg_order: Vec::new(),
                },
                None => locator.result.encode_element(ident(value), system),
            };
            Stmt::Eval(container(
                ContainerOp::PushBack,
                locator.result.clone(),
                vec![ident(&result), value],
            ))
        };
        let mut body = Vec::new();
        let mut after = Vec::new();
        match locator.key {
            None => {
                let mut then_body = vec![push(found)];
                if method.first() || method.last() {
                    then_body.push(Stmt::Break);
                }
                body.push(Stmt::If {
                    condition: with.clone(),
                    then_body,
                    else_body: Vec::new(),
                });
            }
            Some(key) => {
                let value = self.locator_key(key);
                body.push(local(&value, Some(with.clone())));
                if matches!(method, LocatorMethod::Min | LocatorMethod::Max) {
                    let flag =
                        self.scratch("locator_found", 1, false, celox_design::ValueKind::Bits);
                    let best = self.locator_key(key);
                    let chosen = self.locator_copy(found)?;
                    stmts.push(local(&flag, Some(literal("1'b0"))));
                    stmts.push(local(&best, None));
                    stmts.push(local(&chosen, None));
                    let op = if method == LocatorMethod::Min {
                        BinaryOp::Lt
                    } else {
                        BinaryOp::Gt
                    };
                    let better = match key {
                        LocatorKey::String => binary(
                            Expr::Call {
                                callee: Callee::String(sv::ir::StringOp::Compare),
                                args: vec![Some(ident(&value)), Some(ident(&best))],
                                arg_order: Vec::new(),
                            },
                            op,
                            literal("0"),
                        ),
                        LocatorKey::Real => {
                            let real = |name: &str| {
                                system(sv::ir::SystemFunction::Bitstoreal, ident(name))
                            };
                            binary(real(&value), op, real(&best))
                        }
                        LocatorKey::Integral { .. } => binary(ident(&value), op, ident(&best)),
                    };
                    body.push(Stmt::If {
                        condition: binary(
                            Expr::Unary {
                                op: UnaryOp::LogicNot,
                                expr: Box::new(ident(&flag)),
                            },
                            BinaryOp::LogicOr,
                            better,
                        ),
                        then_body: vec![
                            assign(&flag, literal("1'b1")),
                            assign(&best, ident(&value)),
                            assign(&chosen, ident(found)),
                        ],
                        else_body: Vec::new(),
                    });
                    after.push(Stmt::If {
                        condition: ident(&flag),
                        then_body: vec![push(&chosen)],
                        else_body: Vec::new(),
                    });
                } else if let LocatorKey::Integral { width, signed } = key
                    && (self.four_state() || locator.seen_record.is_some())
                {
                    // Case equality distinguishes X/Z bits. Wide keys are stored as
                    // immutable records in the queue and compared at their full width.
                    let boxed = locator.seen_record.is_some();
                    let seen_layout = ContainerLayout {
                        real: false,
                        kind: ContainerKind::Queue { capacity: 0 },
                        width: if boxed {
                            celox_design::HANDLE_WIDTH as u32
                        } else {
                            width
                        },
                        signed: !boxed && signed,
                        two_state: boxed,
                        handle: boxed.then_some(sv::ir::HandleProperty::Object),
                        enum_values: None,
                        key_enum_values: None,
                        fixed_elements: None,
                        record_default: None,
                    };
                    let seen = handle(self, "locator_seen");
                    let position = self.scratch(
                        "locator_seen_index",
                        32,
                        true,
                        celox_design::ValueKind::Bits,
                    );
                    let repeated =
                        self.scratch("locator_repeated", 1, false, celox_design::ValueKind::Bits);
                    stmts.push(local(
                        &seen,
                        Some(container(
                            ContainerOp::Literal,
                            seen_layout.clone(),
                            Vec::new(),
                        )),
                    ));
                    body.push(local(&repeated, Some(literal("1'b0"))));
                    let mut previous = container(
                        ContainerOp::Get,
                        seen_layout.clone(),
                        vec![ident(&seen), ident(&position)],
                    );
                    let mut to_store = ident(&value);
                    if let Some(record) = &locator.seen_record {
                        previous = object(ObjectOp::Load(record.fields[0]), vec![previous]);
                        to_store = object(ObjectOp::Box(record.clone()), vec![to_store]);
                    }
                    body.push(Stmt::Loop {
                        kind: LoopKind::For,
                        init: vec![local(&position, Some(literal("0")))],
                        condition: Some(binary(
                            ident(&position),
                            BinaryOp::Lt,
                            container(ContainerOp::Size, seen_layout.clone(), vec![ident(&seen)]),
                        )),
                        step: vec![assign(
                            &position,
                            binary(ident(&position), BinaryOp::Add, literal("1")),
                        )],
                        body: vec![Stmt::If {
                            condition: binary(previous, BinaryOp::EqCase, ident(&value)),
                            then_body: vec![assign(&repeated, literal("1'b1")), Stmt::Break],
                            else_body: Vec::new(),
                        }],
                    });
                    body.push(Stmt::If {
                        condition: Expr::Unary {
                            op: UnaryOp::LogicNot,
                            expr: Box::new(ident(&repeated)),
                        },
                        then_body: vec![
                            Stmt::Eval(container(
                                ContainerOp::PushBack,
                                seen_layout,
                                vec![ident(&seen), to_store],
                            )),
                            push(found),
                        ],
                        else_body: Vec::new(),
                    });
                } else {
                    // The values seen so far, as the keys of an associative
                    // array, so each is kept once.
                    let (key_width, signed, string) = match key {
                        LocatorKey::Integral { width, signed } => (width, signed, false),
                        LocatorKey::Real => (64, false, false),
                        LocatorKey::String => (celox_design::HANDLE_WIDTH as u32, false, true),
                    };
                    let seen_layout = ContainerLayout {
                        real: false,
                        kind: ContainerKind::Associative {
                            key_width: Some(key_width),
                            signed,
                            string,
                            object: false,
                        },
                        width: 1,
                        signed: false,
                        two_state: true,
                        handle: None,
                        enum_values: None,
                        key_enum_values: None,
                        fixed_elements: None,
                        record_default: None,
                    };
                    let seen = handle(self, "locator_seen");
                    stmts.push(local(
                        &seen,
                        Some(container(
                            ContainerOp::Literal,
                            seen_layout.clone(),
                            Vec::new(),
                        )),
                    ));
                    // The two zeros share one key; every NaN compares unequal,
                    // even to another occurrence of the same encoding.
                    let mut index = ident(&value);
                    if key == LocatorKey::Real {
                        index = Expr::Mux {
                            condition: Box::new(binary(
                                index.clone(),
                                BinaryOp::Eq,
                                literal("64'h8000000000000000"),
                            )),
                            then_expr: Box::new(literal("64'd0")),
                            else_expr: Box::new(index),
                        };
                    }
                    let mut fresh = Expr::Unary {
                        op: UnaryOp::LogicNot,
                        expr: Box::new(container(
                            ContainerOp::Exists,
                            seen_layout.clone(),
                            vec![ident(&seen), index.clone()],
                        )),
                    };
                    if key == LocatorKey::Real {
                        let magnitude = binary(
                            ident(&value),
                            BinaryOp::BitAnd,
                            literal("64'h7fffffffffffffff"),
                        );
                        let nan = binary(magnitude, BinaryOp::Gt, literal("64'h7ff0000000000000"));
                        fresh = binary(nan, BinaryOp::LogicOr, fresh);
                    }
                    body.push(Stmt::If {
                        condition: fresh,
                        then_body: vec![
                            Stmt::Eval(container(
                                ContainerOp::Set,
                                seen_layout,
                                vec![ident(&seen), index, literal("1'b1")],
                            )),
                            push(found),
                        ],
                        else_body: Vec::new(),
                    });
                }
            }
        }
        let (element, init, condition, step, last) =
            self.traversal(locator.source, array, position, method.last(), &mut stmts);
        body.insert(0, local(item, Some(element)));
        if index != position {
            body.insert(0, local(index, Some(ident(position))));
        }
        body.extend(last);
        stmts.push(Stmt::Loop {
            kind: LoopKind::For,
            init,
            condition: Some(condition),
            step,
            body,
        });
        stmts.extend(after);
        if !self.run_traversal(&stmts)? {
            return Err(unsupported("array locator method that does not complete"));
        }
        Ok(ident(&result))
    }

    fn projected_reduction(
        &mut self,
        source: LocatorSource,
        op: ContainerOp,
        width: usize,
        args: &[Option<Expr>],
    ) -> Result<Expr, sv::AnalyzerError> {
        let [
            Some(array),
            Some(projection),
            Some(Expr::Ident(item)),
            Some(Expr::Ident(position)),
            Some(Expr::Ident(index)),
            Some(Expr::Ident(acc)),
            captures @ ..,
        ] = args
        else {
            return Err(unsupported("invalid projected array reduction"));
        };
        let identity = match op {
            ContainerOp::ReduceProduct | ContainerOp::LegacyReduceProduct => format!("{width}'d1"),
            ContainerOp::ReduceAnd | ContainerOp::LegacyReduceAnd => {
                format!("{width}'b{}", "1".repeat(width))
            }
            _ => format!("{width}'d0"),
        };
        let mut stmts = row_selectors(captures)?;
        stmts.push(local(acc, Some(literal(&identity))));
        let (element, mut init, condition, step, last) =
            self.traversal(source, array, position, false, &mut stmts);
        if matches!(
            op,
            ContainerOp::LegacyReduceProduct | ContainerOp::LegacyReduceAnd
        ) {
            init.push(Stmt::If {
                condition: condition.clone(),
                then_body: Vec::new(),
                else_body: vec![assign(acc, literal("0"))],
            });
        }
        let mut body = Vec::new();
        if position != index {
            body.push(local(index, Some(ident(position))));
        }
        body.extend([
            local(item, Some(element)),
            assign(
                acc,
                binary(
                    ident(acc),
                    op.reduction().expect("reduction operator"),
                    projection.clone(),
                ),
            ),
        ]);
        body.extend(last);
        stmts.push(Stmt::Loop {
            kind: LoopKind::For,
            init,
            condition: Some(condition),
            step,
            body,
        });
        if !self.run_traversal(&stmts)? {
            return Err(unsupported("array reduction that does not complete"));
        }
        Ok(ident(acc))
    }

    /// A temporary for a value of the `with` expression of `min`, `max` or
    /// `unique`.
    fn locator_key(&mut self, key: LocatorKey) -> String {
        use celox_design::ValueKind;
        match key {
            LocatorKey::Real => self.key_slot(64, false, false, ValueKind::Bits),
            LocatorKey::Integral { width, signed } => {
                self.key_slot(width as usize, signed, self.four_state(), ValueKind::Bits)
            }
            LocatorKey::String => {
                self.key_slot(celox_design::HANDLE_WIDTH, false, false, ValueKind::StrRef)
            }
        }
    }
}

impl Queries for Ff<'_, '_> {
    fn four_state(&self) -> bool {
        self.m.four_state
    }
    fn key_slot(
        &mut self,
        width: usize,
        signed: bool,
        four_state: bool,
        kind: celox_design::ValueKind,
    ) -> String {
        let (id, name) = self.m.temp("locator_key", width, signed, four_state);
        self.m.variables.get_mut(&id).unwrap().value_kind = kind;
        name
    }

    /// A temporary of the type of local `name`.
    fn locator_copy(&mut self, name: &str) -> Result<String, sv::AnalyzerError> {
        let original = self
            .m
            .id(name)
            .ok_or_else(|| unsupported(format!("array locator local `{name}`")))?;
        let variable = self.m.var(original).clone();
        let (copy, copy_name) = self.m.temp(
            "locator_chosen",
            variable.width,
            variable.signed,
            variable.is_4state,
        );
        self.m.variables.insert(
            copy,
            SvVariable {
                path: vec![copy_name.clone()],
                activation_scratch: true,
                ..variable
            },
        );
        Ok(copy_name)
    }
}
impl Ff<'_, '_> {
    pub(super) fn container_concat(
        &mut self,
        concat: &sv::ir::ContainerConcat,
        args: &[Option<Expr>],
    ) -> Result<Expr, sv::AnalyzerError> {
        self.hoist(&concat_expression(concat, args)?)
    }
}

/// The container that unpacked array concatenation `concat` builds: a
/// queue that takes each run of element items, as a literal, and each
/// array item in turn, converted to the result (IEEE 1800-2023 10.10).
/// Each step concatenates whole sequences, so the queue is copied once
/// per item rather than once per element.
pub(in crate::lowering) fn concat_expression(
    concat: &sv::ir::ContainerConcat,
    args: &[Option<Expr>],
) -> Result<Expr, sv::AnalyzerError> {
    if args.len() != concat.parts.len() || args.iter().any(Option::is_none) {
        return Err(unsupported("invalid unpacked array concatenation"));
    }
    let queue = ContainerLayout {
        kind: ContainerKind::Queue { capacity: 0 },
        ..concat.result.clone()
    };
    let mut result: Option<Expr> = None;
    let mut elements = Vec::new();
    let append = |result: Option<Expr>, item: Expr| match result {
        None => item,
        Some(result) => container(ContainerOp::Concat, queue.clone(), vec![result, item]),
    };
    for (part, arg) in concat.parts.iter().zip(args) {
        let value = arg.clone().expect("checked above");
        if part.is_none() {
            elements.push(value);
            continue;
        }
        if !elements.is_empty() {
            let run = container(
                ContainerOp::Literal,
                queue.clone(),
                std::mem::take(&mut elements),
            );
            result = Some(append(result, run));
        }
        result = Some(append(result, value));
    }
    if !elements.is_empty() {
        let run = container(ContainerOp::Literal, queue.clone(), elements);
        result = Some(append(result, run));
    }
    let result = result.unwrap_or_else(|| container(ContainerOp::Literal, queue, Vec::new()));
    // The conversion makes a new container, also of a lone array item.
    Ok(container(
        ContainerOp::Convert,
        concat.result.clone(),
        vec![result],
    ))
}

/// Build source-level loops before either executor binds their statements.
pub(in crate::lowering) trait Traversal {
    fn scratch(
        &mut self,
        name: &str,
        width: usize,
        signed: bool,
        kind: celox_design::ValueKind,
    ) -> String;
    fn run_traversal(&mut self, stmts: &[Stmt]) -> Result<bool, sv::AnalyzerError>;
    /// Measure nested record members and sum over the actual elements of
    /// each container. Default (null) record handles have empty dynamic fields.
    fn record_array_bits(
        &mut self,
        size: &sv::ir::BitStreamSize,
        value: &Expr,
    ) -> Result<Expr, sv::AnalyzerError> {
        let mut stmts = Vec::new();
        let result = self.bit_size_value(size, value.clone(), &mut stmts);
        if !self.run_traversal(&stmts)? {
            return Err(unsupported(
                "$bits of a record array that does not complete",
            ));
        }
        Ok(result)
    }

    fn bit_size_value(
        &mut self,
        size: &sv::ir::BitStreamSize,
        value: Expr,
        stmts: &mut Vec<Stmt>,
    ) -> Expr {
        use sv::ir::BitStreamSize as Size;
        let fixed = |bits: u32| literal(&format!("32'sh{bits:x}"));
        match size {
            Size::Fixed(width) => fixed(*width),
            Size::String => Expr::Call {
                callee: Callee::String(sv::ir::StringOp::BitSize { elements: 1 }),
                args: vec![Some(value)],
                arg_order: Vec::new(),
            },
            Size::Record {
                fixed: width,
                fields,
            } => {
                let item = self.scratch(
                    "record_bits_item",
                    32,
                    false,
                    celox_design::ValueKind::ObjRef,
                );
                stmts.push(local(&item, Some(value)));
                fields.iter().fold(fixed(*width), |sum, (field, size)| {
                    let member = Expr::Call {
                        callee: Callee::Object(Box::new(ObjectOp::Load(*field))),
                        args: vec![Some(ident(&item))],
                        arg_order: Vec::new(),
                    };
                    binary(sum, BinaryOp::Add, self.bit_size_value(size, member, stmts))
                })
            }
            Size::Array(layout, element) => {
                let width = match **element {
                    Size::Fixed(bits) => Some(Some(bits)),
                    Size::String => Some(None),
                    _ => None,
                };
                if let Some(element_bits) = width {
                    return container(
                        ContainerOp::BitSize {
                            depth: 0,
                            element_bits,
                        },
                        layout.clone(),
                        vec![value],
                    );
                }
                let (width, signed, kind) = match layout.kind {
                    ContainerKind::Associative { string: true, .. } => {
                        (32, false, celox_design::ValueKind::StrRef)
                    }
                    ContainerKind::Associative { object: true, .. } => {
                        (32, false, celox_design::ValueKind::ObjRef)
                    }
                    ContainerKind::Associative {
                        key_width, signed, ..
                    } => (
                        key_width.unwrap_or(64) as usize,
                        signed,
                        celox_design::ValueKind::Bits,
                    ),
                    _ => (32, true, celox_design::ValueKind::Bits),
                };
                let index = self.scratch("record_bits_index", width, signed, kind);
                let sum = self.scratch("record_bits_sum", 32, true, celox_design::ValueKind::Bits);
                stmts.push(local(&sum, Some(fixed(0))));
                let (item, init, condition, step, _) = self.traversal(
                    LocatorSource::Container(layout.clone()),
                    &value,
                    &index,
                    false,
                    stmts,
                );
                let mut body = Vec::new();
                let bits = self.bit_size_value(element, item, &mut body);
                body.push(assign(&sum, binary(ident(&sum), BinaryOp::Add, bits)));
                stmts.push(Stmt::Loop {
                    kind: LoopKind::For,
                    init,
                    condition: Some(condition),
                    step,
                    body,
                });
                ident(&sum)
            }
        }
    }

    /// The loop that visits the elements of the array of a locator call or
    /// an [`AggregatePattern`] in order, or backward from the last: the
    /// element at the index local, the loop's initialization, condition and
    /// step, and a statement that ends the visit of a fixed-size array after
    /// its last element. A container is first copied into a temporary.
    fn traversal(
        &mut self,
        source: LocatorSource,
        array: &Expr,
        index: &str,
        backward: bool,
        stmts: &mut Vec<Stmt>,
    ) -> (Expr, Vec<Stmt>, Expr, Vec<Stmt>, Option<Stmt>) {
        let mut last = None;
        let (element, init, condition, step) = match source {
            LocatorSource::Container(layout) => {
                // Contents are immutable: the loop reads the array as the
                // call found it.
                let source =
                    { self.scratch("locator_array", 32, false, celox_design::ValueKind::ObjRef) };
                stmts.push(local(&source, Some(array.clone())));
                // A value locator (and aggregate %p) traverses wildcard keys
                // without converting them to any fixed-width SV index.
                let mut layout = layout.clone();
                if layout.kind.wildcard_index() {
                    layout.kind = ContainerKind::Associative {
                        key_width: Some(celox_design::HANDLE_WIDTH as u32),
                        signed: false,
                        string: true,
                        object: false,
                    };
                }
                let element = container(
                    ContainerOp::Get,
                    layout.clone(),
                    vec![ident(&source), ident(index)],
                );
                let element = layout.decode_element(element, system);
                if matches!(layout.kind, ContainerKind::Associative { .. }) {
                    let status =
                        self.scratch("locator_status", 32, true, celox_design::ValueKind::Bits);
                    let traverse =
                        |op| container(op, layout.clone(), vec![ident(&source), ident(index)]);
                    let (start, next) = if backward {
                        (ContainerOp::Last, ContainerOp::Prev)
                    } else {
                        (ContainerOp::First, ContainerOp::Next)
                    };
                    (
                        element,
                        vec![local(index, None), local(&status, Some(traverse(start)))],
                        ident(&status),
                        vec![assign(&status, traverse(next))],
                    )
                } else {
                    let size = container(ContainerOp::Size, layout.clone(), vec![ident(&source)]);
                    if backward {
                        (
                            element,
                            vec![local(
                                index,
                                Some(binary(size, BinaryOp::Sub, literal("1"))),
                            )],
                            binary(ident(index), BinaryOp::Ge, literal("0")),
                            vec![assign(
                                index,
                                binary(ident(index), BinaryOp::Sub, literal("1")),
                            )],
                        )
                    } else {
                        (
                            element,
                            vec![local(index, Some(literal("0")))],
                            binary(ident(index), BinaryOp::Lt, size),
                            vec![assign(
                                index,
                                binary(ident(index), BinaryOp::Add, literal("1")),
                            )],
                        )
                    }
                }
            }
            LocatorSource::Fixed { left, right } => {
                let (from, to) = if backward {
                    (right, left)
                } else {
                    (left, right)
                };
                let (compare, step) = if from <= to {
                    (BinaryOp::Le, BinaryOp::Add)
                } else {
                    (BinaryOp::Ge, BinaryOp::Sub)
                };
                // The `int` index stops at the last element instead of
                // stepping past a bound at the end of its range.
                let width = LocatorSource::fixed_index_width(left, right);
                let bound = |value: i128| literal(&format!("{width}'sh{:x}", value as u128));
                last = Some(Stmt::If {
                    condition: binary(ident(index), BinaryOp::Eq, bound(to)),
                    then_body: vec![Stmt::Break],
                    else_body: Vec::new(),
                });
                (
                    array.clone(),
                    vec![local(index, Some(bound(from)))],
                    binary(ident(index), compare, bound(to)),
                    vec![assign(index, binary(ident(index), step, literal("1")))],
                )
            }
        };
        (element, init, condition, step, last)
    }

    /// The `%p` text of a container of unpacked structures, see
    /// [`AggregatePattern`]. The arguments are the array, the element, index
    /// and text locals, and the texts that start the pattern, append the
    /// first and each later element, and finish it.
    fn aggregate_pattern(
        &mut self,
        pattern: AggregatePattern,
        args: &[Option<Expr>],
    ) -> Result<Expr, sv::AnalyzerError> {
        let [
            Some(array),
            Some(Expr::Ident(item)),
            Some(Expr::Ident(index)),
            Some(Expr::Ident(text)),
            Some(start),
            Some(first),
            Some(next),
            Some(finish),
        ] = args
        else {
            return Err(unsupported("invalid %p of a container of structures"));
        };
        let mut stmts = vec![local(text, Some(start.clone()))];
        let empty = self.scratch("pattern_empty", 1, false, celox_design::ValueKind::Bits);
        stmts.push(local(&empty, Some(literal("1'b1"))));
        let (element, init, condition, step, last) =
            self.traversal(pattern.source, array, index, false, &mut stmts);
        let mut body = vec![
            local(item, Some(element)),
            Stmt::If {
                condition: ident(&empty),
                then_body: vec![assign(text, first.clone()), assign(&empty, literal("1'b0"))],
                else_body: vec![assign(text, next.clone())],
            },
        ];
        body.extend(last);
        stmts.push(Stmt::Loop {
            kind: LoopKind::For,
            init,
            condition: Some(condition),
            step,
            body,
        });
        stmts.push(assign(text, finish.clone()));
        if !self.run_traversal(&stmts)? {
            return Err(unsupported("%p of a container that does not complete"));
        }
        Ok(ident(text))
    }
}

impl Traversal for Ff<'_, '_> {
    fn scratch(
        &mut self,
        name: &str,
        width: usize,
        signed: bool,
        kind: celox_design::ValueKind,
    ) -> String {
        let (id, name) = self.m.temp(name, width, signed, false);
        self.m.variables.get_mut(&id).unwrap().value_kind = kind;
        name
    }
    fn run_traversal(&mut self, stmts: &[Stmt]) -> Result<bool, sv::AnalyzerError> {
        self.exec_block(stmts)
    }
}
