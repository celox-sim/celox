import SirLanePreservation

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

theorem ordinary_edit {ins y : Instruction w} (ok : ordinary ins)
    (h : Rewrite.instruction l d ins = some y) : ordinary y := by
  cases ins <;> simp [Rewrite.instruction,Edit.retainAccess,Edit.retainOther] at h <;>
    first | (subst y; exact ok) | (rw [← h.2]; exact ok)

theorem ordinary_code (l : Rewrite.Layout) (d : Mask) {v : FiniteUnit}
    (ok : ordinaryUnit v) : ordinaryUnit (Rewrite.unit l d v) := by
  intro ins m
  rw [body] at m
  obtain ⟨x,mem,out⟩ := List.mem_filterMap.mp m
  exact ordinary_edit (ok x mem) out

theorem plain_effect (info : Trial.Info) {v : Annotated} {ins : Instruction v.unit.code.width}
    (ok : ordinary ins) : Trial.effects info v ins = some [] := by
  cases ins <;> try rfl
  case localOp op =>
    cases op <;> try rfl
    case other x => cases x <;> first | contradiction | rfl
  all_goals contradiction

theorem no_indirect (info : Trial.Info) {v : Annotated} {ins : Instruction v.unit.code.width}
    (ok : ordinary ins) : Access.indirect (Trial.effects info v) ins = [] := by
  simp [Access.indirect,plain_effect info ok]

theorem known_effects (info : Trial.Info) (ok : ordinaryUnit u.unit.unit) :
    Access.unknownState (Trial.effects info) u.unit = false ∧
      Access.called l.toGraph (Trial.effects info) o u = false := by
  simp only [Access.unknownState,Access.called,List.any_eq_false]
  constructor
  · intro ins m
    rw [plain_effect info (ok _ m)]
    decide
  · intro ins m
    rw [no_indirect info (ok _ m)]
    simp

#print axioms ordinary_edit
#print axioms ordinary_code
#print axioms plain_effect
#print axioms no_indirect
#print axioms known_effects
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (o : Nat) (q : Nat → Bool)

def matchAt (a : Nat) := q a && l.object a == o

def probe (ins : Instruction w) := (Access.direct ins).any (matchAt l o q)

theorem match_move (free : d o = false) (a : Nat) :
    matchAt l o q (Rewrite.address l d a) = matchAt l o q a := by
  by_cases same : l.object a = o
  · rw [Rewrite.not_chosen l d (same.symm ▸ free)]
  simp [matchAt,Rewrite.object,show (l.object a == o) = false from beq_eq_false_iff_ne.mpr same]

theorem mismatch (free : d o = false) (drop : Rewrite.keep l d a b = false) :
    l.object a ≠ o ∧ l.object b ≠ o := by
  obtain ⟨hit,same,_⟩ := (Rewrite.omitted ..).mp drop
  rw [← same]
  exact ⟨fun eq => by simp [eq,free] at hit,fun eq => by simp [eq,free] at hit⟩

theorem probe_edit (free : d o = false) (ins : Instruction w) :
    (Rewrite.instruction l d ins).any (probe l o q) = probe l o q ins := by
  cases ins with
  | commit a b =>
    cases h : Rewrite.keep l d a b
    · obtain ⟨x,y⟩ := mismatch l o free h
      simp [Rewrite.instruction,h,probe,Access.direct,matchAt,x,y]
    · simp [Rewrite.instruction,h]
  | load | store | observedStore =>
    simp [Rewrite.instruction,Edit.retainAccess,probe,Access.direct,match_move l o q free]
  | _ => rfl

theorem publication_edit (free : d o = false) (ins : Instruction w) :
    (Rewrite.instruction l d ins).any (Access.publication l.toGraph o) =
      Access.publication l.toGraph o ins := by
  cases ins <;> try rfl
  case commit a b k n tr =>
    cases h : Rewrite.keep l d a b
    · simp [Rewrite.instruction,h,Access.publication,(mismatch l o free h).1]
    · simp [Rewrite.instruction,h]

#print axioms match_move
#print axioms mismatch
#print axioms probe_edit
#print axioms publication_edit
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

theorem any_edit (l : Rewrite.Layout) (d : Mask) (v : FiniteUnit)
    (test : Instruction v.code.width → Bool)
    (same : ∀ ins, (Rewrite.instruction l d ins).any test = test ins) :
    (Access.code (Rewrite.unit l d v)).any test = (Access.code v).any test := by
  rw [body]
  unfold changeCode
  induction Access.code v with
  | nil => rfl
  | cons x xs ih =>
    have eq := same x
    rw [List.filterMap_cons,List.any_cons,← eq]
    cases Rewrite.instruction l d x with
    | none => exact ih
    | some y => exact congrArg (fun z => test y || z) ih

variable (l : Rewrite.Layout) (d : Mask) (o : Nat) (info : Trial.Info)

theorem users (free : d o = false) (u : Lane Annotated) :
    Access.directUsers l.toGraph o (Rewrite.lane l d u) = Access.directUsers l.toGraph o u :=
  any_edit l d u.unit.unit _ (probe_edit l o (EventGraph.staged l.toGraph) free)

theorem publishes (free : d o = false) (u : Lane Annotated) :
    Access.publishes l.toGraph o (Rewrite.lane l d u) = Access.publishes l.toGraph o u :=
  any_edit l d u.unit.unit _ (publication_edit l o free)

theorem as_probe (ok : ordinaryUnit u.unit.unit) :
    Access.touches l.toGraph (Trial.effects info) o u =
    (Access.code u.unit.unit).any (probe l o fun _ => true) := by
  apply Bool.eq_iff_iff.mpr
  rw [Access.touches_iff,List.any_eq_true]
  refine exists_congr fun ins => and_congr_right fun m => ?_
  simp [no_indirect info (ok _ m),probe,matchAt]

#print axioms any_edit
#print axioms users
#print axioms publishes
#print axioms as_probe
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (info : Trial.Info) (p : Range)

theorem private_iff (ok : ordinaryUnit u.unit.unit) :
    clear (Trial.effects info) p u ↔
    (Access.code u.unit.unit).any (probe l (l.object p.src) (· == p.src)) = false := by
  rw [clear,List.all_eq_true,List.any_eq_false]
  refine forall_congr' fun ins => forall_congr' fun m => ?_
  simp [plain_effect info (ok _ m),no_indirect info (ok _ m),probe,matchAt]
  exact ⟨fun h x m eq => (h (eq ▸ m)).elim,fun h m => h _ m rfl rfl⟩

/-- Reattach conservative call metadata to intermediate units.
    The original call metadata can report extra failures even on
    non-call operations. No shape restriction on it is needed. -/
def conservative (w : Nat → Nat) : Calls w where
  info
    | .effect .. => .call ⟨true,true⟩
    | _ => .other
  total := by intro dst args f h; contradiction

def retag (u : Lane Annotated) : Lane Annotated :=
  ⟨u.lane,⟨u.unit.unit,conservative _⟩⟩

theorem failure_free {ins : Instruction w} (ok : ordinary ins) :
    failure (conservative w) ins = false := by
  cases ins <;> first | rfl | contradiction

#print axioms private_iff
#print axioms failure_free
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

theorem effect_free (ok : ordinaryUnit u.unit.unit) (safe : canFail u.unit = false) :
    canFail (retag (Rewrite.lane l d u)).unit = false := by
  change ((Rewrite.unit l d u.unit.unit).rows fun _ b =>
    [canStop (conservative _) b]).any id = false
  rw [rows,List.any_eq_false]
  intro x mem
  obtain ⟨pc,_,m⟩ := List.mem_flatMap.mp mem
  cases hb : u.unit.unit.code.blocks pc with
  | none => simp [hb] at m
  | some b =>
    simp only [hb,Option.map_some,Option.getD_some,List.mem_singleton] at m
    subst x
    have plain := ordinary_code l d ok
    have survives : (Rewrite.unit l d u.unit.unit).code.blocks pc = some (edit l d b) := by
      rw [blocks,hb]; rfl
    have term := (block_clear _ safe hb).1
    simp only [id_eq,canStop,Window.failedCall,Bool.not_eq_true,Bool.or_eq_false_iff]
    refine ⟨term,?_⟩
    apply List.any_eq_false.mpr
    intro y hit
    obtain ⟨ins,here,rfl⟩ := List.mem_map.mp hit
    exact Bool.eq_false_iff.mp (failure_free (plain _ (Access.contains survives here)))

variable (l : Rewrite.Layout) (d : Mask) (info : Trial.Info)

def revised (u : Lane Annotated) := retag (Rewrite.lane l d u)

theorem retag_touch (free : d o = false) (ok : ordinaryUnit u.unit.unit) :
    Access.touches l.toGraph (Trial.effects info) o (revised l d u) =
    Access.touches l.toGraph (Trial.effects info) o u := by
  rw [as_probe l o info (u := revised l d u) (ordinary_code l d ok),as_probe l o info ok]
  exact any_edit l d u.unit.unit _ (probe_edit l o _ free)

theorem retag_clear (free : d (l.object p.src) = false) (ok : ordinaryUnit u.unit.unit) :
    clear (Trial.effects info) p (revised l d u) = clear (Trial.effects info) p u := by
  apply Bool.eq_iff_iff.mpr
  rw [private_iff l info p (u := revised l d u) (ordinary_code l d ok),private_iff l info p ok]
  exact iff_of_eq (congrArg (· = false)
    (any_edit l d u.unit.unit _ (probe_edit l _ _ free)))

#print axioms effect_free
#print axioms retag_touch
#print axioms retag_clear
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable {α β : Type} {f : Nat → α → α} {xs : List α} {y : α}

theorem extract (m : y ∈ xs.mapIdx f) :
    ∃ x ∈ xs, ∃ i, y = f i x := by
  obtain ⟨j,h,rfl⟩ := List.mem_mapIdx.mp m
  exact ⟨_,List.getElem_mem _,j,rfl⟩

theorem prefix_mem (m : y ∈ (xs.mapIdx f).take i) :
    ∃ x ∈ xs.take i, ∃ j, y = f j x := by
  obtain ⟨j,h,rfl⟩ := List.mem_take_iff_getElem.mp m
  rw [List.getElem_mapIdx]
  rw [List.length_mapIdx] at h
  exact ⟨_,List.mem_take_iff_getElem.mpr ⟨j,h,rfl⟩,j,rfl⟩

theorem suffix_mem (m : y ∈ (xs.mapIdx f).drop i) :
    ∃ x ∈ xs.drop i, ∃ j, y = f j x := by
  obtain ⟨j,h,rfl⟩ := List.mem_drop_iff_getElem.mp m
  rw [List.getElem_mapIdx]
  rw [List.length_mapIdx] at h
  exact ⟨_,List.mem_drop_iff_getElem.mpr ⟨j,h,rfl⟩,i+j,rfl⟩

theorem same_map (q : α → β) (same : ∀ x ∈ xs, ∀ i, q (f i x) = q x) :
    (xs.mapIdx f).map q = xs.map q := by
  apply List.ext_getElem?
  intro j
  simp only [List.getElem?_map,List.getElem?_mapIdx]
  cases h : xs[j]? with
  | none => rfl
  | some x => exact congrArg some (same x (List.mem_of_getElem? h) j)

#print axioms extract
#print axioms prefix_mem
#print axioms suffix_mem
#print axioms same_map
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (D : Selection) (t : Kernel Annotated)

def snapshot : Kernel Annotated :=
  ⟨t.evaluations.mapIdx fun j => revised l (D j),
    t.applications.mapIdx fun j => revised l (D j)⟩

def Basic (t : Kernel Annotated) := ∀ u ∈ t.units, ordinaryUnit u.unit.unit

theorem inside (m : u ∈ (snapshot l D t).units) :
    ∃ a ∈ t.units, ∃ j, u = revised l (D j) a := by
  rcases List.mem_append.mp m with left|right
  · obtain ⟨a,ha,j,rfl⟩ := extract left
    exact ⟨a,List.mem_append_left _ ha,j,rfl⟩
  · obtain ⟨a,ha,j,rfl⟩ := extract right
    exact ⟨a,List.mem_append_right _ ha,j,rfl⟩

theorem still_basic (plain : Basic t) : Basic (snapshot l D t) := by
  intro u m
  obtain ⟨a,h,j,rfl⟩ := inside l D t m
  exact ordinary_code l (D j) (plain _ h)

theorem still_between (m : u ∈ between (snapshot l D t) i) :
    ∃ a ∈ between t i, ∃ j, u = revised l (D j) a := by
  rcases List.mem_append.mp m with left|right
  · obtain ⟨a,ha,j,rfl⟩ := suffix_mem left
    exact ⟨a,List.mem_append_left _ ha,j,rfl⟩
  · obtain ⟨a,ha,j,rfl⟩ := prefix_mem right
    exact ⟨a,List.mem_append_right _ ha,j,rfl⟩

theorem window (plain : Basic t) (ok : inWindow t i) : inWindow (snapshot l D t) i := by
  obtain ⟨length,lt,all⟩ := (inWindow_iff ..).mp ok
  apply (inWindow_iff ..).mpr
  simp only [snapshot,List.length_mapIdx]
  refine ⟨length,lt,?_⟩
  intro a m
  obtain ⟨b,mb,j,rfl⟩ := still_between l D t m
  exact effect_free (plain _ (Access.in_kernel _ _ mb)) (all b mb)

#print axioms inside
#print axioms still_basic
#print axioms still_between
#print axioms window
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (D : Selection) (t : Kernel Annotated)

theorem still_inactive (free : ∀ j, D j (l.object p.src) = false) (plain : Basic t)
    (ok : ∀ a ∈ t.units, clear (Trial.effects info) p a) :
    Dense.inactive (Trial.effects info) p (snapshot l D t).units := by
  intro u m
  refine ⟨Discipline.direct info (still_basic l D t plain u m),?_⟩
  obtain ⟨a,h,j,rfl⟩ := inside l D t m
  rw [retag_clear l _ _ (free j) (plain a h)]
  exact ok a h

#print axioms still_inactive
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (D : Selection) (t : Kernel Annotated)

variable (info : Trial.Info) (o : Nat)

theorem all_known (plain : Basic t) :
    Access.known (Trial.effects info) t ∧ t.units.any (Access.called l.toGraph
      (Trial.effects info) o) = false := by
  rw [Access.known,Bool.not_eq_true']
  exact ⟨List.any_eq_false.mpr fun a m => Bool.eq_false_iff.mp
      (known_effects (l := l) (o := o) (u := a) info (plain a m)).1,
    List.any_eq_false.mpr fun a m => Bool.eq_false_iff.mp
      (known_effects (u := a) info (plain a m)).2⟩

theorem all_users (free : ∀ j, D j o = false) :
    Access.stagedPairs l.toGraph o (snapshot l D t) = Access.stagedPairs l.toGraph o t := by
  simp only [Access.stagedPairs,Window.scanLeft,Window.scanRight,Access.part,snapshot]
  congr 1 <;> exact same_map _ fun a _ j => users l (D j) o (free j) a

theorem all_touches (free : ∀ j, D j o = false) (plain : Basic t)
    {xs : List (Lane Annotated)} (sub : xs ⊆ t.units) :
    (xs.mapIdx fun i => revised l (D i)).map (Access.touches l.toGraph (Trial.effects info) o) =
    xs.map (Access.touches l.toGraph (Trial.effects info) o) :=
  same_map _ fun _ m j => retag_touch l (D j) info (free j) (plain _ (sub m))

theorem allowed_again (free : ∀ j, D j o = false) (plain : Basic t)
    (ok : Access.allowed l.toGraph (Trial.effects info) o t i) :
    Access.allowed l.toGraph (Trial.effects info) o (snapshot l D t) i := by
  rw [Access.allowed] at ok ⊢
  rw [all_users l D t o free,(all_known l _ info o (still_basic l D t plain)).2]
  rw [(all_known l _ info o plain).2] at ok
  unfold snapshot
  rw [all_touches l D t info o free plain (xs := t.evaluations) (fun _ h => List.mem_append_left _ h),
    all_touches l D t info o free plain (xs := t.applications) (fun _ h => List.mem_append_right _ h)]
  exact ok

#print axioms all_known
#print axioms all_users
#print axioms all_touches
#print axioms allowed_again
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (D : Selection) (t : Kernel Annotated)

theorem indexed {ev ap : Lane Annotated}
    (x : t.evaluations[i]? = some ev) (y : t.applications[i]? = some ap) :
    (snapshot l D t).evaluations[i]? = some (revised l (D i) ev) ∧
    (snapshot l D t).applications[i]? = some (revised l (D i) ap) := by
  simp [snapshot,x,y]

theorem still_candidate (free : ∀ j, D j o = false) (plain : Basic t)
    (ok : Access.candidate l.toGraph (Trial.effects info) o t i) :
    Access.candidate l.toGraph (Trial.effects info) o (snapshot l D t) i := by
  obtain ⟨win,_,⟨ap,y,pub⟩,_⟩ := Access.conditions _ _ _ _ _ ok
  have allow := (Bool.and_eq_true_iff.mp ok).2
  simp only [Access.candidate,Bool.and_eq_true,Window.right,Access.part]
  refine ⟨⟨⟨window l D t plain win,(all_known l _ info o (still_basic l D t plain)).1⟩,?_⟩,
    allowed_again l D t info o free plain allow⟩
  have here : (snapshot l D t).applications[i]? = some (revised l (D i) ap) := by
    simp [snapshot,y]
  rw [here]
  exact (publishes l _ o (free i) ap).trans pub

#print axioms indexed
#print axioms still_candidate
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization Dense Discipline RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o a b k n : Nat}
variable {d : Mask}
variable {info : Trial.Info} {u : Lane Annotated} {four : Bool}
open Projected.Lanes

variable (l : Rewrite.Layout) (D : Selection) (t : Kernel Annotated)

def tag (t : Kernel Annotated) : Kernel Annotated :=
  ⟨t.evaluations.map retag,t.applications.map retag⟩

theorem snapshot_eq : snapshot l D t = tag (transform l D t) := by
  apply Dense.ext
  intro j
  simp only [snapshot,tag,transform,Rewrite.atPair,List.getElem?_map,List.getElem?_mapIdx,
    Option.map_map]
  rfl

theorem tagged (d : Mask) (i : Nat) :
    Rewrite.pair l d (tag t) i = tag (Rewrite.pair l d t i) := by
  apply Dense.ext
  intro j
  by_cases same : i = j
  · subst j
    simp only [tag,Rewrite.atPair,Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,
      Window.writeApplication,List.getElem?_modify_eq,List.getElem?_map]
    cases t.evaluations[i]? <;> cases t.applications[i]? <;> rfl
  · simp only [tag,Rewrite.atPair,Rewrite.pair,Rewrite.writeAt,Window.writeEvaluation,
      Window.writeApplication,List.getElem?_modify_ne _ _ same,List.getElem?_map]

theorem tag_all : Sequence.all four (tag t) = Sequence.all four t := by
  simp only [Sequence.all,tag,Kernel.units,List.map_append,List.map_map]
  rfl

theorem snapshot_all : Sequence.all four (snapshot l D t) =
    Sequence.all four (transform l D t) := by
  rw [snapshot_eq,tag_all]

theorem snapshot_pair (d : Mask) (i : Nat) :
    Sequence.all four (Rewrite.pair l d (snapshot l D t) i) =
      Sequence.all four (Rewrite.pair l d (transform l D t) i) := by
  rw [snapshot_eq,tagged,tag_all]

#print axioms snapshot_eq
#print axioms tagged
#print axioms tag_all
#print axioms snapshot_all
#print axioms snapshot_pair
end Optimizer.Sir.Execution.Parallel.Batch
