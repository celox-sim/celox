//! Configuration binding for the default source library, work (IEEE 1800-2023 33.3, 33.4).
use super::*;
use celox_sv_syntax::{ConfigBinding, ConfigSelector, LibraryCell};

#[derive(Clone, Debug)]
pub(super) struct Rule {
    pub(super) target: Option<String>,
    pub(super) parameters: Option<ast::configuration_parameters::Assignments>,
}

#[derive(Clone, Debug)]
pub struct ConfigurationPlan {
    pub tops: Vec<String>,
    top_values: HashMap<String, Vec<(String, ir::ConstExpr)>>,
    /// Each instance is bound once using its authored cell name (33.4.1.4).
    cells: HashMap<String, Rule>,
    instances: std::collections::BTreeMap<Vec<String>, Rule>,
}

fn work_cell(cell: &LibraryCell) -> Result<String, AnalyzerError> {
    if let Some(library) = &cell.library
        && library.value() != "work"
    {
        return Err(AnalyzerError::Unsupported(format!(
            "configuration library `{}` outside the default work library",
            library.value()
        )));
    }
    Ok(crate::normalize_identifier(&cell.cell.spelling))
}

impl ConfigurationPlan {
    /// Attach bindings to the individual elaborations of their parent modules.
    pub fn specialize_instances(
        &self,
        sources: &[&ParsedSource],
        plan: &mut crate::NativeInterfacePlan,
        paths: &mut crate::InterfaceMemberPaths,
        generated_root: Option<&str>,
    ) -> Result<(), AnalyzerError> {
        plan.cell_parameters = self
            .cells
            .iter()
            .filter_map(|(name, rule)| Some((name.clone(), rule.parameters.as_ref()?.clone())))
            .collect();
        super::configuration_instances::specialize(
            &self.instances,
            sources,
            plan,
            paths,
            generated_root,
        )
    }

    /// An explicit builder or CLI override of the one top has the final say.
    pub fn top_parameters(
        &self,
        name: &str,
        command_line: &[(String, ir::ConstExpr)],
    ) -> Vec<(String, ir::ConstExpr)> {
        let mut result = command_line.to_vec();
        if let Some(values) = self.top_values.get(name) {
            result.extend(
                values
                    .iter()
                    .filter(|(key, _)| !command_line.iter().any(|(name, _)| name == key))
                    .cloned(),
            );
        }
        result
    }

    pub fn resolve(sources: &[ParsedSource], name: &str) -> Result<Self, AnalyzerError> {
        let name = name.strip_prefix("work.").unwrap_or(name);
        let mut matched = sources
            .iter()
            .flat_map(|source| {
                source
                    .declarations()
                    .configurations
                    .iter()
                    .map(move |config| (source, config))
            })
            .filter(|(_, config)| {
                crate::normalize_identifier(&config.name.spelling)
                    == crate::normalize_identifier(name)
            });
        let (source, config) = matched.next().ok_or_else(|| {
            AnalyzerError::InvalidConfiguration(format!("unknown configuration `{name}`"))
        })?;
        if matched.next().is_some() {
            return Err(AnalyzerError::InvalidConfiguration(format!(
                "duplicate configuration `{name}`"
            )));
        }
        let tops = config
            .design
            .iter()
            .map(work_cell)
            .collect::<Result<Vec<_>, _>>()?;
        if tops.is_empty() {
            return Err(AnalyzerError::InvalidConfiguration(format!(
                "configuration `{name}` selects no top-level module"
            )));
        }
        // The library definitions namespace excludes modules declared inside
        // another design element (3.13, 23.4, 33.2.1).
        let library_modules: fxhash::FxHashSet<_> = sources
            .iter()
            .flat_map(|source| &source.declarations().units)
            .filter(|unit| {
                unit.kind.is_module_like()
                    && !unit.external
                    && unit.port_style != celox_sv_syntax::PortStyle::Wildcard
            })
            .map(|unit| crate::normalize_identifier(&unit.name.spelling))
            .collect();
        for top in &tops {
            if !library_modules.contains(top) {
                return Err(AnalyzerError::InvalidConfiguration(format!(
                    "design cell `work.{top}` is not a declared top-level module"
                )));
            }
        }
        let constants =
            ast::configuration_parameters::ConfigurationConstants::new(&source.tree, config)?;
        let mut cells = HashMap::default();
        let mut instances = std::collections::BTreeMap::new();
        let mut searches = std::collections::BTreeSet::new();
        let mut cell_searches = fxhash::FxHashSet::default();
        let path_of = |names: &[celox_sv_syntax::Name]| -> Result<Vec<String>, AnalyzerError> {
            let path: Vec<_> = names
                .iter()
                .map(|n| crate::normalize_identifier(&n.spelling))
                .collect();
            if !path.first().is_some_and(|top| tops.contains(top)) {
                return Err(AnalyzerError::InvalidConfiguration(format!(
                    "instance `{}` must start at a design top",
                    path.join(".")
                )));
            }
            Ok(path)
        };
        for (selector, binding) in &config.rules {
            match binding {
                ConfigBinding::Libraries(names) => {
                    // An empty list searches the parent cell's library (33.4.1.5).
                    if !names.is_empty() && !names.iter().any(|name| name.value() == "work") {
                        return Err(AnalyzerError::Unsupported(
                            "configuration liblist outside the work library".into(),
                        ));
                    }
                    // Library searches and explicit bindings are separate expansion
                    // clauses. Each selector may specify one of each (33.4.1).
                    let new_search = match selector {
                        ConfigSelector::Instance(names) => searches.insert(path_of(names)?),
                        ConfigSelector::Default => true,
                        ConfigSelector::Cell(cell) => cell_searches.insert(work_cell(cell)?),
                    };
                    if !new_search {
                        return Err(AnalyzerError::InvalidConfiguration(
                            "duplicate configuration liblist for the same selector".into(),
                        ));
                    }
                }
                ConfigBinding::Use {
                    cell,
                    parameters,
                    configuration: false,
                } => {
                    let target = cell.as_ref().map(work_cell).transpose()?;
                    if let Some(target) = &target
                        && !library_modules.contains(target)
                    {
                        return Err(AnalyzerError::Unsupported(format!(
                            "configuration binding to a cell other than a module or program: `{target}`"
                        )));
                    }
                    let parameters = parameters
                        .as_deref()
                        .map(|args| constants.assignments(selector, args))
                        .transpose()?;
                    let rule = Rule { target, parameters };
                    match selector {
                        ConfigSelector::Cell(source) => {
                            let source = work_cell(source)?;
                            if cells.insert(source.clone(), rule).is_some() {
                                return Err(AnalyzerError::InvalidConfiguration(format!(
                                    "conflicting use clauses for cell `{source}`"
                                )));
                            }
                        }
                        ConfigSelector::Instance(names) => {
                            let path = path_of(names)?;
                            if path.len() == 1
                                && rule.target.as_ref().is_some_and(|t| *t != path[0])
                            {
                                return Err(AnalyzerError::Unsupported(
                                    "configuration replacement of the design top itself".into(),
                                ));
                            }
                            if instances.insert(path.clone(), rule).is_some() {
                                return Err(AnalyzerError::InvalidConfiguration(format!(
                                    "conflicting use clauses for instance `{}`",
                                    path.join(".")
                                )));
                            }
                        }
                        ConfigSelector::Default => {
                            return Err(AnalyzerError::InvalidConfiguration(
                                "default use clause".into(),
                            ));
                        }
                    }
                }
                ConfigBinding::Use { .. } => {
                    return Err(AnalyzerError::Unsupported("nested configurations".into()));
                }
            }
        }
        for path in searches {
            // A work search binds the cell written at this instance. A use
            // clause for the same path supplies a more explicit binding.
            instances.entry(path).or_insert(Rule {
                target: None,
                parameters: None,
            });
        }
        let mut top_values = HashMap::default();
        for top in &tops {
            let rule = instances
                .get(std::slice::from_ref(top))
                .or_else(|| cells.get(top));
            if let Some(assignments) = rule.and_then(|rule| rule.parameters.as_ref()) {
                let interface = sources
                    .iter()
                    .find_map(|source| source.module_interfaces().get(top));
                for (name, value) in assignments {
                    if interface.is_some_and(|module| !module.parameters.contains(name)) {
                        return Err(AnalyzerError::InvalidConfiguration(format!(
                            "unknown configurable parameter `{name}` of top `{top}`"
                        )));
                    }
                    let Some(value) = value else { continue };
                    let value = value.top_value()?;
                    if let Some(missing) = ast::configuration_parameters::unresolved_name(&value) {
                        return Err(AnalyzerError::InvalidConfiguration(format!(
                            "configuration parameter `{name}` of top `{top}` refers to unresolved constant `{missing}`"
                        )));
                    }
                    top_values
                        .entry(top.clone())
                        .or_insert_with(Vec::new)
                        .push((name.clone(), value));
                }
            }
        }
        Ok(Self {
            tops,
            top_values,
            cells,
            instances,
        })
    }
}

impl ParsedSource {
    /// Resolve the cell before port, parameter, and hierarchy analysis. Keep
    /// authored instance names and the spelling locations of their references.
    pub fn bind_configuration(&mut self, plan: &ConfigurationPlan) -> Result<(), AnalyzerError> {
        if plan.cells.is_empty() {
            return Ok(());
        }
        let declarations = self.declarations();
        if declarations.body_items.iter().any(|item| {
            matches!(&item.kind, celox_sv_syntax::BodyItemKind::LogicGate(gate)
                if plan.cells.contains_key(&gate.kind)
                    && declarations.primitives.iter().any(|udp| udp.name.value() == gate.kind))
        }) {
            return Err(AnalyzerError::Unsupported(
                "configuration rebinding of a UDP".into(),
            ));
        }
        let replacements: Vec<_> = declarations
            .instantiations
            .iter()
            .enumerate()
            .filter_map(|(index, instance)| {
                let name = crate::normalize_identifier(&instance.name.spelling);
                let target = plan.cells.get(&name)?.target.as_ref()?;
                crate::source_tree::visible_nested_unit(declarations, &name, instance.tokens)
                    .is_none()
                    .then_some((index, target))
            })
            .collect();
        if replacements.is_empty() {
            return Ok(());
        }
        // Invalidate a previously materialized view before editing the arenas.
        self.inspection.take();
        let tree = std::sync::Arc::make_mut(&mut self.tree);
        {
            let mut native = tree.declarations_mut();
            for (index, target) in replacements {
                native.instantiations[index]
                    .name
                    .spelling
                    .clone_from(target);
            }
        }
        self.index = ast::module_index::ModuleIndex::from_declarations(tree, tree.declarations())?;
        Ok(())
    }
}
