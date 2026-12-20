//! The direct compiler owns the identities of running Veryl testbenches.
//! Carry its control tree through semantic lowering. No scheduled traversal
//! assigns a second process number or a second resume label to a wait.

use super::LoopFrame;
use crate::SourceVarId;
use celox_design::InstanceId;
use veryl_analyzer::ir::VarId;

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct InitialId(pub usize);

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct ResumeId(pub u16);

/// An index into the analyzer's statement list, including inline expansions.
/// Each visit to a helper owns a separate subtree.
pub(crate) struct StatementBinding {
    pub source: usize,
    pub children: Vec<Vec<StatementBinding>>,
    pub resume_pc: Option<usize>,
    pub frame: Option<LoopFrame>,
    pub folded: Option<u64>,
}

pub(crate) struct InitialBlock {
    pub(crate) source: usize,
    pub(crate) statements: Vec<StatementBinding>,
}

#[derive(Copy, Clone, Debug)]
pub struct Entry {
    pub owner: InstanceId,
    pub id: InitialId,
}

pub struct InstanceBindings {
    pub(crate) path: crate::InstancePath,
    pub(crate) indexed: bool,
    pub(crate) declarations: Vec<(VarId, SourceVarId)>,
    pub(crate) children: Vec<InstanceId>,
    pub(crate) blocks: Vec<InitialBlock>,
}

pub struct NativeBlock {
    pub entry: Entry,
    /// Indexed by the semantic statement's site, not a new resume ID.
    pub waits: crate::HashMap<usize, ResumeId>,
    pub loops: crate::HashMap<usize, LoopFrame>,
}

pub struct BoundInstance {
    pub(crate) path: crate::InstancePath,
    pub(crate) indexed: bool,
    pub(crate) declarations: Vec<(VarId, SourceVarId)>,
    pub(crate) children: Vec<InstanceId>,
    pub(crate) blocks: Vec<BoundBlock>,
}

impl BoundInstance {
    pub fn declarations(&self) -> impl Iterator<Item = SourceVarId> + '_ {
        self.declarations.iter().map(|&(_, source)| source)
    }
}

/// The entry and suspension labels from a bound direct callable.
/// A PC names an instruction in that callable, not a native statement.
pub struct Dispatch {
    pub id: InitialId,
    pub resume: crate::HashMap<usize, ResumeId>,
}

pub(crate) struct BoundBlock {
    pub dispatch: Dispatch,
    pub initial: InitialBlock,
}

impl InstanceBindings {
    /// Take the process indices and dispatch tables of the *bound* direct
    /// kernels. Each callable is attached to its source block in the same
    /// hierarchical order that produced the plan.
    pub fn bind(
        instances: Vec<Self>,
        mut kernels: impl Iterator<Item = Dispatch>,
    ) -> Vec<BoundInstance> {
        let bound = instances
            .into_iter()
            .map(|instance| {
                let blocks = instance
                    .blocks
                    .into_iter()
                    .map(|initial| BoundBlock {
                        dispatch: kernels.next().expect("direct callable missing its kernel"),
                        initial,
                    })
                    .collect();
                BoundInstance {
                    path: instance.path,
                    indexed: instance.indexed,
                    declarations: instance.declarations,
                    children: instance.children,
                    blocks,
                }
            })
            .collect();
        assert!(kernels.next().is_none());
        bound
    }
}
