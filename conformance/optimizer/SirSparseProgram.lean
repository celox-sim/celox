import SirSparseReuse

namespace Optimizer.Sir.Execution.Parallel.Lazy.ProgramProof
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate startAt)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}
variable {R P Q : WorldRel}
open Batch.Discovery (Address activeKey targets finite target_iff)
open Kinds (slot objects)


/-- All the obligations here concern the input program. They do
    not depend on which objects the optimization decides to publish. -/
structure InputLayout (l : Rewrite.Layout) (s : Program Annotated)
    (address : Address l) (ps : List Range) : Prop where
  slots : Slots l ps
  distinct : (Batch.objects l ps).Nodup
  code : ∀ e t, s.events e = some t → Basic t
  lengths : ∀ e t, s.events e = some t → t.evaluations.length = t.applications.length
  protocol : ∀ o, ∀ e t, s.events e = some t → Kinds.Protocol l (slot l address ps o) t
  bounds : ∀ p ∈ ps, ∀ e t, s.events e = some t →
    ∀ a ∈ t.units, Sites.SizedUnit p a.unit.unit
  initialized : ∀ o, ∀ e t, s.events e = some t →
    let p := slot l address ps o
    p ∉ ps → Scratch.safeList p p.publicCell (base ps t).units
  ordinary : Scratch.ordinary s.observe
  observe : ∀ o, let p := slot l address ps o
    Scratch.safeList p p.publicCell s.observe

variable {address : Address l}

theorem event (layout : InputLayout l s address ps)
    (active : activeKey l info s o) (fresh : l.object (slot l address ps o).src ∉ Batch.objects l done)
    {e : Nat} (h : s.events e = some k) :
    Schedule.Step four l info ps done (slot l address ps o) k := by
  let p := slot l address ps o
  have slots := layout.slots
  have plain := layout.code e k h
  have kind := Kinds.kind l address ps s info active
  by_cases chosen : ∃ i, Trial.chosen l info k i (l.object p.src)
  · obtain ⟨i,hit⟩ := chosen
    have used := Kinds.used (layout.protocol o e k h) hit
    cases kind with
    | working region miss =>
      apply Schedule.dense slots plain region miss fresh hit
      intro ev ap x y
      exact (Kinds.classify region hit x y).mp used
    | sparse mem =>
      exact Schedule.sparse slots plain mem layout.distinct fresh hit used (layout.bounds _ mem e k h)
  · have off (i) := Bool.eq_false_iff.mpr (fun h => chosen ⟨i,h⟩)
    cases kind with
    | working region miss =>
      exact Reuse.working region slots plain fresh
        (layout.initialized o e k h (Owners.dense_absent miss)) off
    | sparse mem => exact Reuse.idle slots layout.distinct mem plain (layout.lengths _ _ h) fresh off

#print axioms event
end Optimizer.Sir.Execution.Parallel.Lazy.ProgramProof

namespace Optimizer.Sir.Execution.Parallel.Lazy.ProgramProof
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate startAt)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}
variable {R P Q : WorldRel}
open Batch.Discovery (Address activeKey targets finite target_iff)
open Kinds (slot objects)


variable (l : Rewrite.Layout) (info : Trial.Info) (s : Program Annotated)
variable (address : Address l) (ps : List Range)

def Visible (a j : Nat) :=
  ∀ o, activeKey l info s o → (slot l address ps o).publicCell a j

theorem stable (a j : Nat) (st : l.stable a) (layout : InputLayout l s address ps) :
    Visible l info s address ps a j := by
  intro o selected hit
  have dst : l.stable (slot l address ps o).src := hit.1 ▸ st
  cases Kinds.kind l address ps s info selected with
  | working dense => exact l.distinct _ dense.working dst
  | sparse mem =>
    exact Bool.false_ne_true ((l.separate _ (layout.slots _ mem).sparse).2.symm.trans dst)

def image (m : Memory) :=
  fun a : { x : Nat × Nat // Visible l info s address ps x.1 x.2 } => m a.val.1 a.val.2

theorem exposes (active : activeKey l info s o) (x y : Memory)
    (h : Dense.visible (slot l address ps o) x y) :
    image l info s address ps x = image l info s address ps y := by
  funext bit
  exact h _ _ (bit.property o active)

theorem transition {V : Type} (view : Memory → V)
    (active : activeKey l info s o) (layout : InputLayout l s address ps)
    (expose : ∀ x y, Dense.visible (slot l address ps o) x y → view x = view y)
    (fresh : l.object (slot l address ps o).src ∉ Batch.objects l done)
    (m : Memory) (reqs : List Input) (args : Sequence.valid four s reqs) :
    interpret four view (Batch.program l info done s) (Schedule.execute four l ps) m reqs =
      interpret four view (Batch.program l info (slot l address ps o::done) s)
        (Schedule.execute four l ps) m reqs := by
  have link := dispatch (four := four) s (Mixed.run l info ps done four)
    (Mixed.run l info ps (slot l address ps o::done) four)
    (Scratch.surrounding layout.ordinary (layout.observe o))
    (fun _ _ h => event layout active fresh h)
  rw [Mixed.roots,Mixed.roots] at link
  exact Sequence.all_inputs _ _ view (Visibility.observes view expose)
    link m reqs (Mixed.valid l ps _ (Batch.valid l info done s reqs args))

#print axioms stable
#print axioms exposes
#print axioms transition
end Optimizer.Sir.Execution.Parallel.Lazy.ProgramProof

namespace Optimizer.Sir.Execution.Parallel.Lazy.ProgramProof
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate startAt)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}
variable {R P Q : WorldRel}
open Batch.Discovery (Address activeKey targets finite target_iff)
open Kinds (slot objects)


variable (l : Rewrite.Layout) (info : Trial.Info) (s : Program Annotated)
variable (address : Address l) (ps keys : List Range)

theorem trace {V : Type} (view : Memory → V) (layout : InputLayout l s address ps)
    (expose : ∀ o, activeKey l info s o → ∀ x y,
      Dense.visible (slot l address ps o) x y → view x = view y)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests)
    (all : ∀ p ∈ keys, ∃ o, activeKey l info s o ∧ p = slot l address ps o)
    (distinct : (Batch.objects l keys).Nodup) :
    interpret four view s (Schedule.execute four l ps) m requests =
      interpret four view (Batch.program l info keys s) (Schedule.execute four l ps) m requests := by
  induction keys with
  | nil => rw [Batch.no_change]
  | cons p done ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp distinct
    obtain ⟨o,hit,rfl⟩ := all _ List.mem_cons_self
    exact (ih (fun _ h => all _ (List.mem_cons_of_mem _ h)) tail).trans
      (transition l info s address ps view hit layout (expose o hit) fresh m requests args)

variable (events : List Nat)

theorem schedules {V : Type} (view : Memory → V) (layout : InputLayout l s address ps)
    (all : finite s events)
    (expose : ∀ o, activeKey l info s o → ∀ x y,
      Dense.visible (slot l address ps o) x y → view x = view y)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests) :
    interpret four view s (Schedule.execute four l ps) m requests =
      interpret four view (Trial.publish l info s) (Schedule.execute four l ps) m requests := by
  rw [← Batch.complete _ _ _ _ (Kinds.covers l info s address ps events all)]
  apply trace l info s address ps _ view layout expose m requests args
  · intro p mem
    obtain ⟨o,h,rfl⟩ := List.mem_map.mp mem
    exact ⟨_,(target_iff _ _ _ _ all).mp h,rfl⟩
  · rw [Kinds.keys_eq l info s address ps events all]
    exact Batch.Discovery.distinct _ _ _ _

/-- Equality of all event and status observations, including every
    bit outside the active staging ranges. Only the source argument
    counts and the source storage layout are checked. -/
theorem all_inputs (layout : InputLayout l s address ps) (all : finite s events)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests) :
    interpret four (image l info s address ps) s (Schedule.execute four l ps) m requests =
      interpret four (image l info s address ps) (Trial.publish l info s)
        (Schedule.execute four l ps) m requests :=
  schedules l info s address ps events _ layout all
    (fun _ => exposes _ _ _ _ _) m requests args

#print axioms trace
#print axioms schedules
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Lazy.ProgramProof
