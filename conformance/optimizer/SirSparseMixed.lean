import SirSparseSchedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Mixed
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}


theorem no_use (slots : Slots l ps) (D : Selection) (free : ∀ j, D j (l.object p.src) = false)
    (unused : Sites.used p k = false)
    (a : Lane Annotated) (mem : a ∈ (base ps (Batch.transform l D k)).units) :
    uses p a = false := by
  rw [Plan.snapshot D k slots] at mem
  obtain ⟨v,here,j,rfl⟩ := Batch.inside _ _ _ mem
  have all : (base ps k).units = k.units.map (Plan.lane ps) := by
    simp only [base,Kernel.units,List.map_append]
  rw [all] at here
  obtain ⟨b,m,rfl⟩ := List.mem_map.mp here
  change uses p (Rewrite.lane l (D j) (Plan.lane ps b)) = _
  rw [Owners.unchanged (free _),Plan.uses_eq _ slots]
  exact Bool.eq_false_iff.mpr (List.any_eq_false.mp unused _ m)

theorem idle (slots : Slots l ps) (plain : Basic k) (loc : Locations l p)
    (s : Separate l ps p) (fresh : l.object p.src ∉ Batch.objects l done)
    (unused : Sites.used p k = false) (off : ∀ i, Trial.chosen l info k i (l.object p.src) = false) :
    Schedule.Step four l info ps done p k := by
  let D := Batch.restrict l done (Trial.chosen l info k)
  let t := Batch.transform l D k
  have same (a) (h : a ∈ (base ps t).units) :
      RelatedOn (Dense.visible p) (executeLane four a) (executeLane four a) := by
    have ok := Schedule.plain_base D slots plain a h
    exact Dense.stationary (Trial.effects info) p a (Discipline.direct info ok)
      ((Sites.unused_iff ok).mpr (no_use slots D (Batch.separate fresh _) unused a h))
  rw [Schedule.Step,Batch.inactive l info p done k off]
  apply Chain.append
  · apply Schedule.indexed
    intro a m j
    exact Schedule.prepare_both _ _
      (Owners.preserves s (k := t) (t := t) (fun _ _ _ => rfl) loc j)
      (Sequence.stationary (same a (List.mem_append_left _ m)))
  · exact Sequence.surrounding _ (fun a m => same a (List.mem_append_right _ m))

#print axioms no_use
#print axioms idle
end Optimizer.Sir.Execution.Parallel.Lazy.Mixed

namespace Optimizer.Sir.Execution.Parallel.Lazy.Mixed
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}


/-- A source-side storage contract. There is one object per key, and
    the list of sparse slots can also include unoptimized objects. -/
inductive Kind (l : Rewrite.Layout) (ps : List Range) (p : Range) : Prop
  | working (slot : Discipline.Slot l p) (miss : l.object p.src ∉ Batch.objects l ps)
  | sparse (mem : p ∈ ps)

structure Storage (l : Rewrite.Layout) (info : Trial.Info) (ps : List Range) (p : Range)
    (k : Kernel Annotated) : Prop where
  idle : (∀ i, Trial.chosen l info k i (l.object p.src) = false) → Sites.used p k = false
  working : p ∉ ps → ∀ i ev ap, Trial.chosen l info k i (l.object p.src) →
    k.evaluations[i]? = some ev → k.applications[i]? = some ap →
    Discipline.sparseMode l info ev ap (l.object p.src) = false
  sparse : p ∈ ps → ∀ i, Trial.chosen l info k i (l.object p.src) → Sites.used p k
  sized : p ∈ ps → ∀ a ∈ k.units, Sites.SizedUnit p a.unit.unit

theorem one (slots : Slots l ps) (distinct : (Batch.objects l ps).Nodup)
    (kind : Kind l ps p) (plain : Basic k) (ok : Storage l info ps p k)
    (fresh : l.object p.src ∉ Batch.objects l done) :
    Schedule.Step four l info ps done p k := by
  by_cases enabled : ∃ i, Trial.chosen l info k i (l.object p.src)
  · obtain ⟨i,hit⟩ := enabled
    cases kind with
    | working slot miss =>
      exact Schedule.dense slots plain slot miss fresh hit
        (fun ev ap => ok.working (Owners.dense_absent miss) i ev ap hit)
    | sparse mem =>
      exact Schedule.sparse slots plain mem distinct fresh hit (ok.sparse mem i hit) (ok.sized mem)
  · have off (i) := Bool.eq_false_iff.mpr (fun h => enabled ⟨i,h⟩)
    cases kind with
    | working slot miss =>
      exact idle slots plain (locations _ _ slot.toRegions)
        (Owners.absent miss) fresh (ok.idle off) off
    | sparse mem =>
      exact idle slots plain (slots _ mem).toRegion.locations
        (Owners.separate distinct mem) fresh (ok.idle off) off

#print axioms one
end Optimizer.Sir.Execution.Parallel.Lazy.Mixed

namespace Optimizer.Sir.Execution.Parallel.Lazy.Mixed
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}


variable (four : Bool) (l : Rewrite.Layout) (ps : List Range)

theorem args (a : Lane Annotated) :
    (executeLane four (Plan.lane ps a)).params = (executeLane four a).params := by
  simp only [executeLane,run,Plan.lane,Lift.revised,Visibility.apply,Visibility.rewrite,
    lower,signature,Option.map_map]
  rfl

theorem parameters (k : Kernel Annotated) :
    (Schedule.execute four l ps k).map Executable.params =
      (Sequence.all four k).map Executable.params := by
  simp only [Schedule.execute,Schedule.lanes,Sequence.all,Kernel.units,base,List.map_append]
  congr 1
  · apply List.ext_getElem?
    intro i
    simp only [List.getElem?_map,List.getElem?_mapIdx,Option.map_map]
    cases k.evaluations[i]? with
    | none => rfl
    | some a => exact congrArg some (args four ps a)
  · simp only [List.map_map,Function.comp_def,args]

theorem arities (s : Program Annotated) (request : Request) :
    (Execution.select (Lazy.roots four s (Schedule.execute four l ps)) request).map
      (List.map Executable.params) = Batch.arities four s request := by
  have same := parameters four l ps
  cases request with
  | observe =>
    simp only [Batch.arities,Execution.select,Sequence.roots,Lazy.roots,Program.roots,
      Roots.map,List.map_map]
    rfl
  | update e entry =>
    cases entry with
    | sample | publish => rfl
    | transition | fromInputs =>
      cases hit : s.events e <;> simp only [Batch.arities,Execution.select,Sequence.roots,
        Lazy.roots,Program.roots,Roots.map,hit,Option.map_some,Option.map_none,
        Option.orElse_none,List.map_append,same,Sequence.all,executeLane,List.map_map,
        Function.comp_def] <;> rfl

#print axioms args
#print axioms parameters
#print axioms arities
end Optimizer.Sir.Execution.Parallel.Lazy.Mixed

namespace Optimizer.Sir.Execution.Parallel.Lazy.Mixed
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}


variable (l : Rewrite.Layout) (info : Trial.Info) (ps done : List Range)
variable (s : Program Annotated)

theorem valid {requests : List Input} (args : Sequence.valid four s requests) :
    Legal (Lazy.roots four s (Schedule.execute four l ps)) requests := by
  intro req mem xs hit
  have eq := arities four l ps s req.request
  rw [hit,Option.map_some,Batch.arities] at eq
  obtain ⟨ys,orig,params⟩ := Option.map_eq_some_iff.mp eq.symm
  exact (Batch.fits params req).mp (args _ mem _ orig)

def run (four : Bool) := Schedule.execute four l ps ∘ Batch.phase l info done

theorem roots :
    Lazy.roots four s (run l info ps done four) =
      Lazy.roots four (Batch.program l info done s) (Schedule.execute four l ps) := by
  unfold Lazy.roots Batch.program run
  congr 1
  funext e entry
  cases entry <;> simp only [Option.map_map] <;> rfl

theorem transition {V : Type} (view : Memory → V) (p : Range)
    (observes : ∀ m n, Dense.visible p m n → view m = view n)
    (obs : Dense.inactive (Trial.effects info) p s.observe)
    (steps : ∀ e k, s.events e = some k → Schedule.Step four l info ps done p k)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests) :
    interpret four view (Batch.program l info done s) (Schedule.execute four l ps) m requests =
      interpret four view (Batch.program l info (p::done) s) (Schedule.execute four l ps) m requests := by
  have link := dispatch (four := four) s (run l info ps done four) (run l info ps (p::done) four)
    (inactive_steps _ _ obs) steps
  rw [roots,roots] at link
  exact Sequence.all_inputs _ _ view (Visibility.observes view observes)
    link m requests (valid l ps _ (Batch.valid l info done s requests args))

#print axioms valid
#print axioms roots
#print axioms transition
end Optimizer.Sir.Execution.Parallel.Lazy.Mixed

namespace Optimizer.Sir.Execution.Parallel.Lazy.Mixed
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}


variable (l : Rewrite.Layout) (info : Trial.Info) (ps : List Range)
variable (s : Program Annotated)

/-- All hypotheses concern the original program, its storage layout
    and the chosen view of memory. No intermediate CFG is assumed safe. -/
structure Source (objects : List Range) : Prop where
  slots : Slots l ps
  distinct : (Batch.objects l ps).Nodup
  basic : ∀ e k, s.events e = some k → Basic k
  kind : ∀ p ∈ objects, Kind l ps p
  storage : ∀ p ∈ objects, ∀ e k, s.events e = some k → Storage l info ps p k
  observe : ∀ p ∈ objects, ∀ a ∈ s.observe, ordinaryUnit a.unit.unit ∧ uses p a = false

theorem compare {V : Type} (view : Memory → V) (m : Memory) (requests : List Input)
    (args : Sequence.valid four s requests) (objects : List Range)
    (source : Source l info ps s objects) (distinct : (Batch.objects l objects).Nodup)
    (exposes : ∀ p ∈ objects, ∀ x y, Dense.visible p x y → view x = view y) :
    interpret four view s (Schedule.execute four l ps) m requests =
      interpret four view (Batch.program l info objects s) (Schedule.execute four l ps) m requests := by
  induction objects with
  | nil => rw [Batch.no_change]
  | cons p done ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp distinct
    have sub : done ⊆ p::done := fun _ h => List.mem_cons_of_mem _ h
    have rest : Source l info ps s done :=
      ⟨source.slots,source.distinct,source.basic,fun q h => source.kind q (sub h),
        fun q h => source.storage q (sub h),fun q h => source.observe q (sub h)⟩
    refine (ih rest tail (fun q h => exposes q (sub h))).trans
      (transition l info ps done s view p (exposes _ List.mem_cons_self) ?_ ?_ m requests args)
    · intro a h
      obtain ⟨plain,no⟩ := source.observe _ List.mem_cons_self a h
      exact ⟨Discipline.direct info plain,(Sites.unused_iff plain).mpr no⟩
    · intro e k hit
      exact one source.slots source.distinct (source.kind _ List.mem_cons_self)
        (source.basic e k hit) (source.storage _ List.mem_cons_self e k hit) fresh

#print axioms compare
end Optimizer.Sir.Execution.Parallel.Lazy.Mixed

namespace Optimizer.Sir.Execution.Parallel.Lazy.Mixed
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {s : Program Annotated} {done : List Range}


variable (l : Rewrite.Layout) (info : Trial.Info) (ps : List Range)
variable (s : Program Annotated) (objects : List Range)

/-- One interpreter, both before and after publication. The choice of
    which objects to initialize is recomputed from each kernel. -/
theorem all_inputs {V : Type} (view : Memory → V)
    (source : Source l info ps s objects) (distinct : (Batch.objects l objects).Nodup)
    (covers : Batch.Covers l info objects s)
    (exposes : ∀ p ∈ objects, ∀ x y, Dense.visible p x y → view x = view y)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests) :
    interpret four view s (Schedule.execute four l ps) m requests =
      interpret four view (Trial.publish l info s) (Schedule.execute four l ps) m requests := by
  rw [← Batch.complete l info objects s covers]
  exact compare l info ps s view m requests args objects source distinct exposes

def stableView (m : Memory) := fun a : { a // l.stable a } => m a.val

theorem visible (source : Source l info ps s objects) (p : Range) (mem : p ∈ objects)
    (m n : Memory) (h : Dense.visible p m n) : stableView l m = stableView l n := by
  funext a b
  apply h
  intro hidden
  have st : l.stable p.src := hidden.1 ▸ a.property
  cases source.kind p mem with
  | working slot => exact l.distinct _ slot.working st
  | sparse hit =>
    exact Bool.false_ne_true ((l.separate _ (source.slots _ hit).sparse).2.symm.trans st)

theorem all_stable (source : Source l info ps s objects)
    (distinct : (Batch.objects l objects).Nodup) (covers : Batch.Covers l info objects s)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests) :
    interpret four (stableView l) s (Schedule.execute four l ps) m requests =
      interpret four (stableView l) (Trial.publish l info s)
        (Schedule.execute four l ps) m requests :=
  all_inputs l info ps s objects _ source distinct covers
    (visible l info ps s objects source) m requests args

#print axioms all_inputs
#print axioms visible
#print axioms all_stable
end Optimizer.Sir.Execution.Parallel.Lazy.Mixed
