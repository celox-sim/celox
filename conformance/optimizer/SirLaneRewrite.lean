import SirLaneAccess

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

/-- All regioned addresses of a state object project onto its one
    STABLE address. The conversion preserves the absolute object key. -/
structure Layout extends toGraph : EventGraph.Layout where
  canonical : Nat → Nat
  to_stable : ∀ x, stable (canonical (object x))
  to_object : ∀ x, object (canonical (object x)) = object x
  already : ∀ x, stable x → canonical (object x) = x

variable (l : Layout) (d : Nat → Bool)

def region (x : Nat) : Edit.Region :=
  if l.working x then .working
  else if l.sparse x then .sparse
  else if l.stable x then .stable else .rest

def chosen (x : Nat) := Edit.staged (region l x) (d (l.object x))

def address (x : Nat) :=
  if chosen l d x && Edit.destination == .stable then l.canonical (l.object x) else x

def keep (a b : Nat) :=
  Edit.retain (l.object a) (l.object b) (d (l.object a)) (chosen l d a) (chosen l d b)

theorem chosen_iff (x : Nat) :
    chosen l d x ↔ EventGraph.staged l.toGraph x ∧ d (l.object x) := by
  unfold chosen region
  cases h : l.working x <;> cases k : l.sparse x <;> cases e : l.stable x <;>
    simp [Edit.staged,EventGraph.staged,h,k]

theorem stable (x : Nat) (h : chosen l d x) : address l d x = l.canonical (l.object x) := by
  simp [address,h,Edit.destination]

theorem object (x : Nat) : l.object (address l d x) = l.object x := by
  unfold address
  split
  · exact l.to_object x
  · rfl

theorem omitted (a b : Nat) :
    keep l d a b = false ↔ d (l.object a) ∧ l.object a = l.object b ∧
      (EventGraph.staged l.toGraph a ∨ EventGraph.staged l.toGraph b) := by
  simp only [keep,Edit.retain,Bool.not_eq_false',Bool.and_eq_true,Bool.or_eq_true,
    chosen_iff,beq_iff_eq]
  constructor
  · rintro ⟨⟨yes,same⟩,side⟩
    exact ⟨yes,same,side.imp And.left And.left⟩
  · rintro ⟨yes,same,side⟩
    exact ⟨⟨yes,same⟩,side.imp (fun h => ⟨h,yes⟩) (fun h => ⟨h,same ▸ yes⟩)⟩
#print axioms chosen_iff
#print axioms stable
#print axioms object
#print axioms omitted
end Optimizer.Sir.Execution.Parallel.Rewrite

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

variable (l : Layout) (d : Nat → Bool)

def instruction : Instruction w → Option (Instruction w)
  | .commit a b k n tr => if keep l d a b then some (.commit a b k n tr) else none
  | .load x a k =>
    if Edit.retainAccess then some (.load x (address l d a) k) else none
  | .store a k n x fit =>
    if Edit.retainAccess then some (.store (address l d a) k n x fit) else none
  | .observedStore a k n x fit tr sites =>
    if Edit.retainAccess then some (.observedStore (address l d a) k n x fit tr sites) else none
  | i => if Edit.retainOther then some i else none

theorem removed (i : Instruction w) :
    instruction l d i = none ↔
      ∃ a b k n tr, i = .commit a b k n tr ∧ d (l.object a) ∧ l.object a = l.object b ∧
        (EventGraph.staged l.toGraph a ∨ EventGraph.staged l.toGraph b) := by
  cases i <;> simp [instruction,Edit.retainAccess,Edit.retainOther,omitted,and_assoc]

theorem not_chosen {x : Nat} (h : d (l.object x) = false) : address l d x = x := by
  have n : chosen l d x = false := by simp [← Bool.not_eq_true,chosen_iff,h]
  simp [address,n]

theorem unrelated (i : Instruction w)
    (h : ∀ x ∈ Access.direct i, d (l.object x) = false) : instruction l d i = some i := by
  cases i with
  | commit a b =>
    have h' : keep l d a b = true := by
      simp [keep,Edit.retain,h a List.mem_cons_self]
    simp [instruction,h']
  | load | store | observedStore =>
    rw [instruction,not_chosen l d (h _ List.mem_cons_self)]
    rfl
  | _ => rfl

def unit (u : FiniteUnit) :=
  Visibility.apply u fun _ xs => xs.filterMap (instruction l d)

theorem layout_eq (u : FiniteUnit) (pc : Nat) :
    layout (unit l d u).code pc = layout u.code pc := by
  simp only [layout,unit,Visibility.apply,Visibility.rewrite,Option.map_map]
  rfl

theorem unchanged (u : FiniteUnit)
    (other : ∀ i ∈ Access.code u, ∀ x ∈ Access.direct i, d (l.object x) = false) :
    unit l d u = u := by
  have each (pc) (b : Block u.code.width) (hb : u.code.blocks pc = some b) :
      b.instructions.filterMap (instruction l d) = b.instructions := by
    suffices ∀ xs : List (Instruction u.code.width), xs ⊆ b.instructions →
        xs.filterMap (instruction l d) = xs from this _ (fun _ h => h)
    intro xs
    induction xs with
    | nil => exact fun _ => rfl
    | cons i xs ih =>
      intro sub
      have head := unrelated l d i (other _ (Access.contains hb (sub List.mem_cons_self)))
      rw [List.filterMap_cons,head,ih (fun _ m => sub (List.mem_cons_of_mem _ m))]
  have same : (unit l d u).code = u.code := by
    suffices (unit l d u).code.blocks = u.code.blocks by
      unfold unit Visibility.apply Visibility.rewrite
      exact congrArg (fun blocks => {u.code with blocks}) this
    funext pc
    simp only [unit,Visibility.apply,Visibility.rewrite]
    cases h : u.code.blocks pc with
    | none => rfl
    | some b => simp [each pc b h]
  have ext (a b : FiniteUnit) (v : a.code = b.code) (h : a.keys = b.keys) : a = b := by
    cases a; cases b
    cases v; cases h
    rfl
  exact ext _ _ same rfl
#print axioms removed
#print axioms not_chosen
#print axioms unrelated
#print axioms layout_eq
#print axioms unchanged
end Optimizer.Sir.Execution.Parallel.Rewrite

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

variable (l : Layout) (f : Access.Effects) (k : Kernel Annotated) (i : Nat)

/-- Inspect the result of running the sequential elimination on the
    merged pair. The exclusion uses the source object of *any* remaining
    commit to STABLE, even at a different offset or with triggers. -/
def survives (obj : Nat) : Instruction w → Bool
  | .commit a b .. => Window.isPublished (l.stable b) && l.object a == obj
  | _ => false

def targets (merged : FiniteUnit) (obj : Nat) :=
  Access.candidate l.toGraph f obj k i &&
    !(Access.code merged).any (survives l obj)

variable (merged : FiniteUnit)

theorem subtract (obj : Nat) :
    targets l f k i merged obj ↔ Access.candidate l.toGraph f obj k i ∧
      ∀ a b offset width tr, .commit a b offset width tr ∈ Access.code merged →
        l.stable b → l.object a ≠ obj := by
  simp only [targets,Bool.and_eq_true,Bool.not_eq_true']
  refine and_congr_right fun _ => ?_
  constructor
  · intro clear a b offset width tr mem dst src
    exact Bool.false_ne_true (clear.symm.trans (List.any_eq_true.mpr ⟨_,mem,
      by simp [survives,Window.isPublished,dst,src]⟩))
  · intro absent
    apply Bool.eq_false_iff.mpr
    intro present
    obtain ⟨ins,m,hit⟩ := List.any_eq_true.mp present
    cases ins <;> try contradiction
    case commit =>
      simp [survives,Window.isPublished] at hit
      exact absent _ _ _ _ _ m hit.1 hit.2

theorem admitted (any : ∃ obj, targets l f k i merged obj) :
    Access.Chosen l.toGraph f k i (fun o => targets l f k i merged o) :=
  ⟨any,fun o h => ((subtract l f k i merged o).mp h).1⟩

theorem endpoints (any : ∃ obj, targets l f k i merged obj) :
    ∃ ev ap, (Access.part k Window.left)[i]? = some ev ∧
      (Access.part k Window.right)[i]? = some ap ∧
      k.units = k.evaluations.take i ++ ev ::
        (between k i ++ ap :: k.applications.drop (i+1)) := by
  obtain ⟨obj,h⟩ := any
  obtain ⟨⟨ev,x,_⟩,⟨ap,y,_⟩,_⟩ :=
    Access.sides _ _ _ _ _ ((subtract l f k i merged obj).mp h).1
  exact ⟨_,_,x,y,decomposition k i x y⟩
#print axioms subtract
#print axioms admitted
#print axioms endpoints
end Optimizer.Sir.Execution.Parallel.Rewrite

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

variable (l : Layout) (d : Nat → Bool) (k : Kernel Annotated) (i : Nat)

def lane (a : Lane Annotated) : Lane Annotated :=
  ⟨a.lane,⟨unit l d a.unit.unit,a.unit.calls⟩⟩

def writeAt (side : Part) : Kernel Annotated :=
  match side with
  | .evaluations => { k with evaluations := k.evaluations.modify i (lane l d) }
  | .applications => { k with applications := k.applications.modify i (lane l d) }
  | .observe => k

def pair :=
  let step := writeAt l d k i Window.writeEvaluation
  writeAt l d step i Window.writeApplication

theorem empty_lane (empty : ∀ obj, d obj = false) (a : Lane Annotated) :
    lane l d a = a := by
  have same := unchanged l d a.unit.unit (fun _ _ _ _ => empty _)
  have ext (u v : FiniteUnit) (p : Calls u.code.width) (q : Calls v.code.width)
      (eq : u = v) (he : HEq p q) :
      Annotated.mk u p = Annotated.mk v q := by
    cases eq
    cases he
    rfl
  exact congrArg (Lane.mk a.lane) (ext (unit l d a.unit.unit) a.unit.unit a.unit.calls a.unit.calls same HEq.rfl)

theorem idle (empty : ∀ obj, d obj = false) : pair l d k i = k := by
  have eq : lane l d = id := funext (empty_lane l d empty)
  simp [pair,writeAt,Window.writeEvaluation,Window.writeApplication,eq]

theorem modified (xs : List α) (f : α → α) (i : Nat) {a : α} (h : xs[i]? = some a) :
    xs.modify i f = xs.take i ++ f a :: xs.drop (i+1) := by
  induction xs generalizing i with
  | nil => simp at h
  | cons x xs ih =>
    cases i with
    | zero =>
      simp at h
      subst a
      rfl
    | succ i =>
      simp only [List.getElem?_cons_succ] at h
      exact congrArg (List.cons x) (ih i h)

theorem through {ev ap : Lane Annotated} (x : k.evaluations[i]? = some ev)
    (y : k.applications[i]? = some ap) :
    (pair l d k i).units =
      k.evaluations.take i ++ lane l d ev ::
        (between k i ++ lane l d ap :: k.applications.drop (i+1)) := by
  simp only [pair,writeAt,Window.writeEvaluation,Window.writeApplication,
    Kernel.units,modified _ _ _ x,modified _ _ _ y,between,List.append_assoc,List.cons_append]
#print axioms empty_lane
#print axioms idle
#print axioms modified
#print axioms through
end Optimizer.Sir.Execution.Parallel.Rewrite

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

abbrev Endpoint := Option (Lane Annotated)
abbrev Select := Nat → Endpoint → Endpoint → Nat → Bool

def decision (f : Select) (k : Kernel Annotated) (i : Nat) :=
  f i (Access.part k Window.left)[i]? (Access.part k Window.right)[i]?

variable (l : Layout) (f : Select) (k : Kernel Annotated)

def step (i : Nat) := pair l (decision f k i) k i

def loop (indices : List Nat) := indices.foldl (step l f) k

def atPair (i : Nat) := (k.evaluations[i]?,k.applications[i]?)

theorem different (i j : Nat) (ne : i ≠ j) :
    atPair (step l f k i) j = atPair k j := by
  simp only [atPair,step,pair,writeAt,Window.writeEvaluation,Window.writeApplication,
    List.getElem?_modify_ne _ _ ne]

theorem current (i : Nat) :
    atPair (step l f k i) i =
      ((atPair k i).1.map (lane l (decision f k i)),(atPair k i).2.map (lane l (decision f k i))) := by
  simp only [atPair,step,pair,writeAt,Window.writeEvaluation,Window.writeApplication,
    List.getElem?_modify_eq]
  rfl

theorem read_before_write (before : List Nat) (i : Nat) (fresh : i ∉ before) :
    atPair (loop l f k before) i = atPair k i := by
  induction before generalizing k with
  | nil => rfl
  | cons j rest ih =>
    simp only [List.mem_cons,not_or] at fresh
    exact (ih (step l f k j) fresh.2).trans (different l f k j i (Ne.symm fresh.1))

theorem immutable_inputs (before : List Nat) (i : Nat) (fresh : i ∉ before) :
    decision f (loop l f k before) i = decision f k i := by
  have eq := read_before_write l f k before i fresh
  exact congrArg (fun p : Endpoint × Endpoint => f i p.1 p.2) eq

/-- Even when selection inspects the current mutable units, every
    distinct index uses the original evaluator and application. -/
theorem result (indices : List Nat) (unique : indices.Nodup) (i : Nat) :
    atPair (loop l f k indices) i =
      if i ∈ indices then
        ((atPair k i).1.map (lane l (decision f k i)),(atPair k i).2.map (lane l (decision f k i)))
      else atPair k i := by
  induction indices generalizing k with
  | nil => simp [loop]
  | cons j rest ih =>
    obtain ⟨fresh,tail⟩ := List.nodup_cons.mp unique
    by_cases eq : i = j
    · subst j
      rw [if_pos List.mem_cons_self]
      exact (read_before_write l f (step l f k i) rest i fresh).trans (current l f k i)
    · have same : decision f (step l f k j) i = decision f k i :=
        immutable_inputs l f k [j] i (by simp [eq])
      change atPair (loop l f (step l f k j) rest) i = _
      rw [ih _ tail,different l f k _ _ (Ne.symm eq),same]
      simp only [List.mem_cons,eq,false_or]
#print axioms different
#print axioms current
#print axioms read_before_write
#print axioms immutable_inputs
#print axioms result
end Optimizer.Sir.Execution.Parallel.Rewrite

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

variable (l : Layout) (f : Access.Effects) (k : Kernel Annotated)

/-- The complete Rust loop interval and the early returns that precede
    building the object maps. -/
def indices :=
  let first := Window.beginAt (k.evaluations.map laneFails)
  let stop := Window.endAt (k.applications.map laneFails)
  if Window.wrongLength k.evaluations.length k.applications.length ||
     Window.emptyRange first stop || !Access.known f k then []
  else List.range' first (stop-first)

theorem distinct : (indices f k).Nodup := by
  unfold indices
  dsimp only
  split
  · exact .nil
  · exact List.nodup_range'

theorem visits (i : Nat) : i ∈ indices f k ↔ inWindow k i ∧ Access.known f k := by
  simp only [indices,inWindow,selected,List.length_map]
  generalize Window.beginAt _ = a
  generalize Window.endAt _ = b
  cases Access.known f k <;> cases Window.wrongLength k.evaluations.length k.applications.length <;>
    by_cases h : a ≥ b <;> simp [Window.emptyRange,h] <;> omega

/-- A trial answers one question per object. Does the merged
    sequential result still contain a commit to STABLE? -/
abbrev Trial := Annotated → Annotated → Nat → Bool

def scan (merged : Annotated → Annotated → FiniteUnit) : Trial :=
  fun a b obj => (Access.code (merged a b)).any (survives l obj)

def choose (test : Trial) : Select := fun i a b =>
  match a,b with
  | some ev,some ap => fun obj =>
    Access.candidate l.toGraph f obj k i && !test ev.unit ap.unit obj
  | _,_ => fun _ => false

theorem from_merged (merged : Annotated → Annotated → FiniteUnit) (i : Nat)
    (ev ap : Lane Annotated) :
    choose l f k (scan l merged) i (some ev) (some ap) =
      targets l f k i (merged ev.unit ap.unit) := rfl

variable (test : Trial)

def publish := loop l (choose l f k test) k (indices f k)

theorem decisions (i obj : Nat) (h : decision (choose l f k test) k i obj) :
    Access.candidate l.toGraph f obj k i := by
  simp only [decision,choose,Window.left,Window.right,Access.part] at h
  cases e : k.evaluations[i]? <;> cases a : k.applications[i]? <;> simp only [e,a] at h
  all_goals first | contradiction | exact (Bool.and_eq_true_iff.mp h).1

theorem at_index (i : Nat) :
    atPair (publish l f k test) i =
      ((atPair k i).1.map (lane l (decision (choose l f k test) k i)),
       (atPair k i).2.map (lane l (decision (choose l f k test) k i))) := by
  rw [publish,result _ _ _ _ (distinct _ _)]
  split
  · rfl
  · rename_i absent
    have empty : ∀ obj, decision (choose l f k test) k i obj = false := by
      intro obj
      apply Bool.eq_false_iff.mpr
      intro yes
      obtain ⟨ok,known,_⟩ := Access.conditions _ _ _ _ _ (decisions _ _ _ _ _ _ yes)
      exact absent ((visits f k i).mpr ⟨ok,known⟩)
    have eq := funext (empty_lane l _ empty)
    simp only [show lane l _ = id from eq,Option.map_id_fun]
    rfl
#print axioms distinct
#print axioms visits
#print axioms from_merged
#print axioms decisions
#print axioms at_index
end Optimizer.Sir.Execution.Parallel.Rewrite

namespace Optimizer.Sir.Execution.Parallel.Rewrite
open Optimization Projected.Lanes
variable {w : Nat → Nat} {four : Bool} {α : Type}

variable (l : Layout) (f : Access.Effects) (k : Kernel Annotated) (test : Trial)

def edit (i : Nat) := lane l (decision (choose l f k test) k i)

theorem each_pair :
    publish l f k test = ⟨k.evaluations.mapIdx (edit l f k test),
      k.applications.mapIdx (edit l f k test)⟩ := by
  have evals : (publish l f k test).evaluations = k.evaluations.mapIdx (edit l f k test) := by
    apply List.ext_getElem?
    intro i
    rw [List.getElem?_mapIdx]
    exact congrArg Prod.fst (at_index l f k test i)
  have apps : (publish l f k test).applications = k.applications.mapIdx (edit l f k test) := by
    apply List.ext_getElem?
    intro i
    rw [List.getElem?_mapIdx]
    exact congrArg Prod.snd (at_index l f k test i)
  rw [← evals,← apps]

theorem placement :
    (publish l f k test).evaluations.map Lane.lane = k.evaluations.map Lane.lane ∧
    (publish l f k test).applications.map Lane.lane = k.applications.map Lane.lane := by
  have each (xs : List (Lane Annotated)) :
      (xs.mapIdx (edit l f k test)).map Lane.lane = xs.map Lane.lane := by
    apply List.ext_getElem?
    intro i
    simp only [List.getElem?_map,List.getElem?_mapIdx,Option.map_map]
    rfl
  rw [each_pair]
  exact ⟨each _,each _⟩

theorem unique_writer {i j obj : Nat}
    (a : decision (choose l f k test) k i obj)
    (b : decision (choose l f k test) k j obj) : i = j := by
  have last (idx : Nat) (h : decision (choose l f k test) k idx obj) :=
    (Access.conditions _ _ _ _ _ (decisions l f k test idx obj h)).2.2.2.1
  exact Option.some.inj ((beq_iff_eq.mp (last _ a)).symm.trans (beq_iff_eq.mp (last _ b)))
#print axioms each_pair
#print axioms placement
#print axioms unique_writer
end Optimizer.Sir.Execution.Parallel.Rewrite
