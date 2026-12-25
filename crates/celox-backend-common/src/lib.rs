//! Target-independent building blocks shared by native machine-code backends.

pub mod regalloc;

pub mod cranelift_options;

/// Target CPU instruction-set profile for native machine-code generation.
///
/// Selecting a portable profile lets CI runner pools with heterogeneous CPU
/// generations share compiled native images and build-cache entries without
/// silent cache misses or illegal-instruction faults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum NativeTargetCpu {
    /// Use every ISA extension and OS state-base optimization supported by the
    /// current host (default).
    #[default]
    Native,
    /// Baseline target ISA (`x86-64` SSE2 + `R15` state base on x86-64,
    /// baseline ARMv8-A on AArch64). Runnable on any host of the same
    /// architecture regardless of CPU generation or kernel FSGSBASE support.
    Portable,
    /// x86-64-v3 ISA (`BMI1`, `BMI2`, `AVX`, `POPCNT`) with portable `R15`
    /// state base (no Linux FSGSBASE requirement). Runnable on Haswell+ /
    /// Zen+ x86-64 hosts; behaves like [`Self::Portable`] on AArch64.
    X86_64V3,
}

impl NativeTargetCpu {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Portable => "portable",
            Self::X86_64V3 => "x86-64-v3",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "native" => Some(Self::Native),
            "portable" | "baseline" | "x86-64" => Some(Self::Portable),
            "x86-64-v3" | "x86_64_v3" => Some(Self::X86_64V3),
            _ => None,
        }
    }
}

impl std::fmt::Display for NativeTargetCpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
