import SirOccurrences

namespace Optimizer.Sir.Execution.Dispatching
open Optimization Projected.Runner
variable {α V : Type} {four : Bool}

abbrev Kind := Projected.Sparse.Entry
abbrev Manager := Projected.Runner.Builder

def mode : Manager → Execution.Builder.Entry
  | .fusedFF => .fusedFF
  | .fusedCombFF => .fusedCombFF
  | .fusedLate => .fusedLate
  | .fusedPost => .fusedPost
  | .combinational => .combinational
  | .evalOnly => .evalOnly
  | .applyOnly => .applyOnly
  | .process => .process
  | .function => .function

/-- Before the split paths, iteration takes the entire observation slice
    once and chains it ahead of the current batch of representatives. -/
def dispatch (manager : Manager) (index count : Nat) :=
  if Projected.Runner.compare index count then observeBuilder else manager

def distribute (manager : Manager) (count : Nat) : Nat → List α → List (α × Manager)
  | _, [] => []
  | i, x :: rest => (x,dispatch manager i count) :: distribute manager count (i+1) rest

theorem batch (manager : Manager) (i n : Nat) (units : List α) (after : n ≤ i) :
    distribute manager n i units = units.map fun x => (x,manager) := by
  induction units generalizing i with
  | nil => rfl
  | cons x xs ih =>
    have no : ¬ i < n := by omega
    simp [distribute,dispatch,runner_compare,no,ih (i+1) (by omega)]

theorem split (manager : Manager) (i : Nat) (observations units : List α) :
    distribute manager (i + observations.length) i (observations ++ units) =
      observations.map (fun x => (x,Projected.Runner.Builder.combinational)) ++ units.map (fun x => (x,manager)) := by
  induction observations generalizing i with
  | nil => exact batch manager i i units (Nat.le_refl _)
  | cons x xs ih =>
    rw [List.length_cons,List.cons_append,distribute]
    have yes : i < i + (xs.length + 1) := by omega
    have count : i + (xs.length + 1) = i + 1 + xs.length := by omega
    simp only [dispatch,runner_compare,decide_eq_true_eq,yes,↓reduceIte,runner_observeBuilder,
      List.map_cons,List.cons_append]
    rw [count,ih]

theorem initial (observations unified comb : List α) :
    distribute transitionBuilder observations.length 0 (observations ++ unified) ++
      distribute inputBuilder 0 0 comb =
      (observations.map (fun x => (x,Projected.Runner.Builder.combinational)) ++
        unified.map (fun x => (x,Projected.Runner.Builder.fusedFF))) ++ comb.map (fun x => (x,Projected.Runner.Builder.fusedCombFF)) := by
  have firstBatch := split transitionBuilder 0 observations unified
  rw [Nat.zero_add] at firstBatch
  rw [firstBatch,batch _ 0 0 _ (Nat.le_refl _),runner_transitionBuilder,runner_inputBuilder]
#print axioms batch
#print axioms split
#print axioms initial
end Optimizer.Sir.Execution.Dispatching

namespace Optimizer.Sir.Execution.Dispatching
open Optimization Projected.Runner
variable {α V : Type} {four : Bool}

inductive Role where
  | observe
  | event (entry : Kind)
  | process
  | function
  deriving DecidableEq

def role : Slots.Owner → Role
  | .observe => .observe
  | .update _ e => .event (Sparse.tag e)
  | .process => .process
  | .function => .function

inductive Work where
  | cached (entry : Kind) (manager : Manager)
  | complete (entry : Kind) (sink forward : Bool)
  | direct (r : Role) (manager : Manager)
  deriving DecidableEq

abbrev Gates := Gate → Bool

def fused (on : Gates) (e : Kind) (firstPasses : Manager) : List Work :=
  [.cached e firstPasses] ++
    (if op e lateEntry then [.cached e lateBuilder] else []) ++
    [.complete e (on sinking) (on forwarding),.cached e postBuilder]

def schedule (on : Gates) (functions : Bool) : List Work :=
  [.direct .observe observeBuilder] ++
    fused on first transitionBuilder ++ fused on second inputBuilder ++
    [.cached readEntry sampleBuilder,.direct (.event writeEntry) publishBuilder,
      .direct .process processBuilder] ++
    if functions then [.direct .function functionBuilder] else []

theorem order (on : Gates) (functions : Bool) :
    schedule on functions =
      [.direct .observe .combinational,
       .cached .transition .fusedFF,
       .complete .transition (on .sink) (on .forward),
       .cached .transition .fusedPost,
       .cached .fromInputs .fusedCombFF,
       .cached .fromInputs .fusedLate,
       .complete .fromInputs (on .sink) (on .forward),
       .cached .fromInputs .fusedPost,
       .cached .sample .evalOnly,
       .direct (.event .publish) .applyOnly,
       .direct .process .process] ++
      if functions then [.direct .function .function] else [] := by
  cases functions <;> rfl

def unitJob : Work → Option (Role × Manager)
  | .cached e b => some (.event e,b)
  | .direct r b => some (r,b)
  | .complete .. => none

def managers (on : Gates) (functions : Bool) (r : Role) :=
  (schedule on functions).filterMap fun w =>
    (unitJob w).bind fun (x,b) => if x = r then some (mode b) else none

theorem paths (on : Gates) (functions : Bool) :
    managers on functions .observe = [.combinational] ∧
    managers on functions (.event .transition) = [.fusedFF,.fusedPost] ∧
    managers on functions (.event .fromInputs) = [.fusedCombFF,.fusedLate,.fusedPost] ∧
    managers on functions (.event .sample) = [.evalOnly] ∧
    managers on functions (.event .publish) = [.applyOnly] ∧
    managers on functions .process = [.process] ∧
    managers on functions .function = (if functions then [.function] else []) := by
  cases functions <;> exact ⟨rfl,rfl,rfl,rfl,rfl,rfl,rfl⟩
#print axioms order
#print axioms paths
end Optimizer.Sir.Execution.Dispatching

namespace Optimizer.Sir.Execution.Dispatching
open Optimization Projected.Runner
variable {α V : Type} {four : Bool}

structure Options (s : Slots.Source) (four : Bool) where
  enabled : Bool
  flags : Projected.SirBuilder.Enabled
  on : Gates
  config : Manager → Execution.Builder.Options (Slots.Id s) four

variable (s : Slots.Source) (o : Options s four)

def jobs :=
  if Projected.Sparse.requiredOnly o.enabled then [] else schedule o.on (!s.functions.isEmpty)

def select (r : Role) (u : Slots.Id s) := decide (role u.val.owner = r)

def invoke (r : Role) (b : Manager) : Focus.Call (Slots.Id s) four :=
  (select s r,o.config b,o.flags,mode b)

/-- Direct execution of the per-unit jobs. Each event occurrence gets
    its own run. Cache reuse and whole-event edits are separate operations
    in the complete schedule. -/
def calls := (jobs s o).filterMap fun w => (unitJob w).map fun (r,b) => invoke s o r b

theorem disabled (off : o.enabled = false) : calls s o = [] := by
  simp [calls,jobs,Projected.Sparse.sparse_disabled,off]

theorem selected (r : Role) (b : Manager) (x : Slots.Id s) :
    (invoke s o r b).1 x = true ↔ role x.val.owner = r := by
  simp [invoke,select]

theorem local_only (i : Slots.Interface s) (r : Role) (b : Manager) (x : Slots.Id s)
    (elsewhere : role x.val.owner ≠ r) (p : Optimization.Program (Slots.Id s)) :
    (Focus.pipeline (s.context i) [invoke s o r b] p).units x = p.units x := by
  apply Focus.unselected
  simp [invoke,select,elsewhere]

theorem unit_passes (i : Slots.Interface s) (roots : Roots (Slots.Id s)) :
    Execution.Builder.Preserves (Slots.replay (s.context i) roots) four
      s.original (s.output i (calls s o)) :=
  Slots.all_roots s i _ _

theorem all_inputs (l : Sparse.Layout) (ok : Sparse.EventOk l s.event.roots)
    (i : Slots.Interface (s.prepare l)) (cfg : Options (s.prepare l) four)
    (view : List (Nat → Cell) → V) (m : Memory) (inputs : List Input) :
    let r := s.prepare l
    let c := r.context i
    Sparse.before l four (c.view view) s.event.roots m inputs =
      observe four (c.view view) (c.program (r.output i (calls r cfg)).units) m inputs :=
  Slots.all_inputs s l ok i _ view m inputs
#print axioms disabled
#print axioms selected
#print axioms local_only
#print axioms unit_passes
#print axioms all_inputs
end Optimizer.Sir.Execution.Dispatching
