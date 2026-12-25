#[derive(Debug, Clone, Eq)]
pub enum SimulatorErrorCode {
    DetectedTrueLoop,
    DetectedTrueLoopCode(i64),
    DetectedTrueLoopAt {
        signals: Vec<String>,
    },
    /// `$fatal` also implicitly requests simulation termination.
    Fatal {
        message: String,
        signals: Vec<String>,
    },
    Runtime {
        message: String,
        signals: Vec<String>,
    },
    InternalError,
    NotAnEvent(String),
}

impl PartialEq for SimulatorErrorCode {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::DetectedTrueLoop, Self::DetectedTrueLoop)
            | (Self::DetectedTrueLoop, Self::DetectedTrueLoopCode(_))
            | (Self::DetectedTrueLoop, Self::DetectedTrueLoopAt { .. })
            | (Self::DetectedTrueLoopCode(_), Self::DetectedTrueLoop)
            | (Self::DetectedTrueLoopCode(_), Self::DetectedTrueLoopCode(_))
            | (Self::DetectedTrueLoopCode(_), Self::DetectedTrueLoopAt { .. })
            | (Self::DetectedTrueLoopAt { .. }, Self::DetectedTrueLoopCode(_))
            | (Self::DetectedTrueLoopAt { .. }, Self::DetectedTrueLoop)
            | (Self::DetectedTrueLoopAt { .. }, Self::DetectedTrueLoopAt { .. }) => true,
            (Self::InternalError, Self::InternalError) => true,
            (
                Self::Runtime {
                    message: a,
                    signals: sa,
                },
                Self::Runtime {
                    message: b,
                    signals: sb,
                },
            ) => a == b && sa == sb,
            (
                Self::Fatal {
                    message: a,
                    signals: sa,
                },
                Self::Fatal {
                    message: b,
                    signals: sb,
                },
            ) => a == b && sa == sb,
            (Self::NotAnEvent(a), Self::NotAnEvent(b)) => a == b,
            _ => false,
        }
    }
}

impl std::fmt::Display for SimulatorErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DetectedTrueLoop | Self::DetectedTrueLoopCode(_) => {
                write!(f, "Detected True Loop")
            }
            Self::DetectedTrueLoopAt { signals } if signals.is_empty() => {
                write!(f, "Detected True Loop")
            }
            Self::DetectedTrueLoopAt { signals } => {
                write!(f, "Detected True Loop: {}", signals.join(", "))
            }
            Self::Fatal { message, signals } | Self::Runtime { message, signals }
                if signals.is_empty() =>
            {
                write!(f, "{message}")
            }
            Self::Fatal { message, signals } | Self::Runtime { message, signals } => {
                write!(f, "{}: {}", message, signals.join(", "))
            }
            Self::InternalError => write!(f, "Internal Error"),
            Self::NotAnEvent(name) => write!(
                f,
                "Signal '{}' is not an event (only clock and async reset signals can be scheduled). Use `modify()` for synchronous signals.",
                name
            ),
        }
    }
}

impl std::error::Error for SimulatorErrorCode {}
/// Generated combinational fatal captures use negative status codes. Positive
/// statuses belong to loop/runtime errors; zero means success. Keep the range
/// bounded by the event site's u32 ID so internal failures such as a panicked
/// lane (`i64::MIN`) cannot be mistaken for an assertion.
pub fn comb_fatal_code(site_id: u32) -> i64 {
    -1 - i64::from(site_id)
}

/// Decode the site of a generated combinational fatal status.
pub fn comb_fatal_site(code: i64) -> Option<u32> {
    u32::try_from(code.checked_neg()?.checked_sub(1)?).ok()
}

/// Tag bit pattern for speculative two-state native deoptimization statuses.
///
/// The encoded range `0xC000_0000_0000_0000 ..= 0xC000_0000_FFFF_FFFF` (as
/// signed `i64`: `[-0x4000_0000_0000_0000, -0x3FFF_FFFF_0000_0001]`) is
/// disjoint from success (`0`), positive loop/runtime codes (`> 0`),
/// combinational fatal statuses (`[-4294967296, -1]`), and internal failures
/// (`i64::MIN`, `i64::MIN + 1`).
pub const NATIVE_DEOPT_STATUS_TAG: i64 = -0x4000_0000_0000_0000_i64;
const NATIVE_DEOPT_STATUS_MASK: u64 = 0xFFFF_FFFF_0000_0000_u64;

/// Encode a speculative two-state deoptimization site ID into a native return
/// status code.
#[inline]
pub const fn encode_deopt_status(site_id: u32) -> i64 {
    NATIVE_DEOPT_STATUS_TAG | (site_id as i64)
}

/// Decode a speculative two-state deoptimization site ID from a native return
/// status code, returning `None` for any non-deopt status.
#[inline]
pub const fn decode_deopt_site(code: i64) -> Option<u32> {
    let bits = code as u64;
    if (bits & NATIVE_DEOPT_STATUS_MASK) == (NATIVE_DEOPT_STATUS_TAG as u64) {
        Some(bits as u32)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fatal_statuses_are_disjoint_from_success_loops_and_internal_failures() {
        for site in [0, 1, 2, 1999, 2000, u32::MAX] {
            assert_eq!(comb_fatal_site(comb_fatal_code(site)), Some(site));
        }
        for code in [0, 1, 2, 1999, 2000, i64::MIN, -1 - i64::from(u32::MAX) - 1] {
            assert_eq!(comb_fatal_site(code), None);
        }
    }

    #[test]
    fn deopt_statuses_are_disjoint_from_all_other_native_statuses() {
        for site in [0, 1, 2, 12345, u32::MAX - 1, u32::MAX] {
            let code = encode_deopt_status(site);
            assert!(code < 0);
            assert_eq!(decode_deopt_site(code), Some(site));
            assert_eq!(comb_fatal_site(code), None);
            assert_ne!(code, i64::MIN);
            assert_ne!(code, i64::MIN + 1);
        }
        for other in [
            0,
            1,
            2,
            i64::MAX,
            -1,
            comb_fatal_code(0),
            comb_fatal_code(u32::MAX),
            i64::MIN,
            i64::MIN + 1,
        ] {
            assert_eq!(decode_deopt_site(other), None);
        }
    }
}
