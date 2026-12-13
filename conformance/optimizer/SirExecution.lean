import SirPipeline
import SirTrace

/- Sequential SIR execution units. Addresses identify distinct objects,
   including the storage region. Bit offsets are relative to the object.
   Memory operations here are ordinary contiguous, trigger-free accesses. -/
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

structure RuntimeEvent where
  site : Nat
  args : List Value

variable {width : Nat → Nat}

def read (s : Frame width) (addr bit : Nat) : Bool :=
  (s.world addr bit).payload

abbrev Local (width : Nat → Nat) := Inst (read (width := width)) RuntimeEvent

def pack (w : Nat) (f : Nat → Bool) : BitVec w :=
  (BitVec.ofBoolListLE (List.ofFn (fun i : Fin w => f i.val))).setWidth w

def load (m : Memory) (addr offset bits : Nat) : Word bits :=
  ⟨pack bits (fun i => (m addr (offset + i)).payload),
   pack bits (fun i => (m addr (offset + i)).mask)⟩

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

theorem load_store (m : Memory) (addr offset : Nat) {w : Nat} (x : Word w) :
    load (store m addr offset w (unpack x)) addr offset w = x := by
  cases x with
  | mk payload mask =>
    simp only [load, Word.mk.injEq]
    constructor <;> ext i hi <;> rw [← BitVec.getLsbD_eq_getElem hi, pack_bit hi] <;>
      simp [store, unpack, hi]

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

inductive Instruction (width : Nat → Nat) where
  | localOp (i : Local width)
  | normalizeConditional (dst cond : Nat)
  | imm (dst : Nat) (x : Word (width dst))
  | load (dst addr offset : Nat)
  | store (addr offset bits src : Nat) (fits : bits ≤ width src)
  | commit (src dst offset bits : Nat)
  | runtimeEvent (site : Nat) (args : List Nat)

def execute (four : Bool) (signed : Nat → Bool) (i : Instruction width) (s : Frame width) :
    List RuntimeEvent × Frame width :=
  match i with
  | .localOp op =>
    let (es, t) := step signed id (extraStep four id) op s
    (es.getD [], t)
  | .normalizeConditional dst cond =>
    let raw := s.regs dst
    ([], write id s dst (if four then normalizeConditional (s.regs cond) raw else raw))
  | .imm dst x =>
    -- SIRInstruction::Imm keeps the payload even at unknown bits.
    ([], write id s dst (if four then x else ⟨x.payload, 0⟩))
  | .load dst a k =>
    -- Load width equals register width here. The interpreter uses
    -- load_u64/set_small only for narrow two-state destinations.
    let x := load s.world a k (width dst)
    let value := if four then x else if width dst ≤ 64 then ⟨x.payload, 0⟩ else x
    ([], write id s dst value)
  | .store a k n src _ =>
    ([], { s with world := store s.world a k n (unpack (s.regs src)) })
  | .commit src dst k n =>
    ([], { s with world := store s.world dst k n (fun i => s.world src (k + i)) })
  | .runtimeEvent site args =>
    ([⟨site, args.map (fun r => ⟨width r, s.regs r⟩)⟩], s)

def body (four : Bool) (signed : Nat → Bool) :
    List (Instruction width) → Frame width → List RuntimeEvent × Frame width
  | [], s => ([], s)
  | i :: rest, s =>
    let (es, t) := execute four signed i s
    let (fs, u) := body four signed rest t
    (es ++ fs, u)

structure Edge where
  target : Nat
  args : List Nat

inductive Terminator where
  | jump (edge : Edge)
  | branch (cond : Nat) (yes no : Edge)
  | switch (selector : Nat) (cases : List (Nat × Nat)) (fallback : Nat)
  | ret
  | error (code : Int)

inductive Status where
  | returned
  | fatal (code : Int)
  | invalid
  deriving DecidableEq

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
  runBlock : Nat → Frame width → List RuntimeEvent × Control width

def lower (four : Bool) (u : ExecutionUnit) : Executable where
  width := u.width
  entry := u.entry
  runBlock pc s :=
    match u.blocks pc with
    | none => ([], .exit .invalid s.world)
    | some b =>
      let (es, t) := body four u.signed b.instructions s
      (es, finish u b.term t)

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

structure Input where
  writes : List Patch
  request : Request

def Input.drive (i : Input) (m : Memory) : Memory :=
  i.writes.foldl (fun acc p => store acc p.addr p.offset p.bits (unpack p.value)) m

inductive Event (View : Type) where
  | emit (event : RuntimeEvent)
  | completed (request : Request) (state : View)

inductive Cursor where
  | ready (m : Memory) (inputs : List Input)
  | pending (m : Memory) (units : List Executable) (request : Request) (rest : List Input)
  | active (u : Executable) (pc : Nat) (s : Frame u.width)
      (units : List Executable) (request : Request) (rest : List Input)
  | stopped (status : Status) (m : Memory)

def initial (width : Nat → Nat) (m : Memory) : Frame width :=
  ⟨(), fun _ => ⟨0, 0⟩, m⟩

variable {View : Type}

def machine (view : Memory → View) (p : Roots Executable) :
    Trace.Machine Cursor (Event View) (Status × View)
  | .ready m [] => .stop (.returned, view m)
  | .ready m (i :: rest) =>
    let t := i.drive m
    match select p i.request with
    | none => .stop (.invalid, view t)
    | some units => .more [] (.pending t units i.request rest)
  | .pending m [] req rest => .more [.completed req (view m)] (.ready m rest)
  | .pending m (u :: us) req rest =>
    .more [] (.active u u.entry (initial u.width m) us req rest)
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
  (∃ term, layout u u.entry = some ([], term)) ∧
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
