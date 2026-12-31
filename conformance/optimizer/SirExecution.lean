import SirPipeline
import SirTrace

/- Sequential SIR execution units. Addresses identify distinct objects,
   including the storage region. Bit offsets are relative to the object.
   Plain memory accesses are contiguous. A Commit may also notify triggers. -/
namespace Optimizer.Sir.Execution

structure Cell where
  payload : Bool
  mask : Bool
  deriving DecidableEq

abbrev Memory := Nat → Nat → Cell
abbrev Frame (width : Nat → Nat) := State width Unit Memory

structure Value where
  width : Nat
  word : Word width

/-- Event ID and domain kind of a trigger attached to a commit. -/
abbrev Trigger := Nat × Nat

inductive RuntimeEvent where
  | site (id : Nat) (args : List Value)
  | capture (sites : List Nat)
  | triggerOnly (dst : Nat) (triggers : List Trigger) (firstByte : Word 8)
  | notify (dst offset bits : Nat) (triggers : List Trigger) (value : Word bits)

variable {width : Nat → Nat}

def read (s : Frame width) (addr bit : Nat) : Bool :=
  (s.world addr bit).payload

abbrev Local (width : Nat → Nat) := Inst (read (width := width)) RuntimeEvent

def pack (w : Nat) (f : Nat → Bool) : BitVec w :=
  (BitVec.ofBoolListLE (List.ofFn (fun i : Fin w => f i.val))).setWidth w

def load (m : Memory) (addr offset bits : Nat) : Word bits :=
  ⟨pack bits (fun i => (m addr (offset + i)).payload),
   pack bits (fun i => (m addr (offset + i)).mask)⟩

theorem load_eq_of_cells {m n : Memory} {a k size : Nat} (h : ∀ i, k ≤ i → i < k + size → m a i = n a i) :
    load m a k size = load n a k size := by
  have same (f : Cell → Bool) :
      (fun j : Fin size => f (m a (k + j.val))) = (fun j => f (n a (k + j.val))) :=
    funext fun j => congrArg f (h _ (by omega) (by omega))
  unfold load pack
  rw [same Cell.payload, same Cell.mask]

def store (m : Memory) (addr offset bits : Nat) (value : Nat → Cell) : Memory :=
  fun a i =>
    if a = addr ∧ offset ≤ i ∧ i < offset + bits then value (i - offset) else m a i

def unpack {w : Nat} (x : Word w) (i : Nat) : Cell :=
  ⟨x.payload.getLsbD i, x.mask.getLsbD i⟩

private theorem pack_bit {w i : Nat} (hi : i < w) (f : Nat → Bool) :
    (pack w f).getLsbD i = f i := by
  unfold pack
  rw [BitVec.getLsbD_setWidth, BitVec.getLsbD_ofBoolListLE]
  simp [hi, List.getD]

theorem load_bit (m : Memory) (a k : Nat) {n i : Nat} (hi : i < n) :
    unpack (load m a k n) i = m a (k + i) := by
  simp only [unpack, load, pack_bit hi]

theorem load_store (m : Memory) (addr offset : Nat) {w : Nat} (x : Word w) :
    load (store m addr offset w (unpack x)) addr offset w = x := by
  cases x with
  | mk payload mask =>
    simp only [load, Word.mk.injEq]
    constructor <;> ext i hi <;> rw [← BitVec.getLsbD_eq_getElem hi, pack_bit hi] <;>
      simp [store, unpack, hi]

#print axioms load_bit
#print axioms load_store

/-- A straight-line region with private temporaries. Reduce the selector
    with OR. The truth bit and its logical negation are either complements
    or both X, so their OR has the same mask. Project that OR to two states
    to select between the raw value and its four-state XOR with zero. -/
def normalizeConditional {c w : Nat} (cond : Word c) (raw : Word w) : Word w :=
  let any : Word 1 :=
    if cond.payload &&& ~~~cond.mask ≠ 0 then ⟨1, 0⟩
    else if cond.mask = 0 then ⟨0, 0⟩ else ⟨1, 1⟩
  let inverse : Word 1 := ⟨~~~any.payload ||| any.mask, any.mask⟩
  let definite : Word 1 := ⟨any.payload ||| inverse.payload, any.mask⟩
  let known : Word 1 := ⟨definite.payload &&& ~~~definite.mask, 0⟩
  let normalized : Word w := ⟨(raw.payload ^^^ 0) ||| raw.mask, raw.mask⟩
  mux known raw normalized

inductive Status where
  | returned
  | fatal (code : Int)
  | invalid
  deriving DecidableEq

/-- A total evaluator can only inspect its operand values and memory.
    Effects may update host or simulation state, return a register value,
    emit events and terminate the unit early (including an error in a call). -/
structure Response (width : Nat → Nat) (dst : Option Nat) where
  events : List RuntimeEvent
  world : Memory
  status : Option Status
  result : (d : Nat) → dst = some d → Word (width d)

def operands (s : Frame width) (args : List Nat) : List Value :=
  args.map fun r => ⟨width r, s.regs r⟩

abbrev Outcome (width : Nat → Nat) := List RuntimeEvent × Frame width × Option Status

def respond {dst : Option Nat} (s : Frame width) (out : Response width dst) : Outcome width :=
  let t := { s with world := out.world }
  match dst with
  | none => (out.events, t, out.status)
  | some d => (out.events, write id t d (out.result d rfl), out.status)

inductive Instruction (width : Nat → Nat) where
  | localOp (i : Local width)
  | normalizeConditional (dst cond raw : Nat) (fit : width raw = width dst)
  | imm (dst : Nat) (x : Word (width dst))
  | load (dst addr offset : Nat)
  | store (addr offset bits src : Nat) (fits : bits ≤ width src)
  | observedStore (addr offset bits src : Nat) (fits : bits ≤ width src)
      (triggers : List Trigger) (sites : List Nat)
  | commit (src dst offset bits : Nat) (triggers : List Trigger)
  | runtimeEvent (site : Nat) (args : List Nat)
  | pureOp (dst : Nat) (args : List Nat)
      (eval : Bool → Memory → List Value → Word (width dst))
  | effect (dst : Option Nat) (args : List Nat)
      (eval : Bool → Memory → List Value → Response width dst)

/-- `SIRInstruction::Store` notifies after writing the range. A capture
    compares against the immediately preceding value, including the mask.
    A trigger-only store instead examines the first byte of its alias. -/
def storeEvents (m n : Memory) (a k bits : Nat) (triggers : List Trigger)
    (sites : List Nat) : List RuntimeEvent :=
  if bits = 0 then
    if triggers.isEmpty then [] else [.triggerOnly a triggers (load m a 0 8)]
  else
    let old := load m a k bits
    let new := load n a k bits
    let notify := if triggers.isEmpty then [] else [RuntimeEvent.notify a k bits triggers new]
    let changed := old.payload != new.payload || old.mask != new.mask
    notify ++ if !sites.isEmpty && changed then [.capture sites] else []

def execute (four : Bool) (signed : Nat → Bool) (i : Instruction width) (s : Frame width) :
    Outcome width :=
  match i with
  | .localOp op =>
    let (es, t) := step signed id (extraStep id) op s
    (es.getD [], t, none)
  | .normalizeConditional dst cond src fit =>
    let raw : Word (width dst) := fit ▸ s.regs src
    ([], write id s dst (if four then normalizeConditional (s.regs cond) raw else raw), none)
  | .imm dst x =>
    -- SIRInstruction::Imm keeps the payload even at unknown bits.
    ([], write id s dst (if four then x else ⟨x.payload, 0⟩), none)
  | .load dst a k =>
    -- Load width equals register width here. The interpreter uses
    -- load_u64/set_small only for narrow two-state destinations.
    let x := load s.world a k (width dst)
    let value := if four then x else if width dst ≤ 64 then ⟨x.payload, 0⟩ else x
    ([], write id s dst value, none)
  | .store a k n src _ =>
    ([], { s with world := store s.world a k n (unpack (s.regs src)) }, none)
  | .observedStore a k n src _ triggers sites =>
    let m := store s.world a k n (unpack (s.regs src))
    (storeEvents s.world m a k n triggers sites, { s with world := m }, none)
  | .commit src dst k n triggers =>
    let m := store s.world dst k n (fun i => s.world src (k + i))
    -- One notification after the write. Keep the entire published range.
    -- Edge detection may observe only its intersection with the first word.
    let es := if triggers.isEmpty then [] else [RuntimeEvent.notify dst k n triggers (load m dst k n)]
    (es, { s with world := m }, none)
  | .runtimeEvent site args =>
    ([.site site (operands s args)], s, none)
  | .pureOp dst args eval =>
    ([], write id s dst (eval four s.world (operands s args)), none)
  | .effect _ args eval => respond s (eval four s.world (operands s args))

def body (four : Bool) (signed : Nat → Bool) :
    List (Instruction width) → Frame width → Outcome width
  | [], s => ([], s, none)
  | i :: rest, s =>
    let (es, t, status) := execute four signed i s
    match status with
    | some code => (es, t, some code)
    | none =>
      let (fs, u, result) := body four signed rest t
      (es ++ fs, u, result)

theorem body_append (four : Bool) (signed : Nat → Bool) (xs ys : List (Instruction width))
    (s : Frame width) :
    body four signed (xs ++ ys) s =
      let (es, t, stop) := body four signed xs s
      match stop with
      | some status => (es, t, some status)
      | none =>
        let (fs, u, result) := body four signed ys t
        (es ++ fs, u, result) := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    simp only [List.cons_append, body, ih]
    split
    · rfl
    · simp only
      split <;> simp [List.append_assoc]

structure Edge where
  target : Nat
  args : List Nat

inductive Terminator where
  | jump (edge : Edge)
  | branch (cond : Nat) (yes no : Edge)
  | switch (selector : Nat) (cases : List (Nat × Nat)) (fallback : Nat)
  | ret
  | error (code : Int)

/-- Branch and Switch in the interpreter inspect the raw payload, including
    bits with a set mask. Mux has different four-state semantics. -/
def choose (term : Terminator) (s : Frame width) : Edge ⊕ Status :=
  match term with
  | .jump e => .inl e
  | .branch r yes no => .inl (if (s.regs r).payload = 0 then no else yes)
  | .switch r cases fallback =>
    let hit := cases.find? (fun c => c.1 == (s.regs r).payload.toNat)
    .inl ⟨(hit.map Prod.snd).getD fallback, []⟩
  | .ret => .inr .returned
  | .error code => .inr (.fatal code)

/-- Every argument reads the predecessor snapshot, even on a back edge
    that permutes the destination registers. -/
def transfer (before : Frame width) :
    List Nat → List Nat → Frame width → Option (Frame width)
  | [], [], acc => some acc
  | p :: ps, a :: args, acc =>
    if eq : width a = width p then
      transfer before ps args (write id acc p (eq ▸ before.regs a))
    else none
  | _, _, _ => none

structure Block (width : Nat → Nat) where
  params : List Nat
  instructions : List (Instruction width)
  term : Terminator

structure ExecutionUnit where
  width : Nat → Nat
  signed : Nat → Bool
  entry : Nat
  blocks : Nat → Option (Block width)

inductive Control (width : Nat → Nat) where
  | go (pc : Nat) (s : Frame width)
  | exit (status : Status) (m : Memory)

def finish (u : ExecutionUnit) (term : Terminator) (s : Frame u.width) : Control u.width :=
  match choose term s with
  | .inr status => .exit status s.world
  | .inl edge =>
    let target := u.blocks edge.target
    match target.bind (fun b => transfer s b.params edge.args s) with
    | some t => .go edge.target t
    | none => .exit .invalid s.world

/-- A block can emit any finite number of runtime events. The machine can
    revisit it arbitrarily often. Only memory survives a unit's return. -/
structure Executable where
  width : Nat → Nat
  entry : Nat
  params : List Nat
  runBlock : Nat → Frame width → List RuntimeEvent × Control width

def signature (u : ExecutionUnit) : List Nat :=
  ((u.blocks u.entry).map Block.params).getD []

def lower (four : Bool) (u : ExecutionUnit) : Executable where
  width := u.width
  entry := u.entry
  params := signature u
  runBlock pc s :=
    match u.blocks pc with
    | none => ([], .exit .invalid s.world)
    | some b =>
      let (es, t, status) := body four u.signed b.instructions s
      (es, match status with
        | some code => .exit code t.world
        | none => finish u b.term t)

inductive Entry where
  | transition | fromInputs | sample | publish

inductive Request where
  | observe
  | update (event : Nat) (entry : Entry)

structure Roots (α : Type) where
  observe : List α
  updates : Nat → Entry → Option (List α)

def Roots.map {α β : Type} (f : α → β) (p : Roots α) : Roots β :=
  ⟨p.observe.map f, fun event entry => (p.updates event entry).map (List.map f)⟩

/-- A missing FromInputs entry refreshes observations before Transition.
    Missing roots are distinct from an explicitly empty list of units. -/
def select (p : Roots Executable) : Request → Option (List Executable)
  | .observe => some p.observe
  | .update e .fromInputs =>
    (p.updates e .fromInputs).orElse fun _ =>
      (p.updates e .transition).map (p.observe ++ ·)
  | .update e entry => p.updates e entry

/-- External input patches are fixed by the schedule. They cannot inspect
    private optimizer temporaries or react to unobservable memory. -/
structure Patch where
  addr : Nat
  offset : Nat
  bits : Nat
  value : Word bits

/-- Argument words are ordered as in execute_unit. The two naturals encode
    the payload and mask in little-endian bit order. -/
abbrev Arguments := List (Nat × Nat)

structure Input where
  writes : List Patch
  request : Request
  /-- One positional argument vector per invocation in dispatch order.
      Missing vectors default to empty for parameterless scheduler roots. -/
  arguments : List Arguments := []

def Input.drive (i : Input) (m : Memory) : Memory :=
  i.writes.foldl (fun acc p => store acc p.addr p.offset p.bits (unpack p.value)) m

inductive Event (View : Type) where
  | emit (event : RuntimeEvent)
  | completed (request : Request) (state : View)

inductive Cursor where
  | ready (m : Memory) (inputs : List Input)
  | pending (m : Memory) (units : List Executable) (request : Input) (rest : List Input)
  | active (u : Executable) (pc : Nat) (s : Frame u.width)
      (units : List Executable) (request : Input) (rest : List Input)
  | stopped (status : Status) (m : Memory)

abbrev Seed := Nat → Nat × Nat

def bindArguments (params : List Nat) (args : Arguments) : Seed :=
  (params.zip args).foldl (fun before p r => if r = p.1 then p.2 else before r)
    (fun _ => (0, 0))

def preload (width : Nat → Nat) (m : Memory) (seed : Seed) : Frame width :=
  ⟨(), fun r => ⟨BitVec.ofNat _ (seed r).1, BitVec.ofNat _ (seed r).2⟩, m⟩

def initial (width : Nat → Nat) (m : Memory) : Frame width :=
  preload width m (fun _ => (0, 0))

variable {View : Type}

def machine (view : Memory → View) (p : Roots Executable) :
    Trace.Machine Cursor (Event View) (Status × View)
  | .ready m [] => .stop (.returned, view m)
  | .ready m (i :: rest) =>
    let t := i.drive m
    match select p i.request with
    | none => .stop (.invalid, view t)
    | some units => .more [] (.pending t units i rest)
  | .pending m [] req rest => .more [.completed req.request (view m)] (.ready m rest)
  | .pending m (u :: us) req rest =>
    let args := req.arguments.headD []
    if u.params.length = args.length then
      let s := preload u.width m (bindArguments u.params args)
      .more [] (.active u u.entry s us { req with arguments := req.arguments.tail } rest)
    else .stop (.invalid, view m)
  | .active u pc s us req rest =>
    let (es, ctrl) := u.runBlock pc s
    .more (es.map Event.emit) (match ctrl with
      | .go target t => .active u target t us req rest
      | .exit .returned m => .pending m us req rest
      | .exit status m => .stopped status m)
  | .stopped status m => .stop (status, view m)

abbrev SirProgram := Roots ExecutionUnit

/-- Structural control-flow obligations only. SSA dominance, address bounds
    and private region recognition remain assumptions about the lowering. -/
def successors : Terminator → List Edge
  | .jump edge => [edge]
  | .branch _ yes no => [yes, no]
  | .switch _ cases fallback => ⟨fallback, []⟩ :: cases.map (fun c => ⟨c.2, []⟩)
  | .ret | .error _ => []

def layout (u : ExecutionUnit) (pc : Nat) : Option (List Nat × Terminator) :=
  (u.blocks pc).map fun b => (b.params, b.term)

def validCFG (u : ExecutionUnit) : Prop :=
  (∃ ps term, layout u u.entry = some (ps, term)) ∧
  ∀ pc params term, layout u pc = some (params, term) →
    ∀ edge ∈ successors term, ∃ targetParams targetTerm,
      layout u edge.target = some (targetParams, targetTerm) ∧
      targetParams.map u.width = edge.args.map u.width

def ValidRoots (p : SirProgram) : Prop :=
  (∀ u ∈ p.observe, validCFG u) ∧
  ∀ event entry units, p.updates event entry = some units → ∀ u ∈ units, validCFG u

def observe (four : Bool) (view : Memory → View) (p : SirProgram)
    (m : Memory) (inputs : List Input) :=
  Trace.observe (machine view (p.map (lower four))) (.ready m inputs)

def Equivalent (four : Bool) (view : Memory → View) (p q : SirProgram) : Prop :=
  ∀ m inputs, observe four view p m inputs = observe four view q m inputs

end Optimizer.Sir.Execution
