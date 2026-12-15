//! Link a specialized child into the parent's signal table, keeping the
//! declaration order and source identities of each instance intact.

use super::*;

#[derive(Debug)]
pub struct Instance {
    pub path: Vec<(String, usize)>,
    pub name: String,
    pub first: usize,
    pub indexed: bool,
    pub scale: TimeScale,
}

/// One pass handles both instance offsets and references to signals
/// owned by another instance. The latter are already absolute indices.
#[derive(Clone, Copy)]
struct Relocation<'a> {
    offset: usize,
    aliases: &'a [usize],
}

impl Relocation<'_> {
    fn index(self, slot: usize) -> usize {
        self.aliases
            .get(slot)
            .copied()
            .unwrap_or(slot + self.offset)
    }
}

impl FunctionStep {
    fn relocate(&mut self, base: Relocation<'_>, sites: usize) {
        let (first, second) = match self {
            Self::Execute(s) => return s.relocate(base, sites),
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
                        stmt.relocate(base, sites);
                    }
                }
                for stmt in default {
                    stmt.relocate(base, sites);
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
                    step.relocate(base, sites);
                }
                return;
            }
            Self::Disable(_) | Self::Return | Self::Break | Self::Continue => return,
        };
        for stmt in first.iter_mut().chain(second) {
            stmt.relocate(base, sites);
        }
    }
}

impl Expr {
    fn relocate(&mut self, base: Relocation<'_>) {
        match &mut self.op {
            Op::Read(i) => *i = base.index(*i),
            Op::Invoke(call) => {
                call.function = base.index(call.function);
                for (formal, actual) in &mut call.references {
                    *formal = base.index(*formal);
                    *actual = base.index(*actual);
                }
                for (slot, value) in &mut call.outputs {
                    *slot = base.index(*slot);
                    value.relocate(base);
                }
                for arg in call.arguments.iter_mut().chain(&mut call.dependencies) {
                    arg.relocate(base);
                }
            }
            Op::String(..) | Op::Const(..) | Op::Time(_) => {}
            Op::Unary(_, e) | Op::RealCount(e) | Op::Select(e, _) => e.relocate(base),
            Op::Binary(_, a, b)
            | Op::StringCompare(_, a, b)
            | Op::Power(a, b)
            | Op::Slice(a, b) => {
                a.relocate(base);
                b.relocate(base);
            }
            Op::Mux(c, a, b) => {
                c.relocate(base);
                a.relocate(base);
                b.relocate(base);
            }
            Op::Channel {
                endpoints: parts, ..
            }
            | Op::Gather(_, parts)
            | Op::Lookup(parts)
            | Op::Object(_, parts)
            | Op::Container(_, _, parts)
            | Op::StringMethod(_, parts)
            | Op::Concat(parts) => parts.iter_mut().for_each(|p| p.relocate(base)),
        }
    }
}

impl Stmt {
    fn relocate(&mut self, base: Relocation<'_>, sites: usize) {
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
                    stmt.relocate(base, sites);
                }
            }
            Self::Emit(site, args) => {
                *site += sites;
                for expr in args {
                    expr.relocate(base);
                }
            }
            Self::Eval(e) => e.relocate(base),
            Self::Break => {}
            Self::Blocking(stmt) | Self::Active(stmt) => stmt.relocate(base, sites),
            Self::OnChange(inputs, body, state) => {
                if let Some(state) = state {
                    *state = base.index(*state);
                }
                for (input, _, _) in inputs {
                    *input = base.index(*input);
                }
                for stmt in body {
                    stmt.relocate(base, sites);
                }
            }
            Self::Block(body) | Self::Call(body) | Self::Parallel(body) => {
                for stmt in body {
                    stmt.relocate(base, sites);
                }
            }
            Self::If(cond, a, b) => {
                cond.relocate(base);
                for stmt in a.iter_mut().chain(b) {
                    stmt.relocate(base, sites);
                }
            }
        }
    }
}

impl Plan {
    fn relocate(
        &mut self,
        base: Relocation<'_>,
        sites: usize,
        process_base: usize,
        name: Option<&str>,
    ) {
        for i in &mut self.call_writes {
            *i = base.index(*i);
        }
        for function in self.functions.values_mut() {
            for i in function
                .locals
                .iter_mut()
                .chain(&mut function.parameters)
                .chain(&mut function.result)
            {
                *i = base.index(*i);
            }
            for stmt in &mut function.body {
                stmt.relocate(base, sites);
            }
        }
        for (src, copy) in &mut self.sample_shadows {
            *src = base.index(*src);
            *copy = base.index(*copy);
        }
        for stmt in &mut self.comb {
            stmt.relocate(base, sites);
        }
        for (event, body) in &mut self.ff {
            *event = base.index(*event);
            for stmt in body {
                stmt.relocate(base, sites);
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
                {
                    *i = base.index(*i);
                }
            }
            for (index, _) in p.waits.iter_mut().flatten() {
                *index = base.index(*index);
            }
            for action in &mut p.actions {
                match action {
                    Action::Nonblocking(i, pos, _, e, delay, character) => {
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
                    | Action::DeferActive
                    | Action::AssertionRegion { .. } => {}
                    Action::Probe(i, e) | Action::Assign(i, e) | Action::Sample(i, e) => {
                        *i = base.index(*i);
                        e.relocate(base);
                    }
                    Action::Eval(expr) => expr.relocate(base),
                    Action::Execute(stmt) => stmt.relocate(base, sites),
                    Action::IfFalse(e, _) | Action::Pause(e, _) => e.relocate(base),
                    Action::Emit(site, args) => {
                        *site += sites;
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
                        Request::Written(i) | Request::Next { clock: i, .. } => *i = base.index(*i),
                        Request::Reset { clock, signal, .. } => {
                            *clock = base.index(*clock);
                            *signal = base.index(*signal);
                        }
                        Request::Assert { site, args, .. } | Request::Display { site, args } => {
                            *site += sites;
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
                    | Action::EndChild
                    | Action::Local(_)
                    | Action::WaitFork
                    | Action::DisableFork
                    | Action::Delay(_)
                    | Action::Wait(_)
                    | Action::LevelWait(_)
                    | Action::Jump(_)
                    | Action::Exit
                    | Action::Finish => {}
                }
            }
        }
    }

    /// Replace references to other instances' signals before ordering
    /// the design. Reads, writes and event controls must all share a slot.
    pub fn bind_references(&mut self, aliases: &[usize]) {
        self.bindings
            .extend(aliases.iter().copied().enumerate().filter(|(a, b)| a != b));
        self.relocate(Relocation { offset: 0, aliases }, 0, 0, None);
    }

    /// Append a child after its parent's local declarations. The returned
    /// offset converts the child's port indices to indices in this plan.
    pub fn append(&mut self, name: &str, mut child: Plan) -> usize {
        let base = self.variables.len();
        child.relocate(
            Relocation {
                offset: base,
                aliases: &[],
            },
            self.sites.len(),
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
        self.variables.append(&mut child.variables);
        self.imports
            .extend(child.imports.into_iter().map(|(i, p, v)| (base + i, p, v)));
        self.call_writes.append(&mut child.call_writes);
        self.functions
            .extend(child.functions.into_iter().map(|(i, f)| (i + base, f)));
        self.sample_shadows.append(&mut child.sample_shadows);
        for mut init in child.initial {
            init.address += base;
            self.initial.push(init);
        }
        self.comb.append(&mut child.comb);
        self.ff.append(&mut child.ff);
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
        let site_base = self.sites.len();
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
                        || self.variables[*dst].var_kind == crate::VariableKind::Input
                        || self.variables[src].var_kind == crate::VariableKind::Output
                            && self.instances.iter().any(|child| *dst < child.first && child.first <= src))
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
            let source = self.variables[*event].metadata.clone();
            while let Some(&parent) = inputs.get(event) {
                if chain.len() >= inputs.len() {
                    return None;
                }
                chain.push(*event);
                *event = parent;
                let target = &mut self.variables[parent].metadata;
                if target.kind != celox_design::DomainKind::Other && target.kind != source.kind {
                    return None;
                }
                target.kind = source.kind;
                target.type_kind = source.type_kind;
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
