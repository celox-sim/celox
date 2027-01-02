import SirLaneEffects

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

/-- Conditions on the source only. An inactive event can still use
    STABLE, including all bits selected by some other event. -/
structure Storage (l : Rewrite.Layout) (info : Trial.Info) (p : Range)
    (t : Kernel Annotated) : Prop where
  inactive : (∀ j, Trial.chosen l info t j (l.object p.src) = false) →
    ∀ u ∈ t.units, clear (Trial.effects info) p u
  active : ∀ j ev ap, Trial.chosen l info t j (l.object p.src) →
    t.evaluations[j]? = some ev → t.applications[j]? = some ap →
    sparseMode l info ev ap (l.object p.src) = false

def objects (l : Rewrite.Layout) (ps : List Range) := ps.map (fun p => l.object p.src)

theorem separate (fresh : o ∉ objects l ps) (D : Selection) (j : Nat) :
    restrict l ps D j o = false := by
  have no : included l ps o = false := by
    apply List.any_eq_false.mpr
    intro q m same
    exact fresh (List.mem_map.mpr ⟨q,m,(beq_iff_eq.mp same).symm⟩)
  simp [restrict,no]

theorem no_choice (plain : Basic t) (conditions : Storage l info p t)
    (fresh : l.object p.src ∉ objects l ps)
    (off : ∀ j, Trial.chosen l info t j (l.object p.src) = false) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (Sequence.all four (phase l info ps t)) (Sequence.all four (phase l info (p::ps) t)) := by
  rw [inactive l info p ps t off,phase,← snapshot_all]
  exact inactive_steps (Trial.effects info) p
    (still_inactive _ _ _ (separate fresh _) plain (conditions.inactive off))

#print axioms separate
#print axioms no_choice
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

theorem chosen_object (slot : Slot l p) (plain : Basic t)
    (conditions : Storage l info p t) (fresh : l.object p.src ∉ objects l ps)
    (pick : Trial.chosen l info t i (l.object p.src)) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (Sequence.all four (phase l info ps t)) (Sequence.all four (phase l info (p::ps) t)) := by
  obtain ⟨ev,ap,x,y,pub,off⟩ := Trial.entries l info t pick
  have mode := conditions.active i ev ap pick x y
  have accepted := both_units l info ev ap slot pub off mode
    (plain ev (List.mem_append_left _ (List.mem_of_getElem? x)))
    (plain ap (List.mem_append_right _ (List.mem_of_getElem? y)))
  let D := restrict l ps (Trial.chosen l info t)
  have free : ∀ j, D j (l.object p.src) = false := separate fresh _
  have candidate := still_candidate l D t free plain (Trial.candidate l info t pick)
  obtain ⟨x',y'⟩ := indexed l D t x y
  have sound (a) (m : a ∈ (snapshot l D t).units) :
      Access.Sound (Trial.effects info) a.unit :=
    Discipline.direct info (still_basic l D t plain a m)
  rw [active l info p ps t pick,phase,← snapshot_all,← snapshot_pair]
  exact Dense.kernel _ _ _ _ slot.toRegions sound candidate x' y'
    (after_other_edits slot (free i) accepted)

#print axioms chosen_object
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info) (src : Program Annotated)

/-- No premise concerns the edited program, a pair simulation,
    or the sufficiency of an analysis. -/
structure Source (ps : List Range) : Prop where
  plain : ∀ e t, src.events e = some t → Basic t
  layout : ∀ p ∈ ps, Slot l p
  storage : ∀ p ∈ ps, ∀ e t, src.events e = some t → Storage l info p t
  observe : ∀ p ∈ ps, ∀ u ∈ src.observe, ordinaryUnit u.unit.unit ∧ clear (Trial.effects info) p u

theorem subset {qs : List Range} (sub : qs ⊆ ps) (h : Source l info src ps) :
    Source l info src qs :=
  ⟨h.plain,fun _ m => h.layout _ (sub m),fun _ m => h.storage _ (sub m),
    fun _ m => h.observe _ (sub m)⟩

theorem many (plain : Source l info src ps) (unique : (objects l ps).Nodup) :
    Chain l info src four ps := by
  induction ps with
  | nil => trivial
  | cons p ps ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp unique
    refine ⟨?_,ih (subset l info src (fun _ m => List.mem_cons_of_mem p m) plain) tail⟩
    intro e t here
    have basic := plain.plain e t here
    have ok := plain.storage _ List.mem_cons_self e t here
    by_cases enabled : ∃ i, Trial.chosen l info t i (l.object p.src)
    · obtain ⟨i,on⟩ := enabled
      exact chosen_object (plain.layout _ List.mem_cons_self) basic ok fresh on
    · exact no_choice basic ok fresh fun j => Bool.eq_false_iff.mpr fun on => enabled ⟨j,on⟩

#print axioms subset
#print axioms many
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info) (src : Program Annotated)

/-- All schedules over all event entries, all lane assignments and
    any initial contents of private storage. The original slot list is
    unconstrained in size. It may contain inactive objects. -/
theorem dense_inputs {V : Type} (view : Memory → V)
    (observe : ∀ p ∈ ps, ∀ m n, Dense.visible p m n → view m = view n)
    (plain : Source l info src ps) (distinct : (objects l ps).Nodup)
    (cover : Covers l info ps src)
    (m : Memory) (requests : List Input) (args : Sequence.valid four src requests) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m requests =
      Execution.observe four view ((Trial.publish l info src).roots.map fun a => a.unit.code)
        m requests := by
  apply all_inputs l info src view ps cover observe _ (many l info src plain distinct) m requests args
  intro p mp u mu
  obtain ⟨ok,safe⟩ := plain.observe p mp u mu
  exact ⟨Discipline.direct info ok,safe⟩

#print axioms dense_inputs
end Optimizer.Sir.Execution.Parallel.Batch
