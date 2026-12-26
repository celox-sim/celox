//! Explicit native scope identities and selected body membership.
use super::*;
use fxhash::FxHashSet as HashSet;
type Converted<T> = Result<T, AnalyzerError>;
use celox_sv_syntax::{
    BodyItemId, BodyItemKind, Declarations, SourceItemKind, SourceUnitId, Unit, UnitId, UnitKind,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ScopeHandle {
    Compilation,
    SourceUnit(SourceUnitId),
    Unit(UnitId),
}
#[derive(Clone, Debug)]
pub(super) struct View {
    pub handle: ScopeHandle,
    pub selected: Option<Vec<BodyItemId>>,
    pub ports: Option<Vec<usize>>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            handle: ScopeHandle::Compilation,
            selected: None,
            ports: None,
        }
    }
}
fn mismatch() -> AnalyzerError {
    AnalyzerError::Parse("invalid native scope membership".into())
}
impl ScopeHandle {
    pub(crate) fn unit(self, native: &Declarations) -> Option<&Unit> {
        match self {
            Self::Compilation => None,
            Self::SourceUnit(id) => Some(native.source_unit(id)),
            Self::Unit(id) => Some(native.unit(id)),
        }
    }
}
fn ignored(native: &Declarations, id: BodyItemId) -> bool {
    matches!(
        native.body_item(id).kind,
        BodyItemKind::Time(_) | BodyItemKind::Modport(_)
    )
}
pub(super) fn handles(native: &Declarations) -> Converted<Vec<ScopeHandle>> {
    let mut pending = native
        .source_items
        .iter()
        .rev()
        .filter_map(|item| match item.kind {
            SourceItemKind::Unit(id) => Some(ScopeHandle::SourceUnit(id)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut seen = HashSet::default();
    let mut result = Vec::new();
    while let Some(handle) = pending.pop() {
        if !seen.insert(handle) {
            return Err(mismatch());
        }
        let unit = handle.unit(native).ok_or_else(mismatch)?;
        pending.extend(unit.children.iter().rev().map(|id| ScopeHandle::Unit(*id)));
        if !unit.external
            && matches!(
                unit.kind,
                UnitKind::Module | UnitKind::Program | UnitKind::Interface | UnitKind::Package
            )
        {
            result.push(handle);
        }
    }
    Ok(result)
}
/// Direct members of a unit, in source order. Explicit generate
/// regions are transparent and cannot nest (27.3). Generate blocks
/// have their own scope (27.5).
pub(crate) fn unit_items<'a>(
    unit: &'a Unit,
    native: &'a Declarations,
) -> impl Iterator<Item = BodyItemId> + 'a {
    unit.items
        .iter()
        .flat_map(|id| match &native.body_item(*id).kind {
            BodyItemKind::Region(children) => children.as_slice(),
            _ => std::slice::from_ref(id),
        })
        .copied()
}

fn authored(handle: ScopeHandle, native: &Declarations) -> Converted<Vec<BodyItemId>> {
    let unit = handle.unit(native);
    let mut ids = match unit {
        Some(unit) => unit.items.clone(),
        None => native
            .source_items
            .iter()
            .filter_map(|item| match item.kind {
                SourceItemKind::Declaration(id) => Some(id),
                _ => None,
            })
            .collect(),
    };
    check_members(&ids, unit, native)?;
    // A signature selects declarations individually, even when a
    // generate region also contains processes or instances. Keep the
    // region's children in the same interface scope for that selection.
    if let Some(unit) = unit
        && unit.kind == UnitKind::Interface
        && ids
            .iter()
            .any(|&id| matches!(native.body_item(id).kind, BodyItemKind::Region(_)))
    {
        ids = unit_items(unit, native).collect();
        check_members(&ids, Some(unit), native)?;
    }
    ids.retain(|id| !ignored(native, *id));
    Ok(ids)
}
fn check_members(ids: &[BodyItemId], unit: Option<&Unit>, native: &Declarations) -> Converted<()> {
    // A repeated id would also repeat its token position. Check the
    // usual case in the bounds walk, before filtering out directives.
    // Synthesized items may share a position or appear out of order.
    let mut previous = None;
    let mut ordered = true;
    for &id in ids {
        let tokens = native.body_item(id).tokens;
        if let Some(unit) = unit
            && (tokens.start < unit.body.start || tokens.end > unit.body.end)
        {
            return Err(mismatch());
        }
        ordered &= previous.is_none_or(|start| start < tokens.start);
        previous = Some(tokens.start);
    }
    if !ordered {
        let mut seen = HashSet::default();
        if ids.iter().any(|id| !seen.insert(*id)) {
            return Err(mismatch());
        }
    }
    Ok(())
}
impl View {
    pub(super) fn ids(&self, native: &Declarations) -> Converted<Vec<BodyItemId>> {
        let mut ids = authored(self.handle, native)?;
        let Some(selected) = &self.selected else {
            return Ok(ids);
        };
        // Authored ids are unique. Filtering once in their order
        // detects both a repeated selection and a foreign member.
        let membership: HashSet<_> = selected.iter().copied().collect();
        ids.retain(|id| membership.contains(id));
        if ids.len() != selected.len() {
            return Err(mismatch());
        }
        Ok(ids)
    }
}
pub(super) fn validate_source(tree: &SourceTree) -> Converted<()> {
    let native = tree.declarations();
    let mut kinds = HashSet::default();
    for item in &native.source_items {
        if !kinds.insert(item.kind) {
            return Err(mismatch());
        }
        let tokens = match item.kind {
            SourceItemKind::Unit(id) => native.source_unit(id).tokens,
            SourceItemKind::Declaration(id) => native.body_item(id).tokens,
        };
        if tokens.start < item.tokens.start || tokens.end > item.tokens.end {
            return Err(mismatch());
        }
    }
    for handle in handles(native)? {
        authored(handle, native)?;
    }
    authored(ScopeHandle::Compilation, native)?;
    Ok(())
}
