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
    mut external: Option<&mut ExternalLowerer<'_>>,
) -> Option<Vec<celox_design::InstanceId>> {
    let mut children = Vec::new();
    let mut resets = HashMap::default();
    let mut counts = HashMap::<StrId, (usize, usize)>::default();
    let mut external_output_targets: Vec<(VarId, celox_design::BitAccess)> = Vec::new();
    for declaration in &module.declarations {
        let Declaration::Inst(inst) = declaration else {
            continue;
        };
        diagnostics.enter(inst.name, "instance");
        if let Component::SystemVerilog(system_verilog) = inst.component.as_ref() {
            let lower_external = external.as_deref_mut()?;
            append_external_child(
                plan,
                module,
                inst,
                system_verilog,
                ids,
                mode,
                diagnostics,
                lower_external,
                &mut counts,
                &mut resets,
                &mut external_output_targets,
            )?;
            continue;
        }
        let Component::Module(child) = inst.component.as_ref() else {
            return None;
        };
        if !inst.interface_bindings.is_empty() {
            return None;
        }
        if let Some(instances) = &diagnostics.instances {
            children.push(celox_design::InstanceId(instances.len()));
        }
        let (program, ports) = lower_module(
            child,
            config,
            four_state,
            mode,
            diagnostics,
            external.as_deref_mut(),
        )?;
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

#[allow(clippy::too_many_arguments)]
fn append_external_child(
    plan: &mut Plan,
    module: &Module,
    inst: &ir::InstDeclaration,
    system_verilog: &ir::SystemVerilog,
    ids: &HashMap<VarId, usize>,
    mode: Mode,
    diagnostics: &mut Binding,
    lower_external: &mut ExternalLowerer<'_>,
    counts: &mut HashMap<StrId, (usize, usize)>,
    resets: &mut HashMap<usize, (DomainKind, PortTypeKind)>,
    external_output_targets: &mut Vec<(VarId, celox_design::BitAccess)>,
) -> Option<()> {
    let fail = |diagnostics: &mut Binding, error: crate::ParserError| -> Option<()> {
        diagnostics.error = Some(error);
        None
    };
    let external_name =
        veryl_parser::resource_table::get_str_value(system_verilog.name).unwrap_or_default();
    let child = match lower_external(&external_name) {
        Ok(Some(child)) => child,
        Ok(None) => return None,
        Err(error) => return fail(diagnostics, error),
    };
    let ExternalChildPlan {
        plan: child_plan,
        port_order,
    } = child;
    let interface_ports = port_order.iter().any(|(_, path)| path.len() > 1);
    if !interface_ports && port_order.len() != system_verilog.connects.len() {
        return fail(
            diagnostics,
            crate::ParserError::illegal_context(
                "external module port connections",
                format!(
                    "module \"{external_name}\" has {} ports but the instance connects {}",
                    port_order.len(),
                    system_verilog.connects.len()
                ),
                None,
            ),
        );
    }
    let (mut uses_named_associations, mut formal_names) =
        match crate::external_port_formal_names(inst) {
            Ok(parsed) => parsed,
            Err(error) => return fail(diagnostics, error),
        };
    if interface_ports {
        let mut groups = Vec::new();
        for (_, path) in &port_order {
            let group = path[0].clone();
            if !groups.contains(&group) {
                groups.push(group);
            }
        }
        let mut expanded = Vec::new();
        let mut index = 0;
        for (group_index, formal) in formal_names.iter().enumerate() {
            let formal = if uses_named_associations {
                formal.as_str()
            } else {
                let Some(group) = groups.get(group_index) else {
                    return fail(
                        diagnostics,
                        crate::ParserError::illegal_context(
                            "external module interface connections",
                            "too many interface port associations",
                            Some(&inst.token),
                        ),
                    );
                };
                group.as_str()
            };
            let Some(first) = system_verilog.connects.get(index) else {
                return fail(
                    diagnostics,
                    crate::ParserError::illegal_context(
                        "external module interface connections",
                        "missing interface connection",
                        Some(&inst.token),
                    ),
                );
            };
            let is_interface = port_order
                .iter()
                .any(|(_, path)| path.len() > 1 && path[0] == formal);
            if is_interface {
                let token = first.token;
                while let Some(connection) = system_verilog.connects.get(index) {
                    if connection.token.beg.pos != token.beg.pos {
                        break;
                    }
                    let member = connection
                        .path
                        .0
                        .iter()
                        .skip(1)
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("$");
                    if member.is_empty() {
                        return fail(
                            diagnostics,
                            crate::ParserError::illegal_context(
                                "external module interface connections",
                                "interface port needs an interface instance",
                                Some(&connection.token),
                            ),
                        );
                    }
                    expanded.push(format!("{formal}${member}"));
                    index += 1;
                }
            } else {
                expanded.push(formal.to_string());
                index += 1;
            }
        }
        formal_names = expanded;
        uses_named_associations = true;
    }
    if formal_names.len() != system_verilog.connects.len() {
        return fail(
            diagnostics,
            crate::ParserError::illegal_context(
                "external module port connections",
                "could not preserve the named SystemVerilog port associations",
                Some(&inst.token),
            ),
        );
    }
    let connections: HashMap<_, _> = if uses_named_associations {
        formal_names
            .into_iter()
            .zip(&system_verilog.connects)
            .collect()
    } else {
        HashMap::default()
    };

    diagnostics.enter(inst.name, "port connections");
    let first = plan.instances.len();
    let base = plan.append(&inst.name.to_string(), child_plan);
    let (index, previous) = counts.entry(inst.name).or_insert((0, first));
    if *index != 0 {
        plan.instances[*previous].indexed = true;
    }
    plan.instances[first].indexed = *index != 0 || indexed(module, inst.name);
    for instance in &mut plan.instances[first..] {
        instance.path[0].1 = *index;
    }
    *index += 1;

    for (port_index, (child_slot, child_path)) in port_order.iter().enumerate() {
        let target_slot = base + *child_slot;
        let child_var = &plan.variables[target_slot];
        let child_kind = child_var.var_kind;
        let child_width = child_var.width;
        let child_signed = child_var.signed;
        let child_is_4state = child_var.is_4state;
        let child_domain_kind = child_var.kind;
        let child_type_kind = child_var.type_kind;
        let formal_name = child_path.join("$");

        let parent_dst = if uses_named_associations {
            let Some(dst) = connections.get(formal_name.as_str()) else {
                return fail(
                    diagnostics,
                    crate::ParserError::illegal_context(
                        "external module port connections",
                        format!(
                            "port \"{formal_name}\" is not connected on module \"{external_name}\""
                        ),
                        Some(&inst.token),
                    ),
                );
            };
            *dst
        } else {
            &system_verilog.connects[port_index]
        };
        if child_width == 0 {
            return fail(
                diagnostics,
                crate::ParserError::illegal_context(
                    "external module port connections",
                    "child port has zero width",
                    Some(&parent_dst.token),
                ),
            );
        }
        if child_kind == VariableKind::Output
            && let Err(error) = crate::module::ports::check_output_destination(parent_dst)
        {
            return fail(diagnostics, error);
        }
        let parent_var = &module.variables[&parent_dst.id];
        let parent_slot = *ids.get(&parent_dst.id)?;
        let parent_full_width = plan.variables[parent_slot].width;
        let parent_access = match crate::bitaccess::eval_var_select(
            module,
            parent_dst.id,
            &parent_dst.index,
            &parent_dst.select,
        ) {
            Ok(access) => access,
            Err(error) => return fail(diagnostics, error),
        };
        let parent_width = parent_access.msb - parent_access.lsb + 1;
        let parent_expr_signed = parent_var.r#type.signed
            && parent_dst.select.is_empty()
            && parent_dst.select.1.is_none();

        match child_kind {
            VariableKind::Input => {
                let mut expr = if parent_access.lsb == 0 && parent_width == parent_full_width {
                    Expr {
                        width: parent_width,
                        signed: parent_expr_signed,
                        op: Op::Read(parent_slot),
                    }
                } else {
                    let read = Expr {
                        width: parent_full_width,
                        signed: false,
                        op: Op::Read(parent_slot),
                    };
                    Expr {
                        width: parent_width,
                        signed: parent_expr_signed,
                        op: Op::Select(Box::new(read), parent_access.lsb),
                    }
                };
                if parent_width != child_width {
                    expr = Expr {
                        width: child_width,
                        signed: parent_expr_signed,
                        op: Op::Unary(UnaryOp::Ident, Box::new(expr)),
                    };
                }
                if !child_is_4state {
                    let signed = expr.signed;
                    expr = unary(UnaryOp::ToTwoState, expr, signed);
                }
                if mode == Mode::Rtl
                    && matches!(
                        child_type_kind,
                        PortTypeKind::ResetAsyncLow
                            | PortTypeKind::ResetAsyncHigh
                            | PortTypeKind::ResetSyncLow
                            | PortTypeKind::ResetSyncHigh
                    )
                    && matches!(expr.op, Op::Read(src) if src == parent_slot)
                    && matches!(parent_var.r#type.kind, ir::TypeKind::Reset)
                    && !plan.reset_clock_map.contains_key(&parent_slot)
                {
                    let domain = (child_domain_kind, child_type_kind);
                    if resets
                        .insert(parent_slot, domain)
                        .is_some_and(|previous| previous != domain)
                    {
                        return None;
                    }
                }
                plan.comb.push(Stmt::Assign(target_slot, expr));
            }
            VariableKind::Output => {
                if parent_var.kind == VarKind::Input {
                    return fail(
                        diagnostics,
                        crate::ParserError::illegal_context(
                            "external module output connections",
                            format!("child output cannot drive input port {}", parent_var.path),
                            Some(&parent_dst.token),
                        ),
                    );
                }
                if external_output_targets
                    .iter()
                    .any(|(id, access)| *id == parent_dst.id && access.overlaps(&parent_access))
                {
                    return fail(
                        diagnostics,
                        crate::ParserError::illegal_context(
                            "external module output connections",
                            format!(
                                "multiple output ports drive overlapping target {}",
                                parent_var.path
                            ),
                            Some(&parent_dst.token),
                        ),
                    );
                }
                external_output_targets.push((parent_dst.id, parent_access));
                let mut expr = Expr {
                    width: child_width,
                    signed: child_signed,
                    op: Op::Read(target_slot),
                };
                if child_width != parent_width {
                    expr = Expr {
                        width: parent_width,
                        signed: child_signed,
                        op: Op::Unary(UnaryOp::Ident, Box::new(expr)),
                    };
                }
                if parent_var.r#type.is_2state() {
                    let signed = expr.signed;
                    expr = unary(UnaryOp::ToTwoState, expr, signed);
                }
                if parent_access.lsb == 0 && parent_width == parent_full_width {
                    plan.comb.push(Stmt::Assign(parent_slot, expr));
                } else {
                    let offset = Expr {
                        width: 64,
                        signed: false,
                        op: Op::Const(parent_access.lsb.into(), 0u8.into()),
                    };
                    plan.comb
                        .push(Stmt::Store(parent_slot, offset, parent_width, expr));
                }
            }
            VariableKind::Inout | VariableKind::Ref => {
                return fail(
                    diagnostics,
                    crate::ParserError::unsupported(
                        64,
                        crate::LoweringPhase::SimulatorParser,
                        "external inout or ref port",
                        child_path.join("."),
                        Some(&parent_dst.token),
                    ),
                );
            }
            _ => {
                return fail(
                    diagnostics,
                    crate::ParserError::illegal_context(
                        "external module port connections",
                        format!(
                            "port {} has no input/output direction",
                            child_path.join(".")
                        ),
                        Some(&parent_dst.token),
                    ),
                );
            }
        }
    }
    Some(())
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
