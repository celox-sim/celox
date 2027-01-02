//! Speculative per-object two-state tiered JIT for four-state simulations.
//!
//! Four-state simulations frequently reach a steady state after reset where
//! nearly all state objects hold purely two-state values (`mask == 0`), while
//! a handful of objects (such as uninitialized SRAM words or external X inputs)
//! legitimately retain unknown bits.
//!
//! After a brief warmup period on Tier 1 (full four-state native code), this
//! module samples the live mask planes to partition eligible objects into a
//! known-two-state set `K` and a remaining four-state set `S \ K`, specializes
//! pure RTL units (`eval_comb`, FF transitions, and RTL scheduler callees) on a
//! background compiler thread, inserts minimal out-of-line deoptimization
//! guards (`x !== ToTwoState(x)` -> `SIRTerminator::Error(deopt_status)`) at
//! X-source boundaries, and patches the live instance's dispatch tables in
//! place against the shared state image (zero state copy on promotion or
//! deoptimization).

use std::sync::Arc;

use celox_sir::native_memory::NativeMemoryOp;
use celox_sir::{ExecutionUnit, SIRInstruction};

use crate::SimulatorOptions;
use crate::ir::{LaidOutProgram, RegionedAbsoluteAddr};

pub(crate) mod profile;
pub(crate) mod runtime;
pub(crate) mod specialize;

pub(crate) use runtime::Speculative2sState;

/// Default compiled-scheduler slots / evaluations before profiling live masks.
const DEFAULT_WARMUP_SLOTS: u64 = 200;

/// Default minimum percentage of eligible 4-state objects that must have
/// all-zero masks before spawning a Tier 2 speculative compilation.
const DEFAULT_MIN_RATIO_PCT: usize = 25;

/// Default maximum number of Tier 2 generations before giving up on a
/// continuously oscillating design.
const DEFAULT_MAX_RECOMPILES: u32 = 3;

/// Default cooldown slots after a deoptimization before re-profiling.
const DEFAULT_COOLDOWN_SLOTS: u64 = 500;

/// Runtime configuration for speculative two-state JIT, resolved from
/// environment variables once per backend instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpeculativeConfig {
    pub enabled: bool,
    pub warmup_slots: u64,
    pub explicit_warmup: bool,
    pub min_ratio_pct: usize,
    pub max_recompiles: u32,
    pub cooldown_slots: u64,
    pub explicit_cooldown: bool,
    pub compile_threads: Option<usize>,
    pub report: bool,
}

impl Default for SpeculativeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            warmup_slots: DEFAULT_WARMUP_SLOTS,
            explicit_warmup: false,
            min_ratio_pct: DEFAULT_MIN_RATIO_PCT,
            max_recompiles: DEFAULT_MAX_RECOMPILES,
            cooldown_slots: DEFAULT_COOLDOWN_SLOTS,
            explicit_cooldown: false,
            compile_threads: None,
            report: false,
        }
    }
}

impl SpeculativeConfig {
    #[expect(
        clippy::disallowed_methods,
        reason = "diagnostic/tuning env overrides for speculative 2-state JIT mirror CELOX_PARALLEL_* / CELOX_SETTLE_CHECK"
    )]
    pub(crate) fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S") {
            let trimmed = val.trim().to_ascii_lowercase();
            cfg.enabled = !matches!(trimmed.as_str(), "0" | "false" | "off" | "no");
        }
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S_WARMUP")
            && let Ok(parsed) = val.trim().parse::<u64>()
        {
            cfg.warmup_slots = parsed.max(1);
            cfg.explicit_warmup = true;
        }
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S_MIN_RATIO")
            && let Ok(parsed) = val.trim().parse::<usize>()
        {
            cfg.min_ratio_pct = parsed.min(100);
        }
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S_MAX_RECOMPILES")
            && let Ok(parsed) = val.trim().parse::<u32>()
        {
            cfg.max_recompiles = parsed;
        }
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S_COOLDOWN")
            && let Ok(parsed) = val.trim().parse::<u64>()
        {
            cfg.cooldown_slots = parsed.max(1);
            cfg.explicit_cooldown = true;
        } else if cfg.explicit_warmup {
            // Keep re-specialization responsive when tests configure a short
            // warmup window explicitly.
            cfg.cooldown_slots = cfg.warmup_slots.clamp(4, DEFAULT_COOLDOWN_SLOTS);
            cfg.explicit_cooldown = true;
        }
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S_THREADS")
            && let Ok(parsed) = val.trim().parse::<usize>()
        {
            cfg.compile_threads = Some(parsed.max(1));
        }
        if let Ok(val) = std::env::var("CELOX_SPECULATIVE_2S_REPORT") {
            let trimmed = val.trim().to_ascii_lowercase();
            cfg.report = !matches!(trimmed.as_str(), "" | "0" | "false" | "off" | "no");
        }
        cfg
    }
}

/// Inputs retained on Tier 1 [`super::SharedNativeCode`] so each backend
/// instance can profile live four-state masks and asynchronously compile a
/// specialized Tier 2 bundle without blocking simulation.
pub(crate) struct Speculative2sSource {
    pub program: Arc<LaidOutProgram>,
    pub options: SimulatorOptions,
}

/// Observable telemetry for speculative per-object two-state JIT on one
/// [`super::NativeBackend`] instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speculative2sStats {
    /// Whether speculative Tier 2 code is currently active.
    pub tier2_active: bool,
    /// Number of successful Tier 1 -> Tier 2 promotions.
    pub promotions: u32,
    /// Number of runtime deoptimizations (guard trap or external X write).
    pub deopts: u32,
    /// Number of background Tier 2 compilations started.
    pub compiles_started: u32,
    /// Number of objects specialized as known two-state in the last build.
    pub known_2s_objects: usize,
    /// Total eligible four-state objects considered in the last profile.
    pub eligible_4s_objects: usize,
    /// Number of distinct objects quarantined after deoptimization.
    pub quarantined_objects: usize,
    /// Number of deopt guard sites emitted in the last Tier 2 build.
    pub guard_sites: usize,
    /// Number of Tier 2 units compiled as pure two-state (`four_state = false`).
    pub pure_2s_units: usize,
    /// Number of Tier 2 units compiled as mixed four-state/two-state.
    pub mixed_units: usize,
    /// Wall-clock duration (milliseconds) of the last Tier 2 background build.
    pub last_compile_ms: u64,
}

/// Whether `unit` is a pure RTL execution unit eligible for speculative
/// two-state specialization (no comb captures, function calls, or external
/// DPI/host calls). `RuntimeEvent` (`$display`/`$finish`/assertions) is
/// permitted because rollback verification forbids any `RuntimeEvent` before
/// a deoptimization guard.
pub(crate) fn is_pure_rtl_unit(unit: &ExecutionUnit<RegionedAbsoluteAddr>) -> bool {
    unit.blocks.values().all(|block| {
        block.instructions.iter().all(|inst| match inst {
            SIRInstruction::CombCaptureEvent { .. }
            | SIRInstruction::CombCaptureEnableIfChanged { .. }
            | SIRInstruction::Call { .. } => false,
            SIRInstruction::ExternCall { func, .. } => NativeMemoryOp::decode(*func).is_some(),
            _ => true,
        })
    })
}

/// Whether a `scheduler_callee` role string identifies a combinational settle
/// or partial-cone RTL body.
pub(crate) fn is_comb_callee_role(role: &str) -> bool {
    role == "settle" || role == "partial cone" || role.starts_with("settle group ")
}

/// Whether a `scheduler_callee` role string identifies an RTL settle or FF
/// domain body (as opposed to a process kernel, wait check, or NBA helper).
pub(crate) fn is_rtl_callee_role(role: &str) -> bool {
    is_comb_callee_role(role) || role.starts_with("domain ")
}

/// Whether a Tier 1 native build should attach [`Speculative2sSource`].
pub(crate) fn supports_speculative_2s(
    program: &LaidOutProgram,
    options: &SimulatorOptions,
) -> bool {
    // Phase 3 covers sequential 4-state native/tiered execution without forces
    // or codegen trace capture. Parallel lane deopt barriers are Phase 4.
    options.four_state
        && program.layout().four_state
        && matches!(options.native_pgo, crate::NativePgoMode::Auto)
        && !program.layout().settle.as_ref().is_some_and(|s| s.profile)
        && !options.x86_options.baseline
        && !options.trace.native
        && !options.trace.mir
        && !options.native_force_support
        && options.signal_access.force_signals.is_empty()
        && options.optimize_options.parallel_lanes() <= 1
}
