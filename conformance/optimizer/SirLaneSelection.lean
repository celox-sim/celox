import SirLaneBatch

namespace Optimizer.Sir.Execution.Parallel.Batch.Discovery
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)

/-- Enumerate only keys present in the application at this index.
    Membership is determined by the actual kernel decision. -/
def cell (t : Kernel Annotated) (i : Nat) :=
  (((t.applications[i]?).map fun a =>
    Access.keys l.toGraph (Trial.effects info) a.unit).getD []).filter (Trial.chosen l info t i)

theorem cell_iff (t : Kernel Annotated) : o ∈ cell l info t i ↔ Trial.chosen l info t i o := by
  rw [cell,List.mem_filter]
  refine ⟨And.right,fun h => ⟨?_,h⟩⟩
  obtain ⟨_,ap,_,y,pub,_⟩ := Trial.entries l info t h
  rw [y]
  exact of_decide_eq_true (Access.publisher l.toGraph (Trial.effects info) o ap pub).1

def selected (t : Kernel Annotated) :=
  (List.range t.applications.length).flatMap (cell l info t)

theorem selected_iff (t : Kernel Annotated) :
    o ∈ selected l info t ↔ ∃ i, Trial.chosen l info t i o := by
  simp only [selected,List.mem_flatMap,List.mem_range,cell_iff]
  refine exists_congr fun i => ⟨And.right,fun hit => ⟨?_,hit⟩⟩
  obtain ⟨_,_,_,y,_⟩ := Trial.entries l info t hit
  exact (List.getElem?_eq_some_iff.mp y).1

#print axioms cell_iff
#print axioms selected_iff
end Optimizer.Sir.Execution.Parallel.Batch.Discovery

namespace Optimizer.Sir.Execution.Parallel.Batch.Discovery
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)
variable (src : Program Annotated) (keys : List Nat)

def finite := ∀ e t, src.events e = some t → e ∈ keys

def activeKey (o : Nat) :=
  ∃ e t, src.events e = some t ∧ ∃ i, Trial.chosen l info t i o

def targets : List Nat :=
  (keys.flatMap fun e => ((src.events e).map (selected l info)).getD []).eraseDups

theorem target_iff (all : finite src keys) :
    o ∈ targets l info src keys ↔ activeKey l info src o := by
  rw [targets,List.mem_eraseDups,List.mem_flatMap]
  constructor
  · rintro ⟨e,_,m⟩
    cases h : src.events e with
    | none => simp [h] at m
    | some t =>
      rw [h] at m
      exact ⟨e,t,h,(selected_iff _ _ _).mp m⟩
  · rintro ⟨e,t,h,m⟩
    refine ⟨e,all e t h,?_⟩
    rw [h]
    exact (selected_iff _ _ _).mpr m

theorem distinct : (targets l info src keys).Nodup :=
  GroupCache.unique _

#print axioms target_iff
#print axioms distinct
end Optimizer.Sir.Execution.Parallel.Batch.Discovery

namespace Optimizer.Sir.Execution.Parallel.Batch.Discovery
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)
variable (src : Program Annotated) (keys : List Nat)

/-- The WORKING region uses the same absolute keys as STABLE.
    Only keys represented by some state address need be round trips. -/
structure Address (l : Rewrite.Layout) where
  working : Nat → Nat
  region : ∀ o, l.working (working o)
  key : ∀ a, l.object (working (l.object a)) = l.object a
  lookup : ∀ a, l.working a → working (l.object a) = a

variable (address : Address l)

def slot (o : Nat) : Range :=
  let a := address.working o
  ⟨a,l.canonical (l.object a),0,l.limit,fun eq =>
    l.distinct a (address.region o) (eq.symm ▸ l.to_stable a)⟩

theorem valid_slot (o : Nat) : Slot l (slot l address o) := by
  let a := address.working o
  refine ⟨⟨address.region o,l.to_stable a,l.to_object a⟩,?_,rfl,rfl⟩
  intro b hb same
  exact (address.lookup b hb).symm.trans ((congrArg address.working same).trans
    (address.lookup a (address.region o)))

theorem key_eq (h : activeKey l info src o) : l.object (slot l address o).src = o := by
  obtain ⟨_,t,_,i,pick⟩ := h
  obtain ⟨_,ap,_,_,pub,_⟩ := Trial.entries l info t pick
  obtain ⟨ins,_,site⟩ := List.any_eq_true.mp pub
  cases ins <;> try contradiction
  case commit =>
    obtain rfl := beq_iff_eq.mp (Bool.and_eq_true_iff.mp site).2
    exact address.key _

#print axioms valid_slot
#print axioms key_eq
end Optimizer.Sir.Execution.Parallel.Batch.Discovery

namespace Optimizer.Sir.Execution.Parallel.Batch.Discovery
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)
variable (src : Program Annotated) (keys : List Nat)

variable (address : Address l)

def slots := (targets l info src keys).map (slot l address)

theorem keys_eq (all : finite src keys) :
    objects l (slots l info src keys address) = targets l info src keys := by
  rw [objects,slots,List.map_map]
  apply List.map_congr_left (g := id) _ |>.trans (List.map_id _)
  intro o m
  exact key_eq l info src address ((target_iff _ _ _ _ all).mp m)

theorem covers (all : finite src keys) : Covers l info (slots l info src keys address) src := by
  intro e t hit i o pick
  have active : activeKey l info src o := ⟨e,t,hit,i,pick⟩
  have m := (target_iff _ _ _ _ all).mpr active
  exact ⟨_,List.mem_map_of_mem m,(key_eq _ _ _ address active).symm⟩

#print axioms keys_eq
#print axioms covers
end Optimizer.Sir.Execution.Parallel.Batch.Discovery

namespace Optimizer.Sir.Execution.Parallel.Batch.Discovery
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)
variable (src : Program Annotated) (keys : List Nat)

def Public (a : Nat) := l.working a → ¬activeKey l info src (l.object a)

theorem stable_public (a : Nat) (h : l.stable a) : Public l info src a :=
  fun working => (l.distinct a working h).elim

/-- Retain every bit outside the selected WORKING slots. This includes
    STABLE even on failure exits and unselected private storage. -/
def view (m : Memory) := fun a : { a // Public l info src a } => m a.val

theorem exposes (address : Address l) (all : finite src keys)
    (m : p ∈ slots l info src keys address) {x y : Memory} (h : Dense.visible p x y) :
    view l info src x = view l info src y := by
  obtain ⟨o,mem,rfl⟩ := List.mem_map.mp m
  have active := (target_iff _ _ _ _ all).mp mem
  funext a j
  apply h
  rintro ⟨eq,_⟩
  have pub : Public l info src (slot l address o).src := eq ▸ a.property
  apply pub (valid_slot l address o).working
  rw [key_eq l info src address active]
  exact active

#print axioms stable_public
#print axioms exposes
end Optimizer.Sir.Execution.Parallel.Batch.Discovery

namespace Optimizer.Sir.Execution.Parallel.Batch.Discovery
open Optimization Dense Discipline
open Publication (Range)
variable {l : Rewrite.Layout} {p : Range} {i j o : Nat} {ps : List Range}
variable {info : Trial.Info} {t : Kernel Annotated} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)
variable (src : Program Annotated) (keys : List Nat)

variable (address : Address l)

/-- Ordinary event code with private dense WORKING slots. All
    conditions refer to the source and the original pass results. -/
structure Inputs : Prop where
  code : ∀ e t, src.events e = some t → Basic t
  events : ∀ o, activeKey l info src o → ∀ e t, src.events e = some t →
    Storage l info (slot l address o) t
  observe : ∀ o, activeKey l info src o → ∀ u ∈ src.observe,
    ordinaryUnit u.unit.unit ∧ clear (Trial.effects info) (slot l address o) u

theorem source (all : finite src keys) (h : Inputs l info src address) :
    Source l info src (slots l info src keys address) := by
  refine ⟨h.code,?_,?_,?_⟩
  · intro p m
    obtain ⟨o,_,rfl⟩ := List.mem_map.mp m
    exact valid_slot _ _ o
  · intro p m
    obtain ⟨o,mem,rfl⟩ := List.mem_map.mp m
    exact h.events o ((target_iff _ _ _ _ all).mp mem)
  · intro p m
    obtain ⟨o,mem,rfl⟩ := List.mem_map.mp m
    exact h.observe o ((target_iff _ _ _ _ all).mp mem)

theorem all_inputs (all : finite src keys) (h : Inputs l info src address)
    (m : Memory) (requests : List Input) (ok : Sequence.valid four src requests) :
    Execution.observe four (view l info src) (src.roots.map fun a => a.unit.code) m requests =
      Execution.observe four (view l info src)
        ((Trial.publish l info src).roots.map fun a => a.unit.code) m requests := by
  apply dense_inputs l info src (view l info src)
    (fun _ m _ _ => exposes l info src keys address all m)
    (source l info src keys address all h) _ (covers l info src keys address all) m requests ok
  rw [keys_eq l info src keys address all]
  exact distinct l info src keys

#print axioms source
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Batch.Discovery
