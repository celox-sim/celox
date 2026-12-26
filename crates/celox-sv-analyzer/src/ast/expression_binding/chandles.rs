//! The uses IEEE 1800-2023 6.14 allows for a `chandle`: equality with
//! another chandle or `null`, a Boolean test, and assignment from another
//! chandle or `null`.
use super::*;

/// Whether native expression `id` is a chandle: whatever it is, a
/// variable, an element, a member, a property, a call or a conditional,
/// its type is `chandle` (6.14).
pub(in crate::ast) fn native_chandle(
    tree: &AnalysisContext<'_>,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> bool {
    // An expression is a chandle only if its type, a chandle, has been
    // interned when the declarations' types were bound; most designs have
    // none, and typing each expression asked about is costly.
    if !session.types.has_chandle() {
        // A chandle type that entered the analysis unrecorded would skip
        // every check of its uses: a debug build types the expression
        // anyway and fails if it is one.
        debug_assert!(
            !typed_chandle(tree, id, native, dimensions, session),
            "a chandle type entered the analysis without `TyTable::declare_chandle`"
        );
        return false;
    }
    typed_chandle(tree, id, native, dimensions, session)
}

/// Whether the type of native expression `id` is `chandle`.
fn typed_chandle(
    tree: &AnalysisContext<'_>,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> bool {
    expression_types::type_of(tree, session, id, native, dimensions)
        .is_ok_and(|ty| matches!(session.types.data(ty), semantic_types::TyData::Chandle))
}

/// The shape of variable `id`: a name, or a signal of another scope named
/// by a path. `None` if `id` is no such variable.
fn variable<'a>(
    tree: &AnalysisContext<'_>,
    id: ExprId,
    native: &Declarations,
    dimensions: &'a PackedDimensions,
    session: &mut Session,
) -> Option<&'a VariableDimensions> {
    match &native.expression(id).kind {
        ExprKind::Name(name) => {
            return dimensions.get(&instances::normalize_identifier(&name.spelling));
        }
        ExprKind::Member { .. } => {}
        _ => return None,
    }
    let (mut parts, None) = direct::path(id, native, tree, session, dimensions).ok()? else {
        return None;
    };
    // A member of a structure variable is named by one collapsed path.
    if parts.len() > 1 && !packed_structs::bind_interface_path(tree, &mut parts, dimensions) {
        return None;
    }
    match parts.as_slice() {
        [name] => dimensions.get(name),
        _ => None,
    }
}

/// Whether native expression `id` is a hierarchical name not yet bound to a
/// signal of another scope: the binder reports it, and the analysis that
/// binds it checks its type (IEEE 1800-2023 23.6).
fn unbound_hierarchical(
    tree: &AnalysisContext<'_>,
    id: ExprId,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> bool {
    let id = ungroup(id, native);
    if !matches!(native.expression(id).kind, ExprKind::Member { .. }) {
        return false;
    }
    let Ok((mut parts, None)) = direct::path(id, native, tree, session, dimensions) else {
        return false;
    };
    parts.len() > 1
        && dimensions.get(&parts[0]).is_none()
        && !packed_structs::bind_interface_path(tree, &mut parts, dimensions)
}

fn null(id: ExprId, native: &Declarations) -> bool {
    matches!(&native.expression(ungroup(id, native)).kind, ExprKind::Literal(text) if text == "null")
}

/// Check that memory `memory`, which a file is read into or written from,
/// holds no chandle, also as a structure member: a file holds integral
/// words (6.14, 21.3.4.4, 21.4).
#[inline(never)]
pub(in crate::ast) fn check_memory(
    memory: ExprId,
    tree: &AnalysisContext<'_>,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Converted<()> {
    let native = tree.declarations();
    if session.types.has_chandle()
        && let Ok(ty) = expression_types::type_of(tree, session, memory, native, dimensions)
        && session.types.holds_chandle(ty)
    {
        return Err(illegal("a memory of chandles"));
    }
    let chandle = match containers::native_type(memory, native, tree, session, dimensions)? {
        Some(container) => type_holds_chandle(&container.element),
        // A variable, or a signal of another instance named by a path.
        None => variable(tree, ungroup(memory, native), native, dimensions, session)
            .is_some_and(holds_chandle),
    };
    if chandle {
        return Err(illegal("a memory of chandles"));
    }
    Ok(())
}

/// The error of a bit-select or part-select of a chandle.
pub(super) fn packed_select() -> AnalyzerError {
    illegal("a chandle has no bits to select")
}

fn illegal(detail: impl Into<String>) -> AnalyzerError {
    AnalyzerError::IllegalChandleUse {
        detail: detail.into(),
    }
}

/// The values one binding of an expression may read as chandles. A chandle
/// is not integral: IEEE 1800-2023 6.14 lets one be compared for equality
/// with another chandle or `null`, tested as a Boolean, and assigned to a
/// chandle (passed to a chandle formal, returned as a chandle result, stored
/// as a chandle element or property). The binder checks every value it reads
/// against this list, so any other context, an operand, an index, a count, a
/// cast, an argument of a system subroutine, rejects a chandle without a
/// check of its own. A fixed unpacked array of chandles additionally needs a
/// compatible array destination or an operation that accepts the whole array.
pub(super) struct Permits {
    /// The native expressions that may be chandles.
    granted: Vec<ExprId>,
    /// Whole arrays consumed by aggregate operations.
    arrays: Vec<ExprId>,
}

impl Permits {
    /// The permits of a binding of `root`, which may be a chandle if
    /// `chandle`.
    pub(super) fn new(root: ExprId, chandle: bool) -> Self {
        Self {
            granted: if chandle { vec![root] } else { Vec::new() },
            arrays: Vec::new(),
        }
    }

    /// Let `id` be a chandle.
    pub(super) fn grant(&mut self, id: ExprId) {
        self.granted.push(id);
    }

    /// Only groups and the selected branches of a conditional preserve an
    /// aggregate permission. Its selectors, condition and call arguments keep
    /// their own operand requirements.
    pub(super) fn grant_array(&mut self, root: ExprId, native: &Declarations) {
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            match native.expression(id).kind {
                ExprKind::Group(inner) => pending.push(inner),
                ExprKind::Conditional {
                    then_expression,
                    else_expression,
                    ..
                } => {
                    pending.extend([then_expression, else_expression]);
                }
                _ => self.arrays.push(id),
            }
        }
    }

    /// Let `id` be a chandle if `granted`.
    pub(super) fn grant_if(&mut self, granted: bool, id: ExprId) {
        if granted {
            self.grant(id);
        }
    }

    /// Check value `id`, which the binder reads for a destination of shape
    /// `target`, returning whether it may be a chandle.
    #[inline(never)]
    pub(super) fn check(
        &mut self,
        session: &mut Session,
        id: ExprId,
        target: Option<&VariableDimensions>,
        tree: &AnalysisContext<'_>,
        native: &Declarations,
        dimensions: &PackedDimensions,
    ) -> Converted<bool> {
        // A type query reads no value (20.6).
        let permitted = self.granted.contains(&id)
            || target.is_some_and(receives_chandle)
            || dimensions.type_query;
        let array = target.is_some() || dimensions.type_query || self.arrays.contains(&id);
        if (!permitted || !array)
            && session.types.has_chandle()
            && matches!(
                native.expression(id).kind,
                ExprKind::Name(_)
                    | ExprKind::Select { .. }
                    | ExprKind::Member { .. }
                    | ExprKind::Call { .. }
                    | ExprKind::Cast { .. }
                    | ExprKind::Pattern {
                        target: Some(_),
                        ..
                    }
            )
            && let Ok(ty) = expression_types::type_of(tree, session, id, native, dimensions)
        {
            if !permitted && matches!(session.types.data(ty), semantic_types::TyData::Chandle) {
                return Err(illegal(format!(
                    "chandle `{}` used as a value of another type",
                    native.token_text(native.expression(id).tokens).trim()
                )));
            }
            // Typed destinations check array compatibility in check_array_value.
            // An untyped operand may consume an opaque array only when its
            // enclosing operation has explicitly checked and permitted it.
            if !array && session.types.is_fixed_chandle_array(ty) {
                return Err(illegal(format!(
                    "fixed-size array of chandles `{}` used as a scalar",
                    native.token_text(native.expression(id).tokens).trim()
                )));
            }
        }
        Ok(permitted)
    }

    /// Grant the branches of a conditional that may be a chandle if
    /// `granted`. A conditional is a chandle only if both branches are
    /// chandles or `null` (11.4.11), whatever reads it.
    #[inline(never)]
    pub(super) fn conditional(
        &mut self,
        session: &mut Session,
        granted: bool,
        untyped: Option<ExprId>,
        branches: [ExprId; 2],
        tree: &AnalysisContext<'_>,
        native: &Declarations,
        dimensions: &PackedDimensions,
    ) -> Converted<()> {
        // Without a receiving type, nonintegral branches need equivalent
        // self-determined types (11.4.11). A type query can fail precisely
        // because one branch is an unpacked array and the other is packed.
        if let Some(id) = untyped
            && session.types.has_chandle()
            && branches
                .iter()
                .any(|id| array_operand(*id, native, tree, session, dimensions).is_some())
            && expression_types::type_of(tree, session, id, native, dimensions).is_err()
        {
            return Err(illegal(
                "a conditional of a fixed chandle array and an incompatible value",
            ));
        }
        if !granted {
            return Ok(());
        }
        if branches
            .iter()
            .any(|id| chandle_valued(*id, tree, native, dimensions, session))
            && !branches
                .iter()
                .all(|id| assignable(*id, tree, native, dimensions, session))
        {
            return Err(illegal(
                "a conditional chooses a chandle only with another chandle or null",
            ));
        }
        branches.into_iter().for_each(|id| self.grant(id));
        Ok(())
    }

    /// Grant the operands of binary operator `operator` that may be
    /// chandles: those of a Boolean operator, and those of an equality that
    /// compares a chandle with another chandle or `null`.
    #[inline(never)]
    pub(super) fn binary(
        &mut self,
        session: &mut Session,
        operator: &str,
        left: ExprId,
        right: ExprId,
        tree: &AnalysisContext<'_>,
        native: &Declarations,
        dimensions: &PackedDimensions,
    ) -> Converted<()> {
        if let Some((array, other)) = array_operand(left, native, tree, session, dimensions)
            .map(|ty| (ty, right))
            .or_else(|| {
                array_operand(right, native, tree, session, dimensions).map(|ty| (ty, left))
            })
        {
            if matches!(operator, "==" | "!=" | "===" | "!==")
                && let Ok(other) =
                    expression_types::type_of(tree, session, other, native, dimensions)
                && session.types.assignable_array(array, other).is_ok()
            {
                self.grant_array(left, native);
                self.grant_array(right, native);
                return Ok(());
            }
            return Err(illegal(format!(
                "operator `{operator}` on a fixed-size array of chandles"
            )));
        }
        if operator == "&&"
            || operator == "||"
            || check_equality(operator, left, right, tree, native, dimensions, session)?
        {
            self.grant(left);
            self.grant(right);
        }
        Ok(())
    }
}

/// Whether `operator` compares `left` and `right` as chandles: an equality
/// of a chandle with another chandle or `null` (6.14), as a `case`
/// statement compares its expression with its items (12.5). An equality of
/// a chandle with another value is an error; other operators are left to
/// the binder, which rejects chandle operands.
#[inline(never)]
pub(in crate::ast) fn check_equality(
    operator: &str,
    left: ExprId,
    right: ExprId,
    tree: &AnalysisContext<'_>,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Converted<bool> {
    if !matches!(operator, "==" | "!=" | "===" | "!==") {
        return Ok(false);
    }
    let chandles = [left, right].map(|id| native_chandle(tree, id, native, dimensions, session));
    if !chandles.contains(&true) {
        return Ok(false);
    }
    let mut comparable = |chandle: bool, id: ExprId| {
        chandle || null(id, native) || unbound_hierarchical(tree, id, native, dimensions, session)
    };
    if !(comparable(chandles[0], left) && comparable(chandles[1], right)) {
        return Err(illegal(format!(
            "`{operator}` compares a chandle only with another chandle or null"
        )));
    }
    Ok(true)
}

/// Check write target `root`, which may be a chandle if `chandle`. Like
/// [`Permits`] for values, this is the one check of every target: a chandle
/// is written only by a procedural `=` assignment (6.14), not as a part of
/// a concatenation or stream, by a continuous assignment or an operator.
#[inline(never)]
pub(in crate::ast) fn check_target(
    chandle: bool,
    root: ExprId,
    tree: &AnalysisContext<'_>,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Converted<()> {
    if !chandle && native_chandle(tree, root, native, dimensions, session) {
        return Err(illegal(format!(
            "chandle `{}` written as a variable of another type",
            native.token_text(native.expression(root).tokens).trim()
        )));
    }
    Ok(())
}

/// The check of [`Permits`] for a value `id` that a binder reads without
/// [`direct::bind_value`], such as the name of a delay.
pub(in crate::ast) fn read(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Converted<()> {
    Permits::new(id, false)
        .check(session, id, None, tree, native, dimensions)
        .map(drop)
}

/// Whether data of `shape` holds a chandle, also as a structure member: no
/// integral or bit-stream value (IEEE 1800-2023 6.14, 6.24.3).
pub(in crate::ast) fn holds_chandle(shape: &VariableDimensions) -> bool {
    shape.chandle
        || shape.structure_declaration().is_some_and(|aggregate| {
            aggregate
                .leaves()
                .iter()
                .any(|leaf| leaf.r#type.is_chandle())
        })
}

/// [`holds_chandle`] for data of type `ty`, such as a container element.
pub(in crate::ast) fn type_holds_chandle(ty: &Type) -> bool {
    ty.is_chandle() || holds_chandle(&procedural::dimensions_from_type(ty))
}

/// A conditional selects whole handles. If an ambiguous predicate selects
/// differing branches, each unequal array element takes its default (11.4.11).
pub(super) fn conditional_merge(
    id: ExprId,
    condition: ExprId,
    target: Option<&VariableDimensions>,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Callee>> {
    use semantic_types::{ArrayKind, TyData};
    if !session.types.has_chandle() {
        return Ok(None);
    }
    let native = tree.declarations();
    let Some(mut ty) = expression_types::type_of(tree, session, id, native, dims)
        .ok()
        .or_else(|| target?.type_id(&mut session.types, &tree.functions, &dims.const_env))
    else {
        return Ok(None);
    };
    if !matches!(session.types.data(session.types.fixed_element(ty)), TyData::Chandle)
        || expression_types::type_of(tree, session, condition, native, dims).is_ok_and(|predicate|
            matches!(session.types.data(predicate), TyData::Packed(packed) if !packed.four_state))
    {
        return Ok(None);
    }
    let count = match session.types.data(ty) {
        TyData::Array {
            kind: ArrayKind::Fixed(range),
            ..
        } => range.size(),
        _ => 1,
    };
    let mut width = 64u128;
    while let TyData::Array {
        kind: ArrayKind::Fixed(range),
        element,
    } = session.types.data(ty)
    {
        width = width
            .checked_mul(range.size())
            .ok_or_else(|| unsupported("chandle array conditional width"))?;
        ty = *element;
    }
    let width =
        usize::try_from(width).map_err(|_| unsupported("chandle array conditional width"))?;
    Ok(Some(Callee::ChandleConditional {
        width,
        element_width: width / count as usize,
    }))
}

pub(super) fn array_operand(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Option<semantic_types::TyId> {
    if !session.types.has_chandle() {
        return None;
    }
    expression_types::type_of(tree, session, id, native, dims)
        .ok()
        .filter(|ty| session.types.is_fixed_chandle_array(*ty))
}

pub(in crate::ast) fn check_scalar(
    id: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<()> {
    if array_operand(id, native, tree, session, dims).is_some() {
        return Err(illegal("a fixed-size array of chandles used as a scalar"));
    }
    Ok(())
}

/// Bind the elements of an unpacked concatenation in their chandle context
/// (10.10). A packed integer with the array's storage width cannot stand in
/// for its opaque elements.
pub(super) fn array_concatenation(
    id: ExprId,
    shape: &VariableDimensions,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dims: &PackedDimensions,
) -> Converted<Option<Expr>> {
    let native = tree.declarations();
    if !shape.chandle
        || shape.unpacked.is_empty()
        || !matches!(
            native.expression(ungroup(id, native)).kind,
            ExprKind::Concatenation(_)
        )
    {
        return Ok(None);
    }
    let [range] = shape.unpacked.as_slice() else {
        return Err(unsupported(
            "concatenation into a multidimensional chandle array",
        ));
    };
    let mut declared = type_binding::builtin_type("chandle", None).expect("chandle is a builtin");
    *declared.unpacked_ranges_mut() =
        vec![UnpackedRange::new(range.left.clone(), range.right.clone())];
    let storage = containers::fixed_storage(
        &declared,
        &session.types,
        tree,
        dims,
        "chandle array concatenation",
    )?;
    // A nested array contributes its elements. Check the flattened length
    // when copying the sequence into the fixed destination.
    let value = containers::assignment_value(id, tree, session, dims, &storage)?;
    streams::fixed_from_container(value, &storage, shape, tree, session, dims).map(Some)
}

pub(super) fn check_array_value(
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    id: ExprId,
    dims: &PackedDimensions,
    target: semantic_types::TyId,
) -> Converted<()> {
    if !session.types.has_chandle() {
        return Ok(());
    }
    let native = tree.declarations();
    let target_array = session.types.is_fixed_chandle_array(target);
    // Contextual patterns and unpacked concatenations bind each item to
    // its own destination. Conditional branches receive the same target.
    if matches!(
        native.expression(id).kind,
        ExprKind::Group(_) | ExprKind::Conditional { .. }
    ) || target_array
        && matches!(
            native.expression(id).kind,
            ExprKind::Pattern { target: None, .. } | ExprKind::Concatenation(_)
        )
    {
        return Ok(());
    }
    if let Ok(source) = expression_types::type_of(tree, session, id, native, dims)
        && (target_array || session.types.is_fixed_chandle_array(source))
    {
        assignments::check_types(tree, session, dims, source, target, &|| "assignment".into())?;
    }
    Ok(())
}

/// Whether a destination of shape `shape` receives a chandle.
pub(super) fn receives_chandle(shape: &VariableDimensions) -> bool {
    shape.chandle && shape.unpacked.is_empty() && shape.container().is_none()
}

/// Check that value native expression `value` may be assigned to a target
/// that is a chandle if `target`: only a chandle or `null` (6.14). That a
/// chandle is assigned to no other target the binder checks (see
/// [`Permits`]).
pub(in crate::ast) fn check_assignment(
    target: bool,
    value: ExprId,
    tree: &AnalysisContext<'_>,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> Converted<()> {
    if target && !assignable(value, tree, native, dimensions, session) {
        return Err(illegal(
            "only a chandle or null can be assigned to a chandle",
        ));
    }
    Ok(())
}

/// Whether native expression `id` is a chandle, also as a branch of a
/// conditional.
fn chandle_valued(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> bool {
    let id = ungroup(id, native);
    match &native.expression(id).kind {
        ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } => [*then_expression, *else_expression]
            .iter()
            .any(|branch| chandle_valued(*branch, tree, native, dimensions, session)),
        _ => native_chandle(tree, id, native, dimensions, session),
    }
}

/// Whether native expression `id` may be assigned to a chandle: a chandle,
/// `null`, or a conditional choosing between such values.
fn assignable(
    id: ExprId,
    tree: &AnalysisContext<'_>,
    native: &Declarations,
    dimensions: &PackedDimensions,
    session: &mut Session,
) -> bool {
    let id = ungroup(id, native);
    match &native.expression(id).kind {
        ExprKind::Call { .. } => native_chandle(tree, id, native, dimensions, session),
        ExprKind::Conditional {
            then_expression,
            else_expression,
            ..
        } => {
            assignable(*then_expression, tree, native, dimensions, session)
                && assignable(*else_expression, tree, native, dimensions, session)
        }
        _ => {
            null(id, native)
                || native_chandle(tree, id, native, dimensions, session)
                || unbound_hierarchical(tree, id, native, dimensions, session)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{AnalyzerError, analyze_source};
    use std::path::Path;

    fn analyze(body: &str) -> Result<crate::ir::Ir, AnalyzerError> {
        analyze_source(
            &format!("module Top; {body} endmodule"),
            Path::new("chandle.sv"),
        )
        .map_err(AnalyzerError::into_error)
    }

    #[test]
    fn chandles_are_compared_tested_assigned_and_passed() {
        analyze(
            "chandle a, b; chandle lookup[string];
             class Holder; local chandle h; function bit set(chandle x); h = x; return h != null; endfunction endclass
             function automatic chandle pass(chandle h); return h; endfunction
             export \"DPI-C\" function pass;
             initial begin
                 automatic chandle c = null;
                 automatic Holder holder = new;
                 b = a; c = pass(b); lookup[\"k\"] = c;
                 if (a == b && c === null && !c && (a || b) && a != lookup[\"k\"]) a = null;
                 void'(holder.set(c));
                 if (pass(a) == a && pass(b) != null) b = pass(a);
             end
             import \"DPI-C\" function chandle make();
             import \"DPI-C\" function int read(input chandle h);
             initial if (make() != null && read(make()) == 0) a = make();
             initial void'(make());
             function automatic chandle defaulted(input chandle x = a); return x; endfunction
             initial a = b != null ? pass(b) : null;
             class Registry; static chandle h; endclass
             initial if (Registry::h == a) a = Registry::h;
             bit choose;
             initial if ((choose ? a : b) == a && (choose ? null : a) != null) b = null;
             initial if ((choose ? a : null) && !(choose ? null : b)) b = null;
             function automatic chandle choose_handle(chandle h); return choose ? h : null; endfunction
             function automatic chandle or_null(chandle h = null); return h; endfunction
             chandle q[$];
             class Keeper; chandle h; function new(input chandle a[$]); h = a[0]; endfunction endclass
             initial begin automatic Keeper k = new(q); end
             class KeeperChild extends Keeper; function new(input chandle a[$]); super.new(a); endfunction endclass
             bit clk;
             event e;
             int value;
             initial @(e iff a or posedge clk iff b) value = 1;
             initial value <= @(e iff b or posedge clk iff a) 2;
             initial @(posedge clk iff a) b = null;
             initial @(posedge clk iff !a && b != null) b = null;
             initial begin q.push_back(a); q.push_back(or_null()); a = q[0]; end
             initial begin automatic chandle p[$] = '{a, null}; end
             initial begin q.push_back(a); if (q.pop_front() == a) a = q.pop_back(); end
             class Base; chandle h; function new(chandle x = null); h = x; endfunction endclass
             class Derived extends Base; chandle k = null; function new(chandle y); super.new(y); k = y; endfunction endclass
             initial begin automatic Derived d = new(a); automatic Base e = new(null); end
             initial case (a) null, b: a = null; q[0]: b = null; endcase
             int keyed[chandle];
             initial keyed[a] = 1;
             typedef chandle H;
             H aliased = null;
             typedef struct { chandle h; int x; } Holds;
             Holds holds;
             initial begin holds.h = a; a = holds.h; if (holds.h == a) holds = '{h: null, x: 1}; end
             Holds held[$];
             initial begin held.push_back(holds); a = held[0].h; if (held[0].h != a) a = null; end
             initial begin a = q.pop_front; if (q.pop_back != a) a = null; end
             initial begin q = keyed.find_index() with (item.index == a); q = keyed.find_first_index() with (item.index() != null); end
             initial begin automatic chandle k; if (keyed.first(k)) void'(keyed.next(k)); end
             initial begin q = q.find() with (item != null); q = q.unique(); q.reverse(); end
             initial for (chandle i = null, j = i; i != j; i = null) a = j;
             initial foreach (keyed[k]) begin keyed[k] = 2; a = k; end
             initial begin q = q.min() with (item != null); q = q.unique() with (item); end
             initial begin q.push_back(null); a = q[$]; if (q[$] == a) a = null; end
             function automatic chandle take_ref(ref chandle x[$]); return x[0]; endfunction
             initial a = take_ref(q);
             int sizes; initial sizes = $size(q, 1);
             class Source; function chandle get(); return null; endfunction endclass
             initial begin automatic Source s = new; s.get(); void'(s.get()); end
             initial case (a) default: a = null; endcase",
        )
        .unwrap();
    }

    /// No context needs a check of its own to reject a chandle: the binder
    /// lets one be only where IEEE 1800-2023 6.14 allows it.
    #[test]
    fn unlisted_contexts_reject_chandles() {
        for body in [
            "chandle h; int n; initial n = $clog2(h);",
            "chandle h; int n; initial n = $countones(h);",
            "chandle h; longint b; initial b = $signed(h);",
            "chandle h; int r; initial r = $urandom(h);",
            "chandle h; string s; initial s = $sformatf(\"%d\", h);",
            "chandle h; initial $display(h);",
            "chandle h; longint unsigned b; initial b = h << 1;",
            "chandle h; bit b; initial b = h < h;",
            "chandle h; bit b; initial b = h ^ h;",
            "chandle h; bit b; initial b = -h == 0;",
            "chandle h; bit b; initial wait (h) b = 1;",
            "chandle h; int q[$]; initial q.push_back(h);",
            "chandle h; bit [63:0] w; initial w = h + 0;",
            "chandle h; real r; initial r = h;",
            "chandle h; string s; initial s = h;",
            "chandle h; initial h += 64'd1;",
            "chandle h, g; initial {h, g} = 128'd1;",
            "int a[2]; chandle h; int n; initial n = $left(a, h);",
        ] {
            let result = analyze(body);
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{body}: {result:?}"
            );
        }
        // The Boolean tests and comparisons 6.14 lists.
        analyze(
            "chandle h, g; bit b; int n;
             initial begin
                 if (!h && h == null || g != h) n = 1;
                 while (h) h = null;
                 do h = null; while (h);
                 for (; h; ) h = null;
                 assert (h || !g);
                 b = h ? 1'b1 : 1'b0;
                 b = h === g;
                 b = (h != null) ? h == g : h !== null;
             end",
        )
        .unwrap();
    }

    #[test]
    fn chandle_results_have_no_dimensions() {
        analyze(
            "function automatic chandle pass(chandle h); return h; endfunction
             import \"DPI-C\" function chandle make();
             if ($dimensions(pass(null)) != 0 || $dimensions(make()) != 0) begin : wrong
                 chandle w, v; assign w = v;
             end",
        )
        .unwrap();
        // Container queries count no packed dimension for chandle elements.
        let ir = analyze(
            "chandle q[$]; chandle m[int][$]; chandle a, b; bit choose; int n, k, c;
             initial begin n = $dimensions(q); k = $dimensions(m); c = $dimensions(choose ? a : b); end",
        )
        .unwrap();
        let body = format!("{:?}", ir.modules()[0].initial_processes());
        assert!(
            body.contains(r#"lhs: Ident("n"), rhs: Literal("1")"#)
                && body.contains(r#"lhs: Ident("k"), rhs: Literal("2")"#)
                && body.contains(r#"lhs: Ident("c"), rhs: Literal("0")"#),
            "{body}"
        );
        assert!(
            analyze("if ($dimensions(64'd0) != 0) begin : wrong chandle w, v; assign w = v; end")
                .is_err()
        );
        // A chandle result has 64 bits of storage but no dimension to size.
        let ir = analyze(
            "function automatic chandle pass(chandle h); return h; endfunction
             import \"DPI-C\" function chandle make();
             int b, d, s, t;
             initial begin b = $bits(pass(null)); d = $bits(make()); s = $size(make()); t = $size(pass(null)); end",
        )
        .unwrap();
        // Also where a declaration or generate condition is discovered.
        analyze(
            "function automatic chandle pass(chandle h); return h; endfunction
             import \"DPI-C\" function chandle make();
             if ($size(make()) === 64 || $size(pass(null)) === 64) begin : wrong
                 chandle w, v; assign w = v;
             end",
        )
        .unwrap();
        let body = format!("{:?}", ir.modules()[0].initial_processes());
        assert!(
            body.contains(r#"lhs: Ident("b"), rhs: Literal("64")"#)
                && body.contains(r#"lhs: Ident("d"), rhs: Literal("64")"#)
                && body.contains(r#"lhs: Ident("s"), rhs: Literal("32'bx")"#)
                && body.contains(r#"lhs: Ident("t"), rhs: Literal("32'bx")"#),
            "{body}"
        );
    }

    /// The index of a locator's iterator over an array with chandle keys is
    /// a chandle, whether the query is written with parentheses or without
    /// (7.12.4): it compares with another chandle, and is no integral
    /// operand.
    #[test]
    fn locator_index_queries_of_chandle_keys_are_chandles() {
        for query in ["item.index", "item.index()", "item.index(1)"] {
            analyze(&format!(
                "chandle a; int keyed[chandle]; chandle q[$];
                 initial q = keyed.find_index() with ({query} == a);"
            ))
            .unwrap_or_else(|error| panic!("{query}: {error}"));
            let error = analyze(&format!(
                "chandle a; int keyed[chandle]; chandle q[$];
                 initial q = keyed.find_index() with ({query} + 1 != 0);"
            ))
            .unwrap_err();
            assert!(
                matches!(error, AnalyzerError::IllegalChandleUse { .. }),
                "{query}: {error:?}"
            );
        }
    }

    /// A chandle member of a structure element a locator's iterator names,
    /// a chandle of an interface instance named by its path, and the result
    /// of a method called without parentheses are chandles (6.14, 7.12.1,
    /// 25.5, 13.5.5): they compare with null, and are no integral operands.
    /// A chandle through a virtual interface is checked where virtual
    /// interfaces bind (`virtual_interfaces.rs` of the simulator's tests).
    #[test]
    fn members_paths_and_parenless_calls_are_chandles() {
        let structs = "typedef struct { chandle h; int x; } S; S q[$], r[$];";
        let source = "class Source; function chandle get(); return null; endfunction endclass
                      Source s; int n;";
        for (accepted, rejected) in [
            (
                format!("{structs} initial r = q.find with (item.h == null);"),
                format!("{structs} initial r = q.find with (item.h + 1 != 0);"),
            ),
            (
                "Bus bus(); int n; initial n = bus.h == null ? 1 : 0;".to_owned(),
                "Bus bus(); int n; initial n = bus.h + 1 != 0 ? 1 : 0;".to_owned(),
            ),
            (
                format!("{source} initial n = s.get == null ? 1 : 0;"),
                format!("{source} initial n = s.get + 1 != 0 ? 1 : 0;"),
            ),
        ] {
            let module = |body: &str| {
                format!("interface Bus; chandle h; endinterface module Top; {body} endmodule")
            };
            analyze_source(&module(&accepted), Path::new("chandle.sv"))
                .unwrap_or_else(|error| panic!("{accepted}: {error}"));
            let error = analyze_source(&module(&rejected), Path::new("chandle.sv"))
                .unwrap_err()
                .into_error();
            assert!(
                matches!(error, AnalyzerError::IllegalChandleUse { .. }),
                "{rejected}: {error:?}"
            );
        }
    }

    /// Nested conditionals are classified in time linear in their depth.
    #[test]
    fn nested_conditionals_of_chandles_are_classified_once() {
        let nested = (0..48).fold("h".to_owned(), |inner, _| format!("(c ? {inner} : null)"));
        analyze(&format!(
            "chandle h; bit c, r; initial begin r = {nested} == null; if ({nested}) r = 1; end"
        ))
        .unwrap();
    }

    #[test]
    fn fixed_size_arrays_keep_their_chandle_element_type() {
        for body in [
            "chandle a[2]; int i; initial i = a[1];",
            "chandle a[2][3]; initial a[1][2] = 123;",
            "typedef chandle A[2]; A a; initial a = '{null, 1};",
            "chandle a[2]; initial a[0][1] = 1;",
            "chandle a[2]; initial $writememh(\"handles.hex\", a);",
        ] {
            let result = analyze(body);
            assert!(
                matches!(&result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{body}: {result:?}"
            );
        }
    }

    #[test]
    fn chandle_array_pattern_items_receive_the_corresponding_subarray_type() {
        let declarations = "typedef chandle Row[2]; Row a, m[2]; Row cube[2][2];
                            typedef struct { Row slots; int tag; } S; S s;
                            typedef bit [63:0] Words[2]; Words words;
                            chandle short_row[1], descending[2:1]; bit pick;";
        for statement in [
            "m = '{a, a};",
            "m = '{2{a}};",
            "m = '{0:a, default:descending};",
            "m = '{pick ? a : descending, a};",
            "cube = '{m, m};",
            "cube = '{default:a};",
            "s = '{slots:a, tag:1};",
            "s = '{a, 1};",
        ] {
            analyze(&format!("{declarations} initial {statement}"))
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }
        for statement in [
            "m = '{a, words};",
            "m = '{a, Words'{0, 0}};",
            "m = '{a, 128'b0};",
            "m = '{pick ? a : words, a};",
            "m = '{2{short_row}};",
            "m = '{default:words};",
            "cube = '{a, a};",
            "s = '{slots:words, tag:0};",
            "s = '{slots:a, tag:a};",
        ] {
            assert!(
                analyze(&format!("{declarations} initial {statement}")).is_err(),
                "accepted {statement}"
            );
        }
    }

    #[test]
    fn fixed_chandle_arrays_cannot_be_updated_as_numbers_or_read_from_files() {
        let declarations =
            "typedef chandle Row[2]; Row a, rows[2]; int i, n, fd; bit [127:0] bits;";
        for statement in [
            "a += 1;",
            "bits ^= a;",
            "rows[i] <<= 1;",
            "bits |= rows[i];",
            "++a;",
            "rows[i]--;",
            "i = (bits ^= a);",
            "bits = int'(a);",
            "bits = bits[a];",
            "repeat (a) i++;",
            "case (a) 1: i=1; endcase",
            "{a, i} = '1;",
            "n = $fread(rows[0], fd);",
            "n = $fread(rows[i][0], fd);",
            "$readmemh(\"data.hex\", rows[i]);",
        ] {
            let result = analyze(&format!("{declarations} initial begin {statement} end"));
            assert!(
                matches!(&result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{statement}: {result:?}"
            );
        }
        analyze(&format!(
            "{declarations} initial begin rows[i] = Row'(a); if (a == rows[i]) i=1; end"
        ))
        .unwrap();
        assert!(analyze(&format!("{declarations} initial a = Row'(bits);")).is_err());
        analyze("byte data[2][2]; int n, fd; initial n = $fread(data[1], fd);").unwrap();
    }

    #[test]
    fn container_indices_require_a_scalar_with_chandle_arrays() {
        let decl = "typedef chandle row[2]; row a, rows[2]; int m[int], d[], q[$], h[chandle], n;";
        for stmt in ["n=m[a];", "m[rows[0]]=1;", "n=q[a];", "d[a]=1;", "n=h[a];"] {
            let result = analyze(&format!("{decl} initial {stmt}"));
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{stmt}: {result:?}"
            );
        }
        analyze(&format!(
            "{decl} initial begin h[a[0]]=7; n=h[rows[0][1]]; end"
        ))
        .unwrap();
    }

    #[test]
    fn arrays_can_be_selected_compared_and_discarded_as_aggregates() {
        analyze(
            "typedef chandle Row[2]; Row a, b, rows[$]; bit pick, ok;
            function automatic Row copy(input Row x); return x; endfunction
            class Holder;
                Row field;
                function Row read(); return field; endfunction
            endclass
            Holder h;
            initial begin
                h = new; h.field = a; rows.push_back(b);
                a = copy(rows[0]);
                ok = h.field[1] == rows[0][0] && (pick ? a : b) == (copy(a));
                void'(copy(a)); void'(h.read());
            end",
        )
        .unwrap();
    }

    #[test]
    fn mailbox_messages_and_bounds_cannot_use_chandle_array_storage() {
        let decl = "typedef chandle Row[2]; Row a[2]; mailbox #(longint) m; mailbox #(string) sm; longint v; int n;";
        for statement in [
            "m = new(a)",
            "m.put(a)",
            "m.put(1 ? a[0] : a[1])",
            "m.put(Row'{null,null})",
            "m.put(Row'(a[0]))",
            "m.put(1 ? Row'{null,null} : Row'{null,null})",
            "n = m.try_put(a[0])",
            "m.get(a)",
            "n = m.try_get(a[0])",
            "m.peek(a[0])",
            "n = m.try_peek(a)",
            "sm.put(a[0])",
        ] {
            let result = analyze(&format!("{decl} initial {statement};"));
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{statement}: {result:?}"
            );
        }
        analyze(&format!(
            "{decl} initial begin m = new(1); m.put(a[0][0] == null); m.get(v); end"
        ))
        .unwrap();
    }

    #[test]
    fn enum_navigation_requires_an_integral_count() {
        let decl = "typedef enum {A, B, C} E; E e; chandle a[2][2];";
        for count in ["a", "a[0]", "a[0][0]", "1 ? a[0] : a[1]"] {
            for method in ["next", "prev"] {
                let result = analyze(&format!("{decl} initial e = e.{method}({count});"));
                assert!(
                    matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                    "{method}({count}): {result:?}"
                );
            }
        }
        analyze(&format!(
            "{decl} initial begin e = e.next(a[1][0] != null); e = e.prev(); end"
        ))
        .unwrap();
    }

    #[test]
    fn semaphore_key_counts_require_scalar_integral_values() {
        let decl = "chandle a[2][2]; semaphore s; int n;";
        for call in [
            "s = new(a)",
            "s = new(.keyCount(a[0]))",
            "s.get(a)",
            "s.put(a[0])",
            "n = s.try_get(a[1])",
            "n = s.try_get(a[0][0])",
        ] {
            let result = analyze(&format!("{decl} initial {call};"));
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{call}: {result:?}"
            );
        }
        analyze(&format!("{decl} initial begin s = new(2); s.get(); s.put(a[0][1] == null); n = s.try_get(1); end")).unwrap();
    }

    #[test]
    fn string_characters_and_method_arguments_reject_chandle_arrays() {
        let decl = "chandle a[2][2]; string s; int n;";
        for statement in [
            "n = s[a]",
            "s[a[0]] = 65",
            "s[0] = a",
            "n = s.getc(a[0])",
            "s.putc(a, 65)",
            "s.putc(1, a[0])",
            "s = s.substr(0, a[1])",
            "n = s.compare(a)",
            "s.itoa(a[0])",
            "n = s[a[0][1]]",
        ] {
            let result = analyze(&format!("{decl} initial {statement};"));
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{statement}: {result:?}"
            );
        }
        analyze(&format!("{decl} initial begin n = s[a[0][1] != null]; s[a[1][0] == null] = 65; s.putc(0, s[1]); end")).unwrap();
    }

    #[test]
    fn locator_predicates_require_scalar_chandles() {
        let decl = "chandle a[2][2]; int values[2], found[$];";
        for method in [
            "find",
            "find_index",
            "find_first",
            "find_first_index",
            "find_last",
            "find_last_index",
        ] {
            for predicate in ["a", "a[1]"] {
                let result = analyze(&format!(
                    "{decl} initial found = values.{method}() with ({predicate});"
                ));
                assert!(
                    matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                    "{method} with ({predicate}): {result:?}"
                );
            }
            analyze(&format!(
                "{decl} initial found = values.{method}() with (a[0][1]);"
            ))
            .unwrap();
        }
        analyze(&format!("{decl} initial found = values.find(a) with (a);")).unwrap();
    }

    #[test]
    fn sampled_values_and_written_formals_preserve_array_context() {
        let decl = "typedef chandle Row[2]; Row a, b; bit clk; bit [63:0] bits[2];
            class Writer;
                function void fill(output Row x); x = '{null, null}; endfunction
                function void swap(inout Row x); x = x; endfunction
            endclass Writer w;";
        for predicate in [
            "$stable(a)",
            "$changed(a)",
            "$sampled(a) == b",
            "$past(a, 1, clk) == b",
        ] {
            analyze(&format!(
                "{decl} assert property (@(posedge clk) {predicate});"
            ))
            .unwrap();
        }
        for predicate in ["$sampled(a)", "$past(a, a) == b", "$past(a, 1, b) == a"] {
            assert!(
                analyze(&format!(
                    "{decl} assert property (@(posedge clk) {predicate});"
                ))
                .is_err()
            );
        }
        analyze(&format!(
            "{decl} initial begin w = new; w.fill(a); w.swap(b); end"
        ))
        .unwrap();
        for method in ["fill", "swap"] {
            assert!(
                analyze(&format!(
                    "{decl} initial begin w = new; w.{method}(bits); end"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn concurrent_boolean_operands_check_fixed_chandle_arrays() {
        let declaration = "chandle a[2]; bit clk, ok;";
        for operand in [
            "a",
            "a |-> ok",
            "ok |-> a",
            "ok iff a",
            "disable iff (a) ok",
            "ok ##1 a",
            "ok until a",
            "disable iff (a) (ok ##1 ok)",
        ] {
            let result = analyze(&format!(
                "{declaration} assert property (@(posedge clk) {operand});"
            ));
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{operand}: {result:?}"
            );
        }
        analyze(&format!(
            "{declaration} assert property (@(posedge clk) a[0] != null);"
        ))
        .unwrap();
        assert!(matches!(
            analyze(&format!("{declaration} initial wait(a) ok=1;")),
            Err(AnalyzerError::IllegalChandleUse { .. })
        ));
    }

    #[test]
    fn edge_events_reject_whole_chandle_arrays() {
        let decl = "chandle a[2], rows[2][2]; bit done;";
        for stmt in [
            "initial @(posedge a) done=1;",
            "initial @(negedge rows[0]) done=1;",
            "initial @(edge a) done=1;",
            "always @(posedge a) done<=1;",
            "initial @(posedge a or negedge done) done=1;",
        ] {
            let result = analyze(&format!("{decl} {stmt}"));
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{stmt}: {result:?}"
            );
        }
        analyze(&format!("{decl} initial @(posedge (a[0] != null)) done=1;")).unwrap();
    }

    #[test]
    fn untyped_conditional_chandle_arrays_require_equivalent_branches() {
        let declarations = "typedef chandle A[2:1]; typedef chandle B[-1:0];
                            A a; B b; chandle single[1]; bit pick; bit [127:0] bits;";
        for expr in [
            "(pick ? a : 128'b0) + 1",
            "a == (pick ? 128'b0 : a)",
            "$countones(pick ? (pick ? bits : a) : bits)",
            "(pick ? single : a) == a",
            "(pick ? a : b) + 1",
        ] {
            let result = analyze(&format!("{declarations} initial bits = {expr};"));
            assert!(
                matches!(&result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{expr}: {result:?}"
            );
        }
        analyze(&format!(
            "{declarations} initial begin
                bits = (pick ? a : b) == a;
                a = pick ? b : '{{null, null}};
            end"
        ))
        .unwrap();
    }

    #[test]
    fn fixed_chandle_arrays_require_compatible_operands() {
        let accepted = [
            "chandle a[2]; initial a='1;",
            "chandle a[2]; initial a={128'b1};",
            "chandle a[2]; bit [63:0] b[2]; initial a=b;",
            "chandle a[2]; bit [63:0] hi, lo; initial {hi,lo}=a;",
            "chandle a[2]; bit [63:0] hi, lo; initial {hi,lo}<=a;",
            "chandle a[2][2]; wire [63:0] hi, lo; assign {hi,lo}=a[1];",
            "chandle a[2]; int data[]; initial data=new[a];",
            "chandle a[2]; bit [127:0] b; initial b=a;",
            "chandle a[2]; bit [127:0] b; initial b[127:0]=a;",
            "chandle a[2], c[2]; bit [255:0] b; bit pick; initial b[20+:128]=pick?a:c;",
            "chandle a[2]; wire [255:0] b; assign b[127:0]=a;",
            "chandle a[2]; bit [127:0] b; initial b={>>{a}};",
            "chandle a[2]; chandle h; initial a=h;",
            "chandle a[2]; longint b; initial b=a.sum();",
            "chandle a[2]; initial a.sort();",
            "chandle a[2]; bit n; initial n=(a==null);",
            "chandle a[2]; longint n; initial n=a+1;",
            "chandle a[2]; bit hit; initial hit = 0 inside {[a:1]};",
            "chandle a[2]; bit hit; initial hit = 0 inside {[1:a]};",
            "chandle a[2]; bit hit; initial case (0) inside [a:1]: hit=1; endcase",
            "chandle a[2]; bit hit; initial case (0) inside [1:a]: hit=1; endcase",
            "chandle a[2]; int n; initial n=$countones(a);",
            "chandle a[2][3]; int n; initial n=$signed(a[1]);",
            "typedef chandle row[2]; row a; int n; initial n=$clog2(a);",
            "chandle a[2]; bit n; initial if(a) n=1;",
            "chandle a[2]; bit n; initial n=!a;",
            "chandle a[2]; bit [127:0] b; initial b={a};",
            "chandle a[2]; bit pad; assign {a, pad} = '1;",
            "chandle a[2][3]; bit pad; assign {pad, {pad, a[1]}} = '1;",
        ]
        .into_iter()
        .filter(|body| analyze(body).is_ok())
        .collect::<Vec<_>>();
        assert!(accepted.is_empty(), "{accepted:?}");
    }

    #[test]
    fn method_inputs_receive_fixed_chandle_arrays_in_their_formal_type() {
        let declarations = "typedef chandle Row[2]; Row a; chandle h;
            class C; function int f(input Row x); return x[0]==null; endfunction
            static function int s(input Row x); return x[0]==null; endfunction endclass
            C obj; int n;";
        for call in ["obj.f('1)", "obj.f(.x('0))", "C::s('1)"] {
            assert!(
                analyze(&format!("{declarations} initial n={call};")).is_err(),
                "{call}"
            );
        }
        analyze(&format!(
            "{declarations} initial begin obj=new; n=obj.f(a);
            n=obj.f('{{null,h}}); n=obj.f({{h,null}}); end"
        ))
        .unwrap();
    }

    #[test]
    fn selected_chandle_array_checks_the_source_against_its_element_type() {
        let declarations = "typedef chandle Row[2]; Row rows[2], a; chandle h;
                            bit pick; logic [127:0] bits; int i;";
        for statement in [
            "rows[0] = '1;",
            "rows[i] = '0;",
            "rows[i] <= '1;",
            "rows[0:1] = '1;",
            "rows[i] = bits;",
            "rows[i] = pick ? a : '1;",
            "rows[i] = pick ? '1 : a;",
            "rows[i] = h;",
            "rows[i] = null;",
        ] {
            assert!(
                analyze(&format!("{declarations} initial {statement}")).is_err(),
                "{statement}"
            );
        }
        assert!(analyze(&format!("{declarations} always_comb rows[0] = '1;")).is_err());
        analyze(&format!(
            "{declarations} initial begin
                rows[i] = a;
                rows[i] = pick ? '{{null, null}} : a;
                rows[i][1] = null;
                bits[i+:4] = '1;
            end"
        ))
        .unwrap();
    }

    #[test]
    fn selected_chandle_array_accepts_unpacked_concatenation() {
        analyze(
            "typedef chandle row[2]; row matrix[2]; chandle h; int i;
                 initial begin matrix[i] = {h, null};
                     i = $size(matrix[i]); end",
        )
        .unwrap();
    }

    #[test]
    fn chandles_are_named_chandle() {
        let ir = analyze(
            "chandle h; chandle q[$]; string s, t;
             initial begin s = $typename(h); t = $typename(q); end",
        )
        .unwrap();
        let body = format!("{:?}", ir.modules()[0].initial_processes());
        // "chandle" and "chandle$[$]" (IEEE 1800-2023 20.6.1).
        assert!(
            body.contains(r#"Literal("56'h6368616e646c65")"#)
                && body.contains(r#"Literal("88'h6368616e646c65245b245d")"#),
            "{body}"
        );
    }

    #[test]
    fn other_uses_of_chandles_are_rejected() {
        for body in [
            "chandle a; int i; initial i = a;",
            "chandle a; initial a = 1;",
            "chandle q[$]; int i; initial i = q.pop_front;",
            "int m[int]; chandle h; initial void'(m.first(h));",
            "int m[chandle]; longint unsigned k; initial void'(m.last(k));",
            "chandle q[$]; longint unsigned s; initial s = q.sum();",
            "chandle q[$], r[$]; initial r = q.min();",
            "chandle q[$], r[$]; initial r = q.min() with (item);",
            "chandle q[$]; initial q.sort();",
            "initial for (chandle h = 64'd1; h != null; h = null) begin end",
            "chandle q[$]; int i; initial i = q[$];",
            "typedef struct { chandle h; } S; S q[$]; longint unsigned b; initial b = q[0].h[63:0];",
            "chandle h; longint unsigned b; initial b = {>>{h}};",
            "chandle h; longint unsigned b; initial {>>{h}} = b;",
            "class C; chandle h; endclass C c; longint unsigned b; initial b = {>>{c.h}};",
            "typedef struct { chandle h; } S; S s; bit b; initial b = s.h[0];",
            "class C; chandle h; endclass C c; bit b; initial b = c.h[3];",
            "chandle q[]; initial $writememh(\"handles.hex\", q);",
            "chandle h; bit done; initial #(h) done = 1;",
            "chandle h; bit done; initial #h done = 1;",
            "chandle a[2]; bit done; initial #(a) done = 1;",
            "chandle a[2]; bit done; initial #a done = 1;",
            "chandle a[2][3]; bit done; initial #(0:a[1]:1) done = 1;",
            "chandle a; int i; initial a = i;",
            "chandle a; initial a = a + 1;",
            "chandle a; initial if (a == 0) a = null;",
            "chandle a; int i; initial i = int'(a);",
            "chandle a; initial a += 1;",
            "chandle a; initial @(a) a = null;",
            "chandle a, b; assign a = b;",
            "chandle a; function automatic void f(int x); endfunction initial f(a);",
            "chandle a; int i; function automatic void f(chandle x); endfunction initial f(i);",
            "import \"DPI-C\" function int read(input chandle h); int r; initial r = read(1);",
            "chandle a; function automatic chandle f(); return null; endfunction initial if (f() + 1) a = null;",
            "chandle a; function automatic int number(); return 1; endfunction initial a = number();",
            "import \"DPI-C\" function int read(input chandle h); function automatic int number(); return 1; endfunction int r; initial r = read(number());",
            "chandle a; initial a = a != null ? a : 1;",
            "chandle a = 64'd1;",
            "class C; static chandle h; endclass int i; initial i = C::h;",
            "chandle a, b; bit c; int i; initial i = c ? a : b;",
            "chandle h; bit c; int n; initial if (c ? h : 64'd1) n = 1;",
            "chandle h, g; bit c, d; int n; initial if (c ? (d ? h : g) : 5) n = 1;",
            "chandle h; bit c; int n; initial n = !(c ? 1 : h);",
            "chandle a; initial a++;",
            "chandle a; initial --a;",
            "chandle a; int i; initial i = a++;",
            "chandle a; int i; initial i = 1 + --a;",
            "chandle a; function automatic chandle forge(); return 1; endfunction initial a = forge();",
            "chandle a; function automatic int leak(); return a; endfunction",
            "chandle a; initial a[63:0] = 64'd1;",
            "chandle a; int i; initial i = a[3];",
            "initial begin automatic chandle q[$] = '{64'd1}; end",
            "chandle q[$]; initial q.push_back(64'd1);",
            "chandle a; function automatic chandle forge(input chandle h = 64'd1); return h; endfunction initial a = forge();",
            "chandle a; function automatic int f(input int x = a); return x; endfunction",
            "chandle a; int q[$]; initial a = q.pop_front();",
            "chandle a; chandle q[$]; int n; initial a = q.size();",
            "chandle a; initial a = $urandom();",
            "chandle a; longint unsigned bits; initial bits = {a};",
            "chandle a; longint unsigned bits; initial bits = {1{a}};",
            "chandle a; initial {a} = 64'd1;",
            "class C; chandle h; function new(chandle x); h = x; endfunction endclass initial begin automatic C c = new(64'd1); end",
            "class B; function new(chandle x); endfunction endclass class D extends B; function new(); super.new(64'd1); endfunction endclass",
            "class B; function new(chandle x); endfunction endclass class D extends B(64'd1); endclass",
            "class C; chandle h = 64'd1; endclass",
            "chandle a; bit c; longint unsigned bits; initial bits = c ? a : 64'd0;",
            "chandle a; bit c; initial a = c ? 64'd0 : a;",
            "typedef chandle H; H [1:0] pair;",
            "typedef chandle H; H [1:0] q[$];",
            "typedef chandle H; function automatic void f(H [1:0] x); endfunction",
            "typedef chandle H; class C; H [1:0] p; endclass",
            "chandle a; int i; initial case (i) a: i = 1; endcase",
            "chandle a; initial case (a) 0: a = null; endcase",
            "chandle a; initial casez (a) null: a = null; endcase",
            "chandle a; initial case (a) inside null: a = null; endcase",
            "typedef struct { chandle h; int x; } S; S s; initial s.h = 64'd1;",
            "typedef struct { chandle h; } S; S s; int i; initial i = s.h;",
            "typedef struct { chandle h; } S; S s; initial s.h++;",
            "class C; chandle h; endclass C c; initial begin c = new; c.h += null; end",
            "class C; chandle h; endclass C c; initial begin c = new; c.h++; end",
            "chandle q[$]; initial q[0] += null;",
            "chandle a[string]; initial a[\"k\"] |= null;",
            "typedef struct { chandle h; } S; S s; longint unsigned b; initial b = {s.h};",
        ] {
            let result = analyze(body);
            assert!(
                matches!(
                    &result,
                    Err(AnalyzerError::IllegalChandleUse { .. }
                        | AnalyzerError::IncompatibleUnpackedArray { .. })
                ),
                "{body}: {result:?}"
            );
        }
        for body in [
            "class C; rand chandle h; endclass initial begin automatic C c = new; void'(c.randomize()); end",
            "chandle h; initial void'(std::randomize(h));",
            "typedef chandle H; localparam H P = 64'd1;",
            "typedef chandle H; localparam H Q = null;",
            "class C; chandle h; int x; endclass initial begin automatic C c = new; void'(c.randomize(h)); end",
            "chandle q[$]; int fd, n; initial n = $fread(q, fd);",
            "class C; chandle h; function new(input chandle a[$]); h = a[0]; endfunction endclass bit [63:0] words[$]; initial begin automatic C c = new(words); end",
            "chandle h; function automatic void f(input chandle a[$]); h = a[0]; endfunction bit [63:0] words[$]; initial f(words);",
            "class B; chandle h; function new(input chandle a[$]); h = a[0]; endfunction endclass class D extends B; function new(input bit [63:0] words[$]); super.new(words); endfunction endclass",
            "typedef struct { chandle h; } S; S s; initial void'(std::randomize(s));",
            "typedef chandle H; typedef struct { H [1:0] m; } S; S s;",
            "typedef struct { chandle h; } S; S q[$]; int i; initial i = q[0].h;",
            "chandle h; bit r; initial r = 64'd0 inside {h};",
            "chandle h; bit r; initial r = 64'd0 inside {[h:h]};",
            "chandle h; longint unsigned bits; initial bits = $unsigned(h);",
            "chandle h; initial void'($value$plusargs(\"ptr=%h\", h));",
            "chandle h; int a[2], x; initial x = a[h];",
            "chandle h; int q[$], x; initial x = q[h];",
            "chandle h; int m[int], x; initial x = m[h];",
            "chandle h; int m[chandle], x; initial x = m[0];",
            "chandle h; bit b; always @(posedge h) b = 1'b1;",
            "chandle h; bit b; always_ff @(posedge h) b <= 1'b1;",
            "mailbox #(chandle) m = new; bit [63:0] v; initial m.peek(v);",
            "bit [63:0] words[$]; chandle h; function automatic chandle take(ref chandle x[$]); return x[0]; endfunction initial h = take(words);",
            "chandle q[$]; function automatic void take(ref bit [63:0] x[$]); endfunction initial take(q);",
        ] {
            assert!(analyze(body).is_err(), "{body}");
        }
        // The constraint solver supports no chandle operand.
        for body in [
            "class C; chandle h; rand bit [63:0] bits; constraint leak { bits == h; } endclass initial begin automatic C c = new; void'(c.randomize()); end",
            "class C; chandle h; rand bit [63:0] bits; constraint leak { h != null -> bits == 1; } endclass initial begin automatic C c = new; void'(c.randomize()); end",
        ] {
            let result = analyze(body);
            assert!(
                matches!(&result, Err(AnalyzerError::Unsupported(reason)) if reason.contains("a chandle in a constraint")),
                "{body}: {result:?}"
            );
        }
        for body in [
            "chandle h; bit done; initial @h done = 1;",
            "chandle h; int a[]; initial a = new[h];",
            "chandle h; int a[]; initial a = new[h](a);",
            "chandle q[$]; bit [63:0] b[$]; initial b = {>>{q}};",
            "chandle d[]; bit [63:0] b; initial b = {<<64{d}};",
            "chandle m[int]; bit [63:0] b[$]; initial b = {>>{m}};",
            "chandle q[$]; bit [63:0] b[$]; initial q = {>>{b}};",
            "chandle q[$]; bit [63:0] b[$]; initial {>>{q}} = b;",
            "typedef struct { chandle h; } S; S q[$]; initial q = {>>{64'd1}};",
            "typedef struct { chandle h; } S; S q[$]; longint unsigned b; initial b = q.sum();",
            "typedef struct { chandle h; } S; S d[]; longint unsigned b; initial b = d.xor();",
            "typedef struct { chandle h; } S; S q[$]; bit [63:0] b[$]; initial b = {>>{q}};",
            "chandle h; string src = \"x\", dst; initial dst = {h{src}};",
            "chandle h; string s = \"abc\"; int c; initial c = s[h];",
            "chandle h; string s = \"abc\"; initial s[h] = \"z\";",
            "chandle h; string s = \"abc\"; int c; initial c = s.getc(h);",
            "chandle h; string s = \"abc\"; initial s.putc(h, \"z\");",
            "chandle h; string s = \"abc\", t; initial t = s.substr(h, h);",
            "class C; rand bit [63:0] bits; endclass chandle h; initial begin automatic C c = new; void'(c.randomize() with { bits == h; }); end",
            "typedef chandle H; typedef enum H { BAD = 64'd1 } E;",
            "chandle h; semaphore s; initial s = new(h);",
            "chandle h; semaphore s = new; initial s.put(h);",
            "chandle h; semaphore s = new; initial s.get(h);",
            "chandle h; semaphore s = new; bit ok; initial ok = s.try_get(h);",
            "chandle h; int n; initial repeat (h) n++;",
            "string s = \"abc\"; chandle h; initial h = s.len();",
            "string s = \"abc\"; chandle h; initial h = s.substr(0, 1);",
            "typedef enum { A, B } E; E e; chandle h; initial h = e.first();",
            "semaphore s = new; chandle h; initial h = s.try_get();",
            "class C; rand int x; endclass chandle h; initial begin automatic C c = new; h = c.randomize(); end",
            "class C; endclass C c; chandle h; bit ok; initial ok = $cast(c, h);",
            "class C; endclass C c; chandle h; initial $cast(c, h);",
            "chandle h; mailbox #(int) m; initial m = new(h);",
            "chandle h; mailbox #(bit [63:0]) m = new; initial m.put(h);",
            "chandle h; mailbox #(bit [63:0]) m = new; initial m.get(h);",
            "chandle h; mailbox #(bit [63:0]) m = new; bit ok; initial ok = m.try_peek(h);",
            "mailbox #(int) m = new; chandle h; initial h = m.num();",
            "typedef enum { A, B, C } E; E e; chandle h; initial e = e.next(h);",
            "typedef enum { A, B, C } E; E e; chandle h; initial e = e.prev(h);",
            "int a[2]; chandle h; initial h = a.sum();",
            "bit [63:0] a[2]; chandle h; initial h = a.xor() with (item);",
            "chandle h; initial $fclose(h);",
            "chandle h; initial $fflush(h);",
            "chandle h; initial $fdisplay(h, \"x\");",
            "chandle h; initial $fwrite(h, \"x\");",
            "chandle h; initial $finish(h);",
            "typedef struct { chandle h; } S; S s; initial s = '{h: '{default: 1}};",
            "typedef struct { chandle h; } S; S s; initial s = '{h: '{64'd1}};",
            "chandle h; wire [63:0] bits = h;",
            "typedef struct { chandle h; } S; S s; int fd, n; initial n = $fread(s, fd);",
            "typedef struct { chandle h; } Inner; typedef struct { Inner inner; } Outer; Outer s; int fd, n; initial n = $fread(s.inner, fd);",
            "typedef struct { int x; chandle h; } S; S q[$]; int fd, n; initial n = $fread(q, fd);",
            "typedef struct { chandle h; } S; S s; initial $writememh(\"s.hex\", s);",
        ] {
            let result = analyze(body);
            assert!(
                matches!(result, Err(AnalyzerError::IllegalChandleUse { .. })),
                "{body}: {result:?}"
            );
        }
        // Ports shall not have the chandle data type, also as a structure
        // member (6.14).
        for source in [
            "module Top(input chandle h); endmodule",
            "typedef struct { chandle h; int x; } S; module Top(input S s); endmodule",
            "typedef struct { int x; chandle h; } S; module Top(output S s); endmodule",
            "typedef struct { chandle h; } S; module Top(s); input S s; endmodule",
        ] {
            let result = analyze_source(source, Path::new("chandle_port.sv"));
            assert!(
                matches!(&result, Err(error) if error.to_string().contains("chandle")),
                "{source}: {result:?}"
            );
        }
    }
}
