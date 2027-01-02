import SirScatterPlan
import SirSimulation

namespace Optimizer.Sir.Execution.Scatter.ControlFlow
open Projected.Scatter.Plan Projected.Scatter.Apply
variable {w : Nat → Nat} {i k top limit n : Nat} {s : Frame w}

inductive Label where
  | dynamic | suffix | test (i : Nat) | write (i : Nat)
  deriving DecidableEq

def number (top : Nat) : Label → Nat
  | .dynamic => dynamicId top
  | .suffix => suffixId top
  | .test i => decisionId top i
  | .write i => updateId top i

def decode (top pc : Nat) :=
  let j := pc - (top+3)
  if pc = top+1 then Label.dynamic
  else if pc = top+2 then Label.suffix
  else if j%2 = 0 then Label.test (j/2) else Label.write (j/2)

theorem fresh (top : Nat) (label : Label) : top < number top label := by
  cases label <;> simp only [number,dynamicId,suffixId,decisionId,updateId] <;> omega

theorem identifies (top : Nat) (label : Label) : decode top (number top label) = label := by
  cases label <;> simp [decode,number,dynamicId,suffixId,decisionId,updateId] <;>
    (repeat' split) <;> first | omega | (congr 1; omega)

theorem distinct (top : Nat) {a b : Label} (eq : number top a = number top b) : a = b := by
  rw [← identifies top a,eq,identifies]

def fits (n : Nat) : Label → Prop
  | .dynamic | .suffix => True
  | .test i | .write i => i < n

def room (top n : Nat) := !pastLimit (top + slots n) (2^32-1)

theorem bounded (enough : room top n) {label : Label} (valid : fits n label) :
    number top label ≤ 2^32-1 := by
  simp [room,pastLimit,slots] at enough
  cases label <;> simp only [fits,number,dynamicId,suffixId,decisionId,updateId] at * <;> omega

def labels (top n : Nat) :=
  (List.range n).map (fun j => (decisionId top j,updateId top j))

def initialFallback (top n : Nat) :=
  ((labels top n).head?.map initialPair).getD (initialMiss (dynamicId top) (suffixId top))

def nextFallback (top n i : Nat) :=
  ((labels top n)[following i]?.map nextPair).getD (nextMiss (dynamicId top) (suffixId top))

def tailEntry (top n i : Nat) :=
  if i < n then number top (.test i) else number top .suffix

theorem initial_eq (top n : Nat) : initialFallback top n = tailEntry top n 0 := by
  cases n <;> simp [labels,initialFallback,tailEntry,List.range_eq_range',List.range'_succ,
    number,initialMiss,initialPair]

theorem next_eq (top n i : Nat) : nextFallback top n i = tailEntry top n (i+1) := by
  by_cases h : i+1 < n
  · simp [labels,nextFallback,following,tailEntry,h,number,nextPair]
  · simp [labels,nextFallback,following,tailEntry,h,number,nextMiss]
#print axioms fresh
#print axioms identifies
#print axioms distinct
#print axioms bounded
#print axioms initial_eq
#print axioms next_eq
end Optimizer.Sir.Execution.Scatter.ControlFlow

namespace Optimizer.Sir.Execution.Scatter.ControlFlow
open Projected.Scatter.Plan Projected.Scatter.Apply
variable {w : Nat → Nat} {i k top limit n : Nat} {s : Frame w}

abbrev Output (w : Nat → Nat) := List RuntimeEvent × Control w

/-- Values computed in the head are inlined in the expressions below.
    Decision blocks have no instructions and an update jumps directly
    to the suffix. The only state changes before the suffix are stores. -/
structure Chain (w : Nat → Nat) where
  top : Nat
  keys : List Nat
  update : Frame w → Frame w
  test : Frame w → Nat → Bool
  write : Frame w → Nat → Frame w
  finish : Frame w → Output w

namespace Chain

def run (c : Chain w) (label : Label) (s : Frame w) : Output w :=
  let dynamic := dynamicId c.top
  let suffix := suffixId c.top
  match label with
  | .dynamic => ([],.go (dynamicEnd dynamic suffix) (c.update s))
  | .suffix => c.finish s
  | .test i =>
    match c.keys[i]? with
    | none => ([],.exit .invalid s.world)
    | some k =>
      let target := if c.test s k then updateId c.top i else nextFallback c.top c.keys.length i
      ([],.go target s)
  | .write i =>
    match c.keys[i]? with
    | none => ([],.exit .invalid s.world)
    | some k => ([],.go (staticEnd dynamic suffix) (c.write s k))

def start (c : Chain w) (taken : Bool) :=
  if taken then takeDynamic (dynamicId c.top) (suffixId c.top)
  else initialFallback c.top c.keys.length

def fallback (c : Chain w) (s : Frame w) (ks : List Nat) :=
  match ks.find? (c.test s) with
  | none => s
  | some k => c.write s k

def selected (c : Chain w) (s : Frame w) (taken : Bool) :=
  if taken then c.update s else c.fallback s c.keys

variable {e : Executable} {c : Chain e.width} {state : Frame e.width}

def Installed (e : Executable) (c : Chain e.width) :=
  ∀ label, fits c.keys.length label → ∀ s, e.runBlock (number c.top label) s = c.run label s

def Runs (e : Executable) (pc : Nat) (s : Frame e.width) (out : Output e.width) :=
  RunBlocks e pc s out.1 out.2

theorem suffix (placed : Installed e c) (s : Frame e.width) :
    Runs e (number c.top .suffix) s (c.finish s) :=
  .last (placed .suffix trivial s)

theorem tail (placed : Installed e c) (s : Frame e.width) {ks : List Nat} {i : Nat}
    (rest : c.keys.drop i = ks) :
    Runs e (tailEntry c.top c.keys.length i) s (c.finish (c.fallback s ks)) := by
  induction ks generalizing i with
  | nil =>
    have endOfKeys : c.keys.length ≤ i := by
      have eq := congrArg List.length rest
      simp only [List.length_drop,List.length_nil] at eq
      omega
    rw [tailEntry,if_neg (Nat.not_lt.mpr endOfKeys)]
    exact suffix placed _
  | cons k ks ih =>
    have hit : c.keys[i]? = some k := by rw [← List.head?_drop,rest]; rfl
    have valid := (List.getElem?_eq_some_iff.mp hit).choose
    have decision := placed (.test i) valid s
    rw [tailEntry,if_pos valid]
    simp only [run,hit,next_eq] at decision
    by_cases yes : c.test s k = true
    · simp only [fallback,List.find?_cons,yes]
      simp only [yes,↓reduceIte] at decision
      have write := placed (.write i) valid s
      simp only [run,hit,staticEnd] at write
      exact .cons decision (.cons write (suffix placed _))
    · simp only [fallback,List.find?_cons,yes]
      simp only [yes] at decision
      have next : c.keys.drop (i+1) = ks := by rw [← List.drop_drop,rest]; rfl
      exact .cons decision (ih next)

theorem dispatch (placed : Installed e c) (s : Frame e.width) (taken : Bool) :
    Runs e (c.start taken) s (c.finish (c.selected s taken)) := by
  cases taken
  · rw [start,if_neg (by decide),initial_eq]
    exact tail placed s (List.drop_zero)
  · exact .cons (placed .dynamic trivial s) (suffix placed _)

end Chain
open Chain
#print axioms suffix
#print axioms tail
#print axioms dispatch
end Optimizer.Sir.Execution.Scatter.ControlFlow

namespace Optimizer.Sir.Execution.Scatter.ControlFlow
open Projected.Scatter.Plan Projected.Scatter.Apply
variable {w : Nat → Nat} {i k top limit n : Nat} {s : Frame w}

open Recognize Projected.Scatter.Build Index

def gate (p : Plan) (s : Frame w) :=
  p.ladder.first.gate.map (fun d => (s.regs d).payload != 0)

def input (p : Plan) (s : Frame w) :=
  (s.regs p.ladder.first.test.selector).payload

def guard (p : Plan) (s : Frame w) :=
  condition (gate p s) p.ladder.first.test.literal p.partition.upper
    (2^w p.ladder.first.test.selector-1) (input p s).toNat

def conditional (p : Plan) (w : Nat → Nat) : Bool :=
  p.ladder.first.gate.isSome || p.ladder.first.test.literal != 0 ||
    p.partition.upper != 2^w p.ladder.first.test.selector-1

theorem branch_eq (p : Plan) (s : Frame w) :
    branch (guard p s) = conditional p w := by
  apply Bool.eq_iff_iff.mpr
  rw [← Bool.not_eq_false,← Bool.not_eq_false (b := conditional p w)]
  simp only [guard,branch_iff (r := p.partition)]
  simp [gate,conditional]

def base (p : Plan) (s : Frame w) :=
  let n := p.ladder.laneWidth*p.ladder.count
  let src := p.ladder.first.base
  let data := Group.baseCopy n src.2 (s.regs src.1)
  {s with world := Group.write p.stores.targets s.world p.stores.region.start n (unpack data)}

def prepareIndex (p : Plan) (s : Frame w) :=
  prepare p.stores.region.start p.ladder.laneWidth p.ladder.first.test.literal (widen (input p s))
    (p.stores.targets.map Group.Destination.shape)

def edit (p : Plan) (s : Frame w) (f : Shape → Option Nat) :=
  let value := Alu.trim p.ladder.laneWidth (s.regs p.ladder.first.value)
  {s with world := Group.edits p.stores.targets s.world f value}

def fixed (p : Plan) (k : Nat) : Shape → Option Nat :=
  fun _ => some (staticBit p.stores.region.start p.ladder.laneWidth p.ladder.first.test.literal k)

def make (p : Plan) (top : Nat) (finish : Frame w → Output w) : Chain w where
  top := top
  keys := p.partition.peeled
  update s := edit p s (prepareIndex p s).at?
  test s := peeledTest (gate p s) (input p s).toNat
  write s k := edit p s (fixed p k)
  finish := finish

def dispatchValue (p : Plan) (s : Frame w) := !branch (guard p s) || enabled (guard p s)

theorem edited (p : Plan) (s : Frame w) (top : Nat) (finish : Frame w → Output w) :
    (make p top finish).selected (base p s) (dispatchValue p s) =
      {s with world := p.effect s} := by
  let h := dispatchValue p s
  let found := p.partition.peeled.find? (peeledTest (gate p s) (input p s).toNat)
  have path (shape : Shape) :
      generated (gate p s) p.ladder.first.test.literal (2^w p.ladder.first.test.selector-1)
        p.stores.region.start p.ladder.laneWidth p.partition (input p s)
        (p.stores.targets.map Group.Destination.shape) shape =
      if h then (prepareIndex p s).at? shape
      else match found with
        | some k => fixed p k shape
        | none => none := by
    unfold generated Index.choose
    dsimp only
    unfold h dispatchValue guard found
    cases condition (gate p s) p.ladder.first.test.literal p.partition.upper
      (2^w p.ladder.first.test.selector-1) (input p s).toNat with
    | none => rfl
    | some b =>
      cases b <;> cases p.partition.peeled.find? (peeledTest (gate p s) (input p s).toNat) <;> rfl
  change (if h then edit p (base p s) (prepareIndex p s).at? else
      (match (generalizing := false) found with
      | none => base p s
      | some k => edit p (base p s) (fixed p k))) =
    edit p (base p s) (generated (gate p s) p.ladder.first.test.literal
      (2^w p.ladder.first.test.selector-1) p.stores.region.start p.ladder.laneWidth
      p.partition (input p s) (p.stores.targets.map Group.Destination.shape))
  rw [funext path]
  cases h <;> cases found <;> try rfl
  simp only [edit,Bool.false_eq_true,↓reduceIte]
  rw [Group.edits_same (atBit := none) (fun _ _ => rfl)]
  rfl
#print axioms branch_eq
#print axioms edited
end Optimizer.Sir.Execution.Scatter.ControlFlow

namespace Optimizer.Sir.Execution.Scatter.ControlFlow
open Projected.Scatter.Plan Projected.Scatter.Apply
variable {w : Nat → Nat} {i k top limit n : Nat} {s : Frame w}

open Recognize Projected.Scatter.Build Index

/-- Even if the plan and block allocation are supplied separately,
    the installer rejects mismatched shape before touching the unit. -/
def aligned (condition : Bool) (allocated : Option Nat) (n : Nat) :=
  match condition, allocated with
  | true, some count => !(badCount count n || noBranch true && present (n == 0))
  | false, none => !(noBranch false && present (n == 0))
  | _,_ => false

theorem aligned_iff {condition : Bool} {allocated : Option Nat} :
    aligned condition allocated n = true ↔
      (condition = true ∧ allocated = some n) ∨ (condition = false ∧ allocated = none ∧ n = 0) := by
  cases condition <;> cases allocated <;> simp [aligned,badCount,noBranch,present]

variable {u : FiniteUnit} {l : Typed.Layout u false} {p : Plan}

theorem no_tail (dim : Dimensions l p.stores p.ladder)
    (pos : 0 < p.ladder.laneWidth)
    (ok : plan? limit (2^u.code.width p.ladder.first.test.selector-1)
      p.ladder.first.test.literal p.stores.region.start p.ladder.laneWidth p.ladder.count =
        some p.partition)
    (straight : conditional p u.code.width = false) : p.partition.peeled = [] := by
  obtain ⟨_,accepted⟩ := plan_accepted pos ok
  simp [conditional] at straight
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro key mem
  obtain ⟨j,lt,eq⟩ := accepted.exact_keys.mp (.inr mem)
  have bound := dim.fits
  apply accepted.disjoint mem
  unfold window
  omega

def allocation (p : Plan) (w : Nat → Nat) (top : Nat) :=
  if conditional p w then some (labels top p.partition.peeled.length).length else none

theorem allocation_ok (dim : Dimensions l p.stores p.ladder)
    (pos : 0 < p.ladder.laneWidth)
    (ok : plan? limit (2^u.code.width p.ladder.first.test.selector-1)
      p.ladder.first.test.literal p.stores.region.start p.ladder.laneWidth p.ladder.count =
        some p.partition) :
    aligned (conditional p u.code.width) (allocation p u.code.width top)
      p.partition.peeled.length = true := by
  rw [aligned_iff]
  cases h : conditional p u.code.width
  · exact Or.inr ⟨rfl,by simp [allocation,h],by rw [no_tail dim pos ok h]; rfl⟩
  · exact Or.inl ⟨rfl,by simp [allocation,h,labels]⟩

theorem inline (p : Plan) (s : Frame w) (plain : conditional p w = false)
    (top : Nat) (finish : Frame w → Output w) :
    (make p top finish).update (base p s) = {s with world := p.effect s} := by
  have eq := edited p s top finish
  rwa [dispatchValue,branch_eq,plain] at eq

theorem execute_chain {e : Executable} (p : Plan) (s : Frame e.width)
    {finish : Frame e.width → Output e.width}
    (placed : Chain.Installed e (make p top finish)) (branched : conditional p e.width = true) :
    Chain.Runs e ((make p top finish).start (enabled (guard p s))) (base p s)
      (finish {s with world := p.effect s}) := by
  have eq := edited p s top finish
  have route : dispatchValue p s = enabled (guard p s) := by simp [dispatchValue,branch_eq,branched]
  rw [route] at eq
  rw [← eq]
  exact Chain.dispatch placed _ _
#print axioms aligned_iff
#print axioms no_tail
#print axioms allocation_ok
#print axioms inline
#print axioms execute_chain
end Optimizer.Sir.Execution.Scatter.ControlFlow
