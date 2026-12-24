//! Native module scopes cached for repeated hierarchy specialization.

use super::*;

#[derive(Clone, Default)]
pub(crate) struct ModuleIndex {
    names: Vec<String>,
    locations: HashMap<String, Vec<SyntaxTree>>,
    pub interfaces: ModuleInterfaces,
}

impl ModuleIndex {
    pub(crate) fn new(tree: &SyntaxTree) -> Result<Self, AnalyzerError> {
        Self::build(tree, None)
    }

    pub(crate) fn from_declarations(
        tree: &SyntaxTree,
        declarations: &celox_sv_syntax::Declarations,
    ) -> Result<Self, AnalyzerError> {
        Self::build(tree, Some(declarations))
    }

    fn build(
        tree: &SyntaxTree,
        declarations: Option<&celox_sv_syntax::Declarations>,
    ) -> Result<Self, AnalyzerError> {
        let mut index = Self::default();
        let mut ansi = Vec::new();
        let time_scopes = timescales::time_only_modules(tree.declarations())?;
        for handle in tree.root_scopes()? {
            let scoped = tree.scoped(handle)?;
            let unit = scoped.root_unit()?;
            if !unit.kind.is_module_like()
                || time_scopes.contains(&unit.tokens.start)
                || unit.port_style == celox_sv_syntax::PortStyle::Wildcard
            {
                continue;
            }
            let name = scoped.root_name()?;
            index.names.push(name.clone());
            ansi.push(unit.port_style == celox_sv_syntax::PortStyle::Ansi);
            index
                .locations
                .entry(name.clone())
                .or_default()
                .push(scoped.clone());
            if declarations.is_none() && unit.port_style == celox_sv_syntax::PortStyle::Ansi {
                index.interfaces.insert(
                    name,
                    module_interface_from_scope(&AnalysisContext::unspecialized(&scoped))?,
                );
            }
        }
        if let Some(declarations) = declarations {
            use celox_sv_syntax::{PortKind, PortStyle};
            let units = declarations
                .all_units()
                .filter(|unit| {
                    unit.kind.is_module_like()
                        && !time_scopes.contains(&unit.tokens.start)
                        && !unit.external
                        && unit.port_style != PortStyle::Wildcard
                })
                .collect::<Vec<_>>();
            if units.len() != index.names.len()
                || units
                    .iter()
                    .zip(index.names.iter().zip(&ansi))
                    .any(|(unit, (name, ansi))| {
                        normalize_identifier(&unit.name.spelling) != *name
                            || (unit.port_style == PortStyle::Ansi) != *ansi
                    })
            {
                return Err(AnalyzerError::Parse(
                    "native declaration index disagrees with the validated module bodies".into(),
                ));
            }
            index.names = units
                .iter()
                .map(|unit| normalize_identifier(&unit.name.spelling))
                .collect();
            for unit in units {
                if unit.port_style != PortStyle::Ansi {
                    continue;
                }
                let ports = unit
                    .ports
                    .iter()
                    .filter_map(|port| match &port.kind {
                        PortKind::Named(name) | PortKind::Explicit { name, .. } => {
                            Some(normalize_identifier(&name.spelling))
                        }
                        _ => None,
                    })
                    .collect();
                let parameters = unit
                    .overridable_parameters()
                    // Preserve the legacy positional binding contract for body
                    // type parameters during this syntax-only source_tree.
                    .filter(|parameter| {
                        unit.parameters.is_some()
                            || matches!(
                                parameter.kind,
                                celox_sv_syntax::ParameterKind::Value { .. }
                            )
                    })
                    .map(|parameter| normalize_identifier(&parameter.name.spelling))
                    .collect();
                index.interfaces.insert(
                    normalize_identifier(&unit.name.spelling),
                    ModuleInterface { ports, parameters },
                );
            }
        }
        Ok(index)
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub(crate) fn scopes(&self, name: &str) -> &[SyntaxTree] {
        self.locations
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}
