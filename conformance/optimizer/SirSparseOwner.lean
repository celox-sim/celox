import SirSparsePlan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem direct (l : Rewrite.Layout) (p : Range) (a : Lane Annotated) :
    uses p a = (Access.code a.unit.unit).any
      (Batch.probe l (l.object p.src) (· == p.src)) := by
  unfold uses
  apply Bool.eq_iff_iff.mpr
  rw [List.any_eq_true,List.any_eq_true]
  refine exists_congr fun ins => and_congr_right fun _ => ?_
  simp [Batch.probe,Batch.matchAt]
  exact ⟨fun h => ⟨_,h,rfl,rfl⟩,by rintro ⟨_,m,rfl,_⟩; exact m⟩

theorem unchanged (free : d (l.object p.src) = false) (a : Lane Annotated) :
    uses p (Rewrite.lane l d a) = uses p a := by
  rw [direct l,direct l p a]
  exact Batch.any_edit l d a.unit.unit _ (Batch.probe_edit l _ _ free)

/-- Look at evaluations first. If an object is shared across pairs,
    the lane that starts writing it can precede the publishing pair.
    An application-only use falls back to its matching evaluation. -/
def startAt (p : Range) (k : Kernel Annotated) :=
  (k.evaluations.findIdx? (uses p)).or (owner p k)

theorem same_search {xs ys : List (Lane Annotated)}
    (h : xs.map (uses p) = ys.map (uses p)) :
    xs.findIdx? (uses p) = ys.findIdx? (uses p) := by
  simpa using congrArg (List.findIdx? id) h

theorem prior (l : Rewrite.Layout) (D : Selection) (k : Kernel Annotated)
    (free : ∀ i, D i (l.object p.src) = false) :
    startAt p (Batch.transform l D k) = startAt p k := by
  unfold startAt owner
  congr 1 <;> exact same_search (Batch.same_map (uses p) fun a _ j => unchanged (free j) a)

theorem modified (free : d (l.object p.src) = false) (xs : List (Lane Annotated)) (i : Nat) :
    (xs.modify i (Rewrite.lane l d)).findIdx? (uses p) = xs.findIdx? (uses p) := by
  apply same_search
  apply List.ext_getElem?
  intro j
  by_cases eq : i = j
  · subst j
    simp only [List.getElem?_map,List.getElem?_modify_eq]
    cases xs[i]? <;> simp [unchanged free]
  · simp only [List.getElem?_map,List.getElem?_modify_ne _ _ eq]

theorem other (free : d (l.object p.src) = false) :
    startAt p (Rewrite.pair l d k i) = startAt p k := by
  unfold startAt owner
  congr 1 <;> exact modified free _ _

#print axioms direct
#print axioms unchanged
#print axioms same_search
#print axioms prior
#print axioms modified
#print axioms other
end Optimizer.Sir.Execution.Parallel.Lazy.Owners

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem erased (r : Locations l p) {ins : Instruction w} {a : Action p w}
    (ok : aligned l p a) (m : ins ∈ a.target) : p.src ∉ Access.direct ins := by
  cases a with
  | seed | publish => exact False.elim (List.not_mem_nil m)
  | write | staged | old =>
    obtain rfl := List.mem_singleton.mp m
    exact fun h => p.distinct (List.mem_singleton.mp h)
  | other x =>
    obtain rfl := List.mem_singleton.mp m
    have absent : (Access.direct ins).any (Rewrite.chosen l (Dense.select l p)) = false :=
      by simpa [aligned] using ok
    exact fun hit => (List.any_eq_false.mp absent _ hit)
      ((Rewrite.chosen_iff ..).mpr ⟨r.staged,by simp [Dense.select]⟩)

theorem erased_lane (r : Locations l p) (ok : compatible l p a.unit.unit) :
    uses p (Rewrite.lane l (Dense.select l p) a) = false := by
  change (Access.code (Rewrite.unit l (Dense.select l p) a.unit.unit)).any _ = false
  rw [Batch.body]
  have h := block_eq l p r (script p (Access.code a.unit.unit)) ok
  rw [source_script] at h
  apply List.any_eq_false.mpr
  intro ins m
  rw [show Batch.changeCode l (Dense.select l p) (Access.code a.unit.unit) = _ from h] at m
  obtain ⟨act,mem,here⟩ := List.mem_flatMap.mp m
  simpa using erased r (List.all_eq_true.mp ok _ mem) here

#print axioms erased
#print axioms erased_lane
end Optimizer.Sir.Execution.Parallel.Lazy.Owners

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


variable {ev ap : Lane Annotated}

theorem unused_range {xs : List (Lane Annotated)}
    (off : ∀ a ∈ xs, uses p a = false) : xs.findIdx? (uses p) = none :=
  List.findIdx?_eq_none_iff_findIdx_eq.mpr (List.findIdx_eq_length_of_false off)

theorem unused_eval (r : Locations l p) (pick : Trial.chosen l info k i (l.object p.src))
    (m : a ∈ k.evaluations.take i ++ k.evaluations.drop (i+1)) : uses p a = false := by
  have go := Trial.candidate l info k pick
  have off := (Access.exclusive _ _ _ _ _ go).2
  exact unused (clear_of_unused _ _ k i p r.staged go
    (List.mem_append_left _ ((List.mem_append.mp m).elim
      (fun h => List.mem_of_mem_take h) (fun h => List.mem_of_mem_drop h)))
    (off _ (List.mem_append_left _ (List.mem_append_left _ m))))

theorem before_edit (r : Region l p) (pick : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (ok : compatible l p ap.unit.unit) : startAt p k = some i := by
  have before := unused_range (p := p) (xs := k.evaluations.take i) fun a h =>
    unused_eval r.locations pick (List.mem_append_left _ h)
  have after := unused_range (p := p) (xs := k.evaluations.drop (i+1)) fun a h =>
    unused_eval r.locations pick (List.mem_append_right _ h)
  have split : k.evaluations = k.evaluations.take i ++ ev :: k.evaluations.drop (i+1) := by
    obtain ⟨lt,eq⟩ := List.getElem?_eq_some_iff.mp x
    rw [← eq,← List.drop_eq_getElem_cons lt,List.take_append_drop]
  rw [startAt,owner_of_trial r pick y ok,split,List.findIdx?_append,before,List.findIdx?_cons,
    after,List.length_take,Nat.min_eq_left (Nat.le_of_lt (List.getElem?_eq_some_iff.mp x).choose)]
  split <;> simp [Option.or]

theorem none_after (r : Locations l p) (pick : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (left : compatible l p ev.unit.unit) (right : compatible l p ap.unit.unit) :
    startAt p (Rewrite.pair l (Dense.select l p) k i) = none := by
  let t := Rewrite.pair l (Dense.select l p) k i
  have a : t.evaluations.findIdx? (uses p) = none := by
    apply unused_range
    intro b m
    simp only [t,Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,Window.writeApplication,
      Rewrite.modified _ _ i x,List.mem_append,List.mem_cons] at m
    rcases m with before|rfl|after
    · exact unused_eval r pick (List.mem_append_left _ before)
    · exact erased_lane r left
    · exact unused_eval r pick (List.mem_append_right _ after)
  have b : owner p t = none := by
    apply unused_range
    have go := Trial.candidate l info k pick
    have off := (Access.exclusive _ _ _ _ _ go).2
    intro b m
    simp only [t,Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,Window.writeApplication,
      Rewrite.modified _ _ i y,List.mem_append,List.mem_cons] at m
    rcases m with before|rfl|after
    · exact unused (clear_of_unused _ _ k i p r.staged go
        (List.mem_append_right _ (List.mem_of_mem_take before))
        (off b (List.mem_append_left _ (List.mem_append_right _ before))))
    · exact erased_lane r right
    · exact unused (clear_of_unused _ _ k i p r.staged go
        (List.mem_append_right _ (List.mem_of_mem_drop after)) (off b (List.mem_append_right _ after)))
  change startAt p t = _
  rw [startAt,a,b]
  rfl

/-- The decision is always made on the source kernel. Reorder
    disjoint edits to read this object's owner straight from that kernel. -/
theorem selected (r : Region l p) (pick : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (left : compatible l p ev.unit.unit) (right : compatible l p ap.unit.unit)
    {done : List Range} (fresh : l.object p.src ∉ Batch.objects l done) :
    startAt p (Batch.phase l info done k) = some i ∧
      startAt p (Batch.phase l info (p::done) k) = none := by
  have free := Batch.separate fresh (Trial.chosen l info k)
  refine ⟨(prior _ _ _ free).trans (before_edit r pick x y right),?_⟩
  rw [Batch.phase,Batch.insert,← Batch.compose,Batch.commute,prior _ _ _ free,
    Batch.hit _ _ _ p pick (fun j h => Trial.unique l info k pick h)]
  exact none_after r.locations pick x y left right

#print axioms unused_range
#print axioms unused_eval
#print axioms before_edit
#print axioms none_after
#print axioms selected
end Optimizer.Sir.Execution.Parallel.Lazy.Owners

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


variable (l : Rewrite.Layout) (ps : List Range)

/-- The owner is read from each kernel separately. At invocation,
    open just the logical cells that belong to the current evaluation. -/
def opens (k : Kernel Annotated) (i a b : Nat) :=
  ps.any fun q => startAt q k == some i && a == q.src && decide (q.off ≤ b ∧ b < q.off + q.bits)

def init (k : Kernel Annotated) (i : Nat) (m : Memory) : Memory := fun a b =>
  if opens ps k i a b then m (l.canonical (l.object a)) b else m a b

theorem opens_iff (k : Kernel Annotated) (i a b : Nat) :
    opens ps k i a b ↔ ∃ q ∈ ps, startAt q k = some i ∧ a = q.src ∧ q.inside b := by
  simp [opens,Publication.Range.inside,and_assoc]

theorem stable (ok : Slots l ps) (k : Kernel Annotated) (i : Nat) (m : Memory)
    {r : Nat} (st : l.stable r) (b : Nat) : init l ps k i m r b = m r b := by
  unfold init
  split
  · rename_i on
    obtain ⟨q,h,_,rfl,_⟩ := (opens_iff ..).mp on
    exact False.elim (Bool.false_ne_true ((l.separate _ (ok q h).sparse).2.symm.trans st))
  · rfl

theorem own (ok : Slots l ps) (h : p ∈ ps) (on : startAt p k = some i)
    (m : Memory) (b : Nat) (hit : p.inside b) :
    init l ps k i m p.src b = m p.dst b := by
  have rule := ok _ h
  unfold init
  rw [if_pos ((opens_iff ..).mpr ⟨p,h,on,rfl,hit⟩),← rule.same,l.already _ rule.stable]

#print axioms opens_iff
#print axioms stable
#print axioms own
end Optimizer.Sir.Execution.Parallel.Lazy.Owners

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


variable {t : Kernel Annotated}

def Separate (l : Rewrite.Layout) (ps : List Range) (p : Range) :=
  ∀ q ∈ ps, l.object q.src = l.object p.src → q = p

def Agreement (l : Rewrite.Layout) (ps : List Range) (p : Range)
    (k t : Kernel Annotated) :=
  ∀ q ∈ ps, l.object q.src ≠ l.object p.src → startAt q k = startAt q t

theorem agreement (ps : List Range) (k : Kernel Annotated) (i : Nat) :
    Agreement l ps p k (Rewrite.pair l (Dense.select l p) k i) := by
  intro q _ diff
  exact (other (by simp [Dense.select,diff])).symm

theorem different (s : Separate l ps p) (agree : Agreement l ps p k t)
    (i a b : Nat) (vis : p.publicCell a b) : opens ps k i a b = opens ps t i a b := by
  rw [Bool.eq_iff_iff,opens_iff,opens_iff]
  refine exists_congr fun q => and_congr_right fun h => ?_
  by_cases same : l.object q.src = l.object p.src
  · cases s q h same
    exact ⟨fun u => False.elim (vis u.2),fun u => False.elim (vis u.2)⟩
  · rw [agree q h same]

theorem preserves (s : Separate l ps p) (agree : Agreement l ps p k t)
    (r : Locations l p) (i : Nat) (m n : Memory) (h : Dense.visible p m n) :
    Dense.visible p (init l ps k i m) (init l ps t i n) := by
  intro a b vis
  unfold init
  rw [different s agree i a b vis]
  split
  · apply h
    intro hit
    have eq := hit.1
    have notStable : l.stable p.src = false := by
      rcases Bool.or_eq_true_iff.mp r.staged with x|x
      · exact Bool.eq_false_iff.mpr (l.distinct p.src x)
      · exact (l.separate p.src x).2
    exact Bool.false_ne_true (notStable.symm.trans (eq ▸ l.to_stable a))
  · exact h _ _ vis

#print axioms agreement
#print axioms different
#print axioms preserves
end Optimizer.Sir.Execution.Parallel.Lazy.Owners

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


variable {t : Kernel Annotated} {P : WorldRel}

theorem quiet (s : Separate l ps p) (silent : p ∈ ps → startAt p k ≠ some i) (m : Memory) :
    Visibility.Same (Access.inside l.toGraph (fun o => o = l.object p.src))
      (init l ps k i m) m := by
  intro a b key
  unfold init
  split
  · rename_i active
    obtain ⟨q,h,own,rfl,_⟩ := (opens_iff ..).mp active
    cases s q h key
    exact False.elim (silent h own)
  · rfl

theorem pending (s : Separate l ps p) (agree : Agreement l ps p k t)
    (left : p ∈ ps → startAt p k ≠ some i) (right : p ∈ ps → startAt p t ≠ some i)
    (loc : Sequence.Local l.toGraph (fun o => o = l.object p.src) P)
    (m n : Memory) (h : P m n) : P (init l ps k i m) (init l ps t i n) := by
  refine loc.closed m n h _ _ ⟨?_,quiet s left m,quiet s right n⟩
  intro a b outside
  have vis : p.publicCell a b := fun hit => outside (congrArg l.object hit.1)
  unfold init
  rw [different s agree i a b vis]
  split
  · exact loc.outside _ _ h _ _ (fun same => outside ((l.to_object a).symm.trans same))
  · exact loc.outside _ _ h a b outside

theorem opening (ok : Slots l ps) (s : Separate l ps p) (agree : Agreement l ps p k t)
    (mem : p ∈ ps) (on : startAt p k = some i) (m n : Memory) (h : Dense.visible p m n) :
    seeded p (init l ps k i m) (init l ps t i n) := by
  have rule := ok _ mem
  refine ⟨preserves s agree rule.toRegion.locations i _ _ h,?_⟩
  intro b inRange
  rw [own l ps ok mem on m b inRange,stable l ps ok t i n rule.stable b]
  exact h _ _ (fun hit => p.distinct hit.1.symm)

#print axioms quiet
#print axioms pending
#print axioms opening
end Optimizer.Sir.Execution.Parallel.Lazy.Owners

namespace Optimizer.Sir.Execution.Parallel.Lazy.Owners
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem separate (ok : (Batch.objects l ps).Nodup) (m : p ∈ ps) : Separate l ps p := by
  induction ps with
  | nil => contradiction
  | cons q qs ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp ok
    intro a h key
    rcases List.mem_cons.mp h with rfl|ha <;> rcases List.mem_cons.mp m with rfl|hp
    · rfl
    · exact False.elim (fresh (List.mem_map.mpr ⟨p,hp,key.symm⟩))
    · exact False.elim (fresh (List.mem_map.mpr ⟨a,ha,key⟩))
    · exact ih tail hp a ha key

theorem absent (miss : l.object p.src ∉ Batch.objects l ps) : Separate l ps p :=
  fun q h key => False.elim (miss (List.mem_map.mpr ⟨q,h,key⟩))

theorem dense_absent (miss : l.object p.src ∉ Batch.objects l ps) : p ∉ ps :=
  fun h => miss (List.mem_map.mpr ⟨p,h,rfl⟩)

#print axioms separate
#print axioms absent
#print axioms dense_absent
end Optimizer.Sir.Execution.Parallel.Lazy.Owners
