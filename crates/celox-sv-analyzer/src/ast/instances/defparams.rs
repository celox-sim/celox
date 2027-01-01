//! Resolve one instance of a downward defparam at a time (23.10.1).
//! Generated scopes belong to the module that elaborates them. Only that
//! module, after its own overrides, knows which instances and indices exist.
use super::*;

type Component = (String, Option<i128>);

/// The unresolved suffix of a defparam and the element of its current
/// instance array, if any. The index stays separate from the spelling of
/// escaped identifiers, which can themselves contain brackets.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DefparamTarget {
    path: Vec<Component>,
    pub element: Option<i128>,
    pub position: usize,
}

/// Visibility, override precedence and assignments still to deliver.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defparams {
    pub(super) unnamed_scope_len: usize,
    pub(in crate::ast) forwarded: Vec<(DefparamTarget, crate::ir::ParameterOverride)>,
    pub(in crate::ast) local: Vec<(String, usize)>,
    pub(in crate::ast) configured: Option<Vec<String>>,
}

impl Defparams {
    /// Byte length through the innermost unnamed generate block that
    /// encloses the instance. Its scope is private to that block (27.6).
    pub fn unnamed_scope_len(&self) -> usize {
        self.unnamed_scope_len
    }

    pub fn forwarded(&self) -> &[(DefparamTarget, crate::ir::ParameterOverride)] {
        &self.forwarded
    }

    /// A later local defparam wins (23.10.1). Configuration bindings take
    /// precedence even when restoring a default or resetting all (33.4.3).
    pub fn accepts(&self, name: &str, position: usize) -> bool {
        !self
            .configured
            .as_ref()
            .is_some_and(|names| names.is_empty() || names.iter().any(|n| n == name))
            && !self
                .local
                .iter()
                .any(|(n, site)| n == name && *site > position)
    }
}

impl DefparamTarget {
    pub fn reached(&self) -> bool {
        self.path.is_empty()
    }

    /// Continue from the next module's root. The first component has
    /// already been resolved, so there is no search of enclosing scopes.
    pub fn descend(
        &self,
        instances: &[crate::ir::Instance],
    ) -> Result<(usize, Self), AnalyzerError> {
        Self::find(
            "",
            &self.path,
            self.position,
            instances
                .iter()
                .map(|i| (i.name(), i.array_range(), i.defparams())),
        )?
        .ok_or_else(|| {
            AnalyzerError::InvalidDefparam(format!(
                "the path `{}` names no module instance",
                generate::scoped_instance_name("", &self.path)
            ))
        })
    }

    /// Layout discovery follows only paths to one DPI declaration. A path
    /// into an omitted subtree is validated by ordinary elaboration.
    pub(in crate::ast) fn descend_in_scope(
        &self,
        instances: &[Instance],
    ) -> Converted<Option<(usize, Self)>> {
        Self::find(
            "",
            &self.path,
            self.position,
            instances
                .iter()
                .map(|i| (i.name(), i.array_range(), i.defparams.as_deref())),
        )
    }

    pub(super) fn find<'a>(
        scope: &str,
        path: &[Component],
        position: usize,
        instances: impl Iterator<Item = (&'a str, Option<(i128, i128)>, Option<&'a Defparams>)> + Clone,
    ) -> Converted<Option<(usize, Self)>> {
        for length in (1..=path.len()).rev() {
            // Any index on the last component selects an instance array
            // element. Earlier indices belong to generate blocks.
            let mut prefix = path[..length].to_vec();
            let element = prefix[length - 1].1.take();
            let name = generate::scoped_instance_name(scope, &prefix);
            let Some((index, (_, range, bindings))) = instances
                .clone()
                .enumerate()
                .find(|(_, (n, ..))| *n == name)
            else {
                continue;
            };
            // The implicit genblk name is for external interfaces only.
            // A reference from within the block has the unnamed prefix
            // in its lexical scope, not in the written path (23.6, 27.6).
            if bindings.is_some_and(|b| b.unnamed_scope_len > scope.len()) {
                return Err(AnalyzerError::InvalidDefparam(format!(
                    "the path to `{name}` names an unnamed generate block"
                )));
            }
            match (element, range) {
                (Some(i), Some((a, b))) if i < a.min(b) || i > a.max(b) => {
                    return Err(AnalyzerError::InvalidDefparam(format!(
                        "index {i} outside instance array `{name}[{a}:{b}]`"
                    )));
                }
                (None, Some(_)) => {
                    return Err(AnalyzerError::InvalidDefparam(format!(
                        "defparam of instance array `{name}` requires an index"
                    )));
                }
                (Some(_), None) => {
                    return Err(AnalyzerError::InvalidDefparam(format!(
                        "indexed name `{name}` names no module instance of an array"
                    )));
                }
                _ => {}
            }
            return Ok(Some((
                index,
                Self {
                    path: path[length..].to_vec(),
                    element,
                    position,
                },
            )));
        }
        Ok(None)
    }
}
