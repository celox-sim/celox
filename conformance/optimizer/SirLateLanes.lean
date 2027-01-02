import SirFocus

namespace Optimizer.Sir.Execution.Postprocess
open Projected.Late.Lanes
variable {α : Type} {four : Bool}

abbrev Enabled := Switch → Bool

inductive Step where
  | loop | scatter | indexed | sink | dispatch | branch | repair | compress | gvn | simplify
  deriving DecidableEq

structure Switches where
  loop : Switch
  scatter : Switch
  indexed : Switch
  sink : Switch
  dispatch : Switch
  branch : Switch
  gvn : Switch
  simplify : Switch

def lanes : Switches :=
  ⟨loopKey,scatterKey,indexedKey,sinkKey,dispatchKey,branchKey,gvnKey,simplifyKey⟩

def order : List Step :=
  [.loop,.scatter,.indexed,.sink,.dispatch,.branch,.repair,.compress,.gvn,.simplify]

def key (s : Switches) : Step → Switch
  | .loop => s.loop
  | .scatter => s.scatter
  | .indexed => s.indexed
  | .sink => s.sink
  | .dispatch => s.dispatch
  | .branch | .repair | .compress => s.branch
  | .gvn => s.gvn
  | .simplify => s.simplify

def choose (s : Switches) (enabled : Enabled) : List Step :=
  order.filter fun step => enabled (key s step)

def expected : Step → Switch
  | .loop => .loop
  | .scatter => .scatter
  | .indexed => .indexed
  | .sink => .sink
  | .dispatch => .dispatch
  | .branch | .repair | .compress => .branch
  | .gvn => .gvn
  | .simplify => .simplify

theorem once : order.Nodup := by decide

theorem included (x : Step) : x ∈ order := by cases x <;> decide

theorem switches (x : Step) : key lanes x = expected x := by cases x <;> rfl

theorem selects (enabled : Enabled) (x : Step) :
    x ∈ choose lanes enabled ↔ enabled (expected x) := by
  simp [choose,included,switches]

theorem ordered (s : Switches) (enabled : Enabled) :
    (choose s enabled).Sublist order ∧ (choose s enabled).Nodup :=
  ⟨List.filter_sublist,once.filter _⟩

theorem all_selected : choose lanes (fun _ => true) = order := by rfl

theorem branch_group (enabled : Enabled) :
    .repair ∈ choose lanes enabled ↔ .branch ∈ choose lanes enabled := by
  simp [selects,expected]

theorem compress_group (enabled : Enabled) :
    .compress ∈ choose lanes enabled ↔ .branch ∈ choose lanes enabled := by
  simp [selects,expected]
#print axioms once
#print axioms included
#print axioms switches
#print axioms selects
#print axioms ordered
#print axioms all_selected
#print axioms branch_group
#print axioms compress_group
end Optimizer.Sir.Execution.Postprocess

namespace Optimizer.Sir.Execution.Postprocess
open Projected.Late.Lanes
variable {α : Type} {four : Bool}

structure Visit (α : Type) where
  owner : α
  step : Step
  deriving DecidableEq

def observeLane (enabled : Enabled) (owner : α) :=
  (choose lanes enabled).map (Visit.mk owner)

def parallel (enabled : Enabled) (observers : Option (List α)) : List (Visit α) :=
  if bypass (observers.map List.isEmpty) then []
  else (observers.getD []).flatMap (observeLane enabled)

theorem parallel_eq (enabled : Enabled) (observers : Option (List α)) :
    parallel enabled observers = (observers.getD []).flatMap (observeLane enabled) := by
  cases observers with
  | none => rfl
  | some xs => cases xs <;> rfl

theorem no_work (enabled : Enabled) :
    parallel (α:=α) enabled none = [] ∧ parallel (α:=α) enabled (some []) = [] := ⟨rfl,rfl⟩

theorem exactly {enabled : Enabled} {observers : Option (List α)} {x : Visit α} :
    x ∈ parallel enabled observers ↔
      x.owner ∈ observers.getD [] ∧ enabled (expected x.step) := by
  cases x
  simp [parallel_eq,observeLane,selects]

theorem occurrence (enabled : Enabled) (owner : α) (before after : List α) :
    parallel enabled (some (before ++ owner::after)) =
      parallel enabled (some before) ++
        (observeLane enabled owner ++ parallel enabled (some after)) := by
  simp [parallel_eq]

theorem unique {enabled : Enabled} {xs : List α} (ids : xs.Nodup) :
    (parallel enabled (some xs)).Nodup := by
  induction xs with
  | nil => exact List.nodup_nil
  | cons a xs ih =>
    obtain ⟨fresh,rest⟩ := List.nodup_cons.mp ids
    rw [show parallel enabled (some (a::xs)) =
      observeLane enabled a ++ parallel enabled (some xs) from occurrence enabled a [] xs]
    apply List.nodup_append.mpr
    refine ⟨(ordered lanes enabled).2.map (Visit.mk a) (by intro i j neq eq; exact neq (congrArg Visit.step eq)),ih rest,?_⟩
    intro v m y member eq
    obtain ⟨i,_,rfl⟩ := List.mem_map.mp m
    subst y
    exact fresh (exactly.mp member).1

def startId (u : FiniteUnit) := u.keys.max?.getD watermark

theorem at_start {u : FiniteUnit} {pc b} (h : u.code.blocks pc = some b) : pc ≤ startId u := by
  have m := u.covers _ _ h
  unfold startId
  cases eq : u.keys.max? with
  | none => exact False.elim (List.ne_nil_of_mem m (List.max?_eq_none_iff.mp eq))
  | some r => exact (List.max?_eq_some_iff.mp eq).2 _ m

/-- The stage after branch conversion must inspect the current unit.
    The decision need not be the same as for the previous stage. -/
def allowed (x : Step) (handles calls : Bool) :=
  match x with
  | .branch => branchAllowed handles calls
  | .repair => repairAllowed handles calls
  | _ => handles || !calls

theorem call_check (x : Step) (handles calls : Bool) :
    allowed x handles calls = (handles || !calls) := by cases x <;> rfl

theorem separate : allowed .branch false false ∧ allowed .repair false true = false := by decide
#print axioms parallel_eq
#print axioms no_work
#print axioms exactly
#print axioms occurrence
#print axioms unique
#print axioms at_start
#print axioms call_check
#print axioms separate
end Optimizer.Sir.Execution.Postprocess

namespace Optimizer.Sir.Execution.Postprocess
open Projected.Late.Lanes
variable {α : Type} {four : Bool}

open Optimization
variable [DecidableEq α]

/-- The vocabulary here contains only previously verified builder
    operations. A callback can choose opportunities on the current unit.
    It cannot supply the result of the rewrite or assume its correctness. -/
structure Controller (α : Type) (four : Bool) where
  handles : Step → Bool
  calls : FiniteUnit → Bool
  expand : Step → α → Nat → List (Builder.Op α four)

def admits (o : Controller α four) (v : Visit α) (p : Optimization.Program α) :=
  allowed v.step (o.handles v.step) (o.calls (p.units v.owner))

def visit (c : Context α) (o : Controller α four) (marks : α → Nat)
    (p : Optimization.Program α) (v : Visit α) : Optimization.Program α :=
  if admits o v p then
    Focus.run c (fun a => decide (a = v.owner)) (o.expand v.step v.owner (marks v.owner)) p
  else p

def execute (c : Context α) (o : Controller α four) (marks : α → Nat)
    (p : Optimization.Program α) (xs : List (Visit α)) := xs.foldl (visit c o marks) p

variable (c : Context α) (o : Controller α four) (marks : α → Nat)

theorem visit_one (v : Visit α) (p : Optimization.Program α) :
    Builder.Preserves c four p (visit c o marks p v) := by
  unfold visit
  split
  · exact Focus.run_sound c _ _ _
  · exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩

theorem elsewhere (v : Visit α) (p : Optimization.Program α) {a : α} (off : a ≠ v.owner) :
    (visit c o marks p v).units a = p.units a := by
  unfold visit
  split
  · exact Focus.run_off c _ a (by simpa) _ _
  · rfl

theorem sequence (xs : List (Visit α)) (p : Optimization.Program α) :
    Builder.Preserves c four p (execute c o marks p xs) := by
  induction xs generalizing p with
  | nil => exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩
  | cons x xs ih => exact (visit_one c o marks x p).trans (ih _)

theorem untouched {xs : List (Visit α)} (p : Optimization.Program α) {a : α}
    (off : ∀ v ∈ xs, a ≠ v.owner) : (execute c o marks p xs).units a = p.units a := by
  induction xs generalizing p with
  | nil => rfl
  | cons x xs ih =>
    exact (ih (visit c o marks p x) (fun v m => off _ (List.mem_cons_of_mem _ m))).trans
      (elsewhere c o marks x p (off _ List.mem_cons_self))
#print axioms visit_one
#print axioms elsewhere
#print axioms sequence
#print axioms untouched
end Optimizer.Sir.Execution.Postprocess

namespace Optimizer.Sir.Execution.Postprocess
open Projected.Late.Lanes
variable {α : Type} {four : Bool}

open Optimization
variable [DecidableEq α]

def snapshot (p : Optimization.Program α) (a : α) := startId (p.units a)

def perLane (c : Context α) (o : Controller α four) (e : Enabled)
    (p : Optimization.Program α) (xs : List α) :=
  xs.foldl (fun q a => execute c o (snapshot q) q (observeLane e a)) p

variable (c : Context α) (o : Controller α four) (e : Enabled)

theorem same_marks (p : Optimization.Program α) {m n : α → Nat} {xs : List (Visit α)}
    (agree : ∀ v ∈ xs, m v.owner = n v.owner) :
    execute c o m p xs = execute c o n p xs := by
  induction xs generalizing p with
  | nil => rfl
  | cons x xs ih =>
    have one : visit c o m p x = visit c o n p x := by
      simp only [visit,agree x List.mem_cons_self]
    rw [execute,List.foldl_cons,one]
    exact ih _ (fun v seen => agree v (List.mem_cons_of_mem _ seen))

theorem lane_only (p : Optimization.Program α) (a : α) (m : α → Nat)
    {b : α} (neq : b ≠ a) :
    (execute c o m p (observeLane e a)).units b = p.units b := by
  apply untouched
  intro x mem
  obtain ⟨step,_,rfl⟩ := List.mem_map.mp mem
  exact neq

/-- Reading the watermark at the top of each loop iteration agrees
    with a snapshot taken before the loop, even when earlier observer
    rewrites have introduced fresh blocks. -/
theorem per_lane (p : Optimization.Program α) (xs : List α) (ids : xs.Nodup)
    (m : α → Nat) (h : ∀ a ∈ xs, snapshot p a = m a) :
    perLane c o e p xs = execute c o m p (parallel e (some xs)) := by
  induction xs generalizing p with
  | nil => rfl
  | cons a xs ih =>
    obtain ⟨fresh,rest⟩ := List.nodup_cons.mp ids
    have eq : execute c o (snapshot p) p (observeLane e a) =
        execute c o m p (observeLane e a) := by
      apply same_marks
      intro v seen
      obtain ⟨x,_,rfl⟩ := List.mem_map.mp seen
      exact h a List.mem_cons_self
    rw [show parallel e (some (a::xs)) =
      observeLane e a ++ parallel e (some xs) from occurrence e a [] xs,
      execute,List.foldl_append,perLane,List.foldl_cons,eq]
    apply ih _ rest
    intro b mem
    have other : b ≠ a := fun id => fresh (id ▸ mem)
    rw [snapshot,lane_only c o e p a m other]
    exact h b (List.mem_cons_of_mem _ mem)

theorem all_inputs (p : Optimization.Program α) (units : Option (List α)) :
    Builder.Preserves c four p (execute c o (snapshot p) p (parallel e units)) :=
  sequence c o _ _ _

theorem observers (p : Optimization.Program α) (xs : List α) (ids : xs.Nodup) :
    Builder.Preserves c four p (perLane c o e p xs) := by
  rw [per_lane c o e p xs ids (snapshot p) (fun _ _ => rfl)]
  exact all_inputs c o e p _
#print axioms same_marks
#print axioms lane_only
#print axioms per_lane
#print axioms all_inputs
#print axioms observers
end Optimizer.Sir.Execution.Postprocess
