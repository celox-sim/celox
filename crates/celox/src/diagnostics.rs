/// Diagnostics owned by the simulator facade and runtime.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeDiagnostics {
    pub phase_timing: bool,
    pub optimizer_timing: bool,
    pub tick_timing_every: Option<u64>,
    pub testbench_progress_every: Option<u64>,
    pub address_map_filter: Option<String>,
    /// A file to which the SystemVerilog frontend appends the recursive call
    /// cycles of each module it lowers (`CELOX_SV_RECURSION_REPORT`).
    pub sv_recursion_report: Option<std::path::PathBuf>,
    /// Lower every SystemVerilog subroutine that can be into a SIR function
    /// unit and call it instead of inlining it (`CELOX_SV_FORCE_OUT_OF_LINE`),
    /// a test switch that changes the generated code, not the behavior.
    pub sv_force_out_of_line: bool,
    /// A file to which the SystemVerilog frontend appends the next-state
    /// form report of each module's `always_ff` processes
    /// (`CELOX_SV_FF_NEXT_STATE_REPORT`), a diagnostic that leaves the
    /// simulated behavior unchanged.
    pub sv_ff_next_state_report: Option<std::path::PathBuf>,
    /// A file to which the SystemVerilog frontend reports the functions that
    /// constant evaluation uses and its scan of constant calls did not find
    /// (`CELOX_SV_CONSTANT_CALL_CHECK`). A cross-check of the scan: all
    /// functions are lowered for constant evaluation, as without the scan,
    /// and a call it would have missed is reported instead of stopping with
    /// an internal error.
    pub sv_constant_call_check: Option<std::path::PathBuf>,
    /// Which tier runs the function units of a native image that compile at
    /// their first call (`CELOX_UNIT_TIER`), a test switch that leaves the
    /// simulated behavior unchanged.
    pub function_unit_tier: FunctionUnitTier,
}

/// Which tier runs a call of a function unit of a native image that
/// compiles at its first call. Each gives the same simulation; the tiers
/// switch only at calls, and a suspended call may resume in the other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FunctionUnitTier {
    /// Its native code once compiled; the interpreter, on the image's state
    /// and call stack, until then. A call never waits for a compile.
    #[default]
    Tiered,
    /// Its native code, which the first call waits for
    /// (`CELOX_UNIT_TIER=native`).
    Native,
    /// The interpreter: no unit is compiled (`CELOX_UNIT_TIER=interpret`).
    Interpret,
    /// The native code or the interpreter, chosen at each call from the
    /// seed and the number of calls before it, waiting for the code when
    /// that is chosen (`CELOX_UNIT_TIER=mixed:<seed>`): a test of the
    /// switches between the tiers.
    Mixed(u64),
    /// The native code of unit `i` when bit `i` of the mask is set, which
    /// the first call waits for, and the interpreter for the other units
    /// (`CELOX_UNIT_TIER=split:<mask>`): a test of calls between the tiers.
    Split(u64),
}

impl FunctionUnitTier {
    /// The tier `CELOX_UNIT_TIER` names: `tiered`, `native`, `interpret`,
    /// `mixed:<seed>` or `split:<mask>`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "tiered" => Some(Self::Tiered),
            "native" => Some(Self::Native),
            "interpret" => Some(Self::Interpret),
            _ => {
                if let Some(seed) = value.strip_prefix("mixed:") {
                    seed.parse().ok().map(Self::Mixed)
                } else {
                    let mask = value.strip_prefix("split:")?;
                    mask.parse().ok().map(Self::Split)
                }
            }
        }
    }
}

#[cfg(feature = "host-runtime")]
mod host {
    use super::RuntimeDiagnostics;
    use crate::HashMap;
    use std::ffi::{OsStr, OsString};

    /// Complete explicit diagnostics configuration for a simulator build.
    ///
    /// Library code does not install a `tracing` subscriber. Applications that
    /// want diagnostic events must install and configure one at their boundary.
    #[derive(Debug, Clone, Default)]
    pub struct DiagnosticsOptions {
        pub runtime: RuntimeDiagnostics,
        pub sir: crate::optimizer::SirDiagnostics,
        pub cranelift: crate::backend::CraneliftDiagnostics,
        #[cfg(any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        ))]
        pub native: crate::backend::NativeDiagnostics,
        #[cfg(any(
            target_arch = "x86_64",
            feature = "arm64-codegen",
            target_arch = "aarch64"
        ))]
        pub native_tick_loop: Option<bool>,
    }

    impl DiagnosticsOptions {
        /// The builder and the CLI image cache must agree on this experimental switch.
        #[doc(hidden)]
        #[allow(clippy::disallowed_methods)]
        pub fn native_word_pack_from_env() -> bool {
            std::env::var_os("CELOX_NATIVE_WORD_PACK").is_some_and(|value| value != "0")
        }

        /// Read legacy `CELOX_*` switches once at the application boundary.
        ///
        /// Prefer constructing this type explicitly in reusable library code. This
        /// adapter exists for applications that retain the legacy environment-based
        /// workflow.
        #[allow(clippy::disallowed_methods)]
        pub fn from_env() -> Self {
            Self::from_env_iter(std::env::vars_os())
        }

        /// The builder and the CLI image cache must agree on this experimental switch.
        #[doc(hidden)]
        #[allow(clippy::disallowed_methods)]
        pub fn native_bit_pack_from_env() -> bool {
            std::env::var_os("CELOX_NATIVE_BIT_PACK").is_some_and(|value| value != "0")
        }

        /// Parse diagnostics from an environment-like iterator without mutating
        /// process-global state.
        pub fn from_env_iter<K, V>(variables: impl IntoIterator<Item = (K, V)>) -> Self
        where
            K: Into<OsString>,
            V: Into<OsString>,
        {
            let variables = variables
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect::<HashMap<_, _>>();
            let enabled = |name: &str| {
                variables
                    .get(OsStr::new(name))
                    .is_some_and(|value| value != "0")
            };
            let unsigned = |name: &str| {
                variables
                    .get(OsStr::new(name))
                    .and_then(|value| value.to_str())
                    .and_then(|value| value.parse::<u64>().ok())
            };
            let usize_value =
                |name: &str| unsigned(name).and_then(|value| usize::try_from(value).ok());
            let string = |name: &str| {
                variables
                    .get(OsStr::new(name))
                    .map(|value| value.to_string_lossy().into_owned())
            };

            let phase_timing = enabled("CELOX_PHASE_TIMING");
            let pass_timing = enabled("CELOX_PASS_TIMING");
            let runtime = RuntimeDiagnostics {
                phase_timing,
                optimizer_timing: enabled("CELOX_OPT_TIMING"),
                tick_timing_every: unsigned("CELOX_TICK_TIMING"),
                testbench_progress_every: unsigned("CELOX_TESTBENCH_PROGRESS"),
                address_map_filter: enabled("CELOX_ADDR_MAP_DUMP")
                    .then(|| string("CELOX_ADDR_MAP_FILTER").unwrap_or_default()),
                sv_recursion_report: variables
                    .get(OsStr::new("CELOX_SV_RECURSION_REPORT"))
                    .map(std::path::PathBuf::from),
                sv_force_out_of_line: enabled("CELOX_SV_FORCE_OUT_OF_LINE"),
                sv_ff_next_state_report: variables
                    .get(OsStr::new("CELOX_SV_FF_NEXT_STATE_REPORT"))
                    .map(std::path::PathBuf::from),
                sv_constant_call_check: variables
                    .get(OsStr::new("CELOX_SV_CONSTANT_CALL_CHECK"))
                    .map(std::path::PathBuf::from),
                function_unit_tier: string("CELOX_UNIT_TIER")
                    .and_then(|value| super::FunctionUnitTier::parse(&value))
                    .unwrap_or_default(),
            };
            let sir = crate::optimizer::SirDiagnostics {
                pass_timing,
                branchify_stats: enabled("CELOX_BRANCHIFY_STATS"),
                mux_chain_stats: enabled("CELOX_MUX_CHAIN_STATS"),
                verify_boundaries: enabled("CELOX_SIR_VERIFY"),
                verify_passes: enabled("CELOX_SIR_VERIFY_PASSES"),
                branchify_verify: enabled("CELOX_BRANCHIFY_VERIFY"),
                branchify_trace_reg: usize_value("CELOX_BRANCHIFY_TRACE_REG"),
                effect_case_dispatch: enabled("CELOX_EFFECT_CASE_DISPATCH"),
            };
            let cranelift = crate::backend::CraneliftDiagnostics { pass_timing };
            #[cfg(any(
                target_arch = "x86_64",
                feature = "arm64-codegen",
                target_arch = "aarch64"
            ))]
            let (native, native_tick_loop) = {
                let native_tick_loop = variables
                    .get(OsStr::new("CELOX_NATIVE_TICK_LOOP"))
                    .map(|value| value != "0");
                let dump = usize_value("CELOX_NATIVE_DUMP_BLOCK").map(|block| {
                    crate::backend::NativeDumpOptions {
                        block,
                        label: string("CELOX_NATIVE_DUMP_LABEL"),
                        stage: string("CELOX_NATIVE_DUMP_STAGE"),
                        dump_sir: variables
                            .get(OsStr::new("CELOX_NATIVE_DUMP_SIR"))
                            .is_none_or(|value| value != "0"),
                        mir_limit: usize_value("CELOX_NATIVE_DUMP_MIR_LIMIT").unwrap_or(64),
                    }
                });
                let native = crate::backend::NativeDiagnostics {
                    phase_timing,
                    regalloc_timing: enabled("CELOX_REGALLOC_TIMING"),
                    regalloc_stats: enabled("CELOX_REGALLOC_STATS"),
                    mir_stats: enabled("CELOX_MIR_STATS"),
                    mir_block_stats: enabled("CELOX_MIR_BLOCK_STATS"),
                    verify_sir: enabled("CELOX_SIR_VERIFY"),
                    verify_mir: enabled("CELOX_MIR_VERIFY"),
                    verify_mir_passes: enabled("CELOX_MIR_VERIFY_PASSES"),
                    verify_regalloc: enabled("CELOX_REGALLOC_VERIFY"),
                    isel_trace_regs: string("CELOX_ISEL_TRACE_REGS")
                        .or_else(|| string("CELOX_ISEL_TRACE_REG"))
                        .into_iter()
                        .flat_map(|value| {
                            value
                                .split(',')
                                .filter_map(|part| part.trim().parse::<usize>().ok())
                                .collect::<Vec<_>>()
                        })
                        .collect(),
                    dump,
                    perf_map: enabled("CELOX_PERF_MAP"),
                };
                (native, native_tick_loop)
            };
            Self {
                runtime,
                sir,
                cranelift,
                #[cfg(any(
                    target_arch = "x86_64",
                    feature = "arm64-codegen",
                    target_arch = "aarch64"
                ))]
                native,
                #[cfg(any(
                    target_arch = "x86_64",
                    feature = "arm64-codegen",
                    target_arch = "aarch64"
                ))]
                native_tick_loop,
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::DiagnosticsOptions;

        #[test]
        fn parses_supplied_environment_without_global_mutation() {
            let options = DiagnosticsOptions::from_env_iter([
                ("CELOX_PASS_TIMING", "1"),
                ("CELOX_BRANCHIFY_TRACE_REG", "42"),
                ("CELOX_TICK_TIMING", "100"),
                ("CELOX_REGALLOC_VERIFY", "1"),
                ("CELOX_SV_RECURSION_REPORT", "/tmp/recursion.txt"),
                ("CELOX_SV_FORCE_OUT_OF_LINE", "1"),
                ("CELOX_SV_CONSTANT_CALL_CHECK", "/tmp/constant-calls.tsv"),
            ]);
            assert!(options.runtime.sv_force_out_of_line);
            assert!(options.sir.pass_timing);
            assert_eq!(
                options.runtime.sv_recursion_report.as_deref(),
                Some(std::path::Path::new("/tmp/recursion.txt"))
            );
            assert_eq!(
                options.runtime.sv_constant_call_check.as_deref(),
                Some(std::path::Path::new("/tmp/constant-calls.tsv"))
            );
            assert_eq!(options.sir.branchify_trace_reg, Some(42));
            assert_eq!(options.runtime.tick_timing_every, Some(100));
            #[cfg(any(
                target_arch = "x86_64",
                feature = "arm64-codegen",
                target_arch = "aarch64"
            ))]
            assert!(options.native.verify_regalloc);
        }

        #[test]
        fn zero_disables_flags_and_invalid_intervals_are_ignored() {
            let options = DiagnosticsOptions::from_env_iter([
                ("CELOX_PASS_TIMING", "0"),
                ("CELOX_TICK_TIMING", "not-a-number"),
            ]);
            assert!(!options.sir.pass_timing);
            assert_eq!(options.runtime.tick_timing_every, None);
        }
    }
}

#[cfg(feature = "host-runtime")]
pub use host::DiagnosticsOptions;
