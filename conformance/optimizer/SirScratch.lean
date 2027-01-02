import SirLaneSelection

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

/-- A bit is available to a read once its value is independent of
    the initial contents of this object's WORKING slot. -/
def Extends (p : Range) (v : Live) := ∀ a j, p.publicCell a j → v a j

def mark (p : Range) (v : Live) (dst offset bits : Nat) : Live :=
  fun a j => v a j ∨ a = p.src ∧ a = dst ∧ offset ≤ j ∧ j < offset + bits

def add (p : Range) (v : Live) : Instruction w → Live
  | .store a k n .. | .observedStore a k n .. | .commit _ a k n _ => mark p v a k n
  | _ => v

def after (p : Range) (v : Live) (xs : List (Instruction w)) := xs.foldl (add p) v

def ready (p : Range) (v : Live) : List (Instruction w) → Prop
  | [] => True
  | x :: xs => Allowed v (Visibility.reads x) ∧ ready p (add p v x) xs

theorem base (p : Range) : Extends p p.publicCell := fun _ _ h => h

theorem included (p : Range) (ins : Instruction w) (h : v a j) : add p v ins a j := by
  cases ins <;> first | exact h | exact Or.inl h

theorem extends_add (h : Extends p v) (ins : Instruction w) : Extends p (add p v ins) :=
  fun _ _ m => included _ _ (h _ _ m)

theorem extends_after (h : Extends p v) (xs : List (Instruction w)) :
    Extends p (after p v xs) := by
  induction xs generalizing v with
  | nil => exact h
  | cons x xs ih => exact ih (extends_add h x)

#print axioms base
#print axioms included
#print axioms extends_add
#print axioms extends_after
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

theorem store (p : Range) {m m' : Memory} (same : Same v m m')
    (a k n : Nat) (bits : Nat → Cell) :
    Same (mark p v a k n) (Execution.store m a k n bits) (Execution.store m' a k n bits) := by
  rintro x i (old|⟨_,dst,lo,hi⟩)
  · exact same.store _ _ _ _ _ _ old
  simp [Execution.store,dst,lo,hi]

theorem copy (p : Range) {m m' : Memory} (same : Same v m m') {a b k n : Nat}
    (ok : Allowed v (.range a k n)) :
    Same (mark p v b k n) (copied m a b k n) (copied m' a b k n) := by
  rintro x i (old|⟨_,dst,lo,hi⟩)
  · exact (copy_eq same ok).1 _ _ old
  simp [copied,Execution.store,dst,lo,hi,Nat.add_sub_of_le lo,same a i (ok i lo hi)]

theorem instruction (p : Range) (four : Bool) (sg : Nat → Bool) (ins : Instruction w)
    (h : Agree v s t) (ok : Allowed v (Visibility.reads ins)) :
    Match (add p v ins) (execute four sg ins s) (execute four sg ins t) := by
  obtain ⟨events,status,frame⟩ := execute_same four sg ins h ok
  refine ⟨events,status,frame.regs,?_⟩
  cases ins with
  | store | observedStore =>
    simp only [execute,h.regs]
    exact store p h.world _ _ _ _
  | commit => exact copy p h.world ok
  | _ => exact frame.world

#print axioms store
#print axioms copy
#print axioms instruction
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

theorem body_match (four : Bool) (sg : Nat → Bool) (xs : List (Instruction w))
    (plain : ∀ ins ∈ xs, Discipline.ordinary ins) (ok : ready p v xs) (h : Agree v s t) :
    Match (after p v xs) (body four sg xs s) (body four sg xs t) ∧
      (body four sg xs s).2.2 = none := by
  induction xs generalizing s t v with
  | nil => exact ⟨⟨rfl,rfl,h⟩,rfl⟩
  | cons x xs ih =>
    obtain ⟨good,tail⟩ := ok
    obtain ⟨events,status,same⟩ := instruction p four sg x h good
    have next : (execute four sg x s).2.2 = none := by
      have first := plain x List.mem_cons_self
      cases x <;> first | rfl | contradiction
    obtain ⟨rest,done⟩ := ih (fun a m => plain a (List.mem_cons_of_mem _ m)) tail same
    simp only [body,← status,next]
    exact ⟨⟨by rw [events,rest.events],rest.status,rest.frame⟩,done⟩

#print axioms body_match
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

/-- Do not choose a loop bound or require acyclicity. Following
    different branches to a block can give different defined bits. -/
inductive Path (p : Range) (u : FiniteUnit) (v : Live) : Nat → Live → Prop where
  | entry : Path p u v u.code.entry v
  | step {i r b e} (path : Path p u v i r) (block : u.code.blocks i = some b)
      (edge : e ∈ successors b.term) : Path p u v e.target (after p r b.instructions)

def Safe (p : Range) (v : Live) (u : FiniteUnit) :=
  ∀ i r, Path p u v i r → ∀ b, u.code.blocks i = some b → ready p r b.instructions

/-- A bit is available after a normal return precisely when all
    syntactic return paths leave it available. An error has no successor. -/
def returned (p : Range) (v : Live) (u : FiniteUnit) : Live :=
  fun a j => ∀ i r, Path p u v i r → ∀ b, u.code.blocks i = some b →
    b.term = .ret → after p r b.instructions a j

theorem extends_path (init : Extends p v) (path : Path p u v pc r) : Extends p r := by
  induction path with
  | entry => exact init
  | step _ _ _ ih => exact extends_after ih _

theorem extends_returned (u : FiniteUnit) (init : Extends p v) : Extends p (returned p v u) := by
  intro a i pub _ _ path b _ _
  exact extends_after (extends_path init path) b.instructions a i pub

def relation (p : Range) (v : Live) (u : FiniteUnit)
    (i : Nat) (s : Frame u.code.width) (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ ∃ r, Path p u v i r ∧ Agree r s t

theorem expose (init : Extends p v) {x y : Memory} (h : Same v x y) : Dense.visible p x y :=
  fun a i visible => h a i (init a i visible)

#print axioms extends_path
#print axioms extends_returned
#print axioms expose
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

variable {out : Live}

theorem leaving {b} (init : Extends p v)
    (weak : ∀ a j, out a j → returned p v u a j)
    (path : Path p u v pc r) (hb : u.code.blocks pc = some b)
    {s t : Frame u.code.width} (h : Agree (after p r b.instructions) s t)
    {status : Status} (done : choose b.term s = .inr status) :
    Sequence.leaving (Dense.visible p) (Same out) status s.world t.world := by
  have pub := expose (extends_after (extends_path init path) b.instructions) h.world
  cases ht : b.term <;> rw [ht] at done <;> cases done
  · exact fun a j m => h.world a j (weak a j m _ _ path b hb ht)
  · exact pub

theorem edge {b} (init : Extends p v)
    (weak : ∀ a j, out a j → returned p v u a j)
    (path : Path p u v pc r) (hb : u.code.blocks pc = some b)
    {s t : Frame u.code.width} (h : Agree (after p r b.instructions) s t) :
    Sequence.Next (Dense.visible p) (Same out) (relation p v u)
      (finish u.code b.term s) (finish u.code b.term t) := by
  have eq : choose b.term t = choose b.term s := by
    generalize b.term = term
    cases term <;> simp only [choose,h.regs]
  simp only [finish,eq]
  cases choice : choose b.term s with
  | inr status => exact .exit status (leaving init weak path hb h choice)
  | inl e =>
    have follow := choose_mem choice
    obtain ⟨_,ht,fit⟩ := FiniteUnit.target_block hb follow
    obtain ⟨_,_,left,right,next⟩ := transfer_eq fit h h
    simp only [ht,Option.bind_some,left,right]
    exact .go ⟨rfl,_,.step path hb follow,next⟩

#print axioms leaving
#print axioms edge
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

theorem piece (a : Lane Annotated) (plain : Discipline.ordinaryUnit a.unit.unit)
    (init : Extends p v) (ok : Safe p v a.unit.unit) (out : Live)
    (weak : ∀ x j, out x j → returned p v a.unit.unit x j) :
    Sequence.Piece (Dense.visible p) (Same v) (Same out)
      (Sequence.executeLane four a) (Sequence.executeLane four a) := by
  refine ⟨relation p v a.unit.unit,rfl,?_,?_⟩
  · intro m n h _
    exact ⟨rfl,v,.entry,rfl,h⟩
  rintro pc s _ t ⟨rfl,r,path,h⟩
  simp only [Sequence.executeLane,lower]
  cases hb : a.unit.unit.code.blocks pc with
  | none => exact ⟨rfl,.exit _ (expose (extends_path init path) h.world)⟩
  | some b =>
    have inside : ∀ ins ∈ b.instructions, Discipline.ordinary ins :=
      fun ins m => plain ins (Access.contains hb m)
    obtain ⟨⟨events,status,same⟩,done⟩ := body_match four a.unit.unit.code.signed
      b.instructions inside (ok _ _ path b hb) h
    refine ⟨events,?_⟩
    simp only [← status,done]
    exact edge init weak path hb same

def safeList (p : Range) (v : Live) : List (Lane Annotated) → Prop
  | [] => True
  | a :: xs => Safe p v a.unit.unit ∧ safeList p (returned p v a.unit.unit) xs

def ordinary (xs : List (Lane Annotated)) := ∀ a ∈ xs, Discipline.ordinaryUnit a.unit.unit

theorem front {xs ys} (ok : safeList p v (xs ++ ys)) : safeList p v xs := by
  induction xs generalizing v with
  | nil => trivial
  | cons a xs ih => exact ⟨ok.1,ih ok.2⟩

#print axioms piece
#print axioms front
end Optimizer.Sir.Execution.Parallel.Scratch

namespace Optimizer.Sir.Execution.Parallel.Scratch
open Optimization Visibility
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {a j k n pc : Nat} {four : Bool}
variable {v r : Live} {s t : Frame w} {u : FiniteUnit}

/-- A return from one unit can supply a bit needed in the next.
    Forget private state when leaving the whole list, and on any
    abnormal termination. -/
theorem chain {a : Lane Annotated} {xs} (init : Extends p v)
    (plain : ordinary (a :: xs)) (ok : safeList p v (a :: xs)) :
    Sequence.Chain (Dense.visible p) (Same v) (Dense.visible p)
      ((a :: xs).map (Sequence.executeLane four)) ((a :: xs).map (Sequence.executeLane four)) := by
  induction xs generalizing a v with
  | nil =>
    exact .cons (piece a (plain _ List.mem_cons_self) init ok.1 p.publicCell
      (extends_returned _ init)) .nil
  | cons b xs ih =>
    exact .cons (piece a (plain _ List.mem_cons_self) init ok.1 _ (fun _ _ m => m))
      (ih (extends_returned _ init) (fun _ m => plain _ (List.mem_cons_of_mem _ m)) ok.2)

theorem surrounding {xs} (plain : ordinary xs) (ok : safeList p p.publicCell xs) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (xs.map (Sequence.executeLane four)) (xs.map (Sequence.executeLane four)) := by
  cases xs with
  | nil => exact .nil
  | cons => exact chain (base _) plain ok

#print axioms chain
#print axioms surrounding
end Optimizer.Sir.Execution.Parallel.Scratch
