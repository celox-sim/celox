import SirSparseOwner

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


/-- Initialize each side from its own memory and then execute the
    first block. Neither machine spends an extra step on initialization. -/
theorem prepare_both (left right : Memory → Memory) {u z : Executable}
    (seed : ∀ m n, T m n → P (left m) (right n))
    (piece : Piece R P Q u z) : Piece R T Q (enter left u) (enter right z) := by
  obtain ⟨rel,sim⟩ := piece
  let link : FrameRel (enter left u) (enter right z) := fun i s j t =>
    rel (atEntry left u i s).1 (atEntry left u i s).2
      (atEntry right z j t).1 (atEntry right z j t).2
  refine ⟨link,sim.params,fun m n h args => sim.start _ _ (seed m n h) args,?_⟩
  intro i s j t h
  obtain ⟨events,next⟩ := sim.block (atEntry left u i s).1 (atEntry left u i s).2
    (atEntry right z j t).1 (atEntry right z j t).2 h
  refine ⟨events,?_⟩
  change Next R Q link (liftControl (u.runBlock (atEntry left u i s).1
    (atEntry left u i s).2).2) (liftControl (z.runBlock (atEntry right z j t).1
      (atEntry right z j t).2).2)
  generalize (u.runBlock (atEntry left u i s).1 (atEntry left u i s).2).2 = a,
    (z.runBlock (atEntry right z j t).1 (atEntry right z j t).2).2 = b at *
  cases next with
  | go h => exact .go h
  | exit status h => exact .exit status h

theorem indexed (xs : List α) (x y : Nat → α → Executable)
    (each : ∀ a ∈ xs, ∀ i, Piece R P P (x i a) (y i a)) :
    Chain R P P (xs.mapIdx x) (xs.mapIdx y) := by
  induction xs generalizing x y with
  | nil => exact .nil
  | cons a more ih =>
    rw [List.mapIdx_cons,List.mapIdx_cons]
    exact .cons (each a List.mem_cons_self 0) (ih _ _ (fun b h i =>
      each b (List.mem_cons_of_mem _ h) (i+1)))

#print axioms prepare_both
#print axioms indexed
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


abbrev Start := Nat → Memory → Memory

def evaluate (four : Bool) (init : Start) (i : Nat) (a : Lane Annotated) :=
  enter (init i) (executeLane four a)

def lanes (four : Bool) (init : Start) (k : Kernel Annotated) :=
  k.evaluations.mapIdx (evaluate four init) ++ k.applications.map (executeLane four)

/-- Use the same interpreter on both sides of the pass. The owner of
    each sparse object is computed before expanding marker widths. -/
def execute (four : Bool) (l : Rewrite.Layout) (ps : List Range) (k : Kernel Annotated) :=
  lanes four (init l ps k) (base ps k)

theorem splitAt (xs : List α) {x : α} (hit : xs[i]? = some x) :
    xs = xs.take i ++ x :: xs.drop (i+1) := by
  obtain ⟨lt,eq⟩ := List.getElem?_eq_some_iff.mp hit
  rw [← eq,← List.drop_eq_getElem_cons lt,List.take_append_drop]

variable (four : Bool) (first : Start) (k : Kernel Annotated) (i : Nat)
variable (ev ap : Lane Annotated)

def before := (k.evaluations.take i).mapIdx (evaluate four first)

def middle :=
  (k.evaluations.drop (i+1)).mapIdx (fun j => evaluate four first (j+1+i)) ++
    (k.applications.take i).map (executeLane four)

def last := (k.applications.drop (i+1)).map (executeLane four)

def parts :=
  before four first k i ++ evaluate four first i ev ::
    (middle four first k i ++ executeLane four ap :: last four k i)

theorem unfold_parts (lt : i < k.evaluations.length) :
    lanes four first ⟨k.evaluations.take i ++ ev :: k.evaluations.drop (i+1),
      k.applications.take i ++ ap :: k.applications.drop (i+1)⟩ =
      parts four first k i ev ap := by
  simp only [lanes,parts,before,middle,last,List.mapIdx_append,List.mapIdx_cons,
    List.length_take,Nat.min_eq_left (Nat.le_of_lt lt),Nat.zero_add,
    List.map_append,List.map_cons,List.append_assoc,List.cons_append]

#print axioms splitAt
#print axioms unfold_parts
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


variable {left right : Start}

theorem separate (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    lanes four left k = parts four left k i ev ap := by
  have h := unfold_parts four left k i ev ap (List.getElem?_eq_some_iff.mp x).choose
  rw [← splitAt _ x,← splitAt _ y] at h
  exact h

theorem updated (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    lanes four right (Rewrite.pair l d k i) =
      parts four right k i (Rewrite.lane l d ev) (Rewrite.lane l d ap) := by
  simp only [Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,Window.writeApplication,
    Rewrite.modified _ _ i x,Rewrite.modified _ _ i y]
  exact unfold_parts _ _ _ _ _ _ (List.getElem?_eq_some_iff.mp x).choose

theorem combine (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (first : Chain R R R (before four left k i) (before four right k i))
    (start : Piece R R P (evaluate four left i ev) (evaluate four right i (Rewrite.lane l d ev)))
    (rest : Chain R P P (middle four left k i) (middle four right k i))
    (finish : Piece R P R (executeLane four ap) (executeLane four (Rewrite.lane l d ap)))
    (end' : Chain R R R (last four k i) (last four k i)) :
    Chain R R R (lanes four left k) (lanes four right (Rewrite.pair l d k i)) := by
  rw [separate x y,updated x y]
  exact first.append (.cons start (rest.append (.cons finish end')))

#print axioms separate
#print axioms updated
#print axioms combine
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


structure WindowProof (l : Rewrite.Layout) (f : Access.Effects)
    (p : Range) (k : Kernel Annotated) (i : Nat) : Prop where
  region : Locations l p
  pick : Access.candidate l.toGraph f (l.object p.src) k i
  summaries : ∀ a ∈ k.units, Access.Sound f a.unit

variable {f : Access.Effects}

theorem outside (ok : WindowProof l f p k i)
    (m : a ∈ k.evaluations.take i ++ k.applications.drop (i+1)) :
    RelatedOn (Dense.visible p) (executeLane four a) (executeLane four a) := by
  have here : a ∈ k.units := List.mem_append.mpr
    ((List.mem_append.mp m).imp (fun h => List.mem_of_mem_take h)
      (fun h => List.mem_of_mem_drop h))
  exact Dense.stationary f p a (ok.summaries _ here)
    (clear_of_unused _ f k i p ok.region.staged ok.pick here (other_pairs _ _ _ _ _ ok.pick a m))

theorem crossing (ok : WindowProof l f p k i)
    (loc : Sequence.Local l.toGraph (fun o => o = l.object p.src) P) (m : a ∈ between k i) :
    Piece (Dense.visible p) P P (executeLane four a) (executeLane four a) := by
  have subset : Access.Chosen l.toGraph f k i (fun o => o = l.object p.src) := by
    refine ⟨⟨_,rfl⟩,?_⟩
    rintro _ rfl
    exact ok.pick
  have safe := (Access.isolated _ _ _ _ _ ok.pick m).1
  exact passing a.unit safe (unpin _ _ loc fun x y =>
    Access.unchanged _ _ x y f k i subset m (ok.summaries a (Access.in_kernel _ _ m)))

theorem between_lanes (ok : WindowProof l f p k i)
    (loc : Sequence.Local l.toGraph (fun o => o = l.object p.src) P)
    {left right : Start}
    (skip : ∀ j, i < j → ∀ m n, P m n → P (left j m) (right j n)) :
    Chain (Dense.visible p) P P (middle four left k i) (middle four right k i) := by
  unfold middle
  refine Chain.append (indexed _ _ _ ?_) (all_pieces _ _ _ ?_)
  · intro a m j
    exact prepare_both _ _ (skip _ (by omega)) (crossing ok loc (List.mem_append_left _ m))
  · intro a m
    exact crossing ok loc (List.mem_append_right _ m)

#print axioms outside
#print axioms crossing
#print axioms between_lanes
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


variable {f : Access.Effects}

def entered (l : Rewrite.Layout) (ps : List Range) (p : Range)
    (k t : Kernel Annotated) (i : Nat) (P : WorldRel) :=
  ∀ m n, Dense.visible p m n → P (init l ps k i m) (init l ps t i n)

/-- A pending object cannot be reinitialized by a later evaluation.
    All other objects may start their own overlay at any lane. -/
theorem active (slots : Slots l ps) (s : Separate l ps p)
    (ok : WindowProof l f p (base ps k) i)
    (x : (base ps k).evaluations[i]? = some ev)
    (y : (base ps k).applications[i]? = some ap)
    (hit : p ∈ ps → Owners.startAt p k = some i ∧ Owners.startAt p t = none)
    (update : t = Rewrite.pair l (Dense.select l p) k i)
    (start : entered l ps p k t i P)
    (proof : Lift.PairProof four l p P ev.unit.unit ap.unit.unit) :
    Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (execute four l ps k) (execute four l ps t) := by
  obtain ⟨wait,loc,evaluate,apply⟩ := proof
  have agree : Agreement l ps p k t := by rw [update]; exact Owners.agreement ps k i
  have endBase : base ps t = Rewrite.pair l (Dense.select l p) (base ps k) i := by
    rw [update,Plan.commute_pair _ _ _ slots]
  rw [execute,execute,endBase]
  refine combine x y ?_ (prepare_both _ _ start evaluate)
    (between_lanes ok loc ?_) apply ?_
  · apply indexed
    intro a m j
    exact prepare_both _ _ (Owners.preserves s agree ok.region j)
      (Sequence.stationary (outside ok (List.mem_append_left _ m)))
  · intro j gt
    refine Owners.pending s agree ?_ ?_ loc
    · intro h same
      exact (Nat.ne_of_lt gt) (Option.some.inj ((hit h).1.symm.trans same))
    · intro h same
      rw [(hit h).2] at same
      contradiction
  · exact Sequence.surrounding _ (fun _ h => outside ok (List.mem_append_right _ h))

#print axioms active
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


variable {done : List Range}

def Step (four : Bool) (l : Rewrite.Layout) (info : Trial.Info) (ps done : List Range)
    (p : Range) (k : Kernel Annotated) :=
  Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
    (execute four l ps (Batch.phase l info done k))
    (execute four l ps (Batch.phase l info (p::done) k))

theorem plain_base (D : Selection) (slots : Slots l ps) (plain : Basic k) :
    Basic (base ps (Batch.transform l D k)) := by
  rw [Plan.snapshot D k slots]
  exact Batch.still_basic _ _ _ (Plan.basic slots plain)

theorem one (slots : Slots l ps) (s : Separate l ps p) (loc : Locations l p)
    (plain : Basic k) (fresh : l.object p.src ∉ Batch.objects l done)
    (pick : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (hit : p ∈ ps → Owners.startAt p (Batch.phase l info done k) = some i ∧
      Owners.startAt p (Batch.phase l info (p::done) k) = none)
    (start : entered l ps p (Batch.phase l info done k) (Batch.phase l info (p::done) k) i P)
    (proof : ∀ d : Mask, d (l.object p.src) = false →
      Lift.PairProof four l p P (Lift.prior l ps d ev.unit.unit) (Lift.prior l ps d ap.unit.unit)) :
    Step four l info ps done p k := by
  let D := Batch.restrict l done (Trial.chosen l info k)
  have free : ∀ j, D j (l.object p.src) = false := Batch.separate fresh _
  have ok : WindowProof l (Trial.effects info) p (base ps (Batch.phase l info done k)) i :=
    ⟨loc,Plan.prior_candidate D k slots plain free (Trial.candidate l info k pick),
      fun a m => Discipline.direct info (plain_base D slots plain a m)⟩
  obtain ⟨x',y'⟩ := Plan.indexed D k slots x y
  exact active slots s ok x' y' hit (Batch.active l info p done k pick) start (proof _ (free i))

#print axioms plain_base
#print axioms one
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule

namespace Optimizer.Sir.Execution.Parallel.Lazy.Schedule
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots base)
open Owners (init Agreement Separate)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Sequence
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {P Q R T : WorldRel} {ev ap : Lane Annotated} {t : Kernel Annotated}


variable {done : List Range}

theorem agrees (ps : List Range)
    (pick : Trial.chosen l info k i (l.object p.src)) :
    Agreement l ps p (Batch.phase l info done k) (Batch.phase l info (p::done) k) := by
  rw [Batch.active l info p done k pick]
  exact Owners.agreement ps _ i

theorem layout (slots : Slots l ps) : Lift.layout l ps :=
  fun q h => (slots q h).toRegion.locations

theorem dense (slots : Slots l ps) (plain : Basic k)
    (slot : Discipline.Slot l p) (miss : l.object p.src ∉ Batch.objects l ps)
    (fresh : l.object p.src ∉ Batch.objects l done)
    (pick : Trial.chosen l info k i (l.object p.src))
    (mode : ∀ ev ap, k.evaluations[i]? = some ev → k.applications[i]? = some ap →
      Discipline.sparseMode l info ev ap (l.object p.src) = false) :
    Step four l info ps done p k := by
  obtain ⟨ev,ap,x,y,pub,off⟩ := Trial.entries l info k pick
  have accepted := Discipline.both_units l info ev ap slot pub off (mode ev ap x y)
    (plain _ (List.mem_append_left _ (List.mem_of_getElem? x)))
    (plain _ (List.mem_append_right _ (List.mem_of_getElem? y)))
  have loc := locations l p slot.toRegions
  have s := Owners.absent miss
  exact one slots s loc plain fresh pick x y (fun h => False.elim (Owners.dense_absent miss h))
    (Owners.preserves s (agrees ps pick) loc i) (fun _ free =>
      Lift.dense_pair accepted free (layout slots) miss)

theorem sparse (slots : Slots l ps) (plain : Basic k) (mem : p ∈ ps)
    (distinct : (Batch.objects l ps).Nodup) (fresh : l.object p.src ∉ Batch.objects l done)
    (pick : Trial.chosen l info k i (l.object p.src)) (used : Sites.used p k)
    (bounds : ∀ a ∈ k.units, Sites.SizedUnit p a.unit.unit) :
    Step four l info ps done p k := by
  obtain ⟨ev,ap,x,y,_,_⟩ := Trial.entries l info k pick
  have left : ev ∈ k.units := List.mem_append_left _ (List.mem_of_getElem? x)
  have right : ap ∈ k.units := List.mem_append_right _ (List.mem_of_getElem? y)
  have slot := slots _ mem
  obtain ⟨a,b⟩ := Sites.endpoints_ok slot info ev ap (plain _ left) (plain _ right)
    (bounds _ left) (bounds _ right) ((Sites.classify slot pick x y).mp used)
  have accepted := Lazy.accepts slot.toRegion pick x y a b
  have hit := Owners.selected slot.toRegion pick x y (compatible_of_body a) (compatible_of_body b) fresh
  have s := Owners.separate distinct mem
  exact one slots s slot.toRegion.locations plain fresh pick x y (fun _ => hit)
    (Owners.opening slots s (agrees ps pick) mem hit.1)
    (fun _ free => Lift.sparse_pair accepted free (layout slots) mem distinct)

#print axioms agrees
#print axioms layout
#print axioms dense
#print axioms sparse
end Optimizer.Sir.Execution.Parallel.Lazy.Schedule
