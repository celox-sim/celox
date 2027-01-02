import SirEvents

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {l : Layout} {u : FiniteUnit} {g : List FiniteUnit} {p : Roots FiniteUnit}
    {a : Nat} {e : Execution.Entry} {V : Type}

def kinds : List Execution.Entry := [.transition,.fromInputs,.sample,.publish]

def inventory (p : Roots FiniteUnit) (keys : List Nat) :=
  p.observe ++ keys.flatMap fun a => kinds.flatMap fun e => (p.updates a e).getD []

def Indexes (p : Roots FiniteUnit) (keys : List Nat) :=
  ∀ ⦃a e g⦄, p.updates a e = some g → a ∈ keys

variable {keys : List Nat}

theorem keys_after (l : Layout) (h : Indexes p keys) : Indexes (canonical l p) keys := by
  intro a e g mem
  rw [order] at mem
  split at mem
  · obtain ⟨_,hit,_⟩ := Option.map_eq_some_iff.mp mem
    exact h hit
  exact h mem

theorem member (h : Indexes p keys) (hit : p.updates a e = some g) :
    g ⊆ inventory p keys := by
  intro u hu
  have k : e ∈ kinds := by cases e <;> simp [kinds]
  exact List.mem_append_right _ (List.mem_flatMap.mpr
    ⟨a,h hit,List.mem_flatMap.mpr ⟨e,k,by simpa [hit]⟩⟩)

theorem listed (ok : ValidInput p) (h : u ∈ inventory p keys) : SSA.Valid u := by
  rcases List.mem_append.mp h with obs | evt
  · exact ok.1 _ obs
  obtain ⟨a,_,hs⟩ := List.mem_flatMap.mp evt
  obtain ⟨e,_,mem⟩ := List.mem_flatMap.mp hs
  cases hit : p.updates a e with
  | none => simp [hit] at mem
  | some g => exact ok.2 hit _ (by simpa [hit] using mem)

structure Program where
  roots : Roots FiniteUnit
  keys : List Nat
  coverage : Indexes roots keys
  valid : ValidInput roots

def Program.prepare (p : Program) (l : Layout) : Program :=
  ⟨canonical l p.roots,p.keys,keys_after l p.coverage,preserved l p.valid⟩

def Program.units (p : Program) := inventory p.roots p.keys

abbrev Id (p : Program) := { u : FiniteUnit // u ∈ p.units }

variable (r : Program)

def number (xs : List FiniteUnit) (h : xs ⊆ r.units) : List (Id r) :=
  xs.attach.map (fun u => ⟨u.val,h u.property⟩)

def indexed (a : Nat) (e : Execution.Entry) : Option (List (Id r)) :=
  match hit : r.roots.updates a e with
  | none => none
  | some g => some (number r g (member r.coverage hit))

def roots : Roots (Id r) :=
  ⟨number r r.roots.observe (fun _ h => List.mem_append_left _ h),indexed r⟩

theorem recover (xs : List FiniteUnit) (h : xs ⊆ r.units) :
    (number r xs h).map (fun u => u.val.code) = xs.map FiniteUnit.code := by
  simp [number,List.map_map,Function.comp_def]

theorem recover_event (a : Nat) (e : Execution.Entry) :
    (indexed r a e).map (List.map fun u => u.val.code) =
      (r.roots.updates a e).map (List.map FiniteUnit.code) := by
  unfold indexed
  split
  · rename_i hit
    rw [hit]
    rfl
  · rename_i hit
    rw [Option.map_some,recover,hit]
    rfl

theorem recover_roots :
    (roots r).map (fun u => u.val.code) = r.roots.map FiniteUnit.code := by
  simp only [Roots.map,roots,recover]
  exact congrArg (Roots.mk _) (funext fun a => funext (recover_event r a))
#print axioms keys_after
#print axioms member
#print axioms listed
#print axioms recover
#print axioms recover_event
#print axioms recover_roots
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {l : Layout} {u : FiniteUnit} {g : List FiniteUnit} {p : Roots FiniteUnit}
    {a : Nat} {e : Execution.Entry} {V : Type}

variable (r : Program)

def checked : Optimization.Program (Id r) :=
  ⟨fun u => u.val,fun u => listed r.valid u.property⟩

/-- Metadata and visibility are chosen before the first typed pass. -/
structure Interface (r : Program) where
  exposed : List Nat
  comb : Id r → Bool
  shared : Nat → Option Nat := fun _ => none
  dynamic : List Nat := []

def context (i : Interface r) : Optimization.Context (Id r) where
  ids := r.units.attach
  complete := by simp [Id]
  roots := roots r
  exposed := i.exposed
  comb := i.comb
  shared := i.shared
  dynamic := i.dynamic

theorem assembled (i : Interface r) :
    (context r i).program (checked r).units = r.roots.map FiniteUnit.code :=
  recover_roots r

abbrev Schedule (r : Program) (four : Bool) := List (Builder.Invocation (Id r) four)

def optimized (i : Interface r) (calls : Schedule r four) :=
  (context r i).program (Builder.pipeline (context r i) calls (checked r)).units

theorem optional (i : Interface r) (calls : Schedule r four) (view : List (Nat → Cell) → V) :
    Equivalent four ((context r i).view view) (r.roots.map FiniteUnit.code) (optimized r i calls) := by
  rw [← assembled r i]
  exact (Builder.arbitrary (context r i) calls (checked r)).2 view

/-- Includes the empty schedule and arbitrary changes of builder and
    pass options. Completeness of the inventory and preservation of SSA
    at the boundary between the two schedules are derived above. -/
theorem all_inputs (ok : EventOk l r.roots) (i : Interface (r.prepare l))
    (calls : Schedule (r.prepare l) four) (view : List (Nat → Cell) → V)
    (m : Memory) (inputs : List Input) :
    let see := (context (r.prepare l) i).view view
    before l four see r.roots m inputs =
      observe four see (optimized (r.prepare l) i calls) m inputs :=
  (all_requests ok four _ m inputs).trans (optional (r.prepare l) i calls view m inputs)
#print axioms assembled
#print axioms optional
#print axioms all_inputs
end Optimizer.Sir.Execution.Sparse
