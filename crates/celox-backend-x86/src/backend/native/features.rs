//! Host x86-64 feature facts shared by MIR optimization, allocation, and emission.

/// Machine encoding selected for register-register shifts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(crate) enum VariableShiftEncoding {
    /// BMI2 three-operand shifts accept the count in any general-purpose register.
    Bmi2,
    /// Baseline x86-64 shifts require the count in CL (the low byte of RCX).
    LegacyCl,
}

/// State/arena base selected for one native function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(crate) enum StateBaseStrategy {
    /// Reserve RBP and use ordinary base+displacement addressing (no REX.B).
    Rbp,
    /// Borrow the FS base while generated code is running.
    #[cfg_attr(
        not(any(test, feature = "serde")),
        expect(
            dead_code,
            reason = "retained for image compatibility and emitter tests"
        )
    )]
    Fs,
    /// Borrow the GS base while generated code is running.
    #[cfg_attr(
        not(any(test, feature = "serde")),
        expect(
            dead_code,
            reason = "retained for emitter tests and image compatibility"
        )
    )]
    Gs,
    /// Borrow the GS base and cache the same state pointer in callee-saved RBP.
    ///
    /// Direct loads, stores, and arena accesses use compact `[rbp + disp]`
    /// addressing (avoiding non-zero segment AGU latency and `65`/SIB byte
    /// overhead), while flag compares (`cmp [mem], 0`), flag RMW updates
    /// (`or`/`and [mem]`), and indexed state operands stay on `gs:` to avoid
    /// Zen 5 memory-disambiguation redirects on dense flag bytes and 3-operand
    /// indexed AGUs.
    #[cfg_attr(
        not(any(
            all(target_os = "linux", target_arch = "x86_64"),
            test,
            feature = "serde"
        )),
        expect(
            dead_code,
            reason = "constructed by Linux x86-64 target detection and emitter tests"
        )
    )]
    RbpGs,
}

impl StateBaseStrategy {
    /// Whether this strategy reserves `RBP` to hold the simulation state base.
    pub(crate) const fn uses_rbp_base(self) -> bool {
        matches!(self, Self::Rbp | Self::RbpGs)
    }

    /// Whether this strategy borrows `FS.base` or `GS.base` across execution.
    pub(crate) const fn uses_segment_base(self) -> bool {
        matches!(self, Self::Fs | Self::Gs | Self::RbpGs)
    }
}

/// Immutable target facts captured once when an MIR function is created.
///
/// Register constraints and emission must consult the same value: allocating a
/// free shift-count operand and later emitting a CL shift would be a silent
/// miscompile, while constraining BMI2 shifts to RCX creates unnecessary Perm
/// boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub(crate) struct X86Features {
    bmi1: bool,
    bmi2: bool,
    avx: bool,
    popcnt: bool,
    state_base: StateBaseStrategy,
}

impl X86Features {
    pub(crate) fn detect() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let bmi1 = std::arch::is_x86_feature_detected!("bmi1");
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let bmi1 = false;
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let bmi2 = std::arch::is_x86_feature_detected!("bmi2");
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let bmi2 = false;
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let avx = std::arch::is_x86_feature_detected!("avx");
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let avx = false;
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let popcnt = std::arch::is_x86_feature_detected!("popcnt");
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let popcnt = false;

        Self {
            bmi1,
            bmi2,
            avx,
            popcnt,
            state_base: detect_state_base_strategy(),
        }
    }

    pub(crate) fn for_target_cpu(target_cpu: crate::NativeTargetCpu) -> Self {
        match target_cpu {
            crate::NativeTargetCpu::Native => Self::detect(),
            crate::NativeTargetCpu::Portable => Self {
                bmi1: false,
                bmi2: false,
                avx: false,
                popcnt: false,
                state_base: StateBaseStrategy::Rbp,
            },
            crate::NativeTargetCpu::X86_64V3 => Self {
                bmi1: true,
                bmi2: true,
                avx: true,
                popcnt: true,
                state_base: StateBaseStrategy::Rbp,
            },
        }
    }

    pub(crate) const fn bmi1(self) -> bool {
        self.bmi1
    }

    #[cfg(test)]
    pub(crate) const fn with_bmi1(mut self, enabled: bool) -> Self {
        self.bmi1 = enabled;
        self
    }

    pub(crate) const fn bmi2(self) -> bool {
        self.bmi2
    }

    #[cfg(test)]
    pub(crate) const fn with_bmi2(mut self, enabled: bool) -> Self {
        self.bmi2 = enabled;
        self
    }

    pub(crate) const fn avx(self) -> bool {
        self.avx
    }

    #[cfg(test)]
    pub(crate) const fn with_avx(mut self, enabled: bool) -> Self {
        self.avx = enabled;
        self
    }

    pub(crate) const fn popcnt(self) -> bool {
        self.popcnt
    }

    pub(crate) const fn variable_shift_encoding(self) -> VariableShiftEncoding {
        if self.bmi2 {
            VariableShiftEncoding::Bmi2
        } else {
            VariableShiftEncoding::LegacyCl
        }
    }

    /// Addressing strategy whose state base remains valid throughout native execution.
    pub(crate) const fn state_base(self) -> StateBaseStrategy {
        self.state_base
    }

    /// RBP is reserved whenever the strategy holds the state base in a GPR.
    pub(crate) const fn allocatable_register_count(self) -> usize {
        if self.state_base.uses_rbp_base() {
            14
        } else {
            15
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test(bmi2: bool) -> Self {
        Self::for_test_with_avx(bmi2, false)
    }

    #[cfg(test)]
    pub(crate) const fn for_test_with_avx(bmi2: bool, avx: bool) -> Self {
        Self {
            bmi1: false,
            bmi2,
            avx,
            popcnt: false,
            state_base: StateBaseStrategy::Rbp,
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test_with_state_base(
        bmi2: bool,
        state_base: StateBaseStrategy,
    ) -> Self {
        Self {
            bmi1: false,
            bmi2,
            avx: false,
            popcnt: false,
            state_base,
        }
    }
}

/// Feature bits required by machine code emitted on this host.
pub fn detected_image_feature_bits() -> u8 {
    image_feature_bits(X86Features::detect())
}

/// Maximum feature bits that machine code emitted for `target_cpu` may require.
pub fn target_image_feature_bits(target_cpu: crate::NativeTargetCpu) -> u8 {
    image_feature_bits(X86Features::for_target_cpu(target_cpu))
}

pub(crate) const IMAGE_FEATURE_BMI2: u8 = 1 << 0;
pub(crate) const IMAGE_FEATURE_BMI1: u8 = 1 << 5;
pub(crate) const IMAGE_FEATURE_AVX: u8 = 1 << 1;
pub(crate) const IMAGE_FEATURE_POPCNT: u8 = 1 << 4;

pub(crate) fn emitted_image_feature_bits(
    features: X86Features,
    uses_bmi2: bool,
    uses_avx: bool,
    uses_popcnt: bool,
) -> u8 {
    // Emission adds BMI1 only when a late NOT/AND pair actually fuses.
    let mut bits = image_feature_bits(features) & !IMAGE_FEATURE_BMI1;
    if !uses_bmi2 {
        bits &= !IMAGE_FEATURE_BMI2;
    }
    if !uses_avx {
        bits &= !IMAGE_FEATURE_AVX;
    }
    if uses_popcnt {
        bits |= IMAGE_FEATURE_POPCNT;
    } else {
        bits &= !IMAGE_FEATURE_POPCNT;
    }
    bits
}

fn image_feature_bits(features: X86Features) -> u8 {
    const FS_STATE_BASE: u8 = 1 << 2;
    const GS_STATE_BASE: u8 = 1 << 3;

    let mut bits = 0;
    if features.bmi1() {
        bits |= IMAGE_FEATURE_BMI1;
    }
    if features.bmi2() {
        bits |= IMAGE_FEATURE_BMI2;
    }
    if features.avx() {
        bits |= IMAGE_FEATURE_AVX;
    }
    if features.popcnt() {
        bits |= IMAGE_FEATURE_POPCNT;
    }
    match features.state_base() {
        StateBaseStrategy::Fs => bits |= FS_STATE_BASE,
        StateBaseStrategy::Gs | StateBaseStrategy::RbpGs => bits |= GS_STATE_BASE,
        StateBaseStrategy::Rbp => {}
    }
    bits
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn detect_state_base_strategy() -> StateBaseStrategy {
    // CPUID alone is insufficient: older kernels can leave CR4.FSGSBASE
    // disabled even when the processor implements the instructions. Linux
    // advertises user-mode availability through AT_HWCAP2.
    const HWCAP2_FSGSBASE: libc::c_ulong = 1 << 1;
    let cpu_supports_fsgsbase = std::arch::x86_64::__cpuid_count(7, 0).ebx & 1 != 0;
    if cpu_supports_fsgsbase
        // SAFETY: getauxval reads the immutable ELF auxiliary vector and has
        // no pointer preconditions.
        && unsafe { libc::getauxval(libc::AT_HWCAP2) } & HWCAP2_FSGSBASE != 0
    {
        StateBaseStrategy::RbpGs
    } else {
        StateBaseStrategy::Rbp
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
const fn detect_state_base_strategy() -> StateBaseStrategy {
    // Windows owns GS for the TEB and can reset FS.base when a thread is
    // interrupted. PF_RDWRFSGSBASE_AVAILABLE only promises that the base
    // instructions execute, not that a borrowed FS base survives scheduling.
    // Keep state in a callee-saved GPR so even long native tick batches remain
    // valid across preemption. This also stops advertising the FS image bit,
    // causing previously cached FS-based images to be rejected on Windows.
    StateBaseStrategy::Rbp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_features_distinguish_fs_and_gs_state_bases() {
        let fs = image_feature_bits(X86Features::for_test_with_state_base(
            false,
            StateBaseStrategy::Fs,
        ));
        let gs = image_feature_bits(X86Features::for_test_with_state_base(
            false,
            StateBaseStrategy::Gs,
        ));
        let rbp_gs = image_feature_bits(X86Features::for_test_with_state_base(
            false,
            StateBaseStrategy::RbpGs,
        ));
        let rbp = image_feature_bits(X86Features::for_test_with_state_base(
            false,
            StateBaseStrategy::Rbp,
        ));

        assert_ne!(fs, gs);
        assert_ne!(fs, rbp);
        assert_ne!(gs, rbp);
        assert_eq!(gs, rbp_gs);
    }
}
