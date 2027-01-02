import SirLaneTrial

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

/-- A regioned absolute address is fixed by the object key and
    the region. Use all representable bit positions, leaving the
    collector responsible for rejecting arithmetic overflow. -/
structure Slot (l : Rewrite.Layout) (p : Range) : Prop extends Regions l p where
  unique : ∀ a, l.working a → l.object a = l.object p.src → a = p.src
  origin : p.off = 0
  limit : p.bits = l.limit

def ordinary : Instruction w → Prop
  | .localOp (.other (.region _)) | .pureOp .. | .effect .. => False
  | .observedStore _ _ _ _ _ tr sites => tr ≠ [] ∨ sites ≠ []
  | _ => True

def checked (l : Rewrite.Layout) (p : Range) (i : Instruction w) :=
  (Action.decode p i).legal ∧ aligned l p (Action.decode p i)

def allowed (l : Rewrite.Layout) (p : Range) (s : Targets.Site) :=
  let o := l.object p.src
  let facts := Targets.collect l Projected.Working.partialEvent s
  Targets.Fact.blocked o ∉ facts ∧ .sparseStore o ∉ facts ∧ .sparseCopy o ∉ facts

structure Remote (l : Rewrite.Layout) (p : Range) (a : Nat) : Prop where
  src : a ≠ p.src
  dst : a ≠ p.dst
  skip : Rewrite.chosen l (Dense.select l p) a = false

theorem unrelated (slot : Slot l p) (diff : l.object a ≠ l.object p.src) :
    Remote l p a :=
  ⟨fun h => diff (h ▸ rfl),fun h => diff (h ▸ slot.same),
    Bool.eq_false_iff.mpr fun h => diff (of_decide_eq_true ((Rewrite.chosen_iff ..).mp h).2)⟩

theorem source (slot : Slot l p) : Rewrite.region l p.src = .working := by
  simp [Rewrite.region,slot.working]

theorem destination (slot : Slot l p) (known : l.stable a) (same : l.object a = l.object p.src) :
    a = p.dst := by
  rw [← l.already a known,← l.already p.dst slot.stable,same,slot.same]

theorem working (a : Nat) : Rewrite.region l a = .working ↔ l.working a := by
  unfold Rewrite.region
  cases l.working a <;> cases l.sparse a <;> cases l.stable a <;> decide

theorem stable (a : Nat) : Rewrite.region l a = .stable ↔ l.stable a := by
  refine ⟨?_,Targets.stable_region l⟩
  intro h
  unfold Rewrite.region at h
  split at h <;> try contradiction
  split at h <;> try contradiction
  split at h <;> first | assumption | contradiction

theorem sparse (a : Nat) (s : l.sparse a) : Rewrite.region l a = .sparse := by
  simp [Rewrite.region,s,(l.separate a s).1]

theorem inside_slot (slot : Slot l p) (fits : k+n ≤ l.limit) : inside p k n := by
  simp [inside,slot.origin,slot.limit,fits]

#print axioms unrelated
#print axioms source
#print axioms destination
#print axioms working
#print axioms stable
#print axioms sparse
#print axioms inside_slot
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

variable {d x : Nat} {tr : List Trigger} {sites : List Nat}

theorem skip (a : Remote l p x) : Action.separate p x := by
  simp [Action.separate,a.src,a.dst]

theorem load (away : Remote l p a) :
    checked l p (Instruction.load (width := w) d a k) := by
  simp [checked,Action.decode,away.src,away.dst,Action.legal,Action.independent,skip away,
    aligned,Access.direct,away.skip]

theorem store (away : Remote l p a) (fit : n ≤ w x) :
    checked l p (Instruction.store (width := w) a k n x fit) := by
  simp [checked,Action.decode,away.src,Action.legal,Action.independent,skip away,
    aligned,Access.direct,away.skip]

theorem observed (away : Remote l p a) (fit : n ≤ w x) :
    checked l p (Instruction.observedStore (width := w) a k n x fit tr sites) := by
  simp [checked,Action.decode,Action.legal,Action.independent,skip away,aligned,Access.direct,away.skip]

theorem copy (left : Remote l p a) (right : Remote l p b) :
    checked l p (Instruction.commit (width := w) a b k n tr) := by
  cases tr <;> simp [checked,Action.decode,left.src,left.dst,Action.legal,
    Action.independent,skip left,skip right,aligned,Access.direct,left.skip,right.skip]

theorem fits {o : Nat} (ok : Targets.Fact.blocked o ∉ Targets.overflow l a (.exact k) n)
    (same : l.object a = o) : k+n ≤ l.limit := by
  apply Nat.le_of_not_lt
  intro large
  simp [Targets.overflow,Targets.Offset.overflow,Targets.Offset.constant,same,large] at ok

#print axioms skip
#print axioms load
#print axioms store
#print axioms observed
#print axioms copy
#print axioms fits
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

open Targets (Fact Site)
variable {tr sites : Bool} {off : Targets.Offset}

/-- A conflicting trigger, capture or direct write to public
    storage blocks the entire object, irrespective of bit overlap. -/
theorem no_trigger (ok : allowed l p (.store a off n tr sites)) (same : l.object a = l.object p.src) :
    tr = false ∧ sites = false ∧ l.stable a = false := by
  have block := ok.1
  have fail : (Projected.Working.publicWrite (Rewrite.region l a) || tr || sites) = false := by
    apply Bool.eq_false_iff.mpr
    intro yes
    exact block (by simp [Targets.collect,yes,same])
  obtain ⟨⟨first,second⟩,third⟩ := show
      (Projected.Working.publicWrite (Rewrite.region l a) = false ∧ tr = false) ∧
        sites = false from by simpa only [Bool.or_eq_false_iff] using fail
  refine ⟨second,third,Bool.eq_false_iff.mpr fun h => ?_⟩
  rw [Targets.stable_region l h] at first
  contradiction

theorem no_sparse_load (ok : allowed l p (.load a off n)) (same : l.object a = l.object p.src) :
    l.sparse a = false := by
  apply Bool.eq_false_iff.mpr
  intro yes
  exact ok.1 (by simp [Targets.collect,sparse _ yes,Projected.Working.denseRead,
    Projected.Working.sparseRead,same])

theorem no_sparse_store (ok : allowed l p (.store a off n tr sites)) (same : l.object a = l.object p.src) :
    l.sparse a = false := by
  obtain ⟨rfl,rfl,_⟩ := no_trigger ok same
  apply Bool.eq_false_iff.mpr
  intro yes
  exact ok.2.1 (by simp [Targets.collect,sparse _ yes,Projected.Working.publicWrite,
    Projected.Working.denseWrite,Projected.Working.sparseWrite,same])

theorem unstaged (slot : Slot l p) (same : l.object a = l.object p.src)
    (left : a ≠ p.src) (right : a ≠ p.dst) (none : l.sparse a = false) :
    Remote l p a := by
  refine ⟨left,right,Bool.eq_false_iff.mpr fun yes => ?_⟩
  have stage := ((Rewrite.chosen_iff ..).mp yes).1
  have dense : l.working a := by simpa [EventGraph.staged,none] using stage
  exact left (slot.unique a dense same)

#print axioms no_trigger
#print axioms no_sparse_load
#print axioms no_sparse_store
#print axioms unstaged
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

variable {d x : Nat} {tr : List Trigger} {sites : List Nat}

theorem load_checked (slot : Slot l p) (ok : allowed l p (.load a (.exact k) (w d))) :
    checked l p (Instruction.load (width := w) d a k) := by
  by_cases same : l.object a = l.object p.src
  · have bound := inside_slot slot (fits (fun m => ok.1 (List.mem_append_left _ m)) same :
        k + w d ≤ l.limit)
    by_cases left : a = p.src
    · simp [checked,Action.decode,left,aligned,Action.legal,Action.op,bound]
    by_cases right : a = p.dst
    · simp [checked,Action.decode,right,Ne.symm p.distinct,aligned,Action.legal,Action.op,bound]
    exact load (unstaged slot same left right (no_sparse_load ok same))
  exact load (unrelated slot same)

theorem store_checked (slot : Slot l p) (ok : allowed l p (.store a (.exact k) n false false))
    (fit : n ≤ w x) : checked l p (Instruction.store (width := w) a k n x fit) := by
  by_cases same : l.object a = l.object p.src
  · by_cases left : a = p.src
    · have bound := inside_slot slot (fits (fun m => ok.1 (List.mem_append_left _ m)) same :
          k + n ≤ l.limit)
      simp [checked,Action.decode,left,aligned,Action.legal,Action.op,bound]
    have right : a ≠ p.dst := fun eq =>
      Bool.false_ne_true ((no_trigger ok same).2.2.symm.trans (eq ▸ slot.stable))
    exact store (unstaged slot same left right (no_sparse_store ok same)) fit
  exact store (unrelated slot same) fit

theorem observed_checked (slot : Slot l p)
    (ok : allowed l p (.store a (.exact k) n (!tr.isEmpty) (!sites.isEmpty)))
    (attached : tr ≠ [] ∨ sites ≠ []) (fit : n ≤ w x) :
    checked l p (Instruction.observedStore (width := w) a k n x fit tr sites) := by
  apply observed _ fit
  apply unrelated slot
  intro same
  obtain ⟨off,empty,_⟩ := no_trigger ok same
  simp only [Bool.not_eq_false',List.isEmpty_iff] at off empty
  exact attached.elim (fun h => h off) (fun h => h empty)

#print axioms load_checked
#print axioms store_checked
#print axioms observed_checked
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

open Targets Projected.Working
variable {tr : Bool}

/-- Inspect both ends of a commit. On a foreign transfer the
    collector blocks both objects, even at a zero-width site. -/
theorem local_copy (ok : allowed l p (.commit a b (.exact k) n tr))
    (touch : l.object a = l.object p.src ∨ l.object b = l.object p.src) :
    l.object a = l.object p.src ∧ l.object b = l.object p.src ∧ tr = false ∧ k+n ≤ l.limit := by
  have same : (foreign (l.object a) (l.object b) || tr) = false := by
    apply Bool.eq_false_iff.mpr
    intro bad
    apply ok.1
    apply List.mem_append_right
    rw [Targets.commit,if_pos (Bool.or_eq_true_iff.mpr (.inl bad))]
    rcases touch with h|h <;> simp [h]
  have ⟨eq,off⟩ : l.object a = l.object b ∧ tr = false := by
    simpa [foreign] using same
  have target := touch.elim id (fun h => eq.trans h)
  exact ⟨target,eq.symm.trans target,off,fits (fun m => ok.1 (List.mem_append_left _ m)) target⟩

theorem directions (ok : allowed l p (.commit a b (.exact k) n false))
    (left : l.object a = l.object p.src) (right : l.object b = l.object p.src) :
    (Rewrite.region l a = .working ∧ Rewrite.region l b = .stable) ∨
    (Rewrite.region l a = .stable ∧ Rewrite.region l b = .working) := by
  have block : Fact.blocked (l.object p.src) ∉ commit l partialEvent a b (.exact k) false :=
    fun m => ok.1 (List.mem_append_right _ m)
  have no : Fact.sparseCopy (l.object p.src) ∉ commit l partialEvent a b (.exact k) false :=
    fun m => ok.2.2 (List.mem_append_right _ m)
  cases h : Rewrite.region l a <;> cases k' : Rewrite.region l b <;>
    simp [commit,foreign,left,right,Offset.constant,h,k',seed,Projected.Working.publish,
      flush,partialEvent] at block no ⊢
  split at block
  · rename_i yes; simp [yes] at no
  · exact block List.mem_cons_self

#print axioms local_copy
#print axioms directions
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

variable {tr : List Trigger}

theorem copy_checked (slot : Slot l p) (ok : allowed l p (.commit a b (.exact k) n (!tr.isEmpty))) :
    checked l p (Instruction.commit (width := w) a b k n tr) := by
  by_cases touch : l.object a = l.object p.src ∨ l.object b = l.object p.src
  · obtain ⟨left,right,empty,limit⟩ := local_copy ok touch
    simp only [Bool.not_eq_false',List.isEmpty_iff] at empty
    subst tr
    have bound := inside_slot slot limit
    rcases directions ok left right with ⟨src,dst⟩|⟨src,dst⟩
    · have eq := slot.unique a ((working _).mp src) left
      have pub := destination slot ((stable _).mp dst) right
      simp [checked,Action.decode,eq,pub,Action.legal,Action.op,bound,aligned]
    · have eq := destination slot ((stable _).mp src) left
      have pub := slot.unique b ((working _).mp dst) right
      simp [checked,Action.decode,eq,pub,p.distinct,Action.legal,Action.op,bound,aligned]
  obtain ⟨left,right⟩ := not_or.mp touch
  exact copy (unrelated slot left) (unrelated slot right)

theorem inspect (slot : Slot l p) (info : Instruction w → Option Targets.Call) {i : Instruction w}
    (plain : ordinary i) (ok : allowed l p (Targets.project info i)) : checked l p i := by
  cases i with
  | load => exact load_checked slot ok
  | store => exact store_checked slot ok _
  | observedStore => exact observed_checked slot ok plain _
  | commit => exact copy_checked slot ok
  | localOp op =>
    cases op <;> try exact ⟨rfl,rfl⟩
    case other x => cases x <;> first | contradiction | exact ⟨rfl,rfl⟩
  | _ => first | contradiction | exact ⟨rfl,rfl⟩

#print axioms copy_checked
#print axioms inspect
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

open Targets

def ordinaryUnit (u : FiniteUnit) := ∀ i ∈ Access.code u, ordinary i

theorem derive (slot : Slot l p) {xs : List Site}
    (select : dense (inventory l Projected.Working.partialEvent xs) (l.object p.src))
    (u : FiniteUnit) (info : Instruction u.code.width → Option Call)
    (plain : ordinaryUnit u) (sub : code u info ⊆ xs) :
    Checks.wellFormed l p u := by
  have steps : ∀ a ∈ script p (Access.code u), a.legal ∧ aligned l p a := by
    intro a m
    obtain ⟨i,mem,rfl⟩ := List.mem_map.mp m
    obtain ⟨⟨_,block⟩,store,copy⟩ := dense_mem l (sub (List.mem_map_of_mem mem)) select
    exact inspect slot info (plain _ mem) ⟨block,store,copy⟩
  exact Bool.and_eq_true_iff.mpr
    ⟨List.all_eq_true.mpr fun _ m => (steps _ m).1,List.all_eq_true.mpr fun _ m => (steps _ m).2⟩

theorem endpoints_ok (slot : Slot l p) (info : Trial.Info) (ev ap : Lane Annotated)
    (left : ordinaryUnit ev.unit.unit) (right : ordinaryUnit ap.unit.unit)
    (selected : Trial.eligible l info p ev ap) :
    Checks.wellFormed l p ev.unit.unit ∧ Checks.wellFormed l p ap.unit.unit :=
  ⟨derive slot selected _ (info ev.unit) left (fun _ m => List.mem_append_left _ m),
   derive slot selected _ (info ap.unit) right (fun _ m => List.mem_append_right _ m)⟩

#print axioms derive
#print axioms endpoints_ok
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

open Targets

variable (l : Rewrite.Layout) (info : Trial.Info) (ev ap : Lane Annotated)

def sparseMode (obj : Nat) :=
  let sites := Trial.code info ev.unit ap.unit
  Targets.sparse (inventory l Projected.Working.partialEvent sites) obj

/-- No address or script hypothesis. The application contributes
    an actual source commit. Its disappearance forces one of the
    two sets of checks, and they are mutually exclusive. -/
theorem modes {obj : Nat} (pub : Access.publishes l.toGraph obj ap)
    (removed : Trial.trial l info ev.unit ap.unit obj = false) :
    let h := Trial.analysis l ev.unit ap.unit
    let sites := Trial.code info ev.unit ap.unit
    let d := Targets.selected l Projected.Working.partialEvent sites h
    d.dense obj ∨ d.sparse obj := by
  obtain ⟨ins,m,present⟩ := List.any_eq_true.mp pub
  cases ins <;> try contradiction
  case commit a b k n tr =>
    simp only [Access.publication,Bool.and_eq_true,beq_iff_eq] at present
    have dst : l.stable b := beq_iff_eq.mp present.1.1.1.2
    have mem : Site.commit a b (.exact k) n (!tr.isEmpty) ∈ Trial.code info ev.unit ap.unit :=
      Trial.in_application info ev.unit ap.unit m
    have eq := present.2
    subst obj
    rcases Targets.removed l _ mem dst removed with dense|sparse
    · exact .inl dense.2
    · exact .inr sparse.2

theorem both_units (slot : Slot l p) (pub : Access.publishes l.toGraph (l.object p.src) ap)
    (removed : Trial.trial l info ev.unit ap.unit (l.object p.src) = false)
    (onlyDense : sparseMode l info ev ap (l.object p.src) = false)
    (left : ordinaryUnit ev.unit.unit) (right : ordinaryUnit ap.unit.unit) :
    Checks.Accepted l (endpoints l ev ap) p := by
  rcases modes l info ev ap pub removed with yes|no
  · obtain ⟨accepted,old,undefined⟩ := dense_target.mp yes
    obtain ⟨x,y⟩ := endpoints_ok slot info ev ap left right accepted
    refine ⟨rfl,slot.toRegions,by simp [slot.origin,slot.limit],?_,?_⟩
    · intro phase; cases phase; exact x; exact y
    · rw [Checks.keep,Projected.can_redirect]
      simp only [Bool.and_eq_true,Bool.not_eq_true']
      exact ⟨old,undefined⟩
  · exact False.elim (Bool.false_ne_true (onlyDense.symm.trans (sparse_target.mp no).1))

#print axioms modes
#print axioms both_units
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

variable (info : Trial.Info)

theorem direct {a : Annotated} (plain : ordinaryUnit a.unit) :
    Access.Sound (Trial.effects info) a := by
  intro i m seen
  have legal := plain i m
  cases i with
  | localOp op =>
    cases op <;> try contradiction
    case other x => cases x <;> contradiction
  | observedStore =>
    rw [Visibility.reads] at seen
    split at seen <;> contradiction
  | _ => contradiction

/-- Ordinary execution units need no external effects contract.
    The choice, scope and absence of sparse edits are checked on the
    original kernel. No per-instruction compatibility evidence enters. -/
structure Inputs (l : Rewrite.Layout) (p : Range) (k : Kernel Annotated) : Prop where
  basic : ∀ a ∈ k.units, ordinaryUnit a.unit.unit
  scope : ∀ i o, Trial.chosen l info k i o → o = l.object p.src
  idle : (∀ i o, Trial.chosen l info k i o = false) →
    ∀ a ∈ k.units, clear (Trial.effects info) p a
  pairs : ∀ i ev ap, Trial.chosen l info k i (l.object p.src) →
    k.evaluations[i]? = some ev → k.applications[i]? = some ap →
    sparseMode l info ev ap (l.object p.src) = false

theorem domain (slot : Slot l p) {k : Kernel Annotated} (h : Inputs info l p k) :
    Trial.Domain l info p k := by
  refine ⟨fun a m => direct info (h.basic a m),h.scope,h.idle,?_⟩
  intro i ev ap hit x y
  have mode := h.pairs i ev ap hit x y
  obtain ⟨_,_,left,right,pub,off⟩ := Trial.entries l info k hit
  cases Option.some.inj (x.symm.trans left)
  cases Option.some.inj (y.symm.trans right)
  have basicEv := h.basic ev (List.mem_append_left _ (List.mem_of_getElem? x))
  have basicAp := h.basic ap (List.mem_append_right _ (List.mem_of_getElem? y))
  have accepted := both_units l info ev ap slot pub off mode basicEv basicAp
  exact ⟨accepted.instructions false,accepted.instructions true⟩

#print axioms direct
#print axioms domain
end Optimizer.Sir.Execution.Parallel.Discipline

namespace Optimizer.Sir.Execution.Parallel.Discipline
open Optimization Dense RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {a b k n : Nat}

variable (info : Trial.Info)

theorem all_inputs {V : Type} (slot : Slot l p)
    (view : Memory → V) (observes : ∀ m n, Dense.visible p m n → view m = view n)
    (src : Program Annotated)
    (obs : ∀ a ∈ src.observe, ordinaryUnit a.unit.unit ∧ clear (Trial.effects info) p a)
    (events : ∀ e k, src.events e = some k → Inputs info l p k)
    (m : Memory) (inputs : List Input) (valid : Sequence.valid four src inputs) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m inputs =
      Execution.observe four view ((Trial.publish l info src).roots.map fun a => a.unit.code) m inputs :=
  Trial.all_inputs l info p view observes slot.toRegions (by simp [slot.origin,slot.limit])
    src (fun a mem => ⟨direct info (obs _ mem).1,(obs _ mem).2⟩)
    (fun e k hit => domain info slot (events e k hit)) m inputs valid

#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Discipline
