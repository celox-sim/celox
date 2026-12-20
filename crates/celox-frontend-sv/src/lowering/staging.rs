//! Numeric identities shared by a direct execution plan and the kernels
//! built from the same specialized modules. Nothing here enters a saved
//! design or changes the address space of an existing runtime.
use super::*;
use celox_design::{InstanceId, StateAddr};
use celox_frontend_core::direct::Plan;
use sv::ir::ProcessId;
mod locations;
pub use locations::Resume;
pub(super) use locations::{Locations, Point};

/// A procedure has a fixed position in its source instance even when an
/// edge process is lowered as a wait loop, folded, or moved into a clock.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ProcedureId {
    pub instance: InstanceId,
    pub process: ProcessId,
}

/// The two independent random sequences owned by a SystemVerilog process.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StreamKind {
    /// The 32-bit seed of `$random` without an argument.
    Signed,
    /// The 32-bit generator state and its initialized bit.
    Unsigned,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Streams {
    pub signed: Option<SourceVarId>,
    pub unsigned: Option<SourceVarId>,
}

/// The point at which a running direct procedure can enter a compiled kernel.
#[derive(Clone, Debug)]
pub struct Continuation {
    pub procedure: ProcedureId,
    pub entries: Vec<Option<Resume>>,
    /// File I/O site numbers of the same source monitor registration.
    pub monitors: Vec<(u32, u32)>,
    /// Storage for an automatic variable or a sampled operand that
    /// belongs to a single, statically allocated activation.
    pub captures: Vec<(celox_frontend_core::SourceAddr, StateAddr)>,
}

/// Layout-independent information for the owner of both executions.
#[derive(Debug)]
pub struct TierBindings {
    /// First private variable in each instance. The declaration prefix
    /// is identical. Neither backend's scratch slots are source variables.
    pub declarations: Vec<SourceVarId>,
    /// Procedure state which is live across a timing control, such as
    /// the remaining count of a repeat loop.
    pub locals: Vec<(celox_frontend_core::SourceAddr, StateAddr)>,
    /// Sampled registers must retain their clock history, including when
    /// their declaration is also an input of a synthetic event copy.
    pub histories: Vec<(celox_frontend_core::SourceAddr, StateAddr)>,
    /// Streams held by a direct activation, including those whose entire
    /// wait loop becomes a clocked or combinational driver.
    pub frame_streams: Vec<(ProcedureId, StreamKind, StateAddr)>,
    /// Guards for procedures already past their time-zero evaluation.
    pub comb_initialized: Vec<StateAddr>,
    /// The precise input ranges compared by these guards on the next activation.
    pub comb_inputs: Vec<(VarAtomBase<StateAddr>, StateAddr)>,
    /// Compiled continuations indexed by the address of the resume slot.
    pub continuations: HashMap<StateAddr, Continuation>,
    /// Direct (PC, wait site) replaced by an actual clocked or combinational
    /// driver in the scheduled module, indexed by the source procedure.
    pub drivers: HashMap<ProcedureId, (u16, usize)>,
    /// Kernels that hold NBA sites and do not run as processes.
    pub publications: HashSet<StateAddr>,
}

/// Publish the direct plan once, before scheduling. Continue compiling
/// while its owner runs it. The owner may decline further compilation
/// (for example, if the run has already finished).
pub trait TieredCompilation {
    fn start(
        &mut self,
        plan: Box<Plan>,
        procedures: Vec<Option<ProcedureId>>,
        warnings: Vec<crate::FrontendWarning>,
    ) -> bool;
    fn bind(&mut self, bindings: TierBindings);
}

#[derive(Clone)]
pub(super) struct KernelOrigin {
    pub resume: SourceVarId,
    pub streams: Streams,
    pub process: Option<ProcessId>,
    pub captures: Vec<(SourceVarId, SourceVarId)>,
    pub suspensions: Vec<Point>,
}

/// A history is initialized from its source at startup. Each sampler
/// retains its own value when the native image takes over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct HistoryId {
    pub variable: SourceVarId,
    pub site: HistorySite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum HistorySite {
    /// Explicitly clocked expressions declare a register for each edge.
    Declaration(SourceVarId),
    /// Each process numbers its gated chains in lexical order.
    Procedure {
        process: ProcessId,
        chain: usize,
        depth: usize,
    },
}

fn histories(variables: &HashMap<SourceVarId, SvVariable>) -> HashMap<HistoryId, SourceVarId> {
    variables
        .iter()
        .filter_map(|(&id, v)| Some((**v.history_of.as_ref()?, id)))
        .collect()
}

/// One record per lowered procedure, independent of its output paths and
/// of whether it also has time-zero initialization or write exclusions.
pub(crate) struct CombGuard {
    pub process: ProcessId,
    pub streams: Streams,
    pub initialized: SourceVarId,
    pub inputs: Vec<(VarAtomBase<SourceVarId>, SourceVarId)>,
}

pub(super) struct ScheduledModule {
    guards: Vec<CombGuard>,
    edge_streams: Vec<(ProcessId, Streams)>,
    histories: HashMap<HistoryId, SourceVarId>,
    kernels: Vec<KernelOrigin>,
    drivers: HashSet<ProcessId>,
}

impl ScheduledModule {
    pub fn take(module: &mut LoweredSvModule, guards: Vec<CombGuard>) -> Self {
        let drivers = module
            .source
            .comb_processes()
            .iter()
            .map(|p| p.process_id())
            .chain(module.source.ff_processes().iter().map(|p| p.process_id()))
            .collect();
        Self {
            guards,
            histories: histories(&module.variables),
            edge_streams: std::mem::take(&mut module.edge_streams),
            kernels: std::mem::take(&mut module.kernels),
            drivers,
        }
    }
}

struct ModuleLayout {
    streams: HashMap<(ProcessId, StreamKind), SourceVarId>,
    histories: HashMap<HistoryId, SourceVarId>,
    end: SourceVarId,
    processes: Vec<Option<ProcessId>>,
    points: HashMap<ProcessId, Vec<Point>>,
}

#[derive(Default)]
pub(super) struct Identities {
    instances: Vec<(InstanceId, ModuleId)>,
    pub packages: Vec<(ModuleId, InstanceId)>,
    modules: HashMap<ModuleId, ModuleLayout>,
    sources: HashMap<ModuleId, Declarations>,
    pub procedures: Vec<Option<ProcedureId>>,
}

/// A resolved interconnect can give one module body several sets of
/// port types. They share declaration IDs, but each has its own kernels.
pub(super) struct Recording<'a> {
    identities: &'a mut Identities,
    body: ModuleId,
    module: ModuleId,
    package: bool,
}

impl<'a> Recording<'a> {
    pub fn declare(
        &mut self,
        create: impl FnOnce() -> Option<Declarations>,
    ) -> Option<Declarations> {
        use std::collections::hash_map::Entry;
        let source = match self.identities.sources.entry(self.body) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(create()?),
        };
        Some(source.clone())
    }

    pub fn finish(self, context: &mut direct::Context<'_>, plan: &Plan) -> &'a mut Identities {
        let end = self.identities.sources[&self.body].next_id;
        let instance = self.identities.record(self.module, end, context, plan);
        if self.package {
            self.identities.packages.push((self.module, instance));
        }
        self.identities
    }
}

impl Identities {
    pub fn recording(&mut self, body: ModuleId, module: ModuleId) -> Recording<'_> {
        Recording {
            identities: self,
            body,
            module,
            package: false,
        }
    }

    pub fn package(&mut self, module: ModuleId) -> Recording<'_> {
        Recording {
            package: true,
            ..self.recording(module, module)
        }
    }

    fn record(
        &mut self,
        id: ModuleId,
        end: SourceVarId,
        context: &mut direct::Context<'_>,
        plan: &Plan,
    ) -> InstanceId {
        let module = context.module;
        let mut points = std::mem::take(&mut context.points);
        self.modules.entry(id).or_insert_with(|| {
            let processes = plan
                .processes
                .iter()
                .map(|p| {
                    p.sv_index
                        .map(|i| module.initial_processes()[i].process_id())
                })
                .collect();
            let points = points
                .drain()
                .map(|(index, entries)| (module.initial_processes()[index].process_id(), entries))
                .collect();
            ModuleLayout {
                streams: std::mem::take(&mut context.streams),
                histories: histories(context.variables),
                end,
                processes,
                points,
            }
        });
        self.instance(id)
    }

    pub fn hierarchy(
        &self,
        plan: &Plan,
    ) -> Result<celox_frontend_core::symbolic::assembly::BoundHierarchy, sv::AnalyzerError> {
        celox_frontend_core::symbolic::assembly::BoundHierarchy::from_plan(
            plan,
            &self.instances,
            &self.packages,
        )
        .ok_or_else(|| sv::AnalyzerError::Unsupported("inconsistent direct instance table".into()))
    }

    pub fn declarations(&self, body: ModuleId) -> Result<&Declarations, sv::AnalyzerError> {
        self.sources.get(&body).ok_or_else(|| {
            sv::AnalyzerError::Unsupported(format!("missing source declarations for {body:?}"))
        })
    }

    pub fn instance(&mut self, id: ModuleId) -> InstanceId {
        let instance = InstanceId(self.instances.len());
        self.instances.push((instance, id));
        self.procedures.extend(
            self.modules[&id]
                .processes
                .iter()
                .map(|id| id.map(|process| ProcedureId { instance, process })),
        );
        instance
    }

    pub fn bind(
        &self,
        modules: &HashMap<ModuleId, ScheduledModule>,
        output: &ScheduledRtlOutput,
    ) -> Result<TierBindings, sv::AnalyzerError> {
        let lookup = &output.scheduled.frontend_lookup;
        if self.instances.len() != lookup.instance_module.len() {
            return Err(sv::AnalyzerError::Unsupported(format!(
                "different number of specialized instances: {} vs {}",
                self.instances.len(),
                lookup.instance_module.len()
            )));
        }
        let mut comb_initialized = Vec::new();
        let mut comb_inputs = Vec::new();
        let mut histories = Vec::new();
        let mut frame_streams = Vec::new();
        let mut locals = Vec::new();
        let mut declarations = Vec::with_capacity(self.instances.len());
        let mut continuations = HashMap::default();
        let mut drivers = HashMap::default();
        let mut publications = HashSet::default();
        for &(instance, id) in &self.instances {
            let scheduled = modules.get(&id).ok_or_else(|| {
                sv::AnalyzerError::Unsupported(format!("missing scheduled module {id:?}"))
            })?;
            let direct = &self.modules[&id];
            if lookup.instance_module.get(&instance) != Some(&id) {
                return Err(sv::AnalyzerError::Unsupported(format!(
                    "different modules at {instance:?}: {id:?} vs {:?}",
                    lookup.instance_module.get(&instance)
                )));
            }
            declarations.push(direct.end);
            let address = |var_id| celox_frontend_core::SourceAddr {
                instance_id: instance,
                var_id,
            };
            // Lowering can replace a direct waiter with a driver. Bind the
            // stream by its original process in either representation.
            let streams = scheduled
                .edge_streams
                .iter()
                .copied()
                .chain(scheduled.guards.iter().map(|g| (g.process, g.streams)))
                .chain(
                    scheduled
                        .kernels
                        .iter()
                        .filter_map(|k| Some((k.process?, k.streams))),
                );
            for (process, slots) in streams {
                for (kind, slot) in [
                    (StreamKind::Signed, slots.signed),
                    (StreamKind::Unsigned, slots.unsigned),
                ] {
                    let Some(target) = slot.and_then(|id| lookup.state_address(&address(id)))
                    else {
                        continue;
                    };
                    if let Some(&from) = direct.streams.get(&(process, kind)) {
                        locals.push((address(from), target));
                    } else {
                        frame_streams.push((ProcedureId { instance, process }, kind, target));
                    }
                }
            }
            for guard in &scheduled.guards {
                let Some(init) = lookup.state_address(&address(guard.initialized)) else {
                    continue;
                };
                comb_initialized.push(init);
                for &(source, saved) in &guard.inputs {
                    let Some(to) = lookup.state_address(&address(saved)) else {
                        continue;
                    };
                    let id = lookup.state_address(&address(source.id)).ok_or_else(|| {
                        sv::AnalyzerError::Unsupported(format!(
                            "missing sensitivity source {source:?}"
                        ))
                    })?;
                    comb_inputs.push((
                        VarAtomBase {
                            id,
                            access: source.access,
                        },
                        to,
                    ));
                }
            }
            for (key, &to) in &scheduled.histories {
                if let Some(target) = lookup.state_address(&address(to)) {
                    let from = direct.histories.get(key).ok_or_else(|| {
                        sv::AnalyzerError::Unsupported(format!("missing history {key:?}"))
                    })?;
                    histories.push((address(*from), target));
                }
            }
            for (&process, points) in &direct.points {
                if scheduled.drivers.contains(&process)
                    && let Some(wait) = locations::driver(points)
                {
                    drivers.insert(ProcedureId { instance, process }, wait);
                }
            }
            for kernel in &scheduled.kernels {
                let Some(resume) = lookup.state_address(&celox_frontend_core::SourceAddr {
                    instance_id: instance,
                    var_id: kernel.resume,
                }) else {
                    continue;
                };
                let Some(process) = kernel.process else {
                    publications.insert(resume);
                    continue;
                };
                let mut monitors = Vec::new();
                continuations.insert(
                    resume,
                    Continuation {
                        procedure: ProcedureId { instance, process },
                        captures: kernel
                            .captures
                            .iter()
                            .filter_map(|&(from, to)| {
                                lookup
                                    .state_address(&address(to))
                                    .map(|slot| (address(from), slot))
                            })
                            .collect(),
                        entries: locations::link(
                            direct.points.get(&process).map_or(&[], Vec::as_slice),
                            &kernel.suspensions,
                            |from, to| {
                                if let Some(target) = lookup.state_address(&address(to)) {
                                    locals.push((address(from), target));
                                }
                            },
                            &mut monitors,
                        ),
                        monitors,
                    },
                );
            }
        }
        Ok(TierBindings {
            comb_initialized,
            comb_inputs,
            histories,
            frame_streams,
            locals,
            declarations,
            publications,
            continuations,
            drivers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use celox_frontend_core::direct::{Interpretation, Lowered};

    #[derive(Default)]
    struct Stages {
        direct: Option<(Box<Plan>, Vec<Option<ProcedureId>>)>,
        scheduled: Option<TierBindings>,
        cancel: bool,
    }

    impl TieredCompilation for Stages {
        fn start(
            &mut self,
            plan: Box<Plan>,
            procedures: Vec<Option<ProcedureId>>,
            _: Vec<crate::FrontendWarning>,
        ) -> bool {
            assert!(self.scheduled.is_none());
            assert!(self.direct.replace((plan, procedures)).is_none());
            !self.cancel
        }
        fn bind(&mut self, bindings: TierBindings) {
            assert!(self.direct.is_some());
            assert!(self.scheduled.replace(bindings).is_none());
        }
    }

    fn compile(stages: &mut Stages) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
        compile_source(
            stages,
            r#"
                `timescale 1ns/1ps
                module Tick;
                    logic clk, flag;
                    initial clk = 0;
                    always #5 clk = ~clk;
                    always @(posedge /* sample */ clk) #3 flag = ~flag;
                endmodule
                module Top;
                    Tick z();
                    Tick x();
                    Tick y();
                    Tick a();
                    initial #100 $finish;
                endmodule"#,
        )
    }

    fn compile_source(
        stages: &mut Stages,
        source: &str,
    ) -> Result<Option<Lowered<ScheduledRtlOutput>>, FrontendError> {
        elaborate_sources_with_tiering(
            &[(source, Path::new("tick.sv"))],
            "Top",
            &[],
            &[],
            &[],
            true,
            Default::default,
            &Default::default(),
            None,
            false,
            &mut Vec::new(),
            Default::default(),
            &[],
            Some(Interpretation::Timed),
            Some(stages),
        )
    }

    #[test]
    fn shared_instance_and_process_ids_survive_kernel_folding_and_reused_leaves() {
        let mut stages = Stages::default();
        let scheduled = compile(&mut stages).unwrap().unwrap().scheduled();
        let (plan, procedures) = stages.direct.unwrap();
        let binding = stages.scheduled.unwrap();
        assert_eq!(plan.processes.len(), procedures.len());
        assert_eq!(plan.scale.unit.exponent(), -9);
        assert_eq!(plan.precision.exponent(), -12);
        assert_eq!(plan.instances.len(), 4);
        assert_eq!(binding.declarations.len(), 5);
        let kernels = &scheduled.scheduled.runtime_schema.processes;
        assert_eq!(kernels.len(), 9);
        let mut seen = HashSet::default();
        for kernel in kernels {
            let link = &binding.continuations[&kernel.resume];
            assert!(seen.insert(link.procedure));
            assert!(procedures.contains(&Some(link.procedure)));
            assert_eq!(kernel.resume.instance_id, link.procedure.instance);
            assert!(link.entries.iter().any(Option::is_some), "{link:?}");
            assert!(link.entries.iter().flatten().all(|s| s.pc != 0));
        }
    }

    #[test]
    fn the_scheduler_uses_the_instances_of_the_published_plan() {
        let mut stages = Stages::default();
        let scheduled = compile_source(
            &mut stages,
            r#"
            package P; int count = 2; endpackage
            package Q; int count = 1; endpackage
            module Leaf;
                int count;
                initial #1 count = P::count + Q::count;
            endmodule
            module Pair;
                Leaf row [4:3] ();
                Leaf a();
            endmodule
            module Top;
                Pair z();
                Pair b();
                initial #3 $finish;
            endmodule
        "#,
        )
        .unwrap()
        .unwrap()
        .scheduled();
        let lookup = scheduled.scheduled.frontend_lookup;
        let (plan, procedures) = stages.direct.unwrap();
        assert_eq!(plan.instances.len(), 10);
        assert_eq!(lookup.instance_ids.len(), 11);
        assert_eq!(lookup.indexed_instances.len(), 4);
        for (i, child) in plan.instances.iter().enumerate() {
            let id = InstanceId(i + 1);
            let path = celox_frontend_core::InstancePath(child.path.clone());
            assert_eq!(lookup.instance_ids[&path], id, "{path:?}");
            assert_eq!(lookup.indexed_instances.contains(&id), child.indexed);
            if child.name == "Leaf" {
                assert!(
                    procedures
                        .iter()
                        .flatten()
                        .any(|procedure| procedure.instance == id)
                );
            }
        }
    }

    #[test]
    fn interconnect_clones_use_one_declaration_table_per_body() {
        let mut ids = Identities::default();
        let body = ModuleId(2);
        let mut original = ids
            .recording(body, body)
            .declare(|| {
                Some(Declarations {
                    package_variables: Vec::new(),
                    next_id: SourceVarId(7),
                    variables: HashMap::default(),
                    name_to_id: Default::default(),
                    port_order: vec![SourceVarId(5), SourceVarId(0)],
                    initial_memory_values: Vec::new(),
                })
            })
            .unwrap();
        // Private slots and port fixups must not leak into another
        // specialization or into the scheduled lowering of the same body.
        original.next_id.0 += 1;
        original.port_order.clear();
        let other = ids
            .recording(body, ModuleId(8))
            .declare(|| panic!("redeclared"))
            .unwrap();
        let source = ids.declarations(body).unwrap();
        assert_eq!(source.next_id, SourceVarId(7));
        assert_eq!(source.port_order, [SourceVarId(5), SourceVarId(0)]);
        assert_eq!(other.port_order, source.port_order);
        assert_eq!(other.next_id, source.next_id);
    }

    #[test]
    fn nested_modules_and_package_storage_keep_their_source_ids() {
        let mut stages = Stages::default();
        let scheduled = compile_source(
            &mut stages,
            r#"
            package P;
                int count = 3;
            endpackage
            module Leaf;
                logic [7:0] count;
                initial begin
                    int extra;
                    extra = P::count;
                    #1 count = extra + P::count;
                end
            endmodule
            module Pair;
                Leaf a();
                Leaf b();
            endmodule
            module Top;
                Pair a();
                Pair b();
                initial #5 $finish;
            endmodule
        "#,
        )
        .unwrap()
        .unwrap()
        .scheduled();
        let lookup = scheduled.scheduled.frontend_lookup;
        let (plan, _) = stages.direct.unwrap();
        let binding = stages.scheduled.unwrap();
        assert_eq!(lookup.package_instances.len(), 1);
        assert_eq!(binding.declarations.len(), 8);
        let mut imports = 0;
        let mut compared = 0;
        for (i, &end) in binding.declarations.iter().enumerate() {
            let first = if i == 0 {
                0
            } else {
                plan.instances[i - 1].first
            };
            let module = lookup.instance_module[&InstanceId(i)];
            let native = &lookup.module_variables[&module];
            for id in 0..end.0 {
                let direct = &plan.variables[first + id as usize];
                assert_eq!(direct.id, SourceVarId(id));
                // Imported aliases point at the one package instance.
                // Only its owning module has storage in the native lookup.
                if direct.path == ["P::count"] {
                    assert!(!native.contains_key(&direct.id));
                    imports += 1;
                    continue;
                }
                let var = &native[&direct.id];
                assert_eq!(direct.path, var.path);
                assert_eq!(direct.width, var.width);
                compared += 1;
            }
        }
        assert_eq!(imports, 4);
        assert_eq!(compared, 9);
    }

    #[test]
    fn stopping_after_publication_does_not_restart_the_frontend() {
        let mut stages = Stages {
            cancel: true,
            ..Default::default()
        };
        assert!(compile(&mut stages).unwrap().is_none());
        assert!(stages.direct.is_some());
        assert!(stages.scheduled.is_none());
    }
}
