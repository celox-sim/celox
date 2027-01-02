import SirPendingOrder

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

variable (l : Layout)

def access (i : Instruction w) :=
  match kind l i with
  | .publish _ => Visibility.Access.none
  | _ => Visibility.reads i

def unknown : Visibility.Access → Bool
  | .all => true
  | _ => false

def tracks (obj : Nat) : Visibility.Access → Bool
  | .object a | .range a .. => Projected.Pending.track (l.working a) && l.object a == obj
  | _ => false

def any (us : List FiniteUnit) (test : Visibility.Access → Bool) :=
  us.any fun u => (instructions u).any fun i => test (access l i)

def blocked (us : List FiniteUnit) := any l us unknown

def observed (us : List FiniteUnit) (obj : Nat) := any l us (tracks l obj)

theorem inventory (us : List FiniteUnit) (test : Visibility.Access → Bool) :
    any l us test ↔ ∃ u ∈ us, ∃ pc b, u.code.blocks pc = some b ∧
      ∃ i ∈ b.instructions, test (access l i) := by
  simp only [any,List.any_eq_true,instructions,FiniteUnit.mem_rows]
  constructor
  · rintro ⟨u,m,i,⟨pc,b,h,mem⟩,t⟩
    exact ⟨u,m,pc,b,h,i,mem,t⟩
  · rintro ⟨u,m,pc,b,h,i,mem,t⟩
    exact ⟨u,m,i,⟨pc,b,h,mem⟩,t⟩

theorem marked (obj : Nat) (r : Visibility.Access) :
    tracks l obj r ↔ ∃ a, l.working a ∧ l.object a = obj ∧
      (r = .object a ∨ ∃ k n, r = .range a k n) := by
  cases r <;> simp [tracks,Projected.Pending.pending_track]

theorem opaque_iff (r : Visibility.Access) : unknown r ↔ r = .all := by
  cases r <;> simp [unknown]

theorem excluded (src dst off bits : Nat) (tr : List Trigger)
    (ok : plain l src dst off bits tr) :
    access l (w := w) (.commit src dst off bits tr) = .none := by
  simp [access,kind,ok]
#print axioms inventory
#print axioms marked
#print axioms opaque_iff
#print axioms excluded
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

open Optimization GroupCache
variable {α : Type} (l : Layout) (b : Batch α) (four : Bool) (p : Optimization.Program α)

def group (a : Nat) := (b.group a).map p.units

def schedule (us : List FiniteUnit) (u : FiniteUnit) :=
  if blocked l us then u else transform l (observed l us) four u

def unitAt (x : α) :=
  match b.locate x with
  | none => p.units x
  | some (a,_) => schedule l four (group b p a) (p.units x)

theorem safe (x : α) :
    SSA.Valid (unitAt l b four p x) ∧
      lower four (unitAt l b four p x).code = lower four (p.units x).code := by
  unfold unitAt
  split
  · exact ⟨p.valid _,rfl⟩
  · unfold schedule
    split
    · exact ⟨p.valid _,rfl⟩
    · exact ⟨valid _ _ _ (p.valid _),unit_sound _ _ _ _⟩

def event : Optimization.Program α := ⟨unitAt l b four p, fun x => (safe l b four p x).1⟩

theorem sound (c : Context α) : Every c four p (event l b four p) := by
  intro roots
  have h (x : α) : Related (lower four (p.units x).code) (lower four ((event l b four p).units x).code) := by
    change Related _ (lower four (unitAt l b four p x).code)
    rw [(safe l b four p x).2]
    exact .refl _
  exact ⟨fun x => ⟨(h x).signature,(safe l b four p x).1⟩,fun {_} v =>
    equivalent_of_units roots _ _ four ((Slots.replay c roots).view v) h⟩

theorem outside (x : α) (away : b.locate x = none) :
    (event l b four p).units x = p.units x := by
  simp only [event,unitAt,away]

theorem member (x : α) (a n : Nat) (loc : b.locate x = some (a,n)) :
    (p.units x) ∈ group b p a := by
  exact List.mem_map_of_mem (List.mem_of_getElem? ((b.position x a n).mp loc).2)

theorem aborted (x : α) (a n : Nat) (loc : b.locate x = some (a,n))
    (stop : blocked l (group b p a)) :
    (event l b four p).units x = p.units x := by
  simp [event,unitAt,loc,schedule,stop]

theorem applied (x : α) (a n : Nat) (loc : b.locate x = some (a,n))
    (go : blocked l (group b p a) = false)
    {pc block} (hb : (p.units x).code.blocks pc = some block) :
    HEq (((event l b four p).units x).code.blocks pc) (some { block with
      instructions := arrange l (observed l (group b p a)) 0 (block.instructions.map normalize) }) := by
  have eq : (event l b four p).units x = transform l (observed l (group b p a)) four (p.units x) := by
    simp [event,unitAt,loc,schedule,go]
  rw [eq]
  exact heq_of_eq (actual _ _ _ (p.valid x) hb)
#print axioms safe
#print axioms sound
#print axioms outside
#print axioms member
#print axioms aborted
#print axioms applied
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

private abbrev Line := Code (fun _ => 8)

private def single (xs : Line) : FiniteUnit where
  code := ⟨fun _ => 8,fun _ => false,0,fun pc =>
    if pc = 0 then some ⟨[0,1],xs,.ret⟩ else none⟩
  keys := [0]
  covers := by
    intro pc b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps t hit e he
    simp only [layout] at hit
    split at hit <;> simp at hit
    rcases hit with ⟨rfl,rfl⟩
    contradiction

private def plane : Layout :=
  ⟨fun a => a == 0,fun a => a == 1,by intros; simp_all,fun a => a / 2,65535⟩

private def pending : Line := [.store 0 0 8 0 (by decide),.store 0 3 2 1 (by decide)]
private def reader : Line := [.load 2 1 0,.load 3 1 0]
private def publish : Line := [.commit 0 1 0 8 []]
private def writer := single (pending ++ reader ++ publish)
private def remote := single [.load 2 0 0]
private def opaqueRead := single [.pureOp 2 [] (fun _ _ _ => ⟨0,0⟩)]

theorem legal : SSA.Valid writer ∧ SSA.Valid remote ∧ SSA.Valid opaqueRead := by
  simp only [← check_iff]
  decide +kernel

theorem overlap :
    arrange plane (observed plane [writer]) 0 (pending ++ reader ++ publish) =
      reader ++ pending ++ publish := by cbv

theorem remote_observer :
    arrange plane (observed plane [writer,remote]) 0 (pending ++ reader ++ publish) =
      pending ++ reader ++ publish := by cbv

theorem barrier :
    arrange plane (observed plane [writer]) 0 (pending ++ [.runtimeEvent 4 []] ++ reader ++ publish) =
      pending ++ [.runtimeEvent 4 []] ++ reader ++ publish := by cbv

theorem refuse (four : Bool) :
    schedule plane four [writer,opaqueRead] writer = writer := by rfl

theorem no_publication :
    arrange plane (observed plane []) 0 (pending ++ reader) = pending ++ reader := by cbv
#print axioms legal
#print axioms overlap
#print axioms remote_observer
#print axioms barrier
#print axioms refuse
#print axioms no_publication
end Optimizer.Sir.Execution.Pending
