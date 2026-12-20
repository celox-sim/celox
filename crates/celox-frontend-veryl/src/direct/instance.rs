//! The analyzer supplies a specialized component and port map for each
//! instance. Link it into the parent's table and connect each port with a
//! combinational assignment. The scheduler can then see across boundaries.

use super::*;
use veryl_analyzer::{symbol::SymbolKind, symbol_path::SymbolPath, symbol_table};

fn indexed(module: &Module, name: StrId) -> bool {
    let Some(symbol) = symbol_table::get_rc(module.signature.symbol) else {
        return false;
    };
    let path = SymbolPath::new(&[name]);
    symbol_table::resolve((&path, &symbol.inner_namespace())).is_ok_and(|result| {
        matches!(&result.found.kind, SymbolKind::Instance(instance) if !instance.array.is_empty())
    })
}

pub(super) fn append_children(
    plan: &mut Plan,
    module: &Module,
    ids: &HashMap<VarId, usize>,
    config: &BuildConfig,
    four_state: bool,
    mode: Mode,
    diagnostics: &mut Binding,
) -> Option<Vec<celox_design::InstanceId>> {
    let mut children = Vec::new();
    let mut resets = HashMap::default();
    let mut counts = HashMap::<StrId, (usize, usize)>::default();
    for declaration in &module.declarations {
        let Declaration::Inst(inst) = declaration else {
            continue;
        };
        diagnostics.enter(inst.name, "instance");
        let Component::Module(child) = inst.component.as_ref() else {
            return None;
        };
        if !inst.interface_bindings.is_empty() {
            return None;
        }
        if let Some(instances) = &diagnostics.instances {
            children.push(celox_design::InstanceId(instances.len()));
        }
        let (program, ports) = lower_module(child, config, four_state, mode, diagnostics)?;
        diagnostics.enter(inst.name, "port connections");
        let first = plan.instances.len();
        let base = plan.append(&inst.name.to_string(), program);
        // Repeated names from generate blocks are addressed by their
        // declaration-order index in the host's instance path.
        let (index, previous) = counts.entry(inst.name).or_insert((0, first));
        if *index != 0 {
            plan.instances[*previous].indexed = true;
        }
        plan.instances[first].indexed = *index != 0 || indexed(module, inst.name);
        for instance in &mut plan.instances[first..] {
            instance.path[0].1 = *index;
        }
        *index += 1;

        let adapter = Adapter {
            module,
            ids,
            variables: &plan.variables,
            instances: &[],
            config,
            four_state,
        };
        for input in &inst.inputs {
            let target = base + *ports.get(&input.id)?;
            let context = ValueContext {
                width: plan.variables[target].width,
                signed: expression_signed(&input.expr),
            };
            let start = plan.sites.len();
            let mut calls = Calls {
                allow_events: true,
                sites: std::mem::take(&mut plan.sites),
                ..Default::default()
            };
            let mut effects = Effects {
                active: &mut calls,
                before: Vec::new(),
            };
            let value = adapter.coerce(
                &input.expr,
                &child.variables.get(&input.id)?.r#type,
                context,
                Some(&mut effects),
            )?;
            // An abstract reset wire inherits a connected explicit reset's
            // domain unless this module consumes it as a reset itself.
            if mode == Mode::Rtl
                && matches!(
                    plan.variables[target].type_kind,
                    PortTypeKind::ResetAsyncLow
                        | PortTypeKind::ResetAsyncHigh
                        | PortTypeKind::ResetSyncLow
                        | PortTypeKind::ResetSyncHigh
                )
                && let Op::Read(src) = &value.op
                && let Expression::Term(factor) = &input.expr
                && let Factor::Variable(id, ..) = factor.as_ref()
                && matches!(module.variables[id].r#type.kind, ir::TypeKind::Reset)
                && !plan.reset_clock_map.contains_key(src)
            {
                let domain = (
                    plan.variables[target].kind,
                    plan.variables[target].type_kind,
                );
                if resets
                    .insert(*src, domain)
                    .is_some_and(|previous| previous != domain)
                {
                    return None;
                }
            }
            plan.sites = std::mem::take(&mut effects.active.sites);
            let assignment = Stmt::Assign(target, value);
            plan.comb.push(if effects.before.is_empty() {
                assignment
            } else {
                effects.before.push(assignment);
                adapter.connection(
                    &input.expr,
                    Stmt::Call(effects.before),
                    plan.sites.len() != start,
                )?
            });
        }
        for output in &inst.outputs {
            if output.dst.is_empty() {
                continue;
            }
            // Port connections must stay static even when a neighbouring
            // procedural driver uses runtime selection.
            for dst in &output.dst {
                crate::module::ports::check_output_destination(dst).ok()?;
            }
            let source = base + *ports.get(&output.id)?;
            let elements = child
                .variables
                .get(&output.id)?
                .r#type
                .total_array()
                .unwrap_or(1);
            let element_order = output.dst.len() > 1 && output.dst.len() == elements;
            let driver = adapter.drive(&output.dst, element_order, |width| {
                let value = adapter.convert_output(
                    adapter.read(source),
                    &child.variables.get(&output.id)?.r#type,
                    &output.dst,
                );
                (value.width == width).then_some(value)
            })?;
            plan.comb.push(driver);
        }
    }
    for (signal, (kind, port)) in resets {
        plan.variables[signal].metadata.kind = kind;
        plan.variables[signal].metadata.type_kind = port;
    }
    Some(children)
}

/// The declaration determines the shape, while the slot addresses the
/// linked instance. Indices are evaluated in the referencing module.
pub(super) struct Target<'a> {
    pub module: &'a Module,
    pub id: VarId,
    pub slot: usize,
}

impl Adapter<'_> {
    /// A dynamic function output in a connection writes only the selected
    /// lanes on each activation. Other lanes retain their previous values.
    /// Never exempt a connection with explicit feedback from cycle checks.
    fn connection(&self, expr: &Expression, driver: Stmt, emits: bool) -> Option<Stmt> {
        if emits
            || (!self.four_state
                && matches!(expr,Expression::Term(f) if matches!(f.as_ref(),Factor::FunctionCall(call) if call.outputs.values().flatten().any(|dst| !crate::bitaccess::is_static_access(&dst.index, &dst.select)))))
        {
            let mut reads = crate::HashSet::default();
            let mut writes = crate::HashSet::default();
            driver.visit(
                &mut |i| {
                    reads.insert(i);
                },
                &mut |i| {
                    writes.insert(i);
                },
            );
            for (&id, &slot) in self.ids {
                if self.module.variables[&id].affiliation == Affiliation::Function {
                    reads.remove(&slot);
                }
            }
            if !reads.is_disjoint(&writes) {
                return None;
            }
            let mut terms = reads
                .into_iter()
                .map(|i| (i, 0, self.variables[i].width))
                .collect::<Vec<_>>();
            terms.sort_unstable();
            return Some(Stmt::OnChange(terms, vec![driver], None));
        }
        Some(driver)
    }

    pub(super) fn local_target(&self, id: VarId) -> Option<Target<'_>> {
        Some(Target {
            module: self.module,
            id,
            slot: *self.ids.get(&id)?,
        })
    }

    /// Match each segment separately. A repeated instance name or a
    /// shadowed variable must retain the frontend's ambiguity diagnostic.
    pub(super) fn hierarchical_target(
        &self,
        inst_path: &[StrId],
        var_path: &ir::VarPath,
    ) -> Option<Target<'_>> {
        let mut module = self.module;
        let mut parent: &[(String, usize)] = &[];
        let mut first = None;
        for segment in inst_path {
            let name = segment.to_string();
            let mut candidates = self.instances.iter().filter(|instance| {
                instance.path.len() == parent.len() + 1
                    && instance.path.starts_with(parent)
                    && instance.path[parent.len()].0 == name
            });
            let child = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
            parent = &child.path;
            first = Some(child.first);
            module = module.declarations.iter().find_map(|decl| {
                if let Declaration::Inst(inst) = decl
                    && inst.name == *segment
                    && let Component::Module(child) = inst.component.as_ref()
                {
                    Some(child)
                } else {
                    None
                }
            })?;
        }
        let mut matches = module.variables.iter().filter(|(_, v)| &v.path == var_path);
        let (&id, variable) = matches.next()?;
        if matches.next().is_some() || !variable.r#type.kind.is_bit_sized() {
            return None;
        }
        // lower_module places declarations in VarId order before any
        // synthetic variables or descendants.
        let slot = first? + module.variables.keys().filter(|&&other| other < id).count();
        Some(Target { module, id, slot })
    }
}
