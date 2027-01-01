//! Serializable scalar constraint programs shared by the SV compiler and heap.
//! The program carries no pointers or persistent solver state.
mod sampling;
use crate::{Fault, Handle, Heap};
use aplite::{
    Env, Limits, Scalar, Sort, Term, Verdict, and, boolv, bv, eq, ite, node, not, solve_seeded, var,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Field {
    pub offset: u32,
    pub width: u32,
    pub random: bool,
    /// The values a random enumeration property may take (IEEE 1800-2023
    /// 18.3); empty for others.
    #[serde(default)]
    pub domain: Vec<u64>,
    /// A `randc` property, which cycles through the values its constraints
    /// allow before repeating one (IEEE 1800-2023 18.4.2).
    #[serde(default)]
    pub cyclic: bool,
    /// A 4-state property of a 4-state simulation, which holds the
    /// complement of its value bits and then of its unknown-bit mask, so
    /// that zeroed bytes read as X: the solver gives it a 2-state value, and
    /// a constraint takes its value only while it has no X or Z bits (IEEE
    /// 1800-2023 18.3).
    #[serde(default)]
    pub four_state: bool,
}

impl Field {
    fn words(&self) -> usize {
        self.width.div_ceil(64).max(1) as usize
    }

    fn word_width(&self, word: usize) -> u32 {
        (self.width - word as u32 * 64).min(64)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Expr {
    /// Top-level named block predicate; inline predicates remain unconditional.
    Enabled {
        index: u32,
        value: Box<Expr>,
    },
    /// A soft constraint (IEEE 1800-2023 18.5.13), at the top of a
    /// program's constraint or of an [`Expr::Enabled`] one: the solver keeps
    /// it only when the hard constraints and the soft ones it kept of
    /// higher `priority` allow it, and otherwise treats it as true. The
    /// priorities of a program order its own soft constraints; those of an
    /// object the call solves through a rand handle are below them.
    Soft {
        priority: u64,
        value: Box<Expr>,
    },
    /// `disable soft` of random variable `variable`, an [`Expr::Field`] or
    /// [`Expr::Size`] (18.5.13.2): the soft constraints of lower `priority`
    /// in which the variable appears are discarded, or under a guard, while
    /// `condition` holds.
    DisableSoft {
        priority: u64,
        variable: Box<Expr>,
        #[serde(default)]
        condition: Option<Box<Expr>>,
    },
    Literal(u32, u64),
    /// A four-state value after unrolling: width, bits and X/Z mask.
    MaskedLiteral(u32, u64, u64),
    Field(usize),
    /// The class handle at this byte offset of the object, which no
    /// randomization changes: a guard compares it, such as with `null`
    /// (IEEE 1800-2023 18.5.13), as an integer of [`crate::HANDLE_BYTES`].
    Handle(u32),
    /// The size of array `0` of the program, a 32-bit `int` (IEEE 1800-2023
    /// 7.5.2, 7.10.2.1): a solver variable while the array is random and a
    /// constraint names its size (18.4).
    Size(usize),
    /// The elements of an array as a group in a solve-before order.
    /// The size is a separate operand, solved before the elements (18.5.8).
    OrderedElements(usize),
    /// `body` for each element of array `array` of the program, a state
    /// array whose elements are known when solving (IEEE 1800-2023
    /// 18.5.7.1): the conjunction of `body` for each, where
    /// [`Expr::Index`] and [`Expr::Element`] of the loop's `level` (its
    /// nesting, from 0 outermost) are the element's index and value.
    Foreach {
        array: usize,
        body: Box<Expr>,
    },
    /// `body` for some element of array `array` of the program, as
    /// [`Expr::Foreach`] loops over it: the disjunction of `body` for each,
    /// false without elements. An array in the set of `inside` stands for
    /// its elements (IEEE 1800-2023 11.4.13).
    Any {
        array: usize,
        body: Box<Expr>,
    },
    /// The index of the element of loop `level`, a 32-bit `int`.
    Index {
        level: u32,
    },
    /// Static rand property `0` of the class whose constraint names it (IEEE
    /// 1800-2023 18.4), its static rand properties numbered from those of
    /// its bases. Building a program solves each in a field after those of
    /// the class's properties, which the program names instead: a program
    /// never holds it.
    Static(usize),
    /// Solver variable `0` of the call, among those of every object it
    /// solves: a member of a loop element that is one of them. Only the
    /// unrolling of a loop makes it; a program never holds it.
    Solved(usize),
    /// The element of loop `level`, or with `member`, the `width`-bit
    /// property at that byte offset of the object the element refers to.
    Element {
        level: u32,
        member: Option<u32>,
        width: u32,
    },
    /// The sum of the elements of array `0` of the program, at their width
    /// (IEEE 1800-2023 7.12.3, 18.5.7.2).
    Sum(usize),
    /// The `width`-bit property at byte offset `member` of the object the
    /// handle at byte offset `handle` of the object refers to (IEEE
    /// 1800-2023 18.5.9), or with `input`, the handle that input of the call
    /// holds, as a static handle property's: its solver variable when the
    /// call solves that object, its value otherwise.
    Member {
        handle: u32,
        member: u32,
        width: u32,
        #[serde(default)]
        input: Option<usize>,
    },
    /// Element `index` of array `array` of the program, of `width` bits,
    /// outside a loop over it (IEEE 1800-2023 18.4, 18.5.8): its solver
    /// variable while the array is random, else its value, and the default
    /// value of the element type past the end of the array (7.4.5).
    ElementAt {
        array: usize,
        index: u64,
        width: u32,
    },
    /// Element of array `array` of the program, of `width` bits, at the
    /// position the unsigned 64-bit value of `index` gives, such as `i + 1`
    /// in a loop. A state expression is known before solving (18.5.12).
    /// Other positions are selected while solving. Invalid positions,
    /// including those with X or Z bits, read the default value (7.4.5).
    ElementOf {
        array: usize,
        index: Box<Expr>,
        width: u32,
    },
    /// Read-only scalar supplied by this call, never a solver variable.
    Input {
        index: usize,
        width: u32,
    },
    Resize {
        value: Box<Expr>,
        width: u32,
        signed: bool,
    },
    Unary {
        op: String,
        value: Box<Expr>,
    },
    Binary {
        op: String,
        left: Box<Expr>,
        right: Box<Expr>,
        signed: bool,
    },
    /// `base ** exponent` (IEEE 1800-2023 11.4.3), of the width of `base`,
    /// signed with `signed`, the exponent self-determined and signed with
    /// `exponent_signed`, by Table 11-4: 1 for a zero exponent, and for a
    /// negative one 1 of base 1, 1 or -1 of base -1 as the exponent is even
    /// or odd, X of base 0, 0 of every other base. A 2-state simulation,
    /// `two_state`, holds that X as 0. An X or Z operand bit makes every bit
    /// X.
    Power {
        base: Box<Expr>,
        exponent: Box<Expr>,
        signed: bool,
        exponent_signed: bool,
        #[serde(default)]
        two_state: bool,
    },
    /// The number of bits of `value` that are 1 with `ones`, 0 with `zeros`
    /// and X or Z with `unknown`, a 32-bit `int` (IEEE 1800-2023 20.9): the
    /// value of `$countbits`, `$countones`, and of the comparisons
    /// `$onehot`, `$onehot0` and `$isunknown` make of it. Its X and Z bits
    /// are counted or not, never unknown, so it has none.
    CountBits {
        value: Box<Expr>,
        ones: bool,
        zeros: bool,
        unknown: bool,
    },
    /// `value dist { ... }` (IEEE 1800-2023 18.5.3): true while `membership`
    /// is, the value being one of an item of nonzero weight. As a constraint
    /// of its own, the solver first tries one of `choices`, each an item's
    /// membership, picked by its weight.
    Dist {
        membership: Box<Expr>,
        choices: Vec<DistChoice>,
    },
    /// As `Member`, following the object handles at `through` in order
    /// before reading the final property.
    ChainedMember {
        handle: u32,
        through: Vec<u32>,
        member: u32,
        width: u32,
        input: Option<usize>,
    },
    /// Top-level variable ordering (IEEE 1800-2023 18.5.9). Each variable
    /// in `before` precedes every variable in `after`. Resolve members and
    /// array positions in the context of the call that applies the order.
    SolveBefore {
        before: Vec<Expr>,
        after: Vec<Expr>,
    },
    /// A member reached through an array of handles, or an element of
    /// another object's array. The two subscripts can occur together in
    /// `objects[i].child.values[j]`, where `through` contains `child`.
    IndexedMember {
        handle: u32,
        index: Option<Box<Expr>>,
        through: Vec<u32>,
        member: u32,
        element: Option<Box<Expr>>,
        width: u32,
        /// The scalar member stores complemented value and unknown planes.
        /// Its class need not participate in this randomize call.
        #[serde(default)]
        four_state: bool,
    },
    /// A side-effect-free function of its arguments alone. Its fields are
    /// argument variables, solved before this value participates (18.5.11).
    Function(Box<Expr>),
    /// Uniqueness constraint (IEEE 1800-2023 18.5.4): every expanded scalar
    /// and array/slice element takes a pairwise distinct value.
    Unique(Vec<UniqueItem>),
    /// `body` for each coordinate in the inclusive range `start..=end` (or
    /// descending `start` down to `end`), used for packed-dimension `foreach`
    /// loops (IEEE 1800-2023 12.7.3, 18.5.7.1).
    RangeForeach {
        start: i64,
        end: i64,
        body: Box<Expr>,
    },
    /// Bit/part select (IEEE 1800-2023 11.5.1). When `overlaps` holds,
    /// `offset` is the signed bit position of the result's low bit.
    DynamicSelect {
        value: Box<Expr>,
        source_width: u32,
        offset: Box<Expr>,
        width: u32,
        overlaps: Box<Expr>,
        /// An invalid index of a two-state vector reads as zero even in
        /// four-state simulation. A part-select always pads with X (11.5.1).
        zero_fill: bool,
    },
    /// Array reduction method (`sum`, `product`, `and`, `or`, `xor`) over
    /// `array`, combining `body` for each element at `width` bits (IEEE
    /// 1800-2023 7.12.3, 18.5.7.2).
    Reduce {
        array: usize,
        op: ReduceOp,
        body: Box<Expr>,
        width: u32,
        signed: bool,
    },
    /// A packed integral property wider than 64 bits, indexing
    /// [`Program::wide_fields`].
    WideField(usize),
    /// A wide (>64-bit) value backed by `width.div_ceil(64)` consecutive
    /// solver variables starting at `start`. Only created during unrolling.
    WideSolved {
        start: usize,
        width: u32,
    },
    /// A packed integral constant wider than 64 bits (little-endian 64-bit
    /// limbs).
    WideLiteral(u32, Vec<u64>),
    /// A four-state wide (>64-bit) value after unrolling: width, value limbs,
    /// and X/Z mask limbs.
    WideMaskedLiteral(u32, Vec<u64>, Vec<u64>),
    /// Ternary conditional `condition ? yes : no` (IEEE 1800-2023 11.4.11).
    Ite {
        condition: Box<Expr>,
        yes: Box<Expr>,
        no: Box<Expr>,
    },
    /// Bit-vector concatenation `{parts[0], parts[1], ...}` (MSB-first, total
    /// `width` bits, IEEE 1800-2023 11.4.12).
    Concat {
        parts: Vec<Expr>,
        width: u32,
    },
}

/// Array reduction operator for [`Expr::Reduce`] (IEEE 1800-2023 7.12.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ReduceOp {
    Sum,
    Product,
    And,
    Or,
    Xor,
    /// Like Product, but return zero on an empty array in compatibility mode.
    LegacyProduct,
    /// Like And, but return zero on an empty array in compatibility mode.
    LegacyAnd,
}

/// One member of an [`Expr::Unique`] constraint.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum UniqueItem {
    /// A single scalar variable, member, or array element.
    Scalar(Expr),
    /// All elements (or an inclusive storage-index slice) of array `array`.
    Array {
        array: usize,
        width: u32,
        #[serde(default)]
        range: Option<(u64, u64)>,
    },
}

/// An item of a distribution, by its membership and its weight: an
/// unsigned value (IEEE 1800-2023 18.5.3) of any size, as a `:=` range
/// weighs its weight times its size.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DistChoice {
    pub predicate: Expr,
    pub weight: num_bigint::BigUint,
    /// Multipliers read from the state of this call before solving.
    // Postcard encodes struct fields by position, including absent weights.
    #[serde(default)]
    pub state: Option<Box<DistState>>,
}

/// A nonconstant weight and/or the inclusive bounds of a range weighted
/// per value (`:=`). Both bounds have the comparison type of the distribution.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DistState {
    pub factor: Option<Expr>,
    pub bounds: Option<[Expr; 2]>,
    pub signed: bool,
}

impl DistState {
    fn multiplier(
        &self,
        mut read: impl FnMut(&Expr) -> Result<(u32, u64), String>,
    ) -> Result<num_bigint::BigUint, String> {
        // Even a signed weight contributes its unsigned representation.
        let factor = match &self.factor {
            Some(value) => read(value)?.1,
            None => 1,
        };
        let mut weight = num_bigint::BigUint::from(factor);
        if factor != 0
            && let Some([low, high]) = &self.bounds
        {
            // Flipping the sign bit maps a signed bound to its position
            // in ascending order. Compute the count before other constraints
            // exclude any values (IEEE 1800-2023 18.5.3).
            let mut position = |expr| {
                let (width, bits) = read(expr)?;
                Ok::<_, String>(if self.signed {
                    bits ^ (1 << (width - 1))
                } else {
                    bits
                })
            };
            let low = position(low)?;
            let high = position(high)?;
            weight *= match high.checked_sub(low) {
                Some(delta) => num_bigint::BigUint::from(delta) + 1u8,
                None => num_bigint::BigUint::ZERO,
            };
        }
        Ok(weight)
    }
}

/// The priority of a soft constraint among those of a randomize call: the
/// rank of its object (see `Heap::handle_ranks`), then its priority in its
/// program (IEEE 1800-2023 18.5.13.1).
type Rank = (Vec<u32>, u64);

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Program {
    pub fields: Vec<Field>,
    /// Packed properties drawn after a successful solve. Constraint expressions
    /// index only `fields`, so these independent draws cannot affect the model.
    // An empty vector still occupies a field in a Postcard checkpoint.
    #[serde(default)]
    pub wide_fields: Vec<Field>,
    pub constraints: Vec<Expr>,
    /// Byte offsets of the object's rand class handles and arrays of
    /// handles. The referenced objects' variables and constraints are
    /// solved together with this object's (IEEE 1800-2023 18.4).
    #[serde(default)]
    pub handles: Vec<u32>,
    /// The object's dynamic arrays and queues of integral elements whose
    /// size a constraint may name, and which are solved when random.
    #[serde(default)]
    pub arrays: Vec<Array>,
    /// The arguments of the functions the constraints call, in the order of
    /// the calls and their arguments, each converted to its formal (IEEE
    /// 1800-2023 18.5.11). The random variables in them are solved first
    /// ([`Heap::solve_arguments`]); the values of the calls are inputs of
    /// the solve of the rest.
    #[serde(default)]
    pub arguments: Vec<Expr>,
    /// The guard under which each argument is solved, by its position among
    /// [`Program::arguments`], none for one without: one whose guard is
    /// known not to hold before solving is none, as the call it is for is
    /// not made (IEEE 1800-2023 18.5.13). A random guard is solved with the
    /// arguments; one of a call whose arguments cannot be read, as through
    /// a null handle, is taken not to hold, and that call's arguments are
    /// none.
    #[serde(default)]
    pub argument_guards: Vec<Option<Expr>>,
    /// The inputs that hold 4-state values, each with the input that holds
    /// the mask of its X and Z bits, which are 0 in the value: a constraint
    /// may read only its other bits (IEEE 1800-2023 18.3).
    #[serde(default)]
    pub unknown_inputs: Vec<(usize, usize)>,
    /// True in 2-state simulation, where operations such as division by zero
    /// produce 0 instead of X (IEEE 1800-2023 11.4.3).
    #[serde(default)]
    pub two_state: bool,
}

/// The solution of a solve of arguments (see [`Heap::solve_arguments`]):
/// the object, the values of the random variables in the arguments by
/// solver variable, and the value of each argument.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Arguments {
    object: Handle,
    variables: Vec<(String, u64)>,
    values: Vec<u64>,
}

/// What a solve takes: every constraint, or only those that name no
/// variable but the random variables in the arguments of the functions the
/// constraints call (IEEE 1800-2023 18.5.11), or every constraint but those
/// on the elements of the random arrays whose size a constraint names too
/// and those that read a value of a call, whose sizes are solved first
/// (18.5.7.1). A call orders them so: its sizes, its arguments, the rest,
/// the latter two with the sizes of the first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    All,
    Arguments,
    Sizes,
}

enum SolveMode<'a> {
    SystemVerilog(Phase),
    /// One standalone scalar solve, with randomness supplied at draw time.
    Uniform(&'a mut dyn FnMut(&mut Heap, Handle) -> u64),
}

/// The sizes a solve of sizes gave the arrays of the randomize call of
/// `object`, by object and array (see [`Phase::Sizes`]): for the solve of
/// arguments, then the solve of the rest, or for the solve of the rest
/// once the solve of arguments `kept` them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Staged {
    object: Handle,
    kept: bool,
    sizes: fxhash::FxHashMap<(Handle, usize), usize>,
    // A size can be ordered after a field or a select. Save the original
    // operands because expanding arrays changes solver variable numbers.
    prior: Vec<(Handle, Expr, u64)>,
}

/// A dynamic array or queue property of a constraint program.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Array {
    /// The byte offset of the property, which holds the container handle.
    pub offset: u32,
    /// The heap parameter of the container (see [`crate::containers::parameter`]).
    pub layout: u64,
    /// The width of an element, 1 to 64 bits, for a random array.
    pub width: u32,
    pub random: bool,
    /// The values a random enumeration element may take (18.3); empty for
    /// others.
    #[serde(default)]
    pub domain: Vec<u64>,
    /// Bit width of a boxed integral element. Zero for inline elements.
    #[serde(default)]
    pub record_width: u32,
    /// A boxed logic element has a second plane for its X/Z mask.
    #[serde(default)]
    pub record_four_state: bool,
}

impl Array {
    fn words(&self) -> usize {
        self.record_width.div_ceil(64).max(1) as usize
    }

    fn word_width(&self, word: usize) -> u32 {
        if self.record_width == 0 {
            self.width
        } else {
            (self.record_width - word as u32 * 64).min(64)
        }
    }
}

/// The implementation bound for a size read only as a function argument,
/// with no size constraint of its own. Constrained sizes use ARRAY_SIZE_LIMIT.
const ARGUMENT_SIZE_LIMIT: u64 = 1 << 12;
/// The largest size a random array is resized to.
const ARRAY_SIZE_LIMIT: u64 = 1 << 24;
/// The number of sets of sizes a call tries for the random arrays whose
/// sizes it solves first (see `Heap::rejected_sizes`).
pub(crate) const SIZE_ATTEMPTS: usize = 8;

/// The objects a randomize call in progress runs the hooks of (IEEE
/// 1800-2023 18.6.2), in order, each once.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Visits {
    /// The object whose randomize call runs the hooks.
    root: Handle,
    pub(crate) objects: Vec<Handle>,
    seen: fxhash::FxHashSet<Handle>,
    /// Whether the visits discover the members, as pre_randomize visits do.
    discover: bool,
}

/// The program a class registers for the objects of it that rand handles
/// reach, see [`Heap::register_program`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Registered {
    Program(std::sync::Arc<Program>),
    /// The program of a class whose constraints read values only a
    /// randomize call of its own objects passes, as the values of the
    /// functions they call: an object of it that a rand handle reaches is
    /// unsupported, for `reason`, while the program's rand handles still
    /// lead the hooks of its own call to its members (18.6.2).
    Own {
        program: std::sync::Arc<Program>,
        reason: String,
    },
    /// The class has random variables or constraints the solver cannot
    /// take, for this reason.
    Unsupported(String),
}

/// Whether `term` is one of `values`, as a balanced tree so that a large
/// domain stays within the solver's depth limit.
fn member(term: &Term, width: u32, values: impl IntoIterator<Item = u64>) -> Term {
    fn all(mut terms: Vec<Term>) -> Term {
        match terms.len() {
            0 => boolv(true),
            1 => terms.pop().expect("one term"),
            len => {
                let right = terms.split_off(len / 2);
                and(all(terms), all(right))
            }
        }
    }
    let differs = values
        .into_iter()
        .map(|value| not(eq(term.clone(), bv(width, value))))
        .collect();
    not(all(differs))
}

/// The solver variables term `term` names.
fn term_variables(term: &Term) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    let mut seen = fxhash::FxHashSet::default();
    let mut pending = vec![term];
    while let Some(term) = pending.pop() {
        if !seen.insert(std::rc::Rc::as_ptr(&term.0)) {
            continue;
        }
        if let Some(name) = term.0.op.strip_prefix('@') {
            names.insert(name.to_owned());
        }
        pending.extend(&term.0.args);
    }
    names
}

/// The most values a randc cycle that no constraint relates to another
/// random variable has produced while the solver draws its value excluding
/// them, as for one held to a few values (UVM's `select_randc`); past them,
/// the values left that its constraints allow are listed instead.
const EXCLUDED: usize = 64;

/// The number of values in the cycle of randc `field`: the members of an
/// enumeration, which the cycle holds by their indices, or every value of
/// its width.
fn cycle_size(field: &Field) -> u64 {
    if field.domain.is_empty() {
        1 << field.width
    } else {
        field.domain.len() as u64
    }
}

/// The value of cycle entry `index` of randc `field`.
fn cycle_value(field: &Field, index: u64) -> u64 {
    if field.domain.is_empty() {
        index
    } else {
        field.domain[index as usize]
    }
}

/// The cycle entry of value `value` of randc `field`.
fn cycle_index(field: &Field, value: u64) -> Option<u64> {
    if field.domain.is_empty() {
        Some(value)
    } else {
        field
            .domain
            .iter()
            .position(|member| *member == value)
            .map(|index| index as u64)
    }
}

/// Join independent predicates as a balanced tree. Object and array
/// counts need not add to the nesting depth of a constraint.
fn conjunction(clauses: &[Term]) -> Term {
    match clauses {
        [] => boolv(true),
        [term] => term.clone(),
        _ => {
            let (left, right) = clauses.split_at(clauses.len() / 2);
            and(conjunction(left), conjunction(right))
        }
    }
}

fn is_shift(op: &str) -> bool {
    matches!(op, "<<" | "<<<" | ">>" | ">>>")
}

/// `a` shifted by `b` (IEEE 1800-2023 11.4.10): of the width of `a`, by
/// the unsigned amount `b` of any width, so that an amount of at least the
/// width shifts every bit out; `>>>` of a `signed` result fills with the sign.
fn shifted(op: &str, a: Term, b: Term, signed: bool) -> Term {
    let (Sort::Bv(width), Sort::Bv(amount)) = (a.0.sort.clone(), b.0.sort.clone()) else {
        unreachable!()
    };
    let wide = width.max(amount);
    let arithmetic = op == ">>>" && signed;
    let extend = |value: Term, from: u32, sign: bool| {
        if from == wide {
            value
        } else {
            let kind = if sign { "sign" } else { "zero" };
            node(
                Sort::Bv(wide),
                format!("(_ {kind}_extend {})", wide - from),
                vec![value],
            )
        }
    };
    let (a, b) = (extend(a, width, arithmetic), extend(b, amount, false));
    let shift = |name: &str, a: Term| node(Sort::Bv(wide), name, vec![a, b.clone()]);
    let not = |value: Term| node(Sort::Bv(wide), "bvnot", vec![value]);
    let value = match op {
        "<<" | "<<<" => shift("bvshl", a),
        // A negative value shifts in ones: the complement of the
        // complement shifted.
        _ if arithmetic => ite(
            node(Sort::Bool, "bvslt", vec![a.clone(), bv(wide, 0)]),
            not(shift("bvlshr", not(a.clone()))),
            shift("bvlshr", a),
        ),
        _ => shift("bvlshr", a),
    };
    if wide == width {
        value
    } else {
        node(
            Sort::Bv(width),
            format!("(_ extract {} 0)", width - 1),
            vec![value],
        )
    }
}

/// The arrays of the objects a call solves, by object and array: the first
/// solver variable of the elements of each random array a constraint names
/// the elements of, with their number, and the size of each array whose
/// size the call does not solve, a known value (IEEE 1800-2023 18.4).
#[derive(Default)]
struct Arrays {
    elements: fxhash::FxHashMap<(Handle, usize), (usize, usize)>,
    sizes: fxhash::FxHashMap<(Handle, usize), usize>,
    /// Starting solver variable index in `terms` for each constrained random
    /// wide property `(object, wide_field_index)`.
    wide_fields: fxhash::FxHashMap<(Handle, usize), usize>,
}

/// A soft constraint a call takes (IEEE 1800-2023 18.5.13): its rank, its
/// truth, the variables that appear in it, whether X or Z bits decide its
/// truth (see [`x_truth`]) and the weighted items of its distributions (see
/// [`weighted_items`]).
struct Soft {
    rank: Rank,
    constraint: Term,
    names: Vec<String>,
    unknown: Option<Term>,
    distributions: Vec<Vec<(Term, num_bigint::BigUint)>>,
}

/// The items of each distribution of `constraint`, also one under `if` or
/// `->`, or in a `foreach` one for each element, with their nonzero weights
/// (IEEE 1800-2023 18.5.3): each holds where a guard keeps the distribution
/// from applying.
fn weighted_items(
    constraint: &Expr,
    terms: &[Term],
    base: usize,
    sizes: &[Term],
    inputs: &[u64],
) -> Result<Vec<Vec<(Term, num_bigint::BigUint)>>, String> {
    let mut found = Vec::new();
    distributions_of(constraint, &mut Vec::new(), &mut found);
    found
        .into_iter()
        .map(|(guards, choices)| {
            // The distribution applies unless a guard holds.
            let mut skipped = boolv(false);
            for guard in guards {
                let guard = truth(guard.term(terms, base, sizes, inputs)?);
                skipped = not(and(not(skipped), not(guard)));
            }
            choices
                .iter()
                .filter(|choice| choice.weight != num_bigint::BigUint::ZERO)
                .map(|choice| {
                    let item = truth(choice.predicate.term(terms, base, sizes, inputs)?);
                    Ok((
                        not(and(not(skipped.clone()), not(item))),
                        choice.weight.clone(),
                    ))
                })
                .collect()
        })
        .collect()
}

/// The distributions of `constraint`, each with the operands whose truth
/// keeps it from applying: the other operand of each `||` above it, such as
/// the negated condition of an `if` or `->` (IEEE 1800-2023 18.5.6, 18.5.7).
fn distributions_of<'a>(
    constraint: &'a Expr,
    guards: &mut Vec<&'a Expr>,
    found: &mut Vec<(Vec<&'a Expr>, &'a [DistChoice])>,
) {
    match constraint {
        Expr::Dist { choices, .. } => found.push((guards.clone(), choices)),
        Expr::Binary {
            op, left, right, ..
        } if op == "&&" => {
            distributions_of(left, guards, found);
            distributions_of(right, guards, found);
        }
        Expr::Binary {
            op, left, right, ..
        } if op == "||" => {
            guards.push(left);
            distributions_of(right, guards, found);
            guards.pop();
            guards.push(right);
            distributions_of(left, guards, found);
            guards.pop();
        }
        _ => {}
    }
}

fn truth(value: Term) -> Term {
    let Sort::Bv(width) = value.0.sort else {
        unreachable!()
    };
    // Comparisons and logical operators produce a one-bit SV value via
    // boolean(). Reuse its predicate in guards and conjunctions. Wrapping
    // each nested condition in a second test for zero can exhaust the
    // solver's term budget on arrays of weighted choices.
    if width == 1
        && value.0.op == "ite"
        && let [condition, yes, no] = value.0.args.as_slice()
        && yes.0.op == "(_ bv1 1)"
        && no.0.op == "(_ bv0 1)"
    {
        return condition.clone();
    }
    if value.0.args.is_empty()
        && let Some(rest) = value.0.op.strip_prefix("(_ bv")
        && let Some((digits, _)) = rest.split_once(' ')
        && let Ok(n) = digits.parse::<u64>()
    {
        return boolv(n != 0);
    }
    not(eq(value, bv(width, 0)))
}
fn boolean(value: Term) -> Term {
    ite(value, bv(1, 1), bv(1, 0))
}

impl Expr {
    /// Object handles between the root handle and the terminal member.
    pub fn intermediate_handles(&self) -> &[u32] {
        match self {
            Self::ChainedMember { through, .. } | Self::IndexedMember { through, .. } => through,
            _ => &[],
        }
    }

    /// The expressions directly under this one, in order: the one traversal
    /// of the shape of a constraint, which every pass that treats each
    /// subexpression alike goes through, so that none misses a variant.
    pub fn children(&self) -> impl Iterator<Item = &Expr> {
        let mut ordered = None;
        let mut unique = None;
        let mut concat: Option<&[Expr]> = None;
        let mut third = None;
        let (first, second, choices): (Option<&Expr>, Option<&Expr>, &[DistChoice]) = match self {
            Self::Enabled { value, .. }
            | Self::Function(value)
            | Self::Soft { value, .. }
            | Self::Resize { value, .. }
            | Self::Unary { value, .. }
            | Self::CountBits { value, .. } => (Some(value), None, &[]),
            Self::Foreach { body, .. }
            | Self::Any { body, .. }
            | Self::RangeForeach { body, .. }
            | Self::Reduce { body, .. } => (Some(body), None, &[]),
            Self::DynamicSelect {
                value,
                offset,
                overlaps,
                ..
            } => {
                third = Some(overlaps.as_ref());
                (Some(value), Some(offset), &[])
            }
            Self::Ite { condition, yes, no } => {
                third = Some(no.as_ref());
                (Some(condition), Some(yes), &[])
            }
            Self::Concat { parts, .. } => {
                concat = Some(parts.as_slice());
                (None, None, &[])
            }
            Self::DisableSoft {
                variable,
                condition,
                ..
            } => (Some(variable), condition.as_deref(), &[]),
            Self::Binary { left, right, .. }
            | Self::Power {
                base: left,
                exponent: right,
                ..
            } => (Some(left), Some(right), &[]),
            Self::ElementOf { index, .. } => (Some(index), None, &[]),
            Self::IndexedMember { index, element, .. } => {
                (index.as_deref(), element.as_deref(), &[])
            }
            Self::Dist {
                membership,
                choices,
            } => (Some(membership), None, choices),
            Self::SolveBefore { before, after } => {
                ordered = Some(before.iter().chain(after));
                (None, None, &[])
            }
            Self::Unique(items) => {
                unique = Some(items.iter().filter_map(|item| match item {
                    UniqueItem::Scalar(expr) => Some(expr),
                    UniqueItem::Array { .. } => None,
                }));
                (None, None, &[])
            }
            Self::MaskedLiteral(..)
            | Self::Literal(..)
            | Self::WideLiteral(..)
            | Self::WideMaskedLiteral(..)
            | Self::Field(_)
            | Self::WideField(_)
            | Self::Handle(_)
            | Self::OrderedElements(_)
            | Self::Size(_)
            | Self::Index { .. }
            | Self::Static(_)
            | Self::Solved(_)
            | Self::WideSolved { .. }
            | Self::Element { .. }
            | Self::ElementAt { .. }
            | Self::Sum(_)
            | Self::Member { .. }
            | Self::ChainedMember { .. }
            | Self::Input { .. } => (None, None, &[]),
        };
        first
            .into_iter()
            .chain(second)
            .chain(third)
            .chain(choices.iter().flat_map(|choice| {
                std::iter::once(&choice.predicate).chain(
                    choice
                        .state
                        .iter()
                        .flat_map(|state| state.factor.iter().chain(state.bounds.iter().flatten())),
                )
            }))
            .chain(ordered.into_iter().flatten())
            .chain(unique.into_iter().flatten())
            .chain(concat.into_iter().flatten())
    }

    /// The expressions directly under this one, in order, to change (see
    /// [`Expr::children`]).
    pub fn children_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let mut ordered = None;
        let mut unique = None;
        let mut concat: Option<&mut [Expr]> = None;
        let mut third = None;
        let (first, second, choices): (Option<&mut Expr>, Option<&mut Expr>, &mut [DistChoice]) =
            match self {
                Self::Enabled { value, .. }
                | Self::Function(value)
                | Self::Soft { value, .. }
                | Self::Resize { value, .. }
                | Self::Unary { value, .. }
                | Self::CountBits { value, .. } => (Some(value), None, &mut []),
                Self::Foreach { body, .. }
                | Self::Any { body, .. }
                | Self::RangeForeach { body, .. }
                | Self::Reduce { body, .. } => (Some(body), None, &mut []),
                Self::DynamicSelect {
                    value,
                    offset,
                    overlaps,
                    ..
                } => {
                    third = Some(overlaps.as_mut());
                    (Some(value), Some(offset), &mut [])
                }
                Self::Ite { condition, yes, no } => {
                    third = Some(no.as_mut());
                    (Some(condition), Some(yes), &mut [])
                }
                Self::Concat { parts, .. } => {
                    concat = Some(parts.as_mut_slice());
                    (None, None, &mut [])
                }
                Self::DisableSoft {
                    variable,
                    condition,
                    ..
                } => (Some(variable), condition.as_deref_mut(), &mut []),
                Self::Binary { left, right, .. }
                | Self::Power {
                    base: left,
                    exponent: right,
                    ..
                } => (Some(left), Some(right), &mut []),
                Self::ElementOf { index, .. } => (Some(index), None, &mut []),
                Self::IndexedMember { index, element, .. } => {
                    (index.as_deref_mut(), element.as_deref_mut(), &mut [])
                }
                Self::Dist {
                    membership,
                    choices,
                } => (Some(membership), None, choices),
                Self::SolveBefore { before, after } => {
                    ordered = Some(before.iter_mut().chain(after));
                    (None, None, &mut [])
                }
                Self::Unique(items) => {
                    unique = Some(items.iter_mut().filter_map(|item| match item {
                        UniqueItem::Scalar(expr) => Some(expr),
                        UniqueItem::Array { .. } => None,
                    }));
                    (None, None, &mut [])
                }
                Self::MaskedLiteral(..)
                | Self::Literal(..)
                | Self::WideLiteral(..)
                | Self::WideMaskedLiteral(..)
                | Self::Field(_)
                | Self::WideField(_)
                | Self::Handle(_)
                | Self::OrderedElements(_)
                | Self::Size(_)
                | Self::Index { .. }
                | Self::Static(_)
                | Self::Solved(_)
                | Self::WideSolved { .. }
                | Self::Element { .. }
                | Self::ElementAt { .. }
                | Self::Sum(_)
                | Self::Member { .. }
                | Self::ChainedMember { .. }
                | Self::Input { .. } => (None, None, &mut []),
            };
        first
            .into_iter()
            .chain(second)
            .chain(third)
            .chain(choices.iter_mut().flat_map(|choice| {
                std::iter::once(&mut choice.predicate).chain(choice.state.iter_mut().flat_map(
                    |state| {
                        state
                            .factor
                            .iter_mut()
                            .chain(state.bounds.iter_mut().flatten())
                    },
                ))
            }))
            .chain(ordered.into_iter().flatten())
            .chain(unique.into_iter().flatten())
            .chain(concat.into_iter().flatten())
    }

    /// Whether this expression or one under it satisfies `test`.
    pub fn any(&self, test: &mut impl FnMut(&Expr) -> bool) -> bool {
        let mut stack = vec![self];
        while let Some(expr) = stack.pop() {
            if test(expr) {
                return true;
            }
            stack.extend(expr.children());
        }
        false
    }

    /// Apply `change` to this expression and then to each under what it
    /// leaves.
    pub fn rewrite(&mut self, change: &mut impl FnMut(&mut Expr)) {
        let mut stack = vec![self];
        while let Some(expr) = stack.pop() {
            change(expr);
            stack.extend(expr.children_mut());
        }
    }

    /// Whether the expression reads the solver variable of an object the
    /// call solves.
    fn mentions_solved(&self) -> bool {
        self.any(&mut |expr| matches!(expr, Self::Solved(_) | Self::WideSolved { .. }))
    }

    /// Whether the expression reads `Program::wide_fields[index]`.
    fn names_wide(&self, index: usize) -> bool {
        self.any(&mut |expr| matches!(expr, Self::WideField(i) if *i == index))
    }

    /// If this unrolled expression produces a packed value wider than 64 bits,
    /// return its bit width.
    fn wide_width(&self) -> Option<u32> {
        match self {
            Self::WideSolved { width, .. }
            | Self::WideLiteral(width, _)
            | Self::WideMaskedLiteral(width, _, _) => (*width > 64).then_some(*width),
            Self::Resize { width, .. }
            | Self::DynamicSelect { width, .. }
            | Self::Concat { width, .. } => (*width > 64).then_some(*width),
            Self::Ite { yes, no, .. } => yes.wide_width().or_else(|| no.wide_width()),
            Self::Unary { op, value } => {
                if matches!(op.as_str(), "~" | "-" | "two_state") {
                    value.wide_width()
                } else {
                    None
                }
            }
            Self::Binary {
                op, left, right, ..
            } => {
                if matches!(
                    op.as_str(),
                    "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | "<->"
                ) {
                    None
                } else if is_shift(op) {
                    // The count is self-determined (11.4.10, 11.6.1).
                    left.wide_width()
                } else {
                    left.wide_width().or_else(|| right.wide_width())
                }
            }
            Self::Function(inner) => inner.wide_width(),
            _ => None,
        }
    }

    /// Recover the separate preferences of a foreach after unrolling.
    /// Only the conjunction joining iterations is split. A conjunction
    /// within one soft expression is one indivisible preference.
    fn soft_preferences(self, preferences: &mut Vec<(u64, Expr)>) -> Result<(), String> {
        match self {
            Self::Soft { priority, value } => preferences.push((priority, *value)),
            Self::Binary {
                op, left, right, ..
            } if op == "&&" => {
                left.soft_preferences(preferences)?;
                right.soft_preferences(preferences)?;
            }
            // The parser encodes an enclosing guard as !guard || body.
            Self::Binary {
                op, left, right, ..
            } if op == "||" => {
                let mut guarded = Vec::new();
                right.soft_preferences(&mut guarded)?;
                preferences.extend(guarded.into_iter().map(|(priority, value)| {
                    (
                        priority,
                        Self::Binary {
                            op: op.clone(),
                            left: left.clone(),
                            right: Box::new(value),
                            signed: false,
                        },
                    )
                }));
            }
            Self::Literal(1, 1) => {} // Empty loop.
            _ => return Err("invalid soft constraint loop".into()),
        }
        Ok(())
    }

    /// Whether the expression names the elements of array `index`: a loop
    /// over it or its sum.
    fn names_elements(&self, index: usize) -> bool {
        self.any(&mut |expr| match expr {
            Self::OrderedElements(array)
            | Self::Sum(array)
            | Self::Reduce { array, .. }
            | Self::ElementAt { array, .. }
            | Self::ElementOf { array, .. }
            | Self::Foreach { array, .. }
            | Self::Any { array, .. } => *array == index,
            Self::Unique(items) => items
                .iter()
                .any(|item| matches!(item, UniqueItem::Array { array, .. } if *array == index)),
            _ => false,
        })
    }

    /// What the constraint implies without the parts `drop` holds for: a
    /// conjunct of `&&` that is no such part, `||` of what each operand
    /// implies, and none for one that implies nothing.
    fn without(&self, drop: &mut dyn FnMut(&Expr) -> bool) -> Option<Expr> {
        match self {
            Self::Binary {
                op,
                left,
                right,
                signed,
            } if op == "&&" || op == "||" => {
                let (left, right) = (left.without(drop), right.without(drop));
                match (op.as_str(), left, right) {
                    (_, Some(left), Some(right)) => Some(Self::Binary {
                        op: op.clone(),
                        left: Box::new(left),
                        right: Box::new(right),
                        signed: *signed,
                    }),
                    ("&&", Some(one), None) | ("&&", None, Some(one)) => Some(one),
                    _ => None,
                }
            }
            Self::Soft { priority, value } => value.without(drop).map(|value| Self::Soft {
                priority: *priority,
                value: Box::new(value),
            }),
            Self::SolveBefore { before, after } => {
                // Each pair is a separate order. Defer only pairs involving
                // elements whose size has yet to be solved (18.5.8, 18.5.9).
                let mut retained = |operands: &[Expr]| {
                    operands
                        .iter()
                        .filter(|operand| !drop(operand))
                        .cloned()
                        .collect::<Vec<_>>()
                };
                let before = retained(before);
                let after = retained(after);
                (!before.is_empty() && !after.is_empty())
                    .then_some(Self::SolveBefore { before, after })
            }
            expr if drop(expr) => None,
            expr => Some(expr.clone()),
        }
    }

    /// The solver variables that appear in the unrolled expression of the
    /// object whose fields are the variables from `base` on and whose array
    /// sizes are those from `size_base` on, by name.
    fn variables(&self, base: usize, size_base: usize, names: &mut Vec<String>) {
        let mut stack = vec![self];
        while let Some(expr) = stack.pop() {
            match expr {
                Self::Field(index) => names.push((base + index).to_string()),
                Self::Solved(index) => names.push(index.to_string()),
                Self::WideSolved { start, width } => {
                    for word in 0..width.div_ceil(64) as usize {
                        names.push((start + word).to_string());
                    }
                }
                Self::Size(index) => names.push(format!("s{}", size_base + index)),
                Self::DisableSoft { variable, .. } => stack.push(variable),
                Self::Dist { membership, .. } => stack.push(membership),
                _ => {
                    let start = stack.len();
                    stack.extend(expr.children());
                    stack[start..].reverse();
                }
            }
        }
    }

    /// Whether the expression reads an input from index `first` on.
    pub fn reads_input_from(&self, first: usize) -> bool {
        self.any(&mut |expr| {
            matches!(expr, Self::Input { index, .. } | Self::Member { input: Some(index), .. } | Self::ChainedMember { input: Some(index), .. } if *index >= first)
        })
    }

    /// Whether the expression names the size of array `index`, a guard of
    /// `disable soft` among what it reads, as any guard.
    fn names_size(&self, index: usize) -> bool {
        self.any(&mut |expr| matches!(expr, Self::Size(array) if *array == index))
    }

    /// The term of the constraint of the object whose fields are those of
    /// `terms` from `base` on.
    fn term(
        &self,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
    ) -> Result<Term, String> {
        self.four_state(terms, base, sizes, inputs, &Unknown::default())
            .map(|(value, _)| value)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_dynamic_select(
        value: &Expr,
        offset: &Expr,
        width: u32,
        overlaps: &Expr,
        zero_fill: bool,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<WideTerm, String> {
        let src = value.wide_four_state(terms, base, sizes, inputs, unknown)?;
        let (off, moff) = offset.four_state(terms, base, sizes, inputs, unknown)?;
        let (ib, mib) = overlaps.four_state(terms, base, sizes, inputs, unknown)?;
        if width == 0
            || width > src.width
            || src.width > 65_536
            || width_of(&off) < src.width.min(64)
        {
            return Err("invalid dynamic packed select width".into());
        }
        // An unknown position reads as missing, even if its value bits
        // alone would point into the source (IEEE 1800-2023 11.5.1).
        let mut ok = truth(ib);
        for mask in [moff, mib].into_iter().flatten() {
            ok = and(ok, eq(mask.clone(), bv(width_of(&mask), 0)));
        }
        let select = |limbs: Vec<Term>| {
            dynamic_slice(limbs, src.width, &off, width)
                .into_iter()
                .map(|limb| {
                    let zero = bv(width_of(&limb), 0);
                    ite(ok.clone(), limb, zero)
                })
                .collect()
        };
        let limbs = select(src.limbs);
        let masks = if unknown.two_state || zero_fill {
            src.masks.map(select)
        } else {
            // Shift known bits with zero fill so only missing bits become X.
            let invert = |limbs: Vec<Term>| {
                limbs
                    .into_iter()
                    .map(|limb| node(limb.0.sort.clone(), "bvnot", vec![limb]))
                    .collect()
            };
            let mask = src.masks.unwrap_or_else(|| WideTerm::zero(src.width).limbs);
            Some(invert(select(invert(mask))))
        };
        Ok(WideTerm {
            width,
            limbs,
            masks,
        })
    }

    #[inline(never)]
    fn four_state_unary_reduction(
        op: &str,
        value: Term,
        mask: Option<Term>,
    ) -> Result<(Term, Option<Term>), String> {
        let width = width_of(&value);
        let invert_bv = |t: Term| node(t.0.sort.clone(), "bvnot", vec![t]);
        let band_bv = |a: Term, b: Term| node(a.0.sort.clone(), "bvand", vec![a, b]);
        Ok(match op {
            "&" | "~&" => {
                let all_ones = eq(value.clone(), bv(width, low(width)));
                let res = boolean(if op == "&" { all_ones } else { not(all_ones) });
                let out_mask = mask.map(|m| {
                    let known_zero = not_zero(&band_bv(invert_bv(value), invert_bv(m.clone())));
                    boolean(and(not(known_zero), not_zero(&m)))
                });
                (res, out_mask)
            }
            "|" | "~|" => {
                let any_one = not_zero(&value);
                let res = boolean(if op == "|" { any_one } else { not(any_one) });
                let out_mask = mask.map(|m| {
                    let known_one = not_zero(&band_bv(value, invert_bv(m.clone())));
                    boolean(and(not(known_one), not_zero(&m)))
                });
                (res, out_mask)
            }
            "^" | "~^" | "^~" => {
                let mut bits: Vec<Term> = (0..width)
                    .map(|i| {
                        if width == 1 {
                            value.clone()
                        } else {
                            node(
                                Sort::Bv(1),
                                format!("(_ extract {i} {i})"),
                                vec![value.clone()],
                            )
                        }
                    })
                    .collect();
                while bits.len() > 1 {
                    let mut next = Vec::with_capacity(bits.len().div_ceil(2));
                    let mut iter = bits.into_iter();
                    while let Some(a) = iter.next() {
                        next.push(match iter.next() {
                            Some(b) => node(Sort::Bv(1), "bvxor", vec![a, b]),
                            None => a,
                        });
                    }
                    bits = next;
                }
                let parity = bits.pop().unwrap_or_else(|| bv(1, 0));
                let res = if op == "^" { parity } else { invert_bv(parity) };
                (res, mask.map(|m| boolean(not_zero(&m))))
            }
            _ => return Err("invalid constraint unary operation".into()),
        })
    }

    #[inline(never)]
    fn four_state_divrem(
        op: &str,
        a: Term,
        b: Term,
        right: &Expr,
        signed: bool,
        mask: &mut Option<Term>,
        two_state: bool,
    ) -> Term {
        let width = width_of(&a);
        let const_divisor = const_expr_bits(right).and_then(|(cw, cv)| (cw == width).then_some(cv));
        if let Some(n) = const_divisor {
            if n == 0 {
                if !two_state {
                    *mask = Some(bv(width, low(width)));
                }
                bv(width, 0)
            } else if n.is_power_of_two() && (!signed || n.trailing_zeros() + 1 < width) {
                if op == "/" {
                    let shift = |a| {
                        node(
                            Sort::Bv(width),
                            "bvlshr",
                            vec![a, bv(width, n.trailing_zeros() as u64)],
                        )
                    };
                    if signed {
                        let negate = |a| node(Sort::Bv(width), "bvsub", vec![bv(width, 0), a]);
                        ite(
                            node(Sort::Bool, "bvslt", vec![a.clone(), bv(width, 0)]),
                            negate(shift(negate(a.clone()))),
                            shift(a),
                        )
                    } else {
                        shift(a)
                    }
                } else {
                    let rem_mask = bv(width, n - 1);
                    let low_bits = |a| node(Sort::Bv(width), "bvand", vec![a, rem_mask.clone()]);
                    if signed {
                        let negate = |a| node(Sort::Bv(width), "bvsub", vec![bv(width, 0), a]);
                        ite(
                            node(Sort::Bool, "bvslt", vec![a.clone(), bv(width, 0)]),
                            negate(low_bits(negate(a.clone()))),
                            low_bits(a),
                        )
                    } else {
                        low_bits(a)
                    }
                }
            } else {
                let smt_op = match (op, signed) {
                    ("/", false) => "bvudiv",
                    ("/", true) => "bvsdiv",
                    ("%", false) => "bvurem",
                    _ => "bvsrem",
                };
                node(Sort::Bv(width), smt_op, vec![a, bv(width, n)])
            }
        } else {
            let is_zero = eq(b.clone(), bv(width, 0));
            let smt_op = match (op, signed) {
                ("/", false) => "bvudiv",
                ("/", true) => "bvsdiv",
                ("%", false) => "bvurem",
                _ => "bvsrem",
            };
            let raw = node(Sort::Bv(width), smt_op, vec![a, b]);
            if !two_state {
                let zero_mask = ite(is_zero.clone(), bv(width, low(width)), bv(width, 0));
                *mask = Some(match mask.take() {
                    Some(existing) => node(Sort::Bv(width), "bvor", vec![existing, zero_mask]),
                    None => zero_mask,
                });
            }
            ite(is_zero, bv(width, 0), raw)
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_resize(
        value: &Expr,
        width: u32,
        signed: bool,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        // Fold constant unsigned right-shift + truncation directly into
        // `(_ extract hi lo)` so Aplite's affine / offset / quota fast
        // paths see extracted bit slices instead of barrel shifts.
        if let Self::Binary {
            op,
            left,
            right,
            signed: false,
        } = value
            && op == ">>"
            && let Some((_, shift)) = const_expr_bits(right)
        {
            let (lv, lm) = left.four_state(terms, base, sizes, inputs, unknown)?;
            let src_w = width_of(&lv);
            if shift < u64::from(src_w) && shift + u64::from(width) <= u64::from(src_w) {
                let lo = shift as u32;
                let hi = lo + width - 1;
                let extract = |t: Term| {
                    if lo == 0 && width == src_w {
                        t
                    } else {
                        node(Sort::Bv(width), format!("(_ extract {hi} {lo})"), vec![t])
                    }
                };
                return Ok((extract(lv), lm.map(extract)));
            }
        }
        let (value, mask) = value.four_state(terms, base, sizes, inputs, unknown)?;
        let old = width_of(&value);
        // A sign extension extends an X sign bit too.
        let resize = |value: Term| {
            if old == width {
                value
            } else {
                let op = if old > width {
                    format!("(_ extract {} 0)", width - 1)
                } else {
                    format!(
                        "(_ {}_extend {})",
                        if signed { "sign" } else { "zero" },
                        width - old
                    )
                };
                node(Sort::Bv(width), op, vec![value])
            }
        };
        Ok((resize(value), mask.map(resize)))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_power(
        operand: &Expr,
        exponent: &Expr,
        signed: bool,
        exponent_signed: bool,
        two_state: bool,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let (a, ma) = operand.four_state(terms, base, sizes, inputs, unknown)?;
        let (e, me) = exponent.four_state(terms, base, sizes, inputs, unknown)?;
        let literal = match exponent {
            Self::Literal(_, value) => Some(*value),
            _ => None,
        };
        Ok(power(
            (a, ma),
            (e, me),
            literal,
            signed,
            exponent_signed && !two_state,
            exponent_signed,
        ))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_countbits(
        value: &Expr,
        ones: bool,
        zeros: bool,
        count_unknown: bool,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let (value, mask) = value.four_state(terms, base, sizes, inputs, unknown)?;
        let width = width_of(&value);
        let op2 = |op: &str, x: Term, y: Term| node(Sort::Bv(width), op, vec![x, y]);
        let invert = |x: Term| node(Sort::Bv(width), "bvnot", vec![x]);
        // The known bits of a plane, which a value bit under the
        // mask is not.
        let known = |plane: Term| match &mask {
            Some(mask) => op2("bvand", plane, invert(mask.clone())),
            None => plane,
        };
        let mut counted = Vec::new();
        if ones {
            counted.push(known(value.clone()));
        }
        if zeros {
            counted.push(known(invert(value.clone())));
        }
        if count_unknown && let Some(mask) = &mask {
            counted.push(mask.clone());
        }
        let counted = counted
            .into_iter()
            .reduce(|x, y| op2("bvor", x, y))
            .unwrap_or_else(|| bv(width, 0));
        Ok((popcount(&counted), None))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_binary_finish(
        op: &str,
        a: Term,
        ma: Option<Term>,
        b: Term,
        mb: Option<Term>,
        right: &Expr,
        signed: bool,
        two_state: bool,
    ) -> Result<(Term, Option<Term>), String> {
        let relation = match op {
            "==" => Some(eq(a.clone(), b.clone())),
            "!=" => Some(not(eq(a.clone(), b.clone()))),
            "&&" => Some(and(truth(a.clone()), truth(b.clone()))),
            "||" => Some(node(
                Sort::Bool,
                "or",
                vec![truth(a.clone()), truth(b.clone())],
            )),
            "<->" => Some(eq(truth(a.clone()), truth(b.clone()))),
            "<" | "<=" | ">" | ">=" => {
                let suffix = if op.ends_with('=') { "le" } else { "lt" };
                let operands = if op.starts_with('>') {
                    vec![b.clone(), a.clone()]
                } else {
                    vec![a.clone(), b.clone()]
                };
                Some(node(
                    Sort::Bool,
                    format!("bv{}{suffix}", if signed { "s" } else { "u" }),
                    operands,
                ))
            }
            _ => None,
        };
        let mut mask = if ma.is_none() && mb.is_none() {
            None
        } else {
            let (wa, wb) = (width_of(&a), width_of(&b));
            let ma = ma.unwrap_or_else(|| bv(wa, 0));
            let mb = mb.unwrap_or_else(|| bv(wb, 0));
            Some(binary_mask(op, (&a, &ma), (&b, &mb), signed)?)
        };
        let value = if let Some(relation) = relation {
            boolean(relation)
        } else if matches!(op, "/" | "%") {
            Self::four_state_divrem(op, a, b, right, signed, &mut mask, two_state)
        } else if is_shift(op) {
            shifted(op, a, b, signed)
        } else if matches!(op, "~^" | "^~") {
            let xored = node(a.0.sort.clone(), "bvxor", vec![a, b]);
            node(xored.0.sort.clone(), "bvnot", vec![xored])
        } else {
            let smt_op = match op {
                "+" => "bvadd",
                "-" => "bvsub",
                "*" => "bvmul",
                "&" => "bvand",
                "|" => "bvor",
                "^" => "bvxor",
                _ => return Err("invalid constraint binary operation".into()),
            };
            node(a.0.sort.clone(), smt_op, vec![a, b])
        };
        Ok((value, mask))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn wide_four_state(
        &self,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<WideTerm, String> {
        let masked = |width: u32, bits: Option<&u64>| {
            bits.map(|bits| bits & low(width))
                .filter(|bits| *bits != 0)
                .map(|bits| bv(width, bits))
        };
        if self.wide_width().is_none() {
            let (v, m) = self.four_state(terms, base, sizes, inputs, unknown)?;
            let w = width_of(&v);
            return Ok(WideTerm {
                width: w,
                limbs: vec![v],
                masks: m.map(|m| vec![m]),
            });
        }
        match self {
            Self::Function(inner) => inner.wide_four_state(terms, base, sizes, inputs, unknown),
            Self::WideSolved { start, width } => {
                if *width == 0 || *width > 65_536 {
                    return Err("invalid wide constraint width".into());
                }
                let words = width.div_ceil(64) as usize;
                let mut limbs = Vec::with_capacity(words);
                let mut masks = Vec::with_capacity(words);
                let mut any_mask = false;
                for i in 0..words {
                    let idx = start + i;
                    let term = terms
                        .get(idx)
                        .ok_or("invalid wide constraint field")?
                        .clone();
                    let w = width_of(&term);
                    let m = masked(w, unknown.fields.get(&idx));
                    any_mask |= m.is_some();
                    masks.push(m.unwrap_or_else(|| bv(w, 0)));
                    limbs.push(term);
                }
                Ok(WideTerm {
                    width: *width,
                    limbs,
                    masks: any_mask.then_some(masks),
                })
            }
            Self::WideLiteral(width, words) => {
                let count = width.div_ceil(64) as usize;
                let limbs = (0..count)
                    .map(|i| {
                        let w = (*width - i as u32 * 64).min(64);
                        bv(w, words.get(i).copied().unwrap_or(0) & low(w))
                    })
                    .collect();
                Ok(WideTerm {
                    width: *width,
                    limbs,
                    masks: None,
                })
            }
            Self::WideMaskedLiteral(width, words, mask_words) => {
                let count = width.div_ceil(64) as usize;
                let limbs = (0..count)
                    .map(|i| {
                        let w = (*width - i as u32 * 64).min(64);
                        bv(w, words.get(i).copied().unwrap_or(0) & low(w))
                    })
                    .collect();
                let mut any_mask = false;
                let masks: Vec<Term> = (0..count)
                    .map(|i| {
                        let w = (*width - i as u32 * 64).min(64);
                        let mv = mask_words.get(i).copied().unwrap_or(0) & low(w);
                        any_mask |= mv != 0;
                        bv(w, mv)
                    })
                    .collect();
                Ok(WideTerm {
                    width: *width,
                    limbs,
                    masks: any_mask.then_some(masks),
                })
            }
            Self::Resize {
                value,
                width,
                signed,
            } => {
                if let Self::Binary {
                    op,
                    left,
                    right,
                    signed: false,
                } = value.as_ref()
                    && !*signed
                    && op == ">>"
                    && let Some((_, shift)) = const_expr_bits(right)
                {
                    let src = left.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    let off = shift.min(u64::from(src.width)) as u32;
                    return Ok(extract_wide_slice(&src, off, *width));
                }
                let src = value.wide_four_state(terms, base, sizes, inputs, unknown)?;
                Ok(resize_wide(&src, *width, *signed))
            }
            Self::Unary { op, value } => {
                let src = value.wide_four_state(terms, base, sizes, inputs, unknown)?;
                match op.as_str() {
                    "two_state" => {
                        let limbs = match &src.masks {
                            Some(masks) => src
                                .limbs
                                .iter()
                                .zip(masks)
                                .map(|(v, m)| known_bits(v, m))
                                .collect(),
                            None => src.limbs,
                        };
                        Ok(WideTerm {
                            width: src.width,
                            limbs,
                            masks: None,
                        })
                    }
                    "~" => Ok(WideTerm {
                        width: src.width,
                        limbs: src
                            .limbs
                            .into_iter()
                            .map(|l| node(l.0.sort.clone(), "bvnot", vec![l]))
                            .collect(),
                        masks: src.masks,
                    }),
                    "-" => {
                        let zero = WideTerm::zero(src.width);
                        Ok(wide_add_sub(&zero, &src, true))
                    }
                    _ => Err("unsupported wide constraint unary operation".into()),
                }
            }
            Self::Binary {
                op,
                left,
                right,
                signed,
            } => match op.as_str() {
                "&" | "|" | "^" | "~^" | "^~" => {
                    let a = left.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    let b = right.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    if a.width != b.width {
                        return Err("mismatched wide constraint operand widths".into());
                    }
                    let has_mask = a.masks.is_some() || b.masks.is_some();
                    let mut limbs = Vec::with_capacity(a.limbs.len());
                    let mut masks = has_mask.then(|| Vec::with_capacity(a.limbs.len()));
                    for i in 0..a.limbs.len() {
                        let al = &a.limbs[i];
                        let bl = &b.limbs[i];
                        let w = width_of(al);
                        if let Some(out_m) = &mut masks {
                            let am = a
                                .masks
                                .as_ref()
                                .map(|ms| ms[i].clone())
                                .unwrap_or_else(|| bv(w, 0));
                            let bm = b
                                .masks
                                .as_ref()
                                .map(|ms| ms[i].clone())
                                .unwrap_or_else(|| bv(w, 0));
                            out_m.push(binary_mask(op, (al, &am), (bl, &bm), *signed)?);
                        }
                        let val = match op.as_str() {
                            "&" => node(Sort::Bv(w), "bvand", vec![al.clone(), bl.clone()]),
                            "|" => node(Sort::Bv(w), "bvor", vec![al.clone(), bl.clone()]),
                            "^" => node(Sort::Bv(w), "bvxor", vec![al.clone(), bl.clone()]),
                            _ => {
                                let x = node(Sort::Bv(w), "bvxor", vec![al.clone(), bl.clone()]);
                                node(Sort::Bv(w), "bvnot", vec![x])
                            }
                        };
                        limbs.push(val);
                    }
                    Ok(WideTerm {
                        width: a.width,
                        limbs,
                        masks,
                    })
                }
                "+" | "-" => {
                    let a = left.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    let b = right.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    if a.width != b.width {
                        return Err("mismatched wide constraint operand widths".into());
                    }
                    Ok(wide_add_sub(&a, &b, op == "-"))
                }
                "<<" | "<<<" | ">>" | ">>>" => {
                    let a = left.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    let Some((_, count)) = const_expr_bits(right) else {
                        return Err("non-constant shift of a wide constraint value".into());
                    };
                    let count = count.min(u64::from(a.width)) as u32;
                    Ok(match op.as_str() {
                        "<<" | "<<<" => shift_left_wide(&a, count),
                        ">>>" if *signed => shift_right_arith_wide(&a, count),
                        _ => extract_wide_slice(&a, count, a.width),
                    })
                }
                _ => Err("unsupported wide constraint binary operation".into()),
            },
            Self::DynamicSelect {
                value,
                offset,
                width,
                overlaps,
                zero_fill,
                ..
            } => Self::four_state_dynamic_select(
                value, offset, *width, overlaps, *zero_fill, terms, base, sizes, inputs, unknown,
            ),
            Self::Ite { condition, yes, no } => {
                let (c, mc) = condition.predicate(terms, base, sizes, inputs, unknown)?;
                let y = yes.wide_four_state(terms, base, sizes, inputs, unknown)?;
                let n = no.wide_four_state(terms, base, sizes, inputs, unknown)?;
                if y.width != n.width || y.limbs.len() != n.limbs.len() {
                    return Err("mismatched wide conditional operand widths".into());
                }
                let cond_t = truth(c.clone());
                let x_cond = mc.as_ref().map(|mc| x_truth(&c, mc));
                let has_mask = x_cond.is_some() || y.masks.is_some() || n.masks.is_some();
                let mut limbs = Vec::with_capacity(y.limbs.len());
                let mut masks = has_mask.then(|| Vec::with_capacity(y.limbs.len()));
                for i in 0..y.limbs.len() {
                    let yl = &y.limbs[i];
                    let nl = &n.limbs[i];
                    let w = width_of(yl);
                    limbs.push(ite(cond_t.clone(), yl.clone(), nl.clone()));
                    if let Some(out_m) = &mut masks {
                        let ym = y
                            .masks
                            .as_ref()
                            .map(|m| m[i].clone())
                            .unwrap_or_else(|| bv(w, 0));
                        let nm = n
                            .masks
                            .as_ref()
                            .map(|m| m[i].clone())
                            .unwrap_or_else(|| bv(w, 0));
                        let chosen = ite(cond_t.clone(), ym.clone(), nm.clone());
                        let m = match &x_cond {
                            None => chosen,
                            Some(xc) => {
                                let diff = node(Sort::Bv(w), "bvxor", vec![yl.clone(), nl.clone()]);
                                let either = node(Sort::Bv(w), "bvor", vec![ym, nm]);
                                let ambig = node(Sort::Bv(w), "bvor", vec![diff, either]);
                                ite(xc.clone(), ambig, chosen)
                            }
                        };
                        out_m.push(m);
                    }
                }
                Ok(WideTerm {
                    width: y.width,
                    limbs,
                    masks,
                })
            }
            Self::Concat { parts, width } => {
                if *width == 0 || *width > 65_536 || parts.is_empty() {
                    return Err("invalid wide concatenation width".into());
                }
                let mut evals = Vec::with_capacity(parts.len());
                let mut sum_w = 0u32;
                let mut any_mask = false;
                for part in parts {
                    let wt = part.wide_four_state(terms, base, sizes, inputs, unknown)?;
                    any_mask |= wt.masks.is_some();
                    sum_w = sum_w.saturating_add(wt.width);
                    evals.push(wt);
                }
                if sum_w != *width {
                    return Err("mismatched wide concatenation width".into());
                }
                // Place parts LSB-first into output limbs by slicing and or-ing.
                let mut acc_val = WideTerm::zero(*width);
                let mut acc_mask = any_mask.then(|| WideTerm::zero(*width));
                let mut bit_pos = 0u32;
                for wt in evals.into_iter().rev() {
                    let widened_val = shift_left_limbs(
                        &resize_limbs(&wt.limbs, wt.width, *width, false),
                        *width,
                        bit_pos,
                    );
                    for (dst, src) in acc_val.limbs.iter_mut().zip(widened_val) {
                        let w = width_of(dst);
                        *dst = node(Sort::Bv(w), "bvor", vec![dst.clone(), src]);
                    }
                    if let (Some(dst_m), Some(src_m)) = (&mut acc_mask, wt.masks) {
                        let widened_m = shift_left_limbs(
                            &resize_limbs(&src_m, wt.width, *width, false),
                            *width,
                            bit_pos,
                        );
                        for (dst, src) in dst_m.limbs.iter_mut().zip(widened_m) {
                            let w = width_of(dst);
                            *dst = node(Sort::Bv(w), "bvor", vec![dst.clone(), src]);
                        }
                    }
                    bit_pos += wt.width;
                }
                Ok(WideTerm {
                    width: *width,
                    limbs: acc_val.limbs,
                    masks: acc_mask.map(|m| m.limbs),
                })
            }
            _ => Err("unsupported wide constraint expression".into()),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_wide_comparison(
        op: &str,
        left: &Expr,
        right: &Expr,
        signed: bool,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let a = left.wide_four_state(terms, base, sizes, inputs, unknown)?;
        let b = right.wide_four_state(terms, base, sizes, inputs, unknown)?;
        if a.width != b.width || a.limbs.len() != b.limbs.len() {
            return Err("mismatched wide constraint comparison widths".into());
        }
        let n = a.limbs.len();
        let pred = match op {
            "==" => {
                let mut parts = Vec::with_capacity(n);
                for i in 0..n {
                    parts.push(eq(a.limbs[i].clone(), b.limbs[i].clone()));
                }
                conjunction(&parts)
            }
            "!=" => {
                let mut acc = not(eq(a.limbs[0].clone(), b.limbs[0].clone()));
                for i in 1..n {
                    acc = node(
                        Sort::Bool,
                        "or",
                        vec![acc, not(eq(a.limbs[i].clone(), b.limbs[i].clone()))],
                    );
                }
                acc
            }
            "<" | "<=" | ">" | ">=" => {
                let (lhs, rhs) = if op.starts_with('>') {
                    (&b.limbs, &a.limbs)
                } else {
                    (&a.limbs, &b.limbs)
                };
                let inclusive = op.ends_with('=');
                let mut acc = boolv(inclusive);
                for i in 0..n {
                    let lt_op = if signed && i + 1 == n {
                        "bvslt"
                    } else {
                        "bvult"
                    };
                    let lt = node(Sort::Bool, lt_op, vec![lhs[i].clone(), rhs[i].clone()]);
                    acc = if i == 0 && !inclusive {
                        lt
                    } else if i == 0 && inclusive {
                        let le_op = if signed && n == 1 { "bvsle" } else { "bvule" };
                        node(Sort::Bool, le_op, vec![lhs[0].clone(), rhs[0].clone()])
                    } else {
                        node(
                            Sort::Bool,
                            "or",
                            vec![lt, and(eq(lhs[i].clone(), rhs[i].clone()), acc)],
                        )
                    };
                }
                acc
            }
            _ => return Err("unsupported wide comparison operator".into()),
        };
        let mask = if a.masks.is_none() && b.masks.is_none() {
            None
        } else if matches!(op, "==" | "!=") {
            // Known differing bit in any limb decides == / != even if other bits are X.
            let mut known_diff = boolv(false);
            let mut any_unk = boolv(false);
            for i in 0..n {
                let w = width_of(&a.limbs[i]);
                let am = a
                    .masks
                    .as_ref()
                    .map(|m| m[i].clone())
                    .unwrap_or_else(|| bv(w, 0));
                let bm = b
                    .masks
                    .as_ref()
                    .map(|m| m[i].clone())
                    .unwrap_or_else(|| bv(w, 0));
                let both_unk = node(Sort::Bv(w), "bvor", vec![am, bm]);
                let diff = node(
                    Sort::Bv(w),
                    "bvand",
                    vec![
                        node(
                            Sort::Bv(w),
                            "bvxor",
                            vec![a.limbs[i].clone(), b.limbs[i].clone()],
                        ),
                        node(Sort::Bv(w), "bvnot", vec![both_unk.clone()]),
                    ],
                );
                known_diff = node(Sort::Bool, "or", vec![known_diff, not_zero(&diff)]);
                any_unk = node(Sort::Bool, "or", vec![any_unk, not_zero(&both_unk)]);
            }
            Some(boolean(and(not(known_diff), any_unk)))
        } else {
            Some(boolean(wide_any_unknown(&a, Some(&b))))
        };
        Ok((boolean(pred), mask))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_wide_unary_scalar(
        op: &str,
        value: &Expr,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let src = value.wide_four_state(terms, base, sizes, inputs, unknown)?;
        let n = src.limbs.len();
        match op {
            "array_position" => {
                // Only a known position fitting in 64 bits can address
                // storage. Map every other value to an invalid position
                // before the element mux examines its low limb (7.4.5).
                Ok((src.saturating_u64(wide_any_unknown(&src, None)), None))
            }
            "!" | "|" | "~|" => {
                let mut any_one = not_zero(&src.limbs[0]);
                for limb in &src.limbs[1..] {
                    any_one = node(Sort::Bool, "or", vec![any_one, not_zero(limb)]);
                }
                let pred = if op == "|" { any_one } else { not(any_one) };
                let out_mask = src.masks.as_ref().map(|masks| {
                    let mut known_one = boolv(false);
                    let mut any_unk = boolv(false);
                    for (v, m) in src.limbs.iter().zip(masks) {
                        let w = width_of(v);
                        let ko = node(
                            Sort::Bv(w),
                            "bvand",
                            vec![v.clone(), node(Sort::Bv(w), "bvnot", vec![m.clone()])],
                        );
                        known_one = node(Sort::Bool, "or", vec![known_one, not_zero(&ko)]);
                        any_unk = node(Sort::Bool, "or", vec![any_unk, not_zero(m)]);
                    }
                    boolean(and(not(known_one), any_unk))
                });
                Ok((boolean(pred), out_mask))
            }
            "&" | "~&" => {
                let parts: Vec<Term> = src
                    .limbs
                    .iter()
                    .map(|l| eq(l.clone(), bv(width_of(l), low(width_of(l)))))
                    .collect();
                let all_ones = conjunction(&parts);
                let pred = if op == "&" { all_ones } else { not(all_ones) };
                let out_mask = src.masks.as_ref().map(|masks| {
                    let mut known_zero = boolv(false);
                    let mut any_unk = boolv(false);
                    for (v, m) in src.limbs.iter().zip(masks) {
                        let w = width_of(v);
                        let kz = node(
                            Sort::Bv(w),
                            "bvand",
                            vec![
                                node(Sort::Bv(w), "bvnot", vec![v.clone()]),
                                node(Sort::Bv(w), "bvnot", vec![m.clone()]),
                            ],
                        );
                        known_zero = node(Sort::Bool, "or", vec![known_zero, not_zero(&kz)]);
                        any_unk = node(Sort::Bool, "or", vec![any_unk, not_zero(m)]);
                    }
                    boolean(and(not(known_zero), any_unk))
                });
                Ok((boolean(pred), out_mask))
            }
            "^" | "~^" | "^~" => {
                let mut parities = Vec::with_capacity(n);
                for limb in &src.limbs {
                    let (p, _) = Self::four_state_unary_reduction("^", limb.clone(), None)?;
                    parities.push(p);
                }
                while parities.len() > 1 {
                    let mut next = Vec::with_capacity(parities.len().div_ceil(2));
                    let mut it = parities.into_iter();
                    while let Some(a) = it.next() {
                        next.push(match it.next() {
                            Some(b) => node(Sort::Bv(1), "bvxor", vec![a, b]),
                            None => a,
                        });
                    }
                    parities = next;
                }
                let parity = parities.pop().unwrap_or_else(|| bv(1, 0));
                let res = if op == "^" {
                    parity
                } else {
                    node(Sort::Bv(1), "bvnot", vec![parity])
                };
                let out_mask = src
                    .masks
                    .as_ref()
                    .map(|_| boolean(wide_any_unknown(&src, None)));
                Ok((res, out_mask))
            }
            _ => Err("unsupported wide unary reduction".into()),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_wide_narrow(
        value: &Expr,
        width: u32,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let sliced = if let Self::Binary {
            op,
            left,
            right,
            signed: false,
        } = value
            && op == ">>"
            && let Some((_, shift)) = const_expr_bits(right)
        {
            let src = left.wide_four_state(terms, base, sizes, inputs, unknown)?;
            extract_wide_slice(&src, shift.min(u64::from(src.width)) as u32, width)
        } else {
            let src = value.wide_four_state(terms, base, sizes, inputs, unknown)?;
            extract_wide_slice(&src, 0, width)
        };
        Ok(sliced.into_narrow())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_wide_countbits(
        value: &Expr,
        ones: bool,
        zeros: bool,
        count_unknown: bool,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let src = value.wide_four_state(terms, base, sizes, inputs, unknown)?;
        let mut counts = Vec::with_capacity(src.limbs.len());
        for (i, v) in src.limbs.iter().enumerate() {
            let w = width_of(v);
            let mask = src.masks.as_ref().map(|m| &m[i]);
            let op2 = |op: &str, x: Term, y: Term| node(Sort::Bv(w), op, vec![x, y]);
            let invert = |x: Term| node(Sort::Bv(w), "bvnot", vec![x]);
            let known = |plane: Term| match mask {
                Some(mask) => op2("bvand", plane, invert(mask.clone())),
                None => plane,
            };
            let mut counted = Vec::new();
            if ones {
                counted.push(known(v.clone()));
            }
            if zeros {
                counted.push(known(invert(v.clone())));
            }
            if count_unknown && let Some(mask) = mask {
                counted.push(mask.clone());
            }
            let counted = counted
                .into_iter()
                .reduce(|x, y| op2("bvor", x, y))
                .unwrap_or_else(|| bv(w, 0));
            counts.push(popcount(&counted));
        }
        while counts.len() > 1 {
            let mut next = Vec::with_capacity(counts.len().div_ceil(2));
            let mut it = counts.into_iter();
            while let Some(a) = it.next() {
                next.push(match it.next() {
                    Some(b) => node(Sort::Bv(32), "bvadd", vec![a, b]),
                    None => a,
                });
            }
            counts = next;
        }
        Ok((counts.pop().unwrap_or_else(|| bv(32, 0)), None))
    }

    // A self-determined predicate can span several limbs. A known one
    // decides its truth even if another limb contains X or Z (11.4.7, 11.4.11).
    fn predicate(
        &self,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        if self.wide_width().is_some() {
            Self::four_state_wide_unary_scalar("|", self, terms, base, sizes, inputs, unknown)
        } else {
            self.four_state(terms, base, sizes, inputs, unknown)
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_ite(
        condition: &Expr,
        yes: &Expr,
        no: &Expr,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let (c, mc) = condition.predicate(terms, base, sizes, inputs, unknown)?;
        let (y, my) = yes.four_state(terms, base, sizes, inputs, unknown)?;
        let (n, mn) = no.four_state(terms, base, sizes, inputs, unknown)?;
        let cond_t = truth(c.clone());
        let value = ite(cond_t.clone(), y.clone(), n.clone());
        let mask = if mc.is_none() && my.is_none() && mn.is_none() {
            None
        } else {
            let w = width_of(&y);
            let ym = my.unwrap_or_else(|| bv(w, 0));
            let nm = mn.unwrap_or_else(|| bv(w, 0));
            let chosen = ite(cond_t, ym.clone(), nm.clone());
            Some(match mc {
                None => chosen,
                Some(mc) => {
                    let diff = node(Sort::Bv(w), "bvxor", vec![y, n]);
                    let either = node(Sort::Bv(w), "bvor", vec![ym, nm]);
                    let ambig = node(Sort::Bv(w), "bvor", vec![diff, either]);
                    ite(x_truth(&c, &mc), ambig, chosen)
                }
            })
        };
        Ok((value, mask))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn four_state_concat(
        parts: &[Expr],
        width: u32,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        if !(1..=64).contains(&width) || parts.is_empty() {
            return Err("invalid concatenation width".into());
        }
        let mut vals = Vec::with_capacity(parts.len());
        let mut masks = Vec::with_capacity(parts.len());
        let mut any_mask = false;
        for part in parts {
            let (v, m) = part.four_state(terms, base, sizes, inputs, unknown)?;
            any_mask |= m.is_some();
            let pw = width_of(&v);
            vals.push(v);
            masks.push(m.unwrap_or_else(|| bv(pw, 0)));
        }
        let join = |mut items: Vec<Term>| -> Term {
            let mut acc = items.remove(0);
            for item in items {
                let w = width_of(&acc) + width_of(&item);
                acc = node(Sort::Bv(w), "concat", vec![acc, item]);
            }
            acc
        };
        let value = join(vals);
        let mask = any_mask.then(|| join(masks));
        Ok((value, mask))
    }

    /// [`Self::term`] of the expression with the mask of its X and Z bits,
    /// `None` while it has none, by the 4-state semantics of each operator
    /// (IEEE 1800-2023 11.4), from those of the state fields and inputs in
    /// `unknown`: an operand bit that cannot change the result, as one a
    /// known 0 masks with `&` or a decided `&&` or `||` leaves out, makes no
    /// result bit X. A value bit under the mask is arbitrary.
    fn four_state(
        &self,
        terms: &[Term],
        base: usize,
        sizes: &[Term],
        inputs: &[u64],
        unknown: &Unknown,
    ) -> Result<(Term, Option<Term>), String> {
        let masked = |width: u32, bits: Option<&u64>| {
            bits.map(|bits| bits & low(width))
                .filter(|bits| *bits != 0)
                .map(|bits| bv(width, bits))
        };
        Ok(match self {
            Self::Enabled { .. } => return Err("nested constraint mode predicate".into()),
            Self::Function(value) => value.four_state(terms, base, sizes, inputs, unknown)?,
            Self::SolveBefore { .. } => return Err("nested solve before constraint".into()),
            Self::Dist { membership, .. } => {
                membership.four_state(terms, base, sizes, inputs, unknown)?
            }
            Self::Soft { .. } | Self::DisableSoft { .. } => {
                return Err("nested soft constraint".into());
            }
            Self::Literal(width, value) => (bv(*width, *value), None),
            Self::MaskedLiteral(width, value, mask) => {
                (bv(*width, *value), Some(bv(*width, *mask)))
            }
            Self::WideField(_)
            | Self::WideSolved { .. }
            | Self::WideLiteral(..)
            | Self::WideMaskedLiteral(..) => {
                return Err("wide constraint value in narrow context".into());
            }
            Self::Input { index, width } => {
                if !(1..=64).contains(width) {
                    return Err("invalid constraint input width".into());
                }
                (
                    bv(
                        *width,
                        *inputs.get(*index).ok_or("missing constraint input")?,
                    ),
                    masked(*width, unknown.inputs.get(index)),
                )
            }
            Self::Field(index) | Self::Solved(index) => {
                let index = if matches!(self, Self::Field(_)) {
                    base + *index
                } else {
                    *index
                };
                let term = terms.get(index).ok_or("invalid constraint field")?.clone();
                let mask = masked(width_of(&term), unknown.fields.get(&index));
                (term, mask)
            }
            Self::Static(_) => return Err("a static rand property outside a program".into()),
            Self::OrderedElements(_) => return Err("array order in a scalar constraint".into()),
            Self::Size(index) => (
                sizes.get(*index).ok_or("invalid constraint array")?.clone(),
                None,
            ),
            Self::Member { .. } | Self::ChainedMember { .. } | Self::IndexedMember { .. } => {
                return Err("constraint member of an unread handle".into());
            }
            Self::Foreach { .. }
            | Self::Any { .. }
            | Self::RangeForeach { .. }
            | Self::Index { .. }
            | Self::Element { .. } => {
                return Err("constraint loop outside its array".into());
            }
            Self::ElementAt { .. } | Self::ElementOf { .. } => {
                return Err("constraint element of an unread array".into());
            }
            Self::Sum(_) | Self::Reduce { .. } => {
                return Err("constraint sum of an unread array".into());
            }
            Self::Unique(_) => return Err("unrolled uniqueness constraint".into()),
            Self::Handle(_) => return Err("a handle the call did not read".into()),
            Self::Resize {
                value,
                width,
                signed,
            } => {
                if *width <= 64 && value.wide_width().is_some() {
                    Self::four_state_wide_narrow(
                        value, *width, terms, base, sizes, inputs, unknown,
                    )?
                } else {
                    Self::four_state_resize(
                        value, *width, *signed, terms, base, sizes, inputs, unknown,
                    )?
                }
            }
            Self::DynamicSelect {
                value,
                offset,
                width,
                overlaps,
                zero_fill,
                ..
            } => Self::four_state_dynamic_select(
                value, offset, *width, overlaps, *zero_fill, terms, base, sizes, inputs, unknown,
            )?
            .into_narrow(),
            Self::Ite { condition, yes, no } => {
                Self::four_state_ite(condition, yes, no, terms, base, sizes, inputs, unknown)?
            }
            Self::Concat { parts, width } => {
                Self::four_state_concat(parts, *width, terms, base, sizes, inputs, unknown)?
            }
            Self::Unary { op, value } => {
                if value.wide_width().is_some() {
                    Self::four_state_wide_unary_scalar(
                        op, value, terms, base, sizes, inputs, unknown,
                    )?
                } else {
                    let (value, mask) = value.four_state(terms, base, sizes, inputs, unknown)?;
                    let width = width_of(&value);
                    match op.as_str() {
                        "two_state" => (
                            match mask {
                                Some(mask) => known_bits(&value, &mask),
                                None => value,
                            },
                            None,
                        ),
                        "!" => {
                            let mask = mask.map(|mask| boolean(x_truth(&value, &mask)));
                            (boolean(not(truth(value))), mask)
                        }
                        "~" => (node(Sort::Bv(width), "bvnot", vec![value]), mask),
                        "-" => (
                            node(Sort::Bv(width), "bvsub", vec![bv(width, 0), value]),
                            mask.map(|mask| any_x(&mask, width)),
                        ),
                        _ => Self::four_state_unary_reduction(op, value, mask)?,
                    }
                }
            }
            Self::Power {
                base: operand,
                exponent,
                signed,
                exponent_signed,
                two_state,
            } => Self::four_state_power(
                operand,
                exponent,
                *signed,
                *exponent_signed,
                *two_state,
                terms,
                base,
                sizes,
                inputs,
                unknown,
            )?,
            Self::CountBits {
                value,
                ones,
                zeros,
                unknown: count_unknown,
            } => {
                if value.wide_width().is_some() {
                    Self::four_state_wide_countbits(
                        value,
                        *ones,
                        *zeros,
                        *count_unknown,
                        terms,
                        base,
                        sizes,
                        inputs,
                        unknown,
                    )?
                } else {
                    Self::four_state_countbits(
                        value,
                        *ones,
                        *zeros,
                        *count_unknown,
                        terms,
                        base,
                        sizes,
                        inputs,
                        unknown,
                    )?
                }
            }
            Self::Binary {
                op,
                left,
                right,
                signed,
            } => {
                let logical = matches!(op.as_str(), "&&" | "||" | "<->");
                let shift = is_shift(op);
                if !logical
                    && (left.wide_width().is_some() || !shift && right.wide_width().is_some())
                {
                    Self::four_state_wide_comparison(
                        op, left, right, *signed, terms, base, sizes, inputs, unknown,
                    )?
                } else {
                    let (a, ma) = left.predicate(terms, base, sizes, inputs, unknown)?;
                    let (b, mb) = if shift && right.wide_width().is_some() {
                        // Any high bit shifts out the entire left operand.
                        // Any X/Z in the count makes the whole result X.
                        let count = right.wide_four_state(terms, base, sizes, inputs, unknown)?;
                        let mask = count.masks.as_ref().map(|_| {
                            ite(wide_any_unknown(&count, None), bv(64, u64::MAX), bv(64, 0))
                        });
                        (count.saturating_u64(boolv(false)), mask)
                    } else {
                        right.predicate(terms, base, sizes, inputs, unknown)?
                    };
                    Self::four_state_binary_finish(
                        op,
                        a,
                        ma,
                        b,
                        mb,
                        right,
                        *signed,
                        unknown.two_state,
                    )?
                }
            }
        })
    }
}

/// Multi-limb representation of a >64-bit value (little-endian 64-bit limbs,
/// top limb width in `1..=64`) with optional per-limb X/Z mask terms.
struct WideTerm {
    width: u32,
    limbs: Vec<Term>,
    masks: Option<Vec<Term>>,
}

impl WideTerm {
    fn into_narrow(self) -> (Term, Option<Term>) {
        debug_assert!(self.width <= 64);
        (
            self.limbs
                .into_iter()
                .next()
                .unwrap_or_else(|| bv(self.width, 0)),
            self.masks.and_then(|m| m.into_iter().next()),
        )
    }

    /// A high bit or an invalid value cannot wrap into a small position.
    fn saturating_u64(&self, mut invalid: Term) -> Term {
        for limb in &self.limbs[1..] {
            invalid = node(Sort::Bool, "or", vec![invalid, not_zero(limb)]);
        }
        ite(invalid, bv(64, u64::MAX), self.limbs[0].clone())
    }

    fn zero(width: u32) -> Self {
        let count = width.div_ceil(64) as usize;
        let limbs = (0..count)
            .map(|i| bv((width - i as u32 * 64).min(64), 0))
            .collect();
        Self {
            width,
            limbs,
            masks: None,
        }
    }
}

fn wide_any_unknown(a: &WideTerm, b: Option<&WideTerm>) -> Term {
    let mut acc = boolv(false);
    if let Some(masks) = &a.masks {
        for m in masks {
            acc = node(Sort::Bool, "or", vec![acc, not_zero(m)]);
        }
    }
    if let Some(other) = b
        && let Some(masks) = &other.masks
    {
        for m in masks {
            acc = node(Sort::Bool, "or", vec![acc, not_zero(m)]);
        }
    }
    acc
}

fn wide_all_unknown_if(cond: &Term, width: u32) -> Vec<Term> {
    let count = width.div_ceil(64) as usize;
    (0..count)
        .map(|i| {
            let w = (width - i as u32 * 64).min(64);
            ite(cond.clone(), bv(w, low(w)), bv(w, 0))
        })
        .collect()
}

fn extract_bits_term(t: &Term, lo: u32, width: u32) -> Term {
    let src_w = width_of(t);
    if lo == 0 && width == src_w {
        t.clone()
    } else {
        node(
            Sort::Bv(width),
            format!("(_ extract {} {lo})", lo + width - 1),
            vec![t.clone()],
        )
    }
}

fn extract_limbs_slice(src: &[Term], src_width: u32, bit_offset: u32, out_width: u32) -> Vec<Term> {
    let out_words = out_width.div_ceil(64) as usize;
    let mut out = Vec::with_capacity(out_words);
    for k in 0..out_words {
        let w = (out_width - k as u32 * 64).min(64);
        let src_lo = bit_offset.saturating_add(k as u32 * 64);
        if src_lo >= src_width {
            out.push(bv(w, 0));
            continue;
        }
        let limb_idx = (src_lo / 64) as usize;
        let bit_in = src_lo % 64;
        let limb_w = width_of(&src[limb_idx]);
        let avail = limb_w - bit_in;
        let take_lo = w.min(avail);
        let lo_part = extract_bits_term(&src[limb_idx], bit_in, take_lo);
        if take_lo == w {
            out.push(lo_part);
        } else {
            let take_hi = w - take_lo;
            if limb_idx + 1 < src.len() {
                let next_w = width_of(&src[limb_idx + 1]);
                let from_next = take_hi.min(next_w);
                let mut hi_part = extract_bits_term(&src[limb_idx + 1], 0, from_next);
                if from_next < take_hi {
                    hi_part = node(
                        Sort::Bv(take_hi),
                        format!("(_ zero_extend {})", take_hi - from_next),
                        vec![hi_part],
                    );
                }
                out.push(node(Sort::Bv(w), "concat", vec![hi_part, lo_part]));
            } else {
                out.push(node(
                    Sort::Bv(w),
                    format!("(_ zero_extend {take_hi})"),
                    vec![lo_part],
                ));
            }
        }
    }
    out
}

/// Slice at a signed, solver-dependent offset, filling missing bits with zero.
/// The caller separately checks for overlap before offset arithmetic can wrap.
fn dynamic_slice(mut src: Vec<Term>, src_width: u32, offset: &Term, width: u32) -> Vec<Term> {
    if src_width <= 64 {
        let v = src.pop().expect("one limb");
        let zero = bv(width_of(offset), 0);
        let negative = node(Sort::Bool, "bvslt", vec![offset.clone(), zero.clone()]);
        let magnitude = node(offset.0.sort.clone(), "bvsub", vec![zero, offset.clone()]);
        let amount = |t: &Term| extract_bits_term(t, 0, src_width);
        let left = node(
            v.0.sort.clone(),
            "bvshl",
            vec![v.clone(), amount(&magnitude)],
        );
        let right = node(v.0.sort.clone(), "bvlshr", vec![v, amount(offset)]);
        return vec![extract_bits_term(&ite(negative, left, right), 0, width)];
    }

    // Pad on the low side to make even the lowest overlapping offset
    // (1 - width) nonnegative, without splitting any source limbs.
    let pad = (width - 1).div_ceil(64) * 64;
    let mut size = src_width + pad;
    let start = if pad == 0 {
        offset.clone()
    } else {
        let mut padded = vec![bv(64, 0); (pad / 64) as usize];
        padded.append(&mut src);
        src = padded;
        node(
            offset.0.sort.clone(),
            "bvadd",
            vec![offset.clone(), bv(width_of(offset), u64::from(pad))],
        )
    };

    // A barrel shifter with one stage per offset bit. After deciding
    // the high bits, retain only the window the remaining bits can reach.
    for bit in (0..size.next_power_of_two().ilog2()).rev() {
        let shift = 1 << bit;
        let keep = size.min(width + shift - 1);
        let take = truth(extract_bits_term(&start, bit, 1));
        let lower = extract_limbs_slice(&src, size, 0, keep);
        let upper = extract_limbs_slice(&src, size, shift, keep);
        src = upper
            .into_iter()
            .zip(lower)
            .map(|(hi, lo)| ite(take.clone(), hi, lo))
            .collect();
        size = keep;
    }
    src
}

fn extract_wide_slice(src: &WideTerm, bit_offset: u32, out_width: u32) -> WideTerm {
    WideTerm {
        width: out_width,
        limbs: extract_limbs_slice(&src.limbs, src.width, bit_offset, out_width),
        masks: src
            .masks
            .as_ref()
            .map(|m| extract_limbs_slice(m, src.width, bit_offset, out_width)),
    }
}

fn resize_limbs(src: &[Term], src_width: u32, out_width: u32, signed: bool) -> Vec<Term> {
    if out_width == src_width {
        return src.to_vec();
    }
    if out_width < src_width {
        return extract_limbs_slice(src, src_width, 0, out_width);
    }
    let out_words = out_width.div_ceil(64) as usize;
    let mut out = Vec::with_capacity(out_words);
    let last_src = src.len() - 1;
    let last_w = width_of(&src[last_src]);
    let sign_bit = signed.then(|| extract_bits_term(&src[last_src], last_w - 1, 1));
    for k in 0..out_words {
        let w = (out_width - k as u32 * 64).min(64);
        match src.get(k) {
            Some(limb) if k < last_src || w == last_w => out.push(limb.clone()),
            Some(limb) => {
                let kind = if signed { "sign" } else { "zero" };
                out.push(node(
                    Sort::Bv(w),
                    format!("(_ {kind}_extend {})", w - last_w),
                    vec![limb.clone()],
                ));
            }
            None => {
                if let Some(sb) = &sign_bit {
                    out.push(ite(eq(sb.clone(), bv(1, 1)), bv(w, low(w)), bv(w, 0)));
                } else {
                    out.push(bv(w, 0));
                }
            }
        }
    }
    out
}

fn resize_wide(src: &WideTerm, out_width: u32, signed: bool) -> WideTerm {
    WideTerm {
        width: out_width,
        limbs: resize_limbs(&src.limbs, src.width, out_width, signed),
        masks: src
            .masks
            .as_ref()
            .map(|m| resize_limbs(m, src.width, out_width, signed)),
    }
}

fn shift_left_limbs(src: &[Term], width: u32, shift: u32) -> Vec<Term> {
    let words = width.div_ceil(64) as usize;
    if shift == 0 {
        return src.to_vec();
    }
    let mut out = Vec::with_capacity(words);
    for k in 0..words {
        let w = (width - k as u32 * 64).min(64);
        let out_lo = k as u32 * 64;
        let out_hi = out_lo + w;
        if out_hi <= shift {
            out.push(bv(w, 0));
            continue;
        }
        let zeros_lo = shift.saturating_sub(out_lo);
        let take = w - zeros_lo;
        let src_start = (out_lo + zeros_lo) - shift;
        let part = extract_limbs_slice(src, width, src_start, take)
            .into_iter()
            .next()
            .expect("one limb");
        if zeros_lo == 0 {
            out.push(part);
        } else {
            out.push(node(Sort::Bv(w), "concat", vec![part, bv(zeros_lo, 0)]));
        }
    }
    out
}

fn shift_left_wide(src: &WideTerm, shift: u32) -> WideTerm {
    WideTerm {
        width: src.width,
        limbs: shift_left_limbs(&src.limbs, src.width, shift),
        masks: src
            .masks
            .as_ref()
            .map(|m| shift_left_limbs(m, src.width, shift)),
    }
}

fn shift_right_arith_wide(src: &WideTerm, shift: u32) -> WideTerm {
    if shift == 0 {
        return WideTerm {
            width: src.width,
            limbs: src.limbs.clone(),
            masks: src.masks.clone(),
        };
    }
    let keep = src.width.saturating_sub(shift);
    if keep == 0 {
        let last = src.limbs.last().expect("non-empty wide");
        let last_w = width_of(last);
        let sb = extract_bits_term(last, last_w - 1, 1);
        let fill = |bit: &Term| {
            (0..src.limbs.len())
                .map(|i| {
                    let w = (src.width - i as u32 * 64).min(64);
                    ite(eq(bit.clone(), bv(1, 1)), bv(w, low(w)), bv(w, 0))
                })
                .collect()
        };
        let masks = src.masks.as_ref().map(|ms| {
            let ml = ms.last().expect("non-empty mask");
            fill(&extract_bits_term(ml, last_w - 1, 1))
        });
        return WideTerm {
            width: src.width,
            limbs: fill(&sb),
            masks,
        };
    }
    let kept = extract_wide_slice(src, shift, keep);
    resize_wide(&kept, src.width, true)
}

fn wide_add_sub(a: &WideTerm, b: &WideTerm, sub: bool) -> WideTerm {
    let n = a.limbs.len();
    let mut limbs = Vec::with_capacity(n);
    let mut carry = boolv(false);
    for i in 0..n {
        let w = width_of(&a.limbs[i]);
        let al = a.limbs[i].clone();
        let bl = b.limbs[i].clone();
        if !sub {
            let s1 = node(Sort::Bv(w), "bvadd", vec![al.clone(), bl]);
            let c1 = node(Sort::Bool, "bvult", vec![s1.clone(), al]);
            let (sum, next_c) = if i == 0 {
                (s1, c1)
            } else {
                let cin = ite(carry.clone(), bv(w, 1), bv(w, 0));
                let s2 = node(Sort::Bv(w), "bvadd", vec![s1.clone(), cin]);
                let c2 = node(Sort::Bool, "bvult", vec![s2.clone(), s1]);
                (s2, node(Sort::Bool, "or", vec![c1, c2]))
            };
            limbs.push(sum);
            carry = next_c;
        } else {
            let d1 = node(Sort::Bv(w), "bvsub", vec![al.clone(), bl.clone()]);
            let b1 = node(Sort::Bool, "bvult", vec![al, bl]);
            let (diff, next_b) = if i == 0 {
                (d1, b1)
            } else {
                let bin = ite(carry.clone(), bv(w, 1), bv(w, 0));
                let d2 = node(Sort::Bv(w), "bvsub", vec![d1.clone(), bin]);
                let b2 = node(Sort::Bool, "bvult", vec![d1, d2.clone()]);
                (d2, node(Sort::Bool, "or", vec![b1, b2]))
            };
            limbs.push(diff);
            carry = next_b;
        }
    }
    let masks = if a.masks.is_some() || b.masks.is_some() {
        Some(wide_all_unknown_if(&wide_any_unknown(a, Some(b)), a.width))
    } else {
        None
    };
    WideTerm {
        width: a.width,
        limbs,
        masks,
    }
}

/// The X and Z bits of the state values of a call, the masks of the state
/// fields by their solver variables and of the inputs by their indices
/// (see [`Program::unknown_inputs`]).
#[derive(Default)]
struct Unknown {
    fields: fxhash::FxHashMap<usize, u64>,
    inputs: fxhash::FxHashMap<usize, u64>,
    two_state: bool,
}

fn const_expr_bits(expr: &Expr) -> Option<(u32, u64)> {
    match expr {
        Expr::Literal(width, value) => Some((*width, *value & low(*width))),
        Expr::Resize {
            value,
            width,
            signed,
        } => {
            if *width > 64 {
                return None;
            }
            let (old, bits) = const_expr_bits(value)?;
            let resized = if old >= *width {
                bits & low(*width)
            } else if *signed && (bits >> (old - 1)) & 1 == 1 {
                (bits | !low(old)) & low(*width)
            } else {
                bits
            };
            Some((*width, resized))
        }
        _ => None,
    }
}

fn signed_bits(bits: u64, width: u32) -> i64 {
    if width >= 64 {
        bits as i64
    } else {
        ((bits << (64 - width)) as i64) >> (64 - width)
    }
}

fn fold_literal_unary(op: &str, width: u32, bits: u64) -> Option<Expr> {
    if !(1..=64).contains(&width) {
        return None;
    }
    let m = low(width);
    let v = bits & m;
    Some(match op {
        "two_state" => Expr::Literal(width, v),
        "!" => Expr::Literal(1, u64::from(v == 0)),
        "~" => Expr::Literal(width, (!v) & m),
        "-" => Expr::Literal(width, v.wrapping_neg() & m),
        "&" => Expr::Literal(1, u64::from(v == m)),
        "~&" => Expr::Literal(1, u64::from(v != m)),
        "|" => Expr::Literal(1, u64::from(v != 0)),
        "~|" => Expr::Literal(1, u64::from(v == 0)),
        "^" => Expr::Literal(1, u64::from(v.count_ones() & 1)),
        "~^" | "^~" => Expr::Literal(1, u64::from((v.count_ones() & 1) == 0)),
        _ => return None,
    })
}

fn fold_literal_binary(op: &str, left: &Expr, right: &Expr, signed: bool) -> Option<Expr> {
    let (Expr::Literal(lw, lv), Expr::Literal(rw, rv)) = (left, right) else {
        return None;
    };
    if !(1..=64).contains(lw) || !(1..=64).contains(rw) {
        return None;
    }
    let m = low(*lw);
    let a = *lv & m;
    let b = *rv & low(*rw);
    Some(match op {
        "&&" => Expr::Literal(1, u64::from(a != 0 && b != 0)),
        "||" => Expr::Literal(1, u64::from(a != 0 || b != 0)),
        "<->" => Expr::Literal(1, u64::from((a != 0) == (b != 0))),
        "<<" | "<<<" => Expr::Literal(*lw, if b >= 64 { 0 } else { (a << b) & m }),
        ">>" => Expr::Literal(*lw, if b >= 64 { 0 } else { a >> b }),
        ">>>" => {
            if signed {
                let sa = signed_bits(a, *lw);
                let res = if b >= 64 {
                    if sa < 0 { m } else { 0 }
                } else {
                    (sa >> b) as u64 & m
                };
                Expr::Literal(*lw, res)
            } else {
                Expr::Literal(*lw, if b >= 64 { 0 } else { a >> b })
            }
        }
        _ if *lw == *rw => match op {
            "==" => Expr::Literal(1, u64::from(a == b)),
            "!=" => Expr::Literal(1, u64::from(a != b)),
            "<" => Expr::Literal(
                1,
                u64::from(if signed {
                    signed_bits(a, *lw) < signed_bits(b, *lw)
                } else {
                    a < b
                }),
            ),
            "<=" => Expr::Literal(
                1,
                u64::from(if signed {
                    signed_bits(a, *lw) <= signed_bits(b, *lw)
                } else {
                    a <= b
                }),
            ),
            ">" => Expr::Literal(
                1,
                u64::from(if signed {
                    signed_bits(a, *lw) > signed_bits(b, *lw)
                } else {
                    a > b
                }),
            ),
            ">=" => Expr::Literal(
                1,
                u64::from(if signed {
                    signed_bits(a, *lw) >= signed_bits(b, *lw)
                } else {
                    a >= b
                }),
            ),
            "+" => Expr::Literal(*lw, a.wrapping_add(b) & m),
            "-" => Expr::Literal(*lw, a.wrapping_sub(b) & m),
            "*" => Expr::Literal(*lw, a.wrapping_mul(b) & m),
            "&" => Expr::Literal(*lw, a & b),
            "|" => Expr::Literal(*lw, a | b),
            "^" => Expr::Literal(*lw, a ^ b),
            "~^" | "^~" => Expr::Literal(*lw, (!(a ^ b)) & m),
            "/" | "%" if b != 0 => {
                if !signed {
                    Expr::Literal(*lw, if op == "/" { a / b } else { a % b })
                } else {
                    let sign = 1u64 << (*lw - 1);
                    let na = a & sign != 0;
                    let nb = b & sign != 0;
                    let ua = if na { a.wrapping_neg() & m } else { a };
                    let ub = if nb { b.wrapping_neg() & m } else { b };
                    let res = if op == "/" {
                        let q = ua / ub;
                        if na ^ nb { q.wrapping_neg() & m } else { q }
                    } else {
                        let r = ua % ub;
                        if na { r.wrapping_neg() & m } else { r }
                    };
                    Expr::Literal(*lw, res)
                }
            }
            _ => return None,
        },
        _ => return None,
    })
}

/// The error of a constraint whose value or guard X or Z bits decide
/// (IEEE 1800-2023 18.3).
const UNKNOWN_VALUE: &str = "a constraint on a value with X or Z bits";

/// The truth of Boolean term `check` with the variables of `assignments`,
/// `None` while it reads another.
fn evaluate_check(
    check: &Term,
    assignments: &std::collections::BTreeMap<String, Scalar>,
) -> Option<bool> {
    let terms = aplite::Env::from([(String::new(), check.clone())]);
    match aplite::finite::evaluate_scalar_terms(&terms, assignments, Limits::default())
        .ok()?
        .remove("")?
    {
        Scalar::Bool(value) => Some(value),
        Scalar::Bv { .. } => None,
    }
}

/// Whether X or Z bits decide the truth of one of `checks` (see
/// [`x_truth`]) with the state values `state` and the solution of
/// `outcome`; one that cannot be evaluated counts.
fn decided_by_unknown(
    checks: &[Term],
    state: &std::collections::BTreeMap<String, Scalar>,
    outcome: &aplite::finite::Outcome,
) -> bool {
    if checks.is_empty() {
        return false;
    }
    let mut values = state.clone();
    values.extend(outcome.assignments.clone());
    values.extend(outcome.context_values.clone());
    checks
        .iter()
        .any(|check| evaluate_check(check, &values) != Some(false))
}

/// The low `width` bits.
fn low(width: u32) -> u64 {
    u64::MAX.checked_shr(64 - width.min(64)).unwrap_or(0)
}

/// The width of bit-vector term `term`.
fn width_of(term: &Term) -> u32 {
    let Sort::Bv(width) = term.0.sort else {
        unreachable!("a bit-vector term")
    };
    width
}

/// Converting a four-state value to two-state maps X and Z to zero.
fn known_bits(value: &Term, mask: &Term) -> Term {
    let width = width_of(mask);
    node(
        Sort::Bv(width),
        "bvand",
        vec![
            value.clone(),
            node(Sort::Bv(width), "bvnot", vec![mask.clone()]),
        ],
    )
}

/// Whether a value with X or Z bits `mask` has a truth value that they
/// decide: no known bit is 1 and some bit is X (IEEE 1800-2023 11.4.7, 12.4).
fn x_truth(value: &Term, mask: &Term) -> Term {
    let width = width_of(mask);
    // On a scalar the mask alone decides this. Depending on the data
    // plane too would defer a known X comparison until a model exists,
    // losing the diagnostic if the masked payload makes it unsatisfiable.
    if width == 1 {
        return not_zero(mask);
    }
    let known = known_bits(value, mask);
    and(eq(known, bv(width, 0)), not_zero(mask))
}

/// The truth of a known value, its width, value and mask of X and Z bits:
/// true with a known 1 bit, false with every bit a known 0, and `None`, X,
/// otherwise (IEEE 1800-2023 12.4).
fn known_truth((_, value, mask): (u32, u64, u64)) -> Option<bool> {
    if value & !mask != 0 {
        Some(true)
    } else {
        (mask == 0).then_some(false)
    }
}

/// All `width` bits X while `mask` has an X bit, as an arithmetic result is.
fn any_x(mask: &Term, width: u32) -> Term {
    let source = width_of(mask);
    ite(
        eq(mask.clone(), bv(source, 0)),
        bv(width, 0),
        bv(width, low(width)),
    )
}

/// The mask of the X bits of binary operation `op` of `a` and `b`, each a
/// value and the mask of its X bits (IEEE 1800-2023 11.4).
fn binary_mask(
    op: &str,
    (a, ma): (&Term, &Term),
    (b, mb): (&Term, &Term),
    signed: bool,
) -> Result<Term, String> {
    let width = width_of(a);
    let op2 = |op: &str, x: Term, y: Term| node(x.0.sort.clone(), op, vec![x, y]);
    let invert = |x: &Term| node(x.0.sort.clone(), "bvnot", vec![x.clone()]);
    let either = op2("bvor", ma.clone(), mb.clone());
    let none = |mask: &Term| eq(mask.clone(), bv(width_of(mask), 0));
    // A known value: a known 1 bit makes it true, all bits known 0 false.
    let known_true =
        |value: &Term, mask: &Term| not_zero(&op2("bvand", value.clone(), invert(mask)));
    let known_false =
        |value: &Term, mask: &Term| and(none(mask), eq(value.clone(), bv(width_of(value), 0)));
    Ok(match op {
        // Ambiguous by an X bit where the known bits are equal (11.4.5).
        "==" | "!=" => boolean(and(
            eq(
                op2("bvand", op2("bvxor", a.clone(), b.clone()), invert(&either)),
                bv(width, 0),
            ),
            not_zero(&either),
        )),
        // Decided by a known operand that decides it (11.4.7).
        "&&" | "||" => {
            let decided = if op == "&&" {
                node(
                    Sort::Bool,
                    "or",
                    vec![known_false(a, ma), known_false(b, mb)],
                )
            } else {
                node(Sort::Bool, "or", vec![known_true(a, ma), known_true(b, mb)])
            };
            boolean(and(
                not(decided),
                node(Sort::Bool, "or", vec![x_truth(a, ma), x_truth(b, mb)]),
            ))
        }
        "<->" => boolean(node(Sort::Bool, "or", vec![x_truth(a, ma), x_truth(b, mb)])),
        "<" | "<=" | ">" | ">=" => boolean(not_zero(&either)),
        // A known 0 of the other operand masks an X bit of `&`, a known 1
        // of `|` (11.4.8).
        "&" => op2(
            "bvand",
            either,
            op2(
                "bvand",
                op2("bvor", ma.clone(), a.clone()),
                op2("bvor", mb.clone(), b.clone()),
            ),
        ),
        "|" => op2(
            "bvand",
            either,
            op2(
                "bvand",
                op2("bvor", ma.clone(), invert(a)),
                op2("bvor", mb.clone(), invert(b)),
            ),
        ),
        "^" | "~^" | "^~" => either,
        // A shift moves the X bits of its value; an X amount makes all X
        // (11.4.10).
        "<<" | "<<<" | ">>" | ">>>" => ite(
            none(mb),
            shifted(op, ma.clone(), b.clone(), signed),
            bv(width, low(width)),
        ),
        "+" | "-" | "*" | "/" | "%" => any_x(&either, width),
        _ => return Err("invalid constraint binary operation".into()),
    })
}

/// `a ** e` and the mask of its X bits (see [`Expr::Power`]), each operand
/// a value and the mask of its X bits: the product of the squares of `a`
/// that the bits of a nonnegative `e` select, of those of `literal` when
/// it is a known value, and by Table 11-4 for a negative one, which
/// `exponent_signed` lets it be, and of which base 0 makes an X result
/// with `undefined` (IEEE 1800-2023 11.4.3).
fn power(
    (a, ma): (Term, Option<Term>),
    (e, me): (Term, Option<Term>),
    literal: Option<u64>,
    signed: bool,
    undefined: bool,
    exponent_signed: bool,
) -> (Term, Option<Term>) {
    let width = width_of(&a);
    let exponent = width_of(&e);
    let one = bv(width, 1);
    let ones = bv(width, low(width));
    let multiply = |x: Term, y: Term| node(Sort::Bv(width), "bvmul", vec![x, y]);
    let bit = |index: u32| {
        eq(
            node(
                Sort::Bv(1),
                format!("(_ extract {index} {index})"),
                vec![e.clone()],
            ),
            bv(1, 1),
        )
    };
    let mut product = one.clone();
    let mut square = a.clone();
    match literal {
        Some(value) => {
            let mut value = value & low(exponent);
            while value != 0 {
                if value & 1 == 1 {
                    product = multiply(product, square.clone());
                }
                value >>= 1;
                if value != 0 {
                    square = multiply(square.clone(), square);
                }
            }
        }
        None => {
            for index in 0..exponent {
                product = ite(
                    bit(index),
                    multiply(product.clone(), square.clone()),
                    product,
                );
                if index + 1 < exponent {
                    square = multiply(square.clone(), square);
                }
            }
        }
    }
    let negative = node(Sort::Bool, "bvslt", vec![e.clone(), bv(exponent, 0)]);
    let value = if exponent_signed {
        // A base of -1, all ones, only of a signed base.
        let minus_one = if signed {
            ite(
                eq(a.clone(), ones.clone()),
                ite(bit(0), ones.clone(), one.clone()),
                bv(width, 0),
            )
        } else {
            bv(width, 0)
        };
        let reciprocal = ite(eq(a.clone(), one.clone()), one.clone(), minus_one);
        ite(negative.clone(), reciprocal, product)
    } else {
        product
    };
    let operands = match (ma, me) {
        (None, None) => None,
        (ma, me) => {
            let unknown = |mask: Option<Term>| mask.map(|mask| any_x(&mask, width));
            [unknown(ma), unknown(me)]
                .into_iter()
                .flatten()
                .reduce(|x, y| node(Sort::Bv(width), "bvor", vec![x, y]))
        }
    };
    let undefined = undefined.then(|| {
        ite(
            and(negative, eq(a.clone(), bv(width, 0))),
            ones.clone(),
            bv(width, 0),
        )
    });
    let mask = match (operands, undefined) {
        (Some(x), Some(y)) => Some(node(Sort::Bv(width), "bvor", vec![x, y])),
        (x, y) => x.or(y),
    };
    (value, mask)
}

/// The number of 1 bits of bit-vector `value`, a 32-bit value: the sum of
/// its bits as a balanced tree, each sum of the width its count needs.
fn popcount(value: &Term) -> Term {
    fn count(value: &Term, low: u32, high: u32) -> (Term, u32) {
        if high - low == 1 {
            let bit = node(
                Sort::Bv(1),
                format!("(_ extract {low} {low})"),
                vec![value.clone()],
            );
            return (bit, 1);
        }
        let middle = low + (high - low) / 2;
        let width = u32::BITS - (high - low).leading_zeros();
        let extend = |(term, from): (Term, u32)| {
            if from == width {
                term
            } else {
                node(
                    Sort::Bv(width),
                    format!("(_ zero_extend {})", width - from),
                    vec![term],
                )
            }
        };
        let left = extend(count(value, low, middle));
        let right = extend(count(value, middle, high));
        (node(Sort::Bv(width), "bvadd", vec![left, right]), width)
    }
    let (sum, width) = count(value, 0, width_of(value));
    if width == 32 {
        sum
    } else {
        node(
            Sort::Bv(32),
            format!("(_ zero_extend {})", 32 - width),
            vec![sum],
        )
    }
}

/// Whether bit-vector `value` is not 0.
fn not_zero(value: &Term) -> Term {
    not(eq(value.clone(), bv(width_of(value), 0)))
}

fn combine_exprs(mut each: Vec<Expr>, any: bool) -> Expr {
    match each.len() {
        0 => Expr::Literal(1, u64::from(!any)),
        1 => each.pop().expect("one constraint"),
        len => {
            let right = each.split_off(len / 2);
            Expr::Binary {
                op: if any { "||" } else { "&&" }.into(),
                left: Box::new(combine_exprs(each, any)),
                right: Box::new(combine_exprs(right, any)),
                signed: false,
            }
        }
    }
}

impl Heap {
    /// An index, count or bound has to fit the scalar evaluator. A guard
    /// can also use a wider value, reduced to truth before evaluation.
    fn known(
        &mut self,
        object: Handle,
        program: &Program,
        expr: &Expr,
        check_only: bool,
        inputs: &[u64],
    ) -> Option<(u32, u64, u64)> {
        if expr.wide_width().is_some() {
            return None;
        }
        self.known_scalar_or_truth(object, program, expr, check_only, inputs)
    }

    /// The width, value and mask of X and Z bits of unrolled constraint
    /// expression `expr` of `object` if known before solving: one of
    /// literals, inputs, the fields of the object that are not random for
    /// the call and the sizes of its arrays that are not, as the guards of
    /// constraints are (IEEE 1800-2023 18.5.12). It is the value of the term
    /// the solver takes for `expr` by its 4-state semantics (see
    /// [`Expr::four_state`]), with those as constants and the random ones
    /// free, by the solver's own evaluation; `&&`, `||` and `!`
    /// short-circuit (11.4.7), so that a guard that a known operand decides
    /// is known though the other is random. Wide values are predicates.
    fn known_scalar_or_truth(
        &mut self,
        object: Handle,
        program: &Program,
        expr: &Expr,
        check_only: bool,
        inputs: &[u64],
    ) -> Option<(u32, u64, u64)> {
        let boolean = |value: Option<bool>| match value {
            Some(value) => (1, u64::from(value), 0),
            None => (1, 0, 1),
        };
        match expr {
            Expr::Unary { op, value } if op == "!" => {
                let value =
                    self.known_scalar_or_truth(object, program, value, check_only, inputs)?;
                return Some(boolean(known_truth(value).map(|value| !value)));
            }
            Expr::Binary {
                op, left, right, ..
            } if matches!(op.as_str(), "&&" | "||") => {
                // A known operand of the value that decides it decides it,
                // also with an X other; else both known decide it, and an X
                // one makes it X (11.4.7).
                let decisive = op == "||";
                let left = self
                    .known_scalar_or_truth(object, program, left, check_only, inputs)
                    .map(known_truth);
                if left == Some(Some(decisive)) {
                    return Some(boolean(Some(decisive)));
                }
                let right = self
                    .known_scalar_or_truth(object, program, right, check_only, inputs)
                    .map(known_truth);
                if right == Some(Some(decisive)) {
                    return Some(boolean(Some(decisive)));
                }
                return match (left?, right?) {
                    (Some(_), Some(_)) => Some(boolean(Some(!decisive))),
                    _ => Some(boolean(None)),
                };
            }
            _ => {}
        }
        // A variable of another object the call solves is not known.
        if expr.mentions_solved() {
            return None;
        }
        // The fields and array sizes as the solver takes them: a value when
        // the call does not randomize it, free otherwise, with the X and Z
        // bits of a 4-state one, as those of an input of the call.
        let mut unknown = Unknown {
            two_state: program.two_state,
            ..Unknown::default()
        };
        for &(input, mask) in &program.unknown_inputs {
            if let Some(&bits) = inputs.get(mask) {
                unknown.inputs.insert(input, bits);
            }
        }
        let fields = program
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let width = field.width.clamp(1, 64);
                let value = (1..=64).contains(&field.width)
                    && !(!check_only && self.random_mode(object, field.offset, field.random));
                if !value {
                    return var(format!("field{index}"), Sort::Bv(width));
                }
                let (value, bits) = self.field_bits(object, field);
                unknown.fields.insert(index, bits);
                bv(width, value)
            })
            .collect::<Vec<_>>();
        let sizes = program
            .arrays
            .iter()
            .enumerate()
            .map(|(index, array)| {
                if !check_only
                    && !program.handles.contains(&array.offset)
                    && self.random_mode(object, array.offset, array.random)
                {
                    var(format!("size{index}"), Sort::Bv(32))
                } else {
                    let contents = self.load(object, array.offset as usize, crate::HANDLE_BYTES);
                    bv(32, self.sequence_len(contents as Handle) as u64)
                }
            })
            .collect::<Vec<_>>();
        let (value, mask) = expr.predicate(&fields, 0, &sizes, inputs, &unknown).ok()?;
        let width = width_of(&value);
        let terms = aplite::Env::from([
            ("value".to_owned(), value),
            ("mask".to_owned(), mask.unwrap_or_else(|| bv(width, 0))),
        ]);
        let mut values =
            aplite::finite::evaluate_scalar_terms(&terms, &Default::default(), Limits::default())
                .ok()?;
        let mut scalar = |name: &str| match values.remove(name)? {
            Scalar::Bool(value) => Some((1, u64::from(value))),
            Scalar::Bv { width, value } => Some((width, value)),
        };
        let (width, value) = scalar("value")?;
        let (_, mask) = scalar("mask")?;
        Some((width, value, mask))
    }

    /// The value of `field` of `object`, 1 to 64 bits, as constraints read
    /// it, the one decoding of every reader: its bits, or for a 4-state
    /// field, which holds the complements of its value and of its
    /// unknown-bit mask (see [`Field::four_state`]), its known bits, `0`
    /// for each X or Z bit, and the mask of those (IEEE 1800-2023 18.3).
    fn field_bits(&mut self, object: Handle, field: &Field) -> (u64, u64) {
        self.scalar_bits(object, field.offset, field.width, field.four_state)
    }

    fn scalar_bits(
        &mut self,
        object: Handle,
        offset: u32,
        width: u32,
        four_state: bool,
    ) -> (u64, u64) {
        let bytes = width.div_ceil(8) as usize;
        let bits = u64::MAX >> (64 - width);
        let value = self.load(object, offset as usize, bytes);
        if !four_state {
            return (value & bits, 0);
        }
        let unknown = !self.load(object, offset as usize + bytes, bytes) & bits;
        (!value & bits & !unknown, unknown)
    }

    /// Store solution `value` in `field` of `object`, as [`Self::field_bits`]
    /// reads it: a 4-state field holds the complements of the value and of
    /// a mask without X or Z bits.
    /// Materialize a solved wide array element using the same two planes
    /// as a boxed assignment. Only unconstrained elements draw fresh words.
    fn random_record(&mut self, object: Handle, array: &Array, solved: Option<&[u64]>) -> u64 {
        let bytes = array.record_width.div_ceil(8) as usize;
        let record = self.new_object(
            crate::RECORD_CLASS,
            if array.record_four_state {
                2 * bytes
            } else {
                bytes
            },
        );
        for word in 0..array.words() {
            let width = array.word_width(word);
            let mask = u64::MAX >> (64 - width);
            let count = width.div_ceil(8) as usize;
            let value =
                solved.map_or_else(|| self.random_object(object), |values| values[word]) & mask;
            if array.record_four_state {
                self.store(record, word * 8, count, !value & mask);
                self.store(record, bytes + word * 8, count, mask);
            } else {
                self.store(record, word * 8, count, value);
            }
        }
        self.finish_record(record).into()
    }

    fn draw_wide_field(&mut self, object: Handle, field: &Field) {
        let bytes = field.width.div_ceil(8) as usize;
        for byte in (0..bytes).step_by(8) {
            let width = (field.width as usize - byte * 8).min(64);
            let len = width.div_ceil(8);
            let mask = u64::MAX >> (64 - width);
            let value = self.random_object(object) & mask;
            let offset = field.offset as usize + byte;
            if field.four_state {
                self.store(object, offset, len, !value & mask);
                self.store(object, offset + bytes, len, mask);
            } else {
                self.store(object, offset, len, value);
            }
        }
    }

    fn store_wide_field(&mut self, object: Handle, field: &Field, words: &[u64]) {
        let bytes = field.width.div_ceil(8) as usize;
        for (word, &raw) in words.iter().enumerate() {
            let width = field.word_width(word);
            let len = width.div_ceil(8) as usize;
            let mask = u64::MAX >> (64 - width);
            let value = raw & mask;
            let offset = field.offset as usize + word * 8;
            if field.four_state {
                self.store(object, offset, len, !value & mask);
                self.store(object, offset + bytes, len, mask);
            } else {
                self.store(object, offset, len, value);
            }
        }
    }

    fn wide_field_operand(&mut self, object: Handle, field: &Field) -> Expr {
        let bytes = field.width.div_ceil(8) as usize;
        let words = field.words();
        let mut values = Vec::with_capacity(words);
        let mut masks = Vec::with_capacity(words);
        let mut any_unknown = false;
        for word in 0..words {
            let width = field.word_width(word);
            let len = width.div_ceil(8) as usize;
            let bits = u64::MAX >> (64 - width);
            let offset = field.offset as usize + word * 8;
            let raw = self.load(object, offset, len);
            if field.four_state {
                let unknown = !self.load(object, offset + bytes, len) & bits;
                any_unknown |= unknown != 0;
                values.push(!raw & bits & !unknown);
                masks.push(unknown);
            } else {
                values.push(raw & bits);
                masks.push(0);
            }
        }
        if any_unknown {
            Expr::WideMaskedLiteral(field.width, values, masks)
        } else {
            Expr::WideLiteral(field.width, values)
        }
    }

    fn wide_record_operand(
        &mut self,
        contents: Handle,
        position: Option<usize>,
        array: &Array,
    ) -> Expr {
        let width = array.record_width;
        let words = array.words();
        let plane = width.div_ceil(8) as usize;
        let record = position
            .and_then(|pos| self.sequence_element(contents, pos))
            .map(|h| h as Handle);
        let Some(record) = record.filter(|&h| h != crate::objects::NULL) else {
            if array.record_four_state {
                let masks = (0..words).map(|i| low(array.word_width(i))).collect();
                return Expr::WideMaskedLiteral(width, vec![0; words], masks);
            }
            return Expr::WideLiteral(width, vec![0; words]);
        };
        let mut values = Vec::with_capacity(words);
        let mut masks = Vec::with_capacity(words);
        let mut any_unknown = false;
        for i in 0..words {
            let w = array.word_width(i);
            let bits = low(w);
            let len = w.div_ceil(8) as usize;
            let raw = self.load(record, i * 8, len);
            if array.record_four_state {
                let unknown = !self.load(record, plane + i * 8, len) & bits;
                any_unknown |= unknown != 0;
                values.push(!raw & bits & !unknown);
                masks.push(unknown);
            } else {
                values.push(raw & bits);
                masks.push(0);
            }
        }
        if any_unknown {
            Expr::WideMaskedLiteral(width, values, masks)
        } else {
            Expr::WideLiteral(width, values)
        }
    }

    fn store_field(&mut self, object: Handle, field: &Field, value: u64) {
        let bytes = field.width.div_ceil(8) as usize;
        if field.four_state {
            let bits = u64::MAX >> (64 - field.width);
            self.store(object, field.offset as usize, bytes, !value & bits);
            self.store(object, field.offset as usize + bytes, bytes, bits);
        } else {
            self.store(object, field.offset as usize, bytes, value);
        }
    }

    /// The solver variable of the member at `offset` of `object`, when the
    /// call solves the object and the member is random in it: not a state
    /// member, nor one whose rand_mode is off, nor any in a call that only
    /// checks (IEEE 1800-2023 18.8, 18.11.1), which keep their values.
    fn solver_variable(
        &mut self,
        object: Handle,
        offset: u32,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        check_only: bool,
    ) -> Option<usize> {
        let &(base, program) = solved.get(&object)?;
        let index = program
            .fields
            .iter()
            .position(|field| field.offset == offset)?;
        (!check_only && self.random_mode(object, offset, program.fields[index].random))
            .then_some(base + index)
    }

    /// Record arrays whose elements a constraint of another object reads.
    /// Their solver variables are allocated with the target object's own
    /// variables, including when it has no constraints of its own.
    fn member_arrays(
        &mut self,
        object: Handle,
        constraint: &Expr,
        named: &mut fxhash::FxHashSet<(Handle, u32)>,
    ) {
        constraint.any(&mut |expr| {
            let Expr::IndexedMember {
                handle,
                index,
                through,
                member,
                element: Some(_),
                ..
            } = expr
            else {
                return false;
            };
            let root = self.load(object, *handle as usize, crate::HANDLE_BYTES) as Handle;
            let mut record = |heap: &mut Self, mut target: Handle| {
                for &offset in through {
                    if target == crate::objects::NULL {
                        return;
                    }
                    target = heap.load(target, offset as usize, crate::HANDLE_BYTES) as Handle;
                }
                if target != crate::objects::NULL {
                    named.insert((target, *member));
                }
            };
            if index.is_some() {
                // A loop index is not known until unrolling. Any element
                // can supply the object; aliased elements name it once.
                for i in 0..self.sequence_len(root) {
                    if let Some(child) = self.sequence_element(root, i) {
                        record(self, child as Handle);
                    }
                }
            } else {
                record(self, root);
            }
            false
        });
    }

    fn sequence_operand(
        &self,
        handle: Handle,
        index: Option<usize>,
        width: u32,
        two_state: bool,
    ) -> Expr {
        let bits = u64::MAX >> (64 - width);
        let (value, mask) = index
            .and_then(|i| self.sequence_planes(handle, i))
            .unwrap_or((0, if two_state { 0 } else { bits }));
        if mask == 0 {
            Expr::Literal(width, value & bits)
        } else {
            Expr::MaskedLiteral(width, value & bits, mask & bits)
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_unique(
        &mut self,
        object: Handle,
        program: &Program,
        items: &[UniqueItem],
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        let mut values = Vec::new();
        for item in items {
            match item {
                UniqueItem::Scalar(expr) => {
                    values.push(self.unroll(
                        object, program, expr, loops, solved, arrays, check_only, inputs,
                    )?);
                }
                UniqueItem::Array {
                    array,
                    width,
                    range,
                } => {
                    if !(1..=64).contains(width) {
                        return Err("invalid constraint element width".into());
                    }
                    let read = program
                        .arrays
                        .get(*array)
                        .ok_or("invalid constraint array")?;
                    if !check_only
                        && !program.handles.contains(&read.offset)
                        && self.random_mode(object, read.offset, read.random)
                        && !arrays.elements.contains_key(&(object, *array))
                    {
                        return Err(
                            "a uniqueness constraint over an array the call randomizes".into()
                        );
                    }
                    let contents =
                        self.load(object, read.offset as usize, crate::HANDLE_BYTES) as Handle;
                    let length = match arrays.elements.get(&(object, *array)) {
                        Some(&(_, length)) => length,
                        None => self.sequence_len(contents),
                    };
                    let (start, end) = match range {
                        None => (0, length),
                        Some((lo, hi)) => {
                            if *lo > *hi || (*lo as usize) >= length {
                                (0, 0)
                            } else {
                                (*lo as usize, ((*hi as usize).min(length - 1)) + 1)
                            }
                        }
                    };
                    for pos in start..end {
                        if let Some(&(base, _)) = arrays.elements.get(&(object, *array)) {
                            values.push(Expr::Solved(base + pos));
                        } else {
                            values.push(self.sequence_operand(
                                contents,
                                Some(pos),
                                *width,
                                crate::containers::Layout(read.layout).two_state(),
                            ));
                        }
                    }
                }
            }
        }
        let pairs_count = values.len().saturating_mul(values.len().saturating_sub(1)) / 2;
        if pairs_count > 1_000_000 {
            return Err("uniqueness constraint expansion limit".into());
        }
        let mut pairs = Vec::with_capacity(pairs_count);
        for (i, left) in values.iter().enumerate() {
            for right in &values[i + 1..] {
                pairs.push(Expr::Binary {
                    op: "!=".into(),
                    left: Box::new(left.clone()),
                    right: Box::new(right.clone()),
                    signed: false,
                });
            }
        }
        Ok(combine_exprs(pairs, false))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_range_foreach(
        &mut self,
        object: Handle,
        program: &Program,
        start: i64,
        end: i64,
        body: &Expr,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        if start.abs_diff(end) > 65_536 {
            return Err("constraint foreach range limit".into());
        }
        let mut each = Vec::new();
        let mut index = start;
        loop {
            loops.push((usize::MAX, index as u64));
            each.push(self.unroll(
                object, program, body, loops, solved, arrays, check_only, inputs,
            )?);
            loops.pop();
            if index == end {
                break;
            }
            if start <= end {
                index += 1;
            } else {
                index -= 1;
            }
        }
        Ok(combine_exprs(each, false))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_dynamic_select(
        &mut self,
        object: Handle,
        program: &Program,
        value: &Expr,
        source_width: u32,
        offset: &Expr,
        width: u32,
        overlaps: &Expr,
        zero_fill: bool,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        let value = self.unroll(
            object, program, value, loops, solved, arrays, check_only, inputs,
        )?;
        let offset = self.unroll(
            object, program, offset, loops, solved, arrays, check_only, inputs,
        )?;
        let overlaps = self.unroll(
            object, program, overlaps, loops, solved, arrays, check_only, inputs,
        )?;
        let padding = |bits: u32| {
            if bits > 64 {
                let n = bits.div_ceil(64) as usize;
                if program.two_state || zero_fill {
                    Expr::WideLiteral(bits, vec![0; n])
                } else {
                    let mask = (0..n).map(|i| low(bits - 64 * i as u32)).collect();
                    Expr::WideMaskedLiteral(bits, vec![0; n], mask)
                }
            } else if program.two_state || zero_fill {
                Expr::Literal(bits, 0)
            } else {
                Expr::MaskedLiteral(bits, 0, low(bits))
            }
        };
        Ok(
            match (const_expr_bits(&overlaps), const_expr_bits(&offset)) {
                (Some((_, 0)), _) => padding(width),
                (Some(_), Some((w, off))) => {
                    let off = signed_bits(off, w);
                    if off >= i64::from(source_width) || off <= -i64::from(width) {
                        return Ok(padding(width));
                    }
                    let start = off.max(0) as u32;
                    let below = (-off).max(0) as u32;
                    let kept = (width - below).min(source_width - start);
                    let above = width - below - kept;
                    let shifted = if start == 0 {
                        value
                    } else {
                        Expr::Binary {
                            op: ">>".into(),
                            left: Box::new(value),
                            right: Box::new(Expr::Literal(32, u64::from(start))),
                            signed: false,
                        }
                    };
                    let selected = Expr::Resize {
                        value: Box::new(shifted),
                        width: kept,
                        signed: false,
                    };
                    if kept == width {
                        selected
                    } else {
                        let mut parts = Vec::new();
                        if above > 0 {
                            parts.push(padding(above));
                        }
                        parts.push(selected);
                        if below > 0 {
                            parts.push(padding(below));
                        }
                        Expr::Concat { parts, width }
                    }
                }
                _ => Expr::DynamicSelect {
                    value: Box::new(value),
                    source_width,
                    offset: Box::new(offset),
                    width,
                    overlaps: Box::new(overlaps),
                    zero_fill,
                },
            },
        )
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_reduce(
        &mut self,
        object: Handle,
        program: &Program,
        array: usize,
        op: ReduceOp,
        body: &Expr,
        width: u32,
        signed: bool,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        if !(1..=64).contains(&width) {
            return Err("invalid constraint reduction width".into());
        }
        let read = program
            .arrays
            .get(array)
            .ok_or("invalid constraint array")?;
        if !check_only
            && !program.handles.contains(&read.offset)
            && self.random_mode(object, read.offset, read.random)
            && !arrays.elements.contains_key(&(object, array))
        {
            return Err("a constraint reduction over an array the call randomizes".into());
        }
        let contents = self.load(object, read.offset as usize, crate::HANDLE_BYTES) as Handle;
        let length = match arrays.elements.get(&(object, array)) {
            Some(&(_, length)) => length,
            None => self.sequence_len(contents),
        };
        if length == 0 {
            let identity = match op {
                ReduceOp::Sum
                | ReduceOp::Or
                | ReduceOp::Xor
                | ReduceOp::LegacyProduct
                | ReduceOp::LegacyAnd => 0,
                ReduceOp::Product => 1,
                ReduceOp::And => low(width),
            };
            return Ok(Expr::Literal(width, identity));
        }
        let mut each = Vec::with_capacity(length);
        for index in 0..length as u64 {
            loops.push((array, index));
            each.push(self.unroll(
                object, program, body, loops, solved, arrays, check_only, inputs,
            )?);
            loops.pop();
        }
        let bin_op = match op {
            ReduceOp::Sum => "+",
            ReduceOp::Product | ReduceOp::LegacyProduct => "*",
            ReduceOp::And | ReduceOp::LegacyAnd => "&",
            ReduceOp::Or => "|",
            ReduceOp::Xor => "^",
        };
        while each.len() > 1 {
            let mut next = Vec::with_capacity(each.len().div_ceil(2));
            let mut iter = each.into_iter();
            while let Some(left) = iter.next() {
                next.push(match iter.next() {
                    Some(right) => {
                        if let Some(folded) = fold_literal_binary(bin_op, &left, &right, signed) {
                            folded
                        } else {
                            Expr::Binary {
                                op: bin_op.into(),
                                left: Box::new(left),
                                right: Box::new(right),
                                signed,
                            }
                        }
                    }
                    None => left,
                });
            }
            each = next;
        }
        Ok(each.pop().expect("non-empty reduction"))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_wide_zero_check(
        &mut self,
        object: Handle,
        program: &Program,
        op: &str,
        left: &Expr,
        right: &Expr,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Option<Result<Expr, String>> {
        for (value, zero) in [(left, right), (right, left)] {
            let mut zero = zero;
            while let Expr::Resize { value, .. } = zero {
                zero = value;
            }
            if !matches!(zero, Expr::Literal(_, 0)) {
                continue;
            }
            let (value, count) = match value {
                Expr::Binary {
                    op, left, right, ..
                } if op == ">>" => (left.as_ref(), Some(right.as_ref())),
                _ => (value, None),
            };
            let Expr::Element {
                level,
                member: None,
                width,
            } = value
            else {
                continue;
            };
            if *width <= 64 {
                continue;
            }
            let &(slot, position) = match loops.get(*level as usize) {
                Some(entry) => entry,
                None => return Some(Err("invalid constraint loop".into())),
            };
            let array = &program.arrays[slot];
            let count = match count {
                None => 0,
                Some(count) => {
                    let count = match self.unroll(
                        object, program, count, loops, solved, arrays, check_only, inputs,
                    ) {
                        Ok(expr) => expr,
                        Err(e) => return Some(Err(e)),
                    };
                    let (_, value, mask) = match self
                        .known(object, program, &count, check_only, inputs)
                    {
                        Some(known) => known,
                        None => return Some(Err("random shift of a wide array element".into())),
                    };
                    if mask != 0 {
                        return Some(Err(UNKNOWN_VALUE.into()));
                    }
                    value.min(u64::from(*width)) as u32
                }
            };
            let mut comparisons = Vec::new();
            for i in (count / 64) as usize..array.words() {
                let bits = array.word_width(i);
                let mask = u64::MAX >> (64 - bits);
                let ignore = count.saturating_sub(i as u32 * 64);
                if ignore >= bits {
                    continue;
                }
                let retained = mask << ignore & mask;
                let word = if let Some(&(base, _)) = arrays.elements.get(&(object, slot)) {
                    let word = Expr::Solved(base + position as usize * array.words() + i);
                    if ignore == 0 {
                        word
                    } else {
                        Expr::Binary {
                            op: "&".into(),
                            left: Box::new(word),
                            right: Box::new(Expr::Literal(bits, retained)),
                            signed: false,
                        }
                    }
                } else {
                    let contents =
                        self.load(object, array.offset as usize, crate::HANDLE_BYTES) as Handle;
                    let record = match self.sequence_element(contents, position as usize) {
                        Some(r) => r as Handle,
                        None => return Some(Err("constraint array element".into())),
                    };
                    let bytes = bits.div_ceil(8) as usize;
                    let value = self.load(record, i * 8, bytes);
                    // A logical shift discards both planes. Let the
                    // comparison decide if any remaining X/Z matters.
                    let (value, unknown) = if array.record_four_state {
                        let plane = width.div_ceil(8) as usize;
                        (!value, !self.load(record, plane + i * 8, bytes) & retained)
                    } else {
                        (value, 0)
                    };
                    if unknown == 0 {
                        Expr::Literal(bits, value & retained)
                    } else {
                        Expr::MaskedLiteral(bits, value & retained, unknown)
                    }
                };
                comparisons.push(Expr::Binary {
                    op: op.to_owned(),
                    left: Box::new(word),
                    right: Box::new(Expr::Literal(bits, 0)),
                    signed: false,
                });
            }
            return Some(Ok(combine_exprs(comparisons, op == "!=")));
        }
        None
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_foreach(
        &mut self,
        object: Handle,
        program: &Program,
        array: usize,
        body: &Expr,
        any: bool,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        let looped = program
            .arrays
            .get(array)
            .ok_or("invalid constraint array")?;
        let offset = looped.offset;
        // An array the call randomizes has a solver variable for
        // each element (see `Arrays`).
        if !check_only
            && !program.handles.contains(&offset)
            && self.random_mode(object, offset, looped.random)
            && !arrays.elements.contains_key(&(object, array))
        {
            return Err("a constraint loop over an array the call randomizes".into());
        }
        let contents = self.load(object, offset as usize, crate::HANDLE_BYTES) as Handle;
        // A random array has the elements of its solved size, which
        // a solve of sizes may have given it (see `Phase::Sizes`).
        let length = match arrays.elements.get(&(object, array)) {
            Some(&(_, length)) => length,
            None => self.sequence_len(contents),
        };
        let mut each = Vec::new();
        for index in 0..length as u64 {
            loops.push((array, index));
            each.push(self.unroll(
                object, program, body, loops, solved, arrays, check_only, inputs,
            )?);
            loops.pop();
        }
        Ok(combine_exprs(each, any))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_element(
        &mut self,
        object: Handle,
        program: &Program,
        level: u32,
        member: Option<u32>,
        width: u32,
        loops: &[(usize, u64)],
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
    ) -> Result<Expr, String> {
        if width == 0 || width > 65_536 || (member.is_some() && width > 64) {
            return Err("invalid constraint element width".into());
        }
        let &(array, index) = loops.get(level as usize).ok_or("invalid constraint loop")?;
        if member.is_none()
            && let Some(&(base, _)) = arrays.elements.get(&(object, array))
        {
            if width > 64 {
                let words = program.arrays[array].words();
                return Ok(Expr::WideSolved {
                    start: base + index as usize * words,
                    width,
                });
            }
            return Ok(Expr::Solved(base + index as usize));
        }
        let offset = program.arrays[array].offset;
        let contents = self.load(object, offset as usize, crate::HANDLE_BYTES) as Handle;
        if member.is_none() {
            if width > 64 {
                return Ok(self.wide_record_operand(
                    contents,
                    Some(index as usize),
                    &program.arrays[array],
                ));
            }
            return Ok(self.sequence_operand(
                contents,
                Some(index as usize),
                width,
                crate::containers::Layout(program.arrays[array].layout).two_state(),
            ));
        }
        let value = self
            .sequence_element(contents, index as usize)
            .ok_or("constraint array element")?;
        let value = match member {
            None => value,
            Some(member) => {
                let element = value as Handle;
                if element == crate::objects::NULL {
                    return Err("a null object handle in a constraint".into());
                }
                // A random member of an object the call solves is
                // its solver variable; a fixed one, its value.
                if let Some(field) = self.solver_variable(element, member, solved, check_only) {
                    return Ok(Expr::Solved(field));
                }
                self.load(element, member as usize, width.div_ceil(8) as usize)
            }
        };
        Ok(Expr::Literal(width, value & (u64::MAX >> (64 - width))))
    }

    #[inline(never)]
    fn unroll_sum(
        &mut self,
        object: Handle,
        program: &Program,
        array: usize,
        arrays: &Arrays,
    ) -> Result<Expr, String> {
        let summed = program
            .arrays
            .get(array)
            .ok_or("invalid constraint array")?;
        let width = summed.width;
        if !(1..=64).contains(&width) {
            return Err("invalid constraint array element width".into());
        }
        let contents = self.load(object, summed.offset as usize, crate::HANDLE_BYTES) as Handle;
        let length = self.sequence_len(contents);
        let mask = u64::MAX >> (64 - width);
        Ok(match arrays.elements.get(&(object, array)) {
            // The sum of the solver variables of its elements, at
            // their width, as a balanced tree.
            Some(&(base, length)) => {
                fn add(mut each: Vec<Expr>, width: u32) -> Expr {
                    match each.len() {
                        0 => Expr::Literal(width, 0),
                        1 => each.pop().expect("one term"),
                        len => {
                            let right = each.split_off(len / 2);
                            Expr::Binary {
                                op: "+".into(),
                                left: Box::new(add(each, width)),
                                right: Box::new(add(right, width)),
                                signed: false,
                            }
                        }
                    }
                }
                add(
                    (0..length)
                        .map(|index| Expr::Solved(base + index))
                        .collect(),
                    width,
                )
            }
            // The sum of its elements' values.
            None => {
                let mut total = 0u64;
                for index in 0..length {
                    let (value, unknown) = self
                        .sequence_planes(contents, index)
                        .ok_or("constraint array element")?;
                    if unknown != 0 {
                        return Ok(Expr::MaskedLiteral(width, 0, mask));
                    }
                    total = total.wrapping_add(value);
                }
                Expr::Literal(width, total & mask)
            }
        })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_member(
        &mut self,
        object: Handle,
        program: &Program,
        constraint: &Expr,
        handle: u32,
        member: u32,
        width: u32,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        if !(1..=64).contains(&width) {
            return Err("invalid constraint member width".into());
        }
        let mut position = |heap: &mut Self, index: &Expr| -> Result<usize, String> {
            let value = heap.unroll(
                object, program, index, loops, solved, arrays, check_only, inputs,
            )?;
            if let Expr::Literal(_, index) = value {
                return Ok(index as usize);
            }
            let (_, index, mask) = heap
                .known(object, program, &value, check_only, inputs)
                .ok_or("an array position the solver chooses in a constraint")?;
            Ok(if mask == 0 {
                index as usize
            } else {
                usize::MAX
            })
        };
        let mut target = match constraint {
            Expr::Member {
                input: Some(input), ..
            }
            | Expr::ChainedMember {
                input: Some(input), ..
            } => *inputs.get(*input).ok_or("missing constraint input")? as Handle,
            Expr::IndexedMember {
                index: Some(index), ..
            } => {
                let sequence = self.load(object, handle as usize, crate::HANDLE_BYTES) as Handle;
                let index = position(self, index)?;
                self.sequence_element(sequence, index).unwrap_or(0) as Handle
            }
            _ => self.load(object, handle as usize, crate::HANDLE_BYTES) as Handle,
        };
        for offset in constraint.intermediate_handles() {
            if target == crate::objects::NULL {
                return Err("a null object handle in a constraint".into());
            }
            target = self.load(target, *offset as usize, crate::HANDLE_BYTES) as Handle;
        }
        if target == crate::objects::NULL {
            return Err("a null object handle in a constraint".into());
        }
        if let Expr::IndexedMember {
            element: Some(index),
            ..
        } = constraint
        {
            let index = position(self, index)?;
            if let Some(&(_, child)) = solved.get(&target)
                && let Some(array) = child.arrays.iter().position(|array| array.offset == member)
            {
                return self.unroll(
                    target,
                    child,
                    &Expr::ElementAt {
                        array,
                        index: index as u64,
                        width,
                    },
                    loops,
                    solved,
                    arrays,
                    check_only,
                    inputs,
                );
            }
            let sequence = self.load(target, member as usize, crate::HANDLE_BYTES) as Handle;
            let two_state = self
                .container(sequence)
                .is_none_or(|array| array.layout().two_state());
            return Ok(self.sequence_operand(sequence, Some(index), width, two_state));
        }
        // A random member of an object the call solves is its
        // solver variable; a fixed one, or one of another object,
        // its value, which a guard reads before solving (18.5.13).
        if let Some(field) = self.solver_variable(target, member, solved, check_only) {
            return Ok(Expr::Solved(field));
        }
        let four_state = matches!(
            constraint,
            Expr::IndexedMember {
                four_state: true,
                ..
            }
        );
        let (value, mask) = self.scalar_bits(target, member, width, four_state);
        if mask == 0 {
            Ok(Expr::Literal(width, value))
        } else {
            Ok(Expr::MaskedLiteral(width, value, mask))
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_element_at(
        &mut self,
        object: Handle,
        program: &Program,
        constraint: &Expr,
        array: usize,
        width: u32,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        if width == 0 || width > 65_536 {
            return Err("invalid constraint element width".into());
        }
        let read = program
            .arrays
            .get(array)
            .ok_or("invalid constraint array")?;
        // The position, none with X or Z bits: that of a state
        // expression is known before solving (18.5.13); if the index depends
        // on solver variables, build a balanced mux tree over all elements.
        let (position, dynamic_index) = match constraint {
            Expr::ElementOf { index, .. } => {
                let index = self.unroll(
                    object, program, index, loops, solved, arrays, check_only, inputs,
                )?;
                match self.known(object, program, &index, check_only, inputs) {
                    Some((_, value, mask)) => (
                        (mask == 0)
                            .then_some(value)
                            .and_then(|v| usize::try_from(v).ok()),
                        None,
                    ),
                    None => (None, Some(index)),
                }
            }
            Expr::ElementAt { index, .. } => (usize::try_from(*index).ok(), None),
            _ => unreachable!("an element"),
        };
        if let Some(index_expr) = dynamic_index {
            let contents = self.load(object, read.offset as usize, crate::HANDLE_BYTES) as Handle;
            let (base_opt, length) = match arrays.elements.get(&(object, array)) {
                Some(&(base, length)) => (Some(base), length),
                None => {
                    if !check_only && self.random_mode(object, read.offset, read.random) {
                        return Err(
                            "a constraint on an element of an array the call randomizes".into()
                        );
                    }
                    (None, self.sequence_len(contents))
                }
            };
            if length > 1024 {
                return Err("random array index over more than 1024 elements".into());
            }
            let two_state = crate::containers::Layout(read.layout).two_state();
            let default = if width > 64 {
                self.wide_record_operand(0, None, read)
            } else {
                self.sequence_operand(0, None, width, two_state)
            };
            if length == 0 {
                return Ok(default);
            }
            let elems: Vec<Expr> = (0..length)
                .map(|pos| match base_opt {
                    Some(base) => {
                        if width > 64 {
                            Expr::WideSolved {
                                start: base + pos * read.words(),
                                width,
                            }
                        } else {
                            Expr::Solved(base + pos)
                        }
                    }
                    None => {
                        if width > 64 {
                            self.wide_record_operand(contents, Some(pos), read)
                        } else {
                            self.sequence_operand(contents, Some(pos), width, two_state)
                        }
                    }
                })
                .collect();
            fn mux_tree(index: &Expr, elems: &[Expr], lo: usize, hi: usize) -> Expr {
                if hi - lo == 1 {
                    return elems[lo].clone();
                }
                let mid = lo + (hi - lo) / 2;
                let cond = Expr::Binary {
                    op: "<".into(),
                    left: Box::new(index.clone()),
                    right: Box::new(Expr::Literal(64, mid as u64)),
                    signed: false,
                };
                Expr::Ite {
                    condition: Box::new(cond),
                    yes: Box::new(mux_tree(index, elems, lo, mid)),
                    no: Box::new(mux_tree(index, elems, mid, hi)),
                }
            }
            let in_bounds = Expr::Binary {
                op: "<".into(),
                left: Box::new(index_expr.clone()),
                right: Box::new(Expr::Literal(64, length as u64)),
                signed: false,
            };
            let tree = mux_tree(&index_expr, &elems, 0, length);
            return Ok(Expr::Ite {
                // X/Z makes the comparison X. An invalid index reads
                // the default, never a merge with a possible element
                // (7.4.5, Table 7-1). Only a known true selects the mux.
                condition: Box::new(Expr::Unary {
                    op: "two_state".into(),
                    value: Box::new(in_bounds),
                }),
                yes: Box::new(tree),
                no: Box::new(default),
            });
        }
        // An element past the end reads as the default value
        // (IEEE 1800-2023 7.4.5).
        if let Some(&(base, length)) = arrays.elements.get(&(object, array)) {
            return Ok(match position {
                Some(index) if index < length => {
                    if width > 64 {
                        Expr::WideSolved {
                            start: base + index * read.words(),
                            width,
                        }
                    } else {
                        Expr::Solved(base + index)
                    }
                }
                _ if width > 64 => self.wide_record_operand(0, None, read),
                _ => self.sequence_operand(
                    0,
                    None,
                    width,
                    crate::containers::Layout(read.layout).two_state(),
                ),
            });
        }
        if !check_only && self.random_mode(object, read.offset, read.random) {
            return Err("a constraint on an element of an array the call randomizes".into());
        }
        let contents = self.load(object, read.offset as usize, crate::HANDLE_BYTES) as Handle;
        if width > 64 {
            return Ok(self.wide_record_operand(contents, position, read));
        }
        Ok(self.sequence_operand(
            contents,
            position,
            width,
            crate::containers::Layout(read.layout).two_state(),
        ))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_dist(
        &mut self,
        object: Handle,
        program: &Program,
        membership: &Expr,
        choices: &[DistChoice],
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        let dynamic = choices.iter().any(|choice| choice.state.is_some());
        let mut resolved = Vec::new();
        for choice in choices {
            let mut weight = choice.weight.clone();
            if let Some(state) = &choice.state {
                weight *= state.multiplier(|expr| {
                    let value = self.unroll(
                        object, program, expr, loops, solved, arrays, check_only, inputs,
                    )?;
                    let (width, bits, mask) = self
                        .known(object, program, &value, check_only, inputs)
                        .ok_or("a distribution weight or per-value bound the solver chooses")?;
                    if mask != 0 {
                        return Err(UNKNOWN_VALUE.into());
                    }
                    Ok((width, bits))
                })?;
            }
            if weight == num_bigint::BigUint::ZERO {
                continue;
            }
            resolved.push(DistChoice {
                predicate: self.unroll(
                    object,
                    program,
                    &choice.predicate,
                    loops,
                    solved,
                    arrays,
                    check_only,
                    inputs,
                )?,
                weight,
                state: None,
            });
        }
        // Rebuild membership from the remaining items. A zero-weight
        // item does not exclude values covered by another item.
        let membership = if dynamic {
            combine_exprs(
                resolved
                    .iter()
                    .map(|choice| choice.predicate.clone())
                    .collect(),
                true,
            )
        } else {
            self.unroll(
                object, program, membership, loops, solved, arrays, check_only, inputs,
            )?
        };
        Ok(Expr::Dist {
            membership: Box::new(membership),
            choices: resolved,
        })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_ite(
        &mut self,
        object: Handle,
        program: &Program,
        condition: &Expr,
        yes: &Expr,
        no: &Expr,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        let condition = self.unroll(
            object, program, condition, loops, solved, arrays, check_only, inputs,
        )?;
        let known = self
            .known_scalar_or_truth(object, program, &condition, check_only, inputs)
            .map(known_truth);
        match known {
            Some(Some(true)) => {
                return self.unroll(
                    object, program, yes, loops, solved, arrays, check_only, inputs,
                );
            }
            Some(Some(false)) => {
                return self.unroll(
                    object, program, no, loops, solved, arrays, check_only, inputs,
                );
            }
            _ => {}
        }
        let yes = self.unroll(
            object, program, yes, loops, solved, arrays, check_only, inputs,
        )?;
        let no = self.unroll(
            object, program, no, loops, solved, arrays, check_only, inputs,
        )?;
        Ok(Expr::Ite {
            condition: Box::new(condition),
            yes: Box::new(yes),
            no: Box::new(no),
        })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn unroll_concat(
        &mut self,
        object: Handle,
        program: &Program,
        parts: &[Expr],
        width: u32,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        let mut unrolled = Vec::with_capacity(parts.len());
        for part in parts {
            unrolled.push(self.unroll(
                object, program, part, loops, solved, arrays, check_only, inputs,
            )?);
        }
        if width <= 64 && unrolled.iter().all(|p| matches!(p, Expr::Literal(..))) {
            let mut combined = 0u64;
            for p in &unrolled {
                if let Expr::Literal(pw, pv) = p {
                    combined = if *pw == 64 {
                        *pv
                    } else {
                        (combined << pw) | (*pv & low(*pw))
                    };
                }
            }
            Ok(Expr::Literal(width, combined & low(width)))
        } else {
            Ok(Expr::Concat {
                parts: unrolled,
                width,
            })
        }
    }

    fn unroll(
        &mut self,
        object: Handle,
        program: &Program,
        constraint: &Expr,
        loops: &mut Vec<(usize, u64)>,
        solved: &fxhash::FxHashMap<Handle, (usize, &Program)>,
        arrays: &Arrays,
        check_only: bool,
        inputs: &[u64],
    ) -> Result<Expr, String> {
        // The solver has word-sized variables. Test a wide value for zero
        // by testing each word still present after the logical shift. The
        // shift count is a state expression, evaluated before the solve.
        if let Expr::Binary {
            op, left, right, ..
        } = constraint
            && matches!(op.as_str(), "==" | "!=")
            && let Some(result) = self.unroll_wide_zero_check(
                object, program, op, left, right, loops, solved, arrays, check_only, inputs,
            )
        {
            return result;
        }
        Ok(match constraint {
            Expr::Unique(items) => self.unroll_unique(
                object, program, items, loops, solved, arrays, check_only, inputs,
            )?,
            Expr::RangeForeach { start, end, body } => self.unroll_range_foreach(
                object, program, *start, *end, body, loops, solved, arrays, check_only, inputs,
            )?,
            Expr::DynamicSelect {
                value,
                offset,
                width,
                overlaps,
                source_width,
                zero_fill,
            } => self.unroll_dynamic_select(
                object,
                program,
                value,
                *source_width,
                offset,
                *width,
                overlaps,
                *zero_fill,
                loops,
                solved,
                arrays,
                check_only,
                inputs,
            )?,
            Expr::Reduce {
                array,
                op,
                body,
                width,
                signed,
            } => self.unroll_reduce(
                object, program, *array, *op, body, *width, *signed, loops, solved, arrays,
                check_only, inputs,
            )?,
            Expr::Foreach { array, body } | Expr::Any { array, body } => self.unroll_foreach(
                object,
                program,
                *array,
                body,
                matches!(constraint, Expr::Any { .. }),
                loops,
                solved,
                arrays,
                check_only,
                inputs,
            )?,
            Expr::Index { level } => {
                let &(_, index) = loops
                    .get(*level as usize)
                    .ok_or("invalid constraint loop")?;
                Expr::Literal(32, index)
            }
            Expr::Element {
                level,
                member,
                width,
            } => self.unroll_element(
                object, program, *level, *member, *width, loops, solved, arrays, check_only,
            )?,
            Expr::Sum(array) => self.unroll_sum(object, program, *array, arrays)?,
            Expr::Member {
                handle,
                member,
                width,
                ..
            }
            | Expr::ChainedMember {
                handle,
                member,
                width,
                ..
            }
            | Expr::IndexedMember {
                handle,
                member,
                width,
                ..
            } => self.unroll_member(
                object, program, constraint, *handle, *member, *width, loops, solved, arrays,
                check_only, inputs,
            )?,
            Expr::ElementAt { array, width, .. } | Expr::ElementOf { array, width, .. } => self
                .unroll_element_at(
                    object, program, constraint, *array, *width, loops, solved, arrays, check_only,
                    inputs,
                )?,
            Expr::Enabled { index, value } => Expr::Enabled {
                index: *index,
                value: Box::new(self.unroll(
                    object, program, value, loops, solved, arrays, check_only, inputs,
                )?),
            },
            Expr::Soft { priority, value } => Expr::Soft {
                priority: *priority,
                value: Box::new(self.unroll(
                    object, program, value, loops, solved, arrays, check_only, inputs,
                )?),
            },
            // The body only reads formal arguments bound to scalar fields.
            // Preserve their references even if an operator inside the body
            // would short circuit: argument evaluation precedes the call.
            Expr::Function(_) => constraint.clone(),
            Expr::DisableSoft { .. } | Expr::SolveBefore { .. } => constraint.clone(),
            Expr::Handle(offset) => Expr::Literal(
                8 * crate::HANDLE_BYTES as u32,
                self.load(object, *offset as usize, crate::HANDLE_BYTES),
            ),
            Expr::Resize {
                value,
                width,
                signed,
            } => {
                let unrolled = self.unroll(
                    object, program, value, loops, solved, arrays, check_only, inputs,
                )?;
                if let Some((old, bits)) = const_expr_bits(&unrolled) {
                    let sign_neg = *signed && (bits >> (old - 1)) & 1 == 1;
                    if *width <= 64 {
                        let resized = if old >= *width {
                            bits & low(*width)
                        } else if sign_neg {
                            (bits | !low(old)) & low(*width)
                        } else {
                            bits
                        };
                        Expr::Literal(*width, resized)
                    } else {
                        let count = width.div_ceil(64) as usize;
                        let mut words = vec![if sign_neg { u64::MAX } else { 0 }; count];
                        words[0] = if sign_neg && old < 64 {
                            bits | !low(old)
                        } else {
                            bits
                        };
                        let top_w = (*width - (count as u32 - 1) * 64).min(64);
                        words[count - 1] &= low(top_w);
                        Expr::WideLiteral(*width, words)
                    }
                } else {
                    Expr::Resize {
                        value: Box::new(unrolled),
                        width: *width,
                        signed: *signed,
                    }
                }
            }
            Expr::Ite { condition, yes, no } => self.unroll_ite(
                object, program, condition, yes, no, loops, solved, arrays, check_only, inputs,
            )?,
            Expr::Concat { parts, width } => self.unroll_concat(
                object, program, parts, *width, loops, solved, arrays, check_only, inputs,
            )?,
            Expr::Unary { op, value } => {
                let unrolled = self.unroll(
                    object, program, value, loops, solved, arrays, check_only, inputs,
                )?;
                if let Expr::Literal(w, bits) = unrolled
                    && let Some(folded) = fold_literal_unary(op, w, bits)
                {
                    folded
                } else {
                    Expr::Unary {
                        op: op.clone(),
                        value: Box::new(unrolled),
                    }
                }
            }
            Expr::Power {
                base,
                exponent,
                signed,
                exponent_signed,
                two_state,
            } => Expr::Power {
                base: Box::new(self.unroll(
                    object, program, base, loops, solved, arrays, check_only, inputs,
                )?),
                exponent: Box::new(self.unroll(
                    object, program, exponent, loops, solved, arrays, check_only, inputs,
                )?),
                signed: *signed,
                exponent_signed: *exponent_signed,
                two_state: *two_state,
            },
            Expr::CountBits {
                value,
                ones,
                zeros,
                unknown,
            } => Expr::CountBits {
                value: Box::new(self.unroll(
                    object, program, value, loops, solved, arrays, check_only, inputs,
                )?),
                ones: *ones,
                zeros: *zeros,
                unknown: *unknown,
            },
            Expr::Binary {
                op,
                left,
                right,
                signed,
            } => {
                let left = self.unroll(
                    object, program, left, loops, solved, arrays, check_only, inputs,
                )?;
                // A guard whose value is known before solving (IEEE
                // 1800-2023 18.5.12), as that of `if` or `->` is the left
                // operand of `||`, decides whether what it guards applies:
                // when it does not, that is not unrolled, nor the handles it
                // names dereferenced. An X or Z guard decides nothing: what
                // it guards may then not be unrolled either (18.3).
                let known = self
                    .known_scalar_or_truth(object, program, &left, check_only, inputs)
                    .map(known_truth);
                match (op.as_str(), known) {
                    ("||", Some(Some(true))) => return Ok(Expr::Literal(1, 1)),
                    ("&&", Some(Some(false))) => return Ok(Expr::Literal(1, 0)),
                    _ => {}
                }
                let right = self
                    .unroll(
                        object, program, right, loops, solved, arrays, check_only, inputs,
                    )
                    .map_err(|reason| match known {
                        Some(None) => UNKNOWN_VALUE.to_owned(),
                        _ => reason,
                    })?;
                // Preserve the constant-shift path even for a wide left
                // operand. Counts are unsigned regardless of signedness.
                let right = if is_shift(op)
                    && let Expr::WideLiteral(_, words) = &right
                {
                    let count = if words.iter().skip(1).any(|word| *word != 0) {
                        u64::MAX
                    } else {
                        words.first().copied().unwrap_or(0)
                    };
                    Expr::Literal(64, count)
                } else {
                    right
                };
                if let Some(folded) = fold_literal_binary(op, &left, &right, *signed) {
                    return Ok(folded);
                }
                // The other operand of x && 1 or x || 0 may be any width.
                // Keep the operator for its one-bit truth conversion (11.4.7).
                Expr::Binary {
                    op: op.clone(),
                    left: Box::new(left),
                    right: Box::new(right),
                    signed: *signed,
                }
            }
            Expr::Dist {
                membership,
                choices,
            } => self.unroll_dist(
                object, program, membership, choices, loops, solved, arrays, check_only, inputs,
            )?,
            // A size the call does not solve is a known value (18.4).
            Expr::OrderedElements(_) => return Err("array order in a scalar constraint".into()),
            Expr::Size(index) => match arrays.sizes.get(&(object, *index)) {
                Some(&length) => Expr::Literal(32, length as u64),
                None => constraint.clone(),
            },
            Expr::WideField(index) => {
                let field = program
                    .wide_fields
                    .get(*index)
                    .ok_or("invalid wide constraint field")?;
                if let Some(&start) = arrays.wide_fields.get(&(object, *index)) {
                    Expr::WideSolved {
                        start,
                        width: field.width,
                    }
                } else {
                    self.wide_field_operand(object, field)
                }
            }
            Expr::MaskedLiteral(..)
            | Expr::Literal(..)
            | Expr::WideLiteral(..)
            | Expr::WideMaskedLiteral(..)
            | Expr::Field(_)
            | Expr::Input { .. }
            | Expr::Static(_)
            | Expr::Solved(_)
            | Expr::WideSolved { .. } => constraint.clone(),
        })
    }

    /// Register `program` for the objects of class `class`, once: the class
    /// of an object rand handles reach is known only at run time, and an
    /// object was constructed, which registers the program of its class.
    pub fn register_program(&mut self, class: u32, program: Registered) {
        self.programs.entry(class).or_insert(program);
    }

    /// Begin the pre_randomize visits of a randomize call of `object`, whose
    /// own hook ran (IEEE 1800-2023 18.6.2): the objects its enabled rand
    /// object handles refer to, by the handles its class registered. Each
    /// visited object adds those of its own once its hook ran
    /// ([`Heap::expand_visits`]), so a member a hook allocates is visited,
    /// each object once. Kept until [`Heap::end_visits`], so a randomize
    /// call inside a hook has its own.
    pub fn begin_visits(&mut self, object: Handle) -> usize {
        let mut visits = Visits {
            root: object,
            objects: Vec::new(),
            seen: fxhash::FxHashSet::from_iter([object]),
            discover: true,
        };
        let handles = self.registered_handles(object);
        self.reach(object, &handles, &mut visits.seen, &mut visits.objects);
        let count = visits.objects.len();
        self.visits.push(visits);
        count
    }

    /// Add the objects the enabled rand object handles of visited object
    /// `object` refer to, once its pre_randomize ran: the number of objects
    /// the visits in progress have now.
    pub fn expand_visits(&mut self, object: Handle) -> usize {
        let Some(mut visits) = self.visits.pop() else {
            return 0;
        };
        let handles = self.registered_handles(object);
        self.reach(object, &handles, &mut visits.seen, &mut visits.objects);
        let count = visits.objects.len();
        self.visits.push(visits);
        count
    }

    /// End the visits in progress. The members whose pre_randomize ran are
    /// those the solve of the call takes.
    pub fn end_visits(&mut self) {
        if let Some(visits) = self.visits.pop()
            && visits.discover
        {
            self.prepared.retain(|(root, _)| *root != visits.root);
            self.prepared.push((visits.root, visits.objects));
        }
    }

    /// The objects whose post_randomize runs (18.6.2): the rand object
    /// members the last successful solve took, without reading a handle
    /// again, since a hook may have changed them. Begun right after the
    /// solve, as [`Heap::begin_visits`] begins visits.
    pub fn begin_solved_visits(&mut self) -> usize {
        let objects = std::mem::take(&mut self.solved);
        let count = objects.len();
        self.visits.push(Visits {
            root: crate::objects::NULL,
            objects,
            seen: Default::default(),
            discover: false,
        });
        count
    }

    /// The rand object handles of the class of `object`, by its registered
    /// program.
    fn registered_handles(&self, object: Handle) -> Vec<u32> {
        match self.programs.get(&self.class_of(object)) {
            Some(Registered::Program(program) | Registered::Own { program, .. }) => {
                program.handles.clone()
            }
            _ => Vec::new(),
        }
    }

    /// Read each enabled rand handle, in declaration order. An array of
    /// class handles contributes its elements, never its container (18.4).
    fn random_children(&mut self, object: Handle, handles: &[u32]) -> Vec<Handle> {
        let mut children = Vec::with_capacity(handles.len());
        for &offset in handles {
            if !self.random_mode(object, offset, true) {
                continue;
            }
            let child = self.load(object, offset as usize, crate::HANDLE_BYTES) as Handle;
            if let Some(container) = self.container(child)
                && let crate::containers::Contents::Sequence(elements) = &container.contents
            {
                children.extend(elements.iter().map(|element| element.value as Handle));
            } else {
                children.push(child);
            }
        }
        children
    }

    /// Add to `found` the non-null objects the enabled (18.8) rand object
    /// handles at `handles` of `object` refer to that are not in `seen`.
    fn reach(
        &mut self,
        object: Handle,
        handles: &[u32],
        seen: &mut fxhash::FxHashSet<Handle>,
        found: &mut Vec<Handle>,
    ) {
        for child in self.random_children(object, handles) {
            if child != crate::objects::NULL && seen.insert(child) {
                found.push(child);
            }
        }
    }

    /// The rank of each object a randomize call of `object` reaches through
    /// its enabled rand object handles at `handles`, for the priorities of
    /// their soft constraints (IEEE 1800-2023 18.5.13.1): the indices of the
    /// handles on the path from `object`, ended by `u32::MAX`, so that a
    /// container is above the objects it contains and an object a later
    /// handle refers to is above one an earlier handle does; an object
    /// several handles reach takes the highest. `object` is `[u32::MAX]`.
    fn handle_ranks(
        &mut self,
        object: Handle,
        handles: &[u32],
    ) -> fxhash::FxHashMap<Handle, Vec<u32>> {
        let mut ranks = fxhash::FxHashMap::default();
        ranks.insert(object, vec![u32::MAX]);
        let mut pending = vec![(object, handles.to_vec(), Vec::new())];
        while let Some((current, handles, path)) = pending.pop() {
            for (index, child) in self
                .random_children(current, &handles)
                .into_iter()
                .enumerate()
            {
                if child == crate::objects::NULL {
                    continue;
                }
                let mut rank: Vec<u32> = path.clone();
                rank.push(index as u32);
                let prefix = rank.clone();
                rank.push(u32::MAX);
                // An object takes its best route, and so do the objects it
                // reaches: a better one revisits its handles. A route
                // through a cycle ranks below the route it leaves, so this
                // ends.
                if ranks.get(&child).is_none_or(|best| rank > *best) {
                    ranks.insert(child, rank);
                    pending.push((child, self.registered_handles(child), prefix));
                }
            }
        }
        ranks
    }

    /// The objects the enabled rand object handles at `handles` of `object`
    /// reach, each once and without `object`, breadth first, by the handles
    /// their classes registered.
    fn reached(&mut self, object: Handle, handles: &[u32]) -> Vec<Handle> {
        let mut seen = fxhash::FxHashSet::from_iter([object]);
        let mut found = Vec::new();
        self.reach(object, handles, &mut seen, &mut found);
        let mut next = 0;
        while let Some(&current) = found.get(next) {
            next += 1;
            let handles = self.registered_handles(current);
            self.reach(current, &handles, &mut seen, &mut found);
        }
        found
    }

    /// Whether class `class` registered its program.
    pub fn program_registered(&self, class: u32) -> bool {
        self.programs.contains_key(&class)
    }

    /// Evaluate against the state after pre_randomize and commit only a complete
    /// assignment. For ordinary constraints all legal joint values are equally
    /// likely given independent uniform words. Ordered stages, randc and dist
    /// apply the SystemVerilog distribution policies before each exact draw.
    /// A solver limit produces a runtime fault without a heuristic fallback.
    pub fn randomize_object(
        &mut self,
        handle: Handle,
        program: &Program,
        check_only: bool,
    ) -> bool {
        self.randomize_object_with_inputs(handle, program, check_only, &[])
    }

    /// Draw one legal tuple of the enabled random fields of a standalone
    /// scalar program. State fields stay fixed. Once soft preferences have
    /// been resolved, each distinct tuple has the same probability given
    /// independent uniform random words (see [`aplite::UniformSampler`]).
    /// The object's seeded stream supplies reproducible pseudorandom words.
    /// Use [`Self::randomize_object_uniform_with`] to supply independent entropy.
    ///
    /// Returns false for an unsatisfiable program. Unsupported policies
    /// (including `dist`, `randc`, `solve before` and staged calls) or exhausted sampling
    /// limits also set [`Fault::ConstraintRandomization`]. Neither failure
    /// writes any fields or substitutes a heuristic model.
    pub fn randomize_object_uniform(&mut self, handle: Handle, program: &Program) -> bool {
        self.solve(
            handle,
            program,
            false,
            &[],
            Limits::default(),
            SolveMode::Uniform(&mut Self::random_object),
        )
    }

    /// Like [`Self::randomize_object_uniform`], using caller-supplied words
    /// without advancing the object's random stream. Given independent
    /// uniform words, each legal tuple is equally likely conditional on
    /// success, including when a draw needs more than 64 bits.
    pub fn randomize_object_uniform_with(
        &mut self,
        handle: Handle,
        program: &Program,
        mut next: impl FnMut() -> u64,
    ) -> bool {
        self.solve(
            handle,
            program,
            false,
            &[],
            Limits::default(),
            SolveMode::Uniform(&mut |_, _| next()),
        )
    }

    fn check_uniform_program(&self, handle: Handle, program: &Program) -> Result<(), String> {
        if !program.arguments.is_empty()
            || !program.argument_guards.is_empty()
            || self.arguments.iter().any(|args| args.object == handle)
            || self.staged.iter().any(|stage| stage.object == handle)
            || self.prepared.iter().any(|(root, _)| *root == handle)
            || self.visits.iter().any(|visit| visit.root == handle)
        {
            return Err("uniform sampling does not support staged randomization".into());
        }
        if !program.arrays.is_empty()
            || !program.handles.is_empty()
            || !program.wide_fields.is_empty()
            || !program.unknown_inputs.is_empty()
            || program.constraints.iter().any(|constraint| {
                constraint.any(&mut |expr| {
                    matches!(
                        expr,
                        Expr::Input { .. }
                            | Expr::Function(_)
                            | Expr::Handle(_)
                            | Expr::Member { .. }
                            | Expr::ChainedMember { .. }
                            | Expr::IndexedMember { .. }
                    )
                })
            })
        {
            return Err("uniform sampling requires scalar fields without external inputs".into());
        }
        if program.fields.iter().any(|field| field.cyclic)
            || program.constraints.iter().any(|constraint| {
                constraint
                    .any(&mut |expr| matches!(expr, Expr::Dist { .. } | Expr::SolveBefore { .. }))
            })
        {
            return Err("uniform sampling does not support randc, dist or solve before".into());
        }
        // Every coordinate of the sampled tuple must survive writeback.
        let length = self
            .object_bytes(handle)
            .ok_or("invalid uniform object")?
            .len();
        let mut fields = program.fields.iter().collect::<Vec<_>>();
        fields.sort_unstable_by_key(|field| field.offset);
        let mut end = 0;
        for field in fields {
            let start = field.offset as usize;
            let bytes = field.width.div_ceil(8) as usize * if field.four_state { 2 } else { 1 };
            if start < end || start > length || bytes > length - start {
                return Err("uniform sampling requires disjoint fields within the object".into());
            }
            end = start + bytes;
        }
        Ok(())
    }

    /// Solve using call-local, read-only scalar values. Inputs are not retained
    /// in the object or its RNG state and are never included in the projection.
    pub fn randomize_object_with_inputs(
        &mut self,
        handle: Handle,
        program: &Program,
        check_only: bool,
        inputs: &[u64],
    ) -> bool {
        self.randomize_object_with_limits(handle, program, check_only, inputs, Limits::default())
    }

    /// The next value of the cycle of randc `field` of `object`, solver
    /// variable `name`, that its constraints `own`, which name no other
    /// random variable, allow (IEEE 1800-2023 18.4.2): a value the cycle has
    /// not produced, each as likely, or else one of a new cycle. With it,
    /// its entry among those left and whether the cycle restarts, which
    /// take effect when the call succeeds; `Some(None)` when no value of
    /// the field's domain is allowed, and `None` when the constraints
    /// cannot be evaluated alone. Random entries are tried first, so that
    /// a cycle its constraints hardly restrict, such as one no constraint
    /// names, takes each value at once. After those misses, draw uniformly
    /// by rank if the cycle has produced at most [`EXCLUDED`] values and
    /// the remaining values can be counted within budget. Otherwise draw
    /// uniformly from a list of the legal entries (see `Heap::draw_allowed`).
    #[allow(clippy::type_complexity)]
    fn next_cyclic(
        &mut self,
        object: Handle,
        field: &Field,
        name: &str,
        own: &[Term],
    ) -> Option<Option<(u64, usize, bool)>> {
        let size = cycle_size(field);
        let constraints = own
            .iter()
            .enumerate()
            .map(|(index, term)| (index.to_string(), term.clone()))
            .collect::<aplite::Env>();
        let allows = |value: u64| -> Option<bool> {
            if constraints.is_empty() {
                return Some(true);
            }
            let assignments = std::collections::BTreeMap::from([(
                name.to_owned(),
                Scalar::Bv {
                    width: field.width,
                    value,
                },
            )]);
            let results = aplite::finite::evaluate_scalar_terms(
                &constraints,
                &assignments,
                Limits::default(),
            )
            .ok()?;
            Some(results.values().all(|result| *result == Scalar::Bool(true)))
        };
        for restart in [false, true] {
            let left = if restart {
                size as usize
            } else {
                self.cycle_left(object, field.offset, size)
            };
            let entry = |heap: &mut Self, index: usize| {
                if restart {
                    index as u64
                } else {
                    heap.cycle_entry(object, field.offset, size, index)
                }
            };
            for _ in 0..64 {
                let index = self.random_below(object, left as u64) as usize;
                let value = cycle_value(field, entry(self, index));
                if allows(value)? {
                    return Some(Some((value, index, restart)));
                }
            }
            let produced = size as usize - left;
            if produced <= EXCLUDED {
                // A sparse domain can be much cheaper to count than to scan.
                let term = var(name.to_owned(), Sort::Bv(field.width));
                let mut formula = own.iter().cloned().fold(boolv(true), and);
                if !field.domain.is_empty() {
                    formula = and(
                        formula,
                        member(&term, field.width, field.domain.iter().copied()),
                    );
                }
                if !restart && produced > 0 {
                    let values = self
                        .cycle_entries(object, field.offset, size, false)
                        .into_iter()
                        .map(|entry| cycle_value(field, entry));
                    formula = and(formula, not(member(&term, field.width, values)));
                }
                let projection = aplite::Env::from([(name.to_owned(), term)]);
                if let Ok(sampler) =
                    aplite::UniformSampler::new(&formula, &projection, Limits::default())
                {
                    let outcome = sampler.sample_with(|| self.random_object(object));
                    match outcome.verdict {
                        Verdict::Sat => {
                            let Scalar::Bv { value, .. } = outcome.context_values.get(name)? else {
                                return None;
                            };
                            let target = cycle_index(field, *value)?;
                            let index = if restart {
                                target as usize
                            } else {
                                self.cycle_position(object, field.offset, size, target)?
                            };
                            return Some(Some((*value, index, restart)));
                        }
                        Verdict::Unsat => continue,
                        Verdict::Unknown => {}
                    }
                }
            }
            // The entries left that the constraints allow, listed once per
            // cycle and set of constraints (see `Heap::draw_allowed`); a new
            // cycle is listed whole, once.
            if !restart {
                let key = format!("{field:?} {own:?}");
                let mut allows_entry = |entry: u64| allows(cycle_value(field, entry));
                match self.draw_allowed(object, field.offset, size, key, &mut allows_entry)? {
                    Some((entry, index)) => {
                        return Some(Some((cycle_value(field, entry), index, false)));
                    }
                    None => continue,
                }
            }
            let mut allowed = Vec::new();
            for index in 0..left {
                if allows(cycle_value(field, entry(self, index)))? {
                    allowed.push(index);
                }
            }
            if !allowed.is_empty() {
                let index = allowed[self.random_below(object, allowed.len() as u64) as usize];
                return Some(Some((
                    cycle_value(field, entry(self, index)),
                    index,
                    restart,
                )));
            }
        }
        Some(None)
    }

    /// Solve the random variables in the arguments of the functions the
    /// constraints of `program` call, by the constraints that name no other
    /// variable and read no value of a call, `inputs` the values those read
    /// (IEEE 1800-2023 18.5.11): whether they have a solution. The object
    /// keeps its values; the solution is the values of the arguments
    /// ([`Heap::argument_value`]) and holds the variables for the next
    /// solve of the object, which takes every constraint.
    pub fn solve_arguments(
        &mut self,
        handle: Handle,
        program: &Program,
        check_only: bool,
        inputs: &[u64],
    ) -> bool {
        // A solve of this object that did not reach its solve of the rest
        // left its solution behind.
        self.arguments
            .retain(|arguments| arguments.object != handle);
        self.solve(
            handle,
            program,
            check_only,
            inputs,
            Limits::default(),
            SolveMode::SystemVerilog(Phase::Arguments),
        )
    }

    /// The value of argument `index` of the solve of arguments of the
    /// innermost randomize call in progress.
    pub fn argument_value(&self, index: usize) -> u64 {
        self.arguments
            .last()
            .and_then(|arguments| arguments.values.get(index).copied())
            .unwrap_or(0)
    }

    fn randomize_object_with_limits(
        &mut self,
        handle: Handle,
        program: &Program,
        check_only: bool,
        inputs: &[u64],
        limits: Limits,
    ) -> bool {
        self.solve(
            handle,
            program,
            check_only,
            inputs,
            limits,
            SolveMode::SystemVerilog(Phase::All),
        )
    }

    fn solve(
        &mut self,
        handle: Handle,
        program: &Program,
        check_only: bool,
        inputs: &[u64],
        limits: Limits,
        mode: SolveMode<'_>,
    ) -> bool {
        if !self.check_object(handle, 0) {
            return false;
        }
        let result = (|| -> Result<bool, String> {
            let (phase, uniform) = match mode {
                SolveMode::SystemVerilog(phase) => (phase, None),
                SolveMode::Uniform(next) => {
                    self.check_uniform_program(handle, program)?;
                    (Phase::All, Some(next))
                }
            };
            // The sizes a solve of sizes gave this call's arrays.
            // A solve of arguments takes those of a solve of sizes just
            // before it, the solve of the rest those of either.
            // This call's sizes: those of another call stay for it, as a
            // function a constraint calls may randomize another object
            // between the solves of this call.
            let mine =
                |staged: &Staged| staged.object == handle && (phase == Phase::All || !staged.kept);
            let Staged {
                sizes: presized,
                prior,
                ..
            } = match phase {
                Phase::All | Phase::Arguments => self
                    .staged
                    .iter()
                    .rposition(mine)
                    .map(|position| self.staged.remove(position))
                    .unwrap_or_default(),
                Phase::Sizes => Staged::default(),
            };
            // A solve of arguments starts a call: what an earlier call of
            // the object left behind is not its.
            if phase == Phase::Arguments {
                self.staged.retain(|staged| staged.object != handle);
            }
            // The object and those its enabled rand handles refer to, each
            // once, with the program of its class (18.4, 18.8). The handles
            // themselves are never changed.
            let mut members: Vec<(Handle, std::sync::Arc<Program>)> =
                vec![(handle, std::sync::Arc::new(program.clone()))];
            // The members are those whose pre_randomize ran, also of classes
            // with nothing to solve; post_randomize runs on them (18.6.2).
            // A check takes the same: randomize(null) makes the rand handles
            // of the object state too (18.11, 18.11.1). A call that ran no
            // hooks finds them here.
            let participants = match self.prepared.iter().rposition(|(root, _)| *root == handle) {
                Some(position) => self.prepared.remove(position).1,
                None => self.reached(handle, &program.handles),
            };
            // The arguments of the calls of the blocks that are on, each in
            // its block's constraint mode (18.5.11, 18.9); those of a block
            // that is off are none.
            let arguments = program
                .arguments
                .iter()
                .map(|argument| match argument {
                    Expr::Enabled { index, value } => self
                        .constraint_mode(handle, *index)
                        .then(|| value.as_ref().clone()),
                    argument => Some(argument.clone()),
                })
                .collect::<Vec<_>>();
            for &child in &participants {
                // A class that registered nothing has nothing to solve.
                match self.programs.get(&self.class_of(child)) {
                    None => {}
                    Some(Registered::Program(nested)) => members.push((child, nested.clone())),
                    Some(Registered::Own { reason, .. } | Registered::Unsupported(reason)) => {
                        return Err(format!("rand object member: {reason}"));
                    }
                }
            }
            let mut projection = Env::new();
            let mut terms = Vec::new();
            let mut active = Vec::new();
            let mut cyclic = Vec::new();
            // The X and Z bits of the 4-state state values of the call, the
            // values of its state fields, and whether those bits decide the
            // truth of each constraint the call takes or of a guard, which
            // is an error (IEEE 1800-2023 18.3), by 4-state semantics (see
            // [`Expr::four_state`]): a bit an operation leaves out decides
            // nothing.
            let mut unknown = Unknown {
                two_state: program.two_state,
                ..Unknown::default()
            };
            for &(input, mask) in &program.unknown_inputs {
                if let Some(&bits) = inputs.get(mask) {
                    unknown.inputs.insert(input, bits);
                }
            }
            let mut state = std::collections::BTreeMap::new();
            let mut checks = Vec::new();
            let mut clauses = Vec::new();
            // The hard constraints, each as a term.
            let mut hard = Vec::new();
            let mut bases = Vec::new();
            let mut size_terms = Vec::new();
            let mut size_bases = Vec::new();
            let mut refills = Vec::new();
            let mut wide_active: Vec<(usize, usize, Handle, &Field)> = Vec::new();
            // The solver variables of the elements of the arrays and their
            // known sizes (see [`Arrays`]).
            let mut arrays = Arrays::default();
            // The random arrays whose size and elements constraints name,
            // with the variables of their sizes, in a solve of sizes; in a
            // solve of the rest, whether one has no size yet (18.5.7.1).
            let mut staged: Vec<(Handle, usize, String)> = Vec::new();
            let mut unsized_arrays = false;
            let mut ordering = sampling::Ordering::default();
            let mut predecessors = Vec::new();
            // The soft constraints, with their ranks and the variables
            // that appear in them, and the variables `disable soft` names,
            // with its ranks (18.5.13).
            let mut soft: Vec<Soft> = Vec::new();
            let mut disabled: Vec<(Rank, String, Option<Term>)> = Vec::new();
            let ranks = self.handle_ranks(handle, &program.handles);
            let mut limited = boolv(true);
            let mut bounded = false;
            // The constraints of each object that take part, by their
            // constraint modes (18.9), with those of the call: every
            // decision below reads this one set.
            let mut constraints: Vec<Vec<&Expr>> = Vec::new();
            let mut named_arrays = fxhash::FxHashSet::default();
            for argument in arguments.iter().flatten() {
                self.member_arrays(handle, argument, &mut named_arrays);
            }
            for (object, current) in &members {
                let mut enabled = Vec::new();
                for constraint in &current.constraints {
                    match constraint {
                        Expr::Enabled { index, value } => {
                            if self.constraint_mode(*object, *index) {
                                enabled.push(value.as_ref());
                            }
                        }
                        constraint => enabled.push(constraint),
                    }
                }
                for constraint in &enabled {
                    self.member_arrays(*object, constraint, &mut named_arrays);
                }
                constraints.push(enabled);
            }
            // A function on a nested object participates in its parent's
            // solve too. With no external calls to request the argument
            // phase, run it here and keep its solution for the final solve.
            let calls_function =
                |value: &Expr| value.any(&mut |expr| matches!(expr, Expr::Function(_)));
            if phase == Phase::All
                && !self.arguments.iter().any(|args| args.object == handle)
                && constraints
                    .iter()
                    .flatten()
                    .any(|value| calls_function(value))
            {
                self.prepared.push((handle, participants));
                if !presized.is_empty() {
                    self.staged.push(Staged {
                        object: handle,
                        kept: false,
                        sizes: presized,
                        prior,
                    });
                }
                return Ok(self.solve(
                    handle,
                    program,
                    check_only,
                    inputs,
                    limits.clone(),
                    SolveMode::SystemVerilog(Phase::Arguments),
                ) && self.solve(
                    handle,
                    program,
                    check_only,
                    inputs,
                    limits,
                    SolveMode::SystemVerilog(Phase::All),
                ));
            }
            for (position, (object, current)) in members.iter().enumerate() {
                let (object, current) = (*object, current.as_ref());
                bases.push(terms.len());
                for field in &current.fields {
                    if !(1..=64).contains(&field.width) {
                        return Err("invalid constraint field width".into());
                    }
                    let name = terms.len().to_string();
                    let mut term = var(name.clone(), Sort::Bv(field.width));
                    let enabled =
                        !check_only && self.random_mode(object, field.offset, field.random);
                    if enabled {
                        projection.insert(name, term.clone());
                        active.push((terms.len(), object, field));
                        if !field.domain.is_empty() {
                            clauses.push(member(&term, field.width, field.domain.iter().copied()));
                        }
                        if field.cyclic {
                            if field.domain.is_empty() && field.width > 16
                                || field.domain.len() > 1 << 16
                            {
                                return Err("randc property with more than 65536 values".into());
                            }
                            cyclic.push((object, field, term.clone()));
                        }
                    } else {
                        // Its known bits, with the mask of its X and Z bits.
                        let (value, bits) = self.field_bits(object, field);
                        term = bv(field.width, value);
                        unknown.fields.insert(terms.len(), bits);
                        state.insert(
                            name,
                            Scalar::Bv {
                                width: field.width,
                                value,
                            },
                        );
                    }
                    terms.push(term);
                }
                // Constrained random wide properties (>64 bits) allocate
                // consecutive 64-bit solver limbs only when an enabled
                // constraint names them; unconstrained wide properties keep
                // drawing directly via `draw_wide_field`.
                for (wide_idx, field) in current.wide_fields.iter().enumerate() {
                    let named = constraints[position]
                        .iter()
                        .any(|constraint| constraint.names_wide(wide_idx))
                        || (position == 0
                            && arguments
                                .iter()
                                .flatten()
                                .any(|argument| argument.names_wide(wide_idx)));
                    if !named {
                        continue;
                    }
                    let enabled =
                        !check_only && self.random_mode(object, field.offset, field.random);
                    if enabled {
                        if field.width <= 64 || field.width > 65_536 {
                            return Err("invalid wide constraint field width".into());
                        }
                        let start = terms.len();
                        let words = field.words();
                        for word in 0..words {
                            let name = terms.len().to_string();
                            let w = field.word_width(word);
                            let term = var(name.clone(), Sort::Bv(w));
                            projection.insert(name, term.clone());
                            terms.push(term);
                        }
                        arrays.wide_fields.insert((object, wide_idx), start);
                        wide_active.push((start, words, object, field));
                    }
                }
                // The size of each array: a solver variable while the array
                // is random and a constraint names its size, then resized to
                // it; otherwise its size, kept (IEEE 1800-2023 18.4).
                size_bases.push(size_terms.len());
                for (index, array) in current.arrays.iter().enumerate() {
                    let contents = self.load(object, array.offset as usize, crate::HANDLE_BYTES);
                    let length = self.sequence_len(contents as Handle);
                    let enabled = !check_only
                        && !current.handles.contains(&array.offset)
                        && self.random_mode(object, array.offset, array.random);
                    if enabled && !(1..=64).contains(&array.width) {
                        return Err("invalid random array element width".into());
                    }
                    let sized = enabled
                        && (constraints[position].iter().any(|constraint| {
                            !matches!(constraint, Expr::SolveBefore { .. })
                                && constraint.names_size(index)
                        }) || position == 0
                            && arguments
                                .iter()
                                .flatten()
                                .any(|argument| argument.names_size(index)));
                    // An order alone keeps the size, but its element operands
                    // still need solver variables for the ordered draw.
                    let named = enabled
                        && (named_arrays.contains(&(object, array.offset))
                            || constraints[position]
                                .iter()
                                .any(|constraint| constraint.names_elements(index))
                            || position == 0
                                && arguments
                                    .iter()
                                    .flatten()
                                    .any(|argument| argument.names_elements(index)));
                    // The size of an array whose size and elements
                    // constraints name is solved first, and is then state
                    // to the constraints on the elements (18.5.7.1).
                    let solved_size = presized.get(&(object, index)).copied();
                    if sized && named && phase != Phase::Sizes && solved_size.is_none() {
                        unsized_arrays = true;
                    }
                    let length = solved_size.unwrap_or(length);
                    let sized = sized && solved_size.is_none();
                    let term = if sized {
                        let name = format!("s{}", size_terms.len());
                        let term = var(name.clone(), Sort::Bv(32));
                        projection.insert(name.clone(), term.clone());
                        clauses.push(node(Sort::Bool, "bvsle", vec![bv(32, 0), term.clone()]));
                        let capacity = crate::containers::Layout(array.layout).capacity();
                        if capacity != usize::MAX {
                            clauses.push(node(
                                Sort::Bool,
                                "bvule",
                                vec![term.clone(), bv(32, capacity as u64)],
                            ));
                        }
                        let has_size_constraint = constraints[position].iter().any(|constraint| {
                            !matches!(constraint, Expr::SolveBefore { .. })
                                && constraint.names_size(index)
                        });
                        let limit = if has_size_constraint {
                            ARRAY_SIZE_LIMIT
                        } else {
                            ARGUMENT_SIZE_LIMIT
                        };
                        limited = and(
                            limited,
                            node(Sort::Bool, "bvule", vec![term.clone(), bv(32, limit)]),
                        );
                        bounded = true;
                        Some(name)
                    } else {
                        None
                    };
                    size_terms.push(match &term {
                        Some(name) => var(name.clone(), Sort::Bv(32)),
                        None => {
                            arrays.sizes.insert((object, index), length);
                            bv(32, length as u64)
                        }
                    });
                    // A random array whose elements a constraint names has a
                    // solver variable for each (18.4, 18.5.8): its size is
                    // the one it has or a solve of sizes gave it.
                    if let (true, Some(name)) = (named && phase == Phase::Sizes, &term) {
                        staged.push((object, index, name.clone()));
                    }
                    let elements = if named && term.is_none() {
                        let base = terms.len();
                        for word in 0..length * array.words() {
                            let name = terms.len().to_string();
                            let width = array.word_width(word % array.words());
                            let element = var(name.clone(), Sort::Bv(width));
                            projection.insert(name, element.clone());
                            if !array.domain.is_empty() {
                                clauses.push(member(
                                    &element,
                                    array.width,
                                    array.domain.iter().copied(),
                                ));
                            }
                            terms.push(element);
                        }
                        arrays.elements.insert((object, index), (base, length));
                        Some(base)
                    } else {
                        None
                    };
                    if enabled {
                        refills.push((object, array, term, length, elements));
                    }
                }
            }
            // A solve of sizes first, then of the rest with those sizes
            // (18.5.7.1), each with the members whose hooks ran.
            // A solve of sizes gives no set of sizes with which the rest had
            // no solution.
            if phase == Phase::Sizes {
                for rejected in &self.rejected_sizes {
                    let same = staged
                        .iter()
                        .filter_map(|(object, array, name)| {
                            rejected.get(&(*object, *array)).map(|size| {
                                eq(var(name.clone(), Sort::Bv(32)), bv(32, *size as u64))
                            })
                        })
                        .reduce(and);
                    if let Some(same) = same {
                        clauses.push(not(same));
                    }
                }
            }
            // 18.5.7.1 solves sizes first only for the iterative constraints
            // on the elements: when the rest has no solution with the sizes,
            // as a constraint on an element at a constant position may need
            // another, other sizes are tried, a bounded number of times.
            if unsized_arrays {
                let mut rejected = Vec::new();
                for _ in 0..SIZE_ATTEMPTS {
                    self.prepared.push((handle, participants.clone()));
                    self.rejected_sizes = rejected.clone();
                    let sized = self.solve(
                        handle,
                        program,
                        check_only,
                        inputs,
                        limits.clone(),
                        SolveMode::SystemVerilog(Phase::Sizes),
                    );
                    self.rejected_sizes.clear();
                    if !sized {
                        return Ok(false);
                    }
                    let sizes = self
                        .staged
                        .last()
                        .filter(|staged| staged.object == handle && !staged.kept)
                        .map(|staged| staged.sizes.clone());
                    if self.solve(
                        handle,
                        program,
                        check_only,
                        inputs,
                        limits.clone(),
                        SolveMode::SystemVerilog(phase),
                    ) {
                        return Ok(true);
                    }
                    match sizes {
                        Some(sizes) if self.fault.is_none() => rejected.push(sizes),
                        _ => return Ok(false),
                    }
                }
                return Ok(false);
            }
            // The items of each distribution the call solves, with their
            // weights (18.5.3).
            let mut distributions: Vec<Vec<(Term, num_bigint::BigUint)>> = Vec::new();
            // The first solver variable of each object the call solves.
            let solved: fxhash::FxHashMap<Handle, (usize, &Program)> = members
                .iter()
                .zip(&bases)
                .map(|((object, current), &base)| (*object, (base, current.as_ref())))
                .collect();
            // The random variables in the arguments of the calls, which a
            // solve of arguments takes alone (18.5.11).
            // A call whose guard is known not to hold is not made: its
            // arguments are none (18.5.13).
            let mut arguments = arguments;
            // The guards that must not hold, of calls whose arguments
            // cannot be read.
            let mut unmade = Vec::new();
            for (index, guard) in program.argument_guards.iter().enumerate() {
                let Some(guard) = guard else {
                    continue;
                };
                if arguments.get(index).is_none_or(Option::is_none) {
                    continue;
                }
                let Ok(unrolled) = self.unroll(
                    handle,
                    program,
                    guard,
                    &mut Vec::new(),
                    &solved,
                    &arrays,
                    check_only,
                    inputs,
                ) else {
                    continue;
                };
                let known = self
                    .known_scalar_or_truth(handle, program, &unrolled, check_only, inputs)
                    .map(known_truth);
                if known == Some(Some(false)) {
                    arguments[index] = None;
                    continue;
                }
                // An argument that cannot be read, as through a null
                // handle, leaves the call to a guard that does not hold:
                // the solver takes the guard false and the call is not
                // made. One whose guard holds before solving fails below.
                if known.is_none()
                    && let Some(argument) = &arguments[index]
                    && self
                        .unroll(
                            handle,
                            program,
                            argument,
                            &mut Vec::new(),
                            &solved,
                            &arrays,
                            check_only,
                            inputs,
                        )
                        .is_err()
                    && !unmade.iter().any(|(unmade, _)| *unmade == guard)
                {
                    unmade.push((guard, unrolled));
                }
            }
            // A call not made has no arguments, nor flag (see
            // `Program::argument_guards`).
            for (argument, guard) in arguments.iter_mut().zip(&program.argument_guards) {
                if guard
                    .as_ref()
                    .is_some_and(|guard| unmade.iter().any(|(unmade, _)| *unmade == guard))
                {
                    *argument = None;
                }
            }
            // An element of an array an argument names, as `a[0]`, is its
            // solver variable, as are those of an array whose sum it takes.
            // A solve of sizes takes no argument.
            let mut ordered = Vec::new();
            if phase == Phase::Arguments {
                // Unroll each enclosing guard first. A skipped function
                // call contributes no arguments (18.5.11, 18.5.13).
                for (position, enabled) in constraints.iter().enumerate() {
                    let (object, current) = &members[position];
                    for constraint in enabled.iter().filter(|expr| calls_function(expr)) {
                        let constraint = self.unroll(
                            *object,
                            current,
                            constraint,
                            &mut Vec::new(),
                            &solved,
                            &arrays,
                            check_only,
                            inputs,
                        )?;
                        constraint.any(&mut |expr| {
                            if let Expr::Function(value) = expr {
                                value.variables(
                                    bases[position],
                                    size_bases[position],
                                    &mut ordered,
                                );
                            }
                            false
                        });
                    }
                }
            }
            for argument in arguments.iter().flatten().filter(|_| phase != Phase::Sizes) {
                let argument = self.unroll(
                    handle,
                    program,
                    argument,
                    &mut Vec::new(),
                    &solved,
                    &arrays,
                    check_only,
                    inputs,
                )?;
                argument.variables(0, 0, &mut ordered);
            }
            ordered.sort_unstable();
            ordered.dedup();
            // The solve of the rest keeps the solution of the arguments
            // (18.5.11). A randc variable among them takes its value from
            // its cycle below, as any other.
            if phase == Phase::All
                && let Some(position) = self
                    .arguments
                    .iter()
                    .rposition(|arguments| arguments.object == handle)
            {
                let arguments = self.arguments.remove(position);
                for (name, value) in &arguments.variables {
                    let term = match name.strip_prefix('s') {
                        Some(index) => index
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| size_terms.get_mut(i)),
                        None => name.parse::<usize>().ok().and_then(|i| terms.get_mut(i)),
                    };
                    if let Some(term) = term
                        && let Sort::Bv(width) = term.0.sort
                    {
                        // Keep the original variable pinned for writeback,
                        // but read its known value from subsequent expressions.
                        let fixed = bv(width, *value);
                        let kept = eq(term.clone(), fixed.clone());
                        *term = fixed;
                        hard.push(kept.clone());
                        clauses.push(kept);
                    }
                }
            }
            // A constraint takes part when its random variables, the
            // solver variables of the call, are among those; a state value
            // it reads is a value there too.
            let first = |names: &[String], value: &Expr| {
                phase != Phase::Arguments
                    || (names
                        .iter()
                        .filter(|name| projection.contains_key(name.as_str()))
                        .all(|name| ordered.contains(name))
                        && !value.reads_input_from(inputs.len())
                        && !calls_function(value))
            };
            for ((((object, current), &base), &size_base), enabled) in members
                .iter()
                .zip(&bases)
                .zip(&size_bases)
                .zip(&constraints)
            {
                let sizes = &size_terms[size_base..size_base + current.arrays.len()];
                for (_, operand, value) in prior.iter().filter(|(owner, ..)| owner == object) {
                    let bound = self.unroll(
                        *object,
                        current,
                        operand,
                        &mut Vec::new(),
                        &solved,
                        &arrays,
                        check_only,
                        inputs,
                    )?;
                    let term = bound.term(&terms, base, sizes, inputs)?;
                    let fixed = eq(term.clone(), bv(width_of(&term), *value));
                    hard.push(fixed.clone());
                    clauses.push(fixed);
                }
                // A solve of sizes leaves the constraints on the elements
                // whose sizes it solves to the solve of the rest (18.5.7.1),
                // keeping what they imply without them: a conjunct, as the
                // size of `a.size() == 3 && a[0] == 1`, is kept.
                let mut referenced = fxhash::FxHashSet::default();
                let mut names_staged = |expr: &Expr| {
                    // Resolve the same paths as when allocating the elements.
                    // A parent's constraint may read a child array whose size
                    // the child constrains, also through an array of handles.
                    referenced.clear();
                    self.member_arrays(*object, expr, &mut referenced);
                    staged.iter().any(|(owner, array, _)| {
                        (owner == object && expr.names_elements(*array))
                            || referenced.contains(&(*owner, solved[owner].1.arrays[*array].offset))
                    })
                };
                let pieces = enabled
                    .iter()
                    .filter(|constraint| {
                        phase != Phase::Sizes
                            || (!constraint.reads_input_from(inputs.len())
                                && !calls_function(constraint))
                    })
                    .filter_map(|&constraint| {
                        if phase == Phase::Sizes && names_staged(constraint) {
                            constraint
                                .without(&mut names_staged)
                                .map(std::borrow::Cow::Owned)
                        } else {
                            Some(std::borrow::Cow::Borrowed(constraint))
                        }
                    })
                    .collect::<Vec<_>>();
                for constraint in pieces.iter().map(|piece| piece.as_ref()) {
                    // The object's rank among those the call solves: the
                    // object of the call above those of its rand handles,
                    // a later one above an earlier one (18.5.13.1).
                    let rank = |priority: u64| {
                        let path = ranks.get(object).cloned().unwrap_or_else(|| vec![u32::MAX]);
                        (path, priority)
                    };
                    match constraint {
                        Expr::SolveBefore { before, after } => {
                            let mut operands = |list: &[Expr]| -> Result<Vec<Term>, String> {
                                let mut group = Vec::new();
                                for source in list {
                                    if let Expr::OrderedElements(index) = source {
                                        if let Some(&(start, len)) =
                                            arrays.elements.get(&(*object, *index))
                                        {
                                            // A whole-array order also precedes ordered
                                            // selects of each word (see resolve_overlaps).
                                            let end = start + len * current.arrays[*index].words();
                                            for term in &terms[start..end] {
                                                group.push(ordering.operand(source, term.clone()));
                                            }
                                        }
                                        continue;
                                    }
                                    let operand = self.unroll(
                                        *object,
                                        current,
                                        source,
                                        &mut Vec::new(),
                                        &solved,
                                        &arrays,
                                        check_only,
                                        inputs,
                                    )?;
                                    let term = operand.term(&terms, base, sizes, inputs)?;
                                    if phase == Phase::Sizes {
                                        predecessors.push((*object, source.clone(), term.clone()));
                                    }
                                    group.push(ordering.operand(&operand, term));
                                }
                                Ok(group)
                            };
                            let (before, after) = (operands(before)?, operands(after)?);
                            ordering.add(before, after);
                        }
                        constraint
                            if constraint.any(&mut |expr| matches!(expr, Expr::Soft { .. })) =>
                        {
                            let value = self.unroll(
                                *object,
                                current,
                                constraint,
                                &mut Vec::new(),
                                &solved,
                                &arrays,
                                check_only,
                                inputs,
                            )?;
                            let mut preferences = Vec::new();
                            value.soft_preferences(&mut preferences)?;
                            // Stable sorting by declaration rank below keeps
                            // later iterations first (18.5.13.1).
                            for (priority, value) in preferences.into_iter().rev() {
                                let mut names = Vec::new();
                                value.variables(base, size_base, &mut names);
                                if !first(&names, &value) {
                                    continue;
                                }
                                // Its X and Z bits count once it is kept (see
                                // below).
                                let (term, mask) =
                                    value.predicate(&terms, base, sizes, inputs, &unknown)?;
                                soft.push(Soft {
                                    rank: rank(priority),
                                    unknown: mask.map(|mask| x_truth(&term, &mask)),
                                    constraint: truth(term),
                                    names,
                                    // A soft distribution weights the solutions
                                    // while it is kept (18.5.13).
                                    distributions: weighted_items(
                                        &value, &terms, base, sizes, inputs,
                                    )?,
                                });
                            }
                        }
                        Expr::DisableSoft {
                            priority,
                            variable,
                            condition,
                        } => {
                            // A member of an object the call solves through
                            // a rand handle is its solver variable.
                            let variable = self.unroll(
                                *object,
                                current,
                                variable,
                                &mut Vec::new(),
                                &solved,
                                &arrays,
                                check_only,
                                inputs,
                            )?;
                            let mut names = Vec::new();
                            variable.variables(base, size_base, &mut names);
                            let condition = match condition {
                                Some(condition) => {
                                    let condition = self.unroll(
                                        *object,
                                        current,
                                        condition,
                                        &mut Vec::new(),
                                        &solved,
                                        &arrays,
                                        check_only,
                                        inputs,
                                    )?;
                                    // A solve of arguments takes a guard that
                                    // names only their variables.
                                    let mut guard = Vec::new();
                                    condition.variables(base, size_base, &mut guard);
                                    if !first(&guard, &condition) {
                                        continue;
                                    }
                                    let (term, mask) = condition
                                        .predicate(&terms, base, sizes, inputs, &unknown)?;
                                    checks.extend(mask.map(|mask| x_truth(&term, &mask)));
                                    Some(truth(term))
                                }
                                None => None,
                            };
                            disabled.extend(
                                names
                                    .into_iter()
                                    .map(|name| (rank(*priority), name, condition.clone())),
                            );
                        }
                        constraint => {
                            let constraint = self.unroll(
                                *object,
                                current,
                                constraint,
                                &mut Vec::new(),
                                &solved,
                                &arrays,
                                check_only,
                                inputs,
                            )?;
                            let mut names = Vec::new();
                            constraint.variables(base, size_base, &mut names);
                            if !first(&names, &constraint) {
                                continue;
                            }
                            let (term, mask) =
                                constraint.predicate(&terms, base, sizes, inputs, &unknown)?;
                            checks.extend(mask.map(|mask| x_truth(&term, &mask)));
                            let term = truth(term);
                            hard.push(term.clone());
                            clauses.push(term);
                            distributions.extend(weighted_items(
                                &constraint,
                                &terms,
                                base,
                                sizes,
                                inputs,
                            )?);
                        }
                    }
                }
            }
            let root_sizes = &size_terms[..program.arrays.len().min(size_terms.len())];
            for (_, guard) in unmade {
                let (term, mask) = guard.predicate(&terms, 0, root_sizes, inputs, &unknown)?;
                checks.extend(mask.map(|mask| x_truth(&term, &mask)));
                let term = not(truth(term));
                hard.push(term.clone());
                clauses.push(term);
            }
            // Only coordinates kept by this phase carry probability mass.
            // Other variables witness feasibility, including those with
            // different numbers of completions for each possible size.
            ordering.resolve_overlaps();
            match phase {
                Phase::Arguments => projection.retain(|name, _| ordered.contains(name)),
                Phase::Sizes => {
                    projection.retain(|name, _| staged.iter().any(|(_, _, n)| n == name));
                    let earlier = ordering.before_sizes(&projection);
                    predecessors.retain(|(_, _, term)| earlier.contains(term));
                    // A randc field related to a size (even indirectly)
                    // must take its turn before that size. Other cycles
                    // wait until the element constraints are available.
                    if !cyclic.is_empty() {
                        let mut linked = projection
                            .keys()
                            .cloned()
                            .collect::<std::collections::BTreeSet<_>>();
                        linked.extend(earlier.iter().flat_map(term_variables));
                        let relations = hard
                            .iter()
                            .chain(soft.iter().map(|s| &s.constraint))
                            .map(term_variables)
                            .collect::<Vec<_>>();
                        loop {
                            let old = linked.len();
                            for names in &relations {
                                if !names.is_disjoint(&linked) {
                                    linked.extend(names.iter().cloned());
                                }
                            }
                            if old == linked.len() {
                                break;
                            }
                        }
                        for (object, field, term) in &cyclic {
                            let name = &term.0.op[1..];
                            if linked.contains(name) {
                                let (_, owner) = solved[object];
                                let index = owner
                                    .fields
                                    .iter()
                                    .position(|f| f.offset == field.offset)
                                    .expect("randc field belongs to its program");
                                projection.insert(name.to_owned(), term.clone());
                                predecessors.push((*object, Expr::Field(index), term.clone()));
                            }
                        }
                    }
                }
                Phase::All => {}
            }
            cyclic.retain(|(_, _, term)| projection.contains_key(&term.0.op[1..]));
            // The randc variables are solved first (18.4.2). One that no
            // constraint relates to another random variable takes a value of
            // its cycle that its own constraints allow, drawn here (see
            // `Heap::next_cyclic`); the others are solved with the rest.
            let constrained = hard
                .iter()
                .map(|term| (term, term_variables(term)))
                .collect::<Vec<_>>();
            let mut drawn = Vec::new();
            let mut independent = Vec::new();
            let can_project_cycles = phase == Phase::All
                && soft.is_empty()
                && distributions.is_empty()
                && checks.is_empty()
                && ordering.is_empty();
            for (object, field, term) in std::mem::take(&mut cyclic) {
                let name = term.0.op.strip_prefix('@').unwrap_or_default().to_owned();
                let copies = if can_project_cycles {
                    sampling::free_copies(&name, &term, &active, &constrained)
                } else {
                    None
                };
                let separate = copies.is_some()
                    || constrained
                        .iter()
                        .all(|(_, names)| !names.contains(&name) || names.len() == 1)
                        && !soft.iter().any(|soft| soft.names.contains(&name));
                let own = constrained
                    .iter()
                    .filter(|(_, names)| names.len() == 1 && names.contains(&name))
                    .map(|(term, _)| (*term).clone())
                    .collect::<Vec<_>>();
                let next = if separate {
                    self.next_cyclic(object, field, &name, &own)
                } else {
                    None
                };
                match next {
                    Some(Some((value, index, restart))) => {
                        if let Some(copies) = copies {
                            for key in std::iter::once(name).chain(copies) {
                                projection.remove(&key);
                                independent.push((
                                    key,
                                    Scalar::Bv {
                                        width: field.width,
                                        value,
                                    },
                                ));
                            }
                        } else {
                            clauses.push(eq(term.clone(), bv(field.width, value)));
                        }
                        drawn.push((object, field, index, restart));
                    }
                    // No value of the cycle, nor of a new one, satisfies
                    // its constraints.
                    Some(None) => return Ok(false),
                    None => cyclic.push((object, field, term)),
                }
            }
            // The soft constraints a `disable soft` of higher priority does
            // not discard (18.5.13.2), which alone read what they name; from
            // the highest priority down, each is kept when the constraints
            // kept so far allow it, and otherwise treated as true (18.5.13,
            // 18.5.13.1).
            // A guarded `disable soft` discards them while its condition
            // holds: the soft constraint is then `condition || constraint`.
            // A soft distribution applies, as the constraint, where no such
            // condition holds.
            let mut kept = Vec::new();
            'soft: for mut soft in soft {
                for (disable, name, condition) in &disabled {
                    if disable > &soft.rank && soft.names.contains(name) {
                        match condition {
                            None => continue 'soft,
                            Some(condition) => {
                                soft.constraint = node(
                                    Sort::Bool,
                                    "or",
                                    vec![condition.clone(), soft.constraint],
                                );
                                soft.unknown = soft
                                    .unknown
                                    .map(|unknown| and(not(condition.clone()), unknown));
                                for (item, _) in soft.distributions.iter_mut().flatten() {
                                    *item = node(
                                        Sort::Bool,
                                        "or",
                                        vec![condition.clone(), item.clone()],
                                    );
                                }
                            }
                        }
                    }
                }
                kept.push((soft.rank, soft.constraint, soft.distributions, soft.unknown));
            }
            // Only the verdict of each feasibility probe is used.
            kept.sort_by(|a, b| b.0.cmp(&a.0));
            // A feasible group of consecutive preferences would all have
            // been kept individually. Split a conflicting group, considering
            // its higher priorities first (18.5.13.1).
            let mut pending = vec![kept.as_mut_slice()];
            while let Some(group) = pending.pop() {
                if group.is_empty() {
                    continue;
                }
                let accepted = clauses.len();
                clauses.extend(group.iter().map(|(_, term, _, _)| term.clone()));
                let attempt = conjunction(&clauses);
                let bound = if bounded {
                    and(attempt, limited.clone())
                } else {
                    attempt
                };
                let feasible = sampling::jointly_feasible(&bound, &limits);
                if matches!(feasible, Ok(true)) {
                    for (_, _, weighted, unknown) in group {
                        distributions.append(weighted);
                        checks.extend(unknown.take());
                    }
                    continue;
                }
                clauses.truncate(accepted);
                if group.len() > 1 {
                    let (high, low) = group.split_at_mut(group.len() / 2);
                    pending.push(low);
                    pending.push(high);
                } else {
                    feasible?;
                }
            }
            // A constraint or guard whose truth X or Z bits decide without
            // the solution is an error; the others are checked against it.
            let mut deferred = Vec::new();
            for check in checks {
                match evaluate_check(&check, &state) {
                    Some(true) => return Err(UNKNOWN_VALUE.into()),
                    Some(false) => {}
                    None => deferred.push(check),
                }
            }
            // A solve of arguments gives the values of the variables in
            // them and of each argument, each in a variable of its own, and
            // changes nothing (18.5.11); it is solved as every phase is,
            // below, so that the weights, soft constraints, size limits
            // and randc cycles shape it too.
            if phase == Phase::Arguments {
                for (index, argument) in arguments.iter().enumerate() {
                    let Some(argument) = argument else {
                        continue;
                    };
                    let argument = self.unroll(
                        handle,
                        program,
                        argument,
                        &mut Vec::new(),
                        &solved,
                        &arrays,
                        check_only,
                        inputs,
                    )?;
                    let term = argument.term(&terms, 0, root_sizes, inputs)?;
                    let Sort::Bv(width) = term.0.sort else {
                        return Err("a function argument other than a vector".into());
                    };
                    let name = format!("a{index}");
                    let value = var(name.clone(), Sort::Bv(width));
                    clauses.push(eq(value.clone(), term));
                    projection.insert(name, value);
                }
            }
            if uniform.is_some() && !deferred.is_empty() {
                return Err("uniform sampling requires fully resolved X/Z checks".into());
            }
            let mut formula = conjunction(&clauses);
            let unbounded = formula.clone();
            if bounded {
                formula = and(formula, limited);
            }
            let restarted = self.choose_cycles(handle, &mut formula, &cyclic, &limits)?;
            let mut next = uniform;
            let mut cache = std::mem::take(&mut self.random_cache);
            let outcome = sampling::draw(
                &mut cache,
                formula,
                &projection,
                ordering,
                distributions,
                &limits,
                || match &mut next {
                    Some(draw) => draw(self, handle),
                    None => self.random_object(handle),
                },
            );
            self.random_cache = cache;
            let mut outcome = outcome?;
            if outcome.verdict == Verdict::Sat {
                // These components were independently checked and drawn
                // from their cycles. Replace the hidden witness values.
                for (name, value) in independent {
                    outcome.assignments.insert(name.clone(), value.clone());
                    outcome.context_values.insert(name, value);
                }
            }
            // Only sizes above the supported ones satisfy the constraints.
            if bounded
                && matches!(outcome.verdict, Verdict::Unsat)
                && matches!(
                    solve_seeded(&unbounded, &projection, limits.clone(), 0).verdict,
                    Verdict::Sat
                )
            {
                return Err(format!(
                    "random array sizes above the limit of {ARRAY_SIZE_LIMIT}"
                ));
            }
            match outcome.verdict {
                Verdict::Unsat => Ok(false),
                Verdict::Unknown => Err(outcome
                    .reason
                    .unwrap_or_else(|| "constraint solving incomplete".into())),
                Verdict::Sat if phase == Phase::Arguments => {
                    if decided_by_unknown(&deferred, &state, &outcome) {
                        return Err(UNKNOWN_VALUE.into());
                    }
                    let model = &outcome.context_values;
                    let value = |name: &str| match model.get(name) {
                        Some(Scalar::Bv { value, .. }) => Some(*value),
                        _ => None,
                    };
                    let variables = ordered
                        .iter()
                        .filter_map(|name| Some((name.clone(), value(name)?)))
                        .collect();
                    let values = (0..arguments.len())
                        .map(|index| value(&format!("a{index}")).unwrap_or(0))
                        .collect();
                    self.arguments.push(Arguments {
                        object: handle,
                        variables,
                        values,
                    });
                    if !presized.is_empty() {
                        self.staged.push(Staged {
                            object: handle,
                            kept: true,
                            sizes: presized,
                            prior,
                        });
                    }
                    // The objects whose hooks ran take part in the solve of
                    // the rest too, whatever the functions changed.
                    self.prepared.push((handle, participants));
                    Ok(true)
                }
                Verdict::Sat if phase == Phase::Sizes => {
                    // The sizes, for the solve of the rest, which changes
                    // the object.
                    let model = &outcome.context_values;
                    let mut sizes = fxhash::FxHashMap::default();
                    for (object, array, name) in &staged {
                        let Some(Scalar::Bv { value, .. }) = model.get(name) else {
                            return Err("missing constraint array size".into());
                        };
                        if *value > ARRAY_SIZE_LIMIT {
                            return Err(format!(
                                "random array size {value} above the limit of {ARRAY_SIZE_LIMIT}"
                            ));
                        }
                        sizes.insert((*object, *array), *value as usize);
                    }
                    let mut prior = Vec::new();
                    for (object, source, term) in predecessors {
                        let value = aplite::finite::evaluate_scalar_terms(
                            &Env::from([(String::new(), term)]),
                            &outcome.assignments,
                            limits.clone(),
                        )?;
                        let Scalar::Bv { value, .. } = value[""] else {
                            return Err("invalid operand preceding an array size".into());
                        };
                        prior.push((object, source, value));
                    }
                    self.staged.push(Staged {
                        object: handle,
                        kept: false,
                        sizes,
                        prior,
                    });
                    self.prepared.push((handle, participants));
                    Ok(true)
                }
                Verdict::Sat => {
                    if decided_by_unknown(&deferred, &state, &outcome) {
                        return Err(UNKNOWN_VALUE.into());
                    }
                    let model = &outcome.context_values;
                    let updates = active
                        .into_iter()
                        .map(
                            |(index, object, field)| match model.get(&index.to_string()) {
                                Some(Scalar::Bv { value, .. }) => Ok((object, field, *value)),
                                _ => Err("missing constraint field value".to_owned()),
                            },
                        )
                        .collect::<Result<Vec<_>, _>>()?;
                    // The size of each random array, checked like every
                    // other value before anything changes.
                    let resized = refills
                        .into_iter()
                        .map(|(object, array, size, length, elements)| {
                            let length = match size {
                                Some(name) => match model.get(&name) {
                                    Some(Scalar::Bv { value, .. }) => *value,
                                    _ => return Err("missing constraint array size".to_owned()),
                                },
                                None => length as u64,
                            };
                            if length > ARRAY_SIZE_LIMIT {
                                return Err(format!(
                                    "random array size {length} above the limit of {ARRAY_SIZE_LIMIT}"
                                ));
                            }
                            // The solved elements, each of the model.
                            let solved = match elements {
                                Some(base) => Some(
                                    (base..base + length as usize * array.words())
                                        .map(|index| match model.get(&index.to_string()) {
                                            Some(Scalar::Bv { value, .. }) => Ok(*value),
                                            _ => Err("missing constraint array element".to_owned()),
                                        })
                                        .collect::<Result<Vec<_>, _>>()?,
                                ),
                                None => None,
                            };
                            Ok((object, array, length, solved))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let wide_updates = wide_active
                        .into_iter()
                        .map(|(start, words, object, field)| {
                            let limbs = (start..start + words)
                                .map(|index| match model.get(&index.to_string()) {
                                    Some(Scalar::Bv { value, .. }) => Ok(*value),
                                    _ => Err("missing wide constraint field value".to_owned()),
                                })
                                .collect::<Result<Vec<_>, _>>()?;
                            Ok((object, field, limbs))
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    for ((object, field, _), restart) in cyclic.iter().zip(&restarted) {
                        if *restart {
                            self.restart_cycle(*object, field.offset, cycle_size(field));
                        }
                    }
                    for &(object, field, index, restart) in &drawn {
                        self.take_cycle_index(
                            object,
                            field.offset,
                            cycle_size(field),
                            index,
                            restart,
                        );
                    }
                    for (object, field, value) in &updates {
                        if field.cyclic
                            && !drawn.iter().any(|&(drawn, other, ..)| {
                                drawn == *object && other.offset == field.offset
                            })
                            && let Some(entry) = cycle_index(field, *value)
                        {
                            self.take_cycle_entry(*object, field.offset, cycle_size(field), entry);
                        }
                    }
                    for (object, field, value) in updates {
                        self.store_field(object, field, value);
                    }
                    for (object, field, limbs) in wide_updates {
                        self.store_wide_field(object, field, &limbs);
                    }
                    if !check_only {
                        for (object, program) in &members {
                            for (wide_idx, field) in program.wide_fields.iter().enumerate() {
                                if !arrays.wide_fields.contains_key(&(*object, wide_idx))
                                    && self.random_mode(*object, field.offset, field.random)
                                {
                                    self.draw_wide_field(*object, field);
                                }
                            }
                        }
                    }
                    // Each random array, resized to its size, gets the solved
                    // elements, or random ones when no constraint names them.
                    for (object, array, length, solved) in resized {
                        let mask = u64::MAX >> (64 - array.width);
                        let elements = if array.record_width != 0 {
                            let words = array.words();
                            (0..length as usize)
                                .map(|index| {
                                    let value = solved
                                        .as_ref()
                                        .map(|values| &values[index * words..(index + 1) * words]);
                                    self.random_record(object, array, value)
                                })
                                .collect()
                        } else {
                            solved.unwrap_or_else(|| {
                                (0..length)
                                    .map(|_| {
                                        if array.domain.is_empty() {
                                            self.random_object(object) & mask
                                        } else {
                                            let index = self
                                                .random_below(object, array.domain.len() as u64);
                                            array.domain[index as usize]
                                        }
                                    })
                                    .collect()
                            })
                        };
                        let contents =
                            self.load(object, array.offset as usize, crate::HANDLE_BYTES);
                        let contents =
                            self.random_sequence(contents as Handle, array.layout, elements);
                        self.store(
                            object,
                            array.offset as usize,
                            crate::HANDLE_BYTES,
                            contents.into(),
                        );
                    }
                    self.solved = participants;
                    Ok(true)
                }
            }
        })();
        match result {
            Ok(success) => success,
            Err(reason) => {
                self.record_fault(Fault::ConstraintRandomization(reason));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_constraint_guards_keep_the_original_predicate() {
        let condition = eq(var("a".into(), Sort::Bv(8)), bv(8, 7));
        let mut guard = condition.clone();
        for _ in 0..64 {
            guard = truth(boolean(guard));
        }
        assert_eq!(guard, condition);
        let reversed = ite(condition.clone(), bv(1, 0), bv(1, 1));
        assert_eq!(truth(reversed.clone()), not(eq(reversed, bv(1, 0))));
        let wide = ite(condition, bv(8, 3), bv(8, 1));
        assert_eq!(truth(wide.clone()), not(eq(wide, bv(8, 0))));
    }

    fn program() -> Program {
        Program {
            fields: vec![Field {
                offset: 0,
                width: 4,
                random: true,
                domain: Vec::new(),
                cyclic: false,
                four_state: false,
            }],
            constraints: vec![Expr::Binary {
                op: "<".into(),
                left: Box::new(Expr::Field(0)),
                right: Box::new(Expr::Literal(4, 3)),
                signed: false,
            }],
            ..Default::default()
        }
    }

    /// The random 4-bit field at 0 of [`program`].
    fn program_fields() -> Vec<Field> {
        program().fields
    }

    #[test]
    fn uniform_draws_rank_tuples_and_replay_with_fixed_state() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        heap.seed_object(object, 17);
        heap.store(object, 2, 1, 1);
        heap.set_random_mode(object, 2, false);
        let le = |a, b| Expr::Binary {
            op: "<=".into(),
            left: Box::new(Expr::Field(a)),
            right: Box::new(Expr::Field(b)),
            signed: false,
        };
        let program = Program {
            fields: (0..3)
                .map(|offset| Field {
                    offset,
                    width: 2,
                    random: true,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: false,
                })
                .collect(),
            // x <= y <= state. x = 0 admits two values of y, x = 1 only one.
            constraints: vec![
                le(0, 1),
                Expr::Soft {
                    priority: 1,
                    value: Box::new(le(1, 2)),
                },
            ],
            ..Program::default()
        };
        let mut stream = heap.clone();
        let mut restored: Heap =
            postcard::from_bytes(&postcard::to_allocvec(&heap).unwrap()).unwrap();
        let mut ranks = [None; 3];
        for _ in 0..32 {
            // A draw from three ranks takes two bits, rejecting rank 3.
            // Neither soft feasibility nor a heuristic seed consumes a word.
            let rank = loop {
                let rank = (stream.random_object(object) & 3) as usize;
                if rank < 3 {
                    break rank;
                }
            };
            assert!(heap.randomize_object_uniform(object, &program));
            assert!(restored.randomize_object_uniform(object, &program));
            assert_eq!(heap.object_bytes(object), restored.object_bytes(object));
            assert_eq!(heap.load(object, 2, 1), 1);
            let tuple = (heap.load(object, 0, 1), heap.load(object, 1, 1));
            assert_eq!(*ranks[rank].get_or_insert(tuple), tuple);
        }
        ranks.sort_unstable();
        assert_eq!(ranks, [Some((0, 0)), Some((0, 1)), Some((1, 1))]);
        assert_eq!(heap.random_object(object), stream.random_object(object));
        assert_eq!(heap.take_fault(), None);
    }

    #[test]
    fn uniform_external_entropy_covers_more_than_one_word_without_advancing_the_object() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        let mut before = heap.clone();
        let program = Program {
            fields: [0, 8]
                .into_iter()
                .map(|offset| Field {
                    offset,
                    width: 64,
                    random: true,
                    cyclic: false,
                    domain: Vec::new(),
                    four_state: false,
                })
                .collect(),
            ..Program::default()
        };
        let mut words = [u64::MAX; 2].into_iter();
        assert!(heap.randomize_object_uniform_with(object, &program, || words.next().unwrap()));
        assert_eq!(words.len(), 0);
        assert_eq!(heap.load(object, 0, 8), u64::MAX);
        assert_eq!(heap.load(object, 8, 8), u64::MAX);
        assert_eq!(heap.random_object(object), before.random_object(object));
        assert_eq!(heap.take_fault(), None);
    }

    #[test]
    fn uniform_failures_do_not_commit_or_fall_back() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        heap.store(object, 0, 1, 9);
        let mut before = heap.clone();
        let mut program = program();
        let limits = Limits {
            max_work: 0,
            ..Limits::default()
        };
        assert!(!heap.solve(
            object,
            &program,
            false,
            &[],
            limits,
            SolveMode::Uniform(&mut Heap::random_object)
        ));
        assert_eq!(heap.call(crate::ops::HAS_FAULT, 0, 0, 0), 1);
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(_))
        ));
        program.fields[0].domain = vec![4, 5];
        assert!(!heap.randomize_object_uniform(object, &program));
        assert_eq!(heap.call(crate::ops::HAS_FAULT, 0, 0, 0), 0);
        assert_eq!(heap.take_fault(), None);
        assert_eq!(heap.load(object, 0, 1), 9);
        assert_eq!(heap.random_object(object), before.random_object(object));
    }

    #[test]
    fn uniform_rejects_other_policies_before_drawing_or_consuming_arguments() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        heap.store(object, 0, 1, 9);
        let mut before = heap.clone();
        let mut cyclic = program();
        cyclic.fields[0].cyclic = true;
        let mut weighted = program();
        weighted.constraints.push(Expr::Soft {
            priority: 1,
            value: Box::new(Expr::Dist {
                membership: Box::new(Expr::Literal(1, 1)),
                choices: Vec::new(),
            }),
        });
        let mut staged = program();
        staged.arguments.push(Expr::Field(0));
        let mut external = program();
        external
            .constraints
            .push(Expr::Input { index: 0, width: 1 });
        let mut deferred = program();
        deferred.fields.push(Field {
            offset: 1,
            random: false,
            four_state: true,
            ..deferred.fields[0].clone()
        });
        // Whether the unknown state matters depends on the random value.
        deferred.constraints.push(Expr::Binary {
            op: "||".into(),
            left: Box::new(Expr::Field(0)),
            right: Box::new(Expr::Field(1)),
            signed: false,
        });
        for unsupported in [&cyclic, &weighted, &staged, &external, &deferred] {
            assert!(!heap.randomize_object_uniform(object, unsupported));
            assert!(matches!(
                heap.take_fault(),
                Some(Fault::ConstraintRandomization(reason)) if reason.contains("uniform")
            ));
        }
        assert_eq!(heap.load(object, 0, 1), 9);
        assert_eq!(heap.random_object(object), before.random_object(object));
        assert!(heap.solve_arguments(object, &staged, false, &[]));
        let argument = heap.argument_value(0);
        assert!(!heap.randomize_object_uniform(object, &program()));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(_))
        ));
        assert_eq!(heap.load(object, 0, 1), 9);
        assert!(heap.randomize_object(object, &staged, false));
        assert_eq!(heap.load(object, 0, 1), argument);
    }

    /// Soft constraints are kept from the highest priority down while the
    /// hard constraints and those kept allow them, and are otherwise true;
    /// a `disable soft` discards the lower ones that name its variable
    /// (IEEE 1800-2023 18.5.13); a call with only soft constraints succeeds.
    #[test]
    fn soft_constraints_keep_the_highest_priorities_they_can() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let field = |op: &str, value| Expr::Binary {
            op: op.into(),
            left: Box::new(Expr::Field(0)),
            right: Box::new(Expr::Literal(4, value)),
            signed: false,
        };
        let soft = |priority, value| Expr::Soft {
            priority,
            value: Box::new(value),
        };
        let mut program = Program {
            fields: program_fields(),
            constraints: vec![
                soft(1, field("==", 3)),
                soft(2, field("==", 5)),
                soft(3, field(">", 4)),
                field("<", 8),
            ],
            ..Program::default()
        };
        let value = |heap: &mut Heap, program: &Program| {
            assert!(heap.randomize_object(object, program, false));
            heap.load(object, 0, 1)
        };
        assert_eq!(value(&mut heap, &program), 5);
        // A hard constraint against every soft one discards them all.
        program.constraints.push(field("==", 0));
        assert_eq!(value(&mut heap, &program), 0);
        program.constraints.pop();
        // `disable soft` above priority 2 leaves only `x > 4`.
        program.constraints.push(Expr::DisableSoft {
            priority: 3,
            variable: Box::new(Expr::Field(0)),
            condition: None,
        });
        for _ in 0..8 {
            assert!((5..8).contains(&value(&mut heap, &program)));
        }
        // Soft constraints that contradict each other never fail a call.
        program.constraints = vec![soft(1, field("==", 3)), soft(2, field("==", 4))];
        assert_eq!(value(&mut heap, &program), 4);
        assert_eq!(heap.take_fault(), None);
    }

    /// A solution of a 4-state field has no X or Z bits, and a constraint
    /// that reads a 4-state state value with X or Z bits is an error (IEEE
    /// 1800-2023 18.3); one no constraint reads may have them.
    #[test]
    fn four_state_fields_take_two_state_values() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let field = |offset, random| Field {
            offset,
            width: 8,
            random,
            domain: Vec::new(),
            cyclic: false,
            four_state: true,
        };
        let program = Program {
            // Each mask byte follows its value byte. The field at 4, which
            // no constraint reads, stays X.
            fields: vec![field(0, true), field(2, false), field(4, false)],
            constraints: vec![Expr::Binary {
                op: "==".into(),
                left: Box::new(Expr::Field(0)),
                right: Box::new(Expr::Field(1)),
                signed: false,
            }],
            ..Program::default()
        };
        // Each field holds the complements of its planes: zeroed bytes are X.
        heap.store(object, 2, 1, !7 & 0xff);
        heap.store(object, 3, 1, 0xff);
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(
            (heap.load(object, 0, 1), heap.load(object, 1, 1)),
            (!7 & 0xff, 0xff)
        );
        assert_eq!((heap.load(object, 4, 1), heap.load(object, 5, 1)), (0, 0));
        heap.store(object, 3, 1, 0xfe);
        assert!(!heap.randomize_object(object, &program, false));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(reason)) if reason.contains("X or Z")
        ));
    }

    /// A guard decided before solving reads a 4-state state field by its
    /// value, not by the complemented planes it holds (IEEE 1800-2023 18.3,
    /// 18.5.13): `if (state == 0) x == 1; else x == 2;`.
    #[test]
    fn guards_read_four_state_fields_by_their_values() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let compare = |op: &str, left: Expr, right: Expr| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let state = || compare("==", Expr::Field(1), Expr::Literal(4, 0));
        let program = Program {
            fields: vec![
                Field {
                    offset: 0,
                    width: 8,
                    random: true,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: false,
                },
                Field {
                    offset: 2,
                    width: 4,
                    random: false,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: true,
                },
            ],
            constraints: vec![
                compare(
                    "||",
                    Expr::Unary {
                        op: "!".into(),
                        value: Box::new(state()),
                    },
                    compare("==", Expr::Field(0), Expr::Literal(8, 1)),
                ),
                compare(
                    "||",
                    state(),
                    compare("==", Expr::Field(0), Expr::Literal(8, 2)),
                ),
            ],
            ..Program::default()
        };
        // state = 0: the complements of the value 0 and of a known mask.
        heap.store(object, 2, 1, 0xf);
        heap.store(object, 3, 1, 0xf);
        for _ in 0..8 {
            assert!(heap.randomize_object(object, &program, false));
            assert_eq!(heap.load(object, 0, 1), 1);
        }
        // state = 3.
        heap.store(object, 2, 1, !3 & 0xf);
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(heap.load(object, 0, 1), 2);
        // An X guard is no value: the call fails as it reads it.
        heap.store(object, 3, 1, 0);
        assert!(!heap.randomize_object(object, &program, false));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(reason)) if reason.contains("X or Z")
        ));
    }

    /// A select of a 4-state state field reads only the bits it selects
    /// (IEEE 1800-2023 11.5.1): known ones are its value, an X or Z one is
    /// an error (18.3).
    #[test]
    fn four_state_selects_read_only_their_bits() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let resize = |value: Expr, width| Expr::Resize {
            value: Box::new(value),
            width,
            signed: false,
        };
        let shifted = |shift| Expr::Binary {
            op: ">>".into(),
            left: Box::new(Expr::Field(1)),
            right: Box::new(Expr::Literal(32, shift)),
            signed: false,
        };
        let program = |selected: Expr| Program {
            fields: vec![
                Field {
                    offset: 0,
                    width: 8,
                    random: true,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: false,
                },
                Field {
                    offset: 2,
                    width: 8,
                    random: false,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: true,
                },
            ],
            constraints: vec![Expr::Binary {
                op: "==".into(),
                left: Box::new(Expr::Field(0)),
                right: Box::new(selected),
                signed: false,
            }],
            ..Program::default()
        };
        let fails = |heap: &mut Heap, program: &Program| {
            !heap.randomize_object(object, program, false)
                && matches!(
                    heap.take_fault(),
                    Some(Fault::ConstraintRandomization(reason)) if reason.contains("X or Z")
                )
        };
        // state = 8'bxxxx_0101: the complements of the value and of the mask.
        heap.store(object, 2, 1, !0x05 & 0xff);
        heap.store(object, 3, 1, !0xf0 & 0xff);
        // x == state[3:0]
        let low = program(resize(resize(Expr::Field(1), 4), 8));
        assert!(heap.randomize_object(object, &low, false));
        assert_eq!(heap.load(object, 0, 1), 5);
        // x == state[7:4] and x == state read X bits.
        assert!(fails(&mut heap, &program(resize(resize(shifted(4), 4), 8))));
        assert!(fails(&mut heap, &program(Expr::Field(1))));
        // state = 8'b1010_xxxx: x == state[7:4]
        heap.store(object, 2, 1, !0xa0 & 0xff);
        heap.store(object, 3, 1, !0x0f & 0xff);
        let high = program(resize(resize(shifted(4), 4), 8));
        assert!(heap.randomize_object(object, &high, false));
        assert_eq!(heap.load(object, 0, 1), 0xa);
        assert!(fails(&mut heap, &low));
    }

    /// A 4-state input of a call has its known bits and the mask of its X
    /// and Z bits (see [`Program::unknown_inputs`]), which operations carry
    /// by their 4-state semantics (IEEE 1800-2023 11.4): a constraint or a
    /// guard whose truth they do not decide, as through a shift, a
    /// narrowing, a mask or a decided `&&`, takes its value; one whose truth
    /// they decide is an error (18.3).
    #[test]
    fn four_state_inputs_take_four_state_semantics() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let binary = |op: &str, left: Expr, right: Expr| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let input = || Expr::Input { index: 0, width: 8 };
        let x = || Expr::Field(0);
        let program = |constraints| Program {
            fields: vec![Field {
                offset: 0,
                width: 8,
                random: true,
                domain: Vec::new(),
                cyclic: false,
                four_state: false,
            }],
            constraints,
            unknown_inputs: vec![(0, 1)],
            ..Program::default()
        };
        let fails = |heap: &mut Heap, program: &Program, inputs: &[u64]| {
            !heap.randomize_object_with_inputs(object, program, false, inputs)
                && matches!(
                    heap.take_fault(),
                    Some(Fault::ConstraintRandomization(reason)) if reason.contains("X or Z")
                )
        };
        // x == base >> 4 and x == (base & 8'hf0) with base = 8'b1010_xxxx.
        let shifted = program(vec![binary(
            "==",
            x(),
            binary(">>", input(), Expr::Literal(32, 4)),
        )]);
        let masked = program(vec![binary(
            "==",
            x(),
            binary("&", input(), Expr::Literal(8, 0xf0)),
        )]);
        let narrowed = program(vec![binary(
            "==",
            x(),
            Expr::Resize {
                value: Box::new(Expr::Resize {
                    value: Box::new(input()),
                    width: 4,
                    signed: false,
                }),
                width: 8,
                signed: false,
            },
        )]);
        assert!(heap.randomize_object_with_inputs(object, &shifted, false, &[0xa0, 0x0f]));
        assert_eq!(heap.load(object, 0, 1), 0xa);
        assert!(heap.randomize_object_with_inputs(object, &masked, false, &[0xa0, 0x0f]));
        assert_eq!(heap.load(object, 0, 1), 0xa0);
        assert!(fails(&mut heap, &narrowed, &[0xa0, 0x0f]));
        // base = 8'bxxxx_0101: its low bits only.
        assert!(heap.randomize_object_with_inputs(object, &narrowed, false, &[0x05, 0xf0]));
        assert_eq!(heap.load(object, 0, 1), 5);
        assert!(fails(&mut heap, &shifted, &[0x05, 0xf0]));
        // `if (base >> 7) x == 1; else x == 2;` with base = 8'b0xxx_xxxx:
        // the guard reads only bit 7.
        let guard = || {
            binary(
                "!=",
                binary(">>", input(), Expr::Literal(32, 7)),
                Expr::Literal(8, 0),
            )
        };
        let guarded = program(vec![
            binary(
                "||",
                Expr::Unary {
                    op: "!".into(),
                    value: Box::new(guard()),
                },
                binary("==", x(), Expr::Literal(8, 1)),
            ),
            binary("||", guard(), binary("==", x(), Expr::Literal(8, 2))),
        ]);
        assert!(heap.randomize_object_with_inputs(object, &guarded, false, &[0x00, 0x7f]));
        assert_eq!(heap.load(object, 0, 1), 2);
        assert!(heap.randomize_object_with_inputs(object, &guarded, false, &[0x80, 0x7f]));
        assert_eq!(heap.load(object, 0, 1), 1);
        assert!(fails(&mut heap, &guarded, &[0x00, 0x80]));
        // `if ((base >> 7) && 1'b0) x == 1;` with X in bit 7: a known 0
        // decides the guard; with `1'b1` the X does, as an X `x == base`
        // decides nothing while it is not the value of a constraint.
        let decided = |right| {
            program(vec![
                binary(
                    "||",
                    Expr::Unary {
                        op: "!".into(),
                        value: Box::new(binary(
                            "&&",
                            binary(">>", input(), Expr::Literal(32, 7)),
                            Expr::Literal(1, right),
                        )),
                    },
                    binary("==", x(), Expr::Literal(8, 1)),
                ),
                binary("==", x(), Expr::Literal(8, 2)),
            ])
        };
        assert!(heap.randomize_object_with_inputs(object, &decided(0), false, &[0x00, 0x80]));
        assert_eq!(heap.load(object, 0, 1), 2);
        assert!(fails(&mut heap, &decided(1), &[0x00, 0x80]));
        // x == (base & ~8'h0f): the mask leaves out the X bits.
        let inverted = program(vec![binary(
            "==",
            x(),
            binary(
                "&",
                input(),
                Expr::Unary {
                    op: "~".into(),
                    value: Box::new(Expr::Literal(8, 0x0f)),
                },
            ),
        )]);
        assert!(heap.randomize_object_with_inputs(object, &inverted, false, &[0xa0, 0x0f]));
        assert_eq!(heap.load(object, 0, 1), 0xa0);
        assert!(fails(&mut heap, &inverted, &[0xa0, 0xf0]));
    }

    /// A soft constraint that a `disable soft` of higher priority discards
    /// reads nothing (IEEE 1800-2023 18.5.13.2): an X state value in it is
    /// no error (18.3).
    #[test]
    fn discarded_soft_constraints_read_no_unknown_values() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let soft = Expr::Soft {
            priority: 0,
            value: Box::new(Expr::Binary {
                op: "==".into(),
                left: Box::new(Expr::Field(0)),
                right: Box::new(Expr::Field(1)),
                signed: false,
            }),
        };
        let program = |constraints| Program {
            fields: vec![
                Field {
                    offset: 0,
                    width: 8,
                    random: true,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: false,
                },
                Field {
                    offset: 2,
                    width: 8,
                    random: false,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: true,
                },
            ],
            constraints,
            ..Program::default()
        };
        // state is all X: zeroed planes.
        let disabled = program(vec![
            soft.clone(),
            Expr::DisableSoft {
                priority: 1,
                variable: Box::new(Expr::Field(0)),
                condition: None,
            },
        ]);
        assert!(heap.randomize_object(object, &disabled, false));
        assert!(!heap.randomize_object(object, &program(vec![soft]), false));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(reason)) if reason.contains("X or Z")
        ));
    }

    /// A solve of arguments solves the variables in them by the constraints
    /// that name only them, gives the values of the arguments and changes
    /// nothing; the solve of the rest keeps those variables, through a
    /// nested randomize call, and takes the value of the call as an input
    /// (IEEE 1800-2023 18.5.11).
    #[test]
    fn functions_in_constraints_solve_their_arguments_first() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let field = |offset| Field {
            offset,
            width: 8,
            random: true,
            domain: Vec::new(),
            cyclic: false,
            four_state: false,
        };
        let compare = |op: &str, left: Expr, right: Expr| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let program = Program {
            fields: vec![field(0), field(1)],
            constraints: vec![
                compare("<", Expr::Field(0), Expr::Literal(8, 4)),
                compare(">", Expr::Field(0), Expr::Literal(8, 2)),
                compare("==", Expr::Field(1), Expr::Input { index: 0, width: 8 }),
            ],
            arguments: vec![compare("+", Expr::Field(0), Expr::Literal(8, 1))],
            ..Program::default()
        };
        heap.store(object, 0, 1, 9);
        assert!(heap.solve_arguments(object, &program, false, &[]));
        assert_eq!(heap.argument_value(0), 4);
        assert_eq!(heap.load(object, 0, 1), 9);
        // A function that randomizes another object with a function in its
        // constraints leaves the solution of this call's arguments as it
        // was.
        let nested = heap.new_object(1, 8);
        let inner = Program {
            fields: vec![field(0)],
            constraints: vec![compare("==", Expr::Field(0), Expr::Literal(8, 7))],
            arguments: vec![Expr::Field(0)],
            ..Program::default()
        };
        assert!(heap.solve_arguments(nested, &inner, false, &[]));
        assert_eq!(heap.argument_value(0), 7);
        assert!(heap.randomize_object_with_inputs(nested, &inner, false, &[]));
        assert_eq!(heap.load(nested, 0, 1), 7);
        assert_eq!(heap.argument_value(0), 4);
        assert!(heap.randomize_object_with_inputs(object, &program, false, &[40]));
        assert_eq!(heap.load(object, 0, 1), 3);
        assert_eq!(heap.load(object, 1, 1), 40);
        assert_eq!(heap.take_fault(), None);
    }

    /// A call orders its solves: the sizes of the arrays whose size and
    /// elements constraints name (18.5.7.1), then the arguments of the
    /// functions its constraints call, an element `a[0]` among them
    /// (18.5.11), then the rest, both with those sizes.
    #[test]
    fn sizes_come_before_arguments_and_elements() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        let layout = crate::containers::parameter(8, true, 0, 0, 0, false, false, false);
        let compare = |op: &str, left: Expr, right: Expr| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let element = || Expr::ElementAt {
            array: 0,
            index: 0,
            width: 8,
        };
        let program = Program {
            fields: vec![Field {
                offset: 0,
                width: 8,
                random: true,
                domain: Vec::new(),
                cyclic: false,
                four_state: false,
            }],
            arrays: vec![Array {
                offset: 8,
                layout,
                width: 8,
                random: true,
                domain: Vec::new(),
                record_width: 0,
                record_four_state: false,
            }],
            constraints: vec![
                compare(
                    "&&",
                    compare(">", Expr::Size(0), Expr::Literal(32, 1)),
                    compare("<", Expr::Size(0), Expr::Literal(32, 5)),
                ),
                compare(
                    "&&",
                    compare(">", element(), Expr::Literal(8, 3)),
                    compare("<", element(), Expr::Literal(8, 6)),
                ),
                // The value of a call of `id(a[0])`.
                compare("==", Expr::Field(0), Expr::Input { index: 0, width: 8 }),
            ],
            arguments: vec![element()],
            ..Program::default()
        };
        for _ in 0..8 {
            assert!(heap.solve_arguments(object, &program, false, &[]));
            let argument = heap.argument_value(0);
            assert!((4..6).contains(&argument));
            assert!(heap.randomize_object_with_inputs(object, &program, false, &[argument]));
            let contents = heap.load(object, 8, crate::HANDLE_BYTES) as Handle;
            assert!((2..5).contains(&heap.sequence_len(contents)));
            assert_eq!(heap.sequence_element(contents, 0), Some(argument));
            assert_eq!(heap.load(object, 0, 1), argument);
        }
        assert_eq!(heap.take_fault(), None);
    }

    /// A randomize call between the solve of arguments and the solve of the
    /// rest of another call, as a function its constraints call makes,
    /// leaves the sizes that call solved for it.
    #[test]
    fn nested_calls_leave_staged_sizes() {
        let mut heap = Heap::new();
        let layout = crate::containers::parameter(8, true, 0, 0, 0, false, false, false);
        let compare = |op: &str, left: Expr, right: Expr| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let program = Program {
            fields: vec![Field {
                offset: 0,
                width: 32,
                random: true,
                domain: Vec::new(),
                cyclic: false,
                four_state: false,
            }],
            arrays: vec![Array {
                offset: 8,
                layout,
                width: 8,
                random: true,
                domain: Vec::new(),
                record_width: 0,
                record_four_state: false,
            }],
            constraints: vec![
                compare(
                    "&&",
                    compare(">", Expr::Size(0), Expr::Literal(32, 1)),
                    compare("<", Expr::Size(0), Expr::Literal(32, 9)),
                ),
                compare(
                    "==",
                    Expr::ElementAt {
                        array: 0,
                        index: 0,
                        width: 8,
                    },
                    Expr::Literal(8, 7),
                ),
                // The value of a call of `f(a.size())`.
                compare(
                    "==",
                    Expr::Field(0),
                    Expr::Input {
                        index: 0,
                        width: 32,
                    },
                ),
            ],
            arguments: vec![Expr::Size(0)],
            ..Program::default()
        };
        let (outer, inner) = (heap.new_object(1, 16), heap.new_object(1, 16));
        for _ in 0..8 {
            assert!(heap.solve_arguments(outer, &program, false, &[]));
            let size = heap.argument_value(0);
            // The function randomizes another object of the class.
            assert!(heap.solve_arguments(inner, &program, false, &[]));
            let inner_size = heap.argument_value(0);
            assert!(heap.randomize_object_with_inputs(inner, &program, false, &[inner_size]));
            assert!(heap.randomize_object_with_inputs(outer, &program, false, &[size]));
            let contents = heap.load(outer, 8, crate::HANDLE_BYTES) as Handle;
            assert_eq!(heap.sequence_len(contents) as u64, size);
            assert_eq!(heap.load(outer, 0, 4), size);
        }
        assert_eq!(heap.take_fault(), None);
    }

    /// A soft constraint whose trial the solver cannot decide fails the
    /// call with the reason, rather than being dropped (18.5.13).
    #[test]
    fn undecided_soft_constraints_fail_the_call() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 8);
        let mut value = Expr::Literal(1, 0);
        for constant in 0..200 {
            value = Expr::Binary {
                op: "||".into(),
                left: Box::new(value),
                right: Box::new(Expr::Binary {
                    op: "==".into(),
                    left: Box::new(Expr::Field(0)),
                    right: Box::new(Expr::Literal(4, constant % 16)),
                    signed: false,
                }),
                signed: false,
            };
        }
        let program = Program {
            fields: program_fields(),
            constraints: vec![Expr::Soft {
                priority: 1,
                value: Box::new(value),
            }],
            ..Program::default()
        };
        let limits = Limits {
            max_terms: 64,
            ..Limits::default()
        };
        assert!(!heap.randomize_object_with_limits(object, &program, false, &[], limits));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(_))
        ));
    }

    /// A size that only the guard of a `disable soft` reads is a solver
    /// variable, as one any guard reads (IEEE 1800-2023 18.4, 18.5.13.2):
    /// the soft constraint holds wherever the guard does not.
    #[test]
    fn disable_soft_guards_name_array_sizes() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        let layout = crate::containers::parameter(8, true, 0, 0, 0, false, false, false);
        let program = Program {
            fields: program_fields(),
            arrays: vec![Array {
                offset: 8,
                layout,
                width: 8,
                random: true,
                domain: Vec::new(),
                record_width: 0,
                record_four_state: false,
            }],
            constraints: vec![
                Expr::Soft {
                    priority: 1,
                    value: Box::new(Expr::Binary {
                        op: "==".into(),
                        left: Box::new(Expr::Field(0)),
                        right: Box::new(Expr::Literal(4, 3)),
                        signed: false,
                    }),
                },
                Expr::DisableSoft {
                    priority: 2,
                    variable: Box::new(Expr::Field(0)),
                    condition: Some(Box::new(Expr::Binary {
                        op: ">".into(),
                        left: Box::new(Expr::Size(0)),
                        right: Box::new(Expr::Literal(32, 2)),
                        signed: true,
                    })),
                },
            ],
            ..Program::default()
        };
        let mut resized = false;
        for _ in 0..20 {
            assert!(heap.randomize_object(object, &program, false));
            let contents = heap.load(object, 8, crate::HANDLE_BYTES) as Handle;
            let length = heap.sequence_len(contents);
            resized |= length != 0;
            if length <= 2 {
                assert_eq!(heap.load(object, 0, 1), 3);
            }
        }
        assert!(resized);
        assert_eq!(heap.take_fault(), None);
    }

    /// The objects rand handles reach rank below their container, those of
    /// a later handle above those of an earlier one, and an object several
    /// handles reach, with the objects it reaches, as the last of them
    /// (18.5.13.1).
    #[test]
    fn rand_handles_rank_the_objects_they_reach() {
        let mut heap = Heap::new();
        let parent = heap.new_object(1, 12);
        let shared = heap.new_object(2, 4);
        let last = heap.new_object(3, 4);
        let nested = heap.new_object(2, 4);
        let inner = heap.new_object(4, 4);
        heap.store(parent, 0, crate::HANDLE_BYTES, shared.into());
        heap.store(parent, 4, crate::HANDLE_BYTES, shared.into());
        heap.store(parent, 8, crate::HANDLE_BYTES, last.into());
        heap.store(last, 0, crate::HANDLE_BYTES, nested.into());
        heap.store(shared, 0, crate::HANDLE_BYTES, inner.into());
        // The objects of class 2 refer to others too: what `shared` reaches
        // takes its best route, the second handle (18.5.13.1).
        heap.register_program(
            2,
            Registered::Program(
                Program {
                    handles: vec![0],
                    ..Program::default()
                }
                .into(),
            ),
        );
        heap.register_program(
            3,
            Registered::Program(
                Program {
                    handles: vec![0],
                    ..Program::default()
                }
                .into(),
            ),
        );
        let ranks = heap.handle_ranks(parent, &[0, 4, 8]);
        assert_eq!(ranks[&parent], vec![u32::MAX]);
        assert_eq!(ranks[&shared], vec![1, u32::MAX]);
        assert_eq!(ranks[&last], vec![2, u32::MAX]);
        assert_eq!(ranks[&nested], vec![2, 0, u32::MAX]);
        assert!(ranks[&parent] > ranks[&last]);
        assert!(ranks[&last] > ranks[&nested]);
        assert!(ranks[&nested] > ranks[&shared]);
        assert_eq!(ranks[&inner], vec![1, 0, u32::MAX]);
    }

    /// The size of a random array whose size and elements constraints name
    /// is solved first, without the constraints on its elements, and is
    /// then state to them (IEEE 1800-2023 18.5.7.1); an element past the
    /// end reads as 0 (7.4.5).
    #[test]
    fn sizes_are_solved_before_the_elements_they_size() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        let layout = crate::containers::parameter(8, true, 0, 0, 0, false, false, false);
        let binary = |op: &str, left: Expr, right: Expr| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let element = |index| Expr::ElementAt {
            array: 0,
            index,
            width: 8,
        };
        let length = Expr::Resize {
            value: Box::new(Expr::Field(0)),
            width: 32,
            signed: false,
        };
        let mut program = Program {
            fields: vec![Field {
                offset: 0,
                width: 8,
                random: true,
                domain: Vec::new(),
                cyclic: false,
                four_state: false,
            }],
            arrays: vec![Array {
                offset: 8,
                layout,
                width: 8,
                random: true,
                domain: Vec::new(),
                record_width: 0,
                record_four_state: false,
            }],
            constraints: vec![
                binary(
                    "&&",
                    binary(">", Expr::Field(0), Expr::Literal(8, 1)),
                    binary("<", Expr::Field(0), Expr::Literal(8, 10)),
                ),
                binary("==", element(0), Expr::Field(0)),
                binary(
                    "==",
                    Expr::Size(0),
                    binary("+", length, Expr::Literal(32, 1)),
                ),
                binary("==", element(20), Expr::Literal(8, 0)),
            ],
            ..Program::default()
        };
        for _ in 0..20 {
            assert!(heap.randomize_object(object, &program, false));
            let burst = heap.load(object, 0, 1);
            let contents = heap.load(object, 8, crate::HANDLE_BYTES) as Handle;
            assert!((2..10).contains(&burst));
            assert_eq!(heap.sequence_len(contents) as u64, burst + 1);
            assert_eq!(heap.sequence_element(contents, 0), Some(burst));
        }
        // A size the constraints on the elements cannot take fails the call.
        program.constraints = vec![
            binary("==", Expr::Size(0), Expr::Literal(32, 0)),
            binary("==", element(0), Expr::Literal(8, 5)),
        ];
        assert!(!heap.randomize_object(object, &program, false));
        assert_eq!(heap.take_fault(), None);
    }

    /// A random array whose size a constraint names is resized to a size
    /// the constraints allow and gets random elements; one without a size
    /// constraint keeps its size, a disabled one is state (IEEE 1800-2023
    /// 18.4), and constrained sizes can exceed the default allocation bound.
    #[test]
    fn random_arrays_take_the_sizes_their_constraints_allow() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 24);
        let layout = crate::containers::parameter(8, true, 0, 0, 0, false, false, false);
        let array = |offset| Array {
            offset,
            layout,
            width: 8,
            random: true,
            domain: Vec::new(),
            record_width: 0,
            record_four_state: false,
        };
        let size = |op: &str, value| Expr::Binary {
            op: op.into(),
            left: Box::new(Expr::Size(0)),
            right: Box::new(Expr::Literal(32, value)),
            signed: true,
        };
        let mut program = Program {
            arrays: vec![array(8), array(16)],
            constraints: vec![Expr::Binary {
                op: "&&".into(),
                left: Box::new(size(">", 2)),
                right: Box::new(size("<", 6)),
                signed: false,
            }],
            ..Program::default()
        };
        let length = |heap: &mut Heap, offset| {
            let contents = heap.load(object, offset, crate::HANDLE_BYTES) as Handle;
            heap.sequence_len(contents)
        };
        let mut nonzero = false;
        for _ in 0..20 {
            assert!(heap.randomize_object(object, &program, false));
            assert!((3..6).contains(&length(&mut heap, 8)));
            // No constraint names the second array's size.
            assert_eq!(length(&mut heap, 16), 0);
            let contents = heap.load(object, 8, crate::HANDLE_BYTES) as Handle;
            nonzero |= heap.containers[&contents].contents
                != crate::containers::Contents::Sequence(Default::default());
        }
        assert!(nonzero);
        // A disabled array keeps its contents; a check reads its size.
        let kept = heap.load(object, 8, crate::HANDLE_BYTES);
        heap.set_random_mode(object, 8, false);
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(heap.load(object, 8, crate::HANDLE_BYTES), kept);
        assert!(heap.randomize_object(object, &program, true));
        heap.set_random_mode(object, 8, true);
        // A larger constrained size.
        program.constraints = vec![size("==", 5000)];
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(length(&mut heap, 8), 5000);
        assert_eq!(heap.take_fault(), None);
        // A disabled block names no size: the array keeps its size.
        program.constraints = vec![Expr::Enabled {
            index: 0,
            value: Box::new(size("==", 3)),
        }];
        heap.set_constraint_mode(object, Some(0), false);
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(length(&mut heap, 8), 5000);
        heap.set_constraint_mode(object, Some(0), true);
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(length(&mut heap, 8), 3);
        // A size above the limit faults before anything changes: the
        // scalar field and the arrays keep their values.
        program.fields = program_fields();
        program.constraints = vec![size("==", ARRAY_SIZE_LIMIT + 1)];
        heap.store(object, 0, 1, 2);
        let contents = heap.load(object, 8, crate::HANDLE_BYTES);
        assert!(!heap.randomize_object(object, &program, false));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(reason)) if reason.contains("above the limit")
        ));
        assert_eq!(heap.load(object, 0, 1), 2);
        assert_eq!(heap.load(object, 8, crate::HANDLE_BYTES), contents);
        // Only sizes within the supported range are sampled.
        program.fields = Vec::new();
        program.constraints = vec![Expr::Binary {
            op: "&&".into(),
            left: Box::new(size(">", 4096)),
            right: Box::new(Expr::Binary {
                op: "||".into(),
                left: Box::new(size("<", 4200)),
                right: Box::new(size(">", ARRAY_SIZE_LIMIT + 10)),
                signed: false,
            }),
            signed: false,
        }];
        for _ in 0..5 {
            assert!(heap.randomize_object(object, &program, false));
            assert!((4097..4200).contains(&length(&mut heap, 8)));
        }
        assert_eq!(heap.take_fault(), None);
    }

    /// A randc value that only a large array size allows is
    /// taken before its cycle restarts (IEEE 1800-2023 18.4.2).
    #[test]
    fn randc_cycles_restart_after_every_size_is_tried() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 16);
        let layout = crate::containers::parameter(8, true, 0, 0, 0, false, false, false);
        let compare = |op: &str, left: Expr, value| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(Expr::Literal(32, value)),
            signed: true,
        };
        let either = |left: Expr, right: Expr| Expr::Binary {
            op: "||".into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let cycle = Expr::Resize {
            value: Box::new(Expr::Field(0)),
            width: 32,
            signed: false,
        };
        let program = Program {
            fields: vec![Field {
                offset: 0,
                width: 1,
                random: true,
                domain: Vec::new(),
                cyclic: true,
                four_state: false,
            }],
            arrays: vec![Array {
                offset: 8,
                layout,
                width: 8,
                random: true,
                domain: Vec::new(),
                record_width: 0,
                record_four_state: false,
            }],
            constraints: vec![
                // c == 1 -> 4096 < size < 4100; c == 0 -> size < 10.
                either(
                    compare("!=", cycle.clone(), 1),
                    Expr::Binary {
                        op: "&&".into(),
                        left: Box::new(compare(">", Expr::Size(0), 4096)),
                        right: Box::new(compare("<", Expr::Size(0), 4100)),
                        signed: false,
                    },
                ),
                either(compare("!=", cycle, 0), compare("<", Expr::Size(0), 10)),
            ],
            ..Program::default()
        };
        for _ in 0..4 {
            assert!(heap.randomize_object(object, &program, false));
            let first = heap.load(object, 0, 1);
            assert!(heap.randomize_object(object, &program, false));
            assert_ne!(heap.load(object, 0, 1), first);
        }
        assert_eq!(heap.take_fault(), None);
    }

    /// The objects rand handles refer to are solved with the object, with
    /// the programs their classes registered, each once (IEEE 1800-2023
    /// 18.4); a disabled or null handle and a class without a program add
    /// nothing, and an unsupported one faults.
    #[test]
    fn rand_handles_solve_the_objects_they_refer_to() {
        let mut heap = Heap::new();
        // Parent: a 4-bit field at 0 and rand handles at 4 and 8.
        let parent = heap.new_object(1, 12);
        let child = heap.new_object(2, 1);
        heap.store(parent, 4, crate::HANDLE_BYTES, child.into());
        heap.store(parent, 8, crate::HANDLE_BYTES, parent.into());
        let parent_program = Program {
            handles: vec![4, 8],
            ..program()
        };
        let mut child_program = program();
        child_program.constraints = vec![Expr::Binary {
            op: "==".into(),
            left: Box::new(Expr::Field(0)),
            right: Box::new(Expr::Literal(4, 9)),
            signed: false,
        }];
        heap.register_program(2, Registered::Program(child_program.clone().into()));
        // A later registration keeps the first.
        heap.register_program(2, Registered::Unsupported("later".into()));
        assert!(heap.program_registered(2));
        assert!(heap.randomize_object(parent, &parent_program, false));
        assert!(heap.load(parent, 0, 1) < 3);
        assert_eq!(heap.load(child, 0, 1), 9);
        assert_eq!(heap.load(parent, 4, crate::HANDLE_BYTES), u64::from(child));
        // A check takes the objects of the enabled handles too; generated
        // randomize(null) disables them for the call (18.11).
        heap.store(child, 0, 1, 4);
        assert!(!heap.randomize_object(parent, &parent_program, true));
        // A disabled handle leaves its object out (18.8).
        heap.set_random_mode(parent, 4, false);
        assert!(heap.randomize_object(parent, &parent_program, false));
        assert_eq!(heap.load(child, 0, 1), 4);
        heap.set_random_mode(parent, 4, true);
        // A null handle refers to nothing.
        heap.store(parent, 4, crate::HANDLE_BYTES, 0);
        assert!(heap.randomize_object(parent, &parent_program, false));
        assert_eq!(heap.take_fault(), None);
        // A class whose program the solver cannot take faults.
        let other = heap.new_object(3, 1);
        heap.register_program(3, Registered::Unsupported("rand dynamic array".into()));
        heap.store(parent, 4, crate::HANDLE_BYTES, other.into());
        assert!(!heap.randomize_object(parent, &parent_program, false));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(reason)) if reason.contains("rand dynamic array")
        ));
        // A class that registered nothing has nothing to solve.
        let plain = heap.new_object(4, 1);
        heap.store(parent, 4, crate::HANDLE_BYTES, plain.into());
        assert!(heap.randomize_object(parent, &parent_program, false));
        // Registration and visits through the heap operations.
        let json =
            heap.intern(&serde_json::to_vec(&Registered::Program(child_program.into())).unwrap());
        assert_eq!(heap.call(crate::ops::OBJECT_PROGRAM_REGISTERED, 5, 0, 0), 0);
        heap.call(crate::ops::OBJECT_REGISTER_PROGRAM, 5, json.into(), 0);
        assert_eq!(heap.call(crate::ops::OBJECT_PROGRAM_REGISTERED, 5, 0, 0), 1);
        // The objects the hooks visit: through the registered handles, each
        // once, without the object itself.
        heap.register_program(1, Registered::Program(parent_program.clone().into()));
        heap.store(parent, 4, crate::HANDLE_BYTES, child.into());
        assert_eq!(
            heap.call(crate::ops::OBJECT_VISIT_BEGIN, parent.into(), 0, 0),
            1
        );
        assert_eq!(
            heap.call(crate::ops::OBJECT_VISIT, 0, 0, 0),
            u64::from(child)
        );
        heap.set_random_mode(parent, 4, false);
        assert_eq!(
            heap.call(crate::ops::OBJECT_VISIT_BEGIN, parent.into(), 0, 0),
            0
        );
        heap.call(crate::ops::OBJECT_VISIT_END, 0, 0, 0);
        assert_eq!(
            heap.call(crate::ops::OBJECT_VISIT, 0, 0, 0),
            u64::from(child)
        );
        heap.call(crate::ops::OBJECT_VISIT_END, 0, 0, 0);
        // post_randomize visits the members the solve took, also after a
        // hook cleared the handle.
        heap.set_random_mode(parent, 4, true);
        assert!(heap.randomize_object(parent, &parent_program, false));
        heap.store(parent, 4, crate::HANDLE_BYTES, crate::objects::NULL.into());
        assert_eq!(heap.call(crate::ops::OBJECT_VISIT_SOLVED, 0, 0, 0), 1);
        assert_eq!(
            heap.call(crate::ops::OBJECT_VISIT, 0, 0, 0),
            u64::from(child)
        );
        heap.call(crate::ops::OBJECT_VISIT_END, 0, 0, 0);
        assert_eq!(heap.take_fault(), None);
    }

    #[test]
    fn per_call_inputs_are_read_only_checked_and_not_retained() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let mut program = program();
        program.constraints = vec![Expr::Binary {
            op: "==".into(),
            left: Box::new(Expr::Field(0)),
            right: Box::new(Expr::Input { index: 0, width: 4 }),
            signed: false,
        }];
        for value in [3, 12] {
            assert!(heap.randomize_object_with_inputs(object, &program, false, &[value]));
            assert_eq!(heap.load(object, 0, 1), value);
        }
        let mut before = heap.clone();
        assert!(!heap.randomize_object_with_inputs(object, &program, true, &[3]));
        assert_eq!(heap.load(object, 0, 1), 12);
        assert_eq!(heap.random_object(object), before.random_object(object));
        assert!(!heap.randomize_object(object, &program, false));
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(_))
        ));
        let json = heap.intern(&serde_json::to_vec(&program).unwrap());
        let mut bytes = vec![0];
        bytes.extend(5u64.to_be_bytes());
        let inputs = heap.new_buffer(bytes);
        assert_eq!(
            heap.call(
                crate::ops::OBJECT_RANDOMIZE_INPUTS,
                object.into(),
                json.into(),
                inputs
            ),
            1,
            "{:?}",
            heap.take_fault()
        );
        assert_eq!(heap.load(object, 0, 1), 5);
        let bad = heap.new_buffer(vec![0, 1]);
        assert_eq!(
            heap.call(
                crate::ops::OBJECT_RANDOMIZE_INPUTS,
                object.into(),
                json.into(),
                bad
            ),
            0
        );
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(_))
        ));
    }

    #[test]
    fn cyclic_fields_draw_each_allowed_value_once_per_cycle() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let mut program = program();
        program.fields[0].width = 2;
        program.fields[0].cyclic = true;
        program.constraints[0] = Expr::Binary {
            op: "<".into(),
            left: Box::new(Expr::Field(0)),
            right: Box::new(Expr::Literal(2, 3)),
            signed: false,
        };
        for _ in 0..3 {
            let mut seen = Vec::new();
            for _ in 0..3 {
                assert!(heap.randomize_object(object, &program, false));
                seen.push(heap.load(object, 0, 1));
            }
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2]);
        }
    }

    /// A 16-bit randc field, at byte 0, and a 4-bit rand field at byte 2,
    /// with constraints `constraints`.
    fn wide_cycle(constraints: Vec<Expr>) -> Program {
        let field = |offset, width, cyclic| Field {
            offset,
            width,
            random: true,
            domain: Vec::new(),
            cyclic,
            four_state: false,
        };
        Program {
            fields: vec![field(0, 16, true), field(2, 4, false)],
            constraints,
            ..Default::default()
        }
    }

    fn below(field: usize, width: u32, bound: u64) -> Expr {
        Expr::Binary {
            op: "<".into(),
            left: Box::new(Expr::Field(field)),
            right: Box::new(Expr::Literal(width, bound)),
            signed: false,
        }
    }

    #[test]
    fn wide_cycles_take_every_value_once_without_the_solver() {
        // IEEE 1800-2023 18.4.2: a randc variable no constraint relates to
        // another takes each value of its cycle once, drawn from the cycle
        // in constant time: a whole 16-bit cycle takes 65536 calls.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        let program = wide_cycle(vec![below(1, 4, 10)]);
        let start = std::time::Instant::now();
        for _ in 0..2 {
            let mut seen = vec![false; 1 << 16];
            for _ in 0..1 << 16 {
                assert!(heap.randomize_object(object, &program, false));
                let value = heap.load(object, 0, 2) as usize;
                assert!(!seen[value], "{value} repeated within its cycle");
                seen[value] = true;
                assert!(heap.load(object, 2, 1) < 10);
            }
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(60));
    }

    #[test]
    fn wide_cycles_related_to_other_variables_take_every_value_once() {
        // A randc variable a constraint relates to another random variable
        // is solved with the rest, held to a sample of its cycle's values
        // left, whose size does not grow with the values produced: a whole
        // 16-bit cycle takes 65536 calls, each a solve of the same size.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 4);
        let field = |offset, cyclic| Field {
            offset,
            width: 16,
            random: true,
            domain: Vec::new(),
            cyclic,
            four_state: false,
        };
        let program = Program {
            fields: vec![field(0, true), field(2, false)],
            constraints: vec![Expr::Binary {
                op: "==".into(),
                left: Box::new(Expr::Field(0)),
                right: Box::new(Expr::Field(1)),
                signed: false,
            }],
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let mut seen = vec![false; 1 << 16];
        for _ in 0..1 << 16 {
            assert!(heap.randomize_object(object, &program, false));
            let value = heap.load(object, 0, 2) as usize;
            assert!(!seen[value], "{value} repeated within its cycle");
            seen[value] = true;
            assert_eq!(heap.load(object, 2, 2) as usize, value);
        }
        // The next call starts a new cycle.
        assert!(heap.randomize_object(object, &program, false));
        assert!(start.elapsed() < std::time::Duration::from_secs(90));
    }

    #[test]
    fn wide_cycles_held_to_a_share_of_their_values_take_each_once() {
        // `x < 2000` of a 16-bit randc no other variable relates to: random
        // entries of the cycle rarely meet it, and those left are listed
        // once per cycle, not once per draw, so each call costs about the
        // same. Two cycles of 2000 values.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        let program = wide_cycle(vec![below(0, 16, 2000)]);
        let start = std::time::Instant::now();
        for _ in 0..2 {
            let mut seen = vec![false; 2000];
            for _ in 0..2000 {
                assert!(heap.randomize_object(object, &program, false));
                let value = heap.load(object, 0, 2) as usize;
                assert!(value < 2000, "{value} outside the constraint");
                assert!(!seen[value], "{value} repeated within its cycle");
                seen[value] = true;
            }
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(60));
    }

    #[test]
    fn wide_cycles_held_to_a_share_of_their_values_replay_after_a_checkpoint() {
        // A checkpoint keeps the entries the constraints allowed when they
        // were last listed, some of them produced since, so that a restored
        // heap draws what the uninterrupted one draws.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        let program = wide_cycle(vec![below(0, 16, 2000)]);
        let draw = |heap: &mut Heap| {
            assert!(heap.randomize_object(object, &program, false));
            heap.load(object, 0, 2)
        };
        for _ in 0..500 {
            draw(&mut heap);
        }
        let mut restored: Heap =
            postcard::from_bytes(&postcard::to_allocvec(&heap).unwrap()).unwrap();
        let ahead = (0..2000).map(|_| draw(&mut heap)).collect::<Vec<_>>();
        let replayed = (0..2000).map(|_| draw(&mut restored)).collect::<Vec<_>>();
        assert_eq!(ahead, replayed);
    }

    #[test]
    fn sparse_randc_draws_each_remaining_rank_after_probe_misses() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        let program = wide_cycle(Vec::new());
        let field = &program.fields[0];
        let own = [node(
            Sort::Bool,
            "bvult",
            vec![var("0".into(), Sort::Bv(16)), bv(16, 4)],
        )];
        // Produce 3 first. The exact draw now has three possible ranks
        // and must reject the fourth two-bit pattern.
        heap.take_cycle_entry(object, 0, 1 << 16, 3);
        let mut by_rank = [None; 3];
        let mut rejected = false;
        for seed in 0..=8 {
            heap.seed_object(object, seed);
            let mut reference = heap.clone();
            for _ in 0..64 {
                assert!(reference.random_below(object, (1 << 16) - 1) >= 4);
            }
            let rank = loop {
                let rank = (reference.random_object(object) & 3) as usize;
                if rank < 3 {
                    break rank;
                }
                rejected = true;
            };
            let (value, index, restart) =
                heap.next_cyclic(object, field, "0", &own).unwrap().unwrap();
            assert!(!restart);
            assert_eq!(index, value as usize);
            assert_eq!(*by_rank[rank].get_or_insert(value), value);
            assert_eq!(heap.random_object(object), reference.random_object(object));
        }
        assert!(rejected);
        by_rank.sort_unstable();
        assert_eq!(by_rank, [Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn wide_cycles_held_to_few_values_restart_when_those_run_out() {
        // A 16-bit cycle its constraint holds to 5 values, as UVM's
        // uvm_sequence_library::select_randc, takes each of them once
        // before any repeats; one held to 1000 values after 300 others
        // were produced takes none of those again.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        let few = wide_cycle(vec![below(0, 16, 5)]);
        for _ in 0..3 {
            let mut seen = (0..5)
                .map(|_| {
                    assert!(heap.randomize_object(object, &few, false));
                    heap.load(object, 0, 2)
                })
                .collect::<Vec<_>>();
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2, 3, 4]);
        }
        let mut heap = Heap::new();
        let object = heap.new_object(1, 3);
        let free = wide_cycle(Vec::new());
        let held = wide_cycle(vec![below(0, 16, 1000)]);
        let mut seen = fxhash::FxHashSet::default();
        // At most 300 of the 1000 values below 1000 are produced first.
        for index in 0..1000 {
            let program = if index < 300 { &free } else { &held };
            assert!(heap.randomize_object(object, program, false));
            let value = heap.load(object, 0, 2);
            assert!(seen.insert(value), "{value} repeated within its cycle");
            assert!(index < 300 || value < 1000);
        }
    }

    #[test]
    fn exhausted_cycles_restart_alone() {
        // a < 2 runs out after two draws; b < 3 keeps its cycle.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 2);
        let field = |offset| Field {
            offset,
            width: 2,
            random: true,
            domain: Vec::new(),
            cyclic: true,
            four_state: false,
        };
        let below = |field, bound| Expr::Binary {
            op: "<".into(),
            left: Box::new(Expr::Field(field)),
            right: Box::new(Expr::Literal(2, bound)),
            signed: false,
        };
        let program = Program {
            fields: vec![field(0), field(1)],
            constraints: vec![below(0, 2), below(1, 3)],
            ..Default::default()
        };
        for _ in 0..4 {
            let mut seen = Vec::new();
            for _ in 0..3 {
                assert!(heap.randomize_object(object, &program, false));
                seen.push(heap.load(object, 1, 1));
            }
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2]);
        }
    }

    #[test]
    fn enumeration_cycles_hold_member_indices() {
        // The unconstrained draw and the solver share the cycle of a randc
        // enumeration with values {4, 9}.
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let mut program = program();
        program.fields[0].domain = vec![4, 9];
        program.fields[0].cyclic = true;
        program.constraints.clear();
        for _ in 0..4 {
            let first = [4, 9][heap.random_cyclic_object(object, 0, 2) as usize];
            assert!(heap.randomize_object(object, &program, false));
            let second = heap.load(object, 0, 1);
            assert_ne!(first, second);
            assert!([4, 9].contains(&second));
        }
    }

    #[test]
    fn failed_calls_keep_unfinished_cycles() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let mut program = program();
        program.fields[0].width = 1;
        program.fields[0].cyclic = true;
        program.constraints.clear();
        let mut impossible = program.clone();
        impossible.constraints = vec![Expr::Literal(1, 0)];
        for _ in 0..4 {
            assert!(heap.randomize_object(object, &program, false));
            let first = heap.load(object, 0, 1);
            assert!(!heap.randomize_object(object, &impossible, false));
            assert!(heap.randomize_object(object, &program, false));
            assert_ne!(heap.load(object, 0, 1), first);
        }
    }

    #[test]
    fn large_domains_stay_within_the_solver_depth() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 2);
        let mut program = program();
        program.fields[0].width = 12;
        program.fields[0].domain = (0..1024).map(|value| value * 3).collect();
        program.constraints.clear();
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(heap.load(object, 0, 2) % 3, 0);
    }

    #[test]
    fn domains_restrict_random_fields_only() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        let mut program = program();
        program.fields[0].domain = vec![1, 9];
        program.constraints.clear();
        for _ in 0..16 {
            assert!(heap.randomize_object(object, &program, false));
            assert!([1, 9].contains(&heap.load(object, 0, 1)));
        }
        heap.set_random_mode(object, 0, false);
        heap.store(object, 0, 1, 5);
        assert!(heap.randomize_object(object, &program, false));
        assert_eq!(heap.load(object, 0, 1), 5);
    }

    #[test]
    fn modes_unsat_faults_and_snapshot_replay() {
        let mut heap = Heap::new();
        let object = heap.new_object(1, 1);
        heap.store(object, 0, 1, 9);
        let program = program();
        let mut before_check = heap.clone();
        assert!(!heap.randomize_object(object, &program, true));
        assert_eq!(
            heap.random_object(object),
            before_check.random_object(object)
        );
        assert_eq!(heap.load(object, 0, 1), 9);
        assert_eq!(heap.take_fault(), None);
        let limits = Limits {
            max_work: 0,
            ..Limits::default()
        };
        assert!(!heap.randomize_object_with_limits(object, &program, false, &[], limits));
        assert_eq!(heap.load(object, 0, 1), 9);
        assert!(matches!(
            heap.take_fault(),
            Some(Fault::ConstraintRandomization(_))
        ));
        heap.seed_object(object, 42);
        let mut restored = heap.clone();
        for _ in 0..16 {
            assert!(heap.randomize_object(object, &program, false));
            assert!(restored.randomize_object(object, &program, false));
            let value = heap.load(object, 0, 1);
            assert!(value < 3);
            assert_eq!(value, restored.load(object, 0, 1));
        }
        heap.set_random_mode(object, 0, false);
        heap.store(object, 0, 1, 7);
        assert!(!heap.randomize_object(object, &program, false));
        assert_eq!(heap.load(object, 0, 1), 7);
        assert_eq!(heap.take_fault(), None);
    }

    #[test]
    fn signed_inputs_in_unsigned_arithmetic_context() {
        let field = |i, signed| Expr::Resize {
            value: Box::new(Expr::Field(i)),
            width: 32,
            signed,
        };
        let binary = |op: &str, left, right| Expr::Binary {
            op: op.into(),
            left: Box::new(left),
            right: Box::new(right),
            signed: false,
        };
        let program = Program {
            fields: [8, 16, 32]
                .into_iter()
                .enumerate()
                .map(|(i, width)| Field {
                    offset: i as u32 * 8,
                    width,
                    random: true,
                    domain: Vec::new(),
                    cyclic: false,
                    four_state: false,
                })
                .collect(),
            constraints: vec![
                binary(
                    "==",
                    field(0, true),
                    Expr::Unary {
                        op: "-".into(),
                        value: Box::new(Expr::Literal(32, 1)),
                    },
                ),
                binary("==", field(1, true), Expr::Literal(32, 1)),
                binary("==", Expr::Field(2), Expr::Literal(32, 256)),
                binary(
                    "==",
                    binary("+", field(0, false), field(1, false)),
                    Expr::Field(2),
                ),
            ],
            ..Default::default()
        };
        let mut heap = Heap::new();
        let object = heap.new_object(1, 24);
        assert!(
            heap.randomize_object(object, &program, false),
            "{:?}",
            heap.take_fault()
        );
        assert_eq!(heap.load(object, 0, 1), 255);
        assert_eq!(heap.load(object, 8, 2), 1);
        assert_eq!(heap.load(object, 16, 4), 256);
    }
}
