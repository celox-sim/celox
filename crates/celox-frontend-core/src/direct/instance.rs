//! Link a specialized child into the parent's signal table, keeping the
//! declaration order and source identities of each instance intact.

use super::*;

mod samples;

#[derive(Clone, Debug)]
pub struct Instance {
    pub path: Vec<(String, usize)>,
    pub name: String,
    pub first: usize,
    pub indexed: bool,
    pub scale: TimeScale,
}

// A wrapper often contributes just a few declarations before an entire
// subtree. If growing the parent would allocate, use the child's spare
// capacity to prepend those declarations, preserving all local offsets.
fn append_child<T>(parent: &mut Vec<T>, mut child: Vec<T>) {
    let total = parent.len() + child.len();
    if total > parent.capacity() && total <= child.capacity() {
        if !parent.is_empty() {
            child.splice(..0, parent.drain(..));
        }
        *parent = child;
    } else {
        parent.append(&mut child);
    }
}

/// One pass handles both instance offsets and references to signals
/// owned by another instance. The latter are already absolute indices.
#[derive(Default)]
struct Relocation<'a> {
    offset: usize,
    sites: usize,
    externs: u32,
    aliases: &'a [usize],
    // Nonempty only while collecting slots used outside continuous wiring.
    referenced: &'a mut [bool],
    // A separate read set is only used by the identity walk for wait samples.
    reads: &'a mut [bool],
}

impl Relocation<'_> {
    fn declaration(&mut self, slot: usize) -> usize {
        if let Some(entry) = self.referenced.get_mut(slot) {
            *entry = true;
        }
        slot + self.offset
    }

    fn index(&mut self, slot: usize) -> usize {
        let index = self.declaration(slot);
        self.aliases.get(slot).copied().unwrap_or(index)
    }
}

impl FunctionStep {
    fn relocate(&mut self, base: &mut Relocation<'_>) {
        let (first, second) = match self {
            Self::Execute(s) => return s.relocate(base),
            Self::If(e, yes, no) => {
                e.relocate(base);
                (yes, no)
            }
            Self::Case(selector, arms, default) => {
                selector.relocate(base);
                for (labels, body) in arms {
                    for label in labels {
                        label.relocate(base);
                    }
                    for stmt in body {
                        stmt.relocate(base);
                    }
                }
                for stmt in default {
                    stmt.relocate(base);
                }
                return;
            }
            Self::Loop(test, body, step) => {
                match test {
                    LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) => {
                        e.relocate(base)
                    }
                    LoopTest::Always => {}
                }
                (body, step)
            }
            Self::Named(_, body) => {
                for step in body {
                    step.relocate(base);
                }
                return;
            }
            Self::Disable(_) | Self::Return | Self::Break | Self::Continue => return,
        };
        for stmt in first.iter_mut().chain(second) {
            stmt.relocate(base);
        }
    }
}

impl Expr {
    fn relocate(&mut self, base: &mut Relocation<'_>) {
        match &mut self.op {
            Op::Read(i) if !base.reads.is_empty() => base.reads[*i] = true,
            Op::Read(i) => *i = base.index(*i),
            Op::Checked(site, condition, value) => {
                *site += base.sites;
                condition.relocate(base);
                value.relocate(base);
            }
            Op::Array(call) => {
                call.item = base.index(call.item);
                call.position = base.index(call.position);
                call.index = base.index(call.index);
                for (slot, value) in &mut call.captures {
                    *slot = base.index(*slot);
                    value.relocate(base);
                }
                call.array.relocate(base);
                call.projection.relocate(base);
                if let ArrayMethod::Locate { result, .. } = &mut call.method {
                    result.relocate(base);
                }
            }
            Op::Invoke(call) => {
                // A reference argument can be written through a call.
                let reads = std::mem::take(&mut base.reads);
                // Plan::append offsets function keys. Rebinding the
                // storage of a static result must leave its key intact.
                call.function = base.declaration(call.function);
                for slot in &mut call.parameters {
                    *slot = base.index(*slot);
                }
                for (formal, actual) in &mut call.references {
                    *formal = base.index(*formal);
                    actual.relocate(base);
                }
                for (slot, value) in &mut call.outputs {
                    *slot = base.index(*slot);
                    value.relocate(base);
                }
                for arg in call.arguments.iter_mut().chain(&mut call.dependencies) {
                    arg.relocate(base);
                }
                base.reads = reads;
            }
            Op::Error(_) | Op::String(..) | Op::Const(..) | Op::Time(_) => {}
            Op::Unary(_, e)
            | Op::Index(_, e)
            | Op::ElementOffset(e, ..)
            | Op::Window(e, ..)
            | Op::RealCount(e)
            | Op::Select(e, _) => e.relocate(base),
            Op::Binary(_, a, b)
            | Op::StringCompare(_, a, b)
            | Op::Power(a, b)
            | Op::Slice(a, b) => {
                a.relocate(base);
                b.relocate(base);
            }
            Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
                c.relocate(base);
                a.relocate(base);
                b.relocate(base);
            }
            Op::ReadMemory(load, parts) => {
                for site in &mut load.reports {
                    *site += base.sites;
                }
                parts.iter_mut().for_each(|p| p.relocate(base));
            }
            Op::ReadSequence(load, parts) => {
                for site in &mut load.reports {
                    *site += base.sites;
                }
                parts.iter_mut().for_each(|p| p.relocate(base));
            }
            Op::Object(method, parts) => {
                if let ObjectMethod::Extern { function, .. } = method.as_mut() {
                    *function = function
                        .checked_add(base.externs)
                        .expect("extern function count fits u32");
                }
                parts.iter_mut().for_each(|p| p.relocate(base));
            }
            Op::Channel {
                endpoints: parts, ..
            }
            | Op::Gather(_, parts)
            | Op::Lookup(parts)
            | Op::Container(_, _, parts)
            | Op::Resolve(_, parts)
            | Op::TimeFormat(_, parts)
            | Op::StringMethod(_, parts)
            | Op::CountBits(parts)
            | Op::Concat(parts) => parts.iter_mut().for_each(|p| p.relocate(base)),
        }
    }
}

impl Stmt {
    /// Check whether this procedure needs prior state with the given
    /// canonical storage slots, before scheduling the full hierarchy.
    pub fn retains_after_binding(
        &self,
        variables: &[super::VariableInfo],
        aliases: &[usize],
    ) -> bool {
        let mut bound = self.clone();
        bound.relocate(&mut Relocation {
            aliases,
            ..Default::default()
        });
        bound.retains(variables)
    }

    fn relocate(&mut self, base: &mut Relocation<'_>) {
        match self {
            Self::Assign(i, rhs) => {
                *i = base.index(*i);
                rhs.relocate(base);
            }
            Self::Store(i, offset, _, rhs) => {
                *i = base.index(*i);
                offset.relocate(base);
                rhs.relocate(base);
            }
            Self::For(spec) => {
                spec.counter = base.index(spec.counter);
                spec.start.relocate(base);
                spec.end.relocate(base);
                for stmt in &mut spec.body {
                    stmt.relocate(base);
                }
            }
            Self::Emit(site, args) => {
                *site += base.sites;
                for expr in args {
                    expr.relocate(base);
                }
            }
            Self::Eval(e) => e.relocate(base),
            Self::Continue | Self::Disable(_) | Self::Break => {}
            Self::Loop {
                test,
                body,
                step,
                progress,
            } => {
                if let Some((id, site)) = progress {
                    *id = base.index(*id);
                    *site += base.sites;
                }
                match test.as_mut() {
                    LoopTest::Before(e) | LoopTest::After(e) | LoopTest::Repeat(e) => {
                        e.relocate(base)
                    }
                    LoopTest::Always => {}
                }
                for stmt in body.iter_mut().chain(step) {
                    stmt.relocate(base);
                }
            }
            Self::Blocking(stmt) | Self::Active(stmt) | Self::CopyOut(stmt) => stmt.relocate(base),
            Self::RandomStream { state, body, .. } => {
                *state = base.index(*state);
                for stmt in body {
                    stmt.relocate(base);
                }
            }
            Self::OnChange(inputs, body, state) => {
                if let Some(state) = state {
                    *state = base.index(*state);
                }
                for (input, _, _) in inputs {
                    *input = base.index(*input);
                }
                for stmt in body {
                    stmt.relocate(base);
                }
            }
            Self::Named(_, _, body)
            | Self::Block(body)
            | Self::Call(body)
            | Self::Parallel(body) => {
                for stmt in body {
                    stmt.relocate(base);
                }
            }
            Self::If(cond, a, b) => {
                cond.relocate(base);
                for stmt in a.iter_mut().chain(b) {
                    stmt.relocate(base);
                }
            }
        }
    }
}

impl Plan {
    fn relocate(&mut self, base: &mut Relocation<'_>, process_base: usize, name: Option<&str>) {
        for i in self
            .call_writes
            .iter_mut()
            .chain(&mut self.procedural_outputs)
            .chain(&mut self.after_initials)
            .chain(&mut self.testbench_locals)
        {
            *i = base.index(*i);
        }
        for force in &mut self.forces {
            force.target = base.index(force.target);
            force.enable = base.index(force.enable);
            force.value = base.index(force.value);
            force.hold = force.hold.map(|i| base.index(i));
        }
        for function in self.functions.values_mut() {
            for i in function.locals.iter_mut().chain(&mut function.result) {
                *i = base.index(*i);
            }
            for stmt in &mut function.body {
                stmt.relocate(base);
            }
        }
        for (src, copy) in self
            .sample_shadows
            .iter_mut()
            .chain(&mut self.initial_copies)
            .chain(&mut self.sensed_signals)
        {
            *src = base.index(*src);
            *copy = base.index(*copy);
        }
        for stmt in &mut self.comb {
            stmt.relocate(base);
        }
        for (event, body) in &mut self.ff {
            *event = base.index(*event);
            for stmt in body {
                stmt.relocate(base);
            }
        }
        if !self.reset_clock_map.is_empty() {
            self.reset_clock_map = self
                .reset_clock_map
                .drain()
                .map(|(reset, clock)| (base.index(reset), base.index(clock)))
                .collect();
        }
        for p in &mut self.processes {
            if let Some(id) = &mut p.deadline {
                *id = base.index(*id);
            }
            if let Some(program) = &mut p.program {
                *program += process_base;
            }

            if let Some(frame) = &mut p.frame {
                for site in &mut frame.requests {
                    for a in site.args.iter_mut().chain(&mut site.results) {
                        a.id = base.index(a.id);
                    }
                }
                for (_, _, gate) in &mut frame.gates {
                    *gate = base.index(*gate);
                }
                for i in frame
                    .locals
                    .iter_mut()
                    .map(|(i, _)| i)
                    .chain(&mut frame.private)
                    .chain(&mut frame.signed_random)
                {
                    *i = base.index(*i);
                }
            }
            for (index, _) in p.waits.iter_mut().flatten() {
                *index = base.index(*index);
            }
            p.relocate_actions(base, name);
        }
    }
}

impl Process {
    pub(super) fn bind_wait_sources(&mut self, aliases: &[usize]) {
        self.relocate_actions(
            &mut Relocation {
                referenced: &mut [],
                reads: &mut [],
                offset: 0,
                sites: 0,
                externs: 0,
                aliases,
            },
            None,
        );
    }

    fn relocate_actions(&mut self, base: &mut Relocation<'_>, name: Option<&str>) {
        for action in &mut self.actions {
            match action {
                Action::Nonblocking(i, pos, _, e, delay, character, _) => {
                    if let Some(index) = character {
                        index.relocate(base);
                    }
                    *i = base.index(*i);
                    e.relocate(base);
                    if let Sample::Dynamic(expr) = pos {
                        expr.relocate(base);
                    }
                    if let Sample::Dynamic(expr) = delay {
                        expr.relocate(base);
                    }
                }
                Action::NewEvent(i) => *i = base.index(*i),
                Action::Host(_)
                | Action::Yield
                | Action::PublishOutput
                | Action::DeferActive
                | Action::AssertionRegion { .. } => {}
                Action::Probe(i, e) | Action::Assign(i, e) | Action::Sample(i, e) => {
                    *i = base.index(*i);
                    e.relocate(base);
                }
                Action::Eval(expr) => expr.relocate(base),
                Action::Execute(stmt) | Action::ForceStore(stmt) => stmt.relocate(base),
                Action::IfFalse(e, _) | Action::Pause(e, _) => e.relocate(base),
                Action::Emit(site, args) => {
                    *site += base.sites;
                    for arg in args {
                        arg.relocate(base);
                    }
                }
                Action::Testbench(request) => match request {
                    Request::Resource(call) => {
                        if let Some(name) = name {
                            call.handle = format!("{name}.{}", call.handle);
                        }
                        if let Some(ret) = &mut call.ret {
                            ret.signal = base.index(ret.signal);
                            if let Some(selection) = &mut ret.selection {
                                selection.offset.relocate(base);
                            }
                        }
                        match &mut call.method {
                            ResourceMethod::RuntimeArg { name, default, .. } => {
                                name.relocate(base);
                                if let Some(value) = default {
                                    value.relocate(base);
                                }
                            }
                            ResourceMethod::Queue {
                                value: Some(value), ..
                            }
                            | ResourceMethod::RandomSeed(value) => value.relocate(base),
                            ResourceMethod::RandomGet {
                                range: Some((min, max)),
                                ..
                            } => {
                                min.relocate(base);
                                max.relocate(base);
                            }
                            _ => {}
                        }
                    }
                    Request::Written(i) => *i = base.index(*i),
                    Request::Start { clock, limit, .. } => {
                        *clock = base.index(*clock);
                        if let Some(limit) = limit {
                            limit.relocate(base);
                        }
                    }
                    Request::Next { clock, cycles, .. } | Request::Reset { clock, cycles, .. } => {
                        *clock = base.index(*clock);
                        if let celox_testbench::ClockCount::Dynamic(value) = cycles {
                            value.relocate(base);
                        }
                        if let Request::Reset { signal, .. } = request {
                            *signal = base.index(*signal);
                        }
                    }
                    Request::Assert { site, args, .. } | Request::Display { site, args } => {
                        *site += base.sites;
                        for arg in args {
                            arg.relocate(base);
                        }
                        if let Request::Assert { value, .. } = request {
                            value.relocate(base);
                        }
                    }
                    Request::NonProgressingLoop | Request::Settle | Request::Finish => {}
                },
                Action::Fork { .. }
                | Action::Postponed(_)
                | Action::EndPostponed
                | Action::EndChild
                | Action::EnterCall(_)
                | Action::ReturnCall
                | Action::LeaveCall
                | Action::Local(_)
                | Action::WaitFork
                | Action::DisableFork
                | Action::Delay(_)
                | Action::Wait(_)
                | Action::LevelWait(_)
                | Action::Pending(_)
                | Action::Jump(_)
                | Action::Stop
                | Action::Exit
                | Action::Finish => {}
            }
        }
    }
}

// Positions are one-based so an input with no driver sorts before
// the first statement. Saturating the read count preserves uniqueness.
#[derive(Clone, Copy, Default)]
struct DriverUse {
    last_write: usize,
    reads: u8,
    movable: bool,
}

// Move a private expression to its only read. Leave that read at the
// old site so the existing backwards liveness walk can retire the store
// and remap feedback boundaries in one pass.
fn substitute(
    expr: &mut Expr,
    prior: &mut [Stmt],
    uses: &[DriverUse],
    budget: &mut usize,
    depth: usize,
) -> bool {
    if *budget == 0 || depth == 0 {
        *budget = 0;
        return false;
    }
    *budget -= 1;
    if let Op::Read(i) = expr.op {
        let source = uses[i];
        if source.movable
            && let Stmt::Assign(_, rhs) = &mut prior[source.last_write - 1]
            && expr.width == rhs.width
            && expr.signed == rhs.signed
        {
            std::mem::swap(expr, rhs);
            return true;
        }
        return false;
    }
    let mut moved = false;
    let mut visit = |child: &mut Expr| {
        moved |= substitute(child, prior, uses, budget, depth - 1);
    };
    match &mut expr.op {
        Op::Unary(_, a) | Op::Select(a, _) | Op::Window(a, ..) | Op::ElementOffset(a, ..) => {
            visit(a)
        }
        Op::Binary(_, a, b) | Op::Slice(a, b) => {
            visit(a);
            visit(b);
        }
        Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
            visit(c);
            visit(a);
            visit(b);
        }
        Op::Concat(parts) => parts.iter_mut().for_each(visit),
        _ => {}
    }
    moved
}

fn pure_sample(e: &Expr) -> bool {
    match &e.op {
        Op::Read(_) | Op::Const(..) => true,
        Op::Unary(_, a) | Op::Select(a, _) | Op::Window(a, ..) | Op::ElementOffset(a, ..) => {
            pure_sample(a)
        }
        Op::Binary(_, a, b) | Op::Slice(a, b) => pure_sample(a) && pure_sample(b),
        Op::Mux(c, a, b) | Op::ElementMux(_, c, a, b) => {
            pure_sample(c) && pure_sample(a) && pure_sample(b)
        }
        Op::Concat(parts) => parts.iter().all(pure_sample),
        _ => false,
    }
}

// Combining domains must not move a visible action, a blocking update,
// or an evaluation with side effects past another process.
pub(super) fn pure_sample_count(stmt: &Stmt) -> Option<usize> {
    pure_store_count(stmt, false)
}

// In combinational blocks, Blocking marks private locals, including
// the iterators of unrolled loops. Inspect their expressions for effects.
pub(super) fn pure_comb_block(stmt: &Stmt) -> bool {
    pure_store_count(stmt, true).is_some()
}

fn pure_store_count(stmt: &Stmt, allow_locals: bool) -> Option<usize> {
    let count = |stmt: &Stmt| pure_store_count(stmt, allow_locals);
    match stmt {
        Stmt::Assign(_, e) if pure_sample(e) => Some(1),
        Stmt::Store(_, pos, _, e) if pure_sample(pos) && pure_sample(e) => {
            Some(1 + usize::from(!matches!(pos.op, Op::Const(..))))
        }
        Stmt::Blocking(local) if allow_locals => count(local),
        Stmt::Block(body) | Stmt::Parallel(body) => body.iter().map(count).sum(),
        Stmt::If(c, a, b) if pure_sample(c) => {
            Some(1 + a.iter().chain(b).map(count).sum::<Option<usize>>()?)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum ClockSource {
    Wire(usize),
    Lane { bus: usize, bit: usize },
}

// A signed extension from width one repeats both the payload and the
// X/Z plane. Outer changes of signedness preserve those bits.
fn repeated_bit(mut value: &Expr) -> Option<&Expr> {
    while let Op::Unary(UnaryOp::Ident, inner) = &value.op {
        if inner.width != value.width {
            return (value.signed && inner.width == 1).then_some(inner);
        }
        value = inner;
    }
    None
}

// Parallel connections often assemble a bus from distinct ports of
// identical pass-through gates. Require one complete, gap-free driver
// in lane order. Every part must copy the same bit, possibly repeated.
fn uniform_bus(parts: &[Stmt], source: impl Fn(&Expr) -> Option<usize>) -> Option<(usize, usize)> {
    let Stmt::Store(bus, ..) = parts.first()? else {
        return None;
    };
    let mut end = 0usize;
    let mut common = None;
    for part in parts {
        let Stmt::Store(i, pos, width, value) = part else {
            return None;
        };
        let Op::Const(bits, mask) = &pos.op else {
            return None;
        };
        if i != bus
            || *width == 0
            || *width != value.width
            || mask.bits() != 0
            || usize::try_from(bits).ok()? != end
        {
            return None;
        }
        end = end.checked_add(*width)?;
        let bit = if *width == 1 {
            value
        } else {
            repeated_bit(value)?
        };
        let input = source(bit)?;
        if common
            .replace(input)
            .is_some_and(|previous| previous != input)
        {
            return None;
        }
    }
    Some((*bus, end))
}

// For partial bus drivers, check all neighboring writes before relying
// on a repeated bit within a range of lanes.
fn broadcasts(stmt: &Stmt, bus: usize, width: usize) -> Option<Vec<std::ops::Range<usize>>> {
    let Stmt::Parallel(parts) = stmt else {
        return None;
    };
    let mut stores = Vec::with_capacity(parts.len());
    for part in parts {
        let Stmt::Store(i, pos, n, value) = part else {
            return None;
        };
        let Op::Const(bits, mask) = &pos.op else {
            return None;
        };
        let start = usize::try_from(bits).ok()?;
        let end = start.checked_add(*n)?;
        if *i != bus || mask.bits() != 0 || *n == 0 || end > width || value.width != *n {
            return None;
        }
        stores.push((start..end, repeated_bit(value).is_some()));
    }
    stores.sort_unstable_by_key(|(r, _)| r.start);
    if stores
        .windows(2)
        .any(|pair| pair[0].0.end > pair[1].0.start)
    {
        return None;
    }
    Some(
        stores
            .into_iter()
            .filter_map(|(r, repeat)| repeat.then_some(r))
            .collect(),
    )
}

impl Plan {
    /// Simplify continuous drivers when callers only require top-level ports.
    /// Like wire forwarding, this needs a design without trace or force access.
    /// Return all removed destinations for the host's dead store policy.
    pub fn simplify_private_drivers(&mut self) -> Vec<usize> {
        self.simplify_for_storage(false)
    }

    /// Simplify private drivers with the same visibility requirements as
    /// [`Self::simplify_private_drivers`]. Four-state storage allows
    /// expressions to move through assignments that retain both planes.
    pub fn simplify_for_storage(&mut self, four_state: bool) -> Vec<usize> {
        self.simplify_with_shared_waits(four_state, |_, _| {})
    }

    /// Like [`Self::simplify_for_storage`]. For each wait fused with a
    /// preceding edge loop, report (member, owner) in process index order.
    /// A simulator exporting each original continuation needs the owner's
    /// suspension even when the member no longer executes any actions.
    pub fn simplify_with_shared_waits(
        &mut self,
        four_state: bool,
        mut joined: impl FnMut(usize, usize),
    ) -> Vec<usize> {
        let Some(top) = self.private_start() else {
            return Vec::new();
        };
        let mut removed = self.forward_wires(&mut joined);
        let mut body = std::mem::take(&mut self.comb);
        let n = self.variables.len();
        let mut live = vec![false; n];
        let mut mark = Relocation {
            referenced: &mut live,
            ..Default::default()
        };
        // Everything outside combinational logic is a root, including
        // implicit users such as a wait, a frame, or a reference argument.
        self.relocate(&mut mark, 0, None);
        for (&alias, &owner) in self.bindings.iter().chain(&self.aliases) {
            mark.index(alias);
            mark.index(owner);
        }
        for &(slot, _, _) in &self.imports {
            mark.index(slot);
        }
        for group in &self.feedback {
            for &slot in &group.signals {
                mark.index(slot);
            }
            for stmt in &mut body[group.range.clone()] {
                stmt.relocate(&mut mark);
            }
        }

        // A reverse pass suffices for single drivers whose readers all
        // follow the assignment. Pin reads of a prior value and any
        // competing write, including a partial store.
        let mut uses = vec![DriverUse::default(); n];
        for (index, stmt) in body.iter_mut().enumerate() {
            if let Stmt::Assign(i, expr) = stmt
                && pure_sample(expr)
            {
                expr.reads(&mut |i| uses[i].reads = uses[i].reads.saturating_add(1));
                if uses[*i].reads != 0 || uses[*i].last_write != 0 {
                    mark.index(*i);
                }
                uses[*i].last_write = index + 1;
            } else {
                stmt.relocate(&mut mark);
                stmt.visit(&mut |_| {}, &mut |i| uses[i].last_write = index + 1);
            }
        }
        if four_state {
            self.inline_private_inputs(&mut body, &mut uses, &live, top);
        }
        let before = removed.len();
        for stmt in body.iter().rev() {
            let Stmt::Assign(i, expr) = stmt else {
                continue;
            };
            let target = &self.variables[*i];
            if !live[*i]
                && *i >= top
                && target.kind == celox_design::DomainKind::Other
                && target.value_kind == celox_design::ValueKind::Bits
                && target.array_dims.is_empty()
            {
                removed.push(*i);
            } else {
                live[*i] = true;
                expr.reads(&mut |i| live[i] = true);
            }
        }
        if removed.len() != before {
            self.retain_drivers(
                &mut body,
                |stmt| !matches!(stmt, Stmt::Assign(i, _) if !live[*i]),
            );
        }
        self.comb = body;
        removed
    }

    fn inline_private_inputs(
        &self,
        body: &mut [Stmt],
        uses: &mut [DriverUse],
        pinned: &[bool],
        top: usize,
    ) {
        // A reference or a call can modify a source between its two
        // evaluation points even without a visible assignment.
        for (&a, &b) in self.bindings.iter().chain(&self.aliases) {
            uses[a].last_write = usize::MAX;
            uses[b].last_write = usize::MAX;
        }
        for &i in &self.call_writes {
            uses[i].last_write = usize::MAX;
        }

        for index in 0..body.len() {
            let (prior, rest) = body.split_at_mut(index);
            let Stmt::Assign(i, expr) = &mut rest[0] else {
                continue;
            };
            if uses[*i].last_write != index + 1 || !pure_sample(expr) {
                continue;
            }
            // Limit expansion to one layer of small expressions. In
            // particular, long chains must not become deeply recursive.
            let mut budget = 64;
            let expanded = substitute(expr, prior, uses, &mut budget, 16);
            let var = &self.variables[*i];
            if expanded
                || budget == 0
                || *i < top
                || pinned[*i]
                || uses[*i].reads != 1
                || var.kind != celox_design::DomainKind::Other
                || var.value_kind != celox_design::ValueKind::Bits
                || !var.array_dims.is_empty()
                || !var.is_4state
                || var.width != expr.width
                || !(1..=64).contains(&var.width)
            {
                continue;
            }

            let mut reads = 0;
            let mut stable = true;
            expr.reads(&mut |slot| {
                reads += 1;
                stable &=
                    uses[slot].last_write <= index && self.variables[slot].array_dims.is_empty();
            });
            uses[*i].movable = stable && reads <= 4;
        }
    }

    // Count retained drivers before each feedback component boundary.
    fn retain_drivers(&mut self, body: &mut Vec<Stmt>, mut keep: impl FnMut(&mut Stmt) -> bool) {
        if self.feedback.is_empty() {
            body.retain_mut(keep);
            return;
        }
        let mut prefix = Vec::with_capacity(body.len() + 1);
        let mut retained = 0;
        body.retain_mut(|stmt| {
            let keep = keep(stmt);
            prefix.push(retained);
            retained += usize::from(keep);
            keep
        });
        prefix.push(retained);
        for group in &mut self.feedback {
            group.range = prefix[group.range.start]..prefix[group.range.end];
        }
    }

    fn private_start(&self) -> Option<usize> {
        if !self.startup.is_empty() || self.hidden_root {
            return None;
        }
        Some(self.instances.first()?.first)
    }

    /// Forward private packed nets to ordered combinational readers and
    /// share identical clock copies. Return the slots whose stores were removed
    /// so the host applies the same visibility rules as other dead stores.
    pub fn forward_private_wires(&mut self) -> Vec<usize> {
        self.forward_wires(&mut |_, _| {})
    }

    fn forward_wires(&mut self, joined: &mut dyn FnMut(usize, usize)) -> Vec<usize> {
        let n = self.variables.len();
        let Some(top) = self.private_start() else {
            return Vec::new();
        };
        // Run the same index walk used by hierarchy linking with an
        // identity mapping. This includes embedded references in calls,
        // process frames, waits, and testbench requests. Leave combinational
        // code out of this walk so its private temporaries remain eligible.
        let mut body = std::mem::take(&mut self.comb);
        let samples = self.forward_wait_samples(&mut body, joined);
        let mut used = vec![false; n];
        let mut mark = Relocation {
            offset: 0,
            sites: 0,
            externs: 0,
            aliases: &[],
            referenced: &mut used,
            reads: &mut [],
        };
        // Distinguish a clock used only as a trigger from one whose
        // actual level is read. Keep the full walk of the clocked bodies.
        let mut domains = std::mem::take(&mut self.ff);
        self.relocate(&mut mark, 0, None);
        let mut clocks = HashMap::<usize, usize>::default();
        let mut active_writes = crate::HashSet::default();
        for (clock, stmts) in &mut domains {
            let samples = clocks.entry(*clock).or_default();
            for stmt in stmts {
                if let Some(count) = pure_sample_count(stmt) {
                    *samples += count;
                } else {
                    mark.referenced[*clock] = true;
                    if stmt.commits_in_active() {
                        stmt.visit(&mut |_| {}, &mut |i| {
                            active_writes.insert(i);
                        });
                    }
                }
                stmt.relocate(&mut mark);
            }
        }
        self.ff = domains;
        for (&a, &b) in &self.bindings {
            mark.referenced[a] = true;
            mark.referenced[b] = true;
        }
        // bind_events has already moved the edge controls to their owner.
        // Keep that owner and the alias map, but a private port need not
        // copy the clock just to give the same edge another name. Actual
        // value reads in processes, waits and clocked code still pin it.
        for (&alias, &owner) in &self.aliases {
            mark.referenced[owner] |= !clocks.contains_key(&owner);
            if self.variables[owner].kind == celox_design::DomainKind::Other
                || self.variables[owner].kind != self.variables[alias].kind
            {
                mark.referenced[alias] = true;
            }
        }
        // A function can mutate its caller's state between two drivers.
        let mut indirect = vec![false; n];
        for &slot in &self.call_writes {
            indirect[slot] = true;
        }
        let mut written = vec![None; n];
        let mut first_read = vec![usize::MAX; n];
        for (id, stmt) in body.iter_mut().enumerate() {
            stmt.visit(&mut |i| first_read[i] = first_read[i].min(id), &mut |i| {
                // A single parallel driver can write multiple lanes. Its
                // coverage and disjointness are checked before sharing.
                if written[i].replace(id).is_some_and(|prior| prior != id) {
                    mark.referenced[i] = true;
                }
            });
            if matches!(stmt, Stmt::OnChange(..)) {
                stmt.relocate(&mut mark);
            }
        }
        for group in &self.feedback {
            for stmt in &mut body[group.range.clone()] {
                stmt.relocate(&mut mark);
            }
        }
        // Drivers run in order. A reader before the copy could observe
        // its initial or previous value. A later write to the source
        // could make the copy differ from a direct read.
        let mut aliases: Vec<_> = (0..n).collect();
        let mut removed = Vec::new();
        for (i, j) in samples {
            aliases[i] = j;
            used[i] = true;
            removed.push(i);
        }
        let mut candidates = Vec::new();
        let mut uniform = crate::HashSet::default();
        let mut buses = HashMap::default();
        for (id, stmt) in body.iter().enumerate() {
            if let Stmt::Parallel(parts) = stmt
                && let Some((bus, width)) = uniform_bus(parts, |bit| {
                    let input = match &bit.op {
                        Op::Read(i) if self.variables[*i].width == 1 => *i,
                        Op::Select(base, index) if *index < base.width => {
                            let Op::Read(i) = base.op else {
                                return None;
                            };
                            if base.width != self.variables[i].width
                                || (base.width != 1 && !uniform.contains(&i))
                            {
                                return None;
                            }
                            i
                        }
                        _ => return None,
                    };
                    (!indirect[input]
                        && written[input].is_none_or(|driver| driver < id)
                        && self.variables[input].array_dims.is_empty())
                    .then_some(aliases[input])
                })
                && bus >= top
                && !used[bus]
                && !indirect[bus]
                && self.variables[bus].width == width
                && self.variables[bus].array_dims.iter().all(|&n| n == 1)
            {
                uniform.insert(bus);
            }
            let Stmt::Assign(i, expr) = stmt else {
                continue;
            };
            let target = &self.variables[*i];
            if *i < top
                || used[*i]
                || first_read[*i] <= id
                || expr.width != target.width
                || target.width == 0
                || !target.array_dims.is_empty()
            {
                continue;
            }
            // A packed assignment preserves every bit of a same-width
            // read, even across a change in signedness. A resize inside
            // the expression could have discarded bits or extended the
            // sign. Keep clock and broadcast recognition scalar.
            let mut read = expr;
            if target.width > 1 {
                if clocks.contains_key(i) || target.value_kind.is_handle() {
                    continue;
                }
                while let Op::Unary(UnaryOp::Ident, inner) = &read.op {
                    if inner.width != target.width {
                        break;
                    }
                    read = inner;
                }
            }
            let (j, bit) = match &read.op {
                Op::Read(j)
                    if self.variables[*j].width == target.width
                        && !self.variables[*j].value_kind.is_handle() =>
                {
                    (*j, None)
                }
                Op::Select(base, bit) if clocks.contains_key(i) => {
                    let Op::Read(j) = base.op else { continue };
                    if base.width != self.variables[j].width || *bit >= base.width {
                        continue;
                    }
                    (j, Some(*bit))
                }
                _ => continue,
            };
            let source = &self.variables[j];
            if indirect[j]
                || written[j].is_some_and(|last| last >= id)
                || target.is_4state != source.is_4state
                // A singleton unpacked array has only one packed word
                // to select from. Never forward the array itself.
                || (!source.array_dims.is_empty()
                    && (bit.is_none() || source.array_dims.iter().any(|&n| n != 1)))
            {
                continue;
            }
            let Some(&count) = clocks.get(i) else {
                aliases[*i] = aliases[j];
                removed.push(*i);
                continue;
            };
            if !matches!(
                target.kind,
                celox_design::DomainKind::ClockPosedge | celox_design::DomainKind::ClockNegedge
            ) || self.aliases.contains_key(i)
            {
                continue;
            }
            let key = if let Some(bit) = bit {
                // Identical selects already read the same lane. Different
                // lanes can share only when their driver repeats one bit.
                let ranges = buses.entry(j).or_insert_with(|| {
                    let Some(driver) = written[j] else {
                        return Vec::new();
                    };
                    if uniform.contains(&j) {
                        return std::iter::once(0..source.width).collect();
                    }
                    if let Stmt::Assign(bus, value) = &body[driver] {
                        // Require a private bus with a single continuous
                        // driver. A procedural write could split the lanes.
                        if *bus == j
                            && j >= top
                            && !used[j]
                            && value.width == source.width
                            && repeated_bit(value).is_some()
                        {
                            return std::iter::once(0..source.width).collect();
                        }
                        return Vec::new();
                    }
                    broadcasts(&body[driver], j, source.width).unwrap_or_default()
                });
                let pos = ranges.partition_point(|range| range.end <= bit);
                let bit = ranges
                    .get(pos)
                    .filter(|range| range.contains(&bit))
                    .map_or(bit, |range| range.start);
                ClockSource::Lane { bus: j, bit }
            } else {
                ClockSource::Wire(aliases[j])
            };
            candidates.push((*i, key, count.max(1)));
        }
        if candidates.len() > 1 {
            // Sampling an NBA earlier or later must not cross a blocking
            // write to its inputs, even from an unrelated clock domain.
            active_writes.extend(self.call_writes.iter().copied());
            if !active_writes.is_empty() {
                for (clock, stmts) in &self.ff {
                    for stmt in stmts {
                        stmt.visit(
                            &mut |i| used[*clock] |= active_writes.contains(&i),
                            &mut |_| {},
                        );
                    }
                }
            }
            // Only the remaining drivers can observe a clock's level.
            for stmt in &body {
                if !matches!(stmt, Stmt::Assign(i, _) if aliases[*i] != *i) {
                    stmt.visit(&mut |i| used[aliases[i]] = true, &mut |_| {});
                }
            }
            self.share_private_clocks(candidates, &mut used, &mut aliases, &mut removed);
        }
        if !removed.is_empty() {
            let mut base = Relocation {
                offset: 0,
                sites: 0,
                externs: 0,
                aliases: &aliases,
                referenced: &mut [],
                reads: &mut [],
            };
            self.retain_drivers(&mut body, |stmt| {
                if matches!(stmt, Stmt::Assign(i, _) if aliases[*i] != *i) {
                    return false;
                }
                stmt.relocate(&mut base);
                true
            });
            for (handle, signal) in &mut self.sensed_signals {
                *handle = aliases[*handle];
                *signal = aliases[*signal];
            }
        }
        self.comb = body;
        removed
    }

    /// Keep one continuous driver for sibling clock copies. Do not move
    /// the edge to the source itself: a procedural pulse can end before
    /// the copies settle. The first copy retains that update boundary.
    fn share_private_clocks(
        &mut self,
        candidates: Vec<(usize, ClockSource, usize)>,
        used: &mut [bool],
        aliases: &mut [usize],
        removed: &mut Vec<usize>,
    ) {
        // Even identical copies can have different first edges if they
        // start at different levels. Require a single packed initializer
        // or the same implicit default on both copies.
        let mut initial = HashMap::default();
        for init in &self.initial {
            if !matches!(init.data, celox_design::InitialStateData::Packed { .. })
                || initial.insert(init.address, &init.data).is_some()
            {
                used[init.address] = true;
            }
        }
        // Bound compilation latency by the number of values sampled,
        // including guards and dynamic addresses. This lets many small
        // siblings reuse one trigger. With per-group activity masks,
        // inactive register banks can skip both sampling and publication.
        // Keep the merged sample count below the slot limit of the paired emitter.
        let budget = if self.processes.len() >= 64 {
            4096
        } else {
            usize::MAX
        };
        let mut groups = HashMap::default();
        let before = removed.len();
        for (clock, source, cost) in candidates {
            if used[clock] {
                continue;
            }
            let var = &self.variables[clock];
            let group = groups.entry((source, var.kind)).or_insert((clock, 0));
            if group.1 > budget.saturating_sub(cost) {
                *group = (clock, 0);
            }
            let owner = group.0;
            if owner == clock {
                group.1 = cost;
            } else if self.variables[owner].var_kind == var.var_kind
                && self.variables[owner].type_kind == var.type_kind
                && initial.get(&owner) == initial.get(&clock)
            {
                group.1 += cost;
                aliases[clock] = owner;
                removed.push(clock);
            }
        }
        if before != removed.len() {
            for (clock, _) in &mut self.ff {
                *clock = aliases[*clock];
            }
            for owner in self.aliases.values_mut() {
                *owner = aliases[*owner];
            }
            for &clock in &removed[before..] {
                self.aliases.insert(clock, aliases[clock]);
            }
        }
    }

    /// Replace references to other instances' signals before ordering
    /// the design. Reads, writes and event controls must all share a slot.
    pub fn bind_references(&mut self, aliases: &[usize]) {
        self.bindings
            .extend(aliases.iter().copied().enumerate().filter(|(a, b)| a != b));
        self.relocate(
            &mut Relocation {
                referenced: &mut [],
                reads: &mut [],
                offset: 0,
                sites: 0,
                externs: 0,
                aliases,
            },
            0,
            None,
        );
    }

    /// Resolve %m for imported routines once the whole hierarchy is linked.
    /// Unqualified requests still use the scope of the executing process.
    pub fn bind_host_scopes(&mut self, homes: &celox_design::SiteHomes) -> Option<()> {
        use crate::shared::scopes::{HomeNames, bind_scope, elaborated_scope_name};
        use crate::{HashSet, InstancePath};
        use celox_design::InstanceId;

        let mut requests = self
            .processes
            .iter_mut()
            .filter_map(|p| {
                let scope = p.origin.scope.as_deref();
                let frame = p.frame.as_mut()?;
                Some(
                    frame
                        .requests
                        .iter_mut()
                        .filter(|r| r.home.is_some())
                        .map(move |r| (scope, r)),
                )
            })
            .flatten()
            .peekable();
        if self.report_homes.is_empty() && requests.peek().is_none() {
            return Some(());
        }
        let mut expanded = HashMap::default();
        let mut indexed = HashSet::default();
        expanded.insert(InstancePath(Vec::new()), InstanceId(0));
        for (n, instance) in self.instances.iter().enumerate() {
            let id = InstanceId(n + 1);
            expanded.insert(InstancePath(instance.path.clone()), id);
            if instance.indexed {
                indexed.insert(id);
            }
        }
        let holders: HashMap<_, _> = expanded
            .keys()
            .map(|path| {
                (
                    elaborated_scope_name(&self.name, path, &expanded, &indexed),
                    path,
                )
            })
            .collect();
        let names = HomeNames::new(&self.name, &expanded, &indexed, homes);
        for (index, home) in self.report_homes.drain(..) {
            let report = self.sites.get_mut(index)?;
            let holder = holders.get(report.scope.as_deref()?)?;
            report.scope = Some(names.resolve(holder, &home)?);
        }
        for (scope, request) in requests {
            let holder = holders.get(scope?)?;
            let name = names.resolve(holder, &request.home.take()?)?;
            bind_scope(request, name);
        }
        Some(())
    }

    /// Append a child after its parent's local declarations. The returned
    /// offset converts the child's port indices to indices in this plan.
    pub fn append(&mut self, name: &str, mut child: Plan) -> usize {
        let base = self.variables.len();
        child.relocate(
            &mut Relocation {
                referenced: &mut [],
                reads: &mut [],
                offset: base,
                sites: self.sites.len(),
                externs: self
                    .extern_functions
                    .len()
                    .try_into()
                    .expect("extern function count fits u32"),
                aliases: &[],
            },
            self.processes.len(),
            Some(name),
        );
        let segment = (name.to_owned(), 0);
        self.instances.push(Instance {
            name: child.name.clone(),
            first: base,
            indexed: false,
            path: vec![segment.clone()],
            scale: child.scale,
        });
        for mut instance in child.instances {
            instance.path.insert(0, segment.clone());
            instance.first += base;
            self.instances.push(instance);
        }
        self.evcd_ports.append(&mut child.evcd_ports);
        self.embedded_strings.extend(
            child
                .embedded_strings
                .into_iter()
                .map(|(id, bits)| (base + id, bits)),
        );
        append_child(&mut self.variables, child.variables);
        self.imports
            .extend(child.imports.into_iter().map(|(i, p, v)| (base + i, p, v)));
        self.bindings.extend(
            child
                .bindings
                .into_iter()
                .map(|(formal, actual)| (base + formal, base + actual)),
        );
        self.allow_undriven_parts |= child.allow_undriven_parts;
        self.reactive_comb |= child.reactive_comb;
        self.call_writes.append(&mut child.call_writes);
        self.forces.append(&mut child.forces);
        self.testbench_locals.append(&mut child.testbench_locals);
        self.procedural_outputs
            .append(&mut child.procedural_outputs);
        self.after_initials.append(&mut child.after_initials);
        self.functions
            .extend(child.functions.into_iter().map(|(i, f)| (i + base, f)));
        append_child(&mut self.sample_shadows, child.sample_shadows);
        append_child(&mut self.initial_copies, child.initial_copies);
        append_child(&mut self.sensed_signals, child.sensed_signals);
        for init in &mut child.initial {
            init.address += base;
        }
        append_child(&mut self.initial, child.initial);
        append_child(&mut self.comb, child.comb);
        append_child(&mut self.ff, child.ff);
        self.reset_clock_map.extend(child.reset_clock_map);
        let relocate_scope = |scope: &mut Option<String>| {
            let suffix = scope
                .as_deref()
                .and_then(|s| s.strip_prefix(&child.name))
                .unwrap_or_default();
            *scope = Some(format!("{}.{name}{suffix}", self.name));
        };
        for mut p in child.processes {
            relocate_scope(&mut p.origin.scope);
            self.processes.push(p);
        }
        self.extern_functions.extend(child.extern_functions);
        let site_base = self.sites.len();
        self.report_homes.extend(
            child
                .report_homes
                .into_iter()
                .map(|(index, home)| (site_base + index, home)),
        );
        for mut site in child.sites {
            if let Some(celox_design::DeferredSite::Action { queue, .. }) = &mut site.deferred {
                *queue += site_base as u32;
            }
            relocate_scope(&mut site.scope);
            self.sites.push(site);
        }
        base
    }

    /// Follow input ports back to the host-visible edge source. A clock
    /// with several fanout ports still samples all registers in one domain.
    /// Untimed SystemVerilog can forward an external clock through a
    /// scalar assignment in an interface or its modport driver. Timed
    /// processes observe the update itself, so keep those edges distinct.
    pub fn bind_events(&mut self, follow_assignments: bool) -> Option<()> {
        // A child output must cross at least one instance boundary.
        // Find the first boundary after the destination instead of walking
        // the hierarchy again for each scalar output connection.
        let mut starts = Vec::new();
        if !follow_assignments {
            starts.extend(self.instances.iter().map(|child| child.first));
            starts.sort_unstable();
        }
        let crosses_boundary = |dst: usize, src: usize| {
            dst < src
                && starts
                    .get(starts.partition_point(|&first| first <= dst))
                    .is_some_and(|&first| first <= src)
        };
        let mut inputs = HashMap::default();
        for stmt in &self.comb {
            if let Stmt::Assign(dst, rhs) = stmt
                && rhs.width == 1
                && self.variables[*dst].width == 1
            {
                let mut expr = rhs;
                while let Op::Unary(UnaryOp::Ident, inner) = &expr.op {
                    expr = inner;
                }
                if let Op::Read(src) = expr.op
                    && self.variables[src].width == 1
                    // A child output forwarded to its parent also denotes
                    // the originating clock. Sampling the port connection
                    // before the first settle can invent an X-to-0 edge.
                    && (follow_assignments
                        // A continuous copy of an existing event with
                        // matching polarity shares its startup baseline.
                        || self.variables[src].kind != celox_design::DomainKind::Other
                            && self.variables[src].kind == self.variables[*dst].kind
                            && !self.procedural_outputs.contains(dst)
                        || self.variables[*dst].var_kind == crate::VariableKind::Input
                        || self.variables[src].var_kind == crate::VariableKind::Output
                            && crosses_boundary(*dst, src))
                    && (!self.variables[src].is_4state || self.variables[*dst].is_4state)
                {
                    inputs.insert(*dst, src);
                }
            }
        }
        let mut resets: Vec<_> = self.reset_clock_map.keys().copied().collect();
        for event in self
            .ff
            .iter_mut()
            .map(|(event, _)| event)
            .chain(&mut resets)
        {
            let mut chain = Vec::new();
            let kind = self.variables[*event].kind;
            let type_kind = self.variables[*event].type_kind;
            while let Some(&parent) = inputs.get(event) {
                if chain.len() >= inputs.len() {
                    return None;
                }
                let target = &mut self.variables[parent].metadata;
                if target.kind != celox_design::DomainKind::Other && target.kind != kind {
                    // This assignment is itself an event source when its
                    // input is observed with another edge or reset role.
                    break;
                }
                chain.push(*event);
                *event = parent;
                target.kind = kind;
                target.type_kind = type_kind;
            }
            for alias in chain {
                self.aliases.insert(alias, *event);
            }
        }
        for (reset, clock) in std::mem::take(&mut self.reset_clock_map) {
            let reset = *self.aliases.get(&reset).unwrap_or(&reset);
            let clock = *self.aliases.get(&clock).unwrap_or(&clock);
            self.reset_clock_map.entry(reset).or_insert(clock);
        }
        Some(())
    }
}
