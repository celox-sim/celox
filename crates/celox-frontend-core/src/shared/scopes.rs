//! Resolve the instance of a copied subroutine independently of its caller.

use crate::{HashMap, HashSet, InstancePath};
use celox_design::InstanceId;

pub(crate) fn elaborated_scope_name(
    root_name: &str,
    path: &InstancePath,
    expanded: &HashMap<InstancePath, InstanceId>,
    indexed_instances: &HashSet<InstanceId>,
) -> String {
    let mut prefix = Vec::with_capacity(path.0.len());
    let segments = path
        .0
        .iter()
        .map(|(name, index)| {
            prefix.push((name.clone(), *index));
            let indexed = expanded
                .get(&InstancePath(prefix.clone()))
                .is_some_and(|id| indexed_instances.contains(id));
            if indexed {
                InstancePath::element_name(name, *index)
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>();
    if root_name.is_empty() {
        // Names begin at a top-level module, not at the hidden root that
        // holds several of them (IEEE 1800-2023 23.3.1).
        segments.join(".")
    } else if segments.is_empty() {
        root_name.to_string()
    } else {
        format!("{root_name}.{}", segments.join("."))
    }
}

/// Names the homes of sites ([`celox_design::SiteHome`]) as `%m` prints
/// them: the instance a copied subroutine belongs to, not the one whose
/// code runs it.
pub(crate) struct HomeNames<'a> {
    root_name: &'a str,
    expanded: &'a HashMap<InstancePath, InstanceId>,
    indexed_instances: &'a HashSet<InstanceId>,
    homes: &'a celox_design::SiteHomes,
    ports: HashMap<(&'a [(String, usize)], &'a str), &'a (Vec<(String, usize)>, String)>,
}

impl<'a> HomeNames<'a> {
    pub(crate) fn new(
        root_name: &'a str,
        expanded: &'a HashMap<InstancePath, InstanceId>,
        indexed_instances: &'a HashSet<InstanceId>,
        homes: &'a celox_design::SiteHomes,
    ) -> Self {
        let ports = homes
            .ports
            .iter()
            .map(|((path, port), actual)| ((path.as_slice(), port.as_str()), actual))
            .collect();
        Self {
            root_name,
            expanded,
            indexed_instances,
            homes,
            ports,
        }
    }

    /// The name of module instance `path` and, within it, of interface
    /// instance `within` (empty for none).
    fn name(&self, path: Vec<(String, usize)>, within: &str) -> String {
        let name = elaborated_scope_name(
            self.root_name,
            &InstancePath(path),
            self.expanded,
            self.indexed_instances,
        );
        match (name.is_empty(), within.is_empty()) {
            (_, true) => name,
            (true, false) => within.to_owned(),
            (false, false) => format!("{name}.{within}"),
        }
    }

    fn instance(&self, id: u32) -> Option<String> {
        let (path, within) = self
            .homes
            .instances
            .get(usize::try_from(id.checked_sub(1)?).ok()?)?;
        Some(self.name(path.clone(), within))
    }

    /// The name of `home` for a site that module instance `holder` holds.
    pub(crate) fn resolve(
        &self,
        holder: &InstancePath,
        home: &celox_design::SiteHome,
    ) -> Option<String> {
        match home {
            celox_design::SiteHome::Path { up, down, within } => {
                let kept = match up {
                    Some(up) => holder.0.len().checked_sub(usize::try_from(*up).ok()?)?,
                    None => 0,
                };
                let mut path = holder.0[..kept].to_vec();
                path.extend(down.iter().cloned());
                let within = within.as_deref().unwrap_or("");
                // An interface port names the instance connected to it.
                match self.ports.get(&(path.as_slice(), within)) {
                    Some((actual, handle)) => Some(self.name(actual.clone(), handle)),
                    None => Some(self.name(path, within)),
                }
            }
            celox_design::SiteHome::Instance(id) => self.instance(*id),
        }
    }
}

pub(crate) fn bind_scope<A>(site: &mut celox_design::HostRequestSite<A>, name: String) {
    site.scope = match site.scope.take() {
        Some(celox_design::FormatScope::Absolute(name)) => {
            Some(celox_design::FormatScope::Absolute(name))
        }
        Some(celox_design::FormatScope::Relative(path)) if !path.is_empty() => Some(
            celox_design::FormatScope::Absolute(format!("{name}.{path}")),
        ),
        _ => Some(celox_design::FormatScope::Absolute(name)),
    };
}
