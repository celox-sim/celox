//! Streaming concatenations (IEEE 1800-2023 11.4.14). A stream of
//! fixed-size data binds to a [`Callee::Stream`] call, a permutation of the
//! bits of its operands. A stream that holds or fills dynamically sized data
//! (queues, dynamic and associative arrays, strings) is built in a heap
//! stream by [`StreamOp`] operations, so only these streams pay for it.
use super::*;
use celox_sv_syntax::{Dimension, DimensionKind, ExprId, ExprKind};
use system_functions::{
    ContainerKind, ContainerLayout, HandleProperty, Stream, StreamArg, StreamField, StreamItem,
    StreamOp, StreamPack, StreamRange, StreamSize,
};

/// A heap stream operation.
fn stream_op(op: StreamOp, args: Vec<Expr>) -> Expr {
    classes::object_call(ObjectOp::Stream(op), args)
}

fn invalid(detail: impl Into<String>) -> AnalyzerError {
    AnalyzerError::InvalidStream(detail.into())
}

fn call(stream: Stream, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Stream(Box::new(stream)),
        args: args.into_iter().map(Some).collect(),
        arg_order: Vec::new(),
    }
}

/// Whether native expression `id` is a streaming concatenation.
pub(in crate::ast) fn is_stream(id: ExprId, native: &Declarations) -> bool {
    matches!(
        native.expression(ungroup(id, native)).kind,
        ExprKind::Streaming { .. }
    )
}

fn constant(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    what: &str,
) -> Converted<i128> {
    constant_binding::bind(id, tree, session, dims)?
        .and_then(|value| eval_ast_const_expr(&tree.functions, &value, &dims.const_env))
        .ok_or_else(|| {
            unsupported(format!(
                "streaming concatenation {what} that is not constant"
            ))
        })
}

/// The block size of `slice` (11.4.14.2): a type's width, or a positive
/// constant.
fn slice_size(
    slice: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<usize> {
    validation::reject_object_method_calls(
        slice,
        "the slice size of a streaming concatenation",
        native,
        tree,
        session,
        dims,
    )?;
    let ty = match native.expression(slice).kind {
        ExprKind::Type(ty) => type_binding::bind(ty, tree, session, dims)?,
        _ => type_binding::argument_alias(slice, native)
            .and_then(|(name, dimensions)| dimensions.is_empty().then_some(name))
            .and_then(|name| dims.type_aliases.get(&name).cloned()),
    };
    if let Some(ty) = ty {
        return casts::expr_type_from_type(&tree.functions, &ty, &dims.const_env)
            .map(|ty| ty.width)
            .filter(|width| *width > 0)
            .ok_or_else(|| unsupported("streaming concatenation slice type of unknown width"));
    }
    let size = constant(slice, tree, session, dims, "slice size")?;
    usize::try_from(size)
        .ok()
        .filter(|size| *size > 0)
        .ok_or_else(|| invalid(format!("the slice size {size} is not positive")))
}

/// The shape of a fixed-size unpacked array: the width of its elements and
/// their number.
fn fixed_array(
    shape: &VariableDimensions,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
) -> Converted<Option<(usize, usize)>> {
    if shape.unpacked.is_empty() {
        return Ok(None);
    }
    let array = array_compatibility::unpacked_array_sizes(functions, shape, dims)
        .ok_or_else(|| unsupported("streaming concatenation of an array of unknown size"))?;
    let count = array
        .dims
        .iter()
        .try_fold(1usize, |count, size| count.checked_mul(*size))
        .ok_or_else(|| unsupported("streaming concatenation of an array that is too large"))?;
    Ok(Some((array.element_width, count)))
}

fn chandle() -> AnalyzerError {
    AnalyzerError::IllegalChandleUse {
        detail: "a chandle is not of bit-stream type".into(),
    }
}

/// Packing and unpacking visit the first declared member of an untagged
/// union recursively (11.4.14.1, 11.4.14.3). Its size may be smaller than
/// the storage shared by all members.
fn union_fields(
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    dims: &PackedDimensions,
) -> Converted<Option<Vec<(usize, usize, bool)>>> {
    let Some(first) = shape
        .members
        .first()
        .filter(|m| m.declaration().is_unpacked_union() && !m.is_tagged())
    else {
        return Ok(None);
    };
    let mut fields = Vec::new();
    let mut pending = vec![(first.offset(), first.r#type().clone())];
    while let Some((base, mut ty)) = pending.pop() {
        if !ty.unpacked_ranges.is_empty() {
            let count = fixed_array(
                &procedural::dimensions_from_type(&ty),
                &tree.functions,
                dims,
            )?
            .unwrap()
            .1;
            ty.unpacked_ranges_mut().clear();
            let width = casts::expr_type_from_type(&tree.functions, &ty, &dims.const_env)
                .ok_or_else(|| unsupported("union array element width"))?
                .width;
            pending.extend((0..count).rev().map(|i| (base + i * width, ty.clone())));
        } else if ty.plain_union_identity().is_some() {
            let first = &ty.members[0];
            pending.push((base + first.offset(), first.r#type().clone()));
        } else if ty.unpacked_struct().is_some() {
            pending.extend(
                ty.members
                    .iter()
                    .rev()
                    .map(|m| (base + m.offset(), m.r#type().clone())),
            );
        } else {
            if matches!(ty.kind(), TypeKind::Real | TypeKind::Shortreal) {
                return Err(invalid("a real value is not of bit-stream type"));
            }
            if ty.is_unpacked_union() {
                return Err(invalid("a tagged unpacked union is not of bit-stream type"));
            }
            let width = casts::expr_type_from_type(&tree.functions, &ty, &dims.const_env)
                .ok_or_else(|| unsupported("stream of a union member of unknown width"))?
                .width;
            fields.push((base, width, ty.kind() == TypeKind::Bit));
        }
    }
    Ok(Some(fields))
}

/// Positions visited by a stream of a scalar union or fixed array of unions.
fn union_positions(
    range: Option<&Dimension>,
    shape: &VariableDimensions,
    count: usize,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<(i128, i128)> {
    Ok(if let Some(range) = range {
        let [dimension] = shape.unpacked.as_slice() else {
            return Err(invalid("with applies to a one-dimensional unpacked array"));
        };
        let bound = |e| {
            eval_ast_const_expr(&tree.functions, e, &dims.const_env)
                .ok_or_else(|| unsupported("union array bound"))
        };
        with_positions(
            range,
            (bound(&dimension.left)?, bound(&dimension.right)?),
            tree,
            session,
            dims,
        )?
    } else {
        (0, count as i128 - 1)
    })
}

/// Select a subrange relative to an already bound destination, retaining
/// bounds checks on a selected array element or object.
fn stream_field(target: LValue, offset: usize, width: usize, two_state: bool) -> LValue {
    let plus = |base: &ConstExpr, n: usize| {
        if n == 0 {
            base.clone()
        } else {
            ConstExpr::Binary {
                left: Box::new(base.clone()),
                op: BinaryOp::Add,
                right: Box::new(ConstExpr::Literal(n.to_string())),
            }
        }
    };
    let (name, base, window) = match target {
        LValue::Ident(name) => (name, ConstExpr::Literal("0".into()), None),
        LValue::Select {
            name, lsb, window, ..
        } => (name, lsb, window),
        LValue::Object {
            place,
            select,
            guards,
            whole,
        } => {
            return LValue::Object {
                place,
                select: Box::new(stream_field(*select, offset, width, two_state)),
                guards,
                whole,
            };
        }
    };
    LValue::Select {
        name,
        msb: plus(&base, offset + width - 1),
        lsb: plus(&base, offset),
        signed: false,
        window,
        array_slice_width: None,
        array_slice_reversed: false,
        is_2state: two_state,
    }
}

/// Reject the kinds of data a fixed-size stream cannot hold.
fn check_fixed(shape: &VariableDimensions, table: &semantic_types::TyTable) -> Converted<()> {
    if shape.is_unpacked_union() {
        return Err(unsupported("streaming concatenation of an unpacked union"));
    }
    if shape.container().is_some() {
        return Err(unsupported(
            "streaming concatenation of a dynamically sized array",
        ));
    }
    if shape.string {
        return Err(unsupported("streaming concatenation of a string"));
    }
    if shape.real {
        // 6.24.3: real is not a bit-stream type.
        return Err(invalid("a real value is not of bit-stream type"));
    }
    if chandles::holds_chandle(shape) {
        return Err(chandle());
    }
    if shape.class_in(table).is_some() {
        return Err(unsupported("streaming concatenation of a class handle"));
    }
    Ok(())
}

/// What receives a stream.
#[derive(Clone)]
pub(in crate::ast) enum Receiver {
    /// A fixed-size variable, which receives the stream aligned to its left.
    Fixed(StreamArg),
    /// A queue or dynamic array, resized to hold the stream.
    Container(ContainerLayout),
    /// Each element is represented by a record, with its own packed width.
    WideContainer {
        layout: ContainerLayout,
        width: u32,
        four_state: bool,
    },
    String,
    /// The integral type of a bit-stream cast: a stream of fixed-size data
    /// keeps its own width for the cast to convert; a dynamically sized one
    /// shall have the type's width (6.24.3).
    Cast(usize),
    /// A fixed-size unpacked array assigned a dynamically sized one, whose
    /// elements shall fill it exactly (7.6).
    Assignment(StreamArg),
    /// A fixed-size unpacked type of a bit-stream cast, which takes only a
    /// stream of its own width (6.24.3).
    CastFixed(StreamArg),
    /// A dynamically sized bit-stream cast (6.24.3).
    CastElements {
        width: u32,
        target: Box<Self>,
    },
}

/// The receiver of a bit-stream cast to a type of `shape` that is not
/// integral: a fixed-size one takes exactly its own width (6.24.3).
pub(in crate::ast) fn cast_receiver(
    shape: &VariableDimensions,
    table: &semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
) -> Converted<Receiver> {
    Ok(match receiver(shape, table, functions, dims)? {
        Receiver::Fixed(target) => Receiver::CastFixed(target),
        target @ Receiver::WideContainer { width, .. } => Receiver::CastElements {
            width,
            target: Box::new(target),
        },
        Receiver::Container(layout) => Receiver::CastElements {
            width: layout.width,
            target: Box::new(Receiver::Container(layout)),
        },
        Receiver::String => Receiver::CastElements {
            width: 8,
            target: Box::new(Receiver::String),
        },
        receiver => receiver,
    })
}

fn sizes_differ(width: usize, target: usize) -> AnalyzerError {
    AnalyzerError::InvalidCast(format!(
        "a bit-stream cast of {width} bits to a type of {target} bits"
    ))
}

/// The layout of a container that a stream can fill: a queue or dynamic
/// array of integral or string elements.
fn stream_container(container: &ContainerType) -> Converted<ContainerLayout> {
    let layout = container.layout.clone();
    if chandles::type_holds_chandle(&container.element) {
        return Err(chandle());
    }
    if matches!(layout.kind, ContainerKind::Associative { .. }) {
        // 6.24.3: an associative array is illegal as a destination type.
        return Err(invalid("an associative array cannot receive a stream"));
    }
    match layout.handle {
        Some(HandleProperty::Object) => Err(unsupported(
            "streaming concatenation of class handles or structures in a container",
        )),
        // How a stream divides into strings is not defined by its bits.
        Some(HandleProperty::String) => Err(unsupported(
            "streaming concatenation into a container of strings",
        )),
        None => Ok(layout),
    }
}

/// The receiver of a variable of `shape` of bit-stream type.
pub(in crate::ast) fn receiver(
    shape: &VariableDimensions,
    table: &semantic_types::TyTable,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
) -> Converted<Receiver> {
    if shape.is_unpacked_union() {
        return Err(unsupported(
            "streaming concatenation into an unpacked union",
        ));
    }
    if let Some(container) = shape.container() {
        if container.is_dynamic_sequence()
            && let Some(field) = wide_field(container, table)
        {
            return Ok(Receiver::WideContainer {
                layout: container.layout.clone(),
                width: field.width,
                four_state: field.four_state,
            });
        }
        return Ok(Receiver::Container(stream_container(container)?));
    }
    if shape.string {
        return Ok(Receiver::String);
    }
    if shape.real {
        return Err(invalid(
            "the target of a stream shall be of bit-stream type",
        ));
    }
    if chandles::holds_chandle(shape) {
        return Err(chandle());
    }
    if shape.class_in(table).is_some() {
        return Err(unsupported("streaming concatenation into a class handle"));
    }
    if shape.is_unpacked_struct_in(table) {
        return Err(unsupported(
            "streaming concatenation into an unpacked structure",
        ));
    }
    if let Some((element, count)) = fixed_array(shape, functions, dims)? {
        return Ok(Receiver::Fixed(StreamArg {
            width: element * count,
            ranges: Vec::new(),
            element: Some(element),
        }));
    }
    patterns::shape_width(functions, shape, dims)
        .map(|width| Receiver::Fixed(StreamArg::packed(width)))
        .ok_or_else(|| unsupported("streaming concatenation into a variable of unknown width"))
}

/// The receiver of selection `lhs` of `width` bits. A selection of whole
/// elements of an unpacked array, such as a subarray, keeps the array's
/// layout: its first element is in the least significant bits.
pub(in crate::ast) fn selection_receiver(
    lhs: &LValue,
    width: usize,
    functions: &const_functions::ConstantFunctions,
    dims: &PackedDimensions,
) -> Converted<Receiver> {
    let (lhs, scope) = statements::variable_view(lhs, dims);
    let dims = &*scope;
    // An element whose width calls a function the scan of the constant calls
    // missed has no width, and would stream into the selection as a vector.
    if let LValue::Select { name, .. } = lhs
        && let Some(shape) = dims.get(name)
    {
        functions.reject_missed_in_shape(shape)?;
    }
    let element = match lhs {
        LValue::Object { .. } => None,
        LValue::Select { name, .. } => dims
            .get(name)
            .filter(|shape| !shape.unpacked.is_empty())
            .and_then(|shape| {
                patterns::shape_width(
                    functions,
                    &shape.derived_keeping_container(VariableShape {
                        unpacked: Vec::new(),
                        ..shape.clone_shape()
                    }),
                    dims,
                )
            })
            .filter(|element| width > *element && width.is_multiple_of(*element)),
        LValue::Ident(_) => None,
    };
    Ok(Receiver::Fixed(StreamArg {
        width,
        ranges: Vec::new(),
        element,
    }))
}

/// The first element and the number of elements that `with [range]` selects
/// in a queue or dynamic array, evaluated when the array is streamed
/// (11.4.14.4).
fn dynamic_range(
    range: &Dimension,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<(Expr, Expr, StreamRange)> {
    let mut value = |id| {
        virtual_interfaces::check_operator(tree, session, id, native, dims, "with range")?;
        bind_value(id, native, tree, session, dims, None)
    };
    Ok(match range.kind {
        DimensionKind::Index(id) => (value(id)?, Expr::Literal("32'sd1".into()), StreamRange::Up),
        DimensionKind::Range { left, right } => (value(left)?, value(right)?, StreamRange::Bounds),
        DimensionKind::Indexed {
            base,
            width,
            ref operator,
        } => (
            value(base)?,
            value(width)?,
            if operator == "+:" {
                StreamRange::Up
            } else {
                StreamRange::Down
            },
        ),
        _ => return Err(unsupported("streaming concatenation with range")),
    })
}

/// The positions `first..=last` of the elements that `with [range]`
/// selects in a fixed-size array of `count` elements whose left bound is
/// `left` and whose right bound is `right`, in streaming order. Positions
/// outside `0..count` select no element.
fn with_positions(
    range: &Dimension,
    (left, right): (i128, i128),
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<(i128, i128)> {
    let mut index = |id| constant(id, tree, session, dims, "with range");
    let (low, high) = match range.kind {
        DimensionKind::Index(id) => {
            let index = index(id)?;
            (index, index)
        }
        DimensionKind::Range { left, right } => {
            let (left, right) = (index(left)?, index(right)?);
            (left.min(right), left.max(right))
        }
        DimensionKind::Indexed {
            base,
            width,
            ref operator,
        } => {
            let (base, width) = (index(base)?, index(width)?);
            if width <= 0 {
                return Err(invalid(format!(
                    "the with range width {width} is not positive"
                )));
            }
            if operator == "+:" {
                (base, base + width - 1)
            } else {
                (base - width + 1, base)
            }
        }
        _ => return Err(unsupported("streaming concatenation with range")),
    };
    // A descending array streams from its left bound downwards; an index
    // past either bound has a position outside the array.
    Ok(if left <= right {
        (low - left, high - left)
    } else {
        (left - high, left - low)
    })
}

/// One operand of a stream: fixed-size data, or dynamically sized data
/// with the arguments of its [`StreamItem`].
enum Item {
    Fixed(Expr, StreamArg),
    Dynamic(StreamItem, Vec<Expr>),
}

/// The items of one operand of a stream.
/// The field of the one-field record that holds each integral element
/// wider than 64 bits of `container`, which a stream reads as the
/// element's bits.
fn wide_field(
    container: &ContainerType,
    table: &semantic_types::TyTable,
) -> Option<system_functions::ObjectField> {
    match &container.record {
        Some(record)
            if !container.element_is_unpacked_struct(table)
                && container.element_class(table).is_none()
                && container.element.container().is_none()
                && record.fields.len() == 1
                && record.fields[0].offset == 0
                && record.fields[0].handle.is_none()
                && !record.fields[0].real =>
        {
            Some(record.fields[0])
        }
        _ => None,
    }
}

/// The stream items of all elements of `value`, a container of type
/// `container`.
fn container_items(
    value: Expr,
    container: &ContainerType,
    table: &semantic_types::TyTable,
) -> Converted<Vec<Item>> {
    if let Some(field) = wide_field(container, table) {
        return Ok(vec![Item::Dynamic(
            StreamItem::WideContainer {
                width: field.width,
                four_state: field.four_state,
            },
            vec![value],
        )]);
    }
    if container.layout.handle == Some(HandleProperty::Object) {
        return Err(unsupported(
            "streaming concatenation of class handles or structures in a container",
        ));
    }
    Ok(vec![Item::Dynamic(
        StreamItem::Container {
            layout: container.layout.clone(),
            range: None,
        },
        vec![value],
    )])
}

fn operand(
    id: ExprId,
    stream_operand: bool,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Vec<Item>> {
    let (id, range) = match &native.expression(ungroup(id, native)).kind {
        ExprKind::StreamSelect {
            expression,
            dimension,
        } => (*expression, Some(&**dimension)),
        _ => (id, None),
    };
    if is_stream(id, native) {
        if range.is_some() {
            return Err(invalid("with applies to a one-dimensional unpacked array"));
        }
        return Ok(vec![match packed(id, native, tree, session, dims)? {
            Packed::Fixed(value, width) => Item::Fixed(value, StreamArg::packed(width)),
            Packed::Dynamic(stream) => Item::Dynamic(StreamItem::Stream, vec![stream]),
        }]);
    }
    virtual_interfaces::check_operator(tree, session, id, native, dims, "streaming concatenation")?;
    let shape = dimensions::operand_shape(id, tree, session, dims)?;
    if stream_operand
        && let Some(shape) = &shape
        && let Some(fields) = union_fields(shape, tree, dims)?
    {
        let width = patterns::shape_width(&tree.functions, shape, dims)
            .ok_or_else(|| unsupported("union storage width"))?;
        let (stride, count) = fixed_array(shape, &tree.functions, dims)?.unwrap_or((width, 1));
        let (first, last) = union_positions(range, shape, count, tree, session, dims)?;
        let mut ranges = Vec::new();
        for position in first..=last {
            let index = usize::try_from(position)
                .ok()
                .filter(|index| *index < count);
            ranges.extend(
                fields
                    .iter()
                    .map(|&(offset, width, two_state)| StreamField {
                        lsb: index.map(|i| i * stride + offset),
                        width,
                        two_state,
                    }),
            );
        }
        // Even a wholly out-of-range selection evaluates its operand once.
        let value = bind_value(id, native, tree, session, dims, Some(shape))?;
        return Ok(vec![Item::Fixed(
            value,
            StreamArg {
                width,
                ranges,
                element: None,
            },
        )]);
    }
    // A container variable, or any expression of container type, such as a
    // bit-stream cast to a queue type.
    let container = match containers::native_type(id, native, tree, session, dims)? {
        Some(container) => Some(container),
        None => shape.as_ref().and_then(|shape| shape.container().cloned()),
    };
    if let Some(container) = container {
        let layout = container.layout.clone();
        if chandles::type_holds_chandle(&container.element) {
            return Err(chandle());
        }
        let value = bind_value(id, native, tree, session, dims, None)?;
        let Some(range) = range else {
            return container_items(value, &container, &session.types);
        };
        if wide_field(&container, &session.types).is_some() {
            return Err(unsupported(
                "streaming concatenation with range of elements wider than 64 bits",
            ));
        }
        if layout.handle == Some(HandleProperty::Object) {
            return Err(unsupported(
                "streaming concatenation of class handles or structures in a container",
            ));
        }
        if matches!(layout.kind, ContainerKind::Associative { .. }) {
            return Err(unsupported(
                "streaming concatenation with range on an associative array",
            ));
        }
        let (first, second, form) = dynamic_range(range, native, tree, session, dims)?;
        return Ok(vec![Item::Dynamic(
            StreamItem::Container {
                layout,
                range: Some(form),
            },
            vec![value, first, second],
        )]);
    }
    if let Some(shape) = &shape
        && !shape.string
    {
        check_fixed(shape, &session.types)?;
    }
    let value = bind_value(id, native, tree, session, dims, None)?;
    if real_value(&value, dims) {
        return Err(invalid("a real value is not of bit-stream type"));
    }
    if shape.as_ref().is_some_and(|shape| shape.string) || strings::string_value(&value, dims) {
        if range.is_some() {
            return Err(invalid("with applies to a one-dimensional unpacked array"));
        }
        // 6.24.3: a string streams as a dynamic array of bytes.
        return Ok(vec![Item::Dynamic(StreamItem::String, vec![value])]);
    }
    let array = match &shape {
        Some(shape) => fixed_array(shape, &tree.functions, dims)?.map(|array| (array, shape)),
        None => None,
    };
    if let Expr::Concat(leaves) = &value
        && shape
            .as_ref()
            .is_some_and(|shape| shape.is_unpacked_struct_in(&session.types))
    {
        // Each member streams as fixed-size data.
        for leaf in leaves {
            let Expr::Ident(name) = leaf else {
                return Err(unsupported(
                    "streaming concatenation of an unpacked structure",
                ));
            };
            let leaf = dims
                .get(name)
                .ok_or_else(|| unsupported("streaming concatenation of an unpacked structure"))?;
            check_fixed(leaf, &session.types)?;
            if !leaf.unpacked.is_empty() {
                return Err(unsupported(
                    "streaming concatenation of an unpacked structure with array members",
                ));
            }
        }
    }
    let Some(((element, count), shape)) = array else {
        if range.is_some() {
            return Err(invalid("with applies to a one-dimensional unpacked array"));
        }
        let width = expr_static_width(tree, &value, dims)
            .filter(|width| *width > 0)
            .ok_or_else(|| unsupported("streaming concatenation operand of unknown width"))?;
        return Ok(vec![Item::Fixed(value, StreamArg::packed(width))]);
    };
    let width = element * count;
    let Some(range) = range else {
        return Ok(vec![Item::Fixed(
            value,
            StreamArg {
                width,
                ranges: Vec::new(),
                element: Some(element),
            },
        )]);
    };
    let [dimension] = shape.unpacked.as_slice() else {
        return Err(invalid("with applies to a one-dimensional unpacked array"));
    };
    let bound = |expr| {
        eval_ast_const_expr(&tree.functions, expr, &dims.const_env)
            .ok_or_else(|| unsupported("streaming concatenation with an array of unknown bounds"))
    };
    let bounds = (bound(&dimension.left)?, bound(&dimension.right)?);
    let (first, last) = with_positions(range, bounds, tree, session, dims)?;
    // A pack streams the selected elements, and the value of a nonexistent
    // entry (Table 7-1) for each position past the array (11.4.14.4).
    let missing = Expr::Literal(if shape.is_2state {
        format!("{element}'b0")
    } else {
        format!("{element}'bx")
    });
    let mut parts = Vec::new();
    let mut position = first;
    while position <= last {
        if (0..count as i128).contains(&position) {
            let end = last.min(count as i128 - 1);
            let size = (end - position + 1) as usize * element;
            parts.push(Item::Fixed(
                value.clone(),
                StreamArg {
                    width,
                    ranges: vec![StreamField::bits(position as usize * element, size)],
                    element: Some(element),
                },
            ));
            position = end + 1;
        } else {
            parts.push(Item::Fixed(missing.clone(), StreamArg::packed(element)));
            position += 1;
        }
    }
    Ok(parts)
}

/// The operator, slice size and stream expressions of stream `id`.
fn parts(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<(Option<usize>, Vec<ExprId>)> {
    let ExprKind::Streaming {
        operator,
        slice,
        expressions,
    } = &native.expression(ungroup(id, native)).kind
    else {
        unreachable!("checked by the caller");
    };
    let size = slice
        .map(|slice| slice_size(slice, native, tree, session, dims))
        .transpose()?;
    // `>>` streams the blocks left to right, ignoring the slice size.
    Ok((
        if operator == "<<" {
            Some(size.unwrap_or(1))
        } else {
            None
        },
        expressions.clone(),
    ))
}

/// A stream: the [`Stream`] call of fixed-size data and its width, or the
/// heap stream of dynamically sized data.
enum Packed {
    Fixed(Expr, usize),
    Dynamic(Expr),
}

/// The heap stream of `items`, re-ordered by `slice` or, to `unorder`, put
/// back in the order that re-ordering would undo, after keeping its first
/// `limit` bits.
fn heap_stream(
    items: Vec<Item>,
    slice: Option<usize>,
    unorder: bool,
    limit: Option<usize>,
) -> Expr {
    let mut kinds = Vec::with_capacity(items.len());
    let mut args = Vec::new();
    for item in items {
        match item {
            Item::Fixed(value, arg) => {
                kinds.push(StreamItem::Bits(arg));
                args.push(value);
            }
            Item::Dynamic(kind, values) => {
                kinds.push(kind);
                args.extend(values);
            }
        }
    }
    stream_op(
        StreamOp::Pack(Box::new(StreamPack {
            items: kinds,
            slice,
            unorder,
            limit,
        })),
        args,
    )
}

/// The stream of streaming concatenation `id`, or of any other value `id`
/// as a bit-stream cast packs it: as `{>>{id}}` would (6.24.3).
fn packed(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Packed> {
    let (slice, expressions) = if is_stream(id, native) {
        parts(id, native, tree, session, dims)?
    } else {
        (None, vec![id])
    };
    let mut items = Vec::new();
    for expression in expressions {
        items.extend(operand(
            expression,
            is_stream(id, native),
            native,
            tree,
            session,
            dims,
        )?);
    }
    if items.iter().any(|item| matches!(item, Item::Dynamic(..))) {
        return Ok(Packed::Dynamic(heap_stream(items, slice, false, None)));
    }
    let (values, args): (Vec<_>, Vec<_>) = items
        .into_iter()
        .map(|item| match item {
            Item::Fixed(value, arg) => (value, arg),
            Item::Dynamic(..) => unreachable!("checked above"),
        })
        .unzip();
    let width = args.iter().map(StreamArg::stream_width).sum::<usize>();
    Ok(Packed::Fixed(
        call(
            Stream {
                args,
                slice,
                unpack: false,
                targets: vec![StreamArg::packed(width)],
            },
            values,
        ),
        width,
    ))
}

/// The value of stream `id` that `receiver` receives, or its own stream
/// when it has none (a stream of fixed-size data in a bit-stream cast).
pub(in crate::ast) fn pack(
    id: ExprId,
    receiver: Option<Receiver>,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    // A value that is no stream converts in a cast only from its own size
    // (6.24.3); a stream of fixed-size data is an integral value.
    let stream = is_stream(id, native);
    Ok(match (packed(id, native, tree, session, dims)?, receiver) {
        (Packed::Fixed(_, width), Some(Receiver::Cast(target))) if !stream && width != target => {
            return Err(sizes_differ(width, target));
        }
        (Packed::Fixed(_, width), Some(Receiver::CastFixed(target))) if width != target.width => {
            return Err(sizes_differ(width, target.width));
        }
        (Packed::Fixed(value, width), Some(Receiver::CastFixed(target))) => {
            return pack_fixed(value, width, target);
        }
        (Packed::Fixed(value, _), None | Some(Receiver::Cast(_))) => value,
        (Packed::Fixed(_, width), Some(Receiver::Fixed(target))) if target.width < width => {
            return Err(invalid(format!(
                "the {width}-bit stream is wider than its {}-bit target",
                target.width
            )));
        }
        (Packed::Fixed(value, width), Some(Receiver::Fixed(target))) => {
            return pack_fixed(value, width, target);
        }
        (Packed::Fixed(value, width), Some(receiver)) => {
            let receiver = match receiver {
                Receiver::CastElements {
                    width: element,
                    target,
                } => {
                    if !width.is_multiple_of(element as usize) {
                        return Err(AnalyzerError::InvalidCast(format!(
                            "a bit-stream cast of {width} bits cannot fill whole {element}-bit elements"
                        )));
                    }
                    *target
                }
                target => target,
            };
            convert(
                heap_stream(
                    vec![Item::Fixed(value, StreamArg::packed(width))],
                    None,
                    false,
                    None,
                ),
                receiver,
            )
        }
        (Packed::Dynamic(_), None) => {
            return Err(unsupported(
                "dynamically sized streaming concatenation without a target type",
            ));
        }
        (Packed::Dynamic(stream), Some(receiver)) => convert(stream, receiver),
    })
}

/// Materialize a fixed chandle array operand of an unpacked concatenation
/// in declaration order (10.10). The typed element copies preserve the
/// entire pointer representation and evaluate the source expression once.
pub(in crate::ast) fn fixed_chandle_item(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
    target: &ContainerType,
) -> Converted<Option<Expr>> {
    let native = tree.declarations();
    if !target.element.is_chandle() || !session.types.has_chandle() {
        return Ok(None);
    }
    let Ok(ty) = expression_types::type_of(tree, session, id, native, dims) else {
        return Ok(None);
    };
    let semantic_types::TyData::Array {
        element,
        kind: semantic_types::ArrayKind::Fixed(range),
    } = session.types.data(ty)
    else {
        return Ok(None);
    };
    if !matches!(
        session.types.data(*element),
        semantic_types::TyData::Chandle
    ) {
        return Ok(None);
    }
    let element_width = target.layout.width as usize;
    let width = usize::try_from(range.size())
        .ok()
        .and_then(|count| count.checked_mul(element_width))
        .ok_or_else(|| unsupported("chandle array concatenation exceeds the storage limit"))?;
    let layout = StreamArg {
        width,
        ranges: Vec::new(),
        element: Some(element_width),
    };
    let value = array_value(id, native, tree, session, dims)?;
    let stream = heap_stream(vec![Item::Fixed(value, layout)], None, false, None);
    Ok(Some(stream_op(
        StreamOp::ToContainer(target.layout.clone()),
        vec![stream],
    )))
}

/// Container value `id` of a dynamically sized array, assigned to the
/// fixed-size unpacked array `target` of equivalent elements: element `i`
/// of the container is the target's element at the `i`th index from the
/// left, and a container of another number of elements is a run-time error
/// (IEEE 1800-2023 7.6). Integral elements travel as the stream `{>>{id}}`,
/// which keeps that order (11.4.14.2); elements of any other type are read
/// one by one from the container, which is evaluated once.
pub(in crate::ast) fn assign_to_fixed(
    id: ExprId,
    target: &VariableDimensions,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let container = containers::native_type(id, native, tree, session, dims)?
        .ok_or_else(|| unsupported("assignment of an array that is not dynamically sized"))?;
    let value = array_value(id, native, tree, session, dims)?;
    fixed_from_container(value, &container, target, tree, session, dims)
}

/// The value of fixed-size unpacked array `target` assigned `value`, a
/// dynamically sized array of type `container` (see [`assign_to_fixed`]).
pub(in crate::ast) fn fixed_from_container(
    value: Expr,
    container: &ContainerType,
    target: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Expr> {
    let elements = || {
        unsupported("assignment of a dynamically sized array to a fixed-size one of these elements")
    };
    if container
        .element
        .container()
        .is_some_and(|inner| inner.fixed.is_some())
        || target.string
        || target.real
        || objects::shape_class(target, tree, session, dims).is_some()
        || unpacked_structs::holds_struct(target, tree, session, dims)
        || virtual_interfaces::holds_virtual_interface(target, tree, session, dims)
        || chandles::holds_chandle(target)
    {
        let array = array_compatibility::unpacked_array_sizes(&tree.functions, target, dims)
            .ok_or_else(elements)?;
        return fixed_row_reads(value, container, &array.dims, &session.types);
    }
    if chandles::type_holds_chandle(&container.element) {
        return Err(chandle());
    }
    let (element, count) = fixed_array(target, &tree.functions, dims)?.ok_or_else(elements)?;
    let items = container_items(value, container, &session.types)?;
    Ok(convert(
        heap_stream(items, None, false, None),
        Receiver::Assignment(StreamArg {
            width: element * count,
            ranges: Vec::new(),
            element: Some(element),
        }),
    ))
}

/// Read a fixed destination in its flattened storage order. Each container
/// is evaluated once, including when the source is an indexed expression.
fn fixed_row_reads(
    source: Expr,
    container: &ContainerType,
    sizes: &[usize],
    table: &semantic_types::TyTable,
) -> Converted<Expr> {
    let shape = || unsupported("matching fixed-size array dimensions for element reads");
    let (&count, rest) = sizes.split_first().ok_or_else(shape)?;
    let count =
        u32::try_from(count).map_err(|_| unsupported("fixed-size array of too many elements"))?;
    let mut reads = Vec::new();
    for at in (0..count).rev() {
        let get = containers::call(
            ContainerOp::Get,
            container.layout.clone(),
            vec![source.clone(), Expr::Literal(at.to_string())],
        );
        let read = if rest.is_empty() {
            containers::element_read(container, table, get)
        } else if let Some(inner) = container
            .element
            .container()
            .filter(|inner| inner.fixed.is_some())
        {
            fixed_row_reads(get, inner, rest, table)?
        } else {
            return Err(shape());
        };
        reads.push(read);
    }
    Ok(containers::call(
        ContainerOp::Fixed { count },
        container.layout.clone(),
        vec![source, Expr::Concat(reads)],
    ))
}

/// The stream `value` of fixed-size data `width` bits wide, which fits
/// `target`, in the layout of `target`.
fn pack_fixed(mut value: Expr, width: usize, target: StreamArg) -> Converted<Expr> {
    debug_assert!(width <= target.width);
    if let Expr::Call {
        callee: Callee::Stream(stream),
        ..
    } = &mut value
    {
        stream.targets = vec![target];
    }
    Ok(value)
}

/// Read an unpacked byte sequence in declared order for formatted I/O (21.3.3, 21.3.4.3).
/// Use the already-bound operand so its subscripts and calls run once.
pub(super) fn byte_array_stream(
    id: ExprId,
    value: &Expr,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    native: &Declarations,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let Ok(ty) = expression_types::type_of(tree, session, id, native, dims) else {
        return Ok(None);
    };
    let semantic_types::TyData::Array { kind, element } = session.types.data(ty) else {
        return Ok(None);
    };
    let invalid_sequence = || unsupported("expected a one-dimensional byte sequence");
    if matches!(kind, semantic_types::ArrayKind::Associative { .. })
        || !matches!(session.types.data(*element), semantic_types::TyData::Packed(packed) if packed.keyword == Some("byte") && packed.bits() == 8)
    {
        return Err(invalid_sequence());
    }
    let fixed = match kind {
        semantic_types::ArrayKind::Fixed(range) => Some(range.size()),
        _ => None,
    };
    let items = if let Some(container) = containers::native_type(id, native, tree, session, dims)? {
        container_items(value.clone(), &container, &session.types)?
    } else {
        let width = fixed
            .and_then(|size| usize::try_from(size).ok())
            .and_then(|count| count.checked_mul(8))
            .ok_or_else(invalid_sequence)?;
        vec![Item::Fixed(
            value.clone(),
            StreamArg {
                width,
                ranges: Vec::new(),
                element: Some(8),
            },
        )]
    };
    Ok(Some(heap_stream(items, None, false, None)))
}

/// Capture a byte stream for `$sscanf`, including NUL bytes that a conversion
/// to the SystemVerilog `string` type would strip (21.3.4.3, 6.16).
pub(super) fn scan_bytes(stream: Expr) -> Expr {
    convert(
        stream,
        Receiver::Container(ContainerLayout::byte_sequence()),
    )
}

/// Store a formatted string in a fresh byte sequence, in character order
/// (21.3.3). The destination layout sets the capacity of a bounded queue.
pub(in crate::ast) fn formatted_byte_sequence(value: Expr, target: &ContainerType) -> Expr {
    let stream = heap_stream(
        vec![Item::Dynamic(
            StreamItem::Container {
                layout: ContainerLayout::byte_sequence(),
                range: None,
            },
            vec![value],
        )],
        None,
        false,
        None,
    );
    let bytes = convert(stream, Receiver::Container(target.layout.clone()));
    match target.fixed_size() {
        Some(count) => containers::call(
            system_functions::ContainerOp::New,
            target.layout.clone(),
            vec![Expr::Literal(count.to_string()), bytes],
        ),
        None => bytes,
    }
}

/// Heap stream `stream` converted to `receiver` (11.4.14).
pub(super) fn convert(stream: Expr, receiver: Receiver) -> Expr {
    match receiver {
        Receiver::Fixed(target) => fixed(stream, target, StreamSize::Fits),
        Receiver::Assignment(target) => fixed(stream, target, StreamSize::Assignment),
        Receiver::CastFixed(target) => fixed(stream, target, StreamSize::Cast),
        Receiver::Cast(width) => stream_op(
            StreamOp::ToBits {
                width,
                size: StreamSize::Cast,
            },
            vec![stream],
        ),
        Receiver::CastElements { width, target } => convert(
            stream_op(StreamOp::CheckElements(width), vec![stream]),
            *target,
        ),
        Receiver::WideContainer {
            layout,
            width,
            four_state,
        } => stream_op(
            StreamOp::ToWideContainer {
                layout,
                width,
                four_state,
            },
            vec![stream],
        ),
        Receiver::Container(layout) => stream_op(StreamOp::ToContainer(layout), vec![stream]),
        Receiver::String => stream_op(StreamOp::ToString, vec![stream]),
    }
}

/// Heap stream `stream` converted to fixed-size `target`, whose width the
/// stream's size is checked against as `size` says.
fn fixed(stream: Expr, target: StreamArg, size: StreamSize) -> Expr {
    let bits = stream_op(
        StreamOp::ToBits {
            width: target.width,
            size,
        },
        vec![stream],
    );
    if target.element.is_none() {
        return bits;
    }
    // An unpacked array receives the stream in its layout.
    call(
        Stream {
            args: vec![StreamArg::packed(target.width)],
            slice: None,
            unpack: false,
            targets: vec![target],
        },
        vec![bits],
    )
}

/// How one variable of an unpack target takes its bits from the stream.
pub(in crate::ast) enum Take {
    /// A fixed-size variable.
    Fixed(StreamArg),
    /// A queue or dynamic array resized to hold the unread bits but the
    /// last `reserve`, which the fixed-size variables after it take
    /// (11.4.14.4); `usize::MAX` leaves it empty.
    Rest {
        layout: ContainerLayout,
        reserve: usize,
    },
    /// The elements of a queue or dynamic array that `with` selects: its
    /// value, the first element and the number of elements.
    Range {
        layout: ContainerLayout,
        form: StreamRange,
        operands: Box<[Expr; 3]>,
    },
    /// A string, like [`Take::Rest`].
    String { reserve: usize },
}

/// An assignment to a streaming concatenation (11.4.14.3).
pub(in crate::ast) enum Unpack {
    /// Fixed-size variables, most significant first, and the value they
    /// receive in that layout.
    Fixed(Vec<LValue>, Expr),
    /// Variables some of which are dynamically sized: each takes its bits
    /// in turn from the heap stream `source`, the source put back in the
    /// order that packing the variables gives.
    Dynamic {
        source: Expr,
        targets: Vec<(LValue, Take)>,
    },
}

/// The value variable `take` receives from heap stream `stream`, and the
/// operation that reads its bits after it, if any.
pub(in crate::ast) fn take(stream: &Expr, take: Take) -> (Expr, Option<Expr>) {
    match take {
        Take::Fixed(target) => {
            let width = target.width;
            let bits = stream_op(
                StreamOp::Peek(target.width),
                vec![stream.clone(), Expr::Literal("64'd0".into())],
            );
            let value = if target.element.is_some() {
                call(
                    Stream {
                        args: vec![StreamArg::packed(target.width)],
                        slice: None,
                        unpack: false,
                        targets: vec![target],
                    },
                    vec![bits],
                )
            } else {
                bits
            };
            (
                value,
                Some(stream_op(StreamOp::Skip(width), vec![stream.clone()])),
            )
        }
        Take::Rest { layout, reserve } => (
            stream_op(StreamOp::TakeRest { layout, reserve }, vec![stream.clone()]),
            None,
        ),
        Take::Range {
            layout,
            form,
            operands,
        } => {
            let [current, first, second] = *operands;
            (
                stream_op(
                    StreamOp::TakeRange(layout, form),
                    vec![stream.clone(), current, first, second],
                ),
                None,
            )
        }
        Take::String { reserve } => (
            stream_op(StreamOp::TakeString { reserve }, vec![stream.clone()]),
            None,
        ),
    }
}

/// The free of heap stream `stream`.
pub(in crate::ast) fn free(stream: Expr) -> Expr {
    stream_op(StreamOp::Free, vec![stream])
}

/// An assignment to stream `left` from `right` (11.4.14.3).
pub(in crate::ast) fn unpack(
    left: ExprId,
    right: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Unpack> {
    let (slice, expressions) = parts(left, native, tree, session, dims)?;
    let mut lvalues = Vec::new();
    let mut takes = Vec::new();
    let mut greedy = false;
    let mut pending = expressions.into_iter().rev().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        let (id, range) = match &native.expression(ungroup(id, native)).kind {
            ExprKind::StreamSelect {
                expression,
                dimension,
            } => (*expression, Some(&**dimension)),
            _ => (id, None),
        };
        if is_stream(id, native) {
            if range.is_some() {
                return Err(invalid("with applies to a one-dimensional unpacked array"));
            }
            // A stream that keeps its order unpacks as its operands do.
            let (slice, inner) = parts(id, native, tree, session, dims)?;
            if slice.is_some() {
                return Err(unsupported(
                    "re-ordering streaming concatenation in an unpack target",
                ));
            }
            pending.extend(inner.into_iter().rev());
            continue;
        }
        // An element of a container is a fixed-size variable of the
        // element's type, assigned through its container (7.10).
        if range.is_none()
            && let Some((element, target, ..)) =
                containers::selected_element(id, tree, session, dims)?
            && element == ungroup(id, native)
        {
            let shape = procedural::dimensions_from_type(&target.element);
            check_fixed(&shape, &session.types)?;
            let Receiver::Fixed(target) = receiver(&shape, &session.types, &tree.functions, dims)?
            else {
                unreachable!("a fixed-size variable receives fixed-size data");
            };
            takes.push(Take::Fixed(target));
            lvalues.push(variable_lvalue(id, native, tree, session, dims, false)?);
            continue;
        }
        let shape = dimensions::operand_shape(id, tree, session, dims)?
            .ok_or_else(|| unsupported("streaming concatenation unpack target"))?;
        if let Some(fields) = union_fields(&shape, tree, dims)? {
            let (stride, count) = fixed_array(&shape, &tree.functions, dims)?.unwrap_or((0, 1));
            let target = variable_lvalue(id, native, tree, session, dims, false)?;
            let (first, last) = union_positions(range, &shape, count, tree, session, dims)?;
            for position in first..=last {
                // Out-of-range elements consume their bits but receive no write.
                let Some(index) = usize::try_from(position).ok().filter(|i| *i < count) else {
                    let width = fields.iter().map(|field| field.1).sum();
                    let sink = dims.locator_locals.as_ref().ok_or_else(|| {
                        unsupported("discarded stream bits outside a procedural body")
                    })?;
                    let site = format!("{}.{}.discard", native.expression(id).tokens.start, width);
                    let name = sink.declare(
                        &site,
                        "stream",
                        procedural::vector_type(width, false),
                        tree,
                        session,
                        dims,
                    );
                    takes.push(Take::Fixed(StreamArg::packed(width)));
                    lvalues.push(LValue::Ident(name));
                    continue;
                };
                for &(offset, width, two_state) in &fields {
                    takes.push(Take::Fixed(StreamArg::packed(width)));
                    lvalues.push(stream_field(
                        target.clone(),
                        index * stride + offset,
                        width,
                        two_state,
                    ));
                }
            }
            continue;
        }
        let dynamic = shape.container().is_some() || shape.string;
        if let Some(range) = range {
            let Some(container) = shape.container() else {
                return Err(if shape.unpacked.len() == 1 {
                    unsupported("streaming concatenation with range on a fixed-size unpack target")
                } else {
                    invalid("with applies to a one-dimensional unpacked array")
                });
            };
            let layout = stream_container(container)?;
            let (first, second, form) = dynamic_range(range, native, tree, session, dims)?;
            takes.push(Take::Range {
                layout,
                form,
                operands: Box::new([
                    bind_value(id, native, tree, session, dims, None)?,
                    first,
                    second,
                ]),
            });
            lvalues.push(variable_lvalue(id, native, tree, session, dims, false)?);
            continue;
        }
        if dynamic {
            // The first dynamically sized variable takes all the data the
            // fixed-size variables after it leave; the others stay empty.
            let reserve = if greedy { usize::MAX } else { 0 };
            greedy = true;
            takes.push(match shape.container() {
                Some(container) => Take::Rest {
                    layout: stream_container(container)?,
                    reserve,
                },
                None => Take::String { reserve },
            });
            lvalues.push(variable_lvalue(id, native, tree, session, dims, false)?);
            continue;
        }
        check_fixed(&shape, &session.types)?;
        if let ExprKind::Name(name) = &native.expression(ungroup(id, native)).kind
            && let Some(leaves) =
                unpacked_structs::targets(&instances::normalize_identifier(&name.spelling), dims)
        {
            for leaf in leaves {
                let leaf_shape = dims
                    .get(leaf.name())
                    .ok_or_else(|| unsupported("streaming concatenation unpack target"))?;
                check_fixed(leaf_shape, &session.types)?;
                if !leaf_shape.unpacked.is_empty() {
                    return Err(unsupported(
                        "streaming concatenation into an unpacked structure with array members",
                    ));
                }
                let width = dims
                    .get(leaf.name())
                    .and_then(|shape| patterns::shape_width(&tree.functions, shape, dims))
                    .ok_or_else(|| unsupported("streaming concatenation unpack target"))?;
                takes.push(Take::Fixed(StreamArg::packed(width)));
                lvalues.push(leaf);
            }
            continue;
        }
        if unpacked_structs::holds_struct(&shape, tree, session, dims) {
            return Err(unsupported(
                "streaming concatenation into an unpacked structure member",
            ));
        }
        let Receiver::Fixed(target) = receiver(&shape, &session.types, &tree.functions, dims)?
        else {
            unreachable!("a fixed-size variable receives fixed-size data");
        };
        takes.push(Take::Fixed(target));
        lvalues.push(variable_lvalue(id, native, tree, session, dims, false)?);
    }
    let source = if is_stream(right, native) {
        vec![match packed(right, native, tree, session, dims)? {
            Packed::Fixed(value, width) => Item::Fixed(value, StreamArg::packed(width)),
            Packed::Dynamic(stream) => Item::Dynamic(StreamItem::Stream, vec![stream]),
        }]
    } else {
        operand(right, false, native, tree, session, dims)?
    };
    let fixed = takes.iter().all(|take| matches!(take, Take::Fixed(_)));
    if !fixed || source.iter().any(|item| matches!(item, Item::Dynamic(..))) {
        // A greedy variable leaves the bits of the fixed-size ones after it.
        let mut after = 0usize;
        for take in takes.iter_mut().rev() {
            match take {
                Take::Fixed(target) => after += target.width,
                Take::Rest { reserve, .. } | Take::String { reserve } if *reserve == 0 => {
                    *reserve = after;
                }
                _ => {}
            }
        }
        return Ok(Unpack::Dynamic {
            // Fixed-size variables take the source's leading bits, which
            // alone are put back in order (11.4.14.3).
            source: heap_stream(source, slice, true, fixed.then_some(after)),
            targets: lvalues.into_iter().zip(takes).collect(),
        });
    }
    let targets = takes
        .into_iter()
        .map(|take| match take {
            Take::Fixed(target) => target,
            _ => unreachable!("checked above"),
        })
        .collect::<Vec<_>>();
    let width = targets.iter().map(|target| target.width).sum::<usize>();
    let Some(Item::Fixed(value, arg)) = source.into_iter().next() else {
        unreachable!("a fixed-size source is one item");
    };
    // The source is of bit-stream type: an unpacked array streams its
    // elements in order.
    let (source, arg) = match arg.element {
        Some(_) => {
            let width = arg.width;
            (
                call(
                    Stream {
                        args: vec![arg],
                        slice: None,
                        unpack: false,
                        targets: vec![StreamArg::packed(width)],
                    },
                    vec![value],
                ),
                StreamArg::packed(width),
            )
        }
        None => (value, arg),
    };
    if arg.width < width {
        return Err(invalid(format!(
            "the {}-bit source has fewer bits than the {width}-bit stream",
            arg.width
        )));
    }
    Ok(Unpack::Fixed(
        lvalues,
        call(
            Stream {
                args: vec![arg],
                slice,
                unpack: true,
                targets,
            },
            vec![source],
        ),
    ))
}
