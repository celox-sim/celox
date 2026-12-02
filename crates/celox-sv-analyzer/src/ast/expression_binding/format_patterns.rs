//! `%p`, the assignment pattern format (IEEE 1800-2023 21.2.1.6).
//!
//! The analyzer rewrites each `%p` of a literal format into a conversion the
//! formatter has: an integral value prints as `%0d`, a real as an unformatted
//! real, and a string, enum value, class handle, container or structure
//! (unpacked or packed) as the `%s` of its pattern text. Types whose
//! patterns are not supported yet are rejected.

use std::sync::Arc;

use super::*;
use crate::ast::enums::EnumDomain;
use crate::system_functions::{AggregatePattern, ContainerKind, ContainerLayout, LocatorSource};

/// How `%p` prints a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) enum Pattern {
    Integral,
    String,
    /// A value of an enumerated type, printed by the name of its member.
    Enum(Arc<EnumDomain>),
    /// A class handle, or with its layout a container.
    Handle(Option<ContainerLayout>),
}

/// The conversions of a format that take an argument (21.2.1.2).
const CONVERSIONS: &[u8] = b"bBoOhHxXdDiIcCsStTeEfFgGpPuUzZ";

/// Whether `template` has a `%p` conversion.
pub(in crate::ast) fn has_pattern(template: &[u8]) -> bool {
    let mut found = false;
    let _ = rewrite_template(template, |_| {
        found = true;
        Ok(&b""[..])
    });
    found
}

/// `template` with each `%p` conversion, flags and width included, replaced
/// by the conversion `replace` gives for the index of its argument among the
/// arguments the template converts.
pub(in crate::ast) fn rewrite_template(
    template: &[u8],
    mut replace: impl FnMut(usize) -> Converted<&'static [u8]>,
) -> Converted<Vec<u8>> {
    let mut out = Vec::with_capacity(template.len());
    let mut position = 0;
    let mut index = 0;
    while position < template.len() {
        let byte = template[position];
        if byte != b'%' {
            out.push(byte);
            position += 1;
            continue;
        }
        let start = position;
        position += 1;
        while template
            .get(position)
            .is_some_and(|byte| b"-+ #0".contains(byte))
        {
            position += 1;
        }
        while template.get(position).is_some_and(u8::is_ascii_digit) {
            position += 1;
        }
        if template.get(position) == Some(&b'.') {
            position += 1;
            while template.get(position).is_some_and(u8::is_ascii_digit) {
                position += 1;
            }
        }
        let Some(&spec) = template.get(position) else {
            out.extend_from_slice(&template[start..]);
            break;
        };
        position += 1;
        if matches!(spec, b'p' | b'P') {
            out.extend_from_slice(replace(index)?);
        } else {
            out.extend_from_slice(&template[start..position]);
        }
        if CONVERSIONS.contains(&spec) {
            index += 1;
        }
    }
    Ok(out)
}

/// How `%p` prints native expression `id`, bound as `value` (before its
/// names are renamed).
pub(in crate::ast) fn pattern(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    value: &Expr,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Pattern> {
    let expression = &native.expression(ungroup(id, native)).kind;
    // An enum value: a variable, constant, cast, method, call or conditional
    // of an enumerated type.
    if let Some(domain) = enums::domain(tree, session, id, native, dimensions)? {
        if !rereadable(value) {
            return Err(unsupported("%p of an enum value of a call with effects"));
        }
        return Ok(Pattern::Enum(domain));
    }
    // A conditional has the type of its operands (11.4.11).
    if let ExprKind::Conditional {
        then_expression,
        else_expression,
        ..
    } = expression
        && let Expr::Mux {
            then_expr,
            else_expr,
            ..
        } = value
    {
        // A string literal is integral unless the other operand is a string
        // (5.9, 6.16), and an enum operand is integral unless the other
        // operand has the same enumerated type (11.4.11), which is handled
        // above.
        let mut operand = |id, value| {
            if enums::domain(tree, session, id, native, dimensions)?.is_some() {
                return Ok(Pattern::Integral);
            }
            Ok(
                match pattern(tree, session, id, value, native, dimensions)? {
                    Pattern::String
                        if matches!(&native.expression(ungroup(id, native)).kind,
                        ExprKind::Literal(text) if text.starts_with('"')) =>
                    {
                        Pattern::Integral
                    }
                    pattern => pattern,
                },
            )
        };
        let then_pattern = operand(*then_expression, then_expr)?;
        let else_pattern = operand(*else_expression, else_expr)?;
        return Ok(match (then_pattern, else_pattern) {
            (Pattern::Handle(Some(layout)), _) | (_, Pattern::Handle(Some(layout))) => {
                Pattern::Handle(Some(layout))
            }
            (Pattern::Handle(None), _) | (_, Pattern::Handle(None)) => Pattern::Handle(None),
            (Pattern::String, _) | (_, Pattern::String) => Pattern::String,
            _ => Pattern::Integral,
        });
    }
    // A call of a function of an enumerated type whose members are not
    // known.
    if matches!(expression, ExprKind::Call { expression, .. }
        if direct::function_name(tree, session, *expression, native, dimensions)
            .is_some_and(|name| returns_enum(&name, dimensions, &session.types)))
    {
        return Err(unsupported("%p of an enum value"));
    }
    if strings::string_value(value, dimensions)
        || strings::native_string(tree, session, id, native, dimensions)
        || matches!(expression, ExprKind::Literal(text) if text.starts_with('"'))
    {
        return Ok(Pattern::String);
    }
    if matches!(expression, ExprKind::Literal(text) if text == "null") {
        return Ok(Pattern::Handle(None));
    }
    if let Some(container) = containers::native_type(id, native, tree, session, dimensions)? {
        let element = &container.element;
        if container.element_enumeration(&session.types).enumeration {
            return Err(unsupported("%p of a container of enum values"));
        }
        if matches!(element.kind, TypeKind::Real | TypeKind::Shortreal) {
            return Err(unsupported("%p of a container of real values"));
        }
        if !element.members.is_empty()
            || container.element_is_unpacked_struct(&session.types)
            || element.container().is_some()
            || !element.unpacked_ranges.is_empty()
        {
            return Err(unsupported("%p of a container of aggregate elements"));
        }
        if container.record.is_some() {
            return Err(unsupported(
                "%p of a container of elements wider than 64 bits",
            ));
        }
        if container.key_enumeration(&session.types).enumeration {
            return Err(unsupported("%p of an associative array with enum keys"));
        }
        if container.key_class(&session.types).is_some() {
            return Err(unsupported(
                "%p of an associative array with class handle keys",
            ));
        }
        return Ok(Pattern::Handle(Some(container.layout.clone())));
    }
    if objects::native_class(tree, session, id, native, dimensions).is_some()
        || handle_value(value, &session.types, dimensions)
        || matches!(expression, ExprKind::Call { expression, .. }
            if direct::function_name(tree, session, *expression, native, dimensions)
                .is_some_and(|name| returns_handle(&name, dimensions)))
    {
        return Ok(Pattern::Handle(None));
    }
    // An element selected from or popped off an unpacked array or container
    // has its element type.
    let base = match expression {
        ExprKind::Select { expression, .. } => Some(*expression),
        ExprKind::Call { expression, .. } => match &native
            .expression(ungroup(*expression, native))
            .kind
        {
            ExprKind::Member {
                expression, name, ..
            } if matches!(name.spelling.as_str(), "pop_front" | "pop_back") => Some(*expression),
            _ => None,
        },
        _ => None,
    };
    if let Some(base) = base {
        if let Some(container) = containers::native_type(base, native, tree, session, dimensions)? {
            let element = &container.element;
            if container.element_enumeration(&session.types).enumeration {
                return Err(unsupported("%p of an enum value"));
            }
            if container.element_class(&session.types).is_some() {
                return Ok(Pattern::Handle(None));
            }
            if !element.members.is_empty()
                || container.element_is_unpacked_struct(&session.types)
                || element.container().is_some()
                || !element.unpacked_ranges.is_empty()
            {
                return Err(unsupported("%p of a structure or unpacked array"));
            }
        } else if let Some((shape, indices)) = fixed_selection(id, native, dimensions)
            && !shape.unpacked.is_empty()
        {
            // A selection from a fixed-size unpacked array: an index of each
            // unpacked dimension selects an element, which further selects
            // take bits of; fewer indices, or a slice, leave an array.
            match indices {
                Some(indices) if indices > shape.unpacked.len() => {}
                Some(indices) if indices == shape.unpacked.len() => {
                    let enumeration = shape.enumeration_in(&session.types);
                    if enumeration.domain.is_some() || enumeration.packed {
                        return Err(unsupported("%p of an enum value"));
                    }
                    if !shape.members.is_empty()
                        || unpacked_structs::holds_struct(shape, tree, session, dimensions)
                    {
                        return Err(unsupported("%p of a structure or unpacked array"));
                    }
                }
                _ => return Err(unsupported("%p of a structure or unpacked array")),
            }
        }
    }
    // A cast to, or a call of a function that returns, a structure or an
    // unpacked array.
    let aggregate = |ty: &Type| {
        !ty.members.is_empty() || ty.unpacked_struct().is_some() || !ty.unpacked_ranges.is_empty()
    };
    let aggregate_value = match expression {
        ExprKind::Cast { target, .. } => {
            enums::cast_type(tree, session, *target, native, dimensions)?
                .is_some_and(|ty| aggregate(&ty))
        }
        ExprKind::Call { expression, .. } => {
            direct::function_name(tree, session, *expression, native, dimensions)
                .is_some_and(|name| returns_aggregate(&name, dimensions, aggregate))
        }
        _ => false,
    };
    // A value of unpacked structure type: a variable, member or property.
    if aggregate_value
        || unpacked_structs::value_struct(id, native, tree, session, dimensions).is_some()
        || objects::aggregate_property(tree, session, id, native, dimensions)?.is_some()
    {
        return Err(unsupported("%p of a structure or unpacked array"));
    }
    let checked = |is_enum: bool, aggregate: bool| {
        if is_enum {
            Err(unsupported("%p of an enum value"))
        } else if aggregate {
            Err(unsupported("%p of a structure or unpacked array"))
        } else {
            Ok(Pattern::Integral)
        }
    };
    if let ExprKind::Name(name) = expression
        && let Some(shape) = dimensions.get(&instances::normalize_identifier(&name.spelling))
    {
        let enumeration = shape.enumeration_in(&session.types);
        return checked(
            enumeration.domain.is_some() || enumeration.packed,
            !shape.members.is_empty()
                || unpacked_structs::holds_struct(shape, tree, session, dimensions)
                || !shape.unpacked.is_empty(),
        );
    }
    if let Some((property, _)) = objects::property(tree, session, id, native, dimensions)? {
        let ty = &property.r#type;
        return checked(
            ty.enumeration_in(&session.types).enumeration,
            !ty.members.is_empty()
                || ty.is_unpacked_struct_in(&session.types)
                || !ty.unpacked_ranges.is_empty(),
        );
    }
    Ok(Pattern::Integral)
}

/// The `%p` text of native expression `id`, bound as `value`, as a string
/// expression when it is an unpacked structure, a container of them or of
/// enum values, or an associative array with enum keys: an assignment
/// pattern with named members and enum values printed by name (IEEE
/// 1800-2023 21.2.1.6). `None` for other values, which [`pattern`]
/// classifies.
pub(in crate::ast) fn aggregate_text(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    value: &Expr,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    if let Some(container) = containers::native_type(id, native, tree, session, dimensions)? {
        let element = &container.element;
        let enumeration = container.element_enumeration(&session.types);
        let element = if let Some(aggregate) = container.element_struct(&session.types) {
            Element::Structure(aggregate.clone())
        } else if let Some(domain) = &enumeration.domain
            && element.unpacked_ranges.is_empty()
            && element.container().is_none()
        {
            Element::Enum(domain.clone())
        } else if container.key_enumeration(&session.types).domain.is_some()
            && element.members.is_empty()
            && element.unpacked_ranges.is_empty()
            && element.container().is_none()
            && container.element_class(&session.types).is_none()
            && !enumeration.packed
            && matches!(
                element.kind,
                TypeKind::Bit
                    | TypeKind::Chandle
                    | TypeKind::Logic
                    | TypeKind::Reg
                    | TypeKind::Implicit
            )
        {
            Element::Integral
        } else {
            return Ok(None);
        };
        return container_text(
            tree, session, id, value, &container, &element, native, dimensions,
        )
        .map(Some);
    }
    let Some(aggregate) = unpacked_structs::native_struct(id, native, tree, session, dimensions)?
    else {
        return packed_structure_text(tree, session, id, value, dimensions);
    };
    // A variable or pattern names each member value; other structure values
    // are rejected by `pattern`.
    let Some(leaves) = unpacked_structs::leaf_parts(&aggregate, value) else {
        return Ok(None);
    };
    let mut text = Text::default();
    text.structure(&aggregate, &mut leaves.into_iter(), dimensions)?;
    Ok(Some(text.format()))
}

/// The `%p` text of native expression `id`, bound as `value`, when it is a
/// packed structure: an assignment pattern with named members (IEEE
/// 1800-2023 21.2.1.6). `None` for any other value.
fn packed_structure_text(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    value: &Expr,
    dimensions: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let Some(members) = packed_members(tree, session, id, dimensions)? else {
        return Ok(None);
    };
    // Each member is a select of the value, which is read once for each.
    if !rereadable(value) {
        return Err(unsupported(
            "%p of a packed structure value of a call with effects",
        ));
    }
    let mut text = Text::default();
    text.packed(tree, &members, value, dimensions)?;
    Ok(Some(text.format()))
}

/// The members of the packed structure that native expression `id`
/// denotes: a variable, select, member, cast, pattern or function result of
/// a packed structure type, or a conditional whose arms both have that type
/// (IEEE 1800-2023 11.4.11). The other operators make an integral vector
/// of a packed structure (7.2.1, 11.4), which has no members; `None` then.
fn packed_members(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    dimensions: &PackedDimensions,
) -> Converted<Option<Vec<packed_structs::PackedMember>>> {
    let native = tree.declarations();
    let id = ungroup(id, native);
    match &native.expression(id).kind {
        ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Assignment { .. }
        | ExprKind::Concatenation(_)
        | ExprKind::Replication { .. }
        | ExprKind::Streaming { .. }
        | ExprKind::Literal(_) => return Ok(None),
        ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } => {
            let (then_expression, else_expression) = (*then_expression, *else_expression);
            let then_members = packed_members(tree, session, then_expression, dimensions)?;
            let else_members = packed_members(tree, session, else_expression, dimensions)?;
            return Ok(then_members.filter(|members| else_members.as_ref() == Some(members)));
        }
        // A call of a function binds as bits: the declared return type has
        // the members.
        ExprKind::Call { expression, .. } => {
            if let Some(ty) = direct::function_name(tree, session, *expression, native, dimensions)
                .and_then(|name| {
                    dimensions
                        .functions
                        .get(&name)
                        .and_then(|function| function.return_type.clone())
                        .or_else(|| {
                            dimensions
                                .function_return_types
                                .get(&name)
                                .and_then(|metadata| metadata.pattern_type.clone())
                        })
                })
                .filter(|ty| {
                    !ty.members.is_empty()
                        && ty.unpacked_ranges.is_empty()
                        && ty.packed_ranges.len() == 1
                })
            {
                return Ok(Some(ty.members.clone()));
            }
        }
        _ => {}
    }
    let Some(shape) = dimensions::operand_shape(id, tree, session, dimensions)? else {
        return Ok(None);
    };
    Ok(
        (!shape.members.is_empty() && shape.unpacked.is_empty() && shape.packed.len() == 1)
            .then(|| shape.members.clone()),
    )
}

/// How [`container_text`] prints the elements of a container.
enum Element {
    Structure(Arc<unpacked_structs::UnpackedStruct>),
    Enum(Arc<EnumDomain>),
    /// An integral value, of an associative array with enum keys.
    Integral,
}

/// The `%p` text of `container`, a container of `element` values bound as
/// `value`, visited by an [`AggregatePattern`] loop.
#[allow(clippy::too_many_arguments)]
fn container_text(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    value: &Expr,
    container: &ContainerType,
    element: &Element,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let sink = dimensions.locator_locals.as_ref().ok_or_else(|| {
        unsupported("%p of a container of structures or enum values outside a procedural body")
    })?;
    let key = container.key.as_ref();
    let key_enumeration = container.key_enumeration(&session.types);
    if (key_enumeration.enumeration && key_enumeration.domain.is_none())
        || key_enumeration.packed
        || container.key_class(&session.types).is_some()
    {
        return Err(unsupported(
            "%p of an associative array of structures or enum values with packed enum or class handle keys",
        ));
    }
    if container.record.is_some() && !matches!(element, Element::Structure(_)) {
        return Err(unsupported(
            "%p of a container of elements wider than 64 bits",
        ));
    }
    // The tokens of the argument tell its locals apart from others.
    let tokens = native.expression(id).tokens;
    let site = format!("{}.{}.pattern", tokens.start, tokens.end);
    // An element kept as a record is read through its handle, a structure
    // as its flat value (see `containers::element_member`), and any other
    // as a value of its type.
    let item_type = match &container.record {
        _ if !matches!(element, Element::Structure(_)) => container.element.clone(),
        Some(_) => {
            let mut handle = Type::new(TypeKind::Object);
            handle.packed_ranges.push(PackedRange::new(
                ConstExpr::Literal("31".into()),
                ConstExpr::Literal("0".into()),
            ));
            handle
        }
        None => {
            let mut flat = Type::new(if container.layout.two_state {
                TypeKind::Bit
            } else {
                TypeKind::Logic
            });
            flat.packed_ranges.push(PackedRange::new(
                ConstExpr::Literal((container.layout.width - 1).to_string()),
                ConstExpr::Literal("0".into()),
            ));
            flat
        }
    };
    let string = || type_binding::builtin_type("string", None).expect("string is a builtin type");
    let item = sink.declare(&site, "item", item_type, tree, session, dimensions);
    let index = sink.declare(
        &site,
        "index",
        if container.layout.kind.wildcard_index() {
            string()
        } else {
            key.cloned().unwrap_or_else(procedural::int_type)
        },
        tree,
        session,
        dimensions,
    );
    let text = sink.declare(&site, "text", string(), tree, session, dimensions);
    let item_value = Expr::Ident(item);
    let leaves = match element {
        Element::Structure(aggregate) => aggregate.leaves(),
        Element::Enum(_) | Element::Integral => Vec::new(),
    };
    let leaf_values = leaves
        .iter()
        .enumerate()
        .map(|(position, leaf)| match &container.record {
            Some(record) => classes::object_call(
                ObjectOp::Load(record.fields[position]),
                vec![item_value.clone()],
            ),
            None => Expr::Select {
                expr: Box::new(item_value.clone()),
                msb: ConstExpr::Literal((leaf.offset + leaf.width - 1).to_string()),
                lsb: ConstExpr::Literal(leaf.offset.to_string()),
                signed: leaf.r#type.is_signed,
            },
        })
        .collect::<Vec<_>>();
    // The text of one element, after the text so far and a separator: an
    // associative array labels it with its index (`'{1:'{...}}`).
    let element = |separator: &[u8]| -> Converted<Expr> {
        let mut text_so_far = Text::default();
        text_so_far.template.extend_from_slice(b"%s");
        text_so_far.args.push(Expr::Ident(text.clone()));
        text_so_far.template.extend_from_slice(separator);
        match key {
            None if container.layout.kind.wildcard_index() => {
                text_so_far.template.extend_from_slice(b"%s:");
                text_so_far.args.push(strings::call(
                    StringOp::WildcardKeyText,
                    vec![Expr::Ident(index.clone())],
                ));
            }
            Some(key) if key.kind() == TypeKind::String => {
                text_so_far.template.extend_from_slice(b"\"%s\":");
                text_so_far.args.push(Expr::Ident(index.clone()));
            }
            Some(_) if let Some(domain) = &key_enumeration.domain => {
                text_so_far.template.extend_from_slice(b"%s:");
                text_so_far
                    .args
                    .push(enums::pattern_text(domain, Expr::Ident(index.clone())));
            }
            Some(_) => {
                text_so_far.template.extend_from_slice(b"%0d:");
                text_so_far.args.push(Expr::Ident(index.clone()));
            }
            None => {}
        }
        match element {
            Element::Structure(aggregate) => text_so_far.structure(
                aggregate,
                &mut leaf_values.clone().into_iter(),
                dimensions,
            )?,
            Element::Enum(domain) => {
                text_so_far.template.extend_from_slice(b"%s");
                text_so_far
                    .args
                    .push(enums::pattern_text(domain, item_value.clone()));
            }
            Element::Integral => {
                text_so_far.template.extend_from_slice(b"%0d");
                text_so_far.args.push(item_value.clone());
            }
        }
        Ok(text_so_far.format())
    };
    let first = element(b"")?;
    let next = element(b", ")?;
    let start = Text::literal(b"'{");
    let mut finish = Text::default();
    finish.template.extend_from_slice(b"%s}");
    finish.args.push(Expr::Ident(text.clone()));
    let source = match container.layout.kind {
        ContainerKind::Dynamic
        | ContainerKind::Queue { .. }
        | ContainerKind::Associative { .. } => LocatorSource::Container(container.layout.clone()),
    };
    Ok(classes::object_call(
        ObjectOp::Pattern(AggregatePattern { source }),
        vec![
            value.clone(),
            item_value,
            Expr::Ident(index),
            Expr::Ident(text),
            start.format(),
            first,
            next,
            finish.format(),
        ],
    ))
}

/// A format template and the values it converts.
#[derive(Default)]
struct Text {
    template: Vec<u8>,
    args: Vec<Expr>,
}

impl Text {
    fn literal(bytes: &[u8]) -> Self {
        Self {
            template: bytes.to_vec(),
            args: Vec::new(),
        }
    }

    /// Append the assignment pattern of structure `aggregate` with named
    /// members, whose leaf values `leaves` gives in order.
    fn structure(
        &mut self,
        aggregate: &unpacked_structs::UnpackedStruct,
        leaves: &mut impl std::iter::Iterator<Item = Expr>,
        dimensions: &PackedDimensions,
    ) -> Converted<()> {
        self.template.extend_from_slice(b"'{");
        for (position, member) in aggregate.members().iter().enumerate() {
            if position > 0 {
                self.template.extend_from_slice(b", ");
            }
            self.template.extend_from_slice(member.name.as_bytes());
            self.template.push(b':');
            if let Some(inner) = member.r#type.unpacked_struct() {
                self.structure(inner, leaves, dimensions)?;
                continue;
            }
            let leaf = leaves.next().expect("a value for each leaf");
            let ty = &member.r#type;
            if let Some(domain) = ty.enum_domain()
                && ty.unpacked_ranges.is_empty()
                && ty.container().is_none()
            {
                // A member of a pattern may be any expression.
                if !rereadable(&leaf) {
                    return Err(unsupported("%p of an enum value of a call with effects"));
                }
                self.template.extend_from_slice(b"%s");
                self.args.push(enums::pattern_text(domain, leaf));
                continue;
            }
            if ty.enumeration().is_some() {
                return Err(unsupported("%p of a structure with an enum member"));
            }
            if !ty.members.is_empty() {
                return Err(unsupported(
                    "%p of a structure with a packed structure member",
                ));
            }
            if ty.container().is_some()
                || !ty.unpacked_ranges.is_empty()
                || ty.is_chandle()
                || matches!(ty.kind, TypeKind::Event | TypeKind::Process)
            {
                return Err(unsupported(
                    "%p of a structure with an array, chandle, event or process member",
                ));
            }
            match ty.kind {
                TypeKind::Real | TypeKind::Shortreal => {
                    self.template.extend_from_slice(b"%#g");
                    self.args.push(leaf);
                }
                // A string prints in quotes.
                TypeKind::String => {
                    self.template.extend_from_slice(b"\"%s\"");
                    self.args.push(leaf);
                }
                TypeKind::Object => {
                    let (conversion, value) =
                        pattern_argument(Pattern::Handle(None), leaf, dimensions);
                    self.template.extend_from_slice(conversion);
                    self.args.push(value);
                }
                _ => {
                    self.template.extend_from_slice(b"%0d");
                    self.args.push(leaf);
                }
            }
        }
        self.template.push(b'}');
        Ok(())
    }

    /// Append the assignment pattern of a packed structure with members
    /// `members` and value `value`, with named members (21.2.1.6): a packed
    /// structure member as a pattern again, an enum member by the name of
    /// its value, and any other member as it prints unformatted.
    fn packed(
        &mut self,
        tree: &AnalysisContext<'_>,
        members: &[packed_structs::PackedMember],
        value: &Expr,
        dimensions: &PackedDimensions,
    ) -> Converted<()> {
        // A union, whose members share bits, prints none of them by name,
        // also when it has a single member.
        if members.iter().any(packed_structs::PackedMember::in_union) {
            return Err(unsupported("%p of a packed union"));
        }
        self.template.extend_from_slice(b"'{");
        for (position, member) in members.iter().enumerate() {
            if position > 0 {
                self.template.extend_from_slice(b", ");
            }
            // The name is text of the template, where `%` introduces a
            // conversion: an escaped identifier may hold one (5.6.1).
            for &byte in member.name().as_bytes() {
                if byte == b'%' {
                    self.template.push(b'%');
                }
                self.template.push(byte);
            }
            self.template.push(b':');
            let ty = member.r#type();
            let width = casts::expr_type_from_type(&tree.functions, ty, &dimensions.const_env)
                .ok_or_else(|| unsupported("%p of a packed structure member width"))?
                .width;
            let select = Expr::Select {
                expr: Box::new(value.clone()),
                msb: ConstExpr::Literal((member.offset() + width - 1).to_string()),
                lsb: ConstExpr::Literal(member.offset().to_string()),
                signed: ty.is_signed,
            };
            if !ty.members.is_empty() && ty.packed_ranges.len() == 1 {
                self.packed(tree, &ty.members, &select, dimensions)?;
            } else if let Some(domain) = ty.enum_domain() {
                self.template.extend_from_slice(b"%s");
                self.args.push(enums::pattern_text(domain, select));
            } else if ty.enumeration().is_some() {
                return Err(unsupported("%p of a packed structure with an enum member"));
            } else {
                self.template.extend_from_slice(b"%0d");
                self.args.push(select);
            }
        }
        self.template.push(b'}');
        Ok(())
    }

    /// The string that `$sformatf` makes of the template and its values.
    fn format(self) -> Expr {
        strings::call(
            StringOp::format(1, None),
            std::iter::once(bytes_literal(&self.template))
                .chain(self.args)
                .collect(),
        )
    }
}

/// Whether bound `value` is a class handle: a handle variable or property,
/// an element of a container of handles, a call of a function that returns
/// one, or a conditional with such an operand.
fn handle_value(
    value: &Expr,
    table: &semantic_types::TyTable,
    dimensions: &PackedDimensions,
) -> bool {
    match value {
        Expr::Ident(name) => dimensions
            .get(name)
            .is_some_and(|shape| shape.class_in(table).is_some() && shape.unpacked.is_empty()),
        Expr::Mux {
            then_expr,
            else_expr,
            ..
        } => {
            handle_value(then_expr, table, dimensions) || handle_value(else_expr, table, dimensions)
        }
        Expr::Call {
            callee: Callee::Subroutine(name),
            ..
        } => returns_handle(name, dimensions),
        Expr::Call {
            callee: Callee::Object(op),
            ..
        } => match &**op {
            ObjectOp::Load(field) => {
                field.handle == Some(crate::system_functions::HandleProperty::Object)
            }
            ObjectOp::Container {
                op: ContainerOp::Get | ContainerOp::PopFront | ContainerOp::PopBack,
                layout,
            } => layout.handle == Some(crate::system_functions::HandleProperty::Object),
            _ => false,
        },
        _ => false,
    }
}

/// Whether evaluating bound `value` again has no effects: its calls only
/// read strings, properties or container elements, or have no effects.
pub(super) fn rereadable(value: &Expr) -> bool {
    let mut effects = false;
    lifetimes::visit_calls(value, &mut |callee, _| {
        effects |= match callee {
            Callee::String(_) | Callee::Checked { .. } => false,
            Callee::Object(op) => !matches!(
                **op,
                ObjectOp::Load(_)
                    | ObjectOp::Container {
                        op: ContainerOp::Get,
                        ..
                    }
            ),
            callee => callee.is_effectful(),
        }
    });
    !effects
}

/// Whether function `name` returns a value of an enumerated type whose
/// members are resolved, as its semantic type in `table` tells.
fn returns_enum(
    name: &str,
    dimensions: &PackedDimensions,
    table: &semantic_types::TyTable,
) -> bool {
    let enumerated = |id: Option<semantic_types::TyId>| {
        id.is_some_and(|id| table.enumeration(id) == Some(false) && table.enum_domain(id).is_some())
    };
    dimensions
        .functions
        .get(name)
        .is_some_and(|function| enumerated(function.return_semantic_type))
        || dimensions
            .function_return_types
            .get(name)
            .is_some_and(|metadata| enumerated(metadata.semantic_type))
}

/// The shape of the variable that native selection `id` selects from, and
/// the number of indices that precede the first slice, all of them when
/// there is no slice, or `None` when an unpacked dimension is sliced.
fn fixed_selection<'a>(
    id: ExprId,
    native: &Declarations,
    dimensions: &'a PackedDimensions,
) -> Option<(&'a VariableDimensions, Option<usize>)> {
    let mut selects = Vec::new();
    let mut current = ungroup(id, native);
    let name = loop {
        match &native.expression(current).kind {
            ExprKind::Select {
                expression,
                dimension,
            } => {
                selects.push(matches!(dimension.kind, DimensionKind::Index(_)));
                current = ungroup(*expression, native);
            }
            ExprKind::Name(name) => break name,
            _ => return None,
        }
    };
    let shape = dimensions.get(&instances::normalize_identifier(&name.spelling))?;
    // Outermost select last: the first ones apply to the unpacked dimensions.
    selects.reverse();
    let indices = selects.iter().take_while(|index| **index).count();
    let sliced = indices < selects.len() && indices < shape.unpacked.len();
    Some((shape, (!sliced).then_some(selects.len())))
}

/// Whether function `name` returns a value of a type that `aggregate` holds
/// for.
fn returns_aggregate(
    name: &str,
    dimensions: &PackedDimensions,
    aggregate: impl Fn(&Type) -> bool,
) -> bool {
    dimensions
        .functions
        .get(name)
        .and_then(|function| function.return_type.as_ref())
        .or_else(|| {
            dimensions
                .function_return_types
                .get(name)
                .and_then(|metadata| metadata.pattern_type.as_ref())
        })
        .is_some_and(aggregate)
}

/// Whether function `name` returns a class handle.
fn returns_handle(name: &str, dimensions: &PackedDimensions) -> bool {
    dimensions
        .functions
        .get(name)
        .is_some_and(|function| function.return_handle)
}

/// The conversion that prints `value` as `%p` does, and the argument it
/// converts.
pub(in crate::ast) fn pattern_argument(
    pattern: Pattern,
    value: Expr,
    dimensions: &PackedDimensions,
) -> (&'static [u8], Expr) {
    let quote = || Expr::Literal("8'h22".into());
    match pattern {
        // A real prints as an unformatted `$display` prints it.
        Pattern::Integral if real_value(&value, dimensions) => (b"%#g", value),
        Pattern::Integral => (b"%0d", value),
        Pattern::String => (
            b"%s",
            strings::call(
                StringOp::Concat,
                strings::operands(StringOp::Concat, vec![quote(), value, quote()], dimensions),
            ),
        ),
        Pattern::Enum(domain) => (b"%s", enums::pattern_text(&domain, value)),
        Pattern::Handle(layout) => (
            b"%s",
            strings::call(StringOp::Pattern(layout.map(Box::new)), vec![value]),
        ),
    }
}

/// A literal format and the values it converts, with each `%p` rewritten.
/// `ids` are the native values, `values` the bound ones.
pub(in crate::ast) fn rewrite_format(
    template: &[u8],
    ids: &[ExprId],
    values: &mut [Expr],
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Vec<u8>> {
    rewrite_template(template, |index| {
        let (Some(&id), Some(value)) = (ids.get(index), values.get_mut(index)) else {
            // A conversion without an argument prints nothing.
            return Ok(&b"%0d"[..]);
        };
        if let Some(text) = aggregate_text(tree, session, id, value, native, dimensions)? {
            *value = text;
            return Ok(&b"%s"[..]);
        }
        let pattern = pattern(tree, session, id, value, native, dimensions)?;
        let (conversion, argument) = pattern_argument(
            pattern,
            std::mem::replace(value, Expr::Literal("0".into())),
            dimensions,
        );
        *value = argument;
        Ok(conversion)
    })
}

/// The packed literal of `bytes`, most significant first, as a string
/// literal is (5.9).
pub(in crate::ast) fn bytes_literal(bytes: &[u8]) -> Expr {
    Expr::Literal(format!(
        "{}'h{}",
        (bytes.len() * 8).max(8),
        num_bigint::BigUint::from_bytes_be(bytes).to_str_radix(16)
    ))
}

/// The hierarchical name a `%m` conversion prints in a subroutine: that of
/// the subroutine, not of its caller (IEEE 1800-2023 21.2.1.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ast) enum ScopeName {
    /// A subroutine of a package or the compilation unit, or a method of a
    /// class there: the same wherever it is called from.
    Absolute(String),
    /// A subroutine of a design element, named under the instance that runs
    /// it.
    Relative(String),
}

impl ScopeName {
    pub(in crate::ast) fn format_scope(&self) -> crate::system_functions::FormatScope {
        match self {
            Self::Absolute(name) => crate::system_functions::FormatScope::Absolute(name.clone()),
            Self::Relative(path) => crate::system_functions::FormatScope::Relative(path.clone()),
        }
    }

    /// The name of the scope `segment` that this one holds: a named block
    /// or generate block in it (IEEE 1800-2023 21.2.1.5).
    pub(in crate::ast) fn nested(outer: Option<&Self>, segment: &str) -> Self {
        match outer {
            None => Self::Relative(segment.to_owned()),
            Some(Self::Relative(path)) => Self::Relative(format!("{path}.{segment}")),
            Some(Self::Absolute(path)) => Self::Absolute(format!("{path}.{segment}")),
        }
    }
}

/// `template` with each `%m` naming `scope` rather than the calling
/// instance; unchanged without a scope.
///
/// A display task's format is still the text of its literal, whose escapes
/// are decoded later (`source`): a `\` of an escaped name is escaped
/// there. A format string is already decoded.
pub(in crate::ast) fn scoped_template(
    template: &[u8],
    scope: Option<&ScopeName>,
    source: bool,
) -> Vec<u8> {
    let Some(scope) = scope else {
        return template.to_vec();
    };
    // A `%` of a name stays itself, and so does a `\` of an escaped one.
    let literal = |name: &str| {
        let name = if source {
            name.replace('\\', "\\\\")
        } else {
            name.to_owned()
        };
        name.replace('%', "%%").into_bytes()
    };
    let mut out = Vec::with_capacity(template.len());
    let mut position = 0;
    while position < template.len() {
        if template[position] != b'%' {
            out.push(template[position]);
            position += 1;
            continue;
        }
        let start = position;
        position += 1;
        while position < template.len() && b"-+ #0".contains(&template[position]) {
            position += 1;
        }
        while position < template.len()
            && (template[position].is_ascii_digit() || template[position] == b'.')
        {
            position += 1;
        }
        match template.get(position) {
            Some(b'm' | b'M') => {
                match scope {
                    ScopeName::Absolute(name) => out.extend(literal(name)),
                    ScopeName::Relative(path) => {
                        out.extend_from_slice(b"%m.");
                        out.extend(literal(path));
                    }
                }
                position += 1;
            }
            Some(_) => {
                position += 1;
                out.extend_from_slice(&template[start..position]);
            }
            None => out.extend_from_slice(&template[start..]),
        }
    }
    out
}

/// `$sformatf` of the bound `operands`, a format and its values, whose native
/// expressions are `ids` (21.3.3). A literal format has its `%m` and `%p`
/// conversions rewritten.
pub(in crate::ast) fn format(
    ticks_per_unit: u64,
    ids: &[ExprId],
    mut operands: Vec<Expr>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    native: &Declarations,
    dimensions: &PackedDimensions,
) -> Converted<Expr> {
    let mut literal = false;
    if let Some((&format, values)) = ids.split_first()
        && let ExprKind::Literal(text) = &native.expression(ungroup(format, native)).kind
        && let Some(bytes) = string_literal_bytes(text)
        && let Some((first, rest)) = operands.split_first_mut()
    {
        literal = true;
        let mut template = scoped_template(&bytes, dimensions.scope_name.as_deref(), false);
        if has_pattern(&template) {
            template = rewrite_format(&template, values, rest, tree, session, native, dimensions)?;
        }
        if template != bytes {
            *first = bytes_literal(&template);
        }
    }
    if !literal
        && let (Some(&id), Some(value)) = (ids.first(), operands.first_mut())
        && let Some(stream) =
            streams::byte_array_stream(id, value, tree, session, native, dimensions)?
    {
        *value = streams::convert(stream, streams::Receiver::String);
    }
    // A format read at run time names the scope here in its `%m` there.
    let scope = (!literal)
        .then_some(dimensions.scope_name.as_deref())
        .flatten()
        .map(ScopeName::format_scope);
    Ok(strings::call(
        StringOp::format(ticks_per_unit, scope),
        operands,
    ))
}
