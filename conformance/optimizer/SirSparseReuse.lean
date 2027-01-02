import SirSparseKinds

namespace Optimizer.Sir.Execution.Parallel.Lazy.Reuse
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


theorem same (u : Executable) (refl : ∀ m, R m m) (out : ∀ m, Q m m) : Piece R Eq Q u u := by
  refine ⟨fun i s j t => i = j ∧ s = t,rfl,?_,?_⟩
  · rintro m _ rfl seed
    exact ⟨rfl,rfl⟩
  rintro i s _ _ ⟨rfl,rfl⟩
  refine ⟨rfl,?_⟩
  cases (u.runBlock i s).2 with
  | go => exact .go ⟨rfl,rfl⟩
  | exit st m =>
    apply Next.exit
    cases st <;> first | exact out m | exact refl m

theorem suffix (refl : ∀ m, R m m) (u : Executable) (tail : List Executable)
    (start : ∀ Q : WorldRel, (∀ m, Q m m) → Piece R P Q u u) :
    Chain R P R (u::tail) (u::tail) := by
  induction tail generalizing u P with
  | nil => exact .cons (start R refl) .nil
  | cons v rest ih =>
    exact .cons (start Eq (fun _ => rfl)) (ih v (fun _ out => same v refl out))

theorem refreshed (ok : Slots l ps) (mem : p ∈ ps) (s : Separate l ps p)
    (hit : startAt p k = some i) (m n : Memory) (h : Dense.visible p m n) :
    init l ps k i m = init l ps k i n := by
  funext a b
  by_cases vis : p.publicCell a b
  · exact Owners.preserves s (k := k) (t := k) (fun _ _ _ => rfl)
      (ok _ mem).toRegion.locations i m n h _ _ vis
  obtain ⟨rfl,inside⟩ := Classical.byContradiction fun no => vis no
  rw [Owners.own l ps ok mem hit m b inside,Owners.own l ps ok mem hit n b inside]
  exact h _ _ (fun bad => p.distinct bad.1.symm)

#print axioms same
#print axioms suffix
#print axioms refreshed
end Optimizer.Sir.Execution.Parallel.Lazy.Reuse

namespace Optimizer.Sir.Execution.Parallel.Lazy.Reuse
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


theorem dormant (off : startAt p k = none) : Sites.used p k = false := by
  unfold startAt owner at off
  cases ev : k.evaluations.findIdx? (uses p) with
  | some i => rw [ev] at off; contradiction
  | none =>
    rw [ev] at off
    have ap : k.applications.findIdx? (uses p) = none := off
    refine List.any_eq_false.mpr fun a m => Bool.eq_false_iff.mp ?_
    exact (List.mem_append.mp m).elim (List.findIdx?_eq_none_iff.mp ev a)
      (List.findIdx?_eq_none_iff.mp ap a)

theorem first_use (length : k.evaluations.length = k.applications.length)
    (hit : startAt p k = some i) :
    i < k.evaluations.length ∧ ∀ a ∈ k.evaluations.take i, uses p a = false := by
  unfold startAt owner at hit
  cases ev : k.evaluations.findIdx? (uses p) with
  | none =>
    rw [ev] at hit
    have ap : k.applications.findIdx? (uses p) = some i := hit
    refine ⟨?_,fun a h => List.findIdx?_eq_none_iff.mp ev a (List.mem_of_mem_take h)⟩
    rw [length]
    exact (List.findIdx?_eq_some_iff_findIdx_eq.mp ap).1
  | some j =>
    rw [ev] at hit
    have eq : j = i := Option.some.inj hit
    subst j
    obtain ⟨bound,start⟩ := List.findIdx?_eq_some_iff_findIdx_eq.mp ev
    refine ⟨bound,?_⟩
    intro a h
    obtain ⟨n,hn,rfl⟩ := List.mem_take_iff_getElem.mp h
    exact ((List.findIdx_eq bound).mp start).2 n (by omega)

theorem lengths (l : Rewrite.Layout) (D : Selection)
    (len : k.evaluations.length = k.applications.length) :
    (Batch.transform l D k).evaluations.length = (Batch.transform l D k).applications.length := by
  simp [Batch.transform,len]

#print axioms dormant
#print axioms first_use
#print axioms lengths
end Optimizer.Sir.Execution.Parallel.Lazy.Reuse

namespace Optimizer.Sir.Execution.Parallel.Lazy.Reuse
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


theorem prior (slots : Slots l ps) {info : Trial.Info} (plain : Basic k)
    (m : a ∈ (base ps k).evaluations.take i)
    (free : ∀ b ∈ k.evaluations.take i, uses p b = false) :
    RelatedOn (Dense.visible p) (executeLane four a) (executeLane four a) := by
  have eq : (base ps k).evaluations.take i = (k.evaluations.take i).map (Plan.lane ps) := by
    simp [base]
  rw [eq] at m
  obtain ⟨b,h,rfl⟩ := List.mem_map.mp m
  have ok := Plan.ordinary_lane (a := b) slots (plain b (List.mem_append_left _
    (List.mem_of_mem_take h)))
  have same : uses p (Plan.lane ps b) = false := (Plan.uses_eq p slots b).trans (free b h)
  exact Dense.stationary (Trial.effects info) _ _ (Discipline.direct info ok)
    ((Sites.unused_iff ok).mpr same)

theorem prefix_ok (info : Trial.Info) (slots : Slots l ps)
    (distinct : (Batch.objects l ps).Nodup) (mem : p ∈ ps) (plain : Basic k)
    (free : ∀ b ∈ k.evaluations.take i, uses p b = false) :
    let xs := Schedule.before four (init l ps k) (base ps k) i
    Chain (Dense.visible p) (Dense.visible p) (Dense.visible p) xs xs := by
  apply Schedule.indexed
  intro a h j
  exact Schedule.prepare_both _ _
    (Owners.preserves (Owners.separate distinct mem) (k := k) (t := k)
      (fun _ _ _ => rfl) (slots _ mem).toRegion.locations j)
    (Sequence.stationary (prior (info := info) slots plain h free))

theorem tail_ok (slots : Slots l ps) (distinct : (Batch.objects l ps).Nodup) (mem : p ∈ ps)
    (hit : startAt p k = some i) (a : Lane Annotated) (rest : List Executable) :
    let xs := Schedule.evaluate four (init l ps k) i a :: rest
    Chain (Dense.visible p) (Dense.visible p) (Dense.visible p) xs xs := by
  have refl (m) : Dense.visible p m m := fun _ _ _ => rfl
  apply suffix refl
  intro Q out
  exact Schedule.prepare_both _ _ (refreshed slots mem (Owners.separate distinct mem) hit)
    (same _ refl out)

#print axioms prior
#print axioms prefix_ok
#print axioms tail_ok
end Optimizer.Sir.Execution.Parallel.Lazy.Reuse

namespace Optimizer.Sir.Execution.Parallel.Lazy.Reuse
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


theorem start_here (info : Trial.Info) (slots : Slots l ps) (distinct : (Batch.objects l ps).Nodup)
    (mem : p ∈ ps) (plain : Basic k) (length : k.evaluations.length = k.applications.length)
    (hit : startAt p k = some i) :
    let xs := Schedule.execute four l ps k
    Chain (Dense.visible p) (Dense.visible p) (Dense.visible p) xs xs := by
  obtain ⟨bound,free⟩ := first_use length hit
  have x : i < (base ps k).evaluations.length := by simpa [base] using bound
  have y : i < (base ps k).applications.length := by simpa [base,← length] using bound
  have eq := Schedule.separate (left := init l ps k) (four := four)
    (k := base ps k) (List.getElem?_eq_getElem x) (List.getElem?_eq_getElem y)
  dsimp only [Schedule.execute]
  rw [eq]
  exact (prefix_ok info slots distinct mem plain free).append (tail_ok slots distinct mem hit _ _)

/-- Even when the pass leaves every operation on this sparse
    object intact, a previous invocation may have redirected stores.
    No private value is read before the entry that refreshes it. -/
theorem idle (slots : Slots l ps) (distinct : (Batch.objects l ps).Nodup)
    (mem : p ∈ ps) (plain : Basic k) (length : k.evaluations.length = k.applications.length)
    (fresh : l.object p.src ∉ Batch.objects l done)
    (off : ∀ i, Trial.chosen l info k i (l.object p.src) = false) :
    Schedule.Step four l info ps done p k := by
  cases hit : startAt p k with
  | none =>
    exact Mixed.idle slots plain (slots _ mem).toRegion.locations
      (Owners.separate distinct mem) fresh (dormant hit) off
  | some i =>
    let D := Batch.restrict l done (Trial.chosen l info k)
    have same := (Owners.prior l D k (Batch.separate fresh _)).trans hit
    have basic : Basic (Batch.transform l D k) := by
      intro a here
      rcases List.mem_append.mp here with left|right
      · obtain ⟨b,h,j,rfl⟩ := Batch.extract left
        exact Batch.ordinary_code _ _ (plain _ (List.mem_append_left _ h))
      · obtain ⟨b,h,j,rfl⟩ := Batch.extract right
        exact Batch.ordinary_code _ _ (plain _ (List.mem_append_right _ h))
    rw [Schedule.Step,Batch.inactive l info p done k off]
    exact start_here info slots distinct mem basic (lengths _ _ length) same

#print axioms start_here
#print axioms idle
end Optimizer.Sir.Execution.Parallel.Lazy.Reuse

namespace Optimizer.Sir.Execution.Parallel.Lazy.Reuse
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


open Visibility
variable {v : Live}

theorem keeps_scratch (l : Rewrite.Layout) (ps : List Range) (k : Kernel Annotated)
    (slot : Discipline.Slot l p) (wide : Scratch.Extends p v) (j : Nat)
    (m n : Memory) (h : Same v m n) :
    Same v (init l ps k j m) (init l ps k j n) := by
  intro a b mem
  unfold init
  split
  · refine h _ _ (wide _ _ fun bad => ?_)
    exact l.distinct _ slot.working (bad.1 ▸ l.to_stable a)
  · exact h _ _ mem

variable (l : Rewrite.Layout) (ps : List Range) (k : Kernel Annotated)

def rest (four : Bool) (j : Nat) (xs ys : List (Lane Annotated)) :=
  xs.mapIdx (fun i => Schedule.evaluate four (init l ps k) (i+j)) ++ ys.map (executeLane four)

/-- Follow the definite-write facts across all evaluations. Opening
    an unrelated sparse object copies a stable address, which is
    always among the public cells of the WORKING object. -/
theorem chain (slot : Discipline.Slot l p) (wide : Scratch.Extends p v) (j : Nat)
    {xs ys : List (Lane Annotated)} (present : xs ++ ys ≠ [])
    (plain : Scratch.ordinary (xs ++ ys)) (safe : Scratch.safeList p v (xs ++ ys)) :
    let us := rest l ps k four j xs ys
    Chain (Dense.visible p) (Same v) (Dense.visible p) us us := by
  induction xs generalizing v j with
  | nil =>
    cases ys with
    | nil => contradiction
    | cons a more => exact Scratch.chain wide plain safe
  | cons a xs ih =>
    have head := Scratch.piece (four := four) a (plain _ List.mem_cons_self) wide safe.1
    have next := Scratch.extends_returned a.unit.unit wide
    have eq : rest l ps k four j (a::xs) ys =
        Schedule.evaluate four (init l ps k) j a :: rest l ps k four (j+1) xs ys := by
      simp [rest,List.mapIdx_cons,Nat.add_assoc,Nat.add_comm 1 j]
    dsimp only
    rw [eq]
    by_cases nil : xs ++ ys = []
    · obtain ⟨rfl,rfl⟩ := List.append_eq_nil_iff.mp nil
      exact .cons (Schedule.prepare_both _ _ (keeps_scratch l ps k slot wide j)
        (head _ next)) .nil
    · exact .cons (Schedule.prepare_both _ _ (keeps_scratch l ps k slot wide j)
        (head _ (fun _ _ m => m))) (ih next (j+1) nil
          (fun _ m => plain _ (List.mem_cons_of_mem _ m)) safe.2)

#print axioms keeps_scratch
#print axioms chain
end Optimizer.Sir.Execution.Parallel.Lazy.Reuse

namespace Optimizer.Sir.Execution.Parallel.Lazy.Reuse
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


theorem dense (slot : Discipline.Slot l p) (plain : Basic (base ps k))
    (safe : Scratch.safeList p p.publicCell (base ps k).units) :
    let xs := Schedule.execute four l ps k
    Chain (Dense.visible p) (Dense.visible p) (Dense.visible p) xs xs := by
  by_cases none : (base ps k).units = []
  · obtain ⟨left,right⟩ := List.append_eq_nil_iff.mp none
    simp only [Schedule.execute,Schedule.lanes,left,right,List.mapIdx_nil,List.map_nil,
      List.append_nil]
    exact .nil
  · exact chain l ps k slot (Scratch.base p) 0 none plain safe

theorem working (slot : Discipline.Slot l p) (slots : Slots l ps) (plain : Basic k)
    (fresh : l.object p.src ∉ Batch.objects l done)
    (safe : Scratch.safeList p p.publicCell (base ps k).units)
    (off : ∀ i, Trial.chosen l info k i (l.object p.src) = false) :
    Schedule.Step four l info ps done p k := by
  let D := Batch.restrict l done (Trial.chosen l info k)
  have free : ∀ i, D i (l.object p.src) = false := Batch.separate fresh _
  rw [Schedule.Step,Batch.inactive l info p done k off,Batch.phase]
  apply dense slot (Schedule.plain_base D slots plain)
  rw [Plan.snapshot D k slots]
  exact Scratch.kernel_list free safe

#print axioms dense
#print axioms working
end Optimizer.Sir.Execution.Parallel.Lazy.Reuse
