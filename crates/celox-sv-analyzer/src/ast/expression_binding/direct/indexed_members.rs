//! Writes through alternating array indices and structure member names.
use super::*;
use element_members::{ElementMember, IndexedMember};

/// Bind indices in the caller's scope. A member view changes the layout of
/// the selected variable, but an index may itself refer to that variable.
pub(in crate::ast::expression_binding) fn lvalue(
    element: ElementMember,
    suffix: &[&DimensionKind],
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
    net: bool,
) -> Converted<LValue> {
    let name = element.name;
    let mut prefix = element.prefix;
    let mut view = None;
    let mut origin = None;
    let width =
        |dims: &PackedDimensions| patterns::shape_width(&tree.functions, dims.get(&name)?, dims);
    let mut steps = std::iter::once(element.first)
        .chain(element.nested)
        .peekable();
    while let Some(IndexedMember {
        indices, members, ..
    }) = steps.next()
    {
        let indices = indices
            .into_iter()
            .map(|id| {
                let index = runtime_index_value(id, native, tree, session, dimensions)?;
                Ok(selects::self_determined_index(tree, index, dimensions))
            })
            .collect::<Converted<Vec<_>>>()?;
        let context = view.as_ref().unwrap_or(dimensions);
        if view.is_some() {
            let shape = context.get(&name).ok_or_else(disagreement)?;
            if indices.len() + 1 != shape.unpacked.len() + shape.packed.len() {
                return Err(unsupported(
                    "member of a value that is not a structure or union element",
                ));
            }
        }
        let last = steps.peek().is_none();
        let mut next_view = None;
        let mut leaf_width = None;
        let select = |name: String, dims: &PackedDimensions, strict| {
            if last {
                let place = select_suffix(
                    name, suffix, native, tree, session, dims, dimensions, strict, net,
                )?;
                if origin.is_some() {
                    leaf_width = lvalue_expr_type(&tree.functions, &place, dims).map(|ty| ty.width);
                }
                Ok(place)
            } else {
                next_view = Some(dims.clone());
                Ok(LValue::Ident(name))
            }
        };
        let local = if prefix.is_empty() {
            packed_structs::select_element_member(
                tree,
                name.clone(),
                &members,
                indices,
                context,
                select,
            )?
        } else {
            let mut path = vec![name.clone()];
            path.append(&mut prefix);
            packed_structs::select_member_element_member(
                tree, path, &members, indices, context, select,
            )?
        };
        if last {
            return match origin {
                None => Ok(local),
                Some(base) => place_nested_select(
                    local,
                    base,
                    width(context).ok_or_else(disagreement)?,
                    width(dimensions).ok_or_else(disagreement)?,
                    leaf_width,
                ),
            };
        }
        let LValue::Select { msb, lsb, .. } = local else {
            return Err(disagreement());
        };
        origin = Some(place_if_inside(
            origin.unwrap_or_else(|| const_expr_from_i128(0)),
            lsb,
            msb,
            width(context).ok_or_else(disagreement)?,
            width(dimensions).ok_or_else(disagreement)?,
        ));
        view = next_view;
    }
    Err(disagreement())
}

/// Translate a whole element into the enclosing variable. An out-of-range
/// index at any level stays past the variable, even if the array has siblings.
fn place_if_inside(
    base: ConstExpr,
    low: ConstExpr,
    high: ConstExpr,
    size: usize,
    beyond: usize,
) -> ConstExpr {
    let compare = |left, op, right| ConstExpr::Binary {
        left: Box::new(left),
        op,
        right: Box::new(right),
    };
    let inside = compare(
        compare(low.clone(), BinaryOp::Ge, const_expr_from_i128(0)),
        BinaryOp::LogicAnd,
        compare(high, BinaryOp::Lt, ConstExpr::Literal(size.to_string())),
    );
    ConstExpr::Mux {
        condition: Box::new(inside),
        then_expr: Box::new(selects::add_expr(base, low)),
        else_expr: Box::new(ConstExpr::Literal(beyond.to_string())),
    }
}

/// Shift the leaf selection and its clipping window together. Partial part
/// selects keep the in-range bits without addressing a neighboring element.
fn place_nested_select(
    mut local: LValue,
    base: ConstExpr,
    size: usize,
    beyond: usize,
    width: Option<usize>,
) -> Converted<LValue> {
    let LValue::Select {
        msb, lsb, window, ..
    } = &mut local
    else {
        return Err(disagreement());
    };
    let width = width.ok_or_else(|| unsupported("width of a nested structure member selection"))?;
    let span = ConstExpr::Literal((width - 1).to_string());
    let mut clip = match window.take() {
        Some(window) => window,
        None => SelectWindow::bits(
            0,
            u32::try_from(size - 1).map_err(|_| unsupported("window"))?,
        ),
    };
    let at = match clip.at.take() {
        Some(at) => {
            let end = selects::add_expr((*at).clone(), ConstExpr::Literal(clip.msb.to_string()));
            place_if_inside(base.clone(), *at, end, size, beyond)
        }
        None => base.clone(),
    };
    clip.at = Some(Box::new(at));
    *window = Some(clip);
    *lsb = selects::add_expr(base, lsb.clone());
    *msb = selects::add_expr(lsb.clone(), span);
    Ok(local)
}
