import SirSparseMixed

namespace Optimizer.Sir.Execution.Parallel.Lazy.Kinds
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Targets (Fact Site)
open Projected.Working
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {ev ap : Lane Annotated} {done : List Range}


theorem no_working (slot : Discipline.Slot l p) (summary : Instruction w → Option Targets.Call)
    {ins : Instruction w} (ok : Sites.Pass l p (Targets.project summary ins)) :
    p.src ∉ Access.direct ins := by
  intro mem
  cases ins with
  | load d a offset =>
    obtain rfl : p.src = a := List.mem_singleton.mp mem
    exact Bool.false_ne_true ((Sites.no_staged_read ok rfl).1.symm.trans slot.working)
  | store a | observedStore a =>
    obtain rfl : p.src = a := List.mem_singleton.mp mem
    exact Bool.false_ne_true ((Sites.store_flags ok rfl).2.2.2.symm.trans slot.working)
  | commit a b off n tr =>
    have touch : p.src = a ∨ p.src = b := by simpa [Access.direct] using mem
    have key := touch.imp (fun h => congrArg l.object h.symm) (fun h => congrArg l.object h.symm)
    change Sites.Pass l p (.commit a b (.exact off) n (!tr.isEmpty)) at ok
    obtain ⟨_,_,_,sparse,stable,_⟩ := Sites.direction ok key
    rcases touch with rfl|rfl
    · exact Bool.false_ne_true ((l.separate _ sparse).1.symm.trans slot.working)
    · exact l.distinct _ slot.working stable
  | _ => contradiction

theorem absent (slot : Discipline.Slot l p) {xs : List Site}
    (selected : Targets.sparse (Targets.inventory l partialEvent xs) (l.object p.src))
    (u : Lane Annotated) (summary : Instruction u.unit.unit.code.width → Option Targets.Call)
    (sub : Targets.code u.unit.unit summary ⊆ xs) :
    uses p u = false := by
  apply List.any_eq_false.mpr
  intro ins m
  obtain ⟨⟨_,block⟩,dense⟩ := Targets.sparse_mem l (sub (List.mem_map_of_mem m)) selected
  exact fun hit =>
    no_working slot summary (ins := ins) ⟨block,dense⟩ (List.contains_iff_mem.mp hit)

#print axioms no_working
#print axioms absent
end Optimizer.Sir.Execution.Parallel.Lazy.Kinds

namespace Optimizer.Sir.Execution.Parallel.Lazy.Kinds
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Targets (Fact Site)
open Projected.Working
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {ev ap : Lane Annotated} {done : List Range}


theorem missing (slot : Discipline.Slot l p)
    (candidate : Access.candidate l.toGraph (Trial.effects info) (l.object p.src) k i)
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (selected : Discipline.sparseMode l info ev ap (l.object p.src)) : Sites.used p k = false := by
  have left := absent slot selected ev (info ev.unit) (fun _ h => List.mem_append_left _ h)
  have right := absent slot selected ap (info ap.unit) (fun _ h => List.mem_append_right _ h)
  apply List.any_eq_false.mpr
  intro a m
  apply Bool.eq_false_iff.mp
  have all := m
  rw [decomposition k i x y] at m
  simp only [between,List.mem_append,List.mem_cons] at m
  by_cases eval : a = ev
  · exact eval.symm ▸ left
  by_cases app : a = ap
  · exact app.symm ▸ right
  apply unused (clear_of_unused _ _ k i p (locations _ _ slot.toRegions).staged candidate all _)
  apply (Access.exclusive _ _ _ _ _ candidate).2
  simp only [List.mem_append]
  grind

/-- Both directions use the actual application. A successful trial
    has to remove its candidate commit, including its source address. -/
theorem classify (slot : Discipline.Slot l p)
    (hit : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    Sites.used p k ↔ Discipline.sparseMode l info ev ap (l.object p.src) = false := by
  refine ⟨fun h => Bool.eq_false_iff.mpr fun mode =>
    Bool.false_ne_true ((missing slot (Trial.candidate _ _ _ hit) x y mode).symm.trans h),?_⟩
  intro onlyDense
  obtain ⟨a,b,left,right,pub,off⟩ := Trial.entries l info k hit
  cases Option.some.inj (x.symm.trans left)
  cases Option.some.inj (y.symm.trans right)
  obtain ⟨ins,m,present⟩ := List.any_eq_true.mp pub
  cases ins <;> try contradiction
  case commit a b off' n tr =>
    simp only [Access.publication,Bool.and_eq_true,beq_iff_eq] at present
    have dst : l.stable b := beq_iff_eq.mp present.1.1.1.2
    have mem : Site.commit a b (.exact off') n (!tr.isEmpty) ∈ Trial.code info ev.unit ap.unit :=
      Trial.in_application info ev.unit ap.unit m
    have eq := present.2
    rw [← eq] at off
    rcases Targets.removed l _ mem dst off with dense|sparse
    · have address := slot.unique a dense.1 eq
      exact List.any_eq_true.mpr ⟨ap,List.mem_append_right _ (List.mem_of_getElem? y),
        List.any_eq_true.mpr ⟨_,m,by simp [Access.direct,address]⟩⟩
    · rw [eq] at sparse
      exact False.elim (Bool.false_ne_true (onlyDense.symm.trans (Targets.sparse_target.mp sparse.2).1))

#print axioms missing
#print axioms classify
end Optimizer.Sir.Execution.Parallel.Lazy.Kinds

namespace Optimizer.Sir.Execution.Parallel.Lazy.Kinds
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Targets (Fact Site)
open Projected.Working
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {ev ap : Lane Annotated} {done : List Range}


/-- Check every commit in the source, including unreachable blocks.
    Its staged address follows the object's storage protocol. -/
def Protocol (l : Rewrite.Layout) (p : Range) (k : Kernel Annotated) :=
  ∀ a ∈ k.applications, ∀ src dst n,
    Instruction.commit src dst 0 n [] ∈ Access.code a.unit.unit →
    EventGraph.staged l.toGraph src → l.stable dst →
    l.object src = l.object dst → l.object src = l.object p.src → src = p.src

theorem used (protocol : Protocol l p k) (hit : Trial.chosen l info k i (l.object p.src)) :
    Sites.used p k := by
  obtain ⟨_,ap,_,y,pub,_⟩ := Trial.entries l info k hit
  obtain ⟨ins,m,present⟩ := List.any_eq_true.mp pub
  cases ins <;> try contradiction
  case commit a b k' n tr =>
    simp only [Access.publication,Window.staticOffset,Window.stableTarget,Window.sameObject,
      Bool.and_eq_true,beq_iff_eq,List.isEmpty_iff] at present
    obtain ⟨⟨⟨⟨⟨rfl,staged⟩,stable⟩,same⟩,rfl⟩,key⟩ := present
    have here := List.mem_of_getElem? y
    have address := protocol ap here a b n m staged stable same key
    exact List.any_eq_true.mpr ⟨ap,List.mem_append_right _ here,
      List.any_eq_true.mpr ⟨_,m,by simp [Access.direct,address]⟩⟩

theorem storage (kind : Mixed.Kind l ps p) (protocol : Protocol l p k)
    (idle : (∀ i, Trial.chosen l info k i (l.object p.src) = false) → Sites.used p k = false)
    (sized : p ∈ ps → ∀ a ∈ k.units, Sites.SizedUnit p a.unit.unit) :
    Mixed.Storage l info ps p k := by
  refine ⟨idle,?_,fun _ _ h => used protocol h,sized⟩
  intro miss i ev ap hit x y
  cases kind with
  | sparse h => contradiction
  | working slot => exact (classify slot hit x y).mp (used protocol hit)

#print axioms used
#print axioms storage
end Optimizer.Sir.Execution.Parallel.Lazy.Kinds

namespace Optimizer.Sir.Execution.Parallel.Lazy.Kinds
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Targets (Fact Site)
open Projected.Working
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {ev ap : Lane Annotated} {done : List Range}


open Batch.Discovery (Address activeKey targets finite target_iff)
variable (l : Rewrite.Layout) (address : Address l) (ps : List Range)

def sparse (o : Nat) := ps.find? (fun q => l.object q.src == o)

def slot (o : Nat) := (sparse l ps o).getD (Batch.Discovery.slot l address o)

theorem absent_slot (none : sparse l ps o = none) :
    o ∉ Batch.objects l ps := by
  intro mem
  obtain ⟨q,h,key⟩ := List.mem_map.mp mem
  exact List.find?_eq_none.mp none q h (beq_iff_eq.mpr key)

theorem key (s : Program Annotated) (info : Trial.Info) (hit : activeKey l info s o) :
    l.object (slot l address ps o).src = o := by
  unfold slot
  cases seen : sparse l ps o with
  | some a =>
    have yes := List.find?_some seen
    exact beq_iff_eq.mp yes
  | none => exact Batch.Discovery.key_eq l info s address hit

theorem kind (s : Program Annotated) (info : Trial.Info) (hit : activeKey l info s o) :
    Mixed.Kind l ps (slot l address ps o) := by
  have eq := key l address ps s info hit
  unfold slot at eq ⊢
  cases seen : sparse l ps o with
  | some a => exact .sparse (List.mem_of_find?_eq_some seen)
  | none =>
    rw [seen] at eq
    exact .working (Batch.Discovery.valid_slot _ _ _) (eq.symm ▸ absent_slot l ps seen)

#print axioms absent_slot
#print axioms key
#print axioms kind
end Optimizer.Sir.Execution.Parallel.Lazy.Kinds

namespace Optimizer.Sir.Execution.Parallel.Lazy.Kinds
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Targets (Fact Site)
open Projected.Working
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {ev ap : Lane Annotated} {done : List Range}


open Batch.Discovery (Address activeKey targets finite target_iff)
variable (l : Rewrite.Layout) (info : Trial.Info) (s : Program Annotated)
variable (address : Address l) (ps : List Range) (keys : List Nat)

def objects := (targets l info s keys).map (slot l address ps)

theorem keys_eq (all : finite s keys) :
    Batch.objects l (objects l info s address ps keys) = targets l info s keys := by
  rw [Batch.objects,objects,List.map_map]
  apply List.map_congr_left (g := id) _ |>.trans (List.map_id _)
  intro o m
  exact key l address ps s info ((target_iff _ _ _ _ all).mp m)

theorem covers (all : finite s keys) :
    Batch.Covers l info (objects l info s address ps keys) s := by
  intro e t hit i o pick
  have active : activeKey l info s o := ⟨e,t,hit,i,pick⟩
  have m := (target_iff _ _ _ _ all).mpr active
  exact ⟨_,List.mem_map_of_mem m,(key _ address ps _ _ active).symm⟩

theorem kinds (all : finite s keys) (mem : p ∈ objects l info s address ps keys) :
    Mixed.Kind l ps p := by
  obtain ⟨o,m,rfl⟩ := List.mem_map.mp mem
  exact kind _ address ps _ _ ((target_iff _ _ _ _ all).mp m)

#print axioms keys_eq
#print axioms covers
#print axioms kinds
end Optimizer.Sir.Execution.Parallel.Lazy.Kinds

namespace Optimizer.Sir.Execution.Parallel.Lazy.Kinds
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Batch (Mask Selection Basic)
open Plan (Slots)
open Discipline (ordinary ordinaryUnit)
open Projected.Lanes
open Targets (Fact Site)
open Projected.Working
variable {d : Mask} {ps : List Range} {u : FiniteUnit}
variable {l : Rewrite.Layout} {o : Nat} {a : Lane Annotated}
variable {k : Kernel Annotated} {info : Trial.Info}
variable {ev ap : Lane Annotated} {done : List Range}


open Batch.Discovery (Address activeKey finite target_iff)
variable (l : Rewrite.Layout) (info : Trial.Info) (s : Program Annotated)
variable (address : Address l) (ps : List Range) (keys : List Nat)

/-- The source layout supplies sparse slots and the address decoder
    for all remaining objects. It need not list any optimization sites. -/
structure Inputs : Prop where
  slots : Slots l ps
  distinct : (Batch.objects l ps).Nodup
  code : ∀ e t, s.events e = some t → Basic t
  protocol : ∀ o, activeKey l info s o → ∀ e t, s.events e = some t →
    Protocol l (slot l address ps o) t
  bounds : ∀ p ∈ ps, ∀ e t, s.events e = some t →
    ∀ a ∈ t.units, Sites.SizedUnit p a.unit.unit
  idle : ∀ o, activeKey l info s o → ∀ e t, s.events e = some t →
    (∀ i, Trial.chosen l info t i o = false) → Sites.used (slot l address ps o) t = false
  observe : ∀ o, activeKey l info s o → ∀ a ∈ s.observe,
    ordinaryUnit a.unit.unit ∧ uses (slot l address ps o) a = false

theorem source (all : finite s keys) (h : Inputs l info s address ps) :
    Mixed.Source l info ps s (objects l info s address ps keys) := by
  refine ⟨h.slots,h.distinct,h.code,fun _ => kinds _ _ _ _ _ _ all,?_,?_⟩
  · intro p m e t hit
    obtain ⟨o,mem,rfl⟩ := List.mem_map.mp m
    have active := (target_iff _ _ _ _ all).mp mem
    apply storage (kind _ address ps _ _ active) (h.protocol o active e t hit)
    · rw [key _ address ps _ _ active]
      exact h.idle o active e t hit
    · exact fun m => h.bounds _ m e t hit
  · intro p m
    obtain ⟨o,mem,rfl⟩ := List.mem_map.mp m
    exact h.observe o ((target_iff _ _ _ _ all).mp mem)

theorem all_inputs (all : finite s keys) (h : Inputs l info s address ps)
    (m : Memory) (requests : List Input) (args : Sequence.valid four s requests) :
    interpret four (Mixed.stableView l) s (Schedule.execute four l ps) m requests =
      interpret four (Mixed.stableView l) (Trial.publish l info s)
        (Schedule.execute four l ps) m requests := by
  apply Mixed.all_stable _ _ _ _ _ (source l info s address ps keys all h) _
    (covers l info s address ps keys all) m requests args
  rw [keys_eq l info s address ps keys all]
  exact Batch.Discovery.distinct l info s keys

#print axioms source
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Lazy.Kinds
