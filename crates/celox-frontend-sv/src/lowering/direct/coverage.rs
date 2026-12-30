//! Bind covergroup operations to the same descriptors used by the heap.
//! A wide coverpoint is one evaluated operand, regardless of its word count.
use super::*;
use celox_frontend_core::direct::{Coverage, ObjectMethod};
use celox_heap::coverage::{OptionKind, code, op};
use sv::ir::{CoverageOp, CoverageQuery};

/// A procedure can construct a new instance on the sampling edge.
/// Run the sampler with the ordered event controls when they write its
/// inputs. The sampler then sees only instances registered at that edge.
/// Keep independent sampling in the clock domain, before NBA publication.
pub(super) fn ordered_samplers(
    module: &sv::ir::Module,
    id: impl Fn(&str) -> Option<SourceVarId>,
    waits: impl Fn(&sv::ir::FfProcess) -> bool,
) -> HashSet<sv::ir::ProcessId> {
    let key =
        |event: &sv::ir::FfEvent| Some((id(event.signal())?, event.edge() == sv::ir::FfEdge::Pos));
    let mut samplers = HashMap::default();
    for sampler in module.ff_processes().iter().filter(|p| p.is_synthetic()) {
        let [event] = sampler.events() else { continue };
        let Some(edge) = key(event) else { continue };
        let mut reads = HashSet::default();
        for stmt in sampler.body() {
            stmt.visit(
                &mut |expr| procedural::expr_idents(expr, &mut reads),
                &mut |_| {},
                &mut |_| {},
            );
        }
        let inputs: HashSet<_> = reads.iter().filter_map(|name| id(name)).collect();
        samplers
            .entry(edge)
            .or_insert_with(Vec::new)
            .push((sampler.process_id(), inputs));
    }
    let mut ordered = HashSet::default();
    if samplers.is_empty() {
        return ordered;
    }
    for process in module.ff_processes().iter().filter(|p| !p.is_synthetic()) {
        let mut writes = None;
        for event in process.events() {
            let Some(observers) = key(event).and_then(|edge| samplers.get(&edge)) else {
                continue;
            };
            if !waits(process) {
                break;
            }
            let outputs = writes.get_or_insert_with(|| {
                let mut names = HashSet::default();
                procedural::written_names_with_calls(module, process.body(), &mut names);
                names
                    .iter()
                    .filter_map(|name| id(name))
                    .collect::<HashSet<_>>()
            });
            for (process_id, inputs) in observers {
                if !inputs.is_disjoint(outputs) {
                    ordered.insert(*process_id);
                }
            }
        }
    }
    ordered
}

impl Context<'_> {
    pub(super) fn coverage(
        &mut self,
        operation: &CoverageOp,
        args: &[Option<SourceExpr>],
    ) -> Option<Expr> {
        use CoverageOp::*;
        let mut operands = Vec::new();
        let arg = |i: usize| args.get(i)?.as_ref();
        if !matches!(operation, Overall) {
            let key = matches!(
                operation,
                Registered
                    | Register(_)
                    | New { .. }
                    | TypeCoverage { .. }
                    | GetTypeOption { .. }
                    | SetTypeOption { .. }
            );
            operands.push(self.expr(arg(0)?, Some(if key { 64 } else { 32 }))?);
        }
        let call = |sub, x: u32, y: u32| Coverage::Call(code(sub, x.into(), y.into()));
        let method = match operation {
            Registered => call(op::REGISTERED, 0, 0),
            Register(descriptor) => Coverage::Register(descriptor.clone()),
            New {
                class,
                size,
                handles,
            } => Coverage::New {
                class: *class,
                size: *size as usize,
                handles: handles
                    .iter()
                    .map(|&(offset, h)| (offset, objects::handle(h)))
                    .collect(),
            },
            Sampling => call(op::SAMPLING, 0, 0),
            Build => call(op::BUILD, 0, 0),
            SampleEnd => call(op::SAMPLE_END, 0, 0),
            Overall => call(op::OVERALL, 0, 0),
            Message => call(op::MESSAGE, 0, 0),
            InstCoverage { what } | TypeCoverage { what } => {
                if let Some(item) = arg(1) {
                    operands.push(self.expr(item, Some(32))?);
                }
                let sub = if matches!(operation, InstCoverage { .. }) {
                    op::INST_COVERAGE
                } else {
                    op::TYPE_COVERAGE
                };
                let result = match what {
                    CoverageQuery::Real => 0,
                    CoverageQuery::Covered => 1,
                    CoverageQuery::Total => 2,
                };
                call(sub, result, 0)
            }
            InputString { index } => {
                operands.push(self.string_value(arg(1)?)?);
                call(op::INPUT_STRING, *index, 0)
            }
            Input {
                index: slot, width, ..
            }
            | FormalSet { slot, width, .. }
            | Point {
                item: slot, width, ..
            }
            | SetPush {
                set: slot, width, ..
            }
            | Predicates {
                item: slot,
                count: width,
            } => {
                let sub = match operation {
                    Input { .. } => op::INPUT,
                    FormalSet { .. } => op::FORMAL_SET,
                    SetPush { .. } => op::SET_PUSH,
                    Predicates { .. } => op::PREDICATES,
                    _ => op::POINT,
                };
                let float = match operation {
                    Input { float, .. } | Point { float, .. } | SetPush { float, .. } => *float,
                    _ => None,
                };
                operands.push(match float {
                    Some(celox_heap::coverage::RealKind::Real) => {
                        self.real_operand(arg(1)?, celox_design::FloatPrecision::F64)?
                    }
                    Some(celox_heap::coverage::RealKind::Shortreal) => {
                        self.real_operand(arg(1)?, celox_design::FloatPrecision::F32)?
                    }
                    None => self.expr(arg(1)?, Some(*width as usize))?,
                });
                Coverage::Write {
                    operation: sub,
                    slot: *slot,
                    width: *width as usize,
                }
            }
            Formal {
                slot,
                width,
                four_state,
                ..
            }
            | FilterItem {
                filter: slot,
                width,
                four_state,
                ..
            } => Coverage::Read {
                filter: matches!(operation, FilterItem { .. }),
                slot: *slot,
                component: match operation {
                    FilterItem { component, .. } => *component,
                    _ => 0,
                },
                width: *width as usize,
                four_state: *four_state && self.four_state,
            },
            Points {
                first,
                count,
                width,
            } => {
                if *width > 64 || *count > 64 {
                    return None;
                }
                operands.push(self.expr(arg(1)?, Some(*width as usize))?);
                if let Some(present) = arg(2) {
                    operands.push(self.expr(present, Some(*count as usize))?);
                }
                Coverage::Points {
                    first: *first,
                    count: *count,
                }
            }
            FilterNext { filter } => {
                if let Some(keep) = arg(1) {
                    operands.push(self.expr(keep, Some(1))?);
                }
                call(op::FILTER_NEXT, *filter, 0)
            }
            Collect { item, start } => call(op::COLLECT, *item, u32::from(*start)),
            GetOption { item, option } => call(op::GET_OPTION, *item, option.code()),
            GetTypeOption { item, option } => call(op::GET_TYPE_OPTION, *item, option.code()),
            SetOption { .. } | SetTypeOption { .. } => {
                let (method, kind) = match operation {
                    SetOption { item, option } => {
                        (call(op::SET_OPTION, *item, option.code()), option.kind())
                    }
                    SetTypeOption { item, option } => (
                        call(op::SET_TYPE_OPTION, *item, option.code()),
                        option.kind(),
                    ),
                    _ => unreachable!(),
                };
                operands.push(match kind {
                    OptionKind::Text => self.string_value(arg(1)?)?,
                    OptionKind::Int => self.expr(arg(1)?, Some(32))?,
                    OptionKind::Bit => self.expr(arg(1)?, Some(1))?,
                    OptionKind::Real => {
                        self.real_operand(arg(1)?, celox_design::FloatPrecision::F64)?
                    }
                });
                method
            }
        };
        let (width, signed) = operation.result_type();
        Some(Expr {
            width,
            signed,
            op: Op::Object(Box::new(ObjectMethod::Coverage(method)), operands),
        })
    }
}
