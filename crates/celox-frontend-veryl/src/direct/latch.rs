//! Persistent activation state for procedural always_comb assignments.
use super::*;
use celox_design::{EVENT_COUNTER_WIDTH, VariableMetadata};

type Terms = Vec<(usize, usize, usize)>;

/// A two-state selector has no unmatched value if each possible bit
/// pattern appears once. Restrict the proof to variable reads and literal
/// labels of identical width so comparison contexts cannot change them.
pub(super) fn exhaustive(case: &ir::CaseStatement) -> bool {
    let target = &case.case_target;
    let Some(bits) = width(target) else {
        return false;
    };
    if !case.default.is_empty()
        || !matches!(target.as_ref(), Expression::Term(f) if matches!(f.as_ref(), Factor::Variable(..)))
        || !target.comptime().r#type.kind.is_bit_sized()
        || bits == 0
        || bits >= usize::BITS as usize
        || case.arms.len() != 1usize << bits
    {
        return false;
    }
    let mut seen = vec![false; case.arms.len()];
    case.arms.iter().all(|arm| {
        let [ir::CasePattern::Eq(label)] = arm.patterns.as_slice() else {
            return false;
        };
        let Expression::Term(factor) = label.as_ref() else {
            return false;
        };
        let Factor::Value(ct) = factor.as_ref() else {
            return false;
        };
        let Ok(value) = ct.get_value() else {
            return false;
        };
        ct.r#type.kind.is_bit_sized()
            && width(label) == Some(bits)
            && value.width() == bits
            && value.mask_xz().bits() == 0
            && seen
                .get_mut(value.payload_u64() as usize)
                .is_some_and(|present| !std::mem::replace(present, true))
    })
}

pub(super) fn procedural(decl: &ir::CombDeclaration) -> bool {
    // Continuous assignments never infer latches. Explicit feedback on the
    // RHS or an enable must still go through combinational loop detection.
    !decl.statements.iter().all(|s| {
        matches!(s, Statement::Assign(a) if matches!(
            veryl_parser::resource_table::get_str_value(a.token.beg.text).as_deref(),
            Some("assign" | "connect" | "let")
        ))
    })
}

pub(super) fn lower(
    adapter: &Adapter<'_>,
    decl: &ir::CombDeclaration,
    body: &[Stmt],
    slots: &mut Vec<VariableInfo>,
) -> Option<Option<(Terms, usize)>> {
    if !body.iter().all(simple) || !Stmt::Block(body.to_vec()).retains(adapter.variables) {
        return Some(None);
    }

    let terms = sensitivity(adapter, decl, body, false)?;
    let base = adapter.variables.len() + slots.len();
    allocate(adapter, &terms, slots);
    Some(Some((terms, base)))
}

pub(super) fn sensitivity(
    adapter: &Adapter<'_>,
    decl: &ir::CombDeclaration,
    body: &[Stmt],
    observe_parts: bool,
) -> Option<Terms> {
    let mut written = crate::HashSet::default();
    for stmt in body {
        stmt.visit(&mut |_| {}, &mut |i| {
            written.insert(i);
        });
    }
    let reads =
        crate::logic_tree::sensitivity::implicit_reads(adapter.module, &decl.statements).ok()?;
    let mut terms = Vec::new();
    for atom in reads {
        let index = *adapter.ids.get(&atom.id)?;
        // An observer can drive one lane and read another. It is
        // disarmed during its own activation, including its own stores.
        if !written.contains(&index)
            || observe_parts
                && !body
                    .iter()
                    .any(|s| matches!(s, Stmt::Assign(i, _) if *i == index))
        {
            terms.push((
                index,
                atom.access.lsb,
                atom.access.msb - atom.access.lsb + 1,
            ));
        }
    }
    terms.sort_unstable();
    Some(terms)
}

pub(super) fn allocate(adapter: &Adapter<'_>, terms: &Terms, slots: &mut Vec<VariableInfo>) {
    // Use the same source names and element order as the compiled latch so
    // that snapshots can move between the interpreter and native backends.
    let mut temp = |width, is_4state| {
        temporary(adapter, slots, width, is_4state);
    };
    temp(1, false);
    for &(i, _, width) in terms {
        temp(width, adapter.variables[i].is_4state);
        temp(EVENT_COUNTER_WIDTH, false);
        temp(EVENT_COUNTER_WIDTH, false);
    }
}

pub(super) fn temporary(
    adapter: &Adapter<'_>,
    slots: &mut Vec<VariableInfo>,
    width: usize,
    is_4state: bool,
) -> usize {
    let id = SourceVarId((adapter.variables.len() + slots.len()) as u32);
    slots.push(VariableInfo {
        id,
        path: vec![format!("__celox_comb_{id}")],
        var_kind: VariableKind::Variable,
        signed: false,
        metadata: VariableMetadata {
            width,
            is_4state,
            kind: DomainKind::Other,
            type_kind: PortTypeKind::Logic,
            array_dims: vec![],
            value_kind: Default::default(),
        },
        packed_dims: vec![],
        packed_ranges: vec![],
        unpacked_ranges: vec![],
    });
    id.0 as usize
}

fn simple(stmt: &Stmt) -> bool {
    let mut feedback = false;
    match stmt {
        Stmt::Blocking(local) => return simple(local),
        Stmt::Assign(i, e) | Stmt::Store(i, _, _, e) => {
            e.reads(&mut |src| feedback |= src == *i);
            if let Stmt::Store(_, offset, ..) = stmt {
                offset.reads(&mut |src| feedback |= src == *i);
            }
        }
        Stmt::If(cond, yes, no) => {
            if !yes.iter().chain(no).all(simple) {
                return false;
            }
            stmt.visit(&mut |_| {}, &mut |i| {
                cond.reads(&mut |src| feedback |= src == i)
            });
        }
        _ => return false,
    }
    !feedback
}
