//! Value expressions, without binding or evaluating their operands.
//! Width and signing are self-determined here (11.6.1, 11.8.1); assignment
//! context propagation remains in the existing binding path (11.8.2).
use super::*;
use semantic_types::Packed;

pub(super) fn resolve(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    root: ExprId,
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<TyId> {
    enum Job<'a> {
        Visit(ExprId),
        Unary(&'a str),
        Binary(&'a str),
        Conditional,
        Cast(Cast),
        Copy,
        Assignment,
        /// 11.3.1, 11.4.7, 11.4.9: a logical negation or reduction gives
        /// one bit, whatever its operand's kind.
        OneBitUnary,
        /// 11.4.4 to 11.4.7 and 11.4.13: a relational, equality, logical or
        /// `inside` operation gives one bit, whatever its operands' kinds;
        /// only a case equality cannot give x, and of `inside` the set is no
        /// operand of its own.
        OneBitBinary(&'a str),
    }
    // Every operand is queried through this worklist, so deep expressions
    // do not consume the host stack.
    let mut jobs = vec![Job::Visit(root)];
    let mut results = Vec::new();
    let mut constants = None;
    while let Some(job) = jobs.pop() {
        let ty = match job {
            Job::Visit(id) => {
                let id = ungroup(id, native);
                match &native.expression(id).kind {
                    ExprKind::Literal(text) => literal(&mut session.types, text)?,
                    ExprKind::Unary {
                        operator,
                        expression,
                        ..
                    } => {
                        jobs.push(if is_one_bit_unary(operator) {
                            Job::OneBitUnary
                        } else {
                            Job::Unary(operator)
                        });
                        jobs.push(Job::Visit(*expression));
                        continue;
                    }
                    ExprKind::Binary {
                        left,
                        operator,
                        right,
                    } => {
                        if is_one_bit_binary(operator) {
                            jobs.push(Job::OneBitBinary(operator));
                            if operator != "inside" {
                                jobs.push(Job::Visit(*right));
                            }
                        } else {
                            jobs.push(Job::Binary(operator));
                            jobs.push(Job::Visit(*right));
                        }
                        jobs.push(Job::Visit(*left));
                        continue;
                    }
                    ExprKind::Conditional {
                        condition,
                        then_expression,
                        else_expression,
                    } => {
                        jobs.push(Job::Conditional);
                        jobs.push(Job::Visit(*else_expression));
                        jobs.push(Job::Visit(*then_expression));
                        jobs.push(Job::Visit(*condition));
                        continue;
                    }
                    ExprKind::Cast { target, expression } => {
                        let cast =
                            casting_type(tree, session, *target, native, dims, &mut constants)?;
                        // A declared cast can supply the assignment
                        // context of an operand with no type of its own
                        // (6.24.1, 10.9, 10.10, 11.4.14). Other operands
                        // still need a valid value and size and signing
                        // casts use the operand's type.
                        if let Cast::Declared(declared) = cast
                            && match &native.expression(ungroup(*expression, native)).kind {
                                ExprKind::Streaming { .. }
                                | ExprKind::StreamSelect { .. }
                                | ExprKind::Pattern { target: None, .. }
                                | ExprKind::Tagged { .. } => true,
                                ExprKind::Concatenation(_) => matches!(
                                    session.types.data(declared),
                                    TyData::Array {
                                        kind: ArrayKind::Dynamic | ArrayKind::Queue { .. },
                                        ..
                                    }
                                ),
                                _ => false,
                            }
                        {
                            declared
                        } else {
                            jobs.push(Job::Cast(cast));
                            jobs.push(Job::Visit(*expression));
                            continue;
                        }
                    }
                    ExprKind::Copy(expression) => {
                        jobs.push(Job::Copy);
                        jobs.push(Job::Visit(*expression));
                        continue;
                    }
                    ExprKind::Assignment { left, right, .. } => {
                        jobs.push(Job::Assignment);
                        jobs.push(Job::Visit(*right));
                        jobs.push(Job::Visit(*left));
                        continue;
                    }
                    // Names, selections and calls use the same declaration
                    // query as other consumers. No value binding occurs here.
                    _ => type_of(tree, session, id, native, dims).ok()?,
                }
            }
            Job::Unary(operator) => {
                let operand = results.pop()?;
                unary(&mut session.types, operator, operand)?
            }
            Job::Binary(operator) => {
                let right = results.pop()?;
                let left = results.pop()?;
                binary(&mut session.types, operator, left, right)?
            }
            Job::Conditional => {
                let right = results.pop()?;
                let left = results.pop()?;
                // The predicate does not affect width, signing or real
                // promotion (11.3.1, 11.6.1), but an ambiguous predicate
                // can introduce X into an integral result (11.3.4, 11.4.11).
                let predicate = results.pop()?;
                // Arms of different classes take a class both assign to,
                // which their recorded lineages give (11.4.11 c to e).
                for arm in [left, right] {
                    if !session.types.matches(left, right)
                        && let Some(class) = class_name(&session.types, arm)
                        && !classes::builtin(&class)
                        && let Ok(class) = classes::shared_class(
                            tree,
                            &class,
                            &dims.const_env,
                            &dims.type_aliases,
                            session,
                        )
                    {
                        class.record_lineage(tree, session, &dims.const_env, &dims.type_aliases);
                    }
                }
                conditional(&mut session.types, predicate, left, right)?
            }
            Job::Cast(cast) => cast.apply(&mut session.types, results.pop()?)?,
            Job::Copy => {
                let operand = results.pop()?;
                // A shallow copy has the source's static class type (8.12).
                matches!(session.types.data(operand), TyData::Class(_)).then_some(operand)?
            }
            Job::Assignment => {
                results.pop()?;
                // 11.3.6: an assignment expression has its left operand's
                // type. Ordinary binding checks the lvalue and compatibility.
                results.pop()?
            }
            Job::OneBitUnary => {
                let four_state = four_state_of(&session.types, results.pop()?);
                integral(&mut session.types, 1, false, four_state)?
            }
            Job::OneBitBinary(operator) => {
                let four_state = if operator == "inside" {
                    results.pop()?;
                    true
                } else {
                    let right = four_state_of(&session.types, results.pop()?);
                    let left = four_state_of(&session.types, results.pop()?);
                    !matches!(operator, "===" | "!==") && (left || right)
                };
                integral(&mut session.types, 1, false, four_state)?
            }
        };
        results.push(ty);
    }
    results.pop()
}

pub(super) fn integral(
    table: &mut semantic_types::TyTable,
    width: u128,
    signed: bool,
    four_state: bool,
) -> Option<TyId> {
    let last = i128::try_from(width.checked_sub(1)?).ok()?;
    Some(
        table.intern(TyData::Packed(Packed {
            element: PackedElement::Bits,
            four_state,
            signed,
            signed_element_depth: None,
            dims: vec![Range {
                left: last,
                right: 0,
            }]
            .into(),
            keyword: None,
        })),
    )
}

pub(super) fn literal(table: &mut semantic_types::TyTable, text: &str) -> Option<TyId> {
    if text == "null" {
        return Some(table.intern(TyData::Null));
    }
    // 5.7.1: unbased unsized literals are one bit in a self-determined
    // context. The value parser uses a wider fill value for later coercion.
    if matches!(text, "'0" | "'1" | "'x" | "'X" | "'z" | "'Z") {
        return integral(table, 1, false, true);
    }
    // 5.9: a string literal is an unsigned integer constant, not a string
    // variable. Decode with the binder's decoder, including triple quotes.
    if text.starts_with('"') {
        let bytes = expression_binding::string_literal_bytes(text)?;
        return integral(
            table,
            bytes.len().max(1).checked_mul(8)? as u128,
            false,
            true,
        );
    }
    // 5.7.1: integer constants are logic vectors. The existing metadata
    // parser reads a sized prefix without allocating its (possibly huge) value.
    if let Some((width, signed)) = typecheck::integral_literal_type_metadata(text) {
        return integral(table, width as u128, signed, true);
    }
    // A time literal is a realtime (5.8), equivalent to real (6.12).
    // Its scope fixes the scale of the value, independently of its type.
    if timescales::time_literal_parts(text).is_some()
        || (text.contains(['.', 'e', 'E']) && text.replace('_', "").parse::<f64>().is_ok())
    {
        return Some(table.intern(TyData::Real));
    }
    None
}

fn is_one_bit_unary(operator: &str) -> bool {
    matches!(operator, "!" | "&" | "~&" | "|" | "~|" | "^" | "~^" | "^~")
}

fn is_one_bit_binary(operator: &str) -> bool {
    matches!(
        operator,
        "&&" | "||"
            | "->"
            | "<->"
            | "=="
            | "!="
            | "==="
            | "!=="
            | "==?"
            | "!=?"
            | "<"
            | "<="
            | ">"
            | ">="
            | "inside"
    )
}

fn four_state(data: &TyData) -> bool {
    matches!(data, TyData::Packed(packed) if packed.four_state)
}

/// Whether a value of type `ty` may hold unknown bits, structurally (6.11,
/// 7.2, 7.4): a 4-state integral type, or an array, container, structure or
/// union with a 4-state element or member. An equality of such values may
/// give x (11.4.5).
pub(super) fn four_state_of(table: &semantic_types::TyTable, ty: TyId) -> bool {
    let mut pending = vec![ty];
    while let Some(ty) = pending.pop() {
        match table.data(ty) {
            TyData::Packed(packed) if packed.four_state => return true,
            TyData::Array { element, .. } => pending.push(*element),
            TyData::UnpackedStruct(Decl::Aggregate { members, .. })
            | TyData::UnpackedUnion(Decl::Aggregate { members, .. }) => {
                pending.extend(members.iter().map(|(_, member)| *member));
            }
            _ => {}
        }
    }
    false
}

fn unary(table: &mut semantic_types::TyTable, operator: &str, operand: TyId) -> Option<TyId> {
    let data = table.data(operand).clone();
    if !data.is_numeric() {
        return None;
    }
    match (operator, data) {
        // 11.3.1: unary arithmetic preserves real/shortreal.
        ("+" | "-" | "++" | "--", TyData::Real | TyData::Shortreal) => Some(operand),
        ("!", data) => integral(table, 1, false, four_state(&data)),
        ("&" | "~&" | "|" | "~|" | "^" | "~^" | "^~", TyData::Packed(packed)) => {
            integral(table, 1, false, packed.four_state)
        }
        // 6.19.4: an enum in a numerical expression loses its enum identity.
        // Likewise arithmetic on a packed aggregate yields a vector.
        ("+" | "-" | "~" | "++" | "--", TyData::Packed(packed)) => {
            integral(table, packed.bits(), packed.signed, packed.four_state)
        }
        _ => None,
    }
}

fn binary(
    table: &mut semantic_types::TyTable,
    operator: &str,
    left: TyId,
    right: TyId,
) -> Option<TyId> {
    let left = table.data(left).clone();
    let right = table.data(right).clone();
    if !left.is_numeric() || !right.is_numeric() {
        return None;
    }
    let four_state = four_state(&left) || four_state(&right);
    // 11.3.1, 11.6.1: logical and relational results are one unsigned bit.
    if matches!(
        operator,
        "&&" | "||" | "->" | "<->" | "==" | "!=" | "<" | "<=" | ">" | ">="
    ) {
        return integral(table, 1, false, four_state);
    }
    // 11.3.1: only arithmetic operators support real operands; real takes
    // precedence over shortreal. Integer-only operators must not be guessed.
    if !matches!((&left, &right), (TyData::Packed(_), TyData::Packed(_))) {
        if !matches!(operator, "+" | "-" | "*" | "/" | "**") {
            return None;
        }
        return Some(table.intern(
            if matches!(left, TyData::Real) || matches!(right, TyData::Real) {
                TyData::Real
            } else {
                TyData::Shortreal
            },
        ));
    }
    let (TyData::Packed(left), TyData::Packed(right)) = (left, right) else {
        unreachable!()
    };
    match operator {
        // 11.4.6: case equality cannot yield x. Wildcard equality may.
        "===" | "!==" => integral(table, 1, false, false),
        "==?" | "!=?" => integral(table, 1, false, four_state),
        // 11.6.1: shift counts and exponents are self-determined, and do not
        // widen the result or change its signing.
        "<<" | ">>" | "<<<" | ">>>" | "**" => integral(
            table,
            left.bits(),
            left.signed,
            four_state || operator == "**",
        ),
        "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "^~" | "~^" => integral(
            table,
            left.bits().max(right.bits()),
            left.signed && right.signed,
            // 11.3.4: division/modulus can yield x even for 2-state operands.
            four_state || matches!(operator, "/" | "%"),
        ),
        _ => None,
    }
}

/// A cast's declared type or its transformation of an integral operand.
/// This query establishes a result type, not cast compatibility. The dedicated
/// cast relation and its validation belong to stage 6.
enum Cast {
    Declared(TyId),
    Size(u128),
    Signing(bool),
    Const,
}
impl Cast {
    fn apply(self, table: &mut semantic_types::TyTable, operand: TyId) -> Option<TyId> {
        match self {
            Self::Declared(target) => Some(target),
            Self::Const => Some(operand),
            Self::Size(_) | Self::Signing(_) => {
                let TyData::Packed(packed) = table.data(operand).clone() else {
                    return None;
                };
                let (width, signed) = match self {
                    Self::Size(width) => (width, packed.signed),
                    Self::Signing(signed) => (packed.bits(), signed),
                    _ => unreachable!(),
                };
                // 6.24.1: exactly one packed dimension, preserving the
                // operand's state domain, without enum/aggregate identity.
                integral(table, width, signed, packed.four_state)
            }
        }
    }
}

fn casting_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    target: ExprId,
    native: &Declarations,
    dims: &PackedDimensions,
    constants: &mut Option<Box<Session>>,
) -> Option<Cast> {
    let target = ungroup(target, native);
    if let ExprKind::Name(name) = &native.expression(target).kind {
        match name.spelling.as_str() {
            "const" => return Some(Cast::Const),
            "signed" => return Some(Cast::Signing(true)),
            "unsigned" => return Some(Cast::Signing(false)),
            _ => {}
        }
    }
    // Common literal sizes and predefined types require no constant-binding
    // session or type-table clone. Only dependent ranges/sizes need one.
    if let ExprKind::Literal(text) = &native.expression(target).kind
        && let Ok(size) = text.parse::<i128>()
    {
        return (size > 0).then_some(Cast::Size(u128::try_from(size).ok()?));
    }
    let ty = if let ExprKind::Type(id) = native.expression(target).kind {
        let data = native.data_type(id);
        if let celox_sv_syntax::DataTypeKind::Builtin(name) = &data.kind
            && data.packed_dimensions.is_empty()
        {
            type_binding::builtin_type_in(&mut session.types, name, data.signed)?
        } else {
            let constants = constants.get_or_insert_with(|| Box::new(constant_session(session)));
            type_binding::binding::bind_in(id, native, tree, constants, dims).ok()??
        }
    } else if let Some(ty) = expression_binding::callable_name(tree, target, native)
        .and_then(|name| dims.type_aliases.get(&name))
    {
        ty.clone()
    } else if let Ok(Some(class)) =
        expression_binding::named_class(tree, session, target, native, dims)
    {
        // A class, a specialization `C#(...)`, a class of a package or of a
        // class scope, as a type name resolves them (8.25, 26.3).
        let id = classes::handle_type_id(&mut session.types, &class);
        return Some(Cast::Declared(id));
    } else {
        // The cast size is a constant, unlike the value being cast. Resolve
        // it in an isolated session, as for constant selection bounds.
        let value =
            constant_binding::bind_query(target, native, tree, session, dims, constants).ok()??;
        let size = eval_ast_const_expr(&tree.functions, &value, &dims.const_env)?;
        return (size > 0).then_some(Cast::Size(u128::try_from(size).ok()?));
    };
    let id = semantic_types::of_type(&mut session.types, &tree.functions, &ty, &dims.const_env)?;
    Some(Cast::Declared(id))
}

fn conditional(
    table: &mut semantic_types::TyTable,
    predicate: TyId,
    left: TyId,
    right: TyId,
) -> Option<TyId> {
    let predicate_four_state = four_state(table.data(predicate));
    // 11.4.11: arms of the same enumerated type give that type, which an
    // enum variable takes (6.19.3).
    if table.matches(left, right) && table.is_enum(left) {
        return Some(left);
    }
    // 11.3.4, 11.4.11: differing branch bits merge to X for an ambiguous
    // predicate. Promote even matching two-state integral branch types.
    if predicate_four_state
        && let (TyData::Packed(a), TyData::Packed(b)) = (table.data(left), table.data(right))
        && (!a.four_state || !b.four_state)
    {
        let (width, signed) = (a.bits().max(b.bits()), a.signed && b.signed);
        return integral(table, width, signed, true);
    }
    // 11.4.11: matching branch types preserve named enums/aggregates, arrays
    // and handles; no value or constant-predicate folding chooses a branch.
    // Equivalent fixed arrays can have different bounds (6.22.2).
    // The conditional has the first operand's ranges in either case.
    if table.matches(left, right)
        || table.fixed_element(left) != left && table.equivalent(left, right)
    {
        return Some(left);
    }
    match (table.data(left).clone(), table.data(right).clone()) {
        (TyData::Packed(a), TyData::Packed(b)) => integral(
            table,
            a.bits().max(b.bits()),
            a.signed && b.signed,
            predicate_four_state || a.four_state || b.four_state,
        ),
        (TyData::Real, TyData::Packed(_) | TyData::Shortreal)
        | (TyData::Packed(_) | TyData::Shortreal, TyData::Real) => Some(table.intern(TyData::Real)),
        (TyData::Shortreal, TyData::Packed(_)) | (TyData::Packed(_), TyData::Shortreal) => {
            Some(table.intern(TyData::Shortreal))
        }
        // 11.4.11 b: null does not change the other branch's class type,
        // nor a chandle's, which only another chandle or null joins (6.14).
        (TyData::Null, TyData::Class(_) | TyData::Chandle) => Some(right),
        (TyData::Class(_) | TyData::Chandle, TyData::Null) => Some(left),
        // 11.4.11 c, d: the class of the arm the other assigns to; e: else
        // the closest base class both derive from.
        (TyData::Class(_), TyData::Class(_)) => {
            if table.assignable_handle(left, right).is_ok() {
                Some(right)
            } else if table.assignable_handle(right, left).is_ok() {
                Some(left)
            } else {
                let bases = table.base_classes(left);
                table
                    .base_classes(right)
                    .into_iter()
                    .find(|base| bases.contains(base))
            }
        }
        // Other nonmatching nonintegral branches need contextual checking;
        // this singular-type query must not arbitrarily pick one branch.
        _ => None,
    }
}

/// The type that the target of typed assignment pattern `target'{...}`
/// names (10.9), as a cast to it would.
pub(super) fn pattern_type(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    target: ExprId,
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<TyId> {
    match casting_type(tree, session, target, native, dims, &mut None)? {
        Cast::Declared(id) => Some(id),
        _ => None,
    }
}

enum ConcatPart {
    String,
    Packed { width: u128, four_state: bool },
}

/// The type of `{a, b, ...}` (11.4.12): of string items a string, of
/// integral items an unsigned vector of their widths' sum. Zero-count
/// replications `{0{...}}` inside a concatenation have width zero and are
/// ignored as long as the concatenation has positive total width (11.4.12.1).
/// An empty or zero-width concatenation is no value of a self-determined type.
pub(super) fn concatenation(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    items: &[ExprId],
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<TyId> {
    let mut width = 0u128;
    let mut four_state = false;
    let mut string = false;
    for item in items {
        let item = ungroup(*item, native);
        let part = match &native.expression(item).kind {
            ExprKind::Replication { count, expressions } => {
                replication_part(tree, session, *count, expressions, native, dims)?
            }
            _ => {
                let ty = type_of(tree, session, item, native, dims).ok()?;
                match session.types.data(ty) {
                    TyData::String => ConcatPart::String,
                    TyData::Packed(packed) => ConcatPart::Packed {
                        width: packed.bits(),
                        four_state: packed.four_state,
                    },
                    _ => return None,
                }
            }
        };
        match part {
            ConcatPart::String => string = true,
            ConcatPart::Packed {
                width: item_width,
                four_state: item_four_state,
            } => {
                width = width.checked_add(item_width)?;
                four_state |= item_four_state;
            }
        }
    }
    if string {
        return Some(session.types.intern(TyData::String));
    }
    integral(&mut session.types, width, false, four_state)
}

fn replication_part(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    count: ExprId,
    items: &[ExprId],
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<ConcatPart> {
    // The count is a constant, resolved in an isolated session as cast
    // sizes are.
    let value =
        constant_binding::bind_query(count, native, tree, session, dims, &mut None).ok()??;
    let count = u128::try_from(eval_ast_const_expr(
        &tree.functions,
        &value,
        &dims.const_env,
    )?)
    .ok()?;
    let inner = concatenation(tree, session, items, native, dims)?;
    match session.types.data(inner) {
        TyData::String => Some(ConcatPart::String),
        TyData::Packed(_) if count == 0 => Some(ConcatPart::Packed {
            width: 0,
            four_state: false,
        }),
        TyData::Packed(packed) => Some(ConcatPart::Packed {
            width: packed.bits().checked_mul(count)?,
            four_state: packed.four_state,
        }),
        _ => None,
    }
}

/// The type of `{n{a, b, ...}}` (11.4.12.1): the concatenation's, `n` times
/// as wide; `n` is constant. A standalone zero-count integral replication
/// has no valid type.
pub(super) fn replication(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    count: ExprId,
    items: &[ExprId],
    native: &Declarations,
    dims: &PackedDimensions,
) -> Option<TyId> {
    match replication_part(tree, session, count, items, native, dims)? {
        ConcatPart::String => Some(session.types.intern(TyData::String)),
        ConcatPart::Packed { width, four_state } => {
            integral(&mut session.types, width, false, four_state)
        }
    }
}
