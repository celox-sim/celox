//! Configuration binding for the default source library, work (IEEE 1800-2023 33.3, 33.4).
use super::*;
use celox_sv_syntax::{ConfigBinding, ConfigSelector, LibraryCell};

#[derive(Clone, Debug)]
pub struct ConfigurationPlan {
    pub tops: Vec<String>,
    cells: HashMap<String, String>,
    instances: std::collections::BTreeMap<Vec<String>, String>,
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
        super::configuration_instances::specialize(
            &self.instances,
            sources,
            plan,
            paths,
            generated_root,
        )
    }

    pub fn resolve(sources: &[ParsedSource], name: &str) -> Result<Self, AnalyzerError> {
        let name = name.strip_prefix("work.").unwrap_or(name);
        let mut matched = sources
            .iter()
            .flat_map(|source| &source.declarations().configurations)
            .filter(|config| {
                crate::normalize_identifier(&config.name.spelling)
                    == crate::normalize_identifier(name)
            });
        let config = matched.next().ok_or_else(|| {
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
        let mut cells = HashMap::default();
        let mut instances = std::collections::BTreeMap::new();
        for (selector, binding) in &config.rules {
            match (selector, binding) {
                (ConfigSelector::Instance(_), ConfigBinding::Libraries(_)) => {
                    return Err(AnalyzerError::Unsupported(
                        "per-instance configuration liblist".into(),
                    ));
                }
                // An empty list searches the parent cell's library (33.4.1.5).
                (_, ConfigBinding::Libraries(names))
                    if names.is_empty() || names.iter().any(|name| name.value() == "work") => {}
                (_, ConfigBinding::Libraries(_)) => {
                    return Err(AnalyzerError::Unsupported(
                        "configuration liblist outside the work library".into(),
                    ));
                }
                (
                    selector,
                    ConfigBinding::Use {
                        cell: Some(replacement),
                        parameters: None,
                        configuration: false,
                    },
                ) => {
                    let replacement = work_cell(replacement)?;
                    if !library_modules.contains(&replacement) {
                        return Err(AnalyzerError::Unsupported(format!(
                            "configuration binding to a cell other than a module or program: `{replacement}`"
                        )));
                    }
                    match selector {
                        ConfigSelector::Cell(cell) => {
                            let cell = work_cell(cell)?;
                            if cells.insert(cell.clone(), replacement).is_some() {
                                return Err(AnalyzerError::InvalidConfiguration(format!(
                                    "conflicting use clauses for cell `{cell}`"
                                )));
                            }
                        }
                        ConfigSelector::Instance(names) => {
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
                            if path.len() == 1 && replacement != path[0] {
                                return Err(AnalyzerError::Unsupported(
                                    "configuration replacement of the design top itself".into(),
                                ));
                            }
                            if instances.insert(path.clone(), replacement).is_some() {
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
                _ => {
                    return Err(AnalyzerError::Unsupported(
                        "parameter or nested configuration binding".into(),
                    ));
                }
            }
        }
        Ok(Self {
            tops,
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
                let target = plan.cells.get(&name)?;
                crate::source_tree::visible_nested_unit(declarations, &name, instance.tokens)
                    .is_none()
                    .then_some((index, target))
            })
            .collect();
        if replacements.is_empty() {
            return Ok(());
        }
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
