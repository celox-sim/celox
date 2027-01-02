import SirSparseLift

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


def alter (ps : List Range) (ins : Instruction w) := ps.foldl (fun x p => marker p x) ins

theorem as_map (ps : List Range) (xs : List (Instruction w)) :
    expand ps xs = xs.map (alter ps) := by
  induction ps generalizing xs with
  | nil => exact (List.map_id xs).symm
  | cons p ps ih =>
    change expand ps (decode p xs) = _
    rw [ih,decode,List.map_map]
    rfl

theorem preserved (ps : List Range) (ins : Instruction w)
    (skip : ∀ a b k n tr, ins ≠ .commit a b k n tr) : alter ps ins = ins := by
  have same (p : Range) : marker p ins = ins := by
    cases ins <;> first | rfl | exact False.elim (skip _ _ _ _ _ rfl)
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    change alter ps (marker p ins) = ins
    rw [same,ih]

def Slots (l : Rewrite.Layout) (ps : List Range) := ∀ q ∈ ps, Sites.Slot l q

theorem commit (ok : Slots l ps) (a b k n : Nat) (tr) :
    ∃ m, alter ps (w := w) (.commit a b k n tr) = .commit a b k m tr := by
  induction ps generalizing n with
  | nil => exact ⟨_,rfl⟩
  | cons p ps ih =>
    have tail : Slots l ps := fun q h => ok q (List.mem_cons_of_mem _ h)
    change ∃ m, alter ps (marker p (.commit a b k n tr)) = _
    cases k <;> cases tr <;> try exact ih tail n
    simp only [marker,(ok _ List.mem_cons_self).origin]
    split <;> apply ih tail

theorem shape (ok : Slots l ps) (ins : Instruction w) :
    alter ps ins = ins ∨ ∃ a b k n m tr,
      ins = .commit a b k n tr ∧ alter ps ins = .commit a b k m tr := by
  cases ins with
  | commit a b k n tr =>
    obtain ⟨m,eq⟩ := commit (w := w) ok a b k n tr
    exact .inr ⟨_,_,_,_,_,_,rfl,eq⟩
  | _ => exact .inl (preserved _ _ (by simp))

#print axioms as_map
#print axioms preserved
#print axioms commit
#print axioms shape
end Optimizer.Sir.Execution.Parallel.Lazy.Plan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


def lane (ps : List Range) (a : Lane Annotated) : Lane Annotated :=
  ⟨a.lane,⟨revised (expand ps) a.unit.unit,Batch.conservative _⟩⟩

def base (ps : List Range) (k : Kernel Annotated) : Kernel Annotated :=
  ⟨k.evaluations.map (lane ps),k.applications.map (lane ps)⟩

theorem rows (ps : List Range) (u : FiniteUnit) {α : Type}
    (f : Nat → Block u.code.width → List α) :
    (revised (expand ps) u).rows f = u.rows fun pc b => f pc (decoded (expand ps) b) := by
  simp only [FiniteUnit.rows,revised,Visibility.apply,Visibility.rewrite,Option.map_map]
  rfl

theorem code (ps : List Range) (u : FiniteUnit) :
    Access.code (revised (expand ps) u) = (Access.code u).map (alter ps) := by
  rw [Access.code,rows,Access.code]
  unfold FiniteUnit.rows
  induction u.keys with
  | nil => rfl
  | cons pc xs ih =>
    rw [List.flatMap_cons,List.flatMap_cons,List.map_append,ih]
    cases u.code.blocks pc with
    | none => rfl
    | some b =>
      simp only [Option.map_some,Option.getD_some,decoded,as_map]
      rfl

theorem ordinary_lane (ok : Slots l ps) (basic : ordinaryUnit a.unit.unit) :
    ordinaryUnit (lane ps a).unit.unit := by
  change ordinaryUnit (revised (expand ps) a.unit.unit)
  unfold ordinaryUnit
  rw [code]
  intro ins m
  obtain ⟨x,h,rfl⟩ := List.mem_map.mp m
  rcases shape ok x with same|⟨_,_,_,_,_,_,_,edited⟩
  · rw [same]; exact basic x h
  · rw [edited]; trivial

theorem basic (ok : Slots l ps) (plain : Basic k) : Basic (base ps k) := by
  intro a m
  have all : (base ps k).units = k.units.map (lane ps) := by
    simp only [base,Kernel.units,List.map_append]
  rw [all] at m
  obtain ⟨b,hit,rfl⟩ := List.mem_map.mp m
  exact ordinary_lane ok (plain _ hit)

#print axioms rows
#print axioms code
#print axioms ordinary_lane
#print axioms basic
end Optimizer.Sir.Execution.Parallel.Lazy.Plan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem test (ok : Slots l ps) (a : Lane Annotated)
    (f : Instruction a.unit.unit.code.width → Bool)
    (width : ∀ x y k m n tr, f (.commit x y k m tr) = f (.commit x y k n tr)) :
    (Access.code (lane ps a).unit.unit).any f = (Access.code a.unit.unit).any f := by
  change (Access.code (revised (expand ps) a.unit.unit)).any f = _
  rw [code]
  change ((Access.code a.unit.unit).map (alter ps)).any f = _
  rw [List.any_map]
  have eq : (fun ins => f (alter ps ins)) = f := by
    funext ins
    rcases shape ok ins with same|⟨_,_,_,_,_,_,rfl,edit⟩
    · exact congrArg f same
    · rw [edit]; exact width ..
  exact congrArg (List.any (Access.code a.unit.unit)) eq

variable (o : Nat)

theorem users (ok : Slots l ps) (a : Lane Annotated) :
    Access.directUsers l.toGraph o (lane ps a) = Access.directUsers l.toGraph o a :=
  test ok a _ fun _ _ _ _ _ _ => rfl

theorem publishes (ok : Slots l ps) (a : Lane Annotated) :
    Access.publishes l.toGraph o (lane ps a) = Access.publishes l.toGraph o a :=
  test ok a _ fun _ _ _ _ _ _ => rfl

theorem touches (ok : Slots l ps) (plain : ordinaryUnit a.unit.unit) :
    Access.touches l.toGraph (Trial.effects info) o (lane ps a) =
      Access.touches l.toGraph (Trial.effects info) o a := by
  rw [Batch.as_probe l o info (u := lane ps a) (ordinary_lane ok plain),
    Batch.as_probe l o info plain]
  exact test ok a _ fun _ _ _ _ _ _ => rfl

theorem uses_eq (p : Range) (ok : Slots l ps) (a : Lane Annotated) :
    uses p (lane ps a) = uses p a :=
  test ok a _ fun _ _ _ _ _ _ => rfl

#print axioms test
#print axioms users
#print axioms publishes
#print axioms touches
#print axioms uses_eq
end Optimizer.Sir.Execution.Parallel.Lazy.Plan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem effect_free (ok : Slots l ps) (plain : ordinaryUnit a.unit.unit)
    (safe : canFail a.unit = false) : canFail (lane ps a).unit = false := by
  change ((revised (expand ps) a.unit.unit).rows fun _ b =>
    [canStop (Batch.conservative _) b]).any id = false
  rw [rows,List.any_eq_false]
  intro x mem
  obtain ⟨pc,_,m⟩ := List.mem_flatMap.mp mem
  cases hb : a.unit.unit.code.blocks pc with
  | none => simp [hb] at m
  | some b =>
    simp only [hb,Option.map_some,Option.getD_some,List.mem_singleton] at m
    subst x
    have survives : (lane ps a).unit.unit.code.blocks pc = some (decoded (expand ps) b) := by
      change (a.unit.unit.code.blocks pc).map _ = _
      rw [hb]
      rfl
    simp only [id_eq,canStop,Window.failedCall,Bool.not_eq_true,Bool.or_eq_false_iff]
    refine ⟨(block_clear _ safe hb).1,?_⟩
    apply List.any_eq_false.mpr
    intro y hit
    obtain ⟨ins,here,rfl⟩ := List.mem_map.mp hit
    exact Bool.eq_false_iff.mp
      (Batch.failure_free (ordinary_lane (a := a) ok plain _ (Access.contains survives here)))

theorem window (ok : Slots l ps) (plain : Basic k) (win : inWindow k i) :
    inWindow (base ps k) i := by
  obtain ⟨length,lt,all⟩ := (inWindow_iff ..).mp win
  apply (inWindow_iff ..).mpr
  refine ⟨by simpa [base] using length,by simpa [base] using lt,?_⟩
  intro a m
  have eq : between (base ps k) i = (between k i).map (lane ps) := by
    simp [base,between]
  rw [eq] at m
  obtain ⟨b,h,rfl⟩ := List.mem_map.mp m
  exact effect_free ok (plain _ (Access.in_kernel _ _ h)) (all b h)

#print axioms effect_free
#print axioms window
end Optimizer.Sir.Execution.Parallel.Lazy.Plan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem counts (o : Nat) (ok : Slots l ps) :
    Access.stagedPairs l.toGraph o (base ps k) = Access.stagedPairs l.toGraph o k := by
  simp only [Access.stagedPairs,Window.scanLeft,Window.scanRight,Access.part,base,
    List.map_map,Function.comp_def,users _ ok]

theorem touches_list (o : Nat) (ok : Slots l ps) {xs : List (Lane Annotated)}
    (plain : ∀ a ∈ xs, ordinaryUnit a.unit.unit) :
    (xs.map (lane ps)).map (Access.touches l.toGraph (Trial.effects info) o) =
      xs.map (Access.touches l.toGraph (Trial.effects info) o) := by
  rw [List.map_map]
  exact List.map_congr_left fun a m => touches o ok (plain a m)

theorem allowed_again (ok : Slots l ps) (plain : Basic k)
    (h : Access.allowed l.toGraph (Trial.effects info) o k i) :
    Access.allowed l.toGraph (Trial.effects info) o (base ps k) i := by
  rw [Access.allowed] at h ⊢
  rw [counts _ ok,(Batch.all_known l _ info o (basic ok plain)).2]
  rw [(Batch.all_known l _ info o plain).2] at h
  unfold base
  rw [touches_list o ok (xs := k.evaluations) (fun a m => plain a (List.mem_append_left _ m)),
    touches_list o ok (xs := k.applications) (fun a m => plain a (List.mem_append_right _ m))]
  exact h

theorem candidate (ok : Slots l ps) (plain : Basic k)
    (h : Access.candidate l.toGraph (Trial.effects info) o k i) :
    Access.candidate l.toGraph (Trial.effects info) o (base ps k) i := by
  obtain ⟨win,_,⟨ap,y,pub⟩,_⟩ := Access.conditions _ _ _ _ _ h
  have allow := (Bool.and_eq_true_iff.mp h).2
  simp only [Access.candidate,Bool.and_eq_true,Window.right,Access.part]
  refine ⟨⟨⟨window ok plain win,(Batch.all_known l _ info o (basic ok plain)).1⟩,?_⟩,
    allowed_again ok plain allow⟩
  have here : (base ps k).applications[i]? = some (lane ps ap) := by simp [base,y]
  rw [here]
  exact (publishes o ok ap).trans pub

#print axioms counts
#print axioms touches_list
#print axioms allowed_again
#print axioms candidate
end Optimizer.Sir.Execution.Parallel.Lazy.Plan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


variable (d : Mask)

theorem rewrite (ok : Slots l ps) (ins : Instruction w) :
    Rewrite.instruction l d (alter ps ins) =
      (Rewrite.instruction l d ins).map (alter ps) := by
  cases ins with
  | commit a b k n tr =>
    obtain ⟨m,h⟩ := commit (w := w) ok a b k n tr
    rw [h,Rewrite.instruction,Rewrite.instruction]
    split <;> simp [h]
  | _ =>
    rw [preserved ps]
    · change some _ = some (alter ps _)
      rw [preserved ps]
      simp
    · simp

theorem commute (ok : Slots l ps) (xs : List (Instruction w)) :
    expand ps (Batch.changeCode l d xs) = Lift.changes l ps d xs := by
  simp only [Lift.changes,Batch.changeCode,as_map,List.filterMap_map,List.map_filterMap,
    Function.comp_def,rewrite d ok]

theorem commute_unit (ok : Slots l ps) (u : FiniteUnit) :
    revised (expand ps) (Rewrite.unit l d u) = Rewrite.unit l d (revised (expand ps) u) := by
  rw [← Lift.unit]
  have ext (a b : FiniteUnit) (v : a.code = b.code) (h : a.keys = b.keys) : a = b := by
    cases a; cases b
    cases v; cases h
    rfl
  refine ext _ _ ?_ rfl
  suffices (revised (expand ps) (Rewrite.unit l d u)).code.blocks =
      (revised (Lift.changes l ps d) u).code.blocks from
    congrArg (fun blocks => {u.code with blocks}) this
  funext pc
  simp only [revised,Rewrite.unit,Visibility.apply,Visibility.rewrite,Option.map_map]
  cases u.code.blocks pc with
  | none => rfl
  | some b =>
    have h := commute d ok b.instructions
    exact congrArg (fun xs => some {b with instructions := xs}) h

#print axioms rewrite
#print axioms commute
#print axioms commute_unit
end Optimizer.Sir.Execution.Parallel.Lazy.Plan

namespace Optimizer.Sir.Execution.Parallel.Lazy.Plan
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Lift (expand revised)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}


theorem commute_lane (d : Mask) (ok : Slots l ps) (a : Lane Annotated) :
    lane ps (Rewrite.lane l d a) = Rewrite.lane l d (lane ps a) := by
  have ext {u v : FiniteUnit} (eq : u = v) :
      Annotated.mk u (Batch.conservative _) = Annotated.mk v (Batch.conservative _) := by
    cases eq
    rfl
  exact congrArg (Lane.mk a.lane) (ext (commute_unit d ok _))

variable (D : Selection) (k : Kernel Annotated)

theorem commute_kernel (ok : Slots l ps) :
    base ps (Batch.transform l D k) = Batch.transform l D (base ps k) := by
  apply Dense.ext
  intro i
  simp only [base,Batch.transform,Rewrite.atPair,List.getElem?_map,List.getElem?_mapIdx,
    Option.map_map,Function.comp_def,commute_lane _ ok]

theorem same_tags (ps : List Range) : Batch.tag (base ps k) = base ps k := by
  simp only [Batch.tag,base,List.map_map]
  rfl

theorem snapshot (ok : Slots l ps) :
    base ps (Batch.transform l D k) = Batch.snapshot l D (base ps k) := by
  rw [Batch.snapshot_eq,← commute_kernel D k ok,same_tags]

theorem prior_candidate (ok : Slots l ps) (plain : Basic k) (free : ∀ j, D j o = false)
    (h : Access.candidate l.toGraph (Trial.effects info) o k i) :
    Access.candidate l.toGraph (Trial.effects info) o (base ps (Batch.transform l D k)) i := by
  rw [snapshot D k ok]
  exact Batch.still_candidate _ _ _ free (basic ok plain) (candidate ok plain h)

theorem commute_pair (d : Mask) (i : Nat) (ok : Slots l ps) :
    base ps (Rewrite.pair l d k i) = Rewrite.pair l d (base ps k) i := by
  apply Dense.ext
  intro j
  by_cases same : i = j
  · subst j
    simp only [base,Rewrite.atPair,Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,
      Window.writeApplication,List.getElem?_modify_eq,List.getElem?_map]
    cases k.evaluations[i]? <;> cases k.applications[i]? <;> simp [commute_lane _ ok]
  · simp only [base,Rewrite.atPair,Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,
      Window.writeApplication,List.getElem?_modify_ne _ _ same,List.getElem?_map]

theorem indexed (ok : Slots l ps) {ev ap : Lane Annotated}
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    (base ps (Batch.transform l D k)).evaluations[i]? =
      some (Batch.revised l (D i) (lane ps ev)) ∧
    (base ps (Batch.transform l D k)).applications[i]? =
      some (Batch.revised l (D i) (lane ps ap)) := by
  rw [snapshot D k ok]
  exact Batch.indexed _ _ _ (by simp [base,x]) (by simp [base,y])

#print axioms commute_lane
#print axioms commute_kernel
#print axioms same_tags
#print axioms snapshot
#print axioms prior_candidate
#print axioms commute_pair
#print axioms indexed
end Optimizer.Sir.Execution.Parallel.Lazy.Plan
