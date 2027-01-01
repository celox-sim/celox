//! Streaming concatenations. Each fixed-size stage gathers ranges from
//! already evaluated operands, even when the same operand supplies many bits.
use super::*;
use celox_frontend_core::direct::StreamPart;

fn gather(values: Vec<Expr>, parts: Vec<StreamPart>) -> Expr {
    if let [part] = parts.as_slice()
        && part.source == Some((0, 0))
        && !part.two_state
        && values.len() == 1
        && part.width == values[0].width
    {
        return Expr {
            signed: false,
            ..values.into_iter().next().unwrap()
        };
    }
    Expr {
        width: parts.iter().map(|p| p.width).sum(),
        signed: false,
        op: Op::Gather(parts, values),
    }
}

fn bits(lsb: usize, width: usize) -> StreamPart {
    StreamPart {
        source: Some((0, lsb)),
        width,
        two_state: false,
    }
}

impl Context<'_> {
    pub(super) fn stream(
        &mut self,
        stream: &sv::ir::Stream,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        let mut operands = Vec::with_capacity(args.len());
        let mut fields = Vec::new();
        for (i, (arg, layout)) in args.iter().zip(&stream.args).enumerate() {
            operands.push(resize(self.operand(arg.as_ref()?)?, layout.width, false));
            fields.extend(layout.source_ranges().into_iter().map(|field| StreamPart {
                source: field.lsb.map(|lsb| (i, lsb)),
                width: field.width,
                two_state: field.two_state,
            }));
        }
        let source = gather(operands, fields);
        let size = stream.stream_width();
        let width = stream.width();
        let mut blocks = stream.blocks(size);
        let mut parts = Vec::with_capacity(blocks.len());
        if stream.unpack {
            // Invert the packing permutation. A short final block still
            // starts at the low end of the packed stream.
            let mut end = source.width;
            for block in &mut blocks {
                end = end.checked_sub(block.1)?;
                *block = (block.0, end);
            }
            blocks.sort_unstable_by_key(|(start, _)| std::cmp::Reverse(*start));
            let mut high = size;
            for (start, lsb) in blocks {
                parts.push(bits(lsb, high.checked_sub(start)?));
                high = start;
            }
        } else {
            parts.extend(blocks.into_iter().map(|(lsb, n)| bits(lsb, n)));
            if width > size {
                parts.push(StreamPart {
                    source: None,
                    width: width - size,
                    two_state: true,
                });
            }
        }
        let ordered = gather(vec![source], parts);
        let mut end = width;
        let mut targets = Vec::new();
        for target in &stream.targets {
            end = end.checked_sub(target.width)?;
            targets.extend(
                target
                    .elements(target.width)
                    .into_iter()
                    .map(|(lsb, n)| bits(end + lsb, n)),
            );
        }
        Some(gather(vec![ordered], targets))
    }
}

impl Context<'_> {
    pub(super) fn heap_stream(
        &mut self,
        op: &sv::ir::StreamOp,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        use celox_frontend_core::direct::{HeapStream, ObjectMethod, StreamItem as Item};
        use celox_heap::{ops::encode, streams as heap};
        use sv::ir::{StreamItem, StreamOp, StreamSize};
        let (width, signed) = op.result_type();
        let four_state = self.four_state;
        let parameter = |layout| ff::containers::parameter(layout, four_state);
        let range = |layout, form| heap::range_parameter(parameter(layout), ff::range_form(form));
        let mut operands = args.iter();
        let mut next = || operands.next()?.as_ref();
        let mut values = Vec::with_capacity(args.len());
        let method = if let StreamOp::Pack(pack) = op {
            let mut items = Vec::with_capacity(pack.items.len());
            for item in &pack.items {
                let arg = next()?;
                match item {
                    StreamItem::Bits(bits) => {
                        let value = resize(self.operand(arg)?, bits.width, false);
                        let fields = bits
                            .source_ranges()
                            .into_iter()
                            .map(|f| StreamPart {
                                source: f.lsb.map(|lsb| (0, lsb)),
                                width: f.width,
                                two_state: f.two_state || !four_state,
                            })
                            .collect();
                        values.push(gather(vec![value], fields));
                        items.push(Item::Bits);
                    }
                    StreamItem::String => {
                        values.push(self.string_value(arg)?);
                        items.push(Item::Append(heap::STRING));
                    }
                    StreamItem::Stream => {
                        values.push(self.expr(arg, Some(32))?);
                        items.push(Item::Append(heap::APPEND));
                    }
                    StreamItem::WideContainer {
                        width,
                        four_state: logic,
                    } => {
                        values.push(self.expr(arg, Some(32))?);
                        items.push(Item::Append(encode(
                            heap::WIDE_CONTAINER,
                            heap::wide_parameter(*width, *logic && four_state),
                        )));
                    }
                    StreamItem::Container {
                        layout,
                        range: selection,
                    } => {
                        values.push(self.expr(arg, Some(32))?);
                        if let Some(form) = selection {
                            values.push(self.expr(next()?, Some(32))?);
                            values.push(self.expr(next()?, Some(32))?);
                            items.push(Item::Range(encode(heap::CONTAINER, range(layout, *form))));
                        } else {
                            items.push(Item::Append(encode(heap::CONTAINER, parameter(layout))));
                        }
                    }
                }
            }
            let mut finish = Vec::new();
            if let Some(limit) = pack.limit {
                finish.push(encode(heap::TRUNCATE, limit as u64));
            }
            if let Some(slice) = pack.slice {
                finish.push(encode(
                    if pack.unorder {
                        heap::UNORDER
                    } else {
                        heap::REORDER
                    },
                    slice as u64,
                ));
            }
            HeapStream::Pack { items, finish }
        } else {
            values.push(self.expr(next()?, Some(32))?);
            match op {
                StreamOp::CheckElements(width) => HeapStream::Take {
                    opcode: encode(
                        heap::CHECK,
                        heap::check_parameter(u64::from(*width), heap::WHOLE_ELEMENTS),
                    ),
                    reserve: 0,
                    free: false,
                },
                StreamOp::ToBits { width, size } => {
                    let check = match size {
                        StreamSize::Fits => heap::FITS,
                        StreamSize::Cast => heap::CAST,
                        StreamSize::Assignment => heap::ASSIGNMENT,
                    };
                    HeapStream::Peek {
                        width: *width,
                        check: Some(heap::check_parameter(*width as u64, check)),
                    }
                }
                StreamOp::Peek(width) => {
                    values.push(self.expr(next()?, Some(64))?);
                    HeapStream::Peek {
                        width: *width,
                        check: None,
                    }
                }
                StreamOp::TakeRange(layout, form) => {
                    for _ in 0..3 {
                        values.push(self.expr(next()?, Some(32))?);
                    }
                    HeapStream::TakeRange(encode(heap::TAKE_RANGE, range(layout, *form)))
                }
                StreamOp::ToWideContainer {
                    layout,
                    width,
                    four_state: logic,
                } => HeapStream::Take {
                    opcode: encode(heap::TO_WIDE_CONTAINER, parameter(layout)),
                    reserve: heap::wide_destination(*width, *logic, four_state),
                    free: false,
                },
                StreamOp::ToContainer(layout) | StreamOp::TakeRest { layout, .. } => {
                    let reserve = match op {
                        StreamOp::TakeRest { reserve, .. } => Some(*reserve),
                        _ => None,
                    };
                    HeapStream::Take {
                        opcode: encode(heap::TAKE_REST, parameter(layout)),
                        reserve: reserve.unwrap_or_default() as u64,
                        free: reserve.is_none(),
                    }
                }
                StreamOp::ToString | StreamOp::TakeString { .. } => {
                    let reserve = match op {
                        StreamOp::TakeString { reserve } => Some(*reserve),
                        _ => None,
                    };
                    HeapStream::Take {
                        opcode: heap::TAKE_STRING,
                        reserve: reserve.unwrap_or_default() as u64,
                        free: reserve.is_none(),
                    }
                }
                StreamOp::Skip(count) => HeapStream::Take {
                    opcode: heap::SKIP,
                    reserve: *count as u64,
                    free: false,
                },
                StreamOp::Free => HeapStream::Take {
                    opcode: heap::FREE,
                    reserve: 0,
                    free: false,
                },
                StreamOp::Pack(_) => unreachable!(),
            }
        };
        if operands.next().is_some() {
            return None;
        }
        Some(Expr {
            width,
            signed,
            op: Op::Object(Box::new(ObjectMethod::Stream(method)), values),
        })
    }
}
