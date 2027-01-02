import SirScratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}

theorem remote (h : Extends p v) (away : a ≠ p.src) (j : Nat) : v a j :=
  h a j fun inside => away inside.1

theorem keep_mark (away : a ≠ p.src) : mark p v a k n = v := by
  funext b j
  exact propext ⟨fun h => h.elim id (fun x => (away (x.2.1.symm.trans x.1)).elim), Or.inl⟩

theorem different (free : d (l.object p.src) = false) (a : Nat) :
    Rewrite.address l d a = a ∨ a ≠ p.src ∧ Rewrite.address l d a ≠ p.src := by
  by_cases same : l.object a = l.object p.src
  · exact .inl (Batch.untouched free same)
  refine .inr ⟨fun e => same (e ▸ rfl),fun e => same ?_⟩
  rw [← Rewrite.object l d a,e]

theorem mark_address (free : d (l.object p.src) = false) (a : Nat) :
    mark p v (Rewrite.address l d a) k n = mark p v a k n := by
  rcases different free a with same|⟨old,new⟩
  · rw [same]
  rw [keep_mark new,keep_mark old]

theorem omitted (free : d (l.object p.src) = false) (drop : Rewrite.keep l d a b = false) :
    a ≠ p.src ∧ b ≠ p.src := by
  obtain ⟨first,last⟩ := Batch.mismatch _ _ free drop
  exact ⟨fun e => first (e ▸ rfl),fun e => last (e ▸ rfl)⟩

theorem add_edit (free : d (l.object p.src) = false) (ins : Instruction w) :
    ((Rewrite.instruction l d ins).map (add p v)).getD v = add p v ins := by
  cases ins with
  | commit a b =>
    cases h : Rewrite.keep l d a b
    · simp [Rewrite.instruction,h,add,keep_mark (omitted free h).2]
    · simp [Rewrite.instruction,h]
  | store | observedStore =>
    simp [Rewrite.instruction,Projected.Lanes.Edit.retainAccess,add,mark_address free]
  | _ => rfl

#print axioms remote
#print axioms keep_mark
#print axioms different
#print axioms mark_address
#print axioms omitted
#print axioms add_edit
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}

theorem allow_edit (free : d (l.object p.src) = false) (init : Extends p v)
    {ins y : Instruction w} (ok : Allowed v (Visibility.reads ins))
    (move : Rewrite.instruction l d ins = some y) : Allowed v (Visibility.reads y) := by
  cases ins with
  | load dst a k =>
    simp [Rewrite.instruction,Projected.Lanes.Edit.retainAccess] at move
    subst y
    rcases different free a with same|away
    · rw [same]; exact ok
    exact fun j _ _ => remote init away.2 j
  | observedStore a k n src fit tr sites =>
    simp [Rewrite.instruction,Projected.Lanes.Edit.retainAccess] at move
    subst y
    rcases different free a with same|away
    · rw [same]; exact ok
    rw [Visibility.reads]
    split
    · exact remote init away.2
    · trivial
  | commit =>
    simp only [Rewrite.instruction] at move
    split at move
    · cases move; exact ok
    · contradiction
  | store =>
    simp [Rewrite.instruction,Projected.Lanes.Edit.retainAccess] at move
    subst y; trivial
  | _ =>
    simp [Rewrite.instruction,Projected.Lanes.Edit.retainOther] at move
    subst y
    exact ok

theorem add_some (free : d (l.object p.src) = false) {ins y : Instruction w}
    (h : Rewrite.instruction l d ins = some y) : add p v y = add p v ins := by
  have eq := add_edit (v := v) free ins
  rw [h] at eq
  exact eq

theorem add_none (free : d (l.object p.src) = false) {ins : Instruction w}
    (h : Rewrite.instruction l d ins = none) : v = add p v ins := by
  have eq := add_edit (v := v) free ins
  rw [h] at eq
  exact eq

#print axioms allow_edit
#print axioms add_some
#print axioms add_none
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}

theorem marks (free : d (l.object p.src) = false) (xs : List (Instruction w)) :
    after p v (Batch.changeCode l d xs) = after p v xs := by
  unfold Batch.changeCode
  induction xs generalizing v with
  | nil => rfl
  | cons ins xs ih =>
    rw [List.filterMap_cons]
    cases h : Rewrite.instruction l d ins with
    | none =>
      change after _ v _ = after _ (add p v ins) xs
      rw [← add_none free h,ih]
    | some y =>
      change after _ (add p v y) _ = after _ (add p v ins) xs
      rw [add_some free h,ih]

theorem reads_edit (free : d (l.object p.src) = false) (init : Extends p v)
    {xs : List (Instruction w)} (ok : ready p v xs) : ready p v (Batch.changeCode l d xs) := by
  unfold Batch.changeCode
  induction xs generalizing v with
  | nil => trivial
  | cons ins xs ih =>
    obtain ⟨head,tail⟩ := ok
    have next := ih (extends_add init ins) tail
    rw [List.filterMap_cons]
    cases h : Rewrite.instruction l d ins with
    | none =>
      rw [← add_none free h] at next
      exact next
    | some y =>
      refine ⟨allow_edit free init head h,?_⟩
      rw [add_some free h]
      exact next

#print axioms marks
#print axioms reads_edit
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}

theorem path_edit (free : d (l.object p.src) = false) (path : Path p u v pc r) :
    Path p (Rewrite.unit l d u) v pc r := by
  induction path with
  | entry => exact .entry
  | @step i r b e _ hb hit ih =>
    have here : (Rewrite.unit l d u).code.blocks i = some (Batch.edit l d b) := by
      rw [Batch.blocks,hb]; rfl
    rw [← marks free b.instructions]
    exact .step ih here hit

theorem restore (free : d (l.object p.src) = false) (path : Path p (Rewrite.unit l d u) v pc r) :
    Path p u v pc r := by
  induction path with
  | entry => exact .entry
  | @step i r b e _ hb hit ih =>
    rw [Batch.blocks] at hb
    obtain ⟨old,src,rfl⟩ := Option.map_eq_some_iff.mp hb
    change Path _ _ _ _ (after p r (Batch.changeCode l d old.instructions))
    rw [marks free]
    exact .step ih src hit

theorem safe_edit (free : d (l.object p.src) = false) (init : Extends p v) (ok : Safe p v u) :
    Safe p v (Rewrite.unit l d u) := by
  intro pc r live b h
  rw [Batch.blocks] at h
  obtain ⟨old,src,rfl⟩ := Option.map_eq_some_iff.mp h
  have path := restore free live
  exact reads_edit free (extends_path init path) (ok _ _ path old src)

#print axioms path_edit
#print axioms restore
#print axioms safe_edit
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}

theorem same_returns (free : d (l.object p.src) = false) :
    returned p v (Rewrite.unit l d u) = returned p v u := by
  funext a j
  apply propext
  constructor
  · intro h i r path b hb term
    have here : (Rewrite.unit l d u).code.blocks i = some (Batch.edit l d b) := by
      rw [Batch.blocks,hb]; rfl
    rw [← marks free b.instructions]
    exact h i r (path_edit free path) _ here term
  · intro h i r path b hb term
    rw [Batch.blocks] at hb
    obtain ⟨old,src,rfl⟩ := Option.map_eq_some_iff.mp hb
    change after p r (Batch.changeCode l d old.instructions) a j
    rw [marks free]
    exact h i r (restore free path) old src term

variable (l : Rewrite.Layout) (D : Batch.Selection)

def edits (xs : List (Lane Annotated)) := xs.mapIdx fun i => Batch.revised l (D i)

theorem cons (a : Lane Annotated) (xs) :
    edits l D (a :: xs) = Batch.revised l (D 0) a :: edits l (fun j => D (j+1)) xs :=
  List.mapIdx_cons

theorem part {xs ys zs : List (Lane Annotated)}
    (tail : ∀ v, Extends p v → safeList p v ys → safeList p v zs)
    (free : ∀ i, D i (l.object p.src) = false) (init : Extends p v)
    (ok : safeList p v (xs ++ ys)) : safeList p v (edits l D xs ++ zs) := by
  induction xs generalizing v D with
  | nil => exact tail v init ok
  | cons a xs ih =>
    rw [cons,List.cons_append]
    refine ⟨safe_edit (free 0) init ok.1,?_⟩
    change safeList p (returned p v (Rewrite.unit l (D 0) a.unit.unit)) _
    rw [same_returns (free 0)]
    exact ih _ (fun j => free (j+1)) (extends_returned _ init) ok.2

#print axioms same_returns
#print axioms cons
#print axioms part
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}
open Projected.Lanes
variable {l : Rewrite.Layout} {d : Batch.Mask} {i b : Nat}

variable {src : Kernel Annotated} {D : Batch.Selection}

theorem one_list (free : ∀ i, D i (l.object p.src) = false) (init : Extends p v)
    {xs} (ok : safeList p v xs) : safeList p v (edits l D xs) := by
  have more : safeList p v (xs ++ []) := by simpa using ok
  have moved := part l D (zs := []) (fun _ _ h => h) free init more
  simpa using moved

theorem kernel_list (free : ∀ i, D i (l.object p.src) = false)
    (ok : safeList p p.publicCell src.units) :
    safeList p p.publicCell (Batch.snapshot l D src).units :=
  part l D (xs := src.evaluations) (ys := src.applications)
    (fun _ init h => one_list free init h) free (base p) ok

#print axioms one_list
#print axioms kernel_list
end Optimizer.Sir.Execution.Parallel.Scratch
