import SirLaneRunner

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Projected.Lanes.Window Dispatching
variable {α β : Type} {four : Bool}

/-- Failure flags in vector order, independently for evaluation and
    application. The two endpoints are delegated to the local merged pass. -/
def selected (es ps : List Bool) (i : Nat) : Bool :=
  if wrongLength es.length ps.length || emptyRange (beginAt es) (endAt ps)
    then false else decide (beginAt es ≤ i ∧ i < endAt ps)

theorem no_last (xs : List Bool) : last? xs = none ↔ true ∉ xs := by
  induction xs with
  | nil => simp [last?]
  | cons x xs ih =>
    cases h : last? xs <;> cases x <;> simp_all [last?]

theorem suffix (xs : List Bool) (i : Nat) :
    beginAt xs ≤ i ↔ true ∉ xs.drop (i+1) := by
  induction xs generalizing i with
  | nil => simp [beginAt,last?]
  | cons x xs ih =>
    cases i with
    | zero =>
      rw [List.drop_succ_cons,List.drop_zero,← no_last]
      cases h : last? xs <;> cases x <;> simp [beginAt,last?,h]
    | succ i =>
      rw [List.drop_succ_cons,← ih]
      cases h : last? xs <;> cases x <;> simp [beginAt,last?,h]

theorem end_cons (x : Bool) (xs : List Bool) :
    endAt (x :: xs) = if x then 1 else endAt xs + 1 := by
  cases x <;> cases h : first? xs <;> simp [endAt,firstIndex,first?,includeIndex,h]

theorem prior (xs : List Bool) (i : Nat) :
    i < endAt xs ↔ i < xs.length ∧ true ∉ xs.take i := by
  induction xs generalizing i with
  | nil => simp [endAt,firstIndex,first?]
  | cons x xs ih =>
    rw [end_cons]
    cases i <;> cases x <;> simp [ih]

/-- Exact half-open range, including the unequal-length and empty cases. -/
theorem range_iff (es ps : List Bool) (i : Nat) :
    selected es ps i ↔ es.length = ps.length ∧ i < ps.length ∧
      true ∉ es.drop (i+1) ∧ true ∉ ps.take i := by
  have a := suffix es i
  have b := prior ps i
  simp only [selected,wrongLength,emptyRange,bne_iff_ne, Bool.or_eq_true,decide_eq_true_eq]
  constructor
  · split
    · simp
    · rename_i h
      intro enabled
      obtain ⟨lo,hi⟩ := of_decide_eq_true enabled
      obtain ⟨small,safe⟩ := b.mp hi
      exact ⟨by omega,small,a.mp lo,safe⟩
  · rintro ⟨same,small,after,before⟩
    have lo := a.mpr after
    have hi := b.mpr ⟨small,before⟩
    split
    · omega
    · exact decide_eq_true ⟨lo,hi⟩

theorem bounded (xs : List Bool) : endAt xs ≤ xs.length := by
  apply Nat.le_of_not_gt
  intro h
  exact Nat.lt_irrefl _ ((prior xs _).mp h).1
#print axioms no_last
#print axioms suffix
#print axioms end_cons
#print axioms prior
#print axioms range_iff
#print axioms bounded
end Optimizer.Sir.Execution.Parallel

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Projected.Lanes.Window Dispatching
variable {α β : Type} {four : Bool}

open Projected.Lanes.Effects
variable {w : Nat → Nat}

/-- Call summaries and capture codes accompany the evaluator in the typed instruction model.
    Soundness is required only of a negative summary, on actual invocations. -/
structure Calls (w : Nat → Nat) where
  info : Instruction w → Site
  total : ∀ d args (f : Bool → Memory → List Value → Response w d),
    mayFail (info (.effect d args f)) = false →
    ∀ four (s : Frame w), (f four s.world (operands s args)).status = none

structure Annotated where
  unit : FiniteUnit
  calls : Calls unit.code.width

def earlyExit : Terminator → Bool
  | .error _ => errorExit true false
  | .ret => errorExit false true
  | _ => errorExit false false

variable (calls : Calls w)

def failure (i : Instruction w) : Bool := mayFail (calls.info i)

def canStop (b : Block w) :=
  earlyExit b.term || failedCall (b.instructions.map (failure calls))

def canFail (a : Annotated) : Bool :=
  (a.unit.rows fun _ b => [canStop a.calls b]).any id

theorem call_iff (c : Call) :
    mayFail (.call c) ↔ c.may_fail = true ∨ c.kernel = true := by
  simp [mayFail]

theorem capture_iff (code : Option Int) :
    mayFail (.capture code) ↔ ∃ n, code = some n := by
  cases code <;> simp [mayFail]

theorem no_exit (xs : List (Instruction w)) (sign : Nat → Bool)
    (clear : failedCall (xs.map (failure calls)) = false) (s : Frame w) :
    (body four sign xs s).2.2 = none := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    simp only [failedCall,List.map_cons,List.any_cons,id_eq,Bool.or_eq_false_iff] at clear
    have continued : (execute four sign i s).2.2 = none := by
      cases i with
      | effect dst args f =>
        have h := calls.total dst args f clear.1 four s
        cases dst <;> exact h
      | _ => rfl
    cases run : execute four sign i s with
    | mk es q =>
      rcases q with ⟨t,res⟩
      have eq : res = none := by rw [run] at continued; exact continued
      subst res
      simp only [body,run]
      exact ih clear.2 t

theorem block_clear (a : Annotated) (safe : canFail a = false)
    {pc b} (hit : a.unit.code.blocks pc = some b) :
    earlyExit b.term = false ∧ failedCall (b.instructions.map (failure a.calls)) = false := by
  apply Bool.or_eq_false_iff.mp
  change canStop a.calls b = false
  exact Bool.eq_false_iff.mpr fun h => Bool.false_ne_true
    (safe.symm.trans (List.any_eq_true.mpr ⟨_,FiniteUnit.rows_subset hit
      (fun _ block => [canStop a.calls block]) List.mem_cons_self,h⟩))
#print axioms call_iff
#print axioms capture_iff
#print axioms no_exit
#print axioms block_clear
end Optimizer.Sir.Execution.Parallel

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Projected.Lanes.Window Dispatching
variable {α β : Type} {four : Bool}

variable (u : FiniteUnit) (a : Annotated)

def validNext {w : Nat → Nat} (blocks : Nat → Option (Block w)) : Control w → Prop
  | .exit status _ => status = .returned
  | .go pc _ => ∃ b, blocks pc = some b

theorem finish_ok {pc b} (hit : u.code.blocks pc = some b)
    (s : Frame u.code.width) (safe : earlyExit b.term = false) :
    validNext u.code.blocks (finish u.code b.term s) := by
  unfold finish
  cases h : choose b.term s with
  | inl e =>
    obtain ⟨dst,found,fit⟩ := FiniteUnit.target_block hit (choose_mem h)
    have refl : Visibility.Agree (fun _ _ => True) s s := ⟨rfl,fun _ _ _ => rfl⟩
    obtain ⟨t,_,pass,_⟩ := Visibility.transfer_eq fit refl refl
    simp only [found,Option.bind_some,pass]
    exact ⟨dst,found⟩
  | inr status =>
    suffices status = .returned from this
    cases ht : b.term <;> rw [ht] at h safe <;> cases h
    · rfl
    · contradiction

abbrev run (four : Bool) := lower four a.unit.code

theorem no_failure (safe : canFail a = false) {pc : Nat}
    (live : ∃ b, a.unit.code.blocks pc = some b) (s : Frame a.unit.code.width) :
    validNext a.unit.code.blocks ((run a four).runBlock pc s).2 := by
  obtain ⟨b,hit⟩ := live
  obtain ⟨ok,clear⟩ := block_clear a safe hit
  have h := no_exit (four := four) a.calls _ a.unit.code.signed clear s
  simp only [lower,hit]
  cases he : body four a.unit.code.signed b.instructions s with
  | mk events pair =>
    rcases pair with ⟨t,status⟩
    have done : status = none := by rw [he] at h; exact h
    subst status
    exact finish_ok _ hit t ok

/-- Paths may revisit blocks. There is no termination premise. -/
inductive Route (a : Annotated) (four : Bool) :
    Nat → Frame a.unit.code.width → Prop where
  | start (s) : Route a four a.unit.code.entry s
  | step {pc s q t} : Route a four pc s →
      ((run a four).runBlock pc s).2 = .go q t → Route a four q t

theorem continues (safe : canFail a = false) {pc s} (path : Route a four pc s) :
    validNext a.unit.code.blocks ((run a four).runBlock pc s).2 := by
  apply no_failure _ safe
  induction path with
  | start => exact a.unit.entry_block
  | @step _ v _ _ _ go ih =>
    have h := no_failure (four := four) a safe ih v
    rw [go] at h
    exact h
#print axioms finish_ok
#print axioms no_failure
#print axioms continues
end Optimizer.Sir.Execution.Parallel

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Projected.Lanes.Window Dispatching
variable {α β : Type} {four : Bool}

variable (k : Kernel Annotated) (i : Nat)

def between (k : Kernel α) (i : Nat) :=
  k.evaluations.drop (i+1) ++ k.applications.take i

def laneFails (l : Lane Annotated) := canFail l.unit

def inWindow := selected (k.evaluations.map laneFails) (k.applications.map laneFails) i

theorem inWindow_iff :
    inWindow k i ↔ k.evaluations.length = k.applications.length ∧
      i < k.applications.length ∧ ∀ l ∈ between k i, canFail l.unit = false := by
  rw [inWindow,range_iff]
  simp only [List.length_map,← List.map_drop,← List.map_take,between,List.mem_append,
    List.mem_map,not_exists,not_and,laneFails,Bool.not_eq_true,or_imp,forall_and]

theorem between_exit {l : Lane Annotated} (chosen : inWindow k i) (inside : l ∈ between k i)
    {pc s} (path : Route l.unit four pc s) {status m}
    (stop : ((run l.unit four).runBlock pc s).2 = .exit status m) :
    status = .returned := by
  have clear := ((inWindow_iff k i).mp chosen).2.2 l inside
  have h := continues l.unit clear path
  rw [stop] at h
  exact h

/-- Exact position in the sequential kernel, independent of placement. -/
theorem decomposition (k : Kernel α) (i : Nat) {ev ap : Lane α}
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    k.units =
      k.evaluations.take i ++ ev :: (between k i ++ ap :: k.applications.drop (i+1)) := by
  have split (xs : List (Lane α)) (l : Lane α) (h : xs[i]? = some l) :
      xs.take i ++ l :: xs.drop (i+1) = xs := by
    obtain ⟨lt,eq⟩ := List.getElem?_eq_some_iff.mp h
    rw [← eq,← List.drop_eq_getElem_cons lt,List.take_append_drop]
  have e := split _ _ x
  have p := split _ _ y
  conv => lhs; unfold Kernel.units; rw [← e,← p]
  simp only [between,List.append_assoc,List.cons_append]

#guard selected [false,true] [false,false] 0 == false
#guard selected [false,false] [true,false] 1 == false
#guard selected [false,true] [false,true] 1
#guard selected [true,true] [true,true] 0 == false
#guard selected [false] [false,false] 0 == false
#guard selected [] [] 0 == false
#guard selected [true] [true] 0
#print axioms inWindow_iff
#print axioms between_exit
#print axioms decomposition
end Optimizer.Sir.Execution.Parallel
