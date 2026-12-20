//! Check clocked ownership per bit. Multiple statements in the same process
//! can update the same bits. Distinct processes must own disjoint ranges.

use super::{BigUint, Expr, HashMap, Op, Stmt};

pub(super) fn written_bits(offset: &Expr, width: usize, total: usize) -> Option<BigUint> {
    let ones = |n| (BigUint::from(1u8) << n) - 1u8;
    if let Op::ElementOffset(_, stride, lane) = offset.op {
        if width == stride
            || stride == 0
            || !total.is_multiple_of(stride)
            || lane.checked_add(width)? > stride
        {
            return None;
        }
        let mut bits = ones(width) << lane;
        let mut span = stride;
        while span < total {
            bits |= &bits << span;
            span = span.checked_mul(2)?;
        }
        return Some(bits & ones(total));
    }
    let (start, len) = offset.store_range(width)?;
    (start.checked_add(len)? <= total).then(|| ones(len) << start)
}

pub(super) struct Writers {
    owners: Vec<Option<usize>>,
    // Shared blocking variables are updated in process order, before
    // any queued nonblocking store becomes visible.
    active: HashMap<usize, usize>,
    // Only partial writes need bit sets. Track this process separately so
    // writing a lane twice in a conditional is permitted.
    parts: HashMap<usize, (BigUint, BigUint)>,
}

impl Writers {
    pub(super) fn new(count: usize) -> Self {
        Self {
            owners: vec![None; count],
            active: Default::default(),
            parts: HashMap::default(),
        }
    }

    pub(super) fn contains(&self, signal: usize) -> bool {
        self.owners[signal].is_some() || self.active.contains_key(&signal)
    }

    pub(super) fn add(
        &mut self,
        process: usize,
        body: &[Stmt],
        comb: &[Option<usize>],
        comb_body: &[Stmt],
        variables: &[super::VariableInfo],
    ) -> Option<()> {
        for stmt in body {
            let signal = match stmt {
                Stmt::Assign(i, _) | Stmt::Store(i, ..) => *i,
                Stmt::Named(_, _, body)
                | Stmt::RandomStream { body, .. }
                | Stmt::Block(body)
                | Stmt::Parallel(body)
                | Stmt::Call(body)
                | Stmt::OnChange(_, body, _) => {
                    self.add(process, body, comb, comb_body, variables)?;
                    continue;
                }
                Stmt::If(_, yes, no)
                | Stmt::Loop {
                    body: yes,
                    step: no,
                    ..
                } => {
                    self.add(process, yes, comb, comb_body, variables)?;
                    self.add(process, no, comb, comb_body, variables)?;
                    continue;
                }
                Stmt::For(spec) => {
                    self.add(process, &spec.body, comb, comb_body, variables)?;
                    continue;
                }
                Stmt::CopyOut(store) => {
                    self.add(
                        process,
                        std::slice::from_ref(store.as_ref()),
                        comb,
                        comb_body,
                        variables,
                    )?;
                    continue;
                }
                Stmt::Active(store) => {
                    let mut conflict = false;
                    store.visit(&mut |_| {}, &mut |i| {
                        conflict |= comb[i].is_some()
                            || self.owners[i].is_some_and(|owner| owner != process);
                        self.active
                            .entry(i)
                            .and_modify(|owner| {
                                if *owner != process {
                                    *owner = usize::MAX
                                }
                            })
                            .or_insert(process);
                    });
                    if conflict {
                        return None;
                    }
                    continue;
                }
                // Plain blocking stores are frame-local.
                Stmt::Continue
                | Stmt::Disable(_)
                | Stmt::Eval(_)
                | Stmt::Blocking(_)
                | Stmt::Break
                | Stmt::Emit(..) => continue,
            };
            let bits = if let Stmt::Store(_, offset, width, _) = stmt {
                written_bits(offset, *width, variables[signal].width)
            } else {
                None
            };
            self.record(process, signal, bits, comb, comb_body, variables)?;
        }
        Some(())
    }

    // Host requests turn an edge process into actions. Keep the exact
    // range for a staged NBA, including when another process owns the
    // remaining bits of the same destination.
    pub(super) fn action(
        &mut self,
        process: usize,
        action: &super::Action,
        comb: &[Option<usize>],
        comb_body: &[Stmt],
        variables: &[super::VariableInfo],
    ) -> Option<()> {
        use super::{Action, Sample};
        match action {
            Action::Nonblocking(i, pos, width, ..) => {
                let total = variables[*i].width;
                let bits = match pos {
                    Sample::Fixed(start)
                        if *width < total && start.checked_add(*width)? <= total =>
                    {
                        Some(((BigUint::from(1u8) << *width) - 1u8) << *start)
                    }
                    Sample::Dynamic(expr) => written_bits(expr, *width, total),
                    _ => None,
                };
                self.record(process, *i, bits, comb, comb_body, variables)
            }
            Action::Assign(i, _) | Action::NewEvent(i) => {
                self.record(process, *i, None, comb, comb_body, variables)
            }
            Action::Execute(s) => {
                self.add(process, std::slice::from_ref(s), comb, comb_body, variables)
            }
            _ => Some(()),
        }
    }

    fn record(
        &mut self,
        process: usize,
        signal: usize,
        bits: Option<BigUint>,
        comb: &[Option<usize>],
        comb_body: &[Stmt],
        variables: &[super::VariableInfo],
    ) -> Option<()> {
        if self
            .active
            .get(&signal)
            .is_some_and(|&owner| owner != process)
        {
            return None;
        }
        let previous = self.owners[signal].replace(process);
        if let Some(bits) = bits {
            if previous.is_none() {
                self.parts.insert(signal, Default::default());
            }
            if let Some((earlier, current)) = self.parts.get_mut(&signal) {
                if previous != Some(process) {
                    *earlier |= std::mem::take(current);
                }

                if let Some(d) = comb[signal]
                    && !super::wiring::written_mask(&comb_body[d], variables, signal)
                        .is_some_and(|mask| (mask & &bits).bits() == 0)
                {
                    return None;
                }
                if (&*earlier & &bits).bits() > 0 {
                    return None;
                }
                *current |= bits;
                return Some(());
            }
        }
        if comb[signal].is_some() {
            return None;
        }
        // A dynamic or whole-variable write may overlap every lane.
        if previous.is_some_and(|i| i != process)
            || self
                .parts
                .remove(&signal)
                .is_some_and(|(earlier, _)| earlier.bits() != 0)
        {
            return None;
        }
        Some(())
    }
}
