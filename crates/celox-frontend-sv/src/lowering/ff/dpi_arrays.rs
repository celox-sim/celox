//! DPI-C array arguments (IEEE 1800-2023 H.7.6, H.12). A sized array
//! points directly at its C representation. An open one has an additional
//! header used by the query and element functions in dpi/sources/svdpi.c.
use super::*;
use celox_heap::ops;
use sv::ir::{ConstExpr, DpiArgument, DpiField, DpiStructure, DpiType, Expr, LValue};

// Celox numbers slots from the left bound. C places the lowest
// numerical index first, including in descending dimensions.
fn array_offset(bounds: &[(i32, i32)], mut stride: usize, mut slot: usize) -> usize {
    let mut offset = 0;
    for &(left, right) in bounds.iter().rev() {
        let n = left.abs_diff(right) as usize + 1;
        let index = slot % n;
        offset += stride * if left > right { n - 1 - index } else { index };
        slot /= n;
        stride *= n;
    }
    offset
}

/// Peel the implicit conversion of a two-state member in a four-state
/// record only when inspecting its storage. The read still needs it.
fn array_storage(mut value: &Expr) -> &Expr {
    while let Expr::Resize { expr, .. }
    | Expr::Unary {
        op: sv::ir::UnaryOp::ToTwoState,
        expr,
    } = value
    {
        value = expr;
    }
    value
}

/// A reversed slice is a single block permutation inside the wrapper
/// for an anonymous array. The selected storage supplies its bounds.
pub(in crate::lowering) fn reversed_slice(actual: &Expr) -> Option<(&sv::ir::Stream, &Expr)> {
    use sv::ir::{Callee, StreamArg};
    let Expr::Concat(parts) = actual else {
        return None;
    };
    let [
        Expr::Call {
            callee: Callee::Stream(stream),
            args,
            ..
        },
    ] = parts.as_slice()
    else {
        return None;
    };
    let [Some(value)] = args.as_slice() else {
        return None;
    };
    let element = stream.slice?;
    let width = stream.width();
    (matches!(array_storage(value), Expr::Select { .. })
        && !stream.unpack
        && element > 0
        && width.is_multiple_of(element)
        && stream.args == [StreamArg::packed(width)]
        && stream.targets == stream.args)
        .then_some((stream, value))
}

fn permute_slice(stream: &sv::ir::Stream, value: Expr) -> Expr {
    Expr::Call {
        callee: sv::ir::Callee::Stream(Box::new(stream.clone())),
        args: vec![Some(value)],
        arg_order: Vec::new(),
    }
}

/// A subroutine assigns the returned value to the selected
/// storage. Reversing complete elements is its own inverse, so apply
/// the same permutation on the way back.
pub(in crate::lowering) fn slice_output(actual: &Expr, value: Expr) -> (&Expr, Expr) {
    if let Some((stream, selected)) = reversed_slice(actual) {
        (selected, permute_slice(stream, value))
    } else {
        (actual, value)
    }
}

/// Both slices and string arrays can have an aggregate wrapper. Loading
/// a whole field retains its bounds even if the field holds one string.
pub(super) fn array_payload(actual: &Expr) -> (&Expr, bool) {
    if let Some((_, value)) = reversed_slice(actual) {
        return (value, true);
    }
    if let Expr::Concat(parts) = actual
        && let [value] = parts.as_slice()
    {
        let field = matches!(value, Expr::Call {
            callee: sv::ir::Callee::Object(op), ..
        } if matches!(&**op, sv::ir::ObjectOp::Load(_)));
        (value, !field)
    } else {
        (actual, false)
    }
}

/// A row keeps the trailing dimensions of its declaration. A slice
/// renumbers only its outermost remaining dimension from zero.
fn array_bounds(
    declared: &[(i128, i128)],
    width: usize,
    selected: usize,
    rank: usize,
    slice: bool,
) -> Result<Vec<(i128, i128)>, sv::AnalyzerError> {
    let start = declared
        .len()
        .checked_sub(rank)
        .ok_or_else(|| unsupported("DPI-C array rank"))?;
    let mut bounds = declared[start..].to_vec();
    if slice {
        let stride = declared[..=start]
            .iter()
            .try_fold(width, |width, &(left, right)| {
                let count = usize::try_from(left.abs_diff(right)).ok()?.checked_add(1)?;
                width.is_multiple_of(count).then(|| width / count)
            })
            .ok_or_else(|| unsupported("DPI-C array slice bounds"))?;
        if stride == 0 || selected == 0 || !selected.is_multiple_of(stride) {
            return Err(unsupported("DPI-C array slice width"));
        }
        bounds[0] = (0, (selected / stride - 1) as i128);
    }
    Ok(bounds)
}

/// Copy-out reloads the captured sequence. Queue ranges are clipped
/// (7.10.1). Dynamic array slices retain all their indices (7.4.5).
pub(super) struct SequenceSlice {
    sequence: Expr,
    write_parameter: u64,
    start: Expr,
    selected: Expr,
}

pub(super) struct Array<'a> {
    formal: &'a DpiArgument,
    pub(super) target: LValue,
    element: DpiType,
    bounds: Vec<(i32, i32)>,
    open: bool,
    count: usize,
    inputs: Vec<Expr>,
    sequence: Option<(Expr, u64)>,
    /// Restore this queue layout after the fixed-size C output is filled.
    output_bound: Option<(u64, u32)>,
    descriptor: Vec<u64>,
}

impl Array<'_> {
    fn stride(&self) -> usize {
        self.formal
            .structure()
            .map_or_else(|| self.element.c_bytes(), |s| s.bytes)
    }

    pub(super) fn dynamic(&self) -> bool {
        self.sequence.is_some()
    }

    fn header(&self) -> usize {
        if self.open {
            4 + 2 * self.bounds.len()
        } else {
            0
        }
    }

    pub(super) fn words(&self) -> usize {
        if self.dynamic() {
            return 1 + self.descriptor.len();
        }
        self.header() + (self.count * self.stride()).div_ceil(8)
    }

    fn byte_offset(&self, word: usize, slot: usize) -> usize {
        8 * (word + self.header()) + array_offset(&self.bounds, self.stride(), slot)
    }
}

/// Bit position in this SV field and byte offset in its C structure.
/// A record keeps the entire array in one field, even when successive
/// elements share a byte. C gives each element its own storage.
fn field_elements<'a>(
    field: &'a DpiField,
    arrays: &'a [sv::ir::DpiRecordArray],
) -> impl Iterator<Item = (usize, usize)> + 'a {
    let size = |bounds: &[(i32, i32)]| {
        bounds
            .iter()
            .map(|(l, r)| l.abs_diff(*r) as usize + 1)
            .product::<usize>()
    };
    let rank = arrays.iter().map(|array| array.rank).sum();
    let (outer, leaf) = field.bounds.split_at(rank);
    let count = size(leaf);
    (0..size(&field.bounds)).map(move |index| {
        let slot = index % count;
        let mut bit = slot * field.ty.width();
        let mut byte = field.byte_offset + array_offset(leaf, field.ty.c_bytes(), slot);
        let mut index = index / count;
        let mut end = outer.len();
        for array in arrays {
            let bounds = &outer[end - array.rank..end];
            let n = size(bounds);
            bit += array.member_bit + (index % n) * array.bits;
            byte += array_offset(bounds, array.bytes, index % n);
            index /= n;
            end -= array.rank;
        }
        (bit, byte)
    })
}

/// Relate bit ranges in the flat SV structure to C byte offsets.
fn fields<'a>(
    layout: &'a DpiStructure,
    formal: &'a DpiArgument,
) -> impl Iterator<Item = (DpiType, usize, usize)> + 'a {
    layout.fields.iter().enumerate().flat_map(|(i, field)| {
        field_elements(field, formal.record_arrays(i))
            .map(move |(bit, byte)| (field.ty, field.bit_offset + bit, byte))
    })
}

pub(super) struct SequenceCopy {
    pub id: SourceVarId,
    pub name: String,
    pub output: Expr,
}

// The C adapter uses the declared ranges. Assignment and floating-point
// conversion need the dimensions too, including for a one-element row.
fn set_array_bounds(
    var: &mut SvVariable,
    bounds: Vec<(i128, i128)>,
) -> Result<(), sv::AnalyzerError> {
    var.array_dims = bounds
        .iter()
        .map(|&(left, right)| usize::try_from(left.abs_diff(right)).ok()?.checked_add(1))
        .collect::<Option<_>>()
        .ok_or_else(|| unsupported("DPI-C array dimension"))?;
    var.unpacked_ranges = bounds;
    Ok(())
}

impl<'m> Ff<'_, 'm> {
    /// The DPI adapter forwards the element type by reference to preserve
    /// the actual bounds. Ordinary refs require equivalent types and cannot
    /// bind an element to a container. An inout DPI call needs its own value
    /// even if a callback resizes the original before copy-out (7.7, 13.5).
    pub(super) fn dpi_sequence_copy(
        &mut self,
        param: &sv::ir::SubroutineParam,
        actual: &str,
    ) -> Result<Option<SequenceCopy>, sv::AnalyzerError> {
        if !param.direction.is_written() || param.r#type.container().is_some() {
            return Ok(None);
        }
        let Some(target) = self.m.id(actual) else {
            return Ok(None);
        };
        let Some(&sequence) = self.m.dpi_sequence_layouts.get(&self.m.declared(target)) else {
            return Ok(None);
        };
        let DpiSequence::Declared { ty, .. } = sequence else {
            return Ok(None);
        };
        let (id, name) = self.call_result_temp(target);
        self.m.dpi_sequence_layouts.insert(id, sequence);
        let value = |name: &str| {
            let value = Expr::Ident(name.to_owned());
            if ty.contains_element_references() {
                value.container_value()
            } else {
                value
            }
        };
        self.assign(&LValue::Ident(name.clone()), &value(actual))?;
        Ok(Some(SequenceCopy {
            id,
            output: value(&name),
            name,
        }))
    }

    pub(super) fn store_dpi_element(
        &mut self,
        offset: usize,
        ty: DpiType,
        formal: &DpiArgument,
        input: &Expr,
    ) -> Result<(), sv::AnalyzerError> {
        let Some(layout) = formal.structure() else {
            return self.store_area(offset, ty, input);
        };
        for (member, bit, byte) in fields(layout, formal) {
            let slice = Expr::Select {
                expr: Box::new(input.clone()),
                msb: ConstExpr::Literal((bit + member.width() - 1).to_string()),
                lsb: ConstExpr::Literal(bit.to_string()),
                signed: member.is_signed(),
            };
            self.store_area(offset + byte, member, &slice)?;
        }
        Ok(())
    }

    pub(super) fn load_dpi_element(
        &mut self,
        offset: usize,
        ty: DpiType,
        formal: &DpiArgument,
    ) -> Result<String, sv::AnalyzerError> {
        let Some(layout) = formal.structure() else {
            return Ok(self.load_area(offset, ty));
        };
        // A single scalar member has a scalar assignment target. Keep its
        // type so assignment preserves real payloads and string handles.
        if let [field] = layout.fields.as_slice()
            && field.bounds.is_empty()
        {
            return Ok(self.load_area(offset, field.ty));
        }
        let (temp, name) = self.m.temp(
            "dpi_structure",
            ty.width(),
            false,
            ty.is_4state() && self.m.four_state,
        );
        for (member, bit, byte) in fields(layout, formal) {
            let value = self.load_area(offset + byte, member);
            let value = self.eval(&Expr::Ident(value), Some((member.width(), false)))?;
            self.store(temp, SIROffset::Static(bit), member.width(), value);
        }
        Ok(name)
    }

    /// An array assignment pattern can name several different properties
    /// or queue elements. Capture each address before the import, without
    /// evaluating the expression again to obtain the copy-in data (13.5).
    fn capture_dpi_pattern(
        &mut self,
        actual: &Expr,
    ) -> Result<(SystemActual, Expr, Vec<Expr>), sv::AnalyzerError> {
        use sv::ir::UnaryOp;
        if !matches!(
            actual,
            Expr::Concat(_)
                | Expr::Resize { .. }
                | Expr::Unary {
                    op: UnaryOp::ToTwoState,
                    ..
                }
        ) || lvalue_from_expr(actual).is_some()
        {
            return self.capture_system_actual(actual);
        }
        // Pattern operands carry assignment conversions. Their widths
        // have been checked against the selected element. Keep the
        // conversions on the read, and capture the place underneath.
        let mut read = actual.clone();
        let mut pending = vec![(&mut read, false)];
        let mut elements = Vec::new();
        let mut guards = Vec::new();
        let mut parts = Vec::new();
        while let Some((item, two_state)) = pending.pop() {
            match item {
                Expr::Concat(inner) => {
                    pending.extend(inner.iter_mut().rev().map(|part| (part, two_state)))
                }
                Expr::Resize { expr, .. } => pending.push((expr, two_state)),
                Expr::Unary {
                    op: UnaryOp::ToTwoState,
                    expr,
                } => pending.push((expr, true)),
                _ => {
                    let (mut target, value, checks) = self.capture_system_actual(item)?;
                    target.two_state |= two_state;
                    parts.extend_from_slice(&target.parts);
                    elements.push(target);
                    *item = value;
                    guards.extend(checks);
                }
            }
        }
        let mut target = SystemActual::variables(parts);
        target.elements = elements.into_boxed_slice();
        Ok((target, read, guards))
    }

    /// Capture an array selection before a later argument or an exported
    /// callback can change its index (13.5).
    pub(super) fn capture_dpi_array_actual(
        &mut self,
        actual: &Expr,
    ) -> Result<(SystemActual, Expr, Vec<Expr>), sv::AnalyzerError> {
        if let Expr::Call {
            callee: sv::ir::Callee::Object(op),
            args,
            ..
        } = actual
            && let sv::ir::ObjectOp::Container {
                op:
                    slice_op @ (sv::ir::ContainerOp::Slice | sv::ir::ContainerOp::IndexedSlice { .. }),
                ..
            } = op.as_ref()
            && let [Some(base), Some(lo), ..] = args.as_slice()
        {
            use celox_design::ValueKind;
            let (mut target, sequence, guards) = self.capture_system_actual(base)?;
            // Evaluate the sequence and then its bounds exactly once.
            // Keep the original location for a fresh read after any wait.
            let handle = self.heap_operand(&sequence, None, Some(ValueKind::ObjRef))?;
            let mut lo = lo.clone();
            containers::bind_queue_size(&mut lo, &handle);
            let start = self.heap_operand(&lo, None, None)?;
            let write_parameter = match slice_op {
                sv::ir::ContainerOp::IndexedSlice { span, reverse } if *span < 0 => {
                    let offset = span.unsigned_abs() - 1;
                    if *reverse {
                        offset | celox_heap::containers::REVERSE_SLICE_ORDER
                    } else {
                        offset
                    }
                }
                _ => 0,
            };
            let mut args = args.clone();
            args[0] = Some(handle);
            args[1] = Some(start.clone());
            let slice = Expr::Call {
                callee: sv::ir::Callee::Object(op.clone()),
                args,
                arg_order: Vec::new(),
            };
            let selected = self.heap_operand(&slice, None, Some(ValueKind::ObjRef))?;
            target.sequence_slice = Some(Box::new(SequenceSlice {
                sequence,
                write_parameter,
                start,
                selected: selected.clone(),
            }));
            return Ok((target, selected, guards));
        }
        if let Expr::Call {
            callee: sv::ir::Callee::Object(op),
            args,
            ..
        } = actual
            && matches!(op.as_ref(), sv::ir::ObjectOp::DpiArrayValue { .. })
            && let [Some(parts)] = args.as_slice()
        {
            // Capture each destination before entering C. The typed pattern's
            // ranges belong to the read, even if it has only one element.
            let (target, read, guards) = self.capture_dpi_pattern(parts)?;
            let read = Expr::Call {
                callee: sv::ir::Callee::Object(op.clone()),
                args: vec![Some(read)],
                arg_order: Vec::new(),
            };
            return Ok((target, read, guards));
        }
        if let Some((stream, value)) = reversed_slice(actual) {
            let (target, read, guards) =
                self.capture_dpi_array_actual(&Expr::Concat(vec![value.clone()]))?;
            return Ok((target, permute_slice(stream, read), guards));
        }
        let (source, slice) = array_payload(actual);
        if let Some((storage, array)) = sv::ir::RecordArray::from_fixed(source) {
            // Capture the location now, then reload the current row to
            // preserve unselected elements changed by an exported callback.
            let width = array.width();
            let (mut target, read, guards) =
                if let Some(record) = PropertyRecord::from_expansion((storage, array)) {
                    self.capture_record_property(record)?
                } else {
                    self.capture_system_actual(source)?
                };
            let [LValue::Ident(name)] = target.parts.as_slice() else {
                unreachable!()
            };
            target.parts[0] = LValue::Select {
                name: name.clone(),
                msb: ConstExpr::Literal((width - 1).to_string()),
                lsb: ConstExpr::Literal("0".into()),
                array_slice_width: None,
                array_slice_reversed: false,
                window: None,
            };
            return Ok((target, read, guards));
        }
        let Expr::Select { expr, signed, .. } = source else {
            return self.capture_dpi_pattern(actual);
        };
        // Ordinary output arguments use the same array target. A DPI
        // call additionally captures its position before entering C.
        if let Some(target) = floating::array_target(source, self.m.variables, self.m.name_to_id) {
            let target = self.hoist_lvalue(&target)?;
            let target = self.freeze_lvalue(target)?;
            let LValue::Select { msb, lsb, .. } = &target else {
                unreachable!()
            };
            let read = Expr::Select {
                expr: expr.clone(),
                msb: msb.clone(),
                lsb: lsb.clone(),
                signed: *signed,
            };
            return Ok((SystemActual::variables(vec![target]), read, Vec::new()));
        }
        // A flat property is already a single field. Real array rows
        // wrap that field to keep its stored bits instead of a scalar.
        if row_place(source).is_some()
            || matches!(&**expr, Expr::Call {
                callee: sv::ir::Callee::Object(op), ..
            } if matches!(op.as_ref(), sv::ir::ObjectOp::Load(field) if !field.nullable))
        {
            return self.capture_system_actual(source);
        }
        // A fixed array carries its complete layout even in an
        // ordinary task, where DPI declarations may be absent.
        if let Some((_, array)) = sv::ir::RecordArray::from_fixed(array_payload(expr).0) {
            return self.capture_dpi_member_actual(source, array.width(), &[]);
        }
        // An indexed slice carries its enclosing row as an inner select.
        // Keep the row when freezing the slice so both read and write clip to it.
        if slice && matches!(&**expr, Expr::Select { .. }) {
            let width = self
                .m
                .comparison_width(expr, expr)
                .ok_or_else(|| unsupported("DPI-C array row width"))?;
            return self.capture_dpi_member_actual(source, width, &[]);
        }
        // Capture the enclosing record before the row index. A write to
        // an invalid row must stay within this member's clipping window.
        let Some((_, width)) = self.dpi_member_layout(expr) else {
            return self.capture_system_actual(actual);
        };
        self.capture_dpi_member_actual(source, width, &[])
    }

    /// The inner selection is relative to the field. Capture its outer
    /// element once and use the field within that element for any checks.
    pub(super) fn capture_dpi_member_actual(
        &mut self,
        source: &Expr,
        width: usize,
        checks: &[Expr],
    ) -> Result<(SystemActual, Expr, Vec<Expr>), sv::AnalyzerError> {
        let Expr::Select {
            expr,
            msb,
            lsb,
            signed,
        } = source
        else {
            unreachable!()
        };
        // A row inside an array of records has two enclosing selections.
        // Capture them from the outside in, once per index expression.
        let (mut target, member, guards) = self.capture_dpi_array_actual(expr)?;
        let [
            LValue::Select {
                name,
                lsb: base,
                msb: top,
                array_slice_width,
                window: parent,
                ..
            },
        ] = target.parts.as_slice()
        else {
            return Err(unsupported("DPI-C record member target"));
        };
        if !checks.is_empty() {
            let place = target
                .place
                .as_mut()
                .ok_or_else(|| unsupported("DPI-C checked record member"))?;
            let field = Expr::Select {
                expr: Box::new(Expr::Ident(name.clone())),
                msb: top.clone(),
                lsb: base.clone(),
                signed: false,
            };
            for guard in checks {
                place.guards.push(
                    guard
                        .substitute(sv::ir::PLACE_VALUE, &field)
                        .ok_or_else(|| unsupported("DPI-C checked field"))?,
                );
            }
        }
        let relative = LValue::Select {
            name: name.clone(),
            msb: msb.clone(),
            lsb: lsb.clone(),
            array_slice_width: None,
            array_slice_reversed: false,
            window: None,
        };
        let relative = self.hoist_lvalue(&relative)?;
        let LValue::Select { msb, lsb, .. } = self.freeze_lvalue(relative)? else {
            unreachable!()
        };
        // Moving the clipping window into a nested field must not make
        // an invalid outer index point into the parent's next sibling.
        let mut start = base.clone();
        if let Some(parent) = parent {
            use sv::ir::BinaryOp;
            let binary = |left, op, right| ConstExpr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
            let bound = |bit: u32| {
                let value = ConstExpr::Literal(bit.to_string());
                match &parent.at {
                    Some(at) => binary((**at).clone(), BinaryOp::Add, value),
                    None => value,
                }
            };
            let valid = binary(
                binary(base.clone(), BinaryOp::Ge, bound(parent.lsb)),
                BinaryOp::LogicAnd,
                binary(top.clone(), BinaryOp::Le, bound(parent.msb)),
            );
            let variable = self
                .m
                .id(name)
                .ok_or_else(|| unsupported("DPI-C member variable"))?;
            start = ConstExpr::Mux {
                condition: Box::new(binary(
                    valid,
                    BinaryOp::EqCase,
                    ConstExpr::Literal("1'b1".into()),
                )),
                then_expr: Box::new(start),
                else_expr: Box::new(ConstExpr::Literal(self.m.var(variable).width.to_string())),
            };
        }
        let absolute = |bound: &ConstExpr| ConstExpr::Binary {
            left: Box::new(start.clone()),
            op: sv::ir::BinaryOp::Add,
            right: Box::new(bound.clone()),
        };
        target.parts[0] = LValue::Select {
            name: name.clone(),
            msb: absolute(&msb),
            lsb: absolute(&lsb),
            // Keep the row's array marker. A one-element real slice
            // copies IEEE bits even though its width matches a scalar.
            array_slice_width: array_slice_width.clone(),
            array_slice_reversed: false,
            window: Some(sv::ir::SelectWindow {
                lsb: 0,
                msb: u32::try_from(width - 1)
                    .map_err(|_| unsupported("DPI-C record member width"))?,
                at: Some(Box::new(start)),
            }),
        };
        let read = Expr::Select {
            expr: Box::new(member),
            msb,
            lsb,
            signed: *signed,
        };
        Ok((target, read, guards))
    }

    /// Follow the original declaration before capture replaces an array
    /// or the object holding it by a temporary. Each container get steps
    /// into a separate heap sequence, unlike indexing a flat SV array.
    pub(super) fn dpi_array_source(
        &self,
        mut source: &Expr,
    ) -> Result<(Option<SourceVarId>, Option<&'m sv::ast::Type>), sv::AnalyzerError> {
        use sv::ir::{Callee, ContainerOp, ObjectOp};
        if let Some((_, value)) = reversed_slice(source) {
            source = value;
        }
        let mut levels = 0;
        let (id, property) = loop {
            match source {
                Expr::Ident(name) => break (self.m.id(name), None),
                Expr::Select { expr, .. } | Expr::Resize { expr, .. } => source = expr,
                Expr::Concat(parts) if parts.len() == 1 => source = &parts[0],
                Expr::Mux {
                    then_expr,
                    else_expr,
                    ..
                } => {
                    // A flat array or a pattern can be converted to the
                    // other arm's fixed sequence. The literal contains
                    // elements, but the declaration supplies its bounds.
                    source = if matches!(&**then_expr, Expr::Call {
                        callee: Callee::Object(op), ..
                    } if matches!(op.as_ref(), ObjectOp::Container {
                        op: ContainerOp::Literal, ..
                    })) {
                        else_expr
                    } else {
                        then_expr
                    };
                }
                Expr::Call {
                    callee: Callee::Subroutine(name),
                    ..
                } => {
                    let id = self
                        .m
                        .subroutines
                        .resolve(name)
                        .and_then(|(_, sub)| sub.return_var.as_deref())
                        .and_then(|name| self.m.id(name));
                    break (id, None);
                }
                Expr::Call {
                    callee: Callee::Object(op),
                    args,
                    ..
                } => match (&**op, args.as_slice()) {
                    (ObjectOp::Load(field), _) => {
                        let ty = self
                            .m
                            .dpi_properties
                            .get(field)
                            .ok_or_else(|| unsupported("DPI-C array property layout"))?;
                        break (None, Some(ty));
                    }
                    (
                        ObjectOp::Container {
                            // Each conditional arm is converted to the
                            // receiving sequence before the merge. The
                            // converted value still has the element type
                            // and dimensions of the selected variable.
                            op:
                                ContainerOp::Slice
                                | ContainerOp::IndexedSlice { .. }
                                | ContainerOp::Conditional
                                | ContainerOp::Convert
                                | ContainerOp::Bound { .. },
                            ..
                        },
                        [Some(base), ..],
                    ) => source = base,
                    (
                        ObjectOp::Container {
                            op: ContainerOp::Get | ContainerOp::RefValue,
                            ..
                        },
                        [Some(base), ..],
                    ) => {
                        levels += 1;
                        source = base;
                    }
                    _ => break (None, None),
                },
                _ => break (None, None),
            }
        };
        let layout = property.copied().or_else(|| {
            match *self.m.dpi_sequence_layouts.get(&self.m.declared(id?))? {
                DpiSequence::Declared { ty, .. } => Some(ty),
                DpiSequence::Computed { .. } => None,
            }
        });
        // An associative index can select a fixed row. Its key is
        // part of the address, not a dimension of the DPI argument.
        let layout =
            layout.and_then(|ty| (0..levels).try_fold(ty, |ty, _| ty.container_element_type()));
        Ok((id, layout))
    }

    /// An array member may be loaded as a field, or selected from the
    /// flattened value of a container element for a writable argument.
    /// Recover the declaration from the receiver, since distinct records
    /// can have the same field offset and width but different bounds.
    fn dpi_member_layout(&self, expr: &Expr) -> Option<(sv::ast::Type, usize)> {
        let (expr, _) = array_payload(array_storage(expr));
        if let Some((storage, array)) = sv::ir::RecordArray::from_fixed(expr) {
            let ty = self
                .dpi_array_source(storage)
                .ok()?
                .1?
                .fixed_sequence_type()?;
            return Some((ty, array.width()));
        }
        use sv::ir::{Callee, ContainerOp, ObjectOp};
        fn object(value: &Expr) -> Option<(&ObjectOp, &[Option<Expr>])> {
            match value {
                Expr::Call {
                    callee: Callee::Object(op),
                    args,
                    ..
                } => Some((op.as_ref(), args.as_slice())),
                _ => None,
            }
        }
        let get_type = |value: &Expr| self.dpi_array_source(value).ok()?.1;
        if let Some((ObjectOp::Load(field), [Some(get)])) = object(expr) {
            if !field.nullable {
                // A flat array member belongs to the class itself. A
                // container-backed property instead uses its heap layout.
                let ty = *self.m.dpi_properties.get(field)?;
                return (!ty.unpacked_ranges().is_empty())
                    .then(|| (ty.clone(), field.width as usize));
            }
            let (
                ObjectOp::Container {
                    op: ContainerOp::Get,
                    ..
                },
                [Some(base), ..],
            ) = object(get)?
            else {
                return None;
            };
            let sequence = get_type(base)?;
            let fields = &sequence.sequence_record()?.fields;
            let index = fields.iter().position(|f| f == field)?;
            let offset = fields[index + 1..].iter().map(|f| f.width as usize).sum();
            let width = field.width as usize;
            let ty = sequence
                .sequence_dimension()?
                .1
                .fixed_array_member(offset, width)?;
            return Some((ty, width));
        }
        let Expr::Select { expr, msb, lsb, .. } = expr else {
            return None;
        };
        let parent;
        let ty = match &**expr {
            Expr::Ident(name) => self.m.fixed_structure(self.m.id(name)?)?,
            Expr::Select { .. } => {
                parent = self.dpi_member_layout(expr)?.0;
                &parent
            }
            expr => match object(expr)? {
                (ObjectOp::Unbox(_), [Some(get)]) => get_type(get)?,
                (
                    ObjectOp::Container {
                        op: ContainerOp::Get,
                        ..
                    },
                    _,
                ) => get_type(expr)?,
                _ => return None,
            },
        };
        let constant = |value| {
            sv::typecheck::eval_const_expr_with_types(
                value,
                self.m.constants,
                self.m.parameter_types,
            )
        };
        let (low, width) = if let (Some(high), Some(low)) = (constant(msb), constant(lsb)) {
            (
                low,
                usize::try_from(high.abs_diff(low)).ok()?.checked_add(1)?,
            )
        } else {
            let (constants, types) = (self.m.constants, self.m.parameter_types);
            let (_, low) = split_dynamic_array_offset(lsb, constants, types)?;
            (
                low,
                runtime_select_width(msb, lsb, self.m.name_to_id, constants, types)?,
            )
        };
        Some((
            ty.fixed_array_member(usize::try_from(low).ok()?, width)?,
            width,
        ))
    }

    /// A slice can select from an intermediate row of a record field.
    /// Keep the member layout and whether to check the row separately.
    fn array_field(&self, source: &Expr, slice: bool) -> (Option<(sv::ast::Type, usize)>, bool) {
        let Expr::Select { expr, .. } = source else {
            return (None, false);
        };
        let field = self.dpi_member_layout(expr);
        if slice
            && field.is_none()
            && let Expr::Select { expr: base, .. } = &**expr
        {
            return (self.dpi_member_layout(base), true);
        }
        (field, false)
    }

    /// An invalid index of an unpacked array of records reads the
    /// declared member values (7.4.5, Table 7-1). Extend only the read.
    /// Copy-out still clips to the original row after any callback.
    pub(super) fn record_array_read(
        &mut self,
        actual: &Expr,
        read: &mut Expr,
    ) -> Result<(), sv::AnalyzerError> {
        let (source, slice) = array_payload(actual);
        if !matches!(source, Expr::Select { .. }) {
            return Ok(());
        }
        let (member, row) = self.array_field(source, slice);
        let ty = member.as_ref().map(|(ty, _)| ty).or_else(|| {
            let (id, _) = self.dpi_array_source(source).ok()?;
            self.m.fixed_structure(id?)
        });
        let Some((stride, initial)) = ty.and_then(sv::ast::Type::record_element_default) else {
            return Ok(());
        };
        let mut select = read;
        if let Expr::Concat(parts) = select {
            let [part] = parts.as_mut_slice() else {
                return Ok(());
            };
            select = part;
        }
        if let Expr::Call {
            callee: sv::ir::Callee::Stream(_),
            args,
            ..
        } = select
        {
            let [Some(part)] = args.as_mut_slice() else {
                return Ok(());
            };
            select = part;
        }
        // Use the captured indices for an inout. An input may still
        // have calls in its bounds. Evaluate these exactly once.
        if self.m.calls(select) {
            *select = self.hoist(select)?;
        }
        if row && let Expr::Select { expr, .. } = select {
            self.pad_record_selection(expr, stride, &initial);
        }
        self.pad_record_selection(select, stride, &initial);
        Ok(())
    }

    fn pad_record_selection(&self, select: &mut Expr, stride: usize, initial: &str) {
        use sv::ir::BinaryOp;
        let Some(width) = self.m.comparison_width(select, select) else {
            return;
        };
        let Expr::Select { expr, msb, lsb, .. } = select else {
            return;
        };
        let Some(bits) = self.m.comparison_width(expr, expr) else {
            return;
        };
        if let Some(pos) =
            sv::typecheck::eval_const_expr_with_types(lsb, self.m.constants, self.m.parameter_types)
            && pos >= 0
            && pos <= bits as i128 - width as i128
        {
            return;
        }
        if width == 0 || !width.is_multiple_of(stride) {
            return;
        }
        let binary = |left, op, right| ConstExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        };
        let literal = |n: usize| ConstExpr::Literal(n.to_string());
        // The analyzer uses the first bit beyond the row for a miss.
        // A partial overlap can miss at most one result width on either
        // side. An unknown index must also read a full default row.
        let fill = Expr::RepeatConcat {
            count: literal(width / stride),
            parts: vec![Expr::Literal(initial.into())],
        };
        let value = std::mem::replace(&mut **expr, Expr::Concat(Vec::new()));
        **expr = Expr::Concat(vec![fill.clone(), value, fill]);
        let start = binary(lsb.clone(), BinaryOp::Add, literal(width));
        *lsb = if self.m.four_state {
            let valid = binary(start.clone(), BinaryOp::Le, literal(bits + width));
            ConstExpr::Mux {
                condition: Box::new(binary(
                    valid,
                    BinaryOp::EqCase,
                    ConstExpr::Literal("1'b1".into()),
                )),
                then_expr: Box::new(start),
                else_expr: Box::new(literal(0)),
            }
        } else {
            start
        };
        *msb = binary(lsb.clone(), BinaryOp::Add, literal(width - 1));
    }

    /// Keep the unpacked dimensions of a row or function result while
    /// evaluating the expression exactly once. Open formals use the
    /// actual bounds and sized formals map the positions to their own
    /// bounds (IEEE 1800-2023 7.7, 35.5.6.1).
    pub(super) fn selected_dpi_array_value(
        &mut self,
        rank: usize,
        actual: &Expr,
        read: &Expr,
        sized_formal: Option<SourceVarId>,
    ) -> Result<Expr, sv::AnalyzerError> {
        use celox_design::ValueKind;
        if rank == 0 {
            // The C range of an unsized packed expression uses its own width.
            return self.heap_operand(read, None, None);
        }
        if let Expr::Call {
            callee: sv::ir::Callee::Object(op),
            args,
            ..
        } = read
            && let sv::ir::ObjectOp::DpiArrayValue {
                bounds, strings, ..
            } = &**op
        {
            if let [
                Some(input),
                Some(Expr::Literal(width)),
                Some(Expr::Literal(logic)),
            ] = args.as_slice()
            {
                let width = width
                    .parse()
                    .map_err(|_| unsupported("DPI-C computed sequence width"))?;
                let four_state = match logic.as_str() {
                    "0" => false,
                    "1" => true,
                    _ => return Err(unsupported("DPI-C computed sequence state")),
                };
                let (id, name, value) =
                    self.prepare_heap_operand(input, None, Some(ValueKind::ObjRef))?;
                self.m
                    .dpi_sequence_layouts
                    .insert(id, DpiSequence::Computed { width, four_state });
                self.store_dpi_array_value(id, value);
                return Ok(Expr::Ident(name));
            }
            let [Some(input)] = args.as_slice() else {
                return Err(unsupported("DPI-C computed array shape"));
            };
            let kind = if *strings {
                ValueKind::StrRef
            } else {
                ValueKind::Bits
            };
            let (id, name, value) = self.prepare_heap_operand(input, None, Some(kind))?;
            set_array_bounds(self.m.variables.get_mut(&id).unwrap(), bounds.clone())?;
            self.store_dpi_array_value(id, value);
            return Ok(Expr::Ident(name));
        }
        let (source, slice) = array_payload(actual);
        let (field, _) = self.array_field(source, slice);
        // If selecting a field inside an array of records, prefer its
        // own dimensions over those of the array containing the records.
        let layout = if slice {
            field.or_else(|| self.dpi_member_layout(source))
        } else {
            self.dpi_member_layout(source).or(field)
        };
        if let Some((ty, width)) = layout {
            let bound = |expr| {
                sv::typecheck::eval_const_expr_with_types(
                    expr,
                    self.m.constants,
                    self.m.parameter_types,
                )
            };
            let bounds = ty
                .unpacked_ranges()
                .iter()
                .map(|range| Some((bound(range.left())?, bound(range.right())?)))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| unsupported("DPI-C record array bounds"))?;
            let kind = if ty.kind() == sv::ast::TypeKind::String {
                ValueKind::StrRef
            } else {
                ValueKind::Bits
            };
            let (id, name, value) = self.prepare_heap_operand(read, None, Some(kind))?;
            let bounds = array_bounds(&bounds, width, self.m.var(id).width, rank, slice)?;
            set_array_bounds(self.m.variables.get_mut(&id).unwrap(), bounds)?;
            self.store_dpi_array_value(id, value);
            return Ok(Expr::Ident(name));
        }
        let (id, layout) = self.dpi_array_source(source)?;
        // A container get can end at a flat record. Its selected field is
        // an SV value, even though the enclosing queue has a heap handle.
        let layout = layout.filter(|ty| ty.sequence_dimension().is_some());
        let id = sized_formal.or(id);
        let kind = if layout.is_some() {
            Some(ValueKind::ObjRef)
        } else {
            id.map(|id| self.m.var(id).value_kind)
        };
        let (result, name, value) = self.prepare_heap_operand(read, None, kind)?;
        if let Some(ty) = layout {
            let slice = matches!(source, Expr::Call {
                callee: sv::ir::Callee::Object(op), ..
            } if matches!(op.as_ref(), sv::ir::ObjectOp::Container {
                op: sv::ir::ContainerOp::Slice | sv::ir::ContainerOp::IndexedSlice { .. }, ..
            }));
            self.m
                .dpi_sequence_layouts
                .insert(result, DpiSequence::Declared { ty, slice });
        } else if let Some(id) = id {
            let var = self.m.var(id);
            let bounds = array_bounds(
                &var.unpacked_ranges,
                var.width,
                self.m.var(result).width,
                rank,
                slice,
            )?;
            set_array_bounds(self.m.variables.get_mut(&result).unwrap(), bounds)?;
        }
        self.store_dpi_array_value(result, value);
        Ok(Expr::Ident(name))
    }

    fn store_dpi_array_value(&mut self, id: SourceVarId, value: RegisterId) {
        self.record_element_width(id);
        let var = self.m.var(id);
        self.store(id, sv_memory_offset(var, 0, var.width), var.width, value);
    }

    /// Give a computed array its formal's shape, before the ordinary
    /// array adapter reorders its elements for C (7.7, H.7.6).
    pub(super) fn sized_dpi_array_value(
        &mut self,
        formal: &DpiArgument,
        read: &Expr,
    ) -> Result<Expr, sv::AnalyzerError> {
        let ty = formal.r#type();
        let mut bounds = Vec::new();
        let mut width = ty.width();
        for &(left, right) in formal.dimensions().iter().flatten() {
            bounds.push((i128::from(left), i128::from(right)));
            width = width
                .checked_mul(left.abs_diff(right) as usize + 1)
                .ok_or_else(|| unsupported("DPI-C array size"))?;
        }
        let (id, name) = self.m.temp(
            "dpi_actual",
            width,
            false,
            ty.is_4state() && self.m.four_state,
        );
        let var = self.m.variables.get_mut(&id).unwrap();
        set_array_bounds(var, bounds)?;
        if ty == DpiType::String {
            var.value_kind = celox_design::ValueKind::StrRef;
        }
        self.record_element_width(id);
        if formal.is_input() {
            let value = self.eval(read, Some((width, false)))?;
            self.store(id, sv_memory_offset(self.m.var(id), 0, width), width, value);
        }
        Ok(Expr::Ident(name))
    }

    pub(super) fn capture_dpi_array<'a>(
        &mut self,
        formal: &'a DpiArgument,
        actual: &Expr,
    ) -> Result<Array<'a>, sv::AnalyzerError> {
        let Expr::Ident(name) = actual else {
            return Err(unsupported("DPI-C array requires an array variable"));
        };
        let id = self
            .m
            .id(name)
            .ok_or_else(|| unsupported("unknown DPI-C array"))?;
        let var = self.m.var(id);
        let mismatch = || unsupported(format!("DPI-C array shape mismatch for `{name}`"));
        if var.unpacked_ranges.is_empty()
            && var.value_kind == celox_design::ValueKind::ObjRef
            && !formal.dimensions().is_empty()
        {
            let element = formal.r#type();
            // An unallocated array has a null heap handle. The declaration
            // supplies the packed width even when there is no container.
            let sequence = self
                .m
                .dpi_sequence_layouts
                .get(&self.m.declared(id))
                .copied();
            let (mut actual_type, sliced, computed) = match sequence {
                Some(DpiSequence::Declared { ty, slice }) => (Some(ty), slice, None),
                Some(DpiSequence::Computed { width, four_state }) => {
                    (None, false, Some((width, four_state)))
                }
                None => (None, false, None),
            };
            // A fixed array can use a heap sequence to trace its record
            // fields. Its bounds still come from the SV declaration.
            let fixed = actual_type
                .and_then(|ty| ty.sequence_dimension())
                .is_some_and(|(bounds, _)| bounds.is_some())
                // A slice of a dynamic array has fixed size and can
                // supply an unsized output formal (7.4.5, 7.7).
                || sliced && actual_type.and_then(|ty| ty.sequence_layout())
                    .is_some_and(|layout| layout.kind == sv::ir::ContainerKind::Dynamic);
            let mut output_bound = None;
            let output = if !formal.is_input() && !fixed {
                // A sized output is assigned to the caller on return. Its
                // old length and contents do not enter the call (7.6).
                let (left, right) = formal.dimensions()[0].ok_or_else(mismatch)?;
                let mut layout = actual_type
                    .and_then(|ty| ty.sequence_layout())
                    .ok_or_else(mismatch)?
                    .clone();
                // C must be able to write all the elements. Apply a queue
                // bound only on assignment to the actual (7.10.5).
                if let sv::ir::ContainerKind::Queue { capacity } = layout.kind
                    && capacity != 0
                {
                    if sliced {
                        // Slices require an exact size match on copy-out.
                        layout.kind = sv::ir::ContainerKind::Queue { capacity: 0 };
                    } else if left.abs_diff(right) >= capacity {
                        output_bound = Some((self.container_parameter(&layout), capacity));
                        layout.kind = sv::ir::ContainerKind::Queue { capacity: 0 };
                    }
                }
                Some(Expr::Call {
                    callee: sv::ir::Callee::Object(Box::new(sv::ir::ObjectOp::Container {
                        op: sv::ir::ContainerOp::New,
                        layout,
                    })),
                    args: vec![
                        Some(Expr::Literal((left.abs_diff(right) as u64 + 1).to_string())),
                        Some(Expr::Literal("0".into())),
                    ],
                    arg_order: Vec::new(),
                })
            } else {
                None
            };
            let mut descriptor = Vec::new();
            if fixed || formal.dimensions() != [None] {
                let mut ty = actual_type.ok_or_else(mismatch)?;
                descriptor.push(formal.dimensions().len() as u64);
                for (dimension, &range) in formal.dimensions().iter().enumerate() {
                    let (fixed, next) = ty.sequence_dimension().ok_or_else(mismatch)?;
                    // A slice has a new outer dimension, even when it spans
                    // the whole array. Use its captured length and preserve
                    // the bounds of any inner rows (7.4.5, H.12.1).
                    let slice = dimension == 0 && sliced;
                    if let Some((left, right)) = fixed.filter(|_| !slice) {
                        let left = i32::try_from(left).map_err(|_| mismatch())?;
                        let right = i32::try_from(right).map_err(|_| mismatch())?;
                        let (l, r) = range.unwrap_or((left, right));
                        if l.abs_diff(r) != left.abs_diff(right) {
                            return Err(mismatch());
                        }
                        descriptor.extend([l as u64, r as u64]);
                    } else if let Some((left, right)) = range {
                        // The runtime checks each row's actual length
                        // against a sized formal dimension (7.7).
                        descriptor.extend([left as u64, right as u64]);
                    } else {
                        descriptor.extend([ops::DPI_DYNAMIC_LEFT, 0]);
                    }
                    actual_type = Some(ty);
                    ty = next;
                }
            }
            let declared =
                computed.or_else(|| actual_type.and_then(|ty| ty.sequence_element_layout()));
            let width = if formal.open_packed() {
                declared.map_or(0, |(width, _)| width)
            } else {
                element.width()
            };
            let mut format = ops::dpi_element(
                width,
                element.is_vector(),
                element.is_4state(),
                element == DpiType::String,
                declared.map_or(element.is_4state(), |(_, logic)| logic),
                self.m.four_state,
            );
            if !descriptor.is_empty() {
                format |= ops::DPI_SHAPED;
                if !formal.is_input() {
                    format |= ops::DPI_OUTPUT;
                }
            }
            if !formal.is_open() {
                format |= ops::DPI_SIZED;
            }
            if let Some(layout) = formal.structure() {
                // A computed sequence has no source declaration. Its
                // elements match the open formal's record type (7.7).
                let record = match actual_type {
                    Some(ty) => ty.sequence_record(),
                    None if !formal.is_output() && matches!(formal.dimensions(), [None]) => {
                        formal.sequence_record()
                    }
                    None => return Err(mismatch()),
                };
                // Match SV bits to the actual field that stores them. An
                // embedded array of records can occupy a single flat field
                // or separate fields for each handle the heap must trace.
                let mut storage = Vec::new();
                if let Some(record) = record {
                    let mut offset = 0;
                    for field in record.fields.iter().rev() {
                        storage.push((offset, *field));
                        offset += field.width as usize;
                    }
                    if offset != width {
                        return Err(mismatch());
                    }
                } else if width > 64 {
                    return Err(mismatch());
                }
                format |= ops::DPI_STRUCT;
                let count = descriptor.len() + 2;
                descriptor.extend([
                    layout.bytes as u64,
                    record.map_or(0, |r| r.size as u64),
                    0, // number of scalar or packed elements, filled below
                ]);
                for (ty, bit, byte) in fields(layout, formal) {
                    let mut offset = bit;
                    let mut slice = None;
                    let mut planes = ty.is_4state();
                    if record.is_some() {
                        let end = storage.partition_point(|&(base, _)| base <= bit);
                        let &(base, field) = storage[..end].last().ok_or_else(mismatch)?;
                        let shift = bit - base;
                        if shift + ty.width() > field.width as usize {
                            return Err(mismatch());
                        }
                        offset = field.offset as usize;
                        planes = field.four_state;
                        if ty.width() != field.width as usize {
                            slice = Some((u64::from(field.bytes()) << 32) | shift as u64);
                        }
                    }
                    let element = ops::dpi_element(
                        ty.width(),
                        ty.is_vector(),
                        ty.is_4state(),
                        ty == DpiType::String,
                        planes,
                        self.m.four_state,
                    );
                    let tag = if slice.is_some() {
                        ops::DPI_FIELD_SLICE
                    } else {
                        0
                    };
                    descriptor.extend([offset as u64, byte as u64, element | tag]);
                    descriptor.extend(slice);
                    descriptor[count] += 1;
                }
            }
            let snapshot = self.heap_operand(
                output.as_ref().unwrap_or(actual),
                None,
                Some(celox_design::ValueKind::ObjRef),
            )?;
            return Ok(Array {
                formal,
                target: LValue::Ident(name.clone()),
                element,
                bounds: Vec::new(),
                open: formal.is_open(),
                count: 0,
                inputs: Vec::new(),
                sequence: Some((snapshot, format)),
                output_bound,
                descriptor,
            });
        }
        if var.value_kind == celox_design::ValueKind::ObjRef
            || var.unpacked_ranges.len() != formal.dimensions().len()
        {
            return Err(mismatch());
        }
        let mut bounds = Vec::new();
        let mut count = 1usize;
        for (&(left, right), &range) in var.unpacked_ranges.iter().zip(formal.dimensions()) {
            let left = i32::try_from(left).map_err(|_| mismatch())?;
            let right = i32::try_from(right).map_err(|_| mismatch())?;
            let (l, r) = range.unwrap_or((left, right));
            if l.abs_diff(r) != left.abs_diff(right) {
                return Err(mismatch());
            }
            bounds.push((l, r));
            count = count
                .checked_mul(l.abs_diff(r) as usize + 1)
                .ok_or_else(mismatch)?;
        }
        if !var.width.is_multiple_of(count) {
            return Err(mismatch());
        }
        let width = var.width / count;
        let element = match formal.r#type() {
            DpiType::BitVector { signed, .. } if formal.open_packed() => {
                DpiType::BitVector { width, signed }
            }
            DpiType::LogicVector { signed, .. } if formal.open_packed() => {
                DpiType::LogicVector { width, signed }
            }
            ty => ty,
        };
        if element.width() != width
            || width == 0
            || width > i32::MAX as usize
            || (element == DpiType::String) != (var.value_kind == celox_design::ValueKind::StrRef)
        {
            return Err(mismatch());
        }
        let mut inputs = Vec::new();
        if formal.is_input() {
            for slot in 0..count {
                let item = if formal.dimensions().is_empty() {
                    // An open packed argument without unpacked dimensions
                    // is already the entire vector. Its normalized DPI
                    // bounds are not SV indices into the actual (35.6.1.1).
                    actual.clone()
                } else {
                    Expr::Select {
                        expr: Box::new(actual.clone()),
                        msb: ConstExpr::Literal(((slot + 1) * width - 1).to_string()),
                        lsb: ConstExpr::Literal((slot * width).to_string()),
                        signed: element.is_signed(),
                    }
                };
                // The elements already have the formal element type. Take
                // their bits directly, including the handle for a string.
                // Applying a scalar string cast to a slice would stringify
                // the bytes of the handle itself.
                inputs.push(self.heap_operand(&item, Some((width, element.is_signed())), None)?);
            }
        }
        Ok(Array {
            formal,
            target: LValue::Ident(name.clone()),
            element,
            bounds,
            open: formal.is_open(),
            count,
            inputs,
            sequence: None,
            output_bound: None,
            descriptor: Vec::new(),
        })
    }

    pub(super) fn store_dpi_array(
        &mut self,
        offset: usize,
        array: &Array<'_>,
    ) -> Result<(), sv::AnalyzerError> {
        if let Some((sequence, format)) = &array.sequence {
            for (i, &value) in array.descriptor.iter().enumerate() {
                let index = self.constant64((offset + 1 + i) as u64);
                let word = self.constant64(value);
                self.heap_call(ops::DPI_STORE, &[index, word]);
            }
            let slot = self.constant64(offset as u64);
            let handle = self.handle(sequence)?;
            let status = self.heap_call(ops::encode(ops::DPI_SEQUENCE, *format), &[slot, handle]);
            if format & ops::DPI_SHAPED != 0 {
                // A heap fault is ordinarily reported after the current
                // process yields. Do not expose an invalid array to C.
                let failed = self.b.alloc_bit(1, false);
                self.b.emit(SIRInstruction::Slice(failed, status, 0, 1));
                self.fail_if(
                    failed,
                    "DPI-C array size mismatch or allocation limit exceeded".into(),
                );
            }
            return Ok(());
        }
        if array.open {
            let header = [
                array.bounds.len() as u64,
                array.stride() as u64,
                array.element.width() as u64 - 1,
                0,
            ];
            let bounds = array.bounds.iter().flat_map(|&(l, r)| [l as u64, r as u64]);
            for (i, value) in header.into_iter().chain(bounds).enumerate() {
                let index = self.constant64((offset + i) as u64);
                let word = self.constant64(value);
                self.heap_call(ops::DPI_STORE, &[index, word]);
            }
        }
        for (slot, value) in array.inputs.iter().enumerate() {
            self.store_dpi_element(
                array.byte_offset(offset, slot),
                array.element,
                array.formal,
                value,
            )?;
        }
        Ok(())
    }

    pub(super) fn load_dpi_array(
        &mut self,
        offset: usize,
        array: &Array<'_>,
    ) -> Result<String, sv::AnalyzerError> {
        if let Some((sequence, format)) = &array.sequence {
            let slot = self.constant64(offset as u64);
            let handle = self.handle(sequence)?;
            let mut result =
                self.heap_call(ops::encode(ops::DPI_COPY_BACK, *format), &[slot, handle]);
            if let Some((parameter, _)) = array.output_bound {
                let depth = self.constant64(0);
                result = self.heap_call(
                    ops::encode(celox_heap::containers::BOUND, parameter),
                    &[result, depth],
                );
            }
            let name = self.dpi_sequence_temp(result);
            if let Some((_, capacity)) = array.output_bound {
                self.system_task(
                    sv::ir::SystemTask::Severity(sv::ir::Severity::Warning),
                    &[sv::ir::SystemTaskArg::Str(format!(
                        "DPI-C output truncated to bounded queue capacity {capacity}"
                    ))],
                    None,
                    None,
                )?;
            }
            return Ok(name);
        }
        let width = array.element.width();
        let (temp, name) = self.m.temp(
            "dpi_array",
            width * array.count,
            false,
            array.element.is_4state() && self.m.four_state,
        );
        if array.element == DpiType::String {
            self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::StrRef;
        }
        for slot in 0..array.count {
            let value = self.load_dpi_element(
                array.byte_offset(offset, slot),
                array.element,
                array.formal,
            )?;
            let value = self.eval(&Expr::Ident(value), Some((width, false)))?;
            self.store(temp, SIROffset::Static(slot * width), width, value);
        }
        Ok(name)
    }

    fn dpi_sequence_temp(&mut self, result: RegisterId) -> String {
        let width = celox_design::HANDLE_WIDTH;
        let (temp, name) = self.m.temp("dpi_sequence", width, false, false);
        self.m.variables.get_mut(&temp).unwrap().value_kind = celox_design::ValueKind::ObjRef;
        let narrow = self.b.alloc_bit(width, false);
        self.b.emit(SIRInstruction::Slice(narrow, result, 0, width));
        self.store(temp, SIROffset::Static(0), width, narrow);
        name
    }

    pub(super) fn write_dpi_sequence_slice(
        &mut self,
        slice: &SequenceSlice,
        value: &Expr,
    ) -> Result<Expr, sv::AnalyzerError> {
        use celox_heap::containers as heap;
        let current =
            self.heap_operand(&slice.sequence, None, Some(celox_design::ValueKind::ObjRef))?;
        let start = self.slice_bound(&slice.start, true)?;
        // Keep both handles so the heap can check the original slice's
        // length before changing any elements or live reference cells.
        let pair = Expr::Concat(vec![slice.selected.clone(), value.clone()]);
        let values = self.integer_of_width(&pair, 64, false)?;
        let current = self.handle(&current)?;
        let code = ops::encode(heap::WRITE_SLICE, slice.write_parameter);
        let result = self.heap_call(code, &[current, values, start]);
        Ok(Expr::Ident(self.dpi_sequence_temp(result)))
    }
}
