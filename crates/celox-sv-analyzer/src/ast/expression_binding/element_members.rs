//! Member selects of elements of fixed arrays, such as `m[i].y`.

use super::*;
use semantic_types::{ArrayKind, Packed, PackedElement, TyData};

/// A member select of an element of a fixed array variable: the
/// variable, the index of each array dimension, outermost first,
/// and the member path in the element.
pub(in crate::ast) struct ElementMember {
    pub name: String,
    /// The member path from the variable to the array, when the array is
    /// a member of a packed structure variable, as `regs` of `s.regs[i].q`.
    pub prefix: Vec<String>,
    pub first: IndexedMember,
    /// Further indexed members, from the first selected field outwards.
    pub nested: Vec<IndexedMember>,
}

pub(in crate::ast) struct IndexedMember {
    pub element: ExprId,
    pub indices: Vec<ExprId>,
    pub members: Vec<String>,
}

/// The member select `root` of an element of a fixed-size array
/// variable of a structure or union type, such as `m[i].y`, if it is
/// one. The index selects take elements of the variable (IEEE 1800-2023
/// 7.4.5) and the member selects then select from the element (7.2.1, 7.3.1),
/// so the indices need not be constant, unlike those of a hierarchical name
/// (23.6).
pub(in crate::ast) fn element_member(
    root: ExprId,
    native: &Declarations,
    tree: &AnalysisContext<'_>,
    session: &mut Session,
    dimensions: &PackedDimensions,
) -> Option<ElementMember> {
    let mut id = ungroup(root, native);
    let mut members = Vec::new();
    while let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(id).kind
    {
        if separator != "." {
            return None;
        }
        members.push(instances::normalize_identifier(&name.spelling));
        id = ungroup(*expression, native);
    }
    let element = id;
    let mut indices = Vec::new();
    while let ExprKind::Select {
        expression,
        dimension,
    } = &native.expression(id).kind
    {
        let DimensionKind::Index(index) = dimension.kind else {
            return None;
        };
        indices.push(index);
        id = ungroup(*expression, native);
    }
    if members.is_empty() || indices.is_empty() {
        return None;
    }
    // The array may be a member of a packed structure variable: its
    // elements are selected within the member (7.2.1, 7.4.5).
    let array = id;
    let mut prefix = Vec::new();
    while let ExprKind::Member {
        expression,
        separator,
        name,
    } = &native.expression(id).kind
    {
        if separator != "." {
            break;
        }
        prefix.push(instances::normalize_identifier(&name.spelling));
        id = ungroup(*expression, native);
    }
    members.reverse();
    indices.reverse();
    prefix.reverse();
    if !prefix.is_empty()
        && matches!(native.expression(id).kind, ExprKind::Select { .. })
        && let Some(mut outer) = element_member(array, native, tree, session, dimensions)
    {
        outer.nested.push(IndexedMember {
            element,
            indices,
            members,
        });
        return Some(outer);
    }
    // The variable, or a parameter table of a package, such as `p::T`, or
    // the start of a hierarchical name with constant indices of instance
    // arrays, such as `key_vault[1]` (23.6).
    let root = if let Some(mut path) =
        direct::interface_path(array, native, tree, session, dimensions).ok()?
    {
        // In `v.cb.words[i].data`, the index selects the sampled array.
        prefix = path.split_off(1);
        path
    } else if let Some(name) = direct::call_name(tree, id, native) {
        vec![name]
    } else if !prefix.is_empty() {
        match direct::path(id, native, tree, session, dimensions) {
            Ok((components, None)) => components,
            _ => return None,
        }
    } else {
        return None;
    };
    let mut name = root[0].clone();
    // A variable of an interface instance, or one that a hierarchical name
    // denotes, whose members the rest of the prefix selects (IEEE 1800-2023
    // 25.5, 23.6): the variable's local signal stands for it.
    if (root.len() > 1 || dimensions.get(&name).is_none()) && !prefix.is_empty() {
        let mut path = root;
        path.extend(prefix);
        if !packed_structs::bind_interface_path(tree, &mut path, dimensions)
            && !packed_structs::bind_generate_path(&mut path, dimensions)
        {
            // A generate block declares its variable in this module. Resolve
            // its scope (including relative names) before indexing the array.
            path = vec![super::path_signal(
                tree, session, array, native, dimensions,
            )?];
        }
        name = path.remove(0);
        prefix = path;
    }
    // A fixed array inside an unpacked structure is a leaf variable,
    // such as `batch.items` in `batch.items[i].value`. Only the rest
    // of the path selects members of a packed value.
    if !prefix.is_empty() {
        let mut path = vec![name];
        path.append(&mut prefix);
        unpacked_structs::collapse(&mut path, &session.types, dimensions);
        name = path.remove(0);
        prefix = path;
    }
    let view;
    let dimensions = if prefix.is_empty() {
        dimensions
    } else {
        let mut path = vec![name.clone()];
        path.extend(prefix.iter().cloned());
        view = packed_structs::member_view(tree, &path, dimensions)?;
        &view
    };
    let shape = dimensions.get(&name)?;
    let packed_indices = indices.len().checked_sub(shape.unpacked.len())?;
    let table = &mut session.types;
    let mut ty = shape.type_id(table, &tree.functions, &dimensions.const_env)?;
    for _ in &shape.unpacked {
        let TyData::Array {
            kind: ArrayKind::Fixed(_),
            element,
        } = table.data(ty)
        else {
            return None;
        };
        ty = *element;
    }
    match table.data(ty) {
        TyData::Packed(Packed {
            element: PackedElement::Aggregate(_),
            dims,
            ..
        }) if dims.len() == packed_indices + 1 => {}
        TyData::UnpackedStruct(_) | TyData::UnpackedUnion(_) if packed_indices == 0 => {}
        _ => return None,
    }
    Some(ElementMember {
        name,
        prefix,
        first: IndexedMember {
            element,
            indices,
            members,
        },
        nested: Vec::new(),
    })
}
