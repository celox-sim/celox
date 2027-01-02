import SirScratchRewrite

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}
open Dense Discipline RoundTrip
variable {info : Trial.Info} {src : Kernel Annotated} {ev ap : Lane Annotated} {ps : List Range}

variable (pick : Access.candidate l.toGraph (Trial.effects info) (l.object p.src) src i)

include pick in
theorem later (plain : Batch.Basic src) :
    Dense.inactive (Trial.effects info) p (src.applications.drop (i+1)) := by
  intro a m
  have ok := plain a (List.mem_append_right _ (List.mem_of_mem_drop m))
  refine ⟨Discipline.direct info ok, (Batch.private_iff l info p (u := a) ok).mpr ?_⟩
  have absent := (Access.sides _ _ _ _ _ pick).2.2.2 a (List.mem_append_right _ m)
  apply List.any_eq_false.mpr
  intro ins mem seen
  obtain ⟨r,here,same⟩ := List.any_eq_true.mp seen
  have key := beq_iff_eq.mp (Bool.and_eq_true_iff.mp same).2
  exact Bool.false_ne_true (absent.symm.trans (Access.direct_access _ _ mem here key))

include pick in
theorem center (slot : Slot l p) (plain : Batch.Basic src) (accepted : Dense.check l p ev ap) :
    let run := Sequence.executeLane four
    let middle := (between src i).map run
    let move := Rewrite.lane l (Dense.select l p)
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (run ev :: (middle ++ [run ap])) (run (move ev) :: (middle ++ [run (move ap)])) := by
  have selected : Access.Chosen l.toGraph (Trial.effects info) src i
      (fun o => Dense.select l p o) := by
    refine ⟨⟨_,decide_eq_true rfl⟩,?_⟩
    intro obj on
    have eq : obj = l.object p.src := of_decide_eq_true on
    exact eq.symm ▸ pick
  simp only [Dense.check,Bool.and_eq_true] at accepted
  obtain ⟨⟨left,right⟩,ok⟩ := accepted
  have same : (fun o => Dense.select l p o = true) = affected (endpoints l ev ap) p := by
    funext o
    exact propext (decide_eq_true_eq ..).to_iff
  have localState := local_pending (endpoints l ev ap) p slot.same
  rw [← same] at localState
  refine Sequence.bridge (four := four) _ _ _ _ _ selected
    (fun a m => Discipline.direct info (plain a (Access.in_kernel _ _ m))) localState ?_ ?_
  · simp only [Sequence.executeLane,run,Rewrite.lane,unit_eq l p slot.toRegions _ left]
    exact Dense.evaluate (endpoints l ev ap) p ok
  · simp only [Sequence.executeLane,run,Rewrite.lane,unit_eq l p slot.toRegions _ right]
    exact Dense.apply (endpoints l ev ap) p ok

#print axioms later
#print axioms center
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}
open Dense Discipline RoundTrip
variable {info : Trial.Info} {src : Kernel Annotated} {ev ap : Lane Annotated} {ps : List Range}

theorem splice (slot : Slot l p) (plain : Batch.Basic src)
    (pick : Access.candidate l.toGraph (Trial.effects info) (l.object p.src) src i)
    (x : src.evaluations[i]? = some ev) (y : src.applications[i]? = some ap)
    (safe : safeList p p.publicCell src.units) (accepted : Dense.check l p ev ap) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (Sequence.all four src) (Sequence.all four (Rewrite.pair l (Dense.select l p) src i)) := by
  have before : ordinary (src.evaluations.take i) :=
    fun a m => plain a (List.mem_append_left _ (List.mem_of_mem_take m))
  rw [decomposition src i x y] at safe
  have first := surrounding (four := four) before (front safe)
  have last := inactive_steps (four := four) _ _ (later pick plain)
  have joined := first.append ((center (four := four) pick slot plain accepted).append last)
  rw [Sequence.all,Sequence.all,decomposition src i x y,Rewrite.through _ _ _ _ x y]
  simpa only [List.map_append,List.map_cons,List.append_assoc,List.cons_append,
    List.nil_append] using joined

#print axioms splice
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}
open Dense Discipline RoundTrip
variable {info : Trial.Info} {src : Kernel Annotated} {ev ap : Lane Annotated} {ps : List Range}

/-- Only original selected pairs need dense storage. Accesses in
    earlier lanes can include reads, writes and transfers of this
    object's WORKING slot. -/
def DenseOnly (l : Rewrite.Layout) (info : Trial.Info) (src : Kernel Annotated) :=
  ∀ i o ev ap, Trial.chosen l info src i o →
    src.evaluations[i]? = some ev → src.applications[i]? = some ap →
    sparseMode l info ev ap o = false

theorem compare (slot : Slot l p) (plain : Batch.Basic src) (mode : DenseOnly l info src)
    (safe : safeList p p.publicCell src.units)
    (fresh : l.object p.src ∉ Batch.objects l ps) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (Sequence.all four (Batch.phase l info ps src))
      (Sequence.all four (Batch.phase l info (p::ps) src)) := by
  let D := Batch.restrict l ps (Trial.chosen l info src)
  have free : ∀ i, D i (l.object p.src) = false := Batch.separate fresh _
  have ready := kernel_list free safe
  have basic := Batch.still_basic l D src plain
  by_cases chosen : ∃ i, Trial.chosen l info src i (l.object p.src)
  · obtain ⟨i,pick⟩ := chosen
    obtain ⟨ev,ap,x,y,pub,removed⟩ := Trial.entries l info src pick
    have checked := both_units l info ev ap slot pub removed (mode _ _ _ _ pick x y)
      (plain ev (List.mem_append_left _ (List.mem_of_getElem? x)))
      (plain ap (List.mem_append_right _ (List.mem_of_getElem? y)))
    have candidate := Batch.still_candidate l D src free plain (Trial.candidate l info src pick)
    obtain ⟨x',y'⟩ := Batch.indexed l D src x y
    rw [Batch.active l info p ps src pick,Batch.phase,← Batch.snapshot_all,← Batch.snapshot_pair]
    exact splice slot basic candidate x' y' ready (Batch.after_other_edits slot (free i) checked)
  · have none : ∀ i, Trial.chosen l info src i (l.object p.src) = false :=
      fun i => Bool.eq_false_iff.mpr fun hit => chosen ⟨i,hit⟩
    rw [Batch.inactive l info p ps src none,Batch.phase,← Batch.snapshot_all]
    exact surrounding basic ready

#print axioms compare
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}
open Dense Discipline RoundTrip
variable {info : Trial.Info} {src : Kernel Annotated} {ev ap : Lane Annotated} {ps : List Range}
open Batch.Discovery
variable (l : Rewrite.Layout) (info : Trial.Info) (s : Program Annotated) (address : Address l)

/-- A selected slot is private to one request. Its initial contents
    need not be synchronized across requests, even for a different
    clock that stages writes to the same absolute object. -/
structure Inputs : Prop where
  observe : ordinary s.observe
  events : ∀ e t, s.events e = some t → Batch.Basic t ∧ DenseOnly l info t
  observeSafe : ∀ o, activeKey l info s o →
    let p := slot l address o
    safeList p p.publicCell s.observe
  eventSafe : ∀ o, activeKey l info s o → ∀ e t, s.events e = some t →
    let p := slot l address o
    safeList p p.publicCell t.units

def Object (p : Range) := ∃ o, activeKey l info s o ∧ p = slot l address o

theorem event (h : Inputs l info s address) (active : Object l info s address p)
    (fresh : l.object p.src ∉ Batch.objects l ps) :
    Batch.Step l info s four p ps := by
  obtain ⟨o,yes,rfl⟩ := active
  intro e t hit
  obtain ⟨plain,mode⟩ := h.events e t hit
  exact compare (valid_slot l address o) plain mode (h.eventSafe o yes e t hit) fresh

theorem transition {V : Type} (view : Memory → V)
    (observes : ∀ m n, Dense.visible p m n → view m = view n)
    (h : Inputs l info s address) (active : Object l info s address p)
    (fresh : l.object p.src ∉ Batch.objects l ps)
    (m : Memory) (req : List Input) (input : Sequence.valid four s req) :
    Execution.observe four view ((Batch.program l info ps s).roots.map fun a => a.unit.code) m req =
      Execution.observe four view
        ((Batch.program l info (p::ps) s).roots.map fun a => a.unit.code) m req := by
  have step := event (four := four) l info s address h active fresh
  obtain ⟨o,yes,rfl⟩ := active
  refine Sequence.schedules (Batch.program l info ps s) (Batch.program l info (slot l address o::ps) s)
    view (Visibility.observes view observes)
    (surrounding h.observe (h.observeSafe o yes)) ?_
    m req (Batch.valid l info ps s req input)
  intro e
  simp only [Batch.program]
  cases hit : s.events e with
  | none => trivial
  | some k => exact step e k hit

#print axioms event
#print axioms transition
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}
open Dense Discipline RoundTrip
variable {info : Trial.Info} {src : Kernel Annotated} {ev ap : Lane Annotated} {ps : List Range}
open Batch.Discovery
variable (l : Rewrite.Layout) (info : Trial.Info) (s : Program Annotated) (address : Address l)

theorem induction_step {V : Type} (view : Memory → V)
    (visible : ∀ p ∈ ps, ∀ x y, Dense.visible p x y → view x = view y)
    (h : Inputs l info s address) (selected : ∀ p ∈ ps, Object l info s address p)
    (distinct : (Batch.objects l ps).Nodup)
    (m : Memory) (req : List Input) (input : Sequence.valid four s req) :
    Execution.observe four view (s.roots.map fun a => a.unit.code) m req =
      Execution.observe four view
        ((Batch.program l info ps s).roots.map fun a => a.unit.code) m req := by
  induction ps with
  | nil => rw [Batch.no_change]
  | cons p ps ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp distinct
    exact (ih (fun q mem => visible q (List.mem_cons_of_mem _ mem))
      (fun q mem => selected q (List.mem_cons_of_mem _ mem)) tail).trans
        (transition l info s address view (visible _ List.mem_cons_self) h
          (selected _ List.mem_cons_self) fresh m req input)

theorem all_inputs (keys : List Nat) (all : finite s keys) (h : Inputs l info s address)
    (m : Memory) (req : List Input) (input : Sequence.valid four s req) :
    Execution.observe four (view l info s) (s.roots.map fun a => a.unit.code) m req =
      Execution.observe four (view l info s)
        ((Trial.publish l info s).roots.map fun a => a.unit.code) m req := by
  rw [← Batch.complete l info _ s (covers l info s keys address all)]
  refine induction_step l info s address _ (fun _ m _ _ => exposes _ _ _ _ address all m)
    h ?_ ?_ m req input
  · intro p mem
    obtain ⟨o,hit,rfl⟩ := List.mem_map.mp mem
    exact ⟨o,(target_iff _ _ _ _ all).mp hit,rfl⟩
  · rw [keys_eq l info s keys address all]
    exact distinct l info s keys

#print axioms induction_step
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Scratch
