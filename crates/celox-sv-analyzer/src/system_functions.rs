//! The system tasks and functions Celox knows (those IEEE 1800-2023 defines,
//! mostly in clauses 20 and 21, and the optional ones of its Annex D), and
//! where the SystemVerilog frontend supports each one.
//!
//! The analyzer checks each call against this catalog where it converts the
//! call, with the context it converts it in ([`CallSite`]), so a name the
//! frontend cannot lower is reported by name instead of being dropped or
//! reported as a generic expression error. Names that are not in the catalog
//! are rejected as unknown.
//!
//! A supported call is identified by [`SystemFunction`] or [`SystemTask`]
//! from then on: the IR and the frontend dispatch on these, never on names.

use std::fmt;

use celox_design::ConditionalLayout;

use crate::AnalyzerError;

/// Implementation-defined seed of each initialization RNG (IEEE 1800-2023
/// 18.14.1), also reported by the vendor query `$get_initial_random_seed`.
pub const INITIAL_RANDOM_SEED: u32 = 0x4d59_5df4;

/// A system function the frontend supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemFunction {
    /// Internal channel resolution on two strength ranges.
    ResolveStrength,
    /// Internal transmission of a strength range through a switch.
    PassStrength {
        resistive: bool,
    },
    /// Internal conversion of a delay expression to scheduler ticks (9.4.1).
    /// Scale factors are powers of ten relative to the global precision.
    DelayTicks {
        unit_exponent: u8,
        precision_exponent: u8,
        subtick_exponent: u8,
    },
    /// Built-in process methods (IEEE 1800-2023 9.7).
    Process(celox_design::ProcessOp),
    Ln,
    Log10,
    Exp,
    Sqrt,
    Floor,
    Ceil,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
    Pow,
    Atan2,
    Hypot,

    Rtoi,
    Itor,
    Realtobits,
    Bitstoreal,
    Shortrealtobits,
    Bitstoshortreal,
    /// `$time` (20.3.1).
    Time,
    /// `$stime` (20.3.2).
    Stime,
    /// Real simulation time in the calling scope (20.3.3).
    Realtime,
    /// `$timeunit` (20.4.2).
    Timeunit,
    /// `$timeprecision` (20.4.2).
    Timeprecision,
    /// `$signed` (11.7).
    Signed,
    /// `$unsigned` (11.7).
    Unsigned,
    /// `$sampled` (IEEE 1800-2023 16.9.3): the value of its operand in the
    /// Preponed region of the time slot.
    Sampled,
    /// `$past` (16.9.3): the sampled value of its operand at an earlier tick
    /// of the clock.
    Past,
    /// `$rose`, `$fell`, `$stable` and `$changed` (16.9.3): the sampled value
    /// of the operand against its sampled value at the previous tick.
    Rose,
    Fell,
    Stable,
    Changed,
    /// `$typename` (20.6.1).
    Typename,
    /// `$bits` (20.6.2).
    Bits,
    /// `$isunbounded` (20.6.3).
    Isunbounded,
    /// `$coverage_control` (40.3.2.1).
    CoverageControl,
    /// `$coverage_get_max` (40.3.2.2).
    CoverageGetMax,
    /// `$coverage_get` (40.3.2.3).
    CoverageGet,
    /// `$coverage_merge` (40.3.2.4).
    CoverageMerge,
    /// `$coverage_save` (40.3.2.5).
    CoverageSave,
    /// `$get_coverage` (19.9).
    GetCoverage,
    /// `$dimensions` (20.7).
    Dimensions,
    /// `$unpacked_dimensions` (20.7).
    UnpackedDimensions,
    /// `$size` (20.7).
    Size,
    /// `$left`, `$right`, `$low`, `$high`, `$increment` (20.7).
    ArrayQuery(ArrayQuery),
    /// `$clog2` (20.8.1).
    Clog2,
    /// `$countbits` (20.9).
    Countbits,
    /// `$countones` (20.9).
    Countones,
    /// `$onehot` (20.9).
    Onehot,
    /// `$onehot0` (20.9).
    Onehot0,
    /// `$isunknown` (20.9).
    Isunknown,
    /// `$random` (20.14.1), with the algorithm of Annex N.
    Random,
    /// `$dist_uniform` (20.14.2).
    DistUniform,
    DistNormal,
    DistExponential,
    DistPoisson,
    DistChiSquare,
    DistT,
    DistErlang,

    /// Command-line prefix query (21.6).
    TestPlusargs,
    /// Command-line value query (21.6).
    ValuePlusargs,
    QFull,
    /// `$urandom` (18.13.1).
    Urandom,
    /// Vendor query for the initial seed, folded during binding.
    GetInitialRandomSeed,
    /// Scope randomization of packed variables, without constraints (18.12).
    ScopeRandomize,
    /// Internal scalar enum randomization: destination followed by legal values.
    ScopeRandomizeEnum,
    /// `$urandom_range` (18.13.2).
    UrandomRange,
    /// `$fopen` (21.3.1).
    Fopen,
    /// Host command execution (20.17.1).
    System,
    /// Binary input into packed integers or a static memory (21.3.4.4).
    Fread,
    /// Line input into a string variable (21.3.4.2).
    Fgets,
    /// Most recent file I/O error and its description (21.3.7).
    Ferror,
    /// File position and byte input functions (21.3.4–8).
    Ftell,
    Fseek,
    Rewind,
    Fgetc,
    Ungetc,
    Feof,
    /// Integral formatted input (21.3.4.3).
    Sscanf,
    Fscanf,
    /// A scan whose lexical time unit differs from the simulation tick.
    /// Unit power is the decimal exponent of their ratio (21.3.4.3).
    ScopedScan {
        file: bool,
        unit_power: i32,
    },
}

/// An array query function that selects one bound of a dimension (20.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArrayQuery {
    Left,
    Right,
    Low,
    High,
    Increment,
}

impl ArrayQuery {
    pub(crate) fn at_bounds(self, left: i128, right: i128) -> i128 {
        match self {
            Self::Left => left,
            Self::Right => right,
            Self::Low => left.min(right),
            Self::High => left.max(right),
            Self::Increment if left < right => -1,
            Self::Increment => 1,
        }
    }
}

impl SystemFunction {
    /// IEEE 1800-2023 20.8.2: every real math call has real formals/result.
    pub fn real_math_unary(self) -> Option<celox_design::FloatUnaryOp> {
        Some(match self {
            Self::Ln => celox_design::FloatUnaryOp::Ln,
            Self::Log10 => celox_design::FloatUnaryOp::Log10,
            Self::Exp => celox_design::FloatUnaryOp::Exp,
            Self::Sqrt => celox_design::FloatUnaryOp::Sqrt,
            Self::Floor => celox_design::FloatUnaryOp::Floor,
            Self::Ceil => celox_design::FloatUnaryOp::Ceil,
            Self::Sin => celox_design::FloatUnaryOp::Sin,
            Self::Cos => celox_design::FloatUnaryOp::Cos,
            Self::Tan => celox_design::FloatUnaryOp::Tan,
            Self::Asin => celox_design::FloatUnaryOp::Asin,
            Self::Acos => celox_design::FloatUnaryOp::Acos,
            Self::Atan => celox_design::FloatUnaryOp::Atan,
            Self::Sinh => celox_design::FloatUnaryOp::Sinh,
            Self::Cosh => celox_design::FloatUnaryOp::Cosh,
            Self::Tanh => celox_design::FloatUnaryOp::Tanh,
            Self::Asinh => celox_design::FloatUnaryOp::Asinh,
            Self::Acosh => celox_design::FloatUnaryOp::Acosh,
            Self::Atanh => celox_design::FloatUnaryOp::Atanh,
            _ => return None,
        })
    }
    pub fn real_math_binary(self) -> Option<celox_design::FloatBinaryOp> {
        Some(match self {
            Self::Pow => celox_design::FloatBinaryOp::Pow,
            Self::Atan2 => celox_design::FloatBinaryOp::Atan2,
            Self::Hypot => celox_design::FloatBinaryOp::Hypot,
            _ => return None,
        })
    }
    pub fn is_real_math(self) -> bool {
        self.real_math_unary().is_some() || self.real_math_binary().is_some()
    }
    pub fn eval_real_math(self, args: &[f64]) -> Option<f64> {
        use celox_design::{FloatPrecision, eval_float_binary, eval_float_unary};
        let bits = if let Some(op) = self.real_math_unary() {
            let [arg] = args else {
                return None;
            };
            eval_float_unary(op, FloatPrecision::F64, arg.to_bits())
        } else {
            let [left, right] = args else {
                return None;
            };
            eval_float_binary(
                self.real_math_binary()?,
                FloatPrecision::F64,
                left.to_bits(),
                right.to_bits(),
            )
        };
        Some(f64::from_bits(bits))
    }

    /// Calls that return through the timed scheduler's host boundary.
    pub fn is_host_request(self) -> bool {
        matches!(
            self,
            Self::Fopen
                | Self::System
                | Self::Fread
                | Self::Fgets
                | Self::Ferror
                | Self::Ftell
                | Self::Fseek
                | Self::Rewind
                | Self::Fgetc
                | Self::Ungetc
                | Self::Feof
                | Self::Sscanf
                | Self::Fscanf
                | Self::ScopedScan { .. }
                | Self::TestPlusargs
                | Self::QFull
                | Self::ValuePlusargs
                | Self::DistNormal
                | Self::DistExponential
                | Self::DistPoisson
                | Self::DistChiSquare
                | Self::DistT
                | Self::DistErlang
                | Self::Process(_)
        )
    }

    /// Host requests that query immutable simulation invocation state without
    /// mutating host I/O, RNG, or process state, and are therefore allowed in
    /// combinational procedures (`always_comb`, `always_latch`, `always @*`).
    pub fn is_combinational_host_request(self) -> bool {
        matches!(self, Self::TestPlusargs | Self::ValuePlusargs)
    }

    /// The built-in name (`$` functions or `std::randomize`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::DelayTicks { .. } => "delay in scheduler ticks",
            Self::Process(op) => match op {
                celox_design::ProcessOp::SelfHandle => "process::self",
                celox_design::ProcessOp::SelfHandleInternal => "compiler process handle",
                celox_design::ProcessOp::Status => "process.status",
                celox_design::ProcessOp::Kill => "process.kill",
                celox_design::ProcessOp::Await => "process.await",
                celox_design::ProcessOp::Suspend => "process.suspend",
                celox_design::ProcessOp::Resume => "process.resume",
                celox_design::ProcessOp::Srandom => "process.srandom",
                celox_design::ProcessOp::GetRandstate => "process.get_randstate",
                celox_design::ProcessOp::SetRandstate => "process.set_randstate",
                celox_design::ProcessOp::Observe => "process observation",
                celox_design::ProcessOp::Trigger => "->",
                celox_design::ProcessOp::NamedWaitMatched => "named event wait result",
                celox_design::ProcessOp::WatchBlock => "watch named block",
                celox_design::ProcessOp::DisableBlock => "disable named block",
                celox_design::ProcessOp::TriggerOnEvent => "controlled nonblocking event trigger",
                celox_design::ProcessOp::TriggerNonblocking => "->>",
                celox_design::ProcessOp::WaitOrder => "wait_order",
                celox_design::ProcessOp::WaitOrderSucceeded => "wait_order result",
                celox_design::ProcessOp::WaitEvent => "event control",
                celox_design::ProcessOp::Triggered => "event.triggered",
                celox_design::ProcessOp::WaitTriggered => "wait(event.triggered)",
                celox_design::ProcessOp::SemaphoreNew => "semaphore::new",
                celox_design::ProcessOp::SemaphorePut => "semaphore.put",
                celox_design::ProcessOp::SemaphoreGet => "semaphore.get",
                celox_design::ProcessOp::SemaphoreTryGet => "semaphore.try_get",
                celox_design::ProcessOp::MailboxNew => "mailbox::new",
                celox_design::ProcessOp::MailboxNum => "mailbox.num",
                celox_design::ProcessOp::MailboxPut => "mailbox.put",
                celox_design::ProcessOp::MailboxTryPut => "mailbox.try_put",
                celox_design::ProcessOp::MailboxGet => "mailbox.get",
                celox_design::ProcessOp::MailboxTryGet => "mailbox.try_get",
                celox_design::ProcessOp::MailboxPeek => "mailbox.peek",
                celox_design::ProcessOp::MailboxTryPeek => "mailbox.try_peek",
            },
            Self::Ln => "$ln",
            Self::Log10 => "$log10",
            Self::Exp => "$exp",
            Self::Sqrt => "$sqrt",
            Self::Floor => "$floor",
            Self::Ceil => "$ceil",
            Self::Sin => "$sin",
            Self::Cos => "$cos",
            Self::Tan => "$tan",
            Self::Asin => "$asin",
            Self::Acos => "$acos",
            Self::Atan => "$atan",
            Self::Sinh => "$sinh",
            Self::Cosh => "$cosh",
            Self::Tanh => "$tanh",
            Self::Asinh => "$asinh",
            Self::Acosh => "$acosh",
            Self::Atanh => "$atanh",
            Self::Pow => "$pow",
            Self::Atan2 => "$atan2",
            Self::Hypot => "$hypot",

            Self::Rtoi => "$rtoi",
            Self::Itor => "$itor",
            Self::Realtobits => "$realtobits",
            Self::Bitstoreal => "$bitstoreal",
            Self::Shortrealtobits => "$shortrealtobits",
            Self::Bitstoshortreal => "$bitstoshortreal",
            Self::Time => "$time",
            Self::Stime => "$stime",
            Self::Realtime => "$realtime",
            Self::Timeunit => "$timeunit",
            Self::Timeprecision => "$timeprecision",
            Self::Signed => "$signed",
            Self::Unsigned => "$unsigned",
            Self::Sampled => "$sampled",
            Self::Past => "$past",
            Self::Rose => "$rose",
            Self::Fell => "$fell",
            Self::Stable => "$stable",
            Self::Changed => "$changed",
            Self::Typename => "$typename",
            Self::Bits => "$bits",
            Self::Isunbounded => "$isunbounded",
            Self::CoverageControl => "$coverage_control",
            Self::CoverageGetMax => "$coverage_get_max",
            Self::CoverageGet => "$coverage_get",
            Self::CoverageMerge => "$coverage_merge",
            Self::CoverageSave => "$coverage_save",
            Self::GetCoverage => "$get_coverage",
            Self::Dimensions => "$dimensions",
            Self::UnpackedDimensions => "$unpacked_dimensions",
            Self::Size => "$size",
            Self::ArrayQuery(ArrayQuery::Left) => "$left",
            Self::ArrayQuery(ArrayQuery::Right) => "$right",
            Self::ArrayQuery(ArrayQuery::Low) => "$low",
            Self::ArrayQuery(ArrayQuery::High) => "$high",
            Self::ArrayQuery(ArrayQuery::Increment) => "$increment",
            Self::Clog2 => "$clog2",
            Self::ResolveStrength => "resolve switch strengths",
            Self::PassStrength { .. } => "pass switch strength",
            Self::Countbits => "$countbits",
            Self::Countones => "$countones",
            Self::Onehot => "$onehot",
            Self::Onehot0 => "$onehot0",
            Self::Isunknown => "$isunknown",
            Self::Random => "$random",
            Self::DistUniform => "$dist_uniform",
            Self::DistNormal => "$dist_normal",
            Self::DistExponential => "$dist_exponential",
            Self::DistPoisson => "$dist_poisson",
            Self::DistChiSquare => "$dist_chi_square",
            Self::DistT => "$dist_t",
            Self::DistErlang => "$dist_erlang",

            Self::TestPlusargs => "$test$plusargs",
            Self::QFull => "$q_full",
            Self::ValuePlusargs => "$value$plusargs",
            Self::Urandom => "$urandom",
            Self::GetInitialRandomSeed => "$get_initial_random_seed",
            Self::ScopeRandomize => "std::randomize",
            Self::ScopeRandomizeEnum => "$__celox_randomize_enum",
            Self::UrandomRange => "$urandom_range",
            Self::Fopen => "$fopen",
            Self::System => "$system",
            Self::Fread => "$fread",
            Self::Fgets => "$fgets",
            Self::Ferror => "$ferror",
            Self::Ftell => "$ftell",
            Self::Fseek => "$fseek",
            Self::Rewind => "$rewind",
            Self::Fgetc => "$fgetc",
            Self::Ungetc => "$ungetc",
            Self::Feof => "$feof",
            Self::Sscanf | Self::ScopedScan { file: false, .. } => "$sscanf",
            Self::Fscanf | Self::ScopedScan { file: true, .. } => "$fscanf",
        }
    }

    /// The supported function named `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        match lookup(name)?.support {
            Support::Function(function) => Some(function),
            Support::Task(..)
            | Support::GlobalHistory(_)
            | Support::GlobalFuture(_)
            | Support::Unsupported => None,
        }
    }

    /// The coverage functions (19.9, 40.3.2), whose calls fold to their
    /// results without coverage. None is a constant system function
    /// (11.2.1).
    pub fn is_coverage(self) -> bool {
        matches!(
            self,
            Self::CoverageControl
                | Self::CoverageGetMax
                | Self::CoverageGet
                | Self::CoverageMerge
                | Self::CoverageSave
                | Self::GetCoverage
        )
    }

    /// The queries of a data object's or type's shape (20.6.2, 20.7), whose
    /// operand is not evaluated.
    pub fn is_data_query(self) -> bool {
        matches!(
            self,
            Self::Bits
                | Self::Size
                | Self::Dimensions
                | Self::UnpackedDimensions
                | Self::ArrayQuery(_)
        )
    }

    /// The functions whose first argument is a data object or type that is
    /// not evaluated: the data queries and `$typename` (20.6.1).
    pub fn has_unevaluated_operand(self) -> bool {
        self.is_data_query() || self == Self::Typename
    }

    /// Whether each call has an effect, so that copies of one call made by
    /// the analyzer must not run it twice.
    pub fn is_effectful(self) -> bool {
        matches!(self, Self::Process(_))
            || matches!(
                self,
                Self::Random
                    | Self::DistUniform
                    | Self::DistNormal
                    | Self::DistExponential
                    | Self::DistPoisson
                    | Self::DistChiSquare
                    | Self::DistT
                    | Self::DistErlang
                    | Self::TestPlusargs
                    | Self::QFull
                    | Self::ValuePlusargs
                    | Self::Urandom
                    | Self::Fopen
                    | Self::System
                    | Self::Fread
                    | Self::Fgets
                    | Self::Ferror
                    | Self::Ftell
                    | Self::Fseek
                    | Self::Rewind
                    | Self::Fgetc
                    | Self::Ungetc
                    | Self::Feof
                    | Self::Sscanf
                    | Self::Fscanf
                    | Self::ScopedScan { .. }
                    | Self::UrandomRange
                    | Self::ScopeRandomize
                    | Self::ScopeRandomizeEnum
            )
    }

    /// Whether a call reads the state of the simulation: it has an effect,
    /// or it returns the simulation time. Such a call is not a constant
    /// expression, and a process evaluates it where it runs.
    /// Whether the function reads the sampled values of its operand
    /// (IEEE 1800-2023 16.9.3), which are those of earlier time slots.
    pub fn reads_sampled_values(self) -> bool {
        matches!(
            self,
            Self::Sampled | Self::Past | Self::Rose | Self::Fell | Self::Stable | Self::Changed
        )
    }

    pub fn reads_simulation_state(self) -> bool {
        self.is_effectful()
            || matches!(
                self,
                Self::Time
                    | Self::Stime
                    | Self::Realtime
                    | Self::Sampled
                    | Self::Past
                    | Self::Rose
                    | Self::Fell
                    | Self::Stable
                    | Self::Changed
            )
    }

    /// Whether the call writes argument `position` back, as `$random(seed)`
    /// updates its seed variable.
    pub fn writes_argument(self, position: usize) -> bool {
        self == Self::ScopeRandomize
            || (self == Self::ScopeRandomizeEnum && position == 0)
            || (matches!(
                self,
                Self::Random
                    | Self::DistUniform
                    | Self::DistNormal
                    | Self::DistExponential
                    | Self::DistPoisson
                    | Self::DistChiSquare
                    | Self::DistT
                    | Self::DistErlang
            ) && position == 0)
            || (matches!(self, Self::ValuePlusargs | Self::QFull) && position == 1)
            || (matches!(self, Self::Fread | Self::Fgets) && position == 0)
            || (self == Self::Ferror && position == 1)
            || (matches!(self, Self::Sscanf | Self::Fscanf | Self::ScopedScan { .. })
                && position >= 2)
            || (matches!(
                self,
                Self::Process(
                    celox_design::ProcessOp::MailboxGet
                        | celox_design::ProcessOp::MailboxTryGet
                        | celox_design::ProcessOp::MailboxPeek
                        | celox_design::ProcessOp::MailboxTryPeek
                )
            ) && position == 1)
    }

    /// The width and signedness of a call that is lowered as an integral
    /// operation. `None` for `$signed` and `$unsigned`, whose type follows
    /// their operand, and for the data queries, which the analyzer folds to
    /// literals where it converts them.
    pub fn result_type(self) -> Option<(usize, bool)> {
        match self {
            Self::Process(celox_design::ProcessOp::Status) => Some((32, true)),
            Self::Process(celox_design::ProcessOp::Triggered) => Some((1, false)),
            Self::Process(
                celox_design::ProcessOp::SemaphoreTryGet
                | celox_design::ProcessOp::MailboxNum
                | celox_design::ProcessOp::MailboxTryPut
                | celox_design::ProcessOp::MailboxTryGet
                | celox_design::ProcessOp::MailboxTryPeek,
            ) => Some((32, true)),
            Self::Process(_) => Some((32, false)),
            Self::ResolveStrength | Self::PassStrength { .. } => Some((8, false)),
            Self::DelayTicks { .. } => Some((64, false)),
            Self::Ln
            | Self::Log10
            | Self::Exp
            | Self::Sqrt
            | Self::Floor
            | Self::Ceil
            | Self::Sin
            | Self::Cos
            | Self::Tan
            | Self::Asin
            | Self::Acos
            | Self::Atan
            | Self::Sinh
            | Self::Cosh
            | Self::Tanh
            | Self::Asinh
            | Self::Acosh
            | Self::Atanh
            | Self::Pow
            | Self::Atan2
            | Self::Hypot => Some((64, false)),

            Self::Timeunit
            | Self::Timeprecision
            | Self::Clog2
            | Self::Countbits
            | Self::Countones
            | Self::CoverageControl
            | Self::CoverageGetMax
            | Self::CoverageGet
            | Self::CoverageMerge
            | Self::CoverageSave
            | Self::ScopeRandomize
            | Self::ScopeRandomizeEnum => Some((32, true)),
            Self::Onehot
            | Self::Onehot0
            | Self::Isunknown
            | Self::Isunbounded
            | Self::Rose
            | Self::Fell
            | Self::Stable
            | Self::Changed => Some((1, false)),
            Self::System
            | Self::Random
            | Self::DistUniform
            | Self::DistNormal
            | Self::DistExponential
            | Self::DistPoisson
            | Self::DistChiSquare
            | Self::DistT
            | Self::DistErlang
            | Self::TestPlusargs
            | Self::QFull
            | Self::ValuePlusargs
            | Self::Fread
            | Self::Fgets
            | Self::Ferror
            | Self::Ftell
            | Self::Fseek
            | Self::Rewind
            | Self::Fgetc
            | Self::Ungetc
            | Self::Sscanf
            | Self::Fscanf
            | Self::ScopedScan { .. }
            | Self::Feof => Some((32, true)),
            Self::Urandom
            | Self::UrandomRange
            | Self::GetInitialRandomSeed
            | Self::Stime
            | Self::Fopen => Some((32, false)),
            Self::Rtoi => Some((32, true)),
            Self::Itor
            | Self::Bitstoreal
            | Self::Realtobits
            | Self::Realtime
            | Self::GetCoverage => Some((64, false)),
            Self::Shortrealtobits | Self::Bitstoshortreal => Some((32, false)),
            Self::Time => Some((64, false)),
            Self::Signed
            | Self::Unsigned
            | Self::Sampled
            | Self::Past
            | Self::Typename
            | Self::Bits
            | Self::Dimensions
            | Self::UnpackedDimensions
            | Self::Size
            | Self::ArrayQuery(_) => None,
        }
    }
}

impl fmt::Display for SystemFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PlaTiming {
    Sync,
    Async,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PlaLogic {
    And,
    Nand,
    Or,
    Nor,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PlaFormat {
    Array,
    Plane,
}

/// Timing, logic and personality format of a PLA modeling task (20.16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlaTask {
    pub(crate) timing: PlaTiming,
    pub(crate) logic: PlaLogic,
    pub(crate) format: PlaFormat,
}

impl PlaTask {
    pub(crate) const fn name(self) -> &'static str {
        match (self.timing, self.logic, self.format) {
            (Async, And, Array) => "$async$and$array",
            (Async, Nand, Array) => "$async$nand$array",
            (Async, Or, Array) => "$async$or$array",
            (Async, Nor, Array) => "$async$nor$array",
            (Async, And, Plane) => "$async$and$plane",
            (Async, Nand, Plane) => "$async$nand$plane",
            (Async, Or, Plane) => "$async$or$plane",
            (Async, Nor, Plane) => "$async$nor$plane",
            (Sync, And, Array) => "$sync$and$array",
            (Sync, Nand, Array) => "$sync$nand$array",
            (Sync, Or, Array) => "$sync$or$array",
            (Sync, Nor, Array) => "$sync$nor$array",
            (Sync, And, Plane) => "$sync$and$plane",
            (Sync, Nand, Plane) => "$sync$nand$plane",
            (Sync, Or, Plane) => "$sync$or$plane",
            (Sync, Nor, Plane) => "$sync$nor$plane",
        }
    }
}

/// A system task the frontend supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemTask {
    /// A programmable logic array, expanded into statements by the analyzer.
    Pla(PlaTask),
    Queue(celox_design::StochasticQueueOp),
    /// `$finish` (20.2).
    Finish,
    /// `$stop` (20.2).
    Stop,
    /// `$exit` (20.2, 24.7), which ends the initial procedures of the
    /// program block that calls it; a call from outside one is ignored.
    Exit,
    /// `$printtimescale` (20.4.1); the analyzer rewrites it into a
    /// [`SystemTask::Display`] of the message.
    Printtimescale,
    /// `$timeformat` (20.4.3), whose arguments the analyzer makes the
    /// powers of ten from the simulation's time unit to the reported unit,
    /// the precision, the suffix and the minimum field width that `%t`
    /// reports with until the next call.
    Timeformat,
    /// `$set_coverage_db_name` (19.9); with no coverage database the
    /// analyzer drops the call.
    SetCoverageDbName,
    /// `$load_coverage_db` (19.9); with no coverage database the
    /// analyzer drops the call.
    LoadCoverageDb,
    /// `$fatal` (20.10).
    Fatal,
    /// `$asserton` and `$assertoff` (20.11); the analyzer rewrites them
    /// into assignments of the assertion control state of the design.
    AssertOn,
    AssertOff,
    /// `$error`, `$warning`, `$info` (20.10).
    Severity(Severity),
    /// `$display` and its `b`, `o` and `h` variants (21.2.1).
    Display(Radix),
    /// Display final values at the end of the current time slot (21.2.2).
    Strobe(Radix),
    /// Continuous output at the end of a slot with argument changes (21.2.3).
    Monitor(Radix),
    MonitorOn,
    MonitorOff,
    /// `$write` and its `b`, `o` and `h` variants (21.2.1).
    Write(Radix),
    /// `$readmemb` and `$readmemh` (21.4).
    Readmem(MemoryFormat),
    /// Load memory words from string literals (Annex D.14).
    Sreadmem(MemoryFormat),
    /// Value change dump controls (21.7.1).
    Vcd(VcdTask),
    /// Load timing data into a region of the design (32.9).
    SdfAnnotate,
    /// Internal marker that publishes a specify path's delay table to the annotator.
    SdfPath,
    /// File output tasks (21.3).
    Fclose,
    /// Flush selected output files or all open files (21.3.6).
    Fflush,
    Fdisplay(Radix),
    Fstrobe(Radix),
    Fmonitor(Radix),
    Fwrite(Radix),
    /// Memory snapshot output (21.5).
    Writemem(MemoryFormat),
    /// A memory dump whose source is a run-time container of packed words.
    WritememContainer(MemoryFormat, u32, MemoryDumpKind),
    /// Veryl's immediate assertions, emitted into SystemVerilog as calls of
    /// `$assert(condition, message...)`, which ends the simulation when the
    /// condition fails, and `$assert_continue`, which reports and continues.
    Assert,
    AssertContinue,
}

/// Four-state and extended VCD control tasks (IEEE 1800-2023 21.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VcdTask {
    File,
    Vars,
    Flush,
    On,
    Off,
    All,
    Limit,
    Ports,
    PortsOff,
    PortsOn,
    PortsAll,
    PortsLimit,
    PortsFlush,
}

/// The severity of `$error`, `$warning` and `$info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Addressing of a heap-backed memory passed to `$writememh` or `$writememb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryDumpKind {
    Sequence,
    Fixed { left: i128, right: i128 },
    Associative { key_width: u32, signed: bool },
}

/// The number format of a memory file read by `$readmemb` or `$readmemh`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryFormat {
    Binary,
    Hexadecimal,
}

impl MemoryFormat {
    /// The base of the numbers in the file.
    pub const fn base(self) -> u32 {
        match self {
            Self::Binary => 2,
            Self::Hexadecimal => 16,
        }
    }
}

/// The default radix of a display task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Radix {
    Binary,
    Octal,
    Decimal,
    Hexadecimal,
}

impl Radix {
    /// The format letter of the radix, as in `%h`.
    pub const fn letter(self) -> char {
        match self {
            Self::Binary => 'b',
            Self::Octal => 'o',
            Self::Decimal => 'd',
            Self::Hexadecimal => 'h',
        }
    }
}

impl SystemTask {
    /// Whether the task writes argument `position`, as `$readmemh` loads
    /// its memory argument (IEEE 1800-2023 21.4).
    pub fn writes_argument(self, position: usize) -> bool {
        self.memory_destination() == Some(position)
            || matches!(self, Self::Queue(op) if op.writes(position))
            || matches!(self, Self::Pla(_)) && position == 2
    }

    /// Position of the memory written by a memory load, in source order.
    pub fn memory_destination(self) -> Option<usize> {
        match self {
            Self::Readmem(_) => Some(1),
            Self::Sreadmem(_) => Some(0),
            _ => None,
        }
    }

    /// Tasks executed synchronously by the timed simulation host.
    pub fn is_host_request(self) -> bool {
        matches!(
            self,
            Self::Queue(_)
                | Self::Monitor(_)
                | Self::Fmonitor(_)
                | Self::MonitorOn
                | Self::MonitorOff
                | Self::Strobe(_)
                | Self::Fstrobe(_)
                | Self::Fclose
                | Self::Fflush
                | Self::Fdisplay(_)
                | Self::Fwrite(_)
                | Self::Writemem(_)
                | Self::WritememContainer(..)
                | Self::Vcd(_)
                | Self::SdfAnnotate
                | Self::SdfPath
        )
    }

    /// The name, with its leading `$`.
    pub const fn name(self) -> &'static str {
        use Radix::{Binary, Decimal, Hexadecimal, Octal};
        match self {
            Self::Finish => "$finish",
            Self::Stop => "$stop",
            Self::Exit => "$exit",
            Self::Printtimescale => "$printtimescale",
            Self::Pla(task) => task.name(),
            Self::Queue(op) => op.name(),
            Self::Timeformat => "$timeformat",
            Self::SetCoverageDbName => "$set_coverage_db_name",
            Self::LoadCoverageDb => "$load_coverage_db",
            Self::Fatal => "$fatal",
            Self::AssertOn => "$asserton",
            Self::AssertOff => "$assertoff",
            Self::Severity(Severity::Error) => "$error",
            Self::Severity(Severity::Warning) => "$warning",
            Self::Severity(Severity::Info) => "$info",
            Self::Display(Decimal) => "$display",
            Self::Strobe(Decimal) => "$strobe",
            Self::MonitorOn => "$monitoron",
            Self::MonitorOff => "$monitoroff",
            Self::Monitor(Decimal) => "$monitor",
            Self::Display(Binary) => "$displayb",
            Self::Strobe(Binary) => "$strobeb",
            Self::Monitor(Binary) => "$monitorb",
            Self::Display(Octal) => "$displayo",
            Self::Strobe(Octal) => "$strobeo",
            Self::Monitor(Octal) => "$monitoro",
            Self::Display(Hexadecimal) => "$displayh",
            Self::Strobe(Hexadecimal) => "$strobeh",
            Self::Monitor(Hexadecimal) => "$monitorh",
            Self::Write(Decimal) => "$write",
            Self::Write(Binary) => "$writeb",
            Self::Write(Octal) => "$writeo",
            Self::Write(Hexadecimal) => "$writeh",
            Self::Fclose => "$fclose",
            Self::Fflush => "$fflush",
            Self::Fdisplay(Decimal) => "$fdisplay",
            Self::Fstrobe(Decimal) => "$fstrobe",
            Self::Fmonitor(Decimal) => "$fmonitor",
            Self::Fdisplay(Binary) => "$fdisplayb",
            Self::Fstrobe(Binary) => "$fstrobeb",
            Self::Fmonitor(Binary) => "$fmonitorb",
            Self::Fdisplay(Octal) => "$fdisplayo",
            Self::Fstrobe(Octal) => "$fstrobeo",
            Self::Fmonitor(Octal) => "$fmonitoro",
            Self::Fdisplay(Hexadecimal) => "$fdisplayh",
            Self::Fstrobe(Hexadecimal) => "$fstrobeh",
            Self::Fmonitor(Hexadecimal) => "$fmonitorh",
            Self::Fwrite(Decimal) => "$fwrite",
            Self::Fwrite(Binary) => "$fwriteb",
            Self::Fwrite(Octal) => "$fwriteo",
            Self::Fwrite(Hexadecimal) => "$fwriteh",
            Self::Writemem(MemoryFormat::Binary)
            | Self::WritememContainer(MemoryFormat::Binary, ..) => "$writememb",
            Self::Writemem(MemoryFormat::Hexadecimal)
            | Self::WritememContainer(MemoryFormat::Hexadecimal, ..) => "$writememh",
            Self::Sreadmem(MemoryFormat::Binary) => "$sreadmemb",
            Self::Sreadmem(MemoryFormat::Hexadecimal) => "$sreadmemh",
            Self::Readmem(MemoryFormat::Binary) => "$readmemb",
            Self::Readmem(MemoryFormat::Hexadecimal) => "$readmemh",
            Self::SdfAnnotate => "$sdf_annotate",
            Self::SdfPath => "$celox_sdf_path",
            Self::Vcd(VcdTask::File) => "$dumpfile",
            Self::Vcd(VcdTask::Vars) => "$dumpvars",
            Self::Vcd(VcdTask::Flush) => "$dumpflush",
            Self::Vcd(VcdTask::On) => "$dumpon",
            Self::Vcd(VcdTask::Off) => "$dumpoff",
            Self::Vcd(VcdTask::All) => "$dumpall",
            Self::Vcd(VcdTask::Ports) => "$dumpports",
            Self::Vcd(VcdTask::PortsOff) => "$dumpportsoff",
            Self::Vcd(VcdTask::PortsOn) => "$dumpportson",
            Self::Vcd(VcdTask::PortsAll) => "$dumpportsall",
            Self::Vcd(VcdTask::PortsLimit) => "$dumpportslimit",
            Self::Vcd(VcdTask::PortsFlush) => "$dumpportsflush",
            Self::Vcd(VcdTask::Limit) => "$dumplimit",
            Self::Assert => "$assert",
            Self::AssertContinue => "$assert_continue",
        }
    }

    /// The supported task named `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        match lookup(name)?.support {
            Support::Task(task, _) => Some(task),
            Support::Function(_)
            | Support::GlobalHistory(_)
            | Support::GlobalFuture(_)
            | Support::Unsupported => None,
        }
    }
}

impl fmt::Display for SystemTask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// An operation on `string` values (IEEE 1800-2023 6.16, 11.4).
///
/// The analyzer rewrites string operators, methods and conversions into
/// calls of these, so the frontend dispatches on them instead of on the
/// integral operators that a string handle would otherwise reach.
/// How [`StringOp::Format`] formats.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormatOptions {
    /// Capture the formatted bytes for assignment to an integral or unpacked
    /// byte destination. A SystemVerilog string drops NULs (6.16).
    pub byte_result: bool,
    /// The simulation time units of one time unit of the calling scope,
    /// which a `%t` converts values in.
    pub ticks_per_unit: u64,
    /// The scope that `%m` names when the format is read at run time.
    pub scope: Option<FormatScope>,
    /// The instance whose scope `%m` names, when the call is in a copy of a
    /// subroutine of another instance (see [`celox_design::SiteHome`]).
    pub home: Option<celox_design::SiteHome>,
}

impl StringOp {
    /// `$sformatf` with `options`.
    pub fn format(ticks_per_unit: u64, scope: Option<FormatScope>) -> Self {
        Self::Format {
            options: Box::new(FormatOptions {
                byte_result: false,
                ticks_per_unit,
                scope,
                home: None,
            }),
        }
    }
}

pub use celox_design::FormatScope;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StringOp {
    /// A string holding the bytes of an integral operand, most significant
    /// first, without NUL bytes: a cast to `string` (6.24.1), or a string
    /// literal or integral value assigned to a string.
    FromBits,
    /// `{a, b, ...}` (11.4.12.2). Integral operands contribute their bytes.
    Concat,
    /// `{n{s}}` (11.4.12.2), with the arguments `s` and `n`.
    Replicate,
    /// `str.compare(s)` (6.16.6), and the ordering of relational operators.
    Compare,
    /// `str.icompare(s)` (6.16.7).
    ICompare,
    /// `str.len()` (6.16.1).
    Len,
    /// `$bits(str)`: eight bits for each current character (20.6.2).
    BitSize { elements: usize },
    /// `str.getc(i)` and `str[i]` (6.16.3).
    Getc,
    /// `str.putc(i, c)` and `str[i] = c` (6.16.2), as the updated string.
    Putc,
    /// `str.substr(i, j)` (6.16.8).
    Substr,
    /// `str.toupper()` (6.16.4).
    ToUpper,
    /// `str.tolower()` (6.16.5).
    ToLower,
    /// `str.atoi()` and its radix variants (6.16.9).
    Atoi(Radix),
    /// `str.itoa(i)` and its radix variants (6.16.11-14), as the new string.
    Itoa(Radix),
    /// `str.atoreal()` (6.16.10): a `real`, held in 64 payload bits.
    Atoreal,
    /// `str.realtoa(r)` (6.16.15), as the new string.
    Realtoa,
    /// `$sformatf(format, args...)` (21.3.3): the arguments formatted as
    /// `$display` formats them. A `%t` converts a value in the time unit of
    /// the calling scope, of which `ticks_per_unit` simulation time units
    /// make one. A format read at run time names `scope` in its `%m`
    /// (21.2.1.5); a literal format has its `%m` named already.
    Format { options: Box<FormatOptions> },
    /// The text `%p` prints for a class handle, or with a layout for a
    /// container (21.2.1.6).
    Pattern(Option<Box<ContainerLayout>>),
    /// The decimal text of an encoded wildcard associative key in a %p pattern.
    WildcardKeyText,
    /// Interpret the bits of a selected fixed string-array element as its
    /// existing heap handle, without converting or allocating string bytes.
    FromHandle,
}

impl StringOp {
    /// Whether the result is a string rather than an integral value.
    pub fn returns_string(&self) -> bool {
        matches!(
            self,
            Self::FromBits
                | Self::WildcardKeyText
                | Self::FromHandle
                | Self::Concat
                | Self::Replicate
                | Self::Putc
                | Self::Substr
                | Self::ToUpper
                | Self::ToLower
                | Self::Itoa(_)
                | Self::Realtoa
                | Self::Pattern(_)
        ) || matches!(self, Self::Format { options } if !options.byte_result)
    }

    /// The width and signedness of the result; a string is a 32-bit handle.
    /// A character is a `byte`, which is signed (6.16, 6.11).
    pub fn result_type(&self) -> (usize, bool) {
        match self {
            Self::Compare | Self::ICompare | Self::Len | Self::BitSize { .. } | Self::Atoi(_) => {
                (32, true)
            }
            Self::Getc => (8, true),
            // A `real` is carried in 64 payload bits (6.12).
            Self::Atoreal => (64, false),
            _ => (32, false),
        }
    }

    /// The method a call names on a string value, and its number of
    /// arguments.
    pub fn method(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "len" => (Self::Len, 0),
            "getc" => (Self::Getc, 1),
            "putc" => (Self::Putc, 2),
            "toupper" => (Self::ToUpper, 0),
            "tolower" => (Self::ToLower, 0),
            "compare" => (Self::Compare, 1),
            "icompare" => (Self::ICompare, 1),
            "substr" => (Self::Substr, 2),
            "atoi" => (Self::Atoi(Radix::Decimal), 0),
            "atohex" => (Self::Atoi(Radix::Hexadecimal), 0),
            "atooct" => (Self::Atoi(Radix::Octal), 0),
            "atobin" => (Self::Atoi(Radix::Binary), 0),
            "atoreal" => (Self::Atoreal, 0),
            "realtoa" => (Self::Realtoa, 1),
            "itoa" => (Self::Itoa(Radix::Decimal), 1),
            "hextoa" => (Self::Itoa(Radix::Hexadecimal), 1),
            "octtoa" => (Self::Itoa(Radix::Octal), 1),
            "bintoa" => (Self::Itoa(Radix::Binary), 1),
            _ => return None,
        })
    }

    /// Whether the method updates the string it is called on instead of
    /// returning a value (`putc` and the `itoa` family).
    pub fn updates_receiver(&self) -> bool {
        matches!(self, Self::Putc | Self::Itoa(_) | Self::Realtoa)
    }
}

impl fmt::Display for StringOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::FromBits => "string cast",
            Self::WildcardKeyText => "wildcard associative key text",
            Self::FromHandle => "string array element",
            Self::Concat => "string concatenation",
            Self::Replicate => "string replication",
            Self::Compare => "compare",
            Self::ICompare => "icompare",
            Self::Len => "len",
            Self::BitSize { .. } => "$bits",
            Self::Getc => "getc",
            Self::Putc => "putc",
            Self::Substr => "substr",
            Self::ToUpper => "toupper",
            Self::ToLower => "tolower",
            Self::Atoi(Radix::Decimal) => "atoi",
            Self::Atoi(Radix::Hexadecimal) => "atohex",
            Self::Atoi(Radix::Octal) => "atooct",
            Self::Atoi(Radix::Binary) => "atobin",
            Self::Atoreal => "atoreal",
            Self::Realtoa => "realtoa",
            Self::Itoa(Radix::Decimal) => "itoa",
            Self::Itoa(Radix::Hexadecimal) => "hextoa",
            Self::Itoa(Radix::Octal) => "octtoa",
            Self::Itoa(Radix::Binary) => "bintoa",
            Self::Format { .. } => "$sformatf",
            Self::Pattern(_) => "%p",
        };
        f.write_str(name)
    }
}

/// Where a property lives in an object and how it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjectField {
    /// Byte offset of the value.
    pub offset: u32,
    pub width: u32,
    pub signed: bool,
    /// What a handle property refers to.
    pub handle: Option<HandleProperty>,
    /// A 4-state value: its unknown-bit mask follows the value bytes.
    pub four_state: bool,
    /// A member of a [`Record`]: `null` reads as the member's default.
    pub nullable: bool,
    /// A `real` (64 bits) or `shortreal` (32 bits) value, as its IEEE 754
    /// bits (IEEE 1800-2023 6.12).
    pub real: bool,
    /// Whose stores the waits that read the field count (see [`ChangeKey`]).
    pub key: ChangeKey,
}

/// Which counter the stores of an [`ObjectField`] bump, for the waits that
/// read it. Class properties and the boxes of shared variables count in
/// namespaces of their own, so no key of one is a key of the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ChangeKey {
    /// A field that is no property, such as a record member.
    #[default]
    None,
    /// A class property, the same in every class that inherits it: a hash
    /// of the declaring class and the property name. Two properties may
    /// share a key.
    Property(u32),
    /// The box of a variable that forked children share, by the frontend's
    /// number for its counter.
    Box(u32),
}

/// The layout of an immutable heap record that holds the value of an
/// unpacked structure (IEEE 1800-2023 7.2) as a container element.
/// Fields follow declaration order. An embedded array of records can
/// occupy several fields per element to preserve each member's type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Record {
    pub size: u32,
    pub fields: Vec<ObjectField>,
}

impl Record {
    /// The run-time class of a record, which no class shares.
    pub const CLASS: u32 = celox_heap::RECORD_CLASS;

    /// Bits of the flat structure value.
    pub fn width(&self) -> usize {
        self.fields.iter().map(|field| field.width as usize).sum()
    }
}

/// What a handle property refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandleProperty {
    String,
    Object,
}

impl ObjectField {
    /// Bytes of the value.
    pub fn bytes(self) -> u32 {
        self.width.div_ceil(8)
    }

    /// Bytes the property occupies: the value, then the mask of a 4-state
    /// value.
    pub fn storage(self) -> u32 {
        self.bytes() << u32::from(self.four_state)
    }

    /// A load of multiple string handles is an array value. A one-element
    /// array retains its array type in the enclosing expression.
    pub fn single_string_handle(self) -> bool {
        self.handle == Some(HandleProperty::String)
            && self.width == celox_design::HANDLE_WIDTH as u32
    }

    /// One handle per element of a fixed array field, or the scalar itself.
    pub fn handle_slots(self) -> impl Iterator<Item = Self> {
        let width = celox_design::HANDLE_WIDTH as u32;
        debug_assert!(self.handle.is_some() && self.width.is_multiple_of(width));
        (0..self.width / width).map(move |index| Self {
            offset: self.offset + index * (width / 8),
            width,
            ..self
        })
    }
}

/// Storage and conversion contract for a one-dimensional value container.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerLayout {
    /// Elements are IEEE floating-point values of the declared width.
    pub real: bool,
    pub kind: ContainerKind,
    pub width: u32,
    pub signed: bool,
    pub two_state: bool,
    pub handle: Option<HandleProperty>,
    /// The bit patterns an element of enumerated type may hold (6.19),
    /// when the element is of one. A four-state member includes its mask
    /// in the high 64 bits (see `celox_design::enum_word_chunks`).
    pub enum_values: Option<EnumValues>,
    /// The bit patterns an index of enumerated type may hold (6.19),
    /// when the index is of one.
    pub key_enum_values: Option<EnumValues>,
    /// Of a container whose elements are fixed-size unpacked arrays, each
    /// held in a container of its own (IEEE 1800-2023 7.4): how many
    /// elements one has, and its layout. An element is never null: one that
    /// takes the default of its type has as many default elements (Table
    /// 7-1).
    pub fixed_elements: Option<Box<FixedElements>>,
    /// A default record for elements with explicit member initializers.
    /// A null handle alone would give each field its type default.
    pub record_default: Option<std::sync::Arc<RecordDefault>>,
}

/// The default of a structure element (IEEE 1800-2023 Table 7-1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecordDefault {
    pub record: Record,
    /// Sized binary literal in declaration order, including X and Z.
    pub literal: String,
}

impl ContainerLayout {
    /// A non-null element default needs a row of its declared length
    /// or a record populated with its member defaults.
    pub fn needs_element_default(&self) -> bool {
        self.fixed_elements.is_some() || self.record_default.is_some()
    }

    /// Convert an authored element to its heap word, rounding shortreal on store.
    pub fn encode_element<T>(&self, value: T, call: impl FnOnce(SystemFunction, T) -> T) -> T {
        if self.real {
            call(
                if self.width == 32 {
                    SystemFunction::Shortrealtobits
                } else {
                    SystemFunction::Realtobits
                },
                value,
            )
        } else {
            value
        }
    }

    /// Read a heap word as a value of the declared element type.
    pub fn decode_element<T>(&self, word: T, call: impl FnOnce(SystemFunction, T) -> T) -> T {
        if self.real {
            call(
                if self.width == 32 {
                    SystemFunction::Bitstoshortreal
                } else {
                    SystemFunction::Bitstoreal
                },
                word,
            )
        } else {
            word
        }
    }

    /// The byte sequence used to transfer formatted I/O with embedded NULs.
    pub fn byte_sequence() -> Self {
        Self {
            kind: ContainerKind::Dynamic,
            real: false,
            width: 8,
            signed: false,
            two_state: true,
            handle: None,
            enum_values: None,
            key_enum_values: None,
            fixed_elements: None,
            record_default: None,
        }
    }
}

/// The fixed-size unpacked arrays that are the elements of a container
/// (see [`ContainerLayout::fixed_elements`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FixedElements {
    pub count: u32,
    pub layout: ContainerLayout,
}

/// How to measure a bound bit-stream value in its container storage.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BitStreamSize {
    Fixed(u32),
    String,
    Array(ContainerLayout, Box<Self>),
    /// The sum of the fixed-size fields, plus each dynamic field.
    Record {
        fixed: u32,
        fields: Vec<(ObjectField, Self)>,
    },
}

/// The bit patterns of a set of enum members (6.19), held by the layouts
/// that use them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumValues(std::sync::Arc<[u128]>);

impl EnumValues {
    /// A set holding `values`.
    pub fn new(values: Vec<u128>) -> Self {
        Self(values.into())
    }

    /// The values of the set.
    pub fn values(&self) -> &[u128] {
        &self.0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerKind {
    Dynamic,
    Queue {
        capacity: u32,
    },
    Associative {
        /// A wildcard index has no declared width (IEEE 1800-2023 7.8.1).
        key_width: Option<u32>,
        signed: bool,
        string: bool,
        /// Keys are class handles, which keep their objects alive.
        object: bool,
    },
}
impl ContainerKind {
    pub fn wildcard_index(self) -> bool {
        matches!(
            self,
            Self::Associative {
                key_width: None,
                ..
            }
        )
    }
}
/// An unpacked array concatenation whose items include arrays (IEEE
/// 1800-2023 10.10): a new container of layout `result` holding, in order,
/// each item that is an element and every element of each item that is an
/// array. The arguments are the items; `parts` gives, for each, the layout of
/// an array item or `None` for an element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContainerConcat {
    pub result: ContainerLayout,
    pub parts: Vec<Option<ContainerLayout>>,
}
/// An array locator method (IEEE 1800-2023 7.12.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocatorMethod {
    Find,
    FindIndex,
    FindFirst,
    FindFirstIndex,
    FindLast,
    FindLastIndex,
    Min,
    Max,
    Unique,
    UniqueIndex,
}
impl LocatorMethod {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "find" => Self::Find,
            "find_index" => Self::FindIndex,
            "find_first" => Self::FindFirst,
            "find_first_index" => Self::FindFirstIndex,
            "find_last" => Self::FindLast,
            "find_last_index" => Self::FindLastIndex,
            "min" => Self::Min,
            "max" => Self::Max,
            "unique" => Self::Unique,
            "unique_index" => Self::UniqueIndex,
            _ => return None,
        })
    }
    /// Whether the result holds indices rather than elements.
    pub fn returns_index(self) -> bool {
        matches!(
            self,
            Self::FindIndex | Self::FindFirstIndex | Self::FindLastIndex | Self::UniqueIndex
        )
    }
    /// Whether the method selects by a Boolean `with` expression, which is
    /// then mandatory, rather than by comparing its values.
    pub fn finds(self) -> bool {
        !matches!(
            self,
            Self::Min | Self::Max | Self::Unique | Self::UniqueIndex
        )
    }
    /// Whether the search stops at the first match from the left.
    pub fn first(self) -> bool {
        matches!(self, Self::FindFirst | Self::FindFirstIndex)
    }
    /// Whether the search goes from the right and stops at the first match.
    pub fn last(self) -> bool {
        matches!(self, Self::FindLast | Self::FindLastIndex)
    }
}
/// The array a locator method searches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LocatorSource {
    /// A dynamic array, queue or associative array, in the first argument.
    Container(ContainerLayout),
    /// A fixed-size unpacked array, from its left to its right bound; the
    /// first argument reads the element at the index local.
    Fixed { left: i128, right: i128 },
}
impl LocatorSource {
    /// The signed traversal position must represent both endpoints.
    pub fn fixed_index_width(left: i128, right: i128) -> usize {
        let signed_bits = |bound: i128| {
            let magnitude = if bound < 0 { !bound } else { bound };
            (1 + i128::BITS - magnitude.leading_zeros()) as usize
        };
        signed_bits(left).max(signed_bits(right)).max(32)
    }
}

/// How `min`, `max` and `unique` compare the values of the `with` expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocatorKey {
    /// IEEE double encoding used for numeric comparisons of real keys.
    Real,
    Integral {
        width: u32,
        signed: bool,
    },
    String,
}
/// An array locator method call (IEEE 1800-2023 7.12.1). The arguments are
/// the array (see [`LocatorSource`]), the `with` expression, and the locals
/// through which it reads the element and its index (7.12.4). The result is
/// a queue with the `result` layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Locator {
    pub method: LocatorMethod,
    pub source: LocatorSource,
    pub result: ContainerLayout,
    /// Box a flat element or index when pushing it onto the result queue.
    pub box_result: Option<Record>,
    /// Storage for wide comparison keys of `unique` and `unique_index`.
    pub seen_record: Option<Record>,
    /// The type of the compared values; `None` for the find methods.
    pub key: Option<LocatorKey>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContainerOp {
    /// Convert a SystemVerilog fixed-array index to a zero-based heap
    /// position. Invalid indices produce -1 (7.4.6).
    Position {
        left: i128,
        right: i128,
    },
    Shuffle,
    /// Exchange consecutive sequence elements during a projected ordering operation.
    SwapNext,
    Reverse,
    Sort,
    Rsort,
    ReduceSum,
    ReduceProduct,
    ReduceAnd,
    LegacyReduceProduct,
    LegacyReduceAnd,
    ReduceOr,
    ReduceXor,
    /// Reduce integral payloads stored in records wider than a heap word.
    WideReduction {
        operator: crate::ir::BinaryOp,
        field: ObjectField,
        legacy_empty_zero: bool,
    },
    Equal,
    CaseEqual,
    New,
    Literal,
    /// Empty container with the supplied default element: an associative
    /// array's default, or the element a dynamic array's `New` takes for
    /// the elements past the ones it copies (`new[n]('{default: v})`).
    WithDefault,
    /// An associative array of the pattern `'{k0: v0, ..., default: d}`
    /// (IEEE 1800-2023 10.9.1): with `default`, the first argument is the
    /// default element; then each key with its value.
    Keyed {
        default: bool,
    },
    /// The result of a conditional operator whose condition is ambiguous,
    /// of its two container operands (IEEE 1800-2023 11.4.11): either one if
    /// they are equal; for arrays other than associative ones of as many
    /// elements, their elements combined, an element that differs taking
    /// its type's default (Table 7-1); otherwise an empty container.
    Merge,
    /// A conditional of containers (IEEE 1800-2023 11.4.11). The first
    /// argument is a mux. An ambiguous predicate evaluates both arms
    /// and takes their [`Self::Merge`]. The optional second argument
    /// describes record fields for logical comparison, as in [`Self::Equal`].
    Conditional,
    /// Convert a sequence to this layout. For a flat fixed array, the
    /// second argument builds a sequence from the first argument's bits,
    /// evaluating the array once as in [`Self::Fixed`].
    Convert,
    /// Assign each numeric element of a concatenation item (10.10).
    ConvertElements {
        signed: bool,
        /// Packed width and four-state storage for an element held in a record.
        wide_source: Option<(u32, bool)>,
        wide_target: Option<(u32, bool)>,
    },
    /// A new sequence of the elements of the sequence in the first argument
    /// and then those of the one in the second.
    Concat,
    /// A new queue containing the inclusive range of its source queue.
    Slice,
    /// A constant-width slice. A positive span counts from the base
    /// up (`+:`), a negative span down (`-:`). Only an explicit descending
    /// range on a dynamic array reverses the result elements.
    IndexedSlice {
        span: i64,
        reverse: bool,
    },
    /// The value of a fixed-size unpacked array of `count` elements that
    /// the dynamically sized array in the first argument is assigned (IEEE
    /// 1800-2023 7.6): a run-time error unless it has `count` elements. The
    /// second argument reads the value from the elements, each read naming
    /// the container as the first argument does; the container is evaluated
    /// once, and the reads take that value.
    Fixed {
        count: u32,
    },
    /// The container in the first argument with each container at nesting
    /// depth `depth` (1: its elements) assigned to the operation's layout: a
    /// queue is kept to its capacity (IEEE 1800-2023 7.10.5).
    Bound {
        depth: u32,
    },
    /// The bit-stream size of the current elements (IEEE 1800-2023 20.6.2).
    /// Descend through `depth` container elements before counting fixed-size
    /// leaves, or measuring each string when `element_bits` is absent.
    BitSize {
        depth: u32,
        element_bits: Option<u32>,
    },
    /// A queue element captured by reference, held in the second operand's cell.
    RefValue,
    /// Store through a captured queue reference, including after detachment.
    RefStore,
    /// Number of elements in a container. In a queue index or slice
    /// bound a missing receiver denotes the queue selected by `$`.
    Size,
    Get,
    Set,
    Clear,
    Delete,
    Insert,
    PushFront,
    PushBack,
    PopFront,
    PopBack,
    Exists,
    /// The lowest or highest allocated integral index, or an unknown
    /// integer for an empty associative array (IEEE 1800-2023 20.7).
    LowestKey,
    HighestKey,
    First,
    Last,
    Next,
    Prev,
}
impl ContainerOp {
    pub fn reduction(self) -> Option<crate::ir::BinaryOp> {
        use crate::ir::BinaryOp;
        match self {
            Self::WideReduction { operator, .. } => Some(operator),
            Self::ReduceSum => Some(BinaryOp::Add),
            Self::ReduceProduct | Self::LegacyReduceProduct => Some(BinaryOp::Mul),
            Self::ReduceAnd | Self::LegacyReduceAnd => Some(BinaryOp::BitAnd),
            Self::ReduceOr => Some(BinaryOp::BitOr),
            Self::ReduceXor => Some(BinaryOp::BitXor),
            _ => None,
        }
    }
    pub fn mutates(self) -> bool {
        matches!(
            self,
            Self::Shuffle
                | Self::SwapNext
                | Self::Reverse
                | Self::Sort
                | Self::Rsort
                | Self::Set
                | Self::Clear
                | Self::Delete
                | Self::Insert
                | Self::PushFront
                | Self::PushBack
                | Self::PopFront
                | Self::PopBack
        )
    }
    pub fn result_type(self, layout: &ContainerLayout) -> (usize, bool) {
        match self {
            Self::WideReduction { field, .. } => (field.width as usize, field.signed),
            Self::Position { .. } => (64, true),
            Self::Equal | Self::CaseEqual => (1, false),
            Self::RefValue
            | Self::Get
            | Self::PopFront
            | Self::PopBack
            | Self::ReduceSum
            | Self::ReduceProduct
            | Self::ReduceAnd
            | Self::LegacyReduceProduct
            | Self::LegacyReduceAnd
            | Self::ReduceOr
            | Self::ReduceXor => (layout.width as usize, layout.signed),
            Self::BitSize { .. }
            | Self::Size
            | Self::Exists
            | Self::LowestKey
            | Self::HighestKey
            | Self::First
            | Self::Last
            | Self::Next
            | Self::Prev => (32, true),
            _ => (32, false),
        }
    }
}

/// The storage of an unpacked byte array assigned by a formatted scan.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ScanByteArray {
    /// Inline storage with the first declared element in the low byte.
    Fixed { width: usize },
    /// A heap sequence, optionally constrained to a fixed property length.
    Sequence {
        layout: ContainerLayout,
        size: Option<u64>,
    },
}

/// An operation on class objects (IEEE 1800-2023 clause 8). The analyzer
/// lays out each class and writes the layout into the operation, so the
/// frontend needs no class table.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ObjectOp {
    /// The container value without queue reference attachments, for value copies
    /// and event controls (IEEE 1800-2023 7.10.3, 9.4.2).
    ContainerValue,

    /// Sample both operands before comparing their active union payloads.
    TaggedEquality {
        width: usize,
    },
    /// Evaluate the first operand once. The second selects its checked
    /// payload, referring to the saved value by `ir::TAGGED_VALUE`.
    TaggedAccess {
        width: usize,
        signed: bool,
    },
    Randomize(celox_heap::randomization::Program),
    /// Solve the random variables in the arguments of the functions the
    /// constraints of the program call, as [`ObjectOp::Randomize`] takes its
    /// arguments, without changing the object: whether they have a solution
    /// (IEEE 1800-2023 18.5.11).
    SolveArguments(celox_heap::randomization::Program),
    /// The value of argument `0` of the last [`ObjectOp::SolveArguments`].
    ArgumentValue(u32),
    /// `std::randomize(v...) with { ... }` (IEEE 1800-2023 18.12.1): the
    /// variables in the first arguments, one field of the program each at
    /// its offset, solved in a new object and written back on success; the
    /// values the constraints read follow.
    ScopeRandomize(celox_heap::randomization::Program),
    /// Register the constraint program of class `0` for the objects of it
    /// that rand handles reach (IEEE 1800-2023 18.4).
    RegisterProgram(u32, celox_heap::randomization::Registered),
    /// Whether class `0` registered its constraint program.
    ProgramRegistered(u32),
    /// Register the static constraint blocks of class `0`: each block's
    /// index with the class that declares it, whose objects share its mode
    /// (IEEE 1800-2023 18.5.11).
    RegisterStaticBlocks(u32, Vec<(u32, u32)>),
    /// The number of objects the enabled rand object handles of the object
    /// in the argument refer to, whose pre_randomize hooks run (18.6.2);
    /// `VisitExpand` adds those of the visited object in the argument once
    /// its hook ran, giving the number of objects now; `VisitSolved` begins
    /// visits of the objects the last successful solve took, whose
    /// post_randomize hooks run; `Visit` gives the object at the index in
    /// the argument, and `VisitEnd` ends them.
    VisitBegin,
    VisitExpand,
    VisitSolved,
    Visit,
    VisitEnd,
    Container {
        op: ContainerOp,
        layout: ContainerLayout,
    },
    /// A new object of `class` with `size` zeroed bytes, whose handle
    /// properties are at the given offsets.
    New {
        class: u32,
        size: u32,
        handles: Vec<(u32, HandleProperty)>,
    },
    /// Read a property of the object in the argument.
    Load(ObjectField),
    /// Write the second argument into a property of the object in the first.
    Store(ObjectField),
    /// The run-time class of the object in the argument, 0 for `null`.
    ClassOf,
    /// Advance the object's independent RNG, returning 64 random bits.
    Random,
    /// Draw a domain index without replacement for the property at `offset`.
    RandomCyclic {
        offset: u32,
        count: u32,
    },
    /// Seed the object's RNG from the second argument.
    Seed,
    /// The state of the object's RNG, as a string (IEEE 1800-2023 18.13.4).
    GetRandstate,
    /// Restore the object's RNG from the string in the second argument
    /// (18.13.5).
    SetRandstate,
    /// Validate a receiver; a nonzero class also rejects unsupported dynamic
    /// dispatch through a base handle before randomizing its properties.
    Check(u32),
    /// Query or set the random mode of a property at its byte offset.
    ModeGet(u32, bool),
    ConstraintModeGet(u32),
    ConstraintModeSet(Option<u32>),
    ModeSet(u32),
    ModePush,
    ModePop,
    ModeSelect(u32, bool),
    ModeSelected(u32),
    /// A new object of the class of the object in the argument, with a copy
    /// of its properties (IEEE 1800-2023 8.12).
    Copy,
    /// A new record holding the flat structure value in the argument.
    Box(Record),
    /// The flat structure value of the record in the argument; `null` is
    /// the default value.
    Unbox(Record),
    /// An array locator method, see [`Locator`].
    Locator(Locator),
    /// A 7.12.3 reduction over a projected element. Arguments name the source,
    /// projection and its element, index and accumulator locals.
    ProjectedReduction {
        source: LocatorSource,
        op: ContainerOp,
        width: usize,
        signed: bool,
    },
    /// One-based runtime dimension selector and its possible integer results.
    /// A missing result denotes a dimension that is illegal to query (20.7).
    ArrayDimension,
    /// An unpacked array concatenation with a container item, see
    /// [`ContainerConcat`].
    Concat(Box<ContainerConcat>),
    /// A new synchronization object of a named event (15.5).
    NewEvent,
    /// A streaming concatenation of dynamically sized data, see [`StreamOp`].
    Stream(StreamOp),
    /// A scan's format operand carries the lexical scope in which its directives execute.
    ScanFormat {
        width: usize,
        /// Signed decimal exponent of the local time unit in scheduler ticks.
        time_unit_exponent: i32,
        options: Box<FormatOptions>,
    },
    /// A computed array passed to an open DPI formal (H.7.6). For a
    /// fixed array the only argument is its flat value or target in
    /// declaration order. A sequence with open packed elements has no
    /// fixed bounds and takes the handle, element width and four-state
    /// flag, so C can query the packed range even for a null handle.
    DpiArrayValue {
        width: usize,
        bounds: Vec<(i128, i128)>,
        strings: bool,
    },
    /// Writable byte array of a formatted scan. Its sole argument is the lvalue.
    ScanByteArray(ScanByteArray),
    /// The `%p` text of a container of unpacked structures, see
    /// [`AggregatePattern`].
    Pattern(AggregatePattern),
    /// Measure a container of unpacked records, including the current
    /// sizes of their dynamically sized members (IEEE 1800-2023 20.6.2).
    RecordArrayBits(Box<BitStreamSize>),
    /// An operation on covergroup coverage, see [`CoverageOp`].
    Coverage(CoverageOp),
}

/// An operation on the coverage of covergroups (IEEE 1800-2023 clause 19),
/// which the heap of the simulator keeps. A covergroup type is named by its
/// key (`celox_heap::coverage::type_key`), an instance by the handle of the
/// object its `new` returns. No operation reads or writes simulation state
/// or draws a random number.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CoverageOp {
    /// Whether the type of the key in the argument is registered.
    Registered,
    /// Register the type of the key in the argument with this descriptor,
    /// unless a type is registered under the key.
    Register(std::sync::Arc<celox_heap::coverage::TypeDescriptor>),
    /// A new instance of the type of the key in the argument: the handle of
    /// a new object of `class` with `size` zeroed bytes, whose handle
    /// properties are at the given offsets. Unlike [`ObjectOp::New`], the
    /// object's random state is not seeded, so constructing a covergroup
    /// draws no random number (18.14.1).
    New {
        class: u32,
        size: u32,
        handles: Vec<(u32, HandleProperty)>,
    },
    /// Build the bins of the instance in the argument from what its
    /// construction handed over: the number of warnings.
    Build,
    /// Whether the instance in the argument is built and collecting; a
    /// `null` handle is not (19.4).
    Sampling,
    /// Count the sample in progress in the bins of the instance in the
    /// argument: the number of illegal bins hit.
    SampleEnd,
    /// What `get_inst_coverage` gives (19.8) for the item in the second
    /// argument of the instance in the first; item 0 is the covergroup.
    InstCoverage { what: CoverageQuery },
    /// What `get_coverage` gives (19.8) for the item in the second argument
    /// of the type of the key in the first.
    TypeCoverage { what: CoverageQuery },
    /// What `$get_coverage` gives (19.9): the coverage of every covergroup
    /// type, as a `real`. It has no argument.
    Overall,
    /// Hand the construction of the instance in the first argument the
    /// value in the second as integral or real input `index` of the
    /// descriptor, in `width` bits.
    Input {
        index: u32,
        width: u32,
        signed: bool,
        float: Option<celox_heap::coverage::RealKind>,
    },
    /// Hand the construction of the instance in the first argument the
    /// string in the second as string input `index` of the descriptor.
    InputString { index: u32 },
    /// Keep the value in the second argument, of `width` bits, as formal
    /// `slot` of the instance in the first: an integral argument of the
    /// covergroup that its samples read (19.3).
    FormalSet { slot: u32, width: u32, signed: bool },
    /// The value [`CoverageOp::FormalSet`] kept as formal `slot` of the
    /// instance in the argument. `four_state` tells a value that may hold
    /// x or z bits.
    Formal {
        slot: u32,
        width: u32,
        signed: bool,
        four_state: bool,
    },
    /// Note the values of the `count` coverpoints from item `first` on for
    /// the sample in progress of the instance in the first argument. The
    /// second argument is their concatenation, `width` bits in all with the
    /// first item in the low bits. The third, where there is one, has a bit
    /// for each item, the first item's lowest: an item whose bit is clear
    /// is not sampled (its guard is false, 19.5). Without it all are.
    Points { first: u32, count: u32, width: u32 },
    /// Note the value in the second argument, of `width` bits, as that of
    /// coverpoint item `item` for the sample in progress of the instance in
    /// the first: a coverpoint wider than 64 bits or of a real type.
    Point {
        item: u32,
        width: u32,
        signed: bool,
        float: Option<celox_heap::coverage::RealKind>,
    },
    /// The text of the warnings of the last [`CoverageOp::Build`] or of the
    /// illegal bins of the last [`CoverageOp::SampleEnd`] of the instance
    /// in the argument, as a string.
    Message,
    /// Hand the construction of the instance in the first argument the
    /// value in the second, of `width` bits, as the next element of set
    /// `set` of the descriptor: an element of the array that is the values
    /// of a bin (19.5.1.2).
    SetPush {
        set: u32,
        width: u32,
        signed: bool,
        float: Option<celox_heap::coverage::RealKind>,
    },
    /// Go to the next value that `with` filter `filter` of the descriptor
    /// is to be asked about in the construction of the instance in the
    /// first argument (19.5.1.1): whether there is one. The second argument
    /// is whether the filter keeps the value it was at, which the first
    /// call of a construction does not read.
    FilterNext { filter: u32 },
    /// The value that filter `filter` is at in the construction of the
    /// instance in the argument, of `width` bits: what `item` names in the
    /// `with` expression. `four_state` tells a value that may hold x or z
    /// bits.
    FilterItem {
        filter: u32,
        component: u32,
        width: u32,
        signed: bool,
        four_state: bool,
        float: Option<celox_heap::coverage::RealKind>,
    },
    /// Note the predicate bits of coverpoint item `item` for the sample in
    /// progress of the instance in the first argument: the guards of its
    /// bins (19.5.1) and the `with` filters that are evaluated for the
    /// sampled value. The second argument is their concatenation, `count`
    /// bits with predicate 0 in the lowest.
    Predicates { item: u32, count: u32 },
    /// Start (`start`) or stop collecting for item `item` of the instance
    /// in the argument (19.8): item 0 is the covergroup.
    Collect { item: u32, start: bool },
    /// Assign the value in the second argument to member `option` of
    /// `option` of item `item` of the instance in the first (19.7):
    /// `set_inst_name` assigns `option.name` of the covergroup, item 0.
    SetOption {
        item: u32,
        option: celox_heap::coverage::OptionId,
    },
    /// Member `option` of `option` of item `item` of the instance in the
    /// argument (19.7, 19.10).
    GetOption {
        item: u32,
        option: celox_heap::coverage::OptionId,
    },
    /// Assign the value in the second argument to member `option` of
    /// `type_option` of item `item` of the type of the key in the first
    /// (19.7.1).
    SetTypeOption {
        item: u32,
        option: celox_heap::coverage::TypeOptionId,
    },
    /// Member `option` of `type_option` of item `item` of the type of the
    /// key in the argument (19.7.1, 19.10).
    GetTypeOption {
        item: u32,
        option: celox_heap::coverage::TypeOptionId,
    },
}

/// Which result of a coverage query (IEEE 1800-2023 19.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoverageQuery {
    /// The coverage in percent, a `real`.
    Real,
    /// The number of covered bins, an `int`.
    Covered,
    /// The number of bins, an `int`.
    Total,
}

impl CoverageOp {
    /// The width and signedness of the result.
    pub fn result_type(&self) -> (usize, bool) {
        match self {
            Self::Registered | Self::Sampling | Self::FilterNext { .. } => (1, false),
            Self::Register(_)
            | Self::New { .. }
            | Self::Build
            | Self::SampleEnd
            | Self::Input { .. }
            | Self::InputString { .. }
            | Self::FormalSet { .. }
            | Self::Points { .. }
            | Self::Point { .. }
            | Self::Message
            | Self::SetPush { .. }
            | Self::Predicates { .. }
            | Self::Collect { .. }
            | Self::SetOption { .. }
            | Self::SetTypeOption { .. } => (32, false),
            Self::GetOption { option, .. } => Self::option_type(option.kind()),
            Self::GetTypeOption { option, .. } => Self::option_type(option.kind()),
            Self::Formal { width, signed, .. } | Self::FilterItem { width, signed, .. } => {
                (*width as usize, *signed)
            }
            Self::InstCoverage { what } | Self::TypeCoverage { what } => match what {
                CoverageQuery::Real => (64, false),
                CoverageQuery::Covered | CoverageQuery::Total => (32, true),
            },
            Self::Overall => (64, false),
        }
    }

    /// The width and signedness of a member of `kind` (19.10): an `int`, a
    /// `bit`, the handle of a `string`, or a `real`.
    fn option_type(kind: celox_heap::coverage::OptionKind) -> (usize, bool) {
        match kind {
            celox_heap::coverage::OptionKind::Int => (32, true),
            celox_heap::coverage::OptionKind::Bit => (1, false),
            celox_heap::coverage::OptionKind::Text => (32, false),
            celox_heap::coverage::OptionKind::Real => (64, false),
        }
    }

    /// Whether the result is the handle of a `string`: the text of the
    /// warnings or illegal bins of an instance, or an option member that is
    /// a `string` (19.10).
    pub fn returns_string(&self) -> bool {
        use celox_heap::coverage::OptionKind;
        match self {
            Self::Message => true,
            Self::GetOption { option, .. } => option.kind() == OptionKind::Text,
            Self::GetTypeOption { option, .. } => option.kind() == OptionKind::Text,
            _ => false,
        }
    }

    /// Floating-point precision of the result, when the operation returns a
    /// `real` or `shortreal`.
    pub fn float_kind(&self) -> Option<celox_heap::coverage::RealKind> {
        use celox_heap::coverage::{OptionKind, RealKind};
        match self {
            Self::InstCoverage {
                what: CoverageQuery::Real,
            }
            | Self::TypeCoverage {
                what: CoverageQuery::Real,
            }
            | Self::Overall => Some(RealKind::Real),
            Self::GetTypeOption { option, .. } if option.kind() == OptionKind::Real => {
                Some(RealKind::Real)
            }
            Self::FilterItem { float, .. } => *float,
            _ => None,
        }
    }

    /// Whether the result is a `real` or `shortreal`.
    pub fn is_real(&self) -> bool {
        self.float_kind().is_some()
    }
}

/// The `%p` text of a container whose elements are unpacked structures
/// (IEEE 1800-2023 21.2.1.6): `'{` and `}` around the text of each element,
/// visited in order as an array locator method visits them. The arguments
/// are the array, the element and index locals, the string local that
/// collects the text, and the string expressions that start it, append the
/// first element, append each later one, and finish it, which read those
/// locals.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AggregatePattern {
    pub source: LocatorSource,
}

/// An operation on the heap stream of a streaming concatenation that holds
/// dynamically sized data (IEEE 1800-2023 11.4.14). A stream is a handle that
/// lives until the operation that converts it last, or [`StreamOp::Free`].
/// Which widths a stream converted to a fixed number of bits may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamSize {
    /// At most the target's: a fixed-size target takes the stream aligned
    /// to its left (11.4.14.3).
    Fits,
    /// Exactly the type's, for a bit-stream cast (6.24.3).
    Cast,
    /// Exactly the target's, for a dynamically sized array assigned to a
    /// fixed-size one (7.6).
    Assignment,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StreamOp {
    /// A new stream of the items in the arguments, see [`StreamPack`].
    Pack(Box<StreamPack>),
    /// Return the stream unchanged if it fills a whole number of elements
    /// of this width. Partial elements are a cast size error (6.24.3).
    CheckElements(u32),
    /// The stream in the argument as `width` bits, aligned to the left and
    /// filled with zeros; a stream wider than `width` bits, or one of
    /// another width where `size` requires exactly `width`, is a fault. The
    /// stream is freed.
    ToBits { width: usize, size: StreamSize },
    /// The stream in the argument as a new container, in as few elements as
    /// hold it; the stream is freed.
    ToContainer(ContainerLayout),
    /// Free the stream and store each wide packed element in a one-field record.
    ToWideContainer {
        layout: ContainerLayout,
        width: u32,
        four_state: bool,
    },
    /// The stream in the argument as a new string; the stream is freed.
    ToString,
    /// `width` unread bits of the stream in the first argument after the
    /// number in the second, which are not read.
    Peek(usize),
    /// Read `count` more bits of the stream in the argument: a fault past
    /// its end.
    Skip(usize),
    /// A new container with the unread bits of the stream in the argument
    /// but the last `reserve`, which are read.
    TakeRest {
        layout: ContainerLayout,
        reserve: usize,
    },
    /// A copy of the container in the second argument whose elements from
    /// the third argument, as many as the fourth, are read from the stream
    /// in the first.
    TakeRange(ContainerLayout, StreamRange),
    /// A new string with the unread bits of the stream in the argument but
    /// the last `reserve`, which are read.
    TakeString { reserve: usize },
    /// Free the stream in the argument.
    Free,
}

/// The items of a new heap stream, one or three arguments each, first
/// streamed first; the stream is then re-ordered by `slice` as a
/// [`Stream`] does, or for `unorder` put back in the order that re-ordering
/// would undo, after keeping the first `limit` bits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamPack {
    pub items: Vec<StreamItem>,
    pub slice: Option<usize>,
    pub unorder: bool,
    pub limit: Option<usize>,
}

/// The form of a `with [first ... second]` range of a queue or dynamic array
/// (IEEE 1800-2023 11.4.14.4), whose operands are evaluated once each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamRange {
    /// `[first +: second]`, and `[first]` with a second operand of 1.
    Up,
    /// `[first : second]`.
    Bounds,
    /// `[first -: second]`.
    Down,
}

/// An item of a [`StreamPack`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StreamItem {
    /// A fixed-size value.
    Bits(StreamArg),
    /// The bytes of a string.
    String,
    /// The elements of a container, or with `range` those that the second
    /// and third arguments select.
    Container {
        layout: ContainerLayout,
        range: Option<StreamRange>,
    },
    /// The elements of a container of integral values wider than 64 bits,
    /// each held in a record of one field of `width` bits, 4-state when
    /// `four_state`.
    WideContainer { width: u32, four_state: bool },
    /// The unread bits of another stream, which is freed.
    Stream,
}

impl StreamItem {
    /// The number of arguments of the item.
    pub fn arguments(self) -> usize {
        match self {
            Self::Container { range: Some(_), .. } => 3,
            _ => 1,
        }
    }
}

impl StreamOp {
    pub fn result_type(&self) -> (usize, bool) {
        match self {
            Self::ToBits { width, .. } | Self::Peek(width) => (*width, false),
            _ => (32, false),
        }
    }
}

impl ObjectOp {
    /// Memory arguments changed by a container operation, including traversal's ref index.
    pub fn writes_argument(&self, position: usize) -> bool {
        match self {
            Self::ScanByteArray(_) => position == 0,
            Self::ScopeRandomize(program) => position < program.fields.len(),
            Self::Container { op, .. } if op.mutates() => position == 0,
            Self::Container {
                op: ContainerOp::First | ContainerOp::Last | ContainerOp::Next | ContainerOp::Prev,
                ..
            } => position == 1,
            _ => false,
        }
    }

    /// The width and signedness of the result.
    pub fn result_type(&self) -> (usize, bool) {
        match self {
            Self::ContainerValue => (32, false),
            Self::ArrayDimension => (32, true),
            Self::Container { op, layout } => op.result_type(layout),
            Self::ProjectedReduction { width, signed, .. }
            | Self::TaggedAccess { width, signed } => (*width, *signed),
            Self::Random | Self::RandomCyclic { .. } => (64, false),
            Self::ProgramRegistered(_) | Self::TaggedEquality { .. } => (1, false),
            Self::ArgumentValue(_) => (64, false),
            Self::Randomize(_)
            | Self::SolveArguments(_)
            | Self::RegisterProgram(..)
            | Self::RegisterStaticBlocks(..)
            | Self::VisitBegin
            | Self::VisitExpand
            | Self::VisitSolved
            | Self::Visit
            | Self::VisitEnd
            | Self::Seed
            | Self::GetRandstate
            | Self::SetRandstate
            | Self::Check(_)
            | Self::ConstraintModeSet(_)
            | Self::ModeSet(_)
            | Self::ModePush
            | Self::ModePop
            | Self::ModeSelect(..)
            | Self::ModeSelected(_) => (32, false),
            // `std::randomize` returns an `int` (IEEE 1800-2023 18.12).
            Self::ScopeRandomize(_)
            | Self::ModeGet(..)
            | Self::ConstraintModeGet(_)
            | Self::RecordArrayBits(_) => (32, true),
            Self::Load(field) => (field.width as usize, field.signed),
            Self::Unbox(record) => (record.width(), false),
            Self::Stream(op) => op.result_type(),
            Self::DpiArrayValue { width, .. } | Self::ScanFormat { width, .. } => (*width, false),
            Self::ScanByteArray(ScanByteArray::Fixed { width }) => (*width, false),
            Self::ScanByteArray(ScanByteArray::Sequence { .. }) => (32, false),
            Self::Coverage(op) => op.result_type(),
            Self::New { .. }
            | Self::ClassOf
            | Self::Store(_)
            | Self::Copy
            | Self::Box(_)
            | Self::Locator(_)
            | Self::Concat(_)
            | Self::Pattern(_)
            | Self::NewEvent => (32, false),
        }
    }
}

impl fmt::Display for ObjectOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TaggedEquality { .. } => "tagged union comparison",
            Self::TaggedAccess { .. } => "tagged union member selection",
            Self::ArrayDimension => "array dimension query",
            Self::ContainerValue => "container value",
            Self::Container { .. } => "container operation",
            Self::Locator(_) => "array locator method",
            Self::ProjectedReduction { .. } => "array reduction with expression",
            Self::Pattern(_) => "assignment pattern text",
            Self::RecordArrayBits(_) => "record array bit-stream size",
            Self::Concat(_) => "unpacked array concatenation",
            Self::Stream(_) => "streaming concatenation",
            Self::DpiArrayValue { .. } => "DPI open array argument",
            Self::ScanFormat { .. } => "scan format",
            Self::ScanByteArray(_) => "scan byte array destination",
            Self::New { .. } => "new",
            Self::Load(_) => "property read",
            Self::Store(_) => "property write",
            Self::ClassOf => "class query",
            Self::Random => "object random bits",
            Self::Randomize(_) => "constrained object randomization",
            Self::ScopeRandomize(_) => "constrained scope randomization",
            Self::SolveArguments(_) => "solve of the arguments of constraint functions",
            Self::ArgumentValue(_) => "constraint function argument",
            Self::RegisterProgram(..) => "constraint program registration",
            Self::RegisterStaticBlocks(..) => "static constraint block registration",
            Self::ProgramRegistered(_) => "constraint program query",
            Self::VisitBegin => "begin randomization visits",
            Self::VisitSolved => "begin solved randomization visits",
            Self::VisitExpand => "expand randomization visits",
            Self::Visit => "randomization visit",
            Self::VisitEnd => "end randomization visits",
            Self::RandomCyclic { .. } => "object random cyclic index",
            Self::Seed => "object random seed",
            Self::GetRandstate => "object random state",
            Self::SetRandstate => "object random state update",
            Self::Check(_) => "object receiver check",
            Self::ModeGet(..) => "random mode query",
            Self::ConstraintModeGet(_) => "constraint mode query",
            Self::ConstraintModeSet(_) => "constraint mode update",
            Self::ModeSet(_) => "random mode update",
            Self::ModePush => "save random modes",
            Self::ModePop => "restore random modes",
            Self::ModeSelect(..) => "select random property",
            Self::ModeSelected(_) => "selected random property query",
            Self::Copy => "shallow copy",
            Self::Box(_) => "structure record",
            Self::Unbox(_) => "structure record read",
            Self::NewEvent => "new event",
            Self::Coverage(op) => match op {
                CoverageOp::Registered => "covergroup type query",
                CoverageOp::Register(_) => "covergroup type registration",
                CoverageOp::New { .. } => "covergroup new",
                CoverageOp::Build => "covergroup construction",
                CoverageOp::Sampling => "covergroup sampling query",
                CoverageOp::SampleEnd => "covergroup sample",
                CoverageOp::InstCoverage { .. } => "covergroup get_inst_coverage",
                CoverageOp::TypeCoverage { .. } => "covergroup get_coverage",
                CoverageOp::Overall => "$get_coverage",
                CoverageOp::Input { .. } | CoverageOp::InputString { .. } => {
                    "covergroup construction value"
                }
                CoverageOp::FormalSet { .. } => "covergroup argument store",
                CoverageOp::Formal { .. } => "covergroup argument read",
                CoverageOp::Points { .. } | CoverageOp::Point { .. } => "covergroup sample value",
                CoverageOp::Message => "covergroup message",
                CoverageOp::SetPush { .. } => "covergroup construction value",
                CoverageOp::FilterNext { .. } | CoverageOp::FilterItem { .. } => {
                    "covergroup bin filter"
                }
                CoverageOp::Predicates { .. } => "covergroup sample value",
                CoverageOp::Collect { start: true, .. } => "covergroup start",
                CoverageOp::Collect { start: false, .. } => "covergroup stop",
                CoverageOp::SetOption { .. } => "covergroup option assignment",
                CoverageOp::GetOption { .. } => "covergroup option",
                CoverageOp::SetTypeOption { .. } => "covergroup type_option assignment",
                CoverageOp::GetTypeOption { .. } => "covergroup type_option",
            },
        })
    }
}

/// What a [`Callee::Checked`] access checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccessCheck {
    /// A tagged union member is the active one (IEEE 1800-2023 11.9).
    TaggedMember,
    /// A virtual interface is not `null` (IEEE 1800-2023 25.9).
    VirtualInterface,
}

impl AccessCheck {
    /// The error a failed check reports.
    pub fn message(self) -> &'static str {
        match self {
            Self::TaggedMember => "tagged union member does not match the active tag",
            Self::VirtualInterface => "null virtual interface accessed",
        }
    }
}

/// The subroutine a call expression calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Callee {
    /// Check the first argument at runtime before evaluating/returning the second.
    Checked {
        width: usize,
        signed: bool,
        check: AccessCheck,
    },
    /// A table lookup with the arguments `selector, key, value, ...,
    /// default`: the value of the first key the selector matches with case
    /// equality, else the default, resized to `width` and `signed`. The
    /// selector is evaluated once. Used for enumerated type methods
    /// (IEEE 1800-2023 6.19.5).
    Lookup {
        width: usize,
        signed: bool,
    },
    /// A mux of a chandle or a fixed array. An ambiguous predicate
    /// defaults each unequal top-level element as a whole (11.4.11).
    /// Boxed to keep call expressions small.
    ElementConditional(Box<ConditionalLayout>),
    /// A user function or a DPI import, by its resolved name.
    Subroutine(String),
    System(SystemFunction),
    /// A string operation, see [`StringOp`].
    String(StringOp),
    /// A class object operation, see [`ObjectOp`].
    /// Boxed to keep call expressions small.
    Object(Box<ObjectOp>),
    /// A streaming concatenation of fixed-size data, see [`Stream`].
    Stream(Box<Stream>),
}

impl Callee {
    /// Formatting sites keep the instance of a copied subroutine for `%m`.
    pub(crate) fn format_options_mut(&mut self) -> Option<&mut FormatOptions> {
        match self {
            Self::String(StringOp::Format { options }) => Some(options),
            Self::Object(op) => match op.as_mut() {
                ObjectOp::ScanFormat { options, .. } => Some(options),
                _ => None,
            },
            _ => None,
        }
    }
}

/// A streaming concatenation of fixed-size data (IEEE 1800-2023 11.4.14),
/// as a permutation of the bits of its arguments. Each argument is
/// evaluated once.
///
/// A pack concatenates the arguments into the stream, re-orders it, and
/// aligns it to the left of the result, filling the rest with zeros
/// (11.4.14.1-2). An unpack (11.4.14.3) has one argument, the source, whose
/// most significant bits it puts back in the order that packing them would
/// undo. Either way the result is laid out as `targets`, first target in
/// the most significant bits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stream {
    /// The arguments, first streamed first.
    pub args: Vec<StreamArg>,
    /// The block size of `<<`, which reverses the order of the blocks
    /// sliced from the right (11.4.14.2); `None` for `>>`, which keeps the
    /// order.
    pub slice: Option<usize>,
    pub unpack: bool,
    /// The variables that receive the result, first in the most significant
    /// bits. Their `bits` are unused.
    pub targets: Vec<StreamArg>,
}

/// One part of a fixed-size streaming operand, in declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StreamField {
    /// Least significant source bit, or None for a nonexistent array element.
    pub lsb: Option<usize>,
    pub width: usize,
    /// Read a two-state field from shared four-state storage.
    pub two_state: bool,
}

impl StreamField {
    pub fn bits(lsb: usize, width: usize) -> Self {
        Self {
            lsb: Some(lsb),
            width,
            two_state: false,
        }
    }
}

/// An argument or target of a [`Stream`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamArg {
    /// The width the argument is evaluated at, or the target's width.
    pub width: usize,
    /// Selected ranges in streaming order. An empty list selects the whole operand.
    pub ranges: Vec<StreamField>,
    /// For a fixed-size unpacked array, the width of its elements: the value
    /// is in the array's layout, the first element in the least significant
    /// bits, and the stream holds the first element first.
    pub element: Option<usize>,
}

impl StreamArg {
    /// A packed value of `width` bits.
    pub fn packed(width: usize) -> Self {
        Self {
            width,
            ranges: Vec::new(),
            element: None,
        }
    }

    /// The bits the stream holds.
    pub fn stream_width(&self) -> usize {
        if self.ranges.is_empty() {
            self.width
        } else {
            self.ranges.iter().map(|range| range.width).sum()
        }
    }

    /// Bit ranges of this argument in the order in which they enter the stream.
    pub fn source_ranges(&self) -> Vec<StreamField> {
        if self.ranges.is_empty() {
            return self
                .elements(self.width)
                .into_iter()
                .map(|(lsb, width)| StreamField::bits(lsb, width))
                .collect();
        }
        self.ranges
            .iter()
            .flat_map(|field| {
                self.elements(field.width)
                    .into_iter()
                    .map(move |(offset, width)| StreamField {
                        lsb: field.lsb.map(|base| base + offset),
                        width,
                        two_state: field.two_state,
                    })
            })
            .collect()
    }

    /// The ranges `(lsb, width)` of a `size`-bit part of this value that
    /// reverse the order of its elements, most significant first; the
    /// whole part when it is not an array.
    pub fn elements(&self, size: usize) -> Vec<(usize, usize)> {
        match self.element {
            Some(element) if element < size => (0..size / element)
                .map(|index| (index * element, element))
                .collect(),
            _ => vec![(0, size)],
        }
    }
}

impl Stream {
    /// The width of the result.
    pub fn width(&self) -> usize {
        self.targets.iter().map(|target| target.width).sum()
    }

    /// The width of the stream.
    pub fn stream_width(&self) -> usize {
        if self.unpack {
            self.width()
        } else {
            self.args.iter().map(StreamArg::stream_width).sum()
        }
    }

    /// The bit ranges `(lsb, width)` of the stream that the re-ordered
    /// stream holds, most significant first, for a stream of `width` bits.
    pub fn blocks(&self, width: usize) -> Vec<(usize, usize)> {
        match self.slice {
            Some(size) if size < width => (0..width.div_ceil(size))
                .map(|block| {
                    let lsb = block * size;
                    (lsb, size.min(width - lsb))
                })
                .collect(),
            _ => vec![(0, width)],
        }
    }

    /// The result for constant arguments, when it fits a constant.
    pub fn evaluate(&self, args: &[i128]) -> Option<i128> {
        let (width, stream_width) = (self.width(), self.stream_width());
        if width >= 128
            || stream_width > width
            || self.args.iter().any(|arg| arg.width >= 128)
            || args.len() != self.args.len()
        {
            return None;
        }
        let bits = |value: u128, lsb: usize, width: usize| (value >> lsb) & ((1u128 << width) - 1);
        let reorder = |value: u128, ranges: Vec<(usize, usize)>| {
            ranges
                .into_iter()
                .fold(0, |out, (lsb, size)| (out << size) | bits(value, lsb, size))
        };
        let mut stream = 0u128;
        for (&value, arg) in args.iter().zip(&self.args) {
            for field in arg.source_ranges() {
                let part = match field.lsb {
                    Some(lsb) => bits(value as u128, lsb, field.width),
                    None if field.two_state => 0,
                    None => return None,
                };
                stream = (stream << field.width) | part;
            }
        }
        let ordered = if self.unpack {
            let stream = stream >> self.args[0].width.checked_sub(stream_width)?;
            // The re-ordered stream holds the blocks most significant first.
            let mut lsb = stream_width;
            let mut result = 0u128;
            for (block, size) in self.blocks(stream_width) {
                lsb -= size;
                result |= bits(stream, lsb, size) << block;
            }
            result
        } else {
            reorder(stream, self.blocks(stream_width)) << (width - stream_width)
        };
        let mut result = 0u128;
        let mut lsb = width;
        for target in &self.targets {
            lsb -= target.width;
            let value = bits(ordered, lsb, target.width);
            result = (result << target.width) | reorder(value, target.elements(target.width));
        }
        Some(result as i128)
    }
}

impl Callee {
    /// The name of the user subroutine, if this is not a system function.
    pub fn subroutine(&self) -> Option<&str> {
        match self {
            Self::Subroutine(name) => Some(name),
            Self::System(_)
            | Self::String(_)
            | Self::Object(_)
            | Self::Stream(_)
            | Self::Checked { .. }
            | Self::ElementConditional(_)
            | Self::Lookup { .. } => None,
        }
    }

    /// The system function, if this is one.
    pub fn system(&self) -> Option<SystemFunction> {
        match self {
            Self::Subroutine(_)
            | Self::String(_)
            | Self::Object(_)
            | Self::Stream(_)
            | Self::Checked { .. }
            | Self::ElementConditional(_)
            | Self::Lookup { .. } => None,
            Self::System(function) => Some(*function),
        }
    }

    /// The width and signedness of a call of a system function that is
    /// lowered as an integral operation; see [`SystemFunction::result_type`].
    pub fn result_type(&self) -> Option<(usize, bool)> {
        match self {
            Self::Checked { width, signed, .. } | Self::Lookup { width, signed } => {
                Some((*width, *signed))
            }
            Self::String(op) => Some(op.result_type()),
            Self::Object(op) => Some(op.result_type()),
            Self::ElementConditional(layout) => Some((layout.width, false)),
            Self::Stream(stream) => Some((stream.width(), false)),
            _ => self.system()?.result_type(),
        }
    }

    /// Rename a user subroutine with `rename`.
    pub fn map_subroutine(self, rename: impl FnOnce(String) -> String) -> Self {
        match self {
            Self::Checked { .. }
            | Self::ElementConditional(_)
            | Self::Lookup { .. }
            | Self::Stream(_) => self,
            Self::Subroutine(name) => Self::Subroutine(rename(name)),
            Self::System(function) => Self::System(function),
            Self::String(op) => Self::String(op),
            Self::Object(op) => Self::Object(op),
        }
    }

    /// Whether each call has an effect, so that copies of one call made by
    /// the analyzer must not run it twice: user subroutines may have side
    /// effects, as do the random number functions.
    pub fn is_effectful(&self) -> bool {
        !matches!(
            self,
            Self::ElementConditional(_) | Self::Lookup { .. } | Self::Stream(_)
        ) && self.system().is_none_or(SystemFunction::is_effectful)
    }
}

impl fmt::Display for Callee {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checked { .. } => f.write_str("tagged union access"),
            Self::ElementConditional(_) => f.write_str("element-wise conditional"),
            Self::Lookup { .. } => f.write_str("enumeration lookup"),
            Self::Subroutine(name) => f.write_str(name),
            Self::System(function) => f.write_str(function.name()),
            Self::String(op) => op.fmt(f),
            Self::Object(op) => op.fmt(f),
            Self::Stream(_) => f.write_str("streaming concatenation"),
        }
    }
}

/// Whether IEEE 1800-2023 defines the name as a task, a function, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemTfKind {
    Task,
    Function,
    /// Both forms exist, such as `$cast` (IEEE 1800-2023 6.24.2).
    TaskOrFunction,
}

/// Where a supported task may appear as a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementUse {
    /// In `always` processes and subroutines, but not in `initial` blocks.
    Procedural,
    /// Also in `initial` blocks.
    ProceduralAndInitial,
}

/// How the frontend supports a catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Unsupported,
    /// A function, in expressions and as a statement whose value is
    /// discarded, in any procedural body.
    Function(SystemFunction),
    /// The one-tick history function used when the enclosing assertion is
    /// clocked by the global clock (IEEE 1800-2023 16.9.4).
    GlobalHistory(SystemFunction),
    /// The sampled function at the tick that resolves a forward-looking property (16.9.4).
    GlobalFuture(SystemFunction),
    /// A task, as a statement where [`StatementUse`] allows.
    Task(SystemTask, StatementUse),
}

/// One system task or function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemTf {
    pub name: &'static str,
    pub kind: SystemTfKind,
    pub support: Support,
    /// The number of arguments Celox accepts, when the call is supported:
    /// at least `min_args`, and at most `max_args` if bounded.
    pub min_args: usize,
    pub max_args: Option<usize>,
}

impl SystemTf {
    /// Whether the call is supported in any position.
    pub fn is_supported(&self) -> bool {
        self.support != Support::Unsupported
    }

    /// "system task" or "system function", for diagnostics about a call in
    /// statement (`statement == true`) or expression position.
    pub fn noun(&self, statement: bool) -> &'static str {
        match (self.kind, statement) {
            (SystemTfKind::Task, _) | (SystemTfKind::TaskOrFunction, true) => "system task",
            (SystemTfKind::Function, _) | (SystemTfKind::TaskOrFunction, false) => {
                "system function"
            }
        }
    }
}

use StatementUse::{Procedural, ProceduralAndInitial};
use SystemTfKind::{Function, Task, TaskOrFunction};

/// A system task or function the frontend does not lower.
const fn unsupported(name: &'static str, kind: SystemTfKind) -> SystemTf {
    SystemTf {
        name,
        kind,
        support: Support::Unsupported,
        min_args: 0,
        max_args: None,
    }
}

/// A supported task.
const fn task(
    task: SystemTask,
    statement: StatementUse,
    min_args: usize,
    max_args: Option<usize>,
) -> SystemTf {
    SystemTf {
        name: task.name(),
        kind: Task,
        support: Support::Task(task, statement),
        min_args,
        max_args,
    }
}

use PlaFormat::{Array, Plane};
use PlaLogic::{And, Nand, Nor, Or};
use PlaTiming::{Async, Sync};

const fn pla(timing: PlaTiming, logic: PlaLogic, format: PlaFormat) -> SystemTf {
    task(
        SystemTask::Pla(PlaTask {
            timing,
            logic,
            format,
        }),
        ProceduralAndInitial,
        3,
        Some(3),
    )
}

/// A supported function.
const fn function(function: SystemFunction, min_args: usize, max_args: Option<usize>) -> SystemTf {
    SystemTf {
        name: function.name(),
        kind: Function,
        support: Support::Function(function),
        min_args,
        max_args,
    }
}

const fn global_sample(name: &'static str, support: Support) -> SystemTf {
    SystemTf {
        name,
        kind: Function,
        support,
        min_args: 1,
        max_args: Some(1),
    }
}

/// The catalog: IEEE 1800-2023 clauses 20 and 21 in order, then the names
/// other clauses define, then Annex D.
pub const SYSTEM_TFS: &[SystemTf] = &[
    // 20.2 Simulation control system tasks
    task(SystemTask::Finish, ProceduralAndInitial, 0, Some(1)),
    task(SystemTask::Stop, ProceduralAndInitial, 0, Some(1)),
    task(SystemTask::Exit, ProceduralAndInitial, 0, Some(0)),
    // 20.3 Simulation time system functions
    function(SystemFunction::Time, 0, Some(0)),
    function(SystemFunction::Stime, 0, Some(0)),
    function(SystemFunction::Realtime, 0, Some(0)),
    // 20.4 Timescale system tasks and system functions
    task(SystemTask::Printtimescale, ProceduralAndInitial, 0, Some(1)),
    task(SystemTask::Timeformat, ProceduralAndInitial, 0, Some(4)),
    function(SystemFunction::Timeunit, 0, Some(1)),
    function(SystemFunction::Timeprecision, 0, Some(1)),
    // 20.5 Conversion functions
    function(SystemFunction::Rtoi, 1, Some(1)),
    function(SystemFunction::Itor, 1, Some(1)),
    function(SystemFunction::Realtobits, 1, Some(1)),
    function(SystemFunction::Bitstoreal, 1, Some(1)),
    function(SystemFunction::Shortrealtobits, 1, Some(1)),
    function(SystemFunction::Bitstoshortreal, 1, Some(1)),
    // 11.7 Signed expressions
    function(SystemFunction::Signed, 1, Some(1)),
    function(SystemFunction::Unsigned, 1, Some(1)),
    // 6.24.2 Dynamic casting
    unsupported("$cast", TaskOrFunction),
    // 20.6 Data query functions
    function(SystemFunction::Typename, 1, Some(1)),
    function(SystemFunction::Bits, 1, Some(1)),
    function(SystemFunction::Isunbounded, 1, Some(1)),
    // 20.7 Array query functions
    function(SystemFunction::Dimensions, 1, Some(1)),
    function(SystemFunction::UnpackedDimensions, 1, Some(1)),
    function(SystemFunction::ArrayQuery(ArrayQuery::Left), 1, Some(2)),
    function(SystemFunction::ArrayQuery(ArrayQuery::Right), 1, Some(2)),
    function(SystemFunction::ArrayQuery(ArrayQuery::Low), 1, Some(2)),
    function(SystemFunction::ArrayQuery(ArrayQuery::High), 1, Some(2)),
    function(
        SystemFunction::ArrayQuery(ArrayQuery::Increment),
        1,
        Some(2),
    ),
    function(SystemFunction::Size, 1, Some(2)),
    // 20.8 Math functions
    function(SystemFunction::Clog2, 1, Some(1)),
    function(SystemFunction::Ln, 1, Some(1)),
    function(SystemFunction::Log10, 1, Some(1)),
    function(SystemFunction::Exp, 1, Some(1)),
    function(SystemFunction::Sqrt, 1, Some(1)),
    function(SystemFunction::Pow, 2, Some(2)),
    function(SystemFunction::Floor, 1, Some(1)),
    function(SystemFunction::Ceil, 1, Some(1)),
    function(SystemFunction::Sin, 1, Some(1)),
    function(SystemFunction::Cos, 1, Some(1)),
    function(SystemFunction::Tan, 1, Some(1)),
    function(SystemFunction::Asin, 1, Some(1)),
    function(SystemFunction::Acos, 1, Some(1)),
    function(SystemFunction::Atan, 1, Some(1)),
    function(SystemFunction::Atan2, 2, Some(2)),
    function(SystemFunction::Hypot, 2, Some(2)),
    function(SystemFunction::Sinh, 1, Some(1)),
    function(SystemFunction::Cosh, 1, Some(1)),
    function(SystemFunction::Tanh, 1, Some(1)),
    function(SystemFunction::Asinh, 1, Some(1)),
    function(SystemFunction::Acosh, 1, Some(1)),
    function(SystemFunction::Atanh, 1, Some(1)),
    // 20.9 Bit vector system functions
    function(SystemFunction::Countbits, 2, None),
    function(SystemFunction::Countones, 1, Some(1)),
    function(SystemFunction::Onehot, 1, Some(1)),
    function(SystemFunction::Onehot0, 1, Some(1)),
    function(SystemFunction::Isunknown, 1, Some(1)),
    // 20.10 Severity system tasks (and 20.10.1 elaboration severity system
    // tasks)
    task(SystemTask::Fatal, ProceduralAndInitial, 0, None),
    task(
        SystemTask::Severity(Severity::Error),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Severity(Severity::Warning),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Severity(Severity::Info),
        ProceduralAndInitial,
        0,
        None,
    ),
    // 20.11 Assertion control system tasks
    task(SystemTask::AssertOn, ProceduralAndInitial, 0, None),
    task(SystemTask::AssertOff, ProceduralAndInitial, 0, None),
    unsupported("$assertkill", Task),
    unsupported("$assertpasson", Task),
    unsupported("$assertpassoff", Task),
    unsupported("$assertfailon", Task),
    unsupported("$assertfailoff", Task),
    unsupported("$assertnonvacuouson", Task),
    unsupported("$assertvacuousoff", Task),
    unsupported("$assertcontrol", Task),
    // 20.12 Sampled value system functions
    function(SystemFunction::Sampled, 1, Some(1)),
    function(SystemFunction::Rose, 1, Some(2)),
    function(SystemFunction::Fell, 1, Some(2)),
    function(SystemFunction::Stable, 1, Some(2)),
    function(SystemFunction::Changed, 1, Some(2)),
    function(SystemFunction::Past, 1, Some(3)),
    global_sample("$past_gclk", Support::GlobalHistory(SystemFunction::Past)),
    global_sample("$rose_gclk", Support::GlobalHistory(SystemFunction::Rose)),
    global_sample("$fell_gclk", Support::GlobalHistory(SystemFunction::Fell)),
    global_sample(
        "$stable_gclk",
        Support::GlobalHistory(SystemFunction::Stable),
    ),
    global_sample(
        "$changed_gclk",
        Support::GlobalHistory(SystemFunction::Changed),
    ),
    global_sample(
        "$future_gclk",
        Support::GlobalFuture(SystemFunction::Sampled),
    ),
    global_sample("$rising_gclk", Support::GlobalFuture(SystemFunction::Rose)),
    global_sample("$falling_gclk", Support::GlobalFuture(SystemFunction::Fell)),
    global_sample(
        "$steady_gclk",
        Support::GlobalFuture(SystemFunction::Stable),
    ),
    global_sample(
        "$changing_gclk",
        Support::GlobalFuture(SystemFunction::Changed),
    ),
    // 40.3.2 Coverage system functions. Celox collects no code coverage,
    // so binding constant-folds them to their no-coverage results.
    function(SystemFunction::CoverageControl, 4, Some(4)),
    function(SystemFunction::CoverageGetMax, 3, Some(3)),
    function(SystemFunction::CoverageGet, 3, Some(3)),
    function(SystemFunction::CoverageMerge, 2, Some(2)),
    function(SystemFunction::CoverageSave, 2, Some(2)),
    function(SystemFunction::GetCoverage, 0, Some(0)),
    task(
        SystemTask::SetCoverageDbName,
        ProceduralAndInitial,
        1,
        Some(1),
    ),
    task(SystemTask::LoadCoverageDb, ProceduralAndInitial, 1, Some(1)),
    // 20.14 Probabilistic distribution functions
    function(SystemFunction::Random, 0, Some(1)),
    function(SystemFunction::DistUniform, 3, Some(3)),
    function(SystemFunction::DistNormal, 3, Some(3)),
    function(SystemFunction::DistExponential, 2, Some(2)),
    function(SystemFunction::DistPoisson, 2, Some(2)),
    function(SystemFunction::DistChiSquare, 2, Some(2)),
    function(SystemFunction::DistT, 2, Some(2)),
    function(SystemFunction::DistErlang, 3, Some(3)),
    // 20.15 Stochastic analysis tasks and functions
    task(
        SystemTask::Queue(celox_design::StochasticQueueOp::Initialize),
        ProceduralAndInitial,
        4,
        Some(4),
    ),
    task(
        SystemTask::Queue(celox_design::StochasticQueueOp::Add),
        ProceduralAndInitial,
        4,
        Some(4),
    ),
    task(
        SystemTask::Queue(celox_design::StochasticQueueOp::Remove),
        ProceduralAndInitial,
        4,
        Some(4),
    ),
    function(SystemFunction::QFull, 2, Some(2)),
    task(
        SystemTask::Queue(celox_design::StochasticQueueOp::Examine),
        ProceduralAndInitial,
        4,
        Some(4),
    ),
    // 20.16 Programmable logic array modeling system tasks
    pla(Async, And, Array),
    pla(Async, Nand, Array),
    pla(Async, Or, Array),
    pla(Async, Nor, Array),
    pla(Async, And, Plane),
    pla(Async, Nand, Plane),
    pla(Async, Or, Plane),
    pla(Async, Nor, Plane),
    pla(Sync, And, Array),
    pla(Sync, Nand, Array),
    pla(Sync, Or, Array),
    pla(Sync, Nor, Array),
    pla(Sync, And, Plane),
    pla(Sync, Nand, Plane),
    pla(Sync, Or, Plane),
    pla(Sync, Nor, Plane),
    // 20.17 Miscellaneous tasks and functions
    function(SystemFunction::System, 0, Some(1)),
    unsupported("$stacktrace", TaskOrFunction),
    // 21.2 Display system tasks
    task(
        SystemTask::Display(Radix::Decimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Display(Radix::Binary),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Display(Radix::Octal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Display(Radix::Hexadecimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Write(Radix::Decimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Write(Radix::Binary),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Write(Radix::Octal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Write(Radix::Hexadecimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Strobe(Radix::Decimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Strobe(Radix::Binary),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Strobe(Radix::Octal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Strobe(Radix::Hexadecimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Monitor(Radix::Decimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Monitor(Radix::Binary),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Monitor(Radix::Octal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Monitor(Radix::Hexadecimal),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(SystemTask::MonitorOn, ProceduralAndInitial, 0, Some(0)),
    task(SystemTask::MonitorOff, ProceduralAndInitial, 0, Some(0)),
    // 21.3 File input/output system tasks and system functions
    function(SystemFunction::Fopen, 1, Some(2)),
    task(SystemTask::Fclose, ProceduralAndInitial, 1, Some(1)),
    task(
        SystemTask::Fdisplay(Radix::Decimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fdisplay(Radix::Binary),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fdisplay(Radix::Octal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fdisplay(Radix::Hexadecimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fwrite(Radix::Decimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fwrite(Radix::Binary),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fwrite(Radix::Octal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fwrite(Radix::Hexadecimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fstrobe(Radix::Decimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fstrobe(Radix::Binary),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fstrobe(Radix::Octal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fstrobe(Radix::Hexadecimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fmonitor(Radix::Decimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fmonitor(Radix::Binary),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fmonitor(Radix::Octal),
        ProceduralAndInitial,
        1,
        None,
    ),
    task(
        SystemTask::Fmonitor(Radix::Hexadecimal),
        ProceduralAndInitial,
        1,
        None,
    ),
    // The binders convert `$swrite`, `$sformat` and `$sformatf` into string
    // operations (`StringOp::Format`) before consulting the catalog, which
    // rejects them anywhere else, such as in a constant expression.
    unsupported("$swrite", Task),
    unsupported("$swriteb", Task),
    unsupported("$swriteo", Task),
    unsupported("$swriteh", Task),
    unsupported("$sformat", Task),
    unsupported("$sformatf", Function),
    function(SystemFunction::Fgetc, 1, Some(1)),
    function(SystemFunction::Ungetc, 2, Some(2)),
    function(SystemFunction::Fgets, 2, Some(2)),
    function(SystemFunction::Fscanf, 2, None),
    function(SystemFunction::Sscanf, 2, None),
    function(SystemFunction::Fread, 2, Some(4)),
    function(SystemFunction::Ftell, 1, Some(1)),
    function(SystemFunction::Fseek, 3, Some(3)),
    function(SystemFunction::Rewind, 1, Some(1)),
    task(SystemTask::Fflush, ProceduralAndInitial, 0, Some(1)),
    function(SystemFunction::Ferror, 2, Some(2)),
    function(SystemFunction::Feof, 1, Some(1)),
    // 21.4 Loading memory array data from a file
    task(
        SystemTask::Readmem(MemoryFormat::Binary),
        ProceduralAndInitial,
        2,
        Some(4),
    ),
    task(
        SystemTask::Readmem(MemoryFormat::Hexadecimal),
        ProceduralAndInitial,
        2,
        Some(4),
    ),
    // 21.5 Writing memory array data to a file
    task(
        SystemTask::Writemem(MemoryFormat::Binary),
        ProceduralAndInitial,
        2,
        Some(4),
    ),
    task(
        SystemTask::Writemem(MemoryFormat::Hexadecimal),
        ProceduralAndInitial,
        2,
        Some(4),
    ),
    // 21.6 Command line input
    function(SystemFunction::TestPlusargs, 1, Some(1)),
    function(SystemFunction::ValuePlusargs, 2, Some(2)),
    // 21.7 Value change dump (VCD) files
    task(
        SystemTask::Vcd(VcdTask::File),
        ProceduralAndInitial,
        0,
        Some(1),
    ),
    task(
        SystemTask::Vcd(VcdTask::Vars),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Vcd(VcdTask::Off),
        ProceduralAndInitial,
        0,
        Some(0),
    ),
    task(
        SystemTask::Vcd(VcdTask::On),
        ProceduralAndInitial,
        0,
        Some(0),
    ),
    task(
        SystemTask::Vcd(VcdTask::All),
        ProceduralAndInitial,
        0,
        Some(0),
    ),
    task(
        SystemTask::Vcd(VcdTask::Limit),
        ProceduralAndInitial,
        1,
        Some(1),
    ),
    task(
        SystemTask::Vcd(VcdTask::Flush),
        ProceduralAndInitial,
        0,
        Some(0),
    ),
    task(
        SystemTask::Vcd(VcdTask::Ports),
        ProceduralAndInitial,
        0,
        None,
    ),
    task(
        SystemTask::Vcd(VcdTask::PortsOff),
        ProceduralAndInitial,
        0,
        Some(1),
    ),
    task(
        SystemTask::Vcd(VcdTask::PortsOn),
        ProceduralAndInitial,
        0,
        Some(1),
    ),
    task(
        SystemTask::Vcd(VcdTask::PortsAll),
        ProceduralAndInitial,
        0,
        Some(1),
    ),
    task(
        SystemTask::Vcd(VcdTask::PortsLimit),
        ProceduralAndInitial,
        1,
        Some(2),
    ),
    task(
        SystemTask::Vcd(VcdTask::PortsFlush),
        ProceduralAndInitial,
        0,
        Some(1),
    ),
    // 14.14 Global clocking
    unsupported("$global_clock", Function),
    // 16.14.7 Inferred clocking and disable functions
    unsupported("$inferred_clock", Function),
    unsupported("$inferred_disable", Function),
    // 18.13 Random number system functions and methods
    function(SystemFunction::Urandom, 0, Some(1)),
    function(SystemFunction::UrandomRange, 1, Some(2)),
    // Vendor query for the initialization RNG seed.
    function(SystemFunction::GetInitialRandomSeed, 0, Some(0)),
    // 32.9 Loading timing data from an SDF file
    task(SystemTask::SdfAnnotate, ProceduralAndInitial, 1, Some(7)),
    // Annex D Optional system tasks and system functions, which the standard
    // describes for information only
    unsupported("$countdrivers", Function),
    unsupported("$getpattern", Function),
    unsupported("$input", Task),
    unsupported("$key", Task),
    unsupported("$nokey", Task),
    unsupported("$list", Task),
    unsupported("$log", Task),
    unsupported("$nolog", Task),
    unsupported("$reset", Task),
    unsupported("$reset_count", Function),
    unsupported("$reset_value", Function),
    unsupported("$save", Task),
    unsupported("$restart", Task),
    unsupported("$incsave", Task),
    unsupported("$scale", Function),
    unsupported("$scope", Task),
    unsupported("$showscopes", Task),
    unsupported("$showvars", Task),
    task(
        SystemTask::Sreadmem(MemoryFormat::Binary),
        ProceduralAndInitial,
        4,
        None,
    ),
    task(
        SystemTask::Sreadmem(MemoryFormat::Hexadecimal),
        ProceduralAndInitial,
        4,
        None,
    ),
    // Veryl's immediate assertions, emitted into SystemVerilog as calls of
    // these names: `$assert(condition, message...)` ends the simulation when
    // the condition fails and `$assert_continue` reports and continues.
    task(SystemTask::Assert, Procedural, 1, None),
    task(SystemTask::AssertContinue, Procedural, 1, None),
];

/// The catalog entry for `name`, which includes the leading `$`.
pub fn lookup(name: &str) -> Option<&'static SystemTf> {
    SYSTEM_TFS.iter().find(|tf| tf.name == name)
}

/// The kind of procedural body a call statement is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    /// `always`, `always_comb`, or `always_ff`.
    Always,
    /// An `always` or `always_ff` that runs as a process: it suspends on
    /// its event control, as an initial body may, and it may call the
    /// procedural system tasks an always body may.
    Process,
    Initial,
    /// A final procedure, restricted to function statements (9.2.3).
    Final,
    /// A function or task.
    Subroutine,
}

/// Where a call is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallSite {
    Statement(Body),
    /// An operand of an expression, including a constant expression and the
    /// operand of `void'(...)`.
    Expression,
}

/// One argument of a call as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    /// An expression or a data type.
    Given,
    /// An omitted positional argument, as in `$display(a,,b)`.
    Omitted,
}

/// A supported system task or function, as [`check_call`] identifies a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemCall {
    Function(SystemFunction),
    Task(SystemTask),
}

impl SystemCall {
    /// The function, for a call in expression position.
    pub fn function(self) -> Option<SystemFunction> {
        match self {
            Self::Function(function) => Some(function),
            Self::Task(_) => None,
        }
    }
}

/// Check a call of `name` with `args` at `site` and identify it.
///
/// `args` is `None` for a call that binds its arguments by name.
pub fn check_call(
    name: &str,
    args: Option<&[Arg]>,
    site: CallSite,
) -> Result<SystemCall, AnalyzerError> {
    check_clocked_call(name, args, site, false)
}

fn check_clocked_call(
    name: &str,
    args: Option<&[Arg]>,
    site: CallSite,
    sampling_global_clock: bool,
) -> Result<SystemCall, AnalyzerError> {
    let tf = lookup(name).ok_or_else(|| AnalyzerError::UnknownSystemTf {
        name: name.to_string(),
    })?;
    let noun = tf.noun(matches!(site, CallSite::Statement(_)));
    let checked = match (site, tf.support) {
        (CallSite::Expression, _) if tf.kind == Task => {
            return Err(AnalyzerError::InvalidSystemTfCall {
                name: name.to_string(),
                detail: "a system task has no value".to_string(),
            });
        }
        (CallSite::Expression, Support::GlobalHistory(function)) if sampling_global_clock => {
            SystemCall::Function(function)
        }
        (
            CallSite::Statement(_),
            Support::Unsupported | Support::GlobalHistory(_) | Support::GlobalFuture(_),
        ) => {
            return Err(AnalyzerError::Unsupported(format!("{noun} `{name}`")));
        }
        (
            CallSite::Expression,
            Support::Unsupported
            | Support::GlobalHistory(_)
            | Support::GlobalFuture(_)
            | Support::Task(..),
        ) => {
            return Err(AnalyzerError::Unsupported(format!(
                "{noun} `{name}` in an expression"
            )));
        }
        (CallSite::Statement(Body::Initial), Support::Task(_, Procedural)) => {
            return Err(AnalyzerError::Unsupported(format!(
                "{noun} `{name}` inside an initial block"
            )));
        }
        (CallSite::Statement(_), Support::Task(task, _)) => SystemCall::Task(task),
        (_, Support::Function(function)) => SystemCall::Function(function),
    };
    let Some(args) = args else {
        return Err(AnalyzerError::Unsupported(format!(
            "named arguments of `{name}`"
        )));
    };
    let count = args.len();
    if count < tf.min_args || tf.max_args.is_some_and(|max| count > max) {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: name.to_string(),
            detail: format!("expected {}, found {count}", expected_arguments(tf)),
        });
    }
    // Functions require values, except the optional addressing operands of
    // `$fread` (21.3.4.4) and the number of ticks of `$past` (16.9.3). Tasks
    // such as `$display(a,,b)` may omit operands. Only the filename is
    // required for `$sdf_annotate` (32.9).
    let required = |position: usize| match checked {
        SystemCall::Task(
            SystemTask::SdfAnnotate | SystemTask::SetCoverageDbName | SystemTask::LoadCoverageDb,
        ) => position == 0,
        SystemCall::Task(SystemTask::Sreadmem(_) | SystemTask::Pla(_)) => true,
        SystemCall::Task(_) => false,
        SystemCall::Function(SystemFunction::Fread) => position < 2,
        SystemCall::Function(
            SystemFunction::Past
            | SystemFunction::Rose
            | SystemFunction::Fell
            | SystemFunction::Stable
            | SystemFunction::Changed,
        ) => position != 1,
        SystemCall::Function(_) => true,
    };
    if let Some(position) = args
        .iter()
        .enumerate()
        .position(|(position, arg)| *arg == Arg::Omitted && required(position))
    {
        return Err(AnalyzerError::InvalidSystemTfCall {
            name: name.to_string(),
            detail: format!("argument {} is omitted", position + 1),
        });
    }
    Ok(checked)
}

/// Check a call of `name` with `args` in expression position and identify
/// the function.
pub fn check_function_call(
    name: &str,
    args: Option<&[Arg]>,
) -> Result<SystemFunction, AnalyzerError> {
    check_sampled_function_call(name, args, false)
}

pub(crate) fn check_sampled_function_call(
    name: &str,
    args: Option<&[Arg]>,
    sampling_global_clock: bool,
) -> Result<SystemFunction, AnalyzerError> {
    match check_clocked_call(name, args, CallSite::Expression, sampling_global_clock)? {
        SystemCall::Function(function) => Ok(function),
        SystemCall::Task(_) => unreachable!("a task is rejected in expression position"),
    }
}

fn expected_arguments(tf: &SystemTf) -> String {
    let plural = |count: usize| if count == 1 { "argument" } else { "arguments" };
    match tf.max_args {
        Some(max) if max == tf.min_args => format!("{max} {}", plural(max)),
        Some(max) => format!("{} to {max} arguments", tf.min_args),
        None => format!("at least {} {}", tf.min_args, plural(tf.min_args)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdf_annotate_requires_only_the_filename() {
        use Arg::{Given, Omitted};
        let check = |args: &[Arg]| {
            check_call(
                "$sdf_annotate",
                Some(args),
                CallSite::Statement(Body::Initial),
            )
        };
        let mut args = [Omitted; 7];
        args[0] = Given;
        for count in 1..=args.len() {
            assert_eq!(
                check(&args[..count]).unwrap(),
                SystemCall::Task(SystemTask::SdfAnnotate)
            );
        }
        assert!(check(&[]).is_err());
        assert!(check(&[Omitted, Given]).is_err());
        assert!(check(&[Given; 8]).is_err());
        assert!(SystemTask::from_name(SystemTask::SdfPath.name()).is_none());
    }

    #[test]
    fn fread_allows_only_optional_address_operands_to_be_omitted() {
        use Arg::{Given, Omitted};
        for args in [
            vec![Given, Given, Omitted, Given],
            vec![Given, Given, Given, Omitted],
        ] {
            assert_eq!(
                check_function_call("$fread", Some(&args)).unwrap(),
                SystemFunction::Fread
            );
        }
        for args in [vec![Omitted, Given], vec![Given, Omitted]] {
            assert!(check_function_call("$fread", Some(&args)).is_err());
        }
        assert!(check_function_call("$fseek", Some(&[Given, Omitted, Given])).is_err());
    }

    #[test]
    fn names_are_unique_and_well_formed() {
        let mut names = fxhash::FxHashSet::default();
        for tf in SYSTEM_TFS {
            assert!(names.insert(tf.name), "duplicate entry {}", tf.name);
            assert!(tf.name.starts_with('$') && tf.name.len() > 1, "{}", tf.name);
            if let Some(max) = tf.max_args {
                assert!(tf.min_args <= max, "{}", tf.name);
            }
        }
    }

    #[test]
    fn supported_entries_round_trip_through_their_names() {
        for tf in SYSTEM_TFS {
            match tf.support {
                Support::Function(function) => {
                    assert_eq!(tf.kind, Function, "{}", tf.name);
                    assert_eq!(SystemFunction::from_name(tf.name), Some(function));
                }
                Support::Task(task, _) => {
                    assert_eq!(tf.kind, Task, "{}", tf.name);
                    assert_eq!(SystemTask::from_name(tf.name), Some(task));
                }
                Support::GlobalHistory(function) => {
                    assert_eq!(
                        check_sampled_function_call(tf.name, Some(&[Arg::Given]), true).unwrap(),
                        function
                    );
                    assert!(check_function_call(tf.name, Some(&[Arg::Given])).is_err());
                }
                Support::GlobalFuture(_) => {
                    assert!(
                        check_sampled_function_call(tf.name, Some(&[Arg::Given]), true).is_err()
                    );
                }
                Support::Unsupported => {}
            }
        }
    }
}
