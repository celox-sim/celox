import SirLaneComposition
import SirLaneDiscipline

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

/-- Rewriting other absolute objects can delete a transfer or
    redirect a memory operand. In both cases the affected instruction
    must decode as Other for the object currently under consideration. -/
inductive Change (l : Rewrite.Layout) (p : Range) (ins : Instruction w) :
    Option (Instruction w) → Prop where
  | unchanged : Change l p ins (some ins)
  | drop (old : Action.decode p ins = .other ins) : Change l p ins none
  | move {y : Instruction w} (old : Action.decode p ins = .other ins)
      (new : Action.decode p y = .other y) (legal : Discipline.checked l p y) :
      Change l p ins (some y)

theorem separate_object (sameKey : l.object p.dst = l.object p.src)
    (diff : l.object a ≠ l.object p.src) : Remote l p a :=
  ⟨fun h => diff (h ▸ rfl),fun h => diff (h ▸ sameKey),
    Bool.eq_false_iff.mpr fun h => diff (of_decide_eq_true ((Rewrite.chosen_iff ..).mp h).2)⟩

variable (sameKey : l.object p.dst = l.object p.src) (free : d (l.object p.src) = false)

theorem untouched {a : Nat} (free : d (l.object p.src) = false)
    (same : l.object a = l.object p.src) : Rewrite.address l d a = a :=
  Rewrite.not_chosen l d (same.symm ▸ free)

include sameKey free

theorem independent_commit {tr : List Trigger} :
    let ins := Instruction.commit (width := w) a b k n tr
    Change l p ins (Rewrite.instruction l d ins) := by
  simp only [Rewrite.instruction]
  split
  · exact .unchanged
  · rename_i h
    obtain ⟨changed,_,_⟩ := (Rewrite.omitted l d _ _).mp (Bool.eq_false_iff.mpr h)
    have ha := separate_object sameKey (a := a) fun same =>
      Bool.false_ne_true (free.symm.trans (same ▸ changed))
    exact .drop (by cases tr <;> simp [Action.decode,ha.src,ha.dst])

omit free in
theorem moved (d : Mask) {a : Nat} (diff : l.object a ≠ l.object p.src) :
    Remote l p a ∧ Remote l p (Rewrite.address l d a) :=
  ⟨separate_object sameKey diff,separate_object sameKey (by rw [Rewrite.object]; exact diff)⟩

#print axioms separate_object
#print axioms untouched
#print axioms independent_commit
#print axioms moved
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

variable (sameKey : l.object p.dst = l.object p.src) (free : d (l.object p.src) = false)
include sameKey free

theorem change (ins : Instruction w) :
    Change l p ins (Rewrite.instruction l d ins) := by
  cases ins with
  | commit => exact independent_commit sameKey free
  | load r addr off =>
    by_cases same : l.object addr = l.object p.src
    · rw [Rewrite.instruction,untouched free same]
      exact .unchanged
    obtain ⟨before,after⟩ := moved sameKey d same
    exact .move (by simp [Action.decode,before.src,before.dst])
      (by simp [Action.decode,after.src,after.dst]) (Discipline.load after)
  | store addr off n r fit =>
    by_cases same : l.object addr = l.object p.src
    · rw [Rewrite.instruction,untouched free same]
      exact .unchanged
    obtain ⟨before,after⟩ := moved sameKey d same
    exact .move (by simp [Action.decode,before.src]) (by simp [Action.decode,after.src])
      (Discipline.store after fit)
  | observedStore addr off n r fit tr sites =>
    by_cases same : l.object addr = l.object p.src
    · rw [Rewrite.instruction,untouched free same]
      exact .unchanged
    exact .move rfl rfl (Discipline.observed (moved sameKey d same).2 fit)
  | _ => exact .unchanged

theorem local_check {xs : List (Instruction w)} (legal : ∀ ins ∈ xs, Discipline.checked l p ins)
    {out} (mem : out ∈ xs.filterMap (Rewrite.instruction l d)) :
    Discipline.checked l p out := by
  obtain ⟨ins,m,eq⟩ := List.mem_filterMap.mp mem
  have c := change sameKey free ins
  rw [eq] at c
  cases c with
  | unchanged => exact legal _ m
  | move _ _ ok => exact ok

#print axioms change
#print axioms local_check
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

def changeCode (l : Rewrite.Layout) (d : Mask) (xs : List (Instruction w)) :=
  xs.filterMap (Rewrite.instruction l d)

def actions (p : Range) (xs : List (Instruction w)) := ops (script p xs)

theorem head (ins : Instruction w) (xs : List (Instruction w)) :
    actions p (ins::xs) = (Action.decode p ins).op :: actions p xs := rfl

theorem ignore (ins : Instruction w) (same : Action.decode p ins = .other ins)
    (xs : List (Instruction w)) :
    walk j (actions p (ins :: xs)) x = walk j (actions p xs) x ∧
    ready j (actions p (ins :: xs)) x = ready j (actions p xs) x := by
  simp [head,same,walk,ready,Op.next,Op.ready,Op.hit,Action.op]

theorem evolution (sameKey : l.object p.dst = l.object p.src) (free : d (l.object p.src) = false)
    (xs : List (Instruction w)) (j : Nat) (x : Flag) :
    walk j (actions p (changeCode l d xs)) x = walk j (actions p xs) x ∧
    ready j (actions p (changeCode l d xs)) x = ready j (actions p xs) x := by
  induction xs generalizing x with
  | nil => exact ⟨rfl,rfl⟩
  | cons ins xs ih =>
    have link := change sameKey free ins
    rw [changeCode,List.filterMap_cons]
    generalize Rewrite.instruction l d ins = result at link ⊢
    have eq : xs.filterMap (Rewrite.instruction l d) = changeCode l d xs := rfl
    rw [eq]
    cases link with
    | unchanged =>
      simp only [head,walk,ready,(ih _).1,(ih _).2]
      exact ⟨trivial,trivial⟩
    | drop old =>
      obtain ⟨a,b⟩ := ignore (j := j) (x := x) ins old xs
      rw [a,b]
      exact ih x
    | move old new _ =>
      obtain ⟨a,b⟩ := ignore (j := j) (x := x) ins old xs
      obtain ⟨c,e⟩ := ignore (j := j) (x := x) _ new (changeCode l d xs)
      rw [a,b]
      exact ⟨c.trans (ih x).1,e.trans (ih x).2⟩

#print axioms head
#print axioms ignore
#print axioms evolution
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

variable (l : Rewrite.Layout) (d : Mask)

def edit (b : Block w) : Block w := { b with instructions := changeCode l d b.instructions }

theorem blocks (u : FiniteUnit) (pc : Nat) :
    (Rewrite.unit l d u).code.blocks pc = (u.code.blocks pc).map (edit l d) := rfl

theorem rows (u : FiniteUnit) {α : Type} (f : Nat → Block u.code.width → List α) :
    (Rewrite.unit l d u).rows f = u.rows fun pc b => f pc (edit l d b) := by
  simp only [FiniteUnit.rows,Rewrite.unit,Visibility.apply,Visibility.rewrite,Option.map_map]
  rfl

theorem body (u : FiniteUnit) :
    Access.code (Rewrite.unit l d u) = changeCode l d (Access.code u) := by
  rw [Access.code,rows,Access.code]
  unfold changeCode FiniteUnit.rows
  induction u.keys with
  | nil => rfl
  | cons pc xs ih =>
    rw [List.flatMap_cons,List.flatMap_cons,List.filterMap_append,ih]
    cases u.code.blocks pc <;> rfl

variable {l d}

theorem rules {u : FiniteUnit} :
    Checks.wellFormed l p u ↔ ∀ ins ∈ Access.code u, Discipline.checked l p ins := by
  simp [Checks.wellFormed,compatible,script,List.all_eq_true,Discipline.checked,forall_and]

theorem wellFormed {u : FiniteUnit} (slot : Slot l p) (free : d (l.object p.src) = false)
    (ok : Checks.wellFormed l p u) : Checks.wellFormed l p (Rewrite.unit l d u) := by
  rw [rules,body]
  exact fun _ m => local_check slot.same free (rules.mp ok) m

#print axioms blocks
#print axioms rows
#print axioms body
#print axioms rules
#print axioms wellFormed
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

variable (l : Rewrite.Layout) (d : Mask)

def update (g : Pair) : Pair :=
  ⟨g.layout,Rewrite.unit l d g.evaluation,Rewrite.unit l d g.application⟩

theorem side (g : Pair) (phase : Bool) :
    (update l d g).unit phase = Rewrite.unit l d (g.unit phase) := by cases phase <;> rfl

theorem allocated (u : FiniteUnit) :
    EventGraph.allocated (Rewrite.unit l d u) = EventGraph.allocated u := by
  simp only [EventGraph.allocated,Rewrite.unit,Visibility.apply,Visibility.rewrite,
    Option.isSome_map]

theorem entry (g : Pair) :
    (update l d g).graph.entry = g.graph.entry := rfl

theorem name (g : Pair) (phase : Bool) (pc : Nat) :
    (update l d g).id phase pc = g.id phase pc := by
  cases phase with
  | false => rfl
  | true =>
    simp only [Pair.id,Pair.before,EventGraph.offset,EventGraph.space,EventGraph.unit,update,allocated]

theorem edge (layout : EventGraph.Layout) (u : FiniteUnit) (pc : Nat) :
    (EventGraph.unit layout (Rewrite.unit l d u)).next pc = (EventGraph.unit layout u).next pc := by
  simp only [EventGraph.unit,Rewrite.unit,Visibility.apply,Visibility.rewrite]
  cases u.code.blocks pc <;> rfl

theorem successors (g : Pair) (phase : Bool) (pc : Nat) :
    (update l d g).next phase pc = g.next phase pc := by
  rw [Pair.next,Pair.next,name]
  simp only [Pair.graph,EventGraph.splice,update,edge]
  simp only [EventGraph.space,EventGraph.unit,allocated]
  rfl

#print axioms side
#print axioms allocated
#print axioms entry
#print axioms name
#print axioms edge
#print axioms successors
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

open Worklist

/-- Keep the block's register layout polymorphic while changing
    its parent graph. This specializes to Dense.row on either side. -/
def successorsAt (g : Pair) (p : Range) (phase : Bool) (j pc : Nat) (b : Block w) : Graph Node :=
  flags.map fun x =>
    let next := walk j (actions p b.instructions) x
    ((g.id phase pc,x),(g.next phase pc).map fun dst => (dst,next))

variable (slot : Slot l p) (free : d (l.object p.src) = false)
include slot free

theorem same_rows (g : Pair) (phase : Bool) (u : FiniteUnit) (j : Nat) :
    (Rewrite.unit l d u).rows (successorsAt (update l d g) p phase j) =
      u.rows (successorsAt g p phase j) := by
  rw [rows]
  apply congrArg (FiniteUnit.rows u)
  funext pc b
  simp only [successorsAt,edit,name,successors]
  apply List.map_congr_left
  intro x _
  exact congrArg (fun y => ((g.id phase pc,x),(g.next phase pc).map fun dst => (dst,y)))
    (evolution slot.same free b.instructions j x).1

theorem same_graph (g : Pair) (j : Nat) :
    dependencies (update l d g) p j = dependencies g p j := by
  have eq := congr (congrArg List.append (same_rows slot free g false g.evaluation j))
    (same_rows slot free g true g.application j)
  exact eq

theorem same_marks (g : Pair) (j : Nat) :
    live (update l d g) p j = live g p j := by
  rw [live,live,same_graph slot free,entry]

#print axioms same_rows
#print axioms same_graph
#print axioms same_marks
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

def Safe (g : Pair) (p : Range) (phase : Bool) (pc : Nat) (xs : List (Instruction w)) :=
  ∀ j x, (g.id phase pc,x) ∈ live g p j →
    ready j (actions p xs) x ∧ (g.next phase pc = [] → walk j (actions p xs) x ≠ .pending)

variable (slot : Slot l p) (free : d (l.object p.src) = false)
variable (ok : Checks.Accepted l g p)

include slot free ok

/-- The two worklists are only needed on the original pair.
    Transport every bit, including bits outside the later cut list. -/
theorem shifted {b : Block (g.unit phase).code.width}
    (hit : (g.unit phase).code.blocks pc = some b) :
    Safe (update l d g) p phase pc (changeCode l d b.instructions) := by
  intro j x mem
  rw [same_marks slot free,name] at mem
  obtain ⟨yes,exit,_⟩ := Checks.transfer ok hit (Checks.reachable ok mem)
  obtain ⟨next,pass⟩ := evolution slot.same free b.instructions j x
  rw [next,pass,successors]
  exact ⟨yes,exit⟩

theorem safe {b : Block ((update l d g).unit phase).code.width}
    (hit : ((update l d g).unit phase).code.blocks pc = some b) :
    Safe (update l d g) p phase pc b.instructions := by
  cases phase
  · obtain ⟨old,m,rfl⟩ := Option.map_eq_some_iff.mp
      (show (g.evaluation.code.blocks pc).map (edit l d) = some b from hit)
    exact shifted (phase := false) slot free ok m
  · obtain ⟨old,m,rfl⟩ := Option.map_eq_some_iff.mp
      (show (g.application.code.blocks pc).map (edit l d) = some b from hit)
    exact shifted (phase := true) slot free ok m

theorem still_valid (phase : Bool) :
    Checks.wellFormed l p ((update l d g).unit phase) := by
  rw [side]
  exact wellFormed slot free (ok.instructions phase)

#print axioms shifted
#print axioms safe
#print axioms still_valid
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask} {x : Flag} {g : Pair} {phase : Bool} {pc : Nat}

variable (slot : Slot l p) (free : d (l.object p.src) = false)
include slot free

theorem guards (ok : Checks.Accepted l g p) : accepts (update l d g) p := by
  have each (phase : Bool) : phaseOK (update l d g) p phase := by
    apply List.all_eq_true.mpr
    intro y m
    obtain ⟨pc,b,hb,mem⟩ := Checks.in_rows m
    obtain rfl := List.mem_singleton.mp mem
    refine Bool.and_eq_true_iff.mpr ⟨?_,?_⟩
    · apply List.all_eq_true.mpr
      intro a occurs
      have valid := (Bool.and_eq_true_iff.mp (still_valid slot free ok phase)).1
      apply List.all_eq_true.mp valid
      obtain ⟨ins,minst,rfl⟩ := List.mem_map.mp occurs
      exact List.mem_map_of_mem (Access.contains hb minst)
    apply List.all_eq_true.mpr
    intro j _
    apply List.all_eq_true.mpr
    intro x _
    change (if _ then _ else _) = true
    split
    · rename_i liveAt
      obtain ⟨ready,exit⟩ := safe slot free ok hb j x liveAt
      refine Bool.and_eq_true_iff.mpr ⟨ready,?_⟩
      by_cases stop : (update l d g).next phase pc = []
      · exact Bool.or_eq_true_iff.mpr (.inr (decide_eq_true (exit stop)))
      · simp [stop]
    · rfl
  exact Bool.and_eq_true_iff.mpr ⟨each false,each true⟩

theorem after_other_edits {ev ap : Lane Annotated}
    (ok : Checks.Accepted l (endpoints l ev ap) p) :
    Dense.check l p (Rewrite.lane l d ev) (Rewrite.lane l d ap) := by
  have left := (Bool.and_eq_true_iff.mp (still_valid slot free ok false)).2
  have right := (Bool.and_eq_true_iff.mp (still_valid slot free ok true)).2
  exact Bool.and_eq_true_iff.mpr ⟨Bool.and_eq_true_iff.mpr ⟨left,right⟩,guards slot free ok⟩

#print axioms guards
#print axioms after_other_edits
end Optimizer.Sir.Execution.Parallel.Batch
