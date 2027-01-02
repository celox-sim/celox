import SirSparseEdit

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


/-- The decoder maps one stable and one sparse address to the object.
    Its logical width can be much smaller than the machine index limit. -/
structure Slot (l : Rewrite.Layout) (p : Range) : Prop extends Region l p where
  unique : ∀ a, l.sparse a → l.object a = l.object p.src → a = p.src
  origin : p.off = 0

def Sized (p : Range) : Instruction w → Prop
  | .load d a k => a = p.dst → k + w d ≤ p.bits
  | .store a k n .. => a = p.src → k+n ≤ p.bits
  | _ => True

def SizedUnit (p : Range) (u : FiniteUnit) :=
  ∀ i ∈ Access.code u, Sized p i

def Pass (l : Rewrite.Layout) (p : Range) (s : Site) :=
  let o := l.object p.src
  let facts := Targets.collect l partialEvent s
  Fact.blocked o ∉ facts ∧ .dense o ∉ facts

def OK (l : Rewrite.Layout) (p : Range) (ins : Instruction w) :=
  allowed l p (Action.decode p ins)

theorem unrelated (slot : Slot l p) (diff : l.object a ≠ l.object p.src) :
    Remote l p a :=
  ⟨fun h => diff (h ▸ rfl),fun h => diff (h ▸ slot.same),
    Bool.eq_false_iff.mpr fun h => diff (of_decide_eq_true ((Rewrite.chosen_iff ..).mp h).2)⟩

theorem remote (slot : Slot l p) (same : l.object a = l.object p.src)
    (left : a ≠ p.src) (right : a ≠ p.dst) (none : l.working a = false) :
    Remote l p a := by
  refine ⟨left,right,Bool.eq_false_iff.mpr fun yes => ?_⟩
  have staged := ((Rewrite.chosen_iff ..).mp yes).1
  have sparse : l.sparse a := by simpa [EventGraph.staged,none] using staged
  exact left (slot.unique _ sparse same)

theorem destination (slot : Slot l p) (known : l.stable a) (same : l.object a = l.object p.src) :
    a = p.dst := by
  rw [← l.already a known,← l.already p.dst slot.stable,same,slot.same]

theorem sparse_region (h : Rewrite.region l a = .sparse) : l.sparse a := by
  unfold Rewrite.region at h
  split at h <;> try contradiction
  split at h <;> first | assumption | split at h <;> contradiction

#print axioms unrelated
#print axioms remote
#print axioms destination
#print axioms sparse_region
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


variable {tr sites : Bool}

theorem no_staged_read (ok : Pass l p (.load a (.exact off) n))
    (same : l.object a = l.object p.src) : l.working a = false ∧ l.sparse a = false := by
  constructor
  · exact Bool.eq_false_iff.mpr fun active =>
      ok.2 (by simp [Targets.collect,(Discipline.working _).mpr active,denseRead,same])
  · exact Bool.eq_false_iff.mpr fun active =>
      ok.1 (by simp [Targets.collect,Discipline.sparse _ active,denseRead,sparseRead,same])

theorem store_flags (ok : Pass l p (.store a (.exact off) n tr sites))
    (same : l.object a = l.object p.src) :
    tr = false ∧ sites = false ∧ l.stable a = false ∧ l.working a = false := by
  have no : (publicWrite (Rewrite.region l a) || tr || sites) = false := by
    apply Bool.eq_false_iff.mpr
    intro bad
    exact ok.1 (by simp [Targets.collect,bad,same])
  obtain ⟨⟨stable,t⟩,s⟩ := show
      (publicWrite (Rewrite.region l a) = false ∧ tr = false) ∧ sites = false from
        by simpa only [Bool.or_eq_false_iff] using no
  refine ⟨t,s,Bool.eq_false_iff.mpr ?_,Bool.eq_false_iff.mpr ?_⟩
  · intro active
    rw [Targets.stable_region l active] at stable
    contradiction
  · intro active
    exact ok.2 (by simp [Targets.collect,t,s,(Discipline.working _).mpr active,
      publicWrite,denseWrite,same])

theorem load_ok (slot : Slot l p) (ok : Pass l p (.load a (.exact off) (w d)))
    (bound : a = p.dst → off + w d ≤ p.bits) :
    OK l p (Instruction.load (width := w) d a off) := by
  by_cases hit : a = p.dst
  · have inside : inside p off (w d) := by simp [inside,slot.origin,bound hit]
    simp [OK,allowed,full,Action.decode,hit,Ne.symm p.distinct,Action.legal,Action.op,aligned,inside]
  have away : Remote l p a := by
    by_cases same : l.object a = l.object p.src
    · have no := no_staged_read ok same
      exact remote slot same (fun h => Bool.false_ne_true (no.2.symm.trans (h ▸ slot.sparse))) hit no.1
    · exact unrelated slot same
  simp [OK,allowed,full,Action.decode,away.src,away.dst,Action.legal,Action.independent,
    Discipline.skip away,aligned,Access.direct,away.skip]

#print axioms no_staged_read
#print axioms store_flags
#print axioms load_ok
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


variable {tr : List Trigger} {sites : List Nat}

theorem store_ok (slot : Slot l p) (ok : Pass l p (.store a (.exact off) n false false))
    (bound : a = p.src → off+n ≤ p.bits) (fit : n ≤ w x) :
    OK l p (Instruction.store (width := w) a off n x fit) := by
  by_cases hit : a = p.src
  · have inside : inside p off n := by simp [inside,slot.origin,bound hit]
    simp [OK,allowed,full,Action.decode,hit,Action.legal,Action.op,aligned,inside]
  have away : Remote l p a := by
    by_cases same : l.object a = l.object p.src
    · obtain ⟨_,_,stable,working⟩ := store_flags ok same
      exact remote slot same hit (fun h => Bool.false_ne_true (stable.symm.trans (h ▸ slot.stable))) working
    · exact unrelated slot same
  simp [OK,allowed,full,Action.decode,away.src,Action.legal,Action.independent,
    Discipline.skip away,aligned,Access.direct,away.skip]

theorem observed_ok (slot : Slot l p)
    (ok : Pass l p (.store a (.exact off) n (!tr.isEmpty) (!sites.isEmpty)))
    (attached : tr ≠ [] ∨ sites ≠ []) (fit : n ≤ w x) :
    OK l p (Instruction.observedStore (width := w) a off n x fit tr sites) := by
  have away : Remote l p a := by
    apply unrelated slot
    intro same
    obtain ⟨quiet,empty,_⟩ := store_flags ok same
    simp only [Bool.not_eq_false',List.isEmpty_iff] at quiet empty
    exact attached.elim (fun h => h quiet) (fun h => h empty)
  simp [OK,allowed,full,Action.decode,Action.legal,Action.independent,
    Discipline.skip away,aligned,Access.direct,away.skip]

theorem foreign_ok (ha : Remote l p a) (hb : Remote l p b) :
    OK l p (Instruction.commit (width := w) a b off n tr) := by
  cases tr <;> simp [OK,allowed,full,Action.decode,ha.src,ha.dst,Action.legal,
    Action.independent,Discipline.skip ha,Discipline.skip hb,aligned,Access.direct,ha.skip,hb.skip]

#print axioms store_ok
#print axioms observed_ok
#print axioms foreign_ok
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


variable {tr : Bool}

/-- Reject every commit to another object, including a zero-width
    one. The marker width does not bound the dirty set. -/
theorem direction (ok : Pass l p (.commit a b (.exact off) n tr))
    (touch : l.object a = l.object p.src ∨ l.object b = l.object p.src) :
    l.object a = l.object p.src ∧ l.object b = l.object p.src ∧ tr = false ∧
    l.sparse a ∧ l.stable b ∧ off = 0 := by
  have absent : Fact.blocked (l.object p.src) ∉ Targets.commit l partialEvent a b (.exact off) tr :=
    fun h => ok.1 (List.mem_append_right _ h)
  have no : Fact.dense (l.object p.src) ∉ Targets.commit l partialEvent a b (.exact off) tr :=
    fun h => ok.2 (List.mem_append_right _ h)
  have same : (foreign (l.object a) (l.object b) || tr) = false := by
    apply Bool.eq_false_iff.mpr
    intro bad
    apply absent
    rw [Targets.commit,if_pos (Bool.or_eq_true_iff.mpr (.inl bad))]
    rcases touch with h|h <;> simp [h]
  have ⟨eq,quiet⟩ : l.object a = l.object b ∧ tr = false := by simpa [foreign] using same
  have left := touch.elim id (fun h => eq.trans h)
  have right := eq.symm.trans left
  refine ⟨left,right,quiet,?_⟩
  subst tr
  cases x : Rewrite.region l a <;> cases y : Rewrite.region l b <;>
    simp [Targets.commit,foreign,left,right,Targets.Offset.constant,Targets.Offset.start,
      x,y,seed,Projected.Working.publish,Projected.Working.flush,partialEvent,atStart] at absent no
  split at absent
  · exact ⟨sparse_region x,(Discipline.stable b).mp y,by assumption⟩
  · exact (absent List.mem_cons_self).elim

theorem copy_ok {tr : List Trigger} (slot : Slot l p)
    (ok : Pass l p (.commit a b (.exact off) n (!tr.isEmpty))) :
    OK l p (Instruction.commit (width := w) a b off n tr) := by
  by_cases touch : l.object a = l.object p.src ∨ l.object b = l.object p.src
  · obtain ⟨left,right,quiet,src,dst,zero⟩ := direction ok touch
    simp only [Bool.not_eq_false',List.isEmpty_iff] at quiet
    subst tr off
    have eq := slot.unique a src left
    have target := destination slot dst right
    simp [OK,allowed,full,Action.decode,eq,target,Action.legal,Action.op,aligned,inside]
  · exact foreign_ok (unrelated slot (not_or.mp touch).1) (unrelated slot (not_or.mp touch).2)

#print axioms direction
#print axioms copy_ok
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


theorem inspect (slot : Slot l p) (info : Instruction w → Option Targets.Call)
    {ins : Instruction w} (plain : ordinary ins) (size : Sized p ins)
    (ok : Pass l p (Targets.project info ins)) : OK l p ins := by
  cases ins with
  | load => exact load_ok slot ok size
  | store => exact store_ok slot ok size _
  | observedStore => exact observed_ok slot ok plain _
  | commit => exact copy_ok slot ok
  | localOp op =>
    cases op <;> try rfl
    case other x => cases x <;> first | contradiction | rfl
  | _ => first | contradiction | rfl

theorem derive (slot : Slot l p) {xs : List Site}
    (select : Targets.sparse (Targets.inventory l partialEvent xs) (l.object p.src))
    (u : FiniteUnit) (info : Instruction u.code.width → Option Targets.Call)
    (plain : ordinaryUnit u) (size : SizedUnit p u) (sub : Targets.code u info ⊆ xs) :
    bodyOK l p u := by
  apply List.all_eq_true.mpr
  intro a m
  obtain ⟨i,mem,rfl⟩ := List.mem_map.mp m
  obtain ⟨⟨_,block⟩,dense⟩ := Targets.sparse_mem l (sub (List.mem_map_of_mem mem)) select
  exact inspect slot info (plain _ mem) (size _ mem) ⟨block,dense⟩

theorem endpoints_ok (slot : Slot l p) (info : Trial.Info) (ev ap : Lane Annotated)
    (left : ordinaryUnit ev.unit.unit) (right : ordinaryUnit ap.unit.unit)
    (leftSize : SizedUnit p ev.unit.unit) (rightSize : SizedUnit p ap.unit.unit)
    (selected : Discipline.sparseMode l info ev ap (l.object p.src)) :
    bodyOK l p ev.unit.unit ∧ bodyOK l p ap.unit.unit :=
  ⟨derive slot selected _ (info ev.unit) left leftSize (fun _ m => List.mem_append_left _ m),
   derive slot selected _ (info ap.unit) right rightSize (fun _ m => List.mem_append_right _ m)⟩

#print axioms inspect
#print axioms derive
#print axioms endpoints_ok
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


/-- Dense selection excludes even a single occurrence of this sparse
    address. Check both operands of a copy, including its destination. -/
theorem no_sparse (region : Region l p) (summary : Instruction w → Option Targets.Call)
    {ins : Instruction w} (ok : Discipline.allowed l p (Targets.project summary ins)) :
    p.src ∉ Access.direct ins := by
  intro mem
  cases ins with
  | load d a offset =>
    obtain rfl : p.src = a := List.mem_singleton.mp mem
    exact Bool.false_ne_true ((Discipline.no_sparse_load ok rfl).symm.trans region.sparse)
  | store a | observedStore a =>
    obtain rfl : p.src = a := List.mem_singleton.mp mem
    exact Bool.false_ne_true ((Discipline.no_sparse_store ok rfl).symm.trans region.sparse)
  | commit a b off n tr =>
    have touch : p.src = a ∨ p.src = b := by simpa [Access.direct] using mem
    have key := touch.imp (fun h => congrArg l.object h.symm) (fun h => congrArg l.object h.symm)
    change Discipline.allowed l p (.commit a b (.exact off) n (!tr.isEmpty)) at ok
    obtain ⟨left,right,empty,_⟩ := Discipline.local_copy ok key
    rw [empty] at ok
    have dirs := Discipline.directions ok left right
    have sparse := Discipline.sparse _ region.sparse
    rcases touch with rfl|rfl <;> simp [sparse] at dirs
  | _ => contradiction

theorem absent (region : Region l p) {xs : List Site}
    (selected : Targets.dense (Targets.inventory l partialEvent xs) (l.object p.src))
    (u : Lane Annotated) (summary : Instruction u.unit.unit.code.width → Option Targets.Call)
    (sub : Targets.code u.unit.unit summary ⊆ xs) :
    uses p u = false := by
  apply List.any_eq_false.mpr
  intro ins m
  obtain ⟨⟨_,block⟩,store,copy⟩ := Targets.dense_mem l (sub (List.mem_map_of_mem m)) selected
  exact fun hit =>
    no_sparse region summary (ins := ins) ⟨block,store,copy⟩ (List.contains_iff_mem.mp hit)

theorem missing (region : Region l p) (candidate : Access.candidate l.toGraph (Trial.effects info)
    (l.object p.src) k i) (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (selected : Trial.eligible l info p ev ap) : ∀ a ∈ k.units, uses p a = false := by
  have left := absent region selected ev (info ev.unit) (fun _ h => List.mem_append_left _ h)
  have right := absent region selected ap (info ap.unit) (fun _ h => List.mem_append_right _ h)
  intro a m
  have all := m
  rw [decomposition k i x y] at m
  simp only [between,List.mem_append,List.mem_cons] at m
  by_cases eval : a = ev
  · exact eval.symm ▸ left
  by_cases app : a = ap
  · exact app.symm ▸ right
  apply unused (clear_of_unused _ _ k i p region.locations.staged candidate all _)
  apply (Access.exclusive _ _ _ _ _ candidate).2
  simp only [List.mem_append]
  grind

#print axioms no_sparse
#print axioms absent
#print axioms missing
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


/-- Classify a selected object just by whether its sparse address
    occurs in the original kernel. The application guard guarantees a
    true publication site. Neither mode is supplied to the proof. -/
def used (p : Range) (k : Kernel Annotated) := k.units.any (uses p)

theorem classify (slot : Slot l p)
    (hit : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    used p k ↔ Discipline.sparseMode l info ev ap (l.object p.src) := by
  obtain ⟨a,b,left,right,pub,off⟩ := Trial.entries l info k hit
  cases Option.some.inj (x.symm.trans left)
  cases Option.some.inj (y.symm.trans right)
  rcases Discipline.modes l info ev ap pub off with dense|sparse
  · have on := (Targets.dense_target.mp dense).1
    have none := missing slot.toRegion (Trial.candidate l info k hit) x y on
    have no : used p k = false := List.any_eq_false.mpr fun a h => fun started => Bool.false_ne_true ((none a h).symm.trans started)
    simp only [no,Bool.false_eq_true,false_iff]
    exact fun yes => Bool.false_ne_true ((Targets.exclusive _ _ on).symm.trans yes)
  · have on := (Targets.sparse_target.mp sparse).1
    have active : Discipline.sparseMode l info ev ap (l.object p.src) := on
    refine ⟨fun _ => active,fun _ => ?_⟩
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
      · rw [eq] at dense
        exact (Bool.false_ne_true ((Targets.one_map dense.2).symm.trans sparse)).elim
      · have address := slot.unique a sparse.1 eq
        exact List.any_eq_true.mpr ⟨ap,List.mem_append_right _ (List.mem_of_getElem? y),
          List.any_eq_true.mpr ⟨_,m,by simp [Access.direct,address]⟩⟩

#print axioms classify
end Optimizer.Sir.Execution.Parallel.Lazy.Sites

namespace Optimizer.Sir.Execution.Parallel.Lazy.Sites
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Targets (Fact Site)
open Discipline (Remote ordinary ordinaryUnit)
open Projected.Working
variable {g : Pair} {l : Rewrite.Layout} {x a b d off n : Nat}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


theorem unused_iff {u : Lane Annotated} (plain : ordinaryUnit u.unit.unit) :
    Dense.clear (Trial.effects info) p u ↔ uses p u = false := by
  refine ⟨Lazy.unused,?_⟩
  intro unused
  apply List.all_eq_true.mpr
  intro ins m
  have no := List.any_eq_false.mp unused _ m
  simp only [Batch.plain_effect info (plain _ m),Batch.no_indirect info (plain _ m)]
  simpa using no

/-- A single selected sparse object. All other storage can be accessed
    normally. Data widths come from the source memory layout. -/
structure Inputs (l : Rewrite.Layout) (info : Trial.Info) (p : Range)
    (k : Kernel Annotated) : Prop where
  ordinary : Batch.Basic k
  bounds : ∀ a ∈ k.units, SizedUnit p a.unit.unit
  privateUse : used p k ↔ ∃ i, Trial.chosen l info k i (l.object p.src)

theorem certified (slot : Slot l p)
    (scope : ∀ i o, Trial.chosen l info k i o → o = l.object p.src)
    (h : Inputs l info p k) : Lazy.Certified l info p k := by
  by_cases active : used p k
  · obtain ⟨i,selected⟩ := h.privateUse.mp active
    obtain ⟨ev,ap,x,y,_,_⟩ := Trial.entries l info k selected
    have left : ev ∈ k.units := List.mem_append_left _ (List.mem_of_getElem? x)
    have right : ap ∈ k.units := List.mem_append_right _ (List.mem_of_getElem? y)
    obtain ⟨a,b⟩ := endpoints_ok slot info ev ap (h.ordinary _ left) (h.ordinary _ right)
      (h.bounds _ left) (h.bounds _ right) ((classify slot selected x y).mp active)
    exact .active selected x y (fun _ m => Discipline.direct info (h.ordinary _ m)) a b
  · refine .inactive (fun i o => Bool.eq_false_iff.mpr fun hit =>
      active (h.privateUse.mpr ⟨i,scope i o hit ▸ hit⟩)) ?_
    intro a m
    exact ⟨Discipline.direct info (h.ordinary _ m),(unused_iff (h.ordinary _ m)).mpr
      (Bool.eq_false_iff.mpr fun hit => active (List.any_eq_true.mpr ⟨a,m,hit⟩))⟩

variable (l : Rewrite.Layout) (info : Trial.Info) (p : Range) (s : Program Annotated)

theorem all_inputs {V : Type} (view : Memory → V) (observes : Observes (Dense.visible p) view)
    (slot : Slot l p) (scope : Batch.Covers l info [p] s)
    (obs : ∀ a ∈ s.observe, ordinaryUnit a.unit.unit ∧ uses p a = false)
    (events : ∀ e k, s.events e = some k → Inputs l info p k)
    (m : Memory) (inputs : List Input) (valid : Sequence.valid four s inputs) :
    interpret four view s (source four p) m inputs =
      Execution.observe four view ((Trial.publish l info s).roots.map fun a => a.unit.code) m inputs :=
  Lazy.all_inputs l info p s view observes slot.toRegion scope
    (fun a m => ⟨Discipline.direct info (obs a m).1,(unused_iff (obs a m).1).mpr (obs a m).2⟩)
    (fun e k h => certified slot (by simpa using scope e k h) (events _ _ h)) m inputs valid

#print axioms unused_iff
#print axioms certified
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Lazy.Sites
