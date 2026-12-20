//! Compiler-only continuation data. Neither runtime metadata nor saved
//! images need to describe a previous tier.
use crate::HashMap;
use crate::ir::AbsoluteAddr;
use celox_frontend_core::direct::Plan;
use celox_frontend_veryl::direct::{
    BoundInstance, InstanceBindings, LoopFrame, NativeBlock, ResumeId,
};

pub(crate) trait Compilation {
    fn start(
        &mut self,
        plan: Box<Plan>,
        instances: Vec<InstanceBindings>,
        warnings: Vec<crate::CompilationWarning>,
    ) -> bool;
    fn bindings(&mut self) -> &mut Bindings;
}

#[derive(Default)]
pub(crate) struct Bindings {
    pub instances: Vec<BoundInstance>,
    pub blocks: Vec<NativeBlock>,
    pub processes: Vec<HashMap<ResumeId, Wait>>,
}

pub(crate) struct Wait {
    pub request: usize,
    pub clock: AbsoluteAddr,
    pub reset: Option<AbsoluteAddr>,
    pub frames: Vec<(LoopFrame, Frame)>,
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub current: AbsoluteAddr,
    pub limit: AbsoluteAddr,
    pub singleton: AbsoluteAddr,
    pub remaining: AbsoluteAddr,
}
