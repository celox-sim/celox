//! Path-specific module bindings of a configuration (IEEE 1800-2023 33.4.1.3).
use super::configuration::Rule;
use super::*;
use crate::ast::interfaces::{NativeInterfacePlan, NativeModulePlan};
use celox_sv_syntax::{BodyItemId, BodyItemKind, DataTypeKind, Declarations, Unit};

type UnitDeclarations<'a> = (&'a Unit, &'a Declarations);

struct ChildCell {
    key: (BodyItemId, usize),
    authored: String,
    bound: String,
}

fn child(
    (unit, native): UnitDeclarations<'_>,
    name: &str,
    path: &[String],
) -> Result<ChildCell, AnalyzerError> {
    let mut items = unit.items.clone();
    let mut generated = false;
    while let Some(id) = items.pop() {
        match &native.body_item(id).kind {
            BodyItemKind::Region(body) => items.extend(body),
            BodyItemKind::Block { .. }
            | BodyItemKind::Loop { .. }
            | BodyItemKind::Conditional { .. }
            | BodyItemKind::Case { .. } => generated = true,
            BodyItemKind::Instance(instance) => {
                let declaration = native.instantiation(*instance);
                for (index, instance) in declaration.instances.iter().enumerate() {
                    if crate::normalize_identifier(&instance.name.spelling) == name {
                        if !instance.dimensions.is_empty() {
                            return Err(AnalyzerError::Unsupported(format!(
                                "configuration path through instance array `{}`",
                                path.join(".")
                            )));
                        }
                        return Ok(ChildCell {
                            key: (id, index),
                            authored: crate::normalize_identifier(
                                native.token_slice().at(declaration.tokens.start).text,
                            ),
                            bound: crate::normalize_identifier(&declaration.name.spelling),
                        });
                    }
                }
            }
            BodyItemKind::LogicGate(gate)
                if native
                    .primitives
                    .iter()
                    .any(|udp| udp.name.value() == gate.kind)
                    && gate.instances.iter().any(|instance| {
                        instance
                            .name
                            .as_ref()
                            .is_some_and(|n| crate::normalize_identifier(&n.spelling) == name)
                    }) =>
            {
                return Err(AnalyzerError::Unsupported(
                    "configuration rebinding of a UDP".into(),
                ));
            }
            _ => {}
        }
    }
    if generated {
        return Err(AnalyzerError::Unsupported(format!(
            "configuration path `{}` does not name a direct module instance; generated instance paths are unsupported",
            path.join(".")
        )));
    }
    Err(AnalyzerError::InvalidConfiguration(format!(
        "instance path `{}` does not name an instance of `{}`",
        path.join("."),
        unit.name.spelling
    )))
}

pub(super) fn specialize(
    rules: &std::collections::BTreeMap<Vec<String>, Rule>,
    sources: &[&ParsedSource],
    plan: &mut NativeInterfacePlan,
    paths: &mut crate::InterfaceMemberPaths,
    generated_root: Option<&str>,
) -> Result<(), AnalyzerError> {
    if rules.is_empty() {
        return Ok(());
    }
    let units: HashMap<_, _> = sources
        .iter()
        .flat_map(|source| {
            let native = source.declarations();
            native
                .all_units()
                .filter(|unit| !unit.external && unit.kind != celox_sv_syntax::UnitKind::Package)
                .map(move |unit| {
                    (
                        crate::normalize_identifier(&unit.name.spelling),
                        (unit, native),
                    )
                })
        })
        .collect();
    let has_interface_ports = |name: &str| {
        units.get(name).is_some_and(|(unit, native)| {
            unit.ports
                .iter()
                .filter_map(|port| port.data_type)
                .any(|id| match &native.data_type(id).kind {
                    DataTypeKind::Interface { .. } => true,
                    DataTypeKind::Named(path) if path.len() == 1 => units
                        .get(&crate::normalize_identifier(&path[0].name.spelling))
                        .is_some_and(|(unit, _)| unit.kind == celox_sv_syntax::UnitKind::Interface),
                    _ => false,
                })
        })
    };
    // Only the ancestors of an explicitly selected instance need a distinct
    // specialization. An unselected sibling keeps its usual specialization.
    let ancestors: std::collections::BTreeSet<_> = rules
        .keys()
        .flat_map(|path| (1..path.len()).map(move |len| &path[..len]))
        .collect();
    let mut bound: HashMap<&[String], String> = HashMap::default();
    let mut next = 0;
    for path in rules.keys() {
        for len in 1..=path.len() {
            let prefix = &path[..len];
            if bound.contains_key(prefix) {
                continue;
            }
            let instance = &path[len - 1];
            let parent = if len > 1 {
                Some(bound[&prefix[..len - 1]].clone())
            } else {
                generated_root.map(str::to_owned)
            };
            let (key, default, original, authored) = if let Some(parent) = &parent {
                let owner = plan
                    .modules
                    .get(parent)
                    .map_or(parent.as_str(), |p| &p.original);
                let unit = units.get(owner).ok_or_else(|| {
                    AnalyzerError::Unsupported(format!(
                        "configuration path through a cell other than a module: `{owner}`"
                    ))
                })?;
                let ChildCell {
                    key,
                    authored,
                    bound: original,
                } = child(*unit, instance, prefix)?;
                let default = plan
                    .modules
                    .get(parent)
                    .and_then(|p| p.children.get(&key))
                    .unwrap_or(&original)
                    .clone();
                (Some(key), default, original, authored)
            } else {
                (None, instance.clone(), instance.clone(), instance.clone())
            };
            if units
                .get(&original)
                .is_some_and(|(unit, _)| !unit.kind.is_module_like())
            {
                return Err(AnalyzerError::Unsupported(format!(
                    "configuration instance `{}` refers to a cell other than a module or program: `{original}`",
                    prefix.join(".")
                )));
            }
            let rule = rules.get(prefix);
            let selected = rule
                .map(|rule| rule.target.as_ref().unwrap_or(&authored))
                .filter(|target| *target != &original);
            if let Some(target) = selected
                && !units
                    .get(target)
                    .is_some_and(|(unit, _)| unit.kind.is_module_like())
            {
                return Err(AnalyzerError::InvalidConfiguration(format!(
                    "instance `{}` cannot find module or program `work.{target}`",
                    prefix.join(".")
                )));
            }
            if let Some(target) = selected
                && (has_interface_ports(&original) || has_interface_ports(target))
            {
                return Err(AnalyzerError::Unsupported(format!(
                    "configuration rebinding of interface ports at `{}`",
                    prefix.join(".")
                )));
            }
            let selected = selected.unwrap_or(&default);
            let module = if ancestors.contains(prefix) {
                let alias = loop {
                    let candidate = format!("__celox_config_{next}");
                    next += 1;
                    if !units.contains_key(&candidate) && !plan.modules.contains_key(&candidate) {
                        break candidate;
                    }
                };
                let definition =
                    plan.modules
                        .get(selected)
                        .cloned()
                        .unwrap_or_else(|| NativeModulePlan {
                            original: selected.clone(),
                            ports: Vec::new(),
                            children: Default::default(),
                        });
                plan.modules.insert(alias.clone(), definition);
                if let Some(fields) = paths.get(selected).cloned() {
                    paths.insert(alias.clone(), fields);
                }
                alias
            } else {
                selected.clone()
            };
            if let (Some(parent), Some(key)) = (parent, key) {
                if let Some(rule) = rule {
                    plan.instance_parameters
                        .entry(parent.clone())
                        .or_default()
                        .insert(key, rule.parameters.clone());
                }
                plan.configured_children
                    .entry(parent)
                    .or_default()
                    .insert(key, module.clone());
            }
            if len == 1 {
                plan.root_names.insert(instance.clone(), module.clone());
            }
            bound.insert(prefix, module);
        }
    }
    Ok(())
}
