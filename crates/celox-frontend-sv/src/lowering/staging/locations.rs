//! Assign logical locations before emitting any actions or kernel blocks.
//! A lexical delay and an event control each have an ordinal in the
//! procedure. Their operands and the order of code generation play no
//! part in those identities. Synthetic yields have no source location.
use super::procedural::SubroutineId;
use super::*;
use celox_design::ProcessOp;
use celox_frontend_core::direct::{Action, Process, SuspensionKind};
use sv::ir::{LoopKind, Stmt};

/// A lexical statement within a procedure or one inline expansion.
/// Number each statement kind separately so the synthetic loops and
/// assignments around a monitor cannot shift calls and object requests.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::lowering) struct Statement {
    kind: std::mem::Discriminant<Stmt>,
    index: usize,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Location {
    Counter(usize),
    DisableEpoch(u64),
    DisableSnapshot(u64),
    Reference(Option<Statement>, SourceVarId, usize),
    Request(Option<Statement>, ProcessOp, usize),
    Monitor(Option<Statement>),
    Join(usize),
    Timer(usize),
    Event(usize),
    // Each expansion of a declaration has its own set of continuations.
    Call {
        statement: Option<Statement>,
        declaration: SubroutineId,
        invocation: usize,
        nested: Box<Location>,
    },
}

/// A compiled continuation indexed by its direct program counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resume {
    pub pc: u16,
    pub source: SuspensionKind,
    pub target: SuspensionKind,
    /// The destination observes process status or named-event triggers.
    pub level: bool,
    /// Entry that initializes the destination's expression samples without
    /// running the waiting process or consuming an occurrence.
    pub sample: Option<u16>,
}

#[derive(Clone, Debug)]
pub(in crate::lowering) struct Point {
    location: Location,
    binding: Binding,
}

#[derive(Clone, Copy, Debug)]
enum Binding {
    Monitor(u32),
    State(SourceVarId),
    Stop {
        pc: usize,
        kind: SuspensionKind,
        level: bool,
        sample: Option<u16>,
    },
}

/// A scope indexes one live body, after its local rewrites. Statement
/// addresses are transient keys in this index only. The two compilers
/// exchange lexical ordinals, never references to each other's trees.
#[derive(Default)]
struct Scope {
    ordinals: HashMap<usize, usize>,
}

impl Scope {
    fn new(body: &[Stmt]) -> Self {
        let mut scope = Self::default();
        let mut statements = HashMap::default();
        let (mut timers, mut counters, mut joins, mut events) = (0, 0, 0, 0);
        for stmt in body {
            stmt.walk(&mut |current| {
                let count = match current {
                    Stmt::Loop {
                        kind: kind @ LoopKind::Repeat(_),
                        ..
                    } => {
                        scope
                            .ordinals
                            .insert(std::ptr::from_ref(kind).addr(), counters);
                        counters += 1;
                        return;
                    }
                    Stmt::Fork { .. } | Stmt::WaitFork => &mut joins,
                    Stmt::Delay { .. } => &mut timers,
                    Stmt::WaitEvent(_) | Stmt::WaitImplicit { .. } | Stmt::Wait(_) => &mut events,
                    _ => statements
                        .entry(std::mem::discriminant(current))
                        .or_default(),
                };
                scope
                    .ordinals
                    .insert(std::ptr::from_ref(current).addr(), *count);
                *count += 1;
            });
        }
        scope
    }

    fn ordinal(&self, stmt: &Stmt) -> Option<usize> {
        self.ordinals.get(&std::ptr::from_ref(stmt).addr()).copied()
    }
}

#[derive(Default)]
pub(in crate::lowering) struct Locations {
    enabled: bool,
    scope: Scope,
    // An inlined task has its own body and its own lexical numbering.
    statement: Option<Statement>,
    invocations: HashMap<(Option<Statement>, SubroutineId), usize>,
    requests: HashMap<(Option<Statement>, ProcessOp), usize>,
    references: HashMap<(Option<Statement>, SourceVarId), usize>,
    samples: HashMap<usize, u16>,
    points: Vec<Point>,
}

impl Locations {
    pub fn of(body: &[Stmt]) -> Self {
        Self {
            enabled: true,
            scope: Scope::new(body),
            ..Default::default()
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn statement(&self) -> Option<Statement> {
        self.statement
    }

    pub fn select(&mut self, stmt: &Stmt) {
        if self.enabled
            && let Some(index) = self.scope.ordinal(stmt)
        {
            self.statement = Some(Statement {
                kind: std::mem::discriminant(stmt),
                index,
            });
        }
    }

    pub fn restore(&mut self, parent: Option<Statement>) {
        self.statement = parent;
    }

    /// Enter at the expansion of the resolved body. This includes
    /// functions in expressions and in default arguments, which have no
    /// call statement. A nested call never borrows its caller's index.
    pub fn enter(&mut self, body: &[Stmt]) -> Option<Self> {
        self.enabled
            .then(|| std::mem::replace(self, Self::of(body)))
    }

    pub fn leave(&mut self, parent: Option<Self>, declaration: SubroutineId) {
        let Some(parent) = parent else { return };
        let child = std::mem::replace(self, parent);
        if child.points.is_empty() {
            return;
        }
        let count = self
            .invocations
            .entry((self.statement, declaration))
            .or_default();
        let invocation = *count;
        *count += 1;
        self.points.extend(child.points.into_iter().map(|p| Point {
            location: Location::Call {
                statement: self.statement,
                declaration,
                invocation,
                nested: Box::new(p.location),
            },
            ..p
        }));
    }

    pub fn reference(&mut self, formal: SourceVarId, slot: SourceVarId) {
        if self.enabled {
            let next = self.references.entry((self.statement, formal)).or_default();
            self.points.push(Point {
                location: Location::Reference(self.statement, formal, *next),
                binding: Binding::State(slot),
            });
            *next += 1;
        }
    }

    /// One shared generation per named block and a private snapshot for
    /// each call still executing inside it.
    pub fn disable(&mut self, block: u64, epoch: SourceVarId, snapshot: SourceVarId) {
        if self.enabled {
            self.points.extend([
                Point {
                    location: Location::DisableEpoch(block),
                    binding: Binding::State(epoch),
                },
                Point {
                    location: Location::DisableSnapshot(block),
                    binding: Binding::State(snapshot),
                },
            ]);
        }
    }

    pub fn counter(&mut self, kind: &LoopKind<sv::ir::Expr>, id: SourceVarId) {
        if let Some(&index) = self.scope.ordinals.get(&std::ptr::from_ref(kind).addr()) {
            self.points.push(Point {
                location: Location::Counter(index),
                binding: Binding::State(id),
            });
        }
    }

    pub fn sample(&mut self, site: u32, entry: u16) {
        self.samples.insert(site as usize, entry);
    }

    fn stop(&mut self, location: Location, pc: usize, kind: SuspensionKind, level: bool) {
        let sample = match kind {
            SuspensionKind::Event(site) => self.samples.get(&site).copied(),
            _ => None,
        };
        self.points.push(Point {
            location,
            binding: Binding::Stop {
                pc,
                kind,
                level,
                sample,
            },
        });
    }
    pub fn join(&mut self, stmt: &Stmt, pc: usize) {
        if let Some(id) = self.scope.ordinal(stmt) {
            self.stop(Location::Join(id), pc, SuspensionKind::Join, false);
        }
    }
    pub fn timer(&mut self, stmt: &Stmt, pc: usize) {
        if let Some(id) = self.scope.ordinal(stmt) {
            self.stop(Location::Timer(id), pc, SuspensionKind::Timer, false);
        }
    }

    pub fn request(&mut self, op: ProcessOp, pc: usize, site: u32) {
        if self.enabled && SuspensionKind::blocking(op) {
            let count = self.requests.entry((self.statement, op)).or_default();
            let id = *count;
            *count += 1;
            self.stop(
                Location::Request(self.statement, op, id),
                pc,
                SuspensionKind::Request(op, site),
                false,
            );
        }
    }

    pub fn monitor(&mut self, site: u32) {
        if self.enabled {
            self.points.push(Point {
                location: Location::Monitor(self.statement),
                binding: Binding::Monitor(site),
            });
        }
    }

    pub fn direct_request(&mut self, process: &Process) {
        if self.enabled
            && let Some(Action::Host(word)) = process.actions.last()
            && let Some((op, site)) = process.blocking_request(*word)
        {
            self.request(op, process.actions.len(), site);
        }
    }
    fn wait(&mut self, id: usize, pc: usize, site: usize, level: bool) {
        self.stop(Location::Event(id), pc, SuspensionKind::Event(site), level);
    }

    pub fn event(&mut self, stmt: &Stmt, pc: usize, site: usize, level: bool) {
        if let Some(id) = self.scope.ordinal(stmt) {
            self.wait(id, pc, site, level);
        }
    }

    pub fn direct(mut self, process: &Process) -> Vec<Point> {
        if self.points.is_empty() {
            return self.points;
        }
        let entries: Vec<_> = process.continuations().collect();
        let mut waits = vec![None; process.waits.len()];
        let mut retries = Vec::new();
        for (pc, action) in process.actions.iter().enumerate() {
            if let Action::Wait(site) | Action::LevelWait(site) = action {
                waits[*site] = Some(pc + 1);
            } else if let Action::Pending(site) = action {
                retries.push((*site, pc + 1));
            }
        }
        self.points.retain_mut(|point| {
            let Binding::Stop { pc, kind, .. } = &mut point.binding else {
                return true;
            };
            if let SuspensionKind::Event(site) = *kind {
                let Some(&Some(action)) = waits.get(site) else {
                    return false;
                };
                *pc = action;
            }
            let entry = entries.partition_point(|e| e < pc);
            if entries.get(entry) != Some(pc) {
                return false;
            }
            *pc = entry;
            true
        });
        // The direct program can park either at the initial test or
        // after a failed reevaluation. Both continue at the same test
        // of this site. The scheduled kernel already shares that PC.
        for (site, action) in retries {
            let event = SuspensionKind::Event(site);
            let pending = self
                .points
                .iter()
                .find(|point| matches!(point.binding, Binding::Stop { kind, .. } if kind == event));
            if let Some(point) = pending
                && let Ok(pc) = entries.binary_search(&action)
            {
                self.stop(point.location.clone(), pc, event, true);
            }
        }
        self.points
    }

    pub fn compiled(self) -> Vec<Point> {
        self.points
    }
}

/// Only the sensitivity control belongs to the driver. The initial
/// activation can have a separate zero-time yield, which cannot be a
/// driver entry. Its presence does not change the event identity.
pub(super) fn driver(points: &[Point]) -> Option<(u16, usize)> {
    let mut waits = points.iter().filter_map(|point| match point.binding {
        Binding::Stop {
            pc,
            kind: SuspensionKind::Event(site),
            ..
        } => Some((pc, site)),
        _ => None,
    });
    let (pc, site) = waits.next()?;
    if waits.next().is_some() {
        return None;
    }
    Some((pc.try_into().ok()?, site))
}

pub(super) fn link(
    source: &[Point],
    compiled: &[Point],
    mut state: impl FnMut(SourceVarId, SourceVarId),
    monitors: &mut Vec<(u32, u32)>,
) -> Vec<Option<Resume>> {
    let mut targets = HashMap::default();
    for point in compiled {
        targets
            .entry(&point.location)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(point.binding));
    }
    let mut table = Vec::new();
    for point in source {
        let Some(Some(next)) = targets.get(&point.location).copied() else {
            continue;
        };
        match (point.binding, next) {
            (Binding::State(src), Binding::State(dst)) => state(src, dst),
            (Binding::Monitor(src), Binding::Monitor(dst)) => monitors.push((src, dst)),
            (
                Binding::Stop {
                    pc: entry,
                    kind: source,
                    ..
                },
                Binding::Stop {
                    pc,
                    kind: target,
                    level,
                    sample,
                },
            ) => {
                let Ok(pc) = u16::try_from(pc) else { continue };
                if table.len() <= entry {
                    table.resize(entry + 1, None);
                }
                table[entry] = Some(Resume {
                    pc,
                    source,
                    target,
                    level,
                    sample,
                });
            }
            _ => unreachable!("a lexical location determines its binding kind"),
        }
    }
    table
}
