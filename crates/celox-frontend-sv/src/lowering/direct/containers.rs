//! Bind analyzed container expressions to the shared simulator heap.
//! Mutating methods retain their receiver as a writable place so nested
//! calls can change its contents before the outer method reads them.
use super::*;
use celox_frontend_core::direct::ContainerMethod as Method;
use celox_heap::containers as heap;
use ff::containers::{self, Operand};
use sv::ir::{ContainerKind, ContainerLayout, ContainerOp, HandleProperty, ObjectOp};

// Fill null handles with the declared row or record value (Table 7-1).
fn default_element(cx: &mut Context<'_>, layout: &ContainerLayout) -> Option<Expr> {
    if let Some(record) = containers::default_record(layout) {
        return cx.expr(&record, Some(32));
    }
    let fixed = layout.fixed_elements.as_ref()?;
    let constant = |value: u32| Expr {
        width: 32,
        signed: false,
        op: Op::Const(value.into(), BigUint::default()),
    };
    let row = Expr {
        width: 32,
        signed: false,
        op: Op::Container(
            Method::Call(heap::FILLED),
            containers::parameter(&fixed.layout, cx.four_state),
            vec![constant(0), constant(fixed.count)],
        ),
    };
    fill_null_elements(cx, row, &fixed.layout)
}

fn fill_null_elements(cx: &mut Context<'_>, value: Expr, layout: &ContainerLayout) -> Option<Expr> {
    if !layout.needs_element_default() {
        return Some(value);
    }
    let default = default_element(cx, layout)?;
    Some(Expr {
        width: 32,
        signed: false,
        op: Op::Container(
            Method::Call(heap::FILL_NULL),
            containers::parameter(layout, cx.four_state),
            vec![value, default],
        ),
    })
}

// A source-only marker, replaced before a subexpression can be
// resized or its function arguments inlined a second time.
pub(super) const FIXED_SOURCE: &str = "$fixed%source";

impl Context<'_> {
    /// Only a fixed array has a position derived from a declared range.
    /// Forwarding through a task replaces that expression with a captured slot.
    pub(in crate::lowering) fn fixed_row(
        &self,
        layout: &ContainerLayout,
        index: &SourceExpr,
    ) -> bool {
        layout.kind == ContainerKind::Dynamic
            && match index {
                SourceExpr::Ident(name) => self
                    .lookup(name)
                    .is_some_and(|id| self.fixed_row_indices.contains(&id)),
                _ => ff::fixed_row_position(index),
            }
    }

    /// A wait through a reference observes the element cell, not a particular
    /// container slot. Ordinary element stores must notify the same counter
    /// as stores through the reference itself.
    pub(in crate::lowering) fn cell_counter(&self) -> Option<&Expr> {
        self.property_changes.get(&ff::QUEUE_CELL_CHANGES)
    }

    /// Write a port or combinational value to a single fixed row.
    /// The heap operation replaces just that row, keeping unrelated stores.
    pub(in crate::lowering) fn drive_record_row(
        &mut self,
        row: RecordRow<'_>,
        value: Expr,
        driver: Driver,
    ) -> Option<Stmt> {
        let (_, width) = self.target(row.name, driver)?;
        let layout = row.layout;
        let receiver = self.expr(row.receiver, Some(width))?;
        let index = Expr {
            width: 64,
            signed: false,
            op: Op::Const(u64::try_from(row.position).ok()?.into(), BigUint::default()),
        };
        let mut args = vec![receiver, index, value];
        args.extend(self.cell_counter().cloned());
        Some(Stmt::Eval(Expr {
            width,
            signed: false,
            op: Op::Container(
                Method::Update {
                    pop: false,
                    opcode: heap::SET,
                    back: false,
                },
                containers::parameter(layout, self.four_state),
                args,
            ),
        }))
    }

    pub(super) fn container(
        &mut self,
        object: &ObjectOp,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        use ContainerOp::*;
        let ObjectOp::Container { op, layout } = object else {
            return None;
        };
        let op = *op;
        if matches!(op, RefValue | RefStore) {
            let [Some(queue), Some(cell), rest @ ..] = args else {
                return None;
            };
            let mut operands = vec![self.expr(queue, Some(32))?, self.expr(cell, Some(32))?];
            if let Some(counter) = self.cell_counter() {
                operands.push(counter.clone());
            }
            let place = Expr {
                width: layout.width as usize,
                signed: layout.signed,
                op: Op::Container(
                    Method::Reference,
                    containers::parameter(layout, self.four_state),
                    operands,
                ),
            };
            if op == RefValue {
                return Some(place);
            }
            let [Some(value)] = rest else {
                return None;
            };
            let value = if layout.handle == Some(HandleProperty::String) {
                self.string_value(value)?
            } else if let Some(precision) =
                floating::field_precision(&containers::cell_field(layout))
            {
                self.real_operand(value, precision)?
            } else {
                self.expr(value, Some(place.width))?
            };
            return Some(Expr {
                width: 32,
                signed: false,
                op: Op::Container(Method::StoreReference, 0, vec![place, value]),
            });
        }
        let associative = matches!(layout.kind, ContainerKind::Associative { .. });
        if let Position { left, right } = op {
            let index = self.expr(args.first()?.as_ref()?, None)?;
            return Some(Expr {
                width: 64,
                signed: true,
                op: Op::Container(Method::Position { left, right }, 0, vec![index]),
            });
        }
        if op == Convert
            && let [Some(source), Some(elements)] = args
        {
            let input = self.expr(source, None)?;
            let bits = SourceExpr::Resize {
                expr: Box::new(SourceExpr::Ident(FIXED_SOURCE.to_owned())),
                width: input.width,
                signed: false,
            };
            let elements = containers::replace_expr(elements, source, &bits);
            return Some(Expr {
                width: 32,
                signed: false,
                op: Op::Container(
                    Method::Convert,
                    containers::parameter(layout, self.four_state),
                    vec![input, self.expr(&elements, Some(32))?],
                ),
            });
        }
        if let Fixed { count } = op {
            let [Some(source), Some(elements)] = args else {
                return None;
            };
            let input = self.expr(source, Some(32))?;
            let elements = containers::replace_expr(
                elements,
                source,
                &SourceExpr::Ident(FIXED_SOURCE.to_owned()),
            );
            let unpacked = if let SourceExpr::Concat(parts) = &elements {
                let width = parts
                    .iter()
                    .try_fold(0usize, |n, part| n.checked_add(self.natural(part)?.0))?;
                self.concat(parts, 1, width)?
            } else {
                self.expr(&elements, None)?
            };
            return Some(Expr {
                width: unpacked.width,
                signed: unpacked.signed,
                op: Op::Container(
                    Method::Fixed(count),
                    containers::parameter(layout, self.four_state),
                    vec![input, unpacked],
                ),
            });
        }
        if layout.width > 64 {
            return None;
        }
        if op == Conditional {
            let [
                Some(SourceExpr::Mux {
                    condition,
                    then_expr,
                    else_expr,
                }),
                comparison @ ..,
            ] = args
            else {
                return None;
            };
            let mut values = vec![
                self.condition(condition)?,
                self.expr(then_expr, Some(32))?,
                self.expr(else_expr, Some(32))?,
            ];
            match comparison {
                [] => {}
                [Some(fields)] => values.push(self.expr(fields, Some(64))?),
                _ => return None,
            }
            return fill_null_elements(
                self,
                Expr {
                    width: 32,
                    signed: false,
                    op: Op::Container(
                        Method::Conditional,
                        containers::parameter(layout, self.four_state),
                        values,
                    ),
                },
                layout,
            );
        }
        let wide = containers::wide_key(layout);
        let wildcard = layout.kind.wildcard_index();
        let method = match op {
            Get => Method::Element {
                fixed_row: self.fixed_row(layout, args.get(1)?.as_ref()?),
            },
            Bound { .. } => Method::Call(heap::BOUND),
            BitSize { .. } => Method::Call(heap::BIT_SIZE),
            First | Last | Next | Prev => {
                self.process_random?;
                let (key_width, signed) = if wildcard {
                    (None, false)
                } else {
                    let (bits, signed) = containers::key_context(layout.kind, op)?;
                    (Some(bits), signed)
                };
                Method::Traverse {
                    opcode: match op {
                        First => heap::FIRST,
                        Last => heap::LAST,
                        Next => heap::NEXT,
                        _ => heap::PREV,
                    },
                    signed,
                    key_width,
                }
            }
            New => Method::Call(heap::NEW),
            Size => Method::Call(heap::LEN),
            LowestKey | HighestKey => {
                let opcode = if op == LowestKey {
                    heap::FIRST
                } else {
                    heap::LAST
                };
                if let Some((key_width, _)) = wide {
                    Method::KeyBound { opcode, key_width }
                } else if wildcard {
                    return None;
                } else {
                    Method::Call(opcode)
                }
            }
            Exists => Method::Call(heap::EXISTS),
            Concat => Method::Call(heap::CONCAT),
            Merge => Method::Call(heap::MERGE),
            Slice => Method::Slice,
            IndexedSlice { reverse, .. } => Method::Call(if reverse {
                heap::REVERSED_SLICE
            } else {
                heap::INDEXED_SLICE
            }),
            Convert if associative => Method::Call(heap::REF_VALUE),
            Convert => Method::Convert,
            ConvertElements { .. } => Method::Call(heap::CONVERT_ELEMENTS),
            Literal => Method::Literal,
            WithDefault => Method::Keyed { default: true },
            Keyed { default } => Method::Keyed { default },
            Equal | CaseEqual => Method::Equal {
                case: op == CaseEqual,
            },
            Set | Insert | Delete | Clear | PushFront | PushBack | PopFront | PopBack | Sort
            | Rsort | Reverse | Shuffle | SwapNext => Method::Update {
                pop: matches!(op, PopFront | PopBack),
                opcode: match op {
                    Set => heap::SET,
                    Insert | PushFront | PushBack => heap::INSERT,
                    Clear => heap::CLEAR,
                    Sort => heap::SORT,
                    Rsort => heap::RSORT,
                    Reverse => heap::REVERSE,
                    Shuffle => heap::SHUFFLE,
                    SwapNext => heap::SWAP_NEXT,
                    _ => heap::DELETE,
                },
                back: matches!(op, PushBack | PopBack),
            },
            WideReduction {
                operator,
                field,
                legacy_empty_zero,
            } => Method::Reduce {
                op: binary_op_from_sv(operator, field.signed)?,
                empty_zero: legacy_empty_zero,
                associative,
                field: Some(celox_frontend_core::direct::Field {
                    offset: field.offset as usize,
                    width: field.width as usize,
                    nullable: field.nullable,
                    four_state: self.four_state && field.four_state,
                }),
            },
            _ if op.reduction().is_some() => Method::Reduce {
                op: binary_op_from_sv(op.reduction()?, layout.signed)?,
                field: None,
                empty_zero: matches!(op, LegacyReduceAnd | LegacyReduceProduct),
                associative,
            },
            _ => return None,
        };
        let mut values = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let arg = arg.as_ref()?;
            if i == 1 && matches!(method, Method::Traverse { .. }) {
                let SourceExpr::Ident(name) = arg else {
                    return None;
                };
                let (slot, width) = self.target(name, Driver::Comb)?;
                let variable = self.variables.get(&SourceVarId(slot as u32))?;
                self.calls.writes.push(slot);
                values.push(Expr {
                    width,
                    signed: variable.signed,
                    op: Op::Read(slot),
                });
                continue;
            }
            let value = match containers::operand(op, i, args.len()) {
                Operand::Receiver | Operand::Container => self.expr(arg, Some(32))?,
                Operand::Comparison => self.expr(arg, Some(64))?,
                Operand::Element if layout.handle == Some(HandleProperty::String) => {
                    self.string_value(arg)?
                }
                Operand::Element => {
                    let mut element = self.expr(arg, Some(layout.width as usize))?;
                    if self.four_state && layout.two_state {
                        element = Expr {
                            width: element.width,
                            signed: element.signed,
                            op: Op::Unary(UnaryOp::ToTwoState, Box::new(element)),
                        };
                    }
                    element
                }
                Operand::Key if wildcard || wide.is_some() => {
                    let key = self.expr(arg, wide.map(|(width, _)| width))?;
                    let signed = wide.is_some_and(|(_, signed)| signed);
                    Expr {
                        width: 64,
                        signed: false,
                        op: Op::Container(Method::IntegralKey { signed, wildcard }, 0, vec![key]),
                    }
                }
                Operand::Key
                    if matches!(layout.kind, ContainerKind::Associative { string: true, .. }) =>
                {
                    self.string_value(arg)?
                }
                Operand::Key => {
                    let (width, signed) = containers::key_context(layout.kind, op)?;
                    let key = self.expr(arg, Some(width))?;
                    resize(key, 64, signed)
                }
                Operand::Size => self.expr(arg, Some(64))?,
                Operand::Bound => self.expr(arg, None)?,
            };
            let value = if i == 1
                && matches!(layout.kind, ContainerKind::Queue { .. })
                && matches!(containers::operand(op, i, args.len()), Operand::Key)
                && containers::implicit_queue_size(arg)
            {
                Expr {
                    width: value.width,
                    signed: value.signed,
                    op: Op::Container(Method::QueueIndex, 0, vec![value]),
                }
            } else {
                value
            };
            values.push(value);
        }
        if op.mutates() {
            if !self.clocked {
                self.process_random?;
            }
            self.container_receiver(values.first()?, args.first()?.as_ref()?)?;
        }
        let constant = |n: u64| Expr {
            width: 64,
            signed: false,
            op: Op::Const(n.into(), BigUint::default()),
        };
        match op {
            // The evaluator holds the queue while evaluating its index or bounds.
            Size if args.is_empty() => values.push(Expr {
                width: 32,
                signed: false,
                op: Op::Container(Method::FixedSource, 0, Vec::new()),
            }),
            BitSize {
                depth,
                element_bits,
            } => {
                values.push(constant(depth.into()));
                values.push(constant(element_bits.map_or(heap::STRING_BITS, u64::from)));
            }
            ConvertElements {
                signed,
                wide_source,
                wide_target,
            } => {
                values.extend(
                    containers::conversion_parameters(
                        signed,
                        wide_source,
                        wide_target,
                        self.four_state,
                    )
                    .map(constant),
                );
            }
            Bound { depth } => values.push(constant(depth.into())),
            IndexedSlice { span, .. } => values.push(constant(span as u64)),
            Shuffle => values.push(self.random(sv::ir::SystemFunction::Urandom, &[])?),
            _ => {}
        }
        // Normalize the index argument for insertions at either end.
        if matches!(
            op,
            PushFront | PushBack | PopFront | PopBack | Sort | Rsort | Reverse | Clear
        ) {
            let signed = matches!(op, Sort | Rsort) && layout.signed;
            values.insert(
                1,
                Expr {
                    width: 64,
                    signed: false,
                    op: Op::Const(u8::from(signed).into(), BigUint::default()),
                },
            );
        }
        // A queue reorders the elements with their references. A dynamic
        // array reorders values at the referenced positions.
        if (op == Set
            || layout.kind == ContainerKind::Dynamic
                && matches!(op, Sort | Rsort | Reverse | Shuffle | SwapNext))
            && let Some(counter) = self.cell_counter()
        {
            values.push(counter.clone());
        }
        // Element reads and pops evaluate the optional third operand
        // lazily, only for a missing row or record.
        if matches!(op, Get | PopFront | PopBack) && layout.needs_element_default() {
            values.push(default_element(self, layout)?);
        }
        let (width, signed) = op.result_type(layout);
        let result = Expr {
            width,
            signed,
            op: Op::Container(
                method,
                containers::parameter(layout, self.four_state),
                values,
            ),
        };
        Some(
            if matches!(op, New | Merge)
                || layout.kind == ContainerKind::Dynamic && matches!(op, IndexedSlice { .. })
            {
                fill_null_elements(self, result, layout)?
            } else {
                result
            },
        )
    }

    pub(in crate::lowering) fn container_receiver(
        &mut self,
        mut place: &Expr,
        mut source: &SourceExpr,
    ) -> Option<()> {
        // The mutable root can be several indexed containers away.
        // Retain every index in the expression for capture at execution.
        loop {
            match &place.op {
                Op::Read(slot) => {
                    let SourceExpr::Ident(name) = source else {
                        return None;
                    };
                    self.target(name, Driver::Comb)?;
                    if !self.clocked {
                        self.calls.writes.push(*slot);
                    }
                    break;
                }
                Op::Object(method, _)
                    if matches!(**method, celox_frontend_core::direct::ObjectMethod::Load(_)) =>
                {
                    break;
                }
                Op::Container(Method::Reference, ..) => break,
                Op::Container(Method::Element { .. }, _, parts) => {
                    let SourceExpr::Call { args, .. } = source else {
                        return None;
                    };
                    source = args.first()?.as_ref()?;
                    place = parts.first()?;
                }
                Op::Checked(_, _, inner) => {
                    let SourceExpr::Call { args, .. } = source else {
                        return None;
                    };
                    source = args.get(1)?.as_ref()?;
                    place = inner;
                }
                _ => return None,
            }
        }
        Some(())
    }
}
