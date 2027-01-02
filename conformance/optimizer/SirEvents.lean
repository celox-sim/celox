import SirDeferred

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {l : Layout} {u : FiniteUnit} {g : List FiniteUnit} {p : Roots FiniteUnit}
    {a : Nat} {e : Execution.Entry} {V : Type}

/-- The runner never splits a group with at most one unit. An empty
    buffer still permits the scan but never appends a no-op unit. -/
def move (l : Layout) (g : List FiniteUnit) :=
  if skip g.length then g else
  let ps := declarations l g
  let units := g.map (evaluator l)
  if ps.isEmpty then units else units ++ [tailUnit ps]

def requested (l : Layout) (g : List FiniteUnit) :=
  g.any fun u => u.keys.any fun pc => (u.code.blocks pc).any fun b =>
    b.instructions.any fun op => (request l op).isSome

theorem scheduled_iff (l : Layout) (g : List FiniteUnit) :
    requested l g ↔ declarations l g ≠ [] := by
  simp only [requested,List.any_eq_true,Option.any_eq_true,Option.isSome_iff_exists]
  constructor
  · rintro ⟨u,hu,pc,_,b,hb,op,h,p,hit⟩
    exact List.ne_nil_of_mem (List.mem_flatMap.mpr
      ⟨u,hu,found.mpr ⟨pc,b,hb,op,h,hit⟩⟩ : p ∈ declarations l g)
  intro h
  obtain ⟨p,mem⟩ := List.exists_mem_of_ne_nil _ h
  obtain ⟨u,hu,member⟩ := List.mem_flatMap.mp mem
  obtain ⟨pc,b,hb,op,h,hit⟩ := found.mp member
  exact ⟨u,hu,pc,u.covers _ _ hb,b,hb,op,h,p,hit⟩

def compiled (four : Bool) (u : FiniteUnit) := lower four u.code

/-- In the event semantics a group of evaluators with delayed updates
    ends with a parameterless drain. Its updates are simultaneous by
    object. It does not use the buffered instruction order. -/
def group (l : Layout) (four : Bool) (g : List FiniteUnit) :=
  if g.length ≤ 1 then g.map (compiled four) else
  let eval := g.map (fun u => reference l four u.code)
  if requested l g then eval ++ [drain l (collect l g)] else eval

def GroupOk (l : Layout) (g : List FiniteUnit) := 1 < g.length → Scheduled l g

theorem move_eq (h : GroupOk l g) (four : Bool) :
    (move l g).map (compiled four) = group l four g := by
  simp only [move,group,sparse_single,decide_eq_true_eq]
  by_cases small : g.length ≤ 1
  · simp [small]
  simp only [small,if_false]
  have same : (g.map (evaluator l)).map (compiled four) =
      g.map (fun u => reference l four u.code) := by
    rw [List.map_map]
    exact List.map_congr_left (fun u _ => evaluator_eq l four u)
  by_cases hit : requested l g
  · have used := (scheduled_iff l g).mp hit
    have last : compiled four (tailUnit (declarations l g)) = drain l (collect l g) := by
      rw [compiled,tail_eq (legal (h (by omega))),funext (covers l g)]
    simp only [List.isEmpty_iff,used,if_false,hit,if_true,List.map_append,same,
      List.map_cons,List.map_nil,last]
  · have empty : declarations l g = [] := by
      exact Classical.byContradiction (fun ne => hit ((scheduled_iff l g).mpr ne))
    rw [if_neg hit,if_pos (by rw [empty]; rfl),same]

theorem move_valid (l : Layout) (ok : ∀ u ∈ g, SSA.Valid u) :
    ∀ u ∈ move l g, SSA.Valid u := by
  intro u mem
  have mapped : ∀ v ∈ g.map (evaluator l), SSA.Valid v := by
    intro v h
    obtain ⟨t,seen,rfl⟩ := List.mem_map.mp h
    exact valid l (ok t seen)
  unfold move at mem
  split at mem
  · exact ok _ mem
  dsimp only at mem
  split at mem
  · exact mapped _ mem
  rcases List.mem_append.mp mem with first | last
  · exact mapped _ first
  rw [List.mem_singleton.mp last]
  exact tail_valid _
#print axioms scheduled_iff
#print axioms move_eq
#print axioms move_valid
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {l : Layout} {u : FiniteUnit} {g : List FiniteUnit} {p : Roots FiniteUnit}
    {a : Nat} {e : Execution.Entry} {V : Type}

def tag : Execution.Entry → Projected.Sparse.Entry
  | .transition => .transition
  | .fromInputs => .fromInputs
  | .sample => .sample
  | .publish => .publish

def fused : Execution.Entry → Bool
  | .transition | .fromInputs => true
  | .sample | .publish => false

def visit (l : Layout) (target : Projected.Sparse.Entry) (p : Roots FiniteUnit) :
    Roots FiniteUnit :=
  ⟨p.observe,fun event e => if tag e = target then (p.updates event e).map (move l)
    else p.updates event e⟩

def canonical (l : Layout) (p : Roots FiniteUnit) :=
  visit l second (visit l first p)

theorem order (l : Layout) (p : Roots FiniteUnit) (a : Nat) (e : Execution.Entry) :
    (canonical l p).updates a e =
      if fused e then (p.updates a e).map (move l) else p.updates a e := by
  cases e <;> rfl

def EventOk (l : Layout) (p : Roots FiniteUnit) :=
  ∀ ⦃a e g⦄, p.updates a e = some g → fused e → GroupOk l g

def ValidInput (p : Roots FiniteUnit) :=
  (∀ u ∈ p.observe, SSA.Valid u) ∧
    ∀ ⦃a e g⦄, p.updates a e = some g → ∀ u ∈ g, SSA.Valid u

theorem preserved (l : Layout) (ok : ValidInput p) : ValidInput (canonical l p) := by
  refine ⟨ok.1,?_⟩
  intro a e g hit
  rw [order] at hit
  split at hit
  · obtain ⟨us,seen,rfl⟩ := Option.map_eq_some_iff.mp hit
    exact move_valid l (ok.2 seen)
  exact ok.2 hit

def semantics (l : Layout) (four : Bool) (p : Roots FiniteUnit) : Roots Executable :=
  ⟨p.observe.map (compiled four),fun event e =>
    (p.updates event e).map (if fused e then group l four else List.map (compiled four))⟩

theorem updates (ok : EventOk l p) (four : Bool) (a : Nat) (e : Execution.Entry) :
    ((canonical l p).map (compiled four)).updates a e = (semantics l four p).updates a e := by
  simp only [Roots.map,semantics,order]
  split
  · rename_i yes
    cases hit : p.updates a e with
    | none => rfl
    | some g => exact congrArg some (move_eq (ok hit yes) four)
  rfl

theorem executables (ok : EventOk l p) (four : Bool) :
    ((canonical l p).map FiniteUnit.code).map (lower four) = semantics l four p := by
  have eq : ((canonical l p).map FiniteUnit.code).map (lower four) =
      (canonical l p).map (compiled four) := by
    simp only [Roots.map,List.map_map,Option.map_map,Function.comp_def]
    rfl
  rw [eq]
  exact congrArg (Roots.mk (p.observe.map (compiled four)))
    (funext fun a => funext (updates ok four a))

def before (l : Layout) (four : Bool) (view : Memory → V) (p : Roots FiniteUnit)
    (m : Memory) (inputs : List Input) :=
  Trace.observe (machine view (semantics l four p)) (.ready m inputs)

/-- The request interpreter, including observation fallback and all
    finite and infinite traces, is shared with sequential SIR. -/
theorem all_requests (ok : EventOk l p) (four : Bool) (view : Memory → V)
    (m : Memory) (inputs : List Input) :
    before l four view p m inputs =
      observe four view ((canonical l p).map FiniteUnit.code) m inputs := by
  rw [before,observe,executables ok]

def enter (l : Layout) (enabled : Bool) (later : Roots FiniteUnit → Roots FiniteUnit)
    (p : Roots FiniteUnit) :=
  if requiredOnly enabled then canonical l p else later (canonical l p)

theorem disabled (ok : EventOk l p) (four : Bool) (view : Memory → V)
    (later : Roots FiniteUnit → Roots FiniteUnit) (m : Memory) (inputs : List Input) :
    before l four view p m inputs =
      observe four view ((enter l false later p).map FiniteUnit.code) m inputs :=
  all_requests ok four view m inputs
#print axioms order
#print axioms preserved
#print axioms updates
#print axioms executables
#print axioms all_requests
#print axioms disabled
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse.Example
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}

def places : Layout :=
  ⟨fun a => a == 1, fun a => a == 0, fun _ => 1, fun _ => 2, fun _ => rfl⟩

def marker : Marker := ⟨1,0,0,2,[]⟩
abbrev width (_ : Nat) := 2
def storeNext : List (Instruction width) :=
  [.imm 0 ⟨2,1⟩,.store 1 0 2 0 (by decide)]

def capture : List (Instruction width) :=
  [.load 0 0 0,.store 2 0 2 0 (by decide)]

def unit (xs : List (Instruction width)) := straightLine [] xs
def event := [unit (storeNext ++ [marker.emit]),unit capture]

theorem well_scheduled : Scheduled places event := by
  intro u hu p seen
  have mem : p ∈ declarations places event := List.mem_flatMap.mpr ⟨u,hu,found.mpr seen⟩
  change p ∈ [marker] at mem
  rw [List.mem_singleton.mp mem]
  exact ⟨rfl,rfl,rfl,rfl,rfl⟩

theorem straight (xs : List (Instruction width)) :
    (evaluator places (unit xs)).code = (unit (xs.filter (keep places))).code := by
  simp only [evaluator,Visibility.apply,Visibility.rewrite,unit,straightLine]
  congr 1
  funext pc
  split <;> rfl

theorem moved : (move places event).map FiniteUnit.code =
    [ (unit storeNext).code,(unit capture).code,tailCode [marker] ] := by
  rw [emitted_tail]
  change [(evaluator places (unit (storeNext ++ [marker.emit]))).code,
    (evaluator places (unit capture)).code,(tailUnit [marker]).code] = _
  rw [straight,straight]
  rfl

theorem exact_group : (move places event).map (compiled true) = group places true event :=
  move_eq (fun _ => well_scheduled) _

def effects (xs : List (Instruction width)) (m : Memory) :=
  (body true (fun _ => false) xs (initial width m)).2.1.world

def base : Memory := fun _ _ => ⟨false,false⟩
def done := effects [marker.emit] (effects capture (effects storeNext base))

/-- Eager publication would leak the new payload and its mask to the
    second evaluator. The final stable image must still contain both. -/
theorem delayed :
    load done 2 0 2 = ⟨0,0⟩ ∧ load done 0 0 2 = ⟨2,1⟩ ∧
      load (effects capture (effects (storeNext ++ [marker.emit]) base)) 2 0 2 = ⟨2,1⟩ := by
  exact ⟨rfl,rfl,rfl⟩

#print axioms well_scheduled
#print axioms straight
#print axioms moved
#print axioms exact_group
#print axioms delayed
end Optimizer.Sir.Execution.Sparse.Example
