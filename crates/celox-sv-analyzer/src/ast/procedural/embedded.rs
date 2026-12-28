//! Single-tick procedural concurrent assertions (IEEE 1800-2023 16.14.6).
use super::*;
use celox_sv_syntax::{
    AssertionHeader, Declarations, EventControl, ExprKind, Procedure, ProcedureKind, StatementKind,
    TimingControlId, TimingControlKind, TimingEdge,
};
use std::collections::BTreeMap;

/// With no loop, fork, or intervening suspension each assertion can be
/// reached at most once per activation. Its pending instance needs one
/// bit, shared by the procedure and the monitor for that statement.
pub(super) struct EmbeddedAssertions {
    pub clock: TimingControlId,
    pending: Vec<(String, Vec<Stmt>)>,
}

fn edge(native: &Declarations, clock: TimingControlId) -> Option<(TimingEdge, &str)> {
    let TimingControlKind::Event(EventControl::Items(items)) = &native.timing_control(clock).kind
    else {
        return None;
    };
    let [item] = items.as_slice() else {
        return None;
    };
    if item.iff.is_some() || !matches!(item.edge, TimingEdge::Pos | TimingEdge::Neg) {
        return None;
    }
    let ExprKind::Name(name) = &native.expression(item.expression).kind else {
        return None;
    };
    Some((item.edge, instances::identifier_key(&name.spelling)))
}

/// A constant index can be part of a hierarchical name (23.6, 25.5,
/// 27.4) or select bits of packed storage (7.4). Use the ordinary
/// expression binder to tell which signal and which bits it denotes.
#[derive(Default)]
pub(in crate::ast) struct ClockSelections {
    syntax: Option<BTreeMap<usize, celox_sv_syntax::ExprId>>,
}

pub(in crate::ast) struct Selected {
    syntax: celox_sv_syntax::ExprId,
    signal: String,
    bits: BitRange,
}

type Selections = BTreeMap<usize, Selected>;

impl Selected {
    fn portion(&self) -> Portion<'static> {
        match self.bits {
            Some((low, high)) => Portion::Bits(low, high),
            None => Portion::Members(Vec::new()),
        }
    }
}

impl ClockSelections {
    /// Index syntax once per scope. Each generate iteration can give
    /// the same authored index a different value.
    fn index(native: &Declarations) -> BTreeMap<usize, celox_sv_syntax::ExprId> {
        let mut paths = BTreeMap::new();
        for (id, node) in native.expression_nodes() {
            let mut part = node;
            while let ExprKind::Member { expression, .. } = &part.kind {
                part = native.expression(*expression);
            }
            if matches!(part.kind, ExprKind::Select { .. }) {
                // For p[0].state.clk keep the full path, not p[0].
                let best = paths.entry(node.tokens.start).or_insert(id);
                if node.tokens.end > native.expression(*best).tokens.end {
                    *best = id;
                }
            }
        }
        paths
    }

    // A procedural declaration can hide a parameter used by the
    // enclosing scope (6.20.5, 6.21). The module's dimensions alone
    // cannot establish the value of such an index.
    fn uses_local(
        root: celox_sv_syntax::ExprId,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dimensions: &PackedDimensions,
    ) -> bool {
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            let kind = &tree.declarations().expression(id).kind;
            if let ExprKind::Name(name) = kind
                && validation::local_constant_shadow(tree, session, dimensions, name.value(), id)
            {
                return true;
            }
            pending.extend(effects::operands(kind));
        }
        false
    }

    fn bind(
        &mut self,
        procedure: &Procedure,
        tree: &AnalysisContext<'_>,
        session: &mut Session,
        dimensions: &PackedDimensions,
    ) -> Selections {
        let mut names = Selections::new();
        let native = tree.declarations();
        let syntax = self.syntax.get_or_insert_with(|| Self::index(native));
        let locals = procedure.authored_statements.iter().any(|id| {
            matches!(
                native.statement(*id).kind,
                StatementKind::Declaration(_) | StatementKind::Loop { .. }
            )
        });
        let mut bind = |id| {
            if locals && Self::uses_local(id, tree, session, dimensions) {
                return None;
            }
            let target =
                expression_binding::selected_lvalue(id, native, tree, session, dimensions, false)
                    .ok()?;
            let bits = match &target {
                LValue::Ident(_) => None,
                LValue::Select { msb, lsb, .. } => {
                    let value =
                        |bound| eval_ast_const_expr(&tree.functions, bound, &dimensions.const_env);
                    let (a, b) = (value(msb)?, value(lsb)?);
                    Some((a.min(b), a.max(b)))
                }
                _ => return None,
            };
            Some(Selected {
                syntax: id,
                signal: target.name().to_owned(),
                bits,
            })
        };
        for (&at, &root) in syntax.range(procedure.tokens.range()) {
            let mut id = root;
            // Keep the longest statically bound prefix. In p[0].clocks[i]
            // a dynamic i reads the entire vector of p[0] and the index,
            // but no part of p[1] (16.14.6 c.2).
            while let ExprKind::Select { expression, .. } | ExprKind::Member { expression, .. } =
                native.expression(id).kind
            {
                if let Some(reference) = bind(id) {
                    names.insert(at, reference);
                    break;
                }
                id = expression;
            }
        }
        names
    }
}

/// An immediate assertion becomes an ordinary conditional in the IR.
/// Before that distinction is lost, check each event expression for
/// uses outside assertions (16.14.6 c.2). A packed member selection
/// also needs this check before lowering loses its member name.
pub(in crate::ast) fn assertion_clock_uses(
    procedure: &Procedure,
    tree: &AnalysisContext<'_>,
    item: &generate::Item,
    dimensions: &PackedDimensions,
    session: &mut Session,
    paths: &mut ClockSelections,
) -> (Vec<bool>, Selections) {
    let native = tree.declarations();
    let mut event = None;
    let mut spans = Vec::new();
    for &id in &procedure.authored_statements {
        let stmt = native.statement(id);
        match stmt.kind {
            StatementKind::Assertion { .. } => spans.push(stmt.tokens),
            StatementKind::Timing { control, .. } => {
                if event.replace(native.timing_control(control)).is_some() {
                    return Default::default();
                }
            }
            _ => {}
        }
    }
    let Some(event) = event else {
        return Default::default();
    };
    let TimingControlKind::Event(control) = &event.kind else {
        return Default::default();
    };
    // Simple controls with no assertions use the bound reads and writes.
    // Only inspect selections in a procedure that can need them.
    if spans.is_empty() {
        let EventControl::Items(items) = control else {
            return Default::default();
        };
        if !items.iter().any(|item| {
            matches!(
                &native
                    .expression(expression_binding::ungroup(item.expression, native))
                    .kind,
                ExprKind::Member { .. } | ExprKind::Select { .. }
            )
        }) {
            // A list on a timed process must identify every event.
            let uses = if items.len() > 1 {
                vec![false; items.len()]
            } else {
                Vec::new()
            };
            return (uses, Selections::new());
        }
    }
    let selections = paths.bind(procedure, tree, session, dimensions);
    let assertions = !spans.is_empty();
    spans.push(event.tokens);
    let Some(other) = outside_terms(
        tree,
        item,
        dimensions,
        &selections,
        native.statement(procedure.body).tokens,
        spans,
    ) else {
        return (Vec::new(), selections);
    };
    let tokens = native.token_slice();
    let allowed = |expr| {
        let range = native
            .expression(expression_binding::ungroup(expr, native))
            .tokens;
        if selections
            .get(&range.start)
            .is_some_and(|reference| native.expression(reference.syntax).tokens == range)
        {
            // An index may itself read a signal, including when it
            // folds. Compare all the event's terms with the body.
            let Some(event) = outside_terms(tree, item, dimensions, &selections, range, Vec::new())
            else {
                return false;
            };
            return event.paths.into_iter().all(|(name, portions)| {
                portions
                    .into_iter()
                    .all(|portion| !other.uses(&name, portion))
            });
        }
        if let Some(path) = reference_path(native, expr) {
            return !other.mentions(&path);
        }
        if !assertions {
            return false;
        }
        let Some(terms) = tokens.get_range(native.expression(expr).tokens.range()) else {
            return false;
        };
        let mut names = terms.filter_map(identifier).peekable();
        names.peek().is_some() && names.all(|name| !other.names.contains(name))
    };
    let uses = match control {
        EventControl::Named(expr) => vec![allowed(*expr)],
        EventControl::Items(items) => items.iter().map(|item| allowed(item.expression)).collect(),
        _ => Vec::new(),
    };
    (uses, selections)
}

impl BodyBuilder<'_, '_, '_> {
    pub(in crate::ast) fn take_assertion_calls(
        &mut self,
        item: &generate::Item,
    ) -> Vec<(String, Vec<bool>)> {
        let mut calls = self.clock_assertion_calls.take().unwrap_or_default();
        for (name, _) in &mut calls {
            if !name.contains('@') {
                *name = item.name(name);
            }
        }
        calls
    }
}

/// A call outside an assertion can use the clock without spelling its
/// name in the procedure. Check it before the process is lowered to a
/// kernel or retained as an edge-triggered process (16.14.6 c.2).
pub(super) fn check_indirect_clock_uses(
    process: &mut FfProcess,
    definitions: &HashMap<&str, &Subroutine>,
    aliases: &crate::ir::InstanceAliases,
) {
    let assertions = std::mem::take(&mut process.assertion_calls);
    if definitions.is_empty() || !process.events.iter().any(|event| event.only_in_assertions) {
        return;
    }
    let uses = indirect_uses(&process.body, assertions, definitions);
    for event in &mut process.events {
        if aliases.any(&event.signal, |name| uses.contains_key(name)) {
            event.only_in_assertions = false;
        }
    }
}

/// Event controls on packed fields lower to waits. A call that uses
/// flags.reset doesn't disqualify flags.clk, but one that uses the whole
/// record (or a dynamic selection that might overlap) does.
pub(super) fn check_indirect_wait_uses(
    process: &mut InitialProcess,
    definitions: &HashMap<&str, &Subroutine>,
    aliases: &crate::ir::InstanceAliases,
) {
    let info = &mut process.assertion_clock_uses;
    let assertions = std::mem::take(&mut info.calls);
    if process.synthetic || definitions.is_empty() || !info.events.contains(&true) {
        return;
    }
    // Only the repeating procedures have a surrounding loop.
    let body = match process.body.as_slice() {
        [Stmt::Loop { body, .. }] => body.as_slice(),
        body => body,
    };
    let Some((Stmt::WaitEvent(items), rest)) = body.split_first() else {
        return;
    };
    let uses = indirect_uses(rest, assertions, definitions);
    for (allowed, item) in info.events.iter_mut().zip(items) {
        procedural_assigns::selected_reads(&item.expr, &mut |name, selection| {
            if aliases.any(name, |term| {
                let Some(ranges) = uses.get(term) else {
                    return false;
                };
                let event = bit_range(selection);
                ranges.iter().any(|access| match (event, *access) {
                    (Some((a, b)), Some((c, d))) => a <= d && c <= b,
                    _ => true,
                })
            }) {
                *allowed = false;
            }
        });
    }
}

type BitRange = Option<(i128, i128)>;

fn bit_range(selection: Option<(&ConstExpr, &ConstExpr)>) -> BitRange {
    let (msb, lsb) = selection?;
    let env = ConstEnv::default();
    let a = typecheck::eval_const_expr_in_env(msb, &env)?;
    let b = typecheck::eval_const_expr_in_env(lsb, &env)?;
    Some((a.min(b), a.max(b)))
}

fn indirect_uses(
    body: &[Stmt],
    assertions: Vec<(String, Vec<bool>)>,
    definitions: &HashMap<&str, &Subroutine>,
) -> HashMap<String, HashSet<BitRange>> {
    // The same subroutine can be used both inside and outside assertions.
    // Subtract occurrences, distinguishing calls that evaluate defaults.
    let mut counts = HashMap::default();
    for call in assertions {
        *counts.entry(call).or_insert(0usize) += 1;
    }
    let mut roots = final_procedures::walk_calls(body.iter());
    roots.calls.retain(|call| {
        if let Some(count) = counts.get_mut(call)
            && *count != 0
        {
            *count -= 1;
            return false;
        }
        true
    });

    let mut pending = vec![roots];
    let mut visited = HashSet::default();
    let mut uses: HashMap<String, HashSet<BitRange>> = HashMap::default();
    let mut writes = HashSet::default();
    while let Some(calls) = pending.pop() {
        let (_, _, callees, defaults) = final_procedures::expand(&calls, definitions);
        let mut read = |expr: &Expr| {
            procedural_assigns::selected_reads(expr, &mut |name, selection| {
                uses.entry(name.to_owned())
                    .or_default()
                    .insert(bit_range(selection));
            })
        };
        for default in defaults {
            read(default);
        }
        for name in callees {
            let Some(sub) = definitions.get(name.as_str()) else {
                continue;
            };
            if !visited.insert(&sub.name) {
                continue;
            }
            let body = sub.body.iter().chain(&sub.sensitivity_body);
            for stmt in body.clone() {
                stmt.visit(
                    &mut read,
                    &mut |lhs| {
                        let selection = match lhs {
                            LValue::Select { msb, lsb, .. } => Some((msb, lsb)),
                            _ => None,
                        };
                        writes.insert((lhs.name().to_owned(), bit_range(selection)));
                    },
                    &mut |_| {},
                );
            }
            pending.push(final_procedures::walk_calls(body));
        }
    }
    for (name, range) in writes {
        uses.entry(name).or_default().insert(range);
    }
    uses
}

/// A simple or hierarchical name, retaining escaped identifiers as
/// individual components even when they contain dots.
fn reference_path(native: &Declarations, mut id: celox_sv_syntax::ExprId) -> Option<Vec<&str>> {
    let mut path = Vec::new();
    loop {
        match &native
            .expression(expression_binding::ungroup(id, native))
            .kind
        {
            ExprKind::Name(name) => {
                path.push(instances::identifier_key(&name.spelling));
                path.reverse();
                return (!path.is_empty()).then_some(path);
            }
            ExprKind::Member {
                expression,
                separator,
                name,
            } if separator == "." => {
                path.push(instances::identifier_key(&name.spelling));
                id = *expression;
            }
            _ => return None,
        }
    }
}

fn identifier(token: celox_sv_syntax::TokenView<'_>) -> Option<&str> {
    if token.text == "$root" {
        Some(token.text)
    } else {
        token
            .identifier()
            .map(|_| instances::identifier_key(token.text))
    }
}

/// A reference to the whole variable overlaps all its members.
/// Packed members, including members of different views of a union
/// (7.3.1), are compared by their bit positions in the same signal.
#[derive(PartialEq, Eq, Hash)]
enum Portion<'a> {
    Members(Vec<&'a str>),
    Bits(i128, i128),
}

impl Portion<'_> {
    fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bits(a, b), Self::Bits(c, d)) => a <= d && c <= b,
            (Self::Members(a), Self::Members(b)) => a.starts_with(b) || b.starts_with(a),
            _ => true,
        }
    }
}

struct Terms<'a> {
    tree: &'a AnalysisContext<'a>,
    item: &'a generate::Item,
    dimensions: &'a PackedDimensions,
    /// Fallback for event expressions other than names.
    names: HashSet<&'a str>,
    paths: HashMap<String, HashSet<Portion<'a>>>,
}

impl<'a> Terms<'a> {
    fn collect(&mut self, tokens: impl Iterator<Item = celox_sv_syntax::TokenView<'a>>) {
        let mut tokens = tokens.filter(|token| !token.is_trivia()).peekable();
        let mut after_dot = false;
        while let Some(token) = tokens.next() {
            let Some(name) = identifier(token) else {
                after_dot = token.text == ".";
                continue;
            };
            // In f(.clk(x)), clk names a formal, not the local clock.
            if after_dot && tokens.peek().is_some_and(|t| t.text == "(") {
                after_dot = false;
                continue;
            }
            after_dot = false;
            let mut path = vec![name];
            while tokens.next_if(|t| t.text == ".").is_some() {
                let Some(member) = tokens.peek().copied().and_then(identifier) else {
                    break;
                };
                tokens.next();
                path.push(member);
            }
            self.names.extend(path.iter().copied());
            // Two indices can use the same parameter or call the same
            // function without reading any common storage.
            if path.len() == 1
                && (self.dimensions.const_env.contains_key(name)
                    || tokens.peek().is_some_and(|token| token.text == "("))
            {
                continue;
            }
            let (signal, portion) = self.resolve(&path);
            self.paths.entry(signal).or_default().insert(portion);
        }
    }

    /// Use the expression binder's view of hierarchical names, interface
    /// members and packed fields. Two spellings can name the same object,
    /// and the same simple name can denote different instances.
    fn resolve<'n>(&self, path: &[&'n str]) -> (String, Portion<'n>) {
        if path.len() > 1 {
            let mut parts: Vec<_> = path.iter().map(|s| s.to_string()).collect();
            if let Some(prefix) = self.dimensions.generate_blocks.get(path[0])
                && self.dimensions.get(path[0]).is_none()
            {
                parts.splice(..0, prefix.iter().cloned());
            }
            if let Ok(target) =
                packed_structs::whole_member(self.tree, parts, None, self.dimensions)
            {
                let name = self.item.name(target.name());
                if let LValue::Select { msb, lsb, .. } = target {
                    let value = |bound| {
                        eval_ast_const_expr(&self.tree.functions, bound, &self.dimensions.const_env)
                    };
                    if let (Some(a), Some(b)) = (value(&msb), value(&lsb)) {
                        return (name, Portion::Bits(a.min(b), a.max(b)));
                    }
                }
                return (name, Portion::Members(Vec::new()));
            }
        }
        // Not every dotted spelling in the tokens is a variable path.
        (
            self.item.name(path[0]),
            Portion::Members(path[1..].to_vec()),
        )
    }

    fn mentions(&self, path: &[&str]) -> bool {
        let (name, portion) = self.resolve(path);
        self.uses(&name, portion)
    }

    fn uses(&self, name: &str, portion: Portion<'_>) -> bool {
        self.tree.imported.instance_aliases.any(name, |term| {
            self.paths
                .get(term)
                .is_some_and(|uses| uses.iter().any(|other| portion.overlaps(other)))
        })
    }
}

/// Collect the identifiers outside the assertions and, if present,
/// the clocking event. Scan the body just once for all events. Nested
/// assertions can overlap.
fn outside_terms<'a>(
    tree: &'a AnalysisContext<'a>,
    item: &'a generate::Item,
    dimensions: &'a PackedDimensions,
    selections: &'a Selections,
    range: celox_sv_syntax::TokenRange,
    mut spans: Vec<celox_sv_syntax::TokenRange>,
) -> Option<Terms<'a>> {
    let native = tree.declarations();
    let tokens = native.token_slice();
    let mut names = Terms {
        tree,
        item,
        dimensions,
        paths: HashMap::default(),
        names: HashSet::default(),
    };
    let mut pending = Vec::new();
    spans.sort_unstable_by_key(|span| span.start);
    let mut start = range.start;
    for span in spans {
        if start < span.start {
            pending.push(start..span.start);
        }
        start = start.max(span.end);
    }
    if start < range.end {
        pending.push(start..range.end);
    }
    while let Some(span) = pending.pop() {
        let mut start = span.start;
        for (&at, reference) in selections.range(span.clone()) {
            let end = native.expression(reference.syntax).tokens.end;
            if at < start || end > span.end {
                continue;
            }
            names.collect(tokens.get_range(start..at)?);
            names
                .names
                .extend(tokens.get_range(at..end)?.filter_map(identifier));
            names
                .paths
                .entry(item.name(&reference.signal))
                .or_default()
                .insert(reference.portion());
            // Binding v[pick(clk)] can yield v[0] even though the
            // argument reads clk. Scan the indices separately, using
            // the same selection map for nested paths like p[0].clk.
            let mut id = reference.syntax;
            loop {
                match &native.expression(id).kind {
                    ExprKind::Select {
                        expression,
                        dimension,
                    } => {
                        pending.push(dimension.tokens.range());
                        id = *expression;
                    }
                    ExprKind::Member { expression, .. } => id = *expression,
                    _ => break,
                }
            }
            start = end;
        }
        names.collect(tokens.get_range(start..span.end)?);
    }
    Some(names)
}

impl EmbeddedAssertions {
    /// Only accept a single leading edge that also clocks every assertion.
    /// A different clock needs a queue that can outlive the current tick.
    pub fn of(
        procedure: &Procedure,
        tree: &AnalysisContext<'_>,
        item: &generate::Item,
        dimensions: &PackedDimensions,
        selections: &Selections,
    ) -> Option<Self> {
        let native = tree.declarations();
        if procedure.kind != ProcedureKind::Always {
            return None;
        }
        let StatementKind::Timing { control, body } = native.statement(procedure.body).kind else {
            return None;
        };
        let event = edge(native, control)?;
        let mut infer = false;
        let mut assertions = Vec::new();
        let mut work = vec![(body, false)];
        while let Some((id, action)) = work.pop() {
            let statement = native.statement(id);
            let child_action = match &statement.kind {
                StatementKind::Empty
                | StatementKind::Block { .. }
                | StatementKind::Conditional { .. }
                | StatementKind::Case { .. }
                | StatementKind::Assignment { timing: None, .. } => action,
                // Existing concurrent-action validation checks the callees.
                StatementKind::Expression(_) if action => true,
                StatementKind::Assertion {
                    keyword,
                    header:
                        AssertionHeader::Concurrent {
                            property,
                            module_item: false,
                            ..
                        },
                    ..
                } if !action && keyword != "expect" => {
                    if property.sequence.is_some() || property.until.is_some() {
                        return None;
                    }
                    if let Some(clock) = property.clock {
                        if edge(native, clock)? != event {
                            return None;
                        }
                    } else {
                        infer = true;
                    }
                    assertions.push(statement.tokens);
                    true
                }
                // In particular, no local declarations (automatic values
                // require capture), waits, calls of tasks, loops or forks.
                _ => return None,
            };
            work.extend(statement.kind.children().map(|id| (id, child_action)));
        }
        if assertions.is_empty() {
            return None;
        }
        let tokens = native.token_slice();
        let range = native.statement(body).tokens;
        // Pattern variables and const casts also need capture at the point
        // of queuing (16.14.6.1).
        if tokens
            .get_range(range.range())?
            .any(|t| matches!(t.text, "const" | "matches"))
        {
            return None;
        }
        if infer
            && outside_terms(tree, item, dimensions, selections, range, assertions)?
                .mentions(&[event.1])
        {
            return None;
        }
        Some(Self {
            clock: control,
            pending: Vec::new(),
        })
    }

    /// Reaching the statement queues it in the Active region. The
    /// procedure continues immediately, including subsequent NBA writes.
    pub fn enqueue(&mut self, pending: String, decision: Vec<Stmt>) -> Stmt {
        let enqueue = mark(&pending, true);
        self.pending.push((pending, decision));
        enqueue
    }

    /// Clear the queue when the procedure resumes (16.14.6.2). Independent
    /// monitors sample at every edge, including ticks at which the procedure
    /// skips the statement, so histories such as $fell continue to advance.
    /// Only pending instances mature in Observed and run actions in Reactive.
    pub fn monitors(self, body: &mut Vec<Stmt>) -> Converted<Vec<Vec<Stmt>>> {
        let Some(wait @ Stmt::WaitEvent(_)) = body.first().cloned() else {
            return Err(unsupported("procedural concurrent assertion clock"));
        };
        body.splice(1..1, self.pending.iter().map(|(name, _)| mark(name, false)));
        Ok(self
            .pending
            .into_iter()
            .map(|(name, action)| {
                vec![Stmt::Loop {
                    kind: LoopKind::Forever,
                    init: Vec::new(),
                    condition: None,
                    step: Vec::new(),
                    body: vec![
                        wait.clone(),
                        Stmt::AssertionRegion { reactive: false },
                        Stmt::If {
                            condition: Expr::Ident(name),
                            then_body: action,
                            else_body: Vec::new(),
                        },
                    ],
                }]
            })
            .collect())
    }
}

fn mark(name: &str, value: bool) -> Stmt {
    Stmt::Assign {
        lhs: LValue::Ident(name.to_owned()),
        rhs: Expr::Literal(if value { "1'b1" } else { "1'b0" }.into()),
        nonblocking: false,
    }
}
