import SirLaneContext

namespace Optimizer.Sir.Execution.Undefined
open Hazards
variable {α β : Type} {n : Nat}

def ones : Words n := fun _ => Projected.Undefined.initial

theorem full {i} (ok : i / 64 < n) : Hazards.read (ones (n := n)) i := by
  simp only [Hazards.read,RoundTrip.Segments.value,ones,expand,ok,↓reduceDIte]
  rw [Projected.Undefined.undef_initial,BitVec.getLsbD_not]
  simp [show i % 64 < 64 by omega]

variable [DecidableEq α] (g : Graph α β n)

/-- At entry each WORKING segment may come from a previous invocation.
    A newly discovered successor instead starts from zero and joins
    incoming vectors with OR. -/
def seed : Hazards.State α β n :=
  ⟨fun a => if a = g.entry then some ones else none,[g.entry],[]⟩

def solve := drain g (seed g)

theorem start : Ready g (seed g) := by
  constructor
  · simp only [seed,↓reduceIte]
    apply of_subset
    exact fun _ ok _ => full ok
  · intro a xs hit away
    have ne : a ≠ g.entry := by simpa [seed] using away
    simp [seed,ne] at hit

theorem monotone (s : Hazards.State α β n) (x : α) :
    Covers (s.table x) ((drain g s).table x) := by
  induction s using drain.induct g with
  | case1 s eq =>
    rw [drain]
    split
    · exact .refl _
    · simp_all
  | case2 s a rest eq ih =>
    rw [drain]
    split
    · simp_all
    · rename_i y ys e
      obtain ⟨rfl,rfl⟩ := List.cons.inj (e.symm.trans eq)
      exact (delivered (g.transfer y (input s y)).1 (popped g s y ys)
        (g.successors y) x).trans ih

theorem entry : Covers (some ones) ((solve g).table g.entry) := by
  have h := monotone g (seed g) g.entry
  simpa only [solve,seed,↓reduceIte] using h

theorem fixed (a : α) (xs : Words n) (found : (solve g).table a = some xs) :
    (g.transfer a xs).2 ⊆ (solve g).reported ∧
    ∀ z ∈ g.successors a, Covers (some (g.transfer a xs).1) ((solve g).table z) :=
  (converges g _ (start g)).2 a xs found (by simp [done])
#print axioms full
#print axioms start
#print axioms monotone
#print axioms entry
#print axioms fixed
end Optimizer.Sir.Execution.Undefined

namespace Optimizer.Sir.Execution.Undefined
open Hazards
variable {α β : Type} {n : Nat}

variable (p : Model α)

/-- This second solver checks the instructions themselves. A return or
    error does not read all remaining undefined storage. -/
def graph : Graph α Interval (size p.table.length) where
  nodes := p.nodes
  all := p.all
  entry := p.entry
  successors := p.successors
  transfer a := Hazards.transfer p.table (p.actions a)

inductive Path (p : Model α) (i : Nat) : α → Bool → Prop where
  | entry : Path p i p.entry true
  | edge {a z b} : Path p i a b → z ∈ p.successors a →
      Path p i z ((p.actions a).foldl (advance i) b)

variable [DecidableEq α]

def reports := (solve (graph p)).reported

theorem unroll {s : Interval × Nat} (row : s ∈ p.table.zipIdx)
    {a b} (path : Path p s.2 a b) :
    ∃ x y, Hazards.read x s.2 = b ∧ (solve (graph p)).table a = some y ∧
      Covers (some x) (some y) := by
  induction path with
  | entry =>
    obtain ⟨y,found,cov⟩ := reached (entry (graph p))
    exact ⟨_,y,full (allocated p.table row),found,cov⟩
  | @edge a z b _ step ih =>
    obtain ⟨x,y,rfl,found,cov⟩ := ih
    have after := (fixed (graph p) a y found).2 z step
    obtain ⟨v,hit,sub⟩ := reached after
    exact ⟨_,v,precise p.table x (allocated p.table row) (p.actions a),hit,
      (transfer_mono _ _ cov).1.trans sub⟩

theorem record_read {s : Interval × Nat} (row : s ∈ p.table.zipIdx)
    {obj k : Nat} (bit : s.1.atBit obj k) {a b} (path : Path p s.2 a b)
    {xs ys : List Action} {q : Option Interval} (eq : p.actions a = xs ++ .observe q :: ys)
    (uninitialized : xs.foldl (advance s.2) b = true)
    (overlap : ∀ v, q = some v → v.atBit obj k) :
    ∃ r ∈ reports p, r.atBit obj k := by
  obtain ⟨x,y,rfl,hit,sub⟩ := unroll p row path
  obtain ⟨r,mem,valid⟩ := (recorded p.table q (Hazards.transfer p.table xs x).1 obj k).mpr
    ⟨s,row,(precise _ x (allocated p.table row) _).trans uninitialized,bit,overlap⟩
  refine ⟨r,(fixed (graph p) a y hit).1 ((transfer_mono p.table (p.actions a) sub).2 ?_),valid⟩
  rw [eq,transfer_append]
  apply List.mem_append_right
  rw [Hazards.transfer]
  exact List.mem_append_left _ mem
#print axioms unroll
#print axioms record_read
end Optimizer.Sir.Execution.Undefined

namespace Optimizer.Sir.Execution.Undefined
open Hazards
variable {α β : Type} {n : Nat}

/-- Boundary-only requests also occur for an imprecisely indexed store.
    Only a constant offset with an exact end can clear segments. -/
inductive Event where
  | bounds (r : Interval)
  | define (r : Interval)
  | observe (q : Option Interval)

variable {a k i : Nat} {s r : Interval}

def Event.points : Event → List Interval
  | .bounds q => [q]
  | .define q => if q.lo < q.hi then [q] else []
  | .observe _ => []

def define (rs : List Interval) (r : Interval) :=
  match Endpoints.lookup rs r with
  | none => []
  | some (lo,hi) =>
    [Action.assign (if Projected.Undefined.defined then .store else .publish) lo hi]

def Event.compile (rs : List Interval) : Event → List Action
  | .bounds _ => []
  | .define r => Undefined.define rs r
  | .observe q => [.observe q]

def fire (a k : Nat) (prior : Bool) : Event → Bool
  | .define r => if r.object = a ∧ r.lo ≤ k ∧ k < r.hi then false else prior
  | _ => prior

variable (rs : List Interval)

theorem change (e : Event) (prior : Bool)
    (sub : e.points ⊆ rs) (slot : (s,i) ∈ (Endpoints.table rs).zipIdx) (bit : s.atBit a k) :
    (e.compile rs).foldl (advance i) prior = fire a k prior e := by
  cases e with
  | define q =>
    by_cases lt : q.lo < q.hi
    · have mem := sub (show q ∈ (Event.define q).points by simp [Event.points,lt])
      obtain ⟨lo,hi,ok,_⟩ := Endpoints.span rs mem lt
      have cover := Endpoints.exact_range rs mem lt ok (List.mk_mem_zipIdx_iff_getElem?.mp slot) bit
      simp [Event.compile,define,ok,Projected.Undefined.undef_defined,
        advance,Update.marks,cover,Interval.atBit,fire]
    · have empty : Endpoints.lookup rs q = none := by
        simp [Endpoints.lookup,Endpoints.search,Projected.Endpoint.endpoint_empty,Nat.le_of_not_lt lt]
      have no : ¬(q.object = a ∧ q.lo ≤ k ∧ k < q.hi) := by omega
      simp [Event.compile,define,empty,no,fire]
  | _ => rfl

theorem flags (events : List Event) (b : Bool) (sub : events.flatMap Event.points ⊆ rs)
    (slot : (s,i) ∈ (Endpoints.table rs).zipIdx) (bit : s.atBit a k) :
    (events.flatMap (Event.compile rs)).foldl (advance i) b =
      events.foldl (fire a k) b := by
  induction events generalizing b with
  | nil => rfl
  | cons e events ih =>
    rw [List.flatMap_cons] at sub
    have first := change rs e b (fun _ h => sub (List.mem_append_left _ h)) slot bit
    rw [List.flatMap_cons,List.foldl_append,first,List.foldl_cons]
    exact ih _ (fun _ h => sub (List.mem_append_right _ h))
#print axioms change
#print axioms flags
end Optimizer.Sir.Execution.Undefined

namespace Optimizer.Sir.Execution.Undefined
open Hazards
variable {α β : Type} {n : Nat}

structure Program (α : Type) where
  nodes : List α
  all : ∀ x, x ∈ nodes
  entry : α
  successors : α → List α
  events : α → List Event

variable (p : Program α) {a k i : Nat} {s : Interval}

def Program.ranges := p.nodes.flatMap fun x => (p.events x).flatMap Event.points

def Program.model : Model α where
  nodes := p.nodes
  all := p.all
  entry := p.entry
  successors := p.successors
  table := Endpoints.table p.ranges
  actions x := (p.events x).flatMap (Event.compile p.ranges)

theorem Program.contains (x : α) :
    (p.events x).flatMap Event.points ⊆ p.ranges :=
  fun _ m => List.mem_flatMap.mpr ⟨x,p.all x,m⟩

def tracked (p : Program α) (a k : Nat) :=
  ∃ r ∈ p.ranges, r.atBit a k

theorem covered (h : tracked p a k) : ∃ row ∈ p.model.table.zipIdx, row.1.atBit a k := by
  obtain ⟨r,mem,rfl,lo,hi⟩ := h
  obtain ⟨z,m,b⟩ := Endpoints.covers p.ranges mem lo hi
  obtain ⟨j,h⟩ := List.mem_iff_getElem?.mp m
  exact ⟨(z,j),List.mk_mem_zipIdx_iff_getElem?.mpr h,b⟩

inductive Walk (p : Program α) (a k : Nat) : α → Bool → Prop where
  | entry : Walk p a k p.entry true
  | edge {x z b} : Walk p a k x b → z ∈ p.successors x →
      Walk p a k z ((p.events x).foldl (fire a k) b)

theorem lift {x b} (path : Walk p a k x b) (slot : (s,i) ∈ p.model.table.zipIdx)
    (bit : s.atBit a k) : Path p.model i x b := by
  induction path with
  | entry => exact .entry
  | @edge x z b path edge ih =>
    have go := Path.edge (z := z) ih edge
    change Path _ _ _ (((p.events x).flatMap (Event.compile p.ranges)).foldl (advance i) b) at go
    rw [flags _ _ _ (p.contains x) slot bit] at go
    exact go

variable [DecidableEq α]

theorem observation (has : tracked p a k) {x b} (path : Walk p a k x b)
    {before after : List Event} {q : Option Interval}
    (eq : p.events x = before ++ .observe q :: after)
    (uninitialized : before.foldl (fire a k) b = true)
    (overlap : ∀ v, q = some v → v.atBit a k) :
    ∃ r ∈ reports p.model, r.atBit a k := by
  obtain ⟨⟨s,i⟩,row,bit⟩ := covered p has
  have sub : before.flatMap Event.points ⊆ p.ranges := by
    have all := p.contains x
    rw [eq,List.flatMap_append] at all
    exact fun _ m => all (List.mem_append_left _ m)
  refine record_read p.model row bit (lift p path row bit)
    (xs := before.flatMap (Event.compile p.ranges))
    (ys := after.flatMap (Event.compile p.ranges)) ?_ ?_ overlap
  · simp [Program.model,eq,Event.compile]
  · exact (flags _ _ _ sub row bit).trans uninitialized
#print axioms Program.contains
#print axioms covered
#print axioms lift
#print axioms observation
end Optimizer.Sir.Execution.Undefined

namespace Optimizer.Sir.Execution.Undefined
open Hazards
variable {α β : Type} {n : Nat}

open Projected.Undefined

/-- The two Rust propagation loops have separate source sites. The
    extracted first-visit, word and change operations validate their
    common realization, even for a zero-length word vector. -/
def merged (x : Option (Words n)) (y : Words n) : Words n :=
  fun i => Projected.Undefined.merge (x.getD (fun _ => empty) i) (y i)

def queued (x : Option (Words n)) (y : Words n) :=
  (List.finRange n).foldl (fun b i =>
    combine b (changed (merged x y i) (x.getD (fun _ => empty) i))) (firstVisit x.isSome)

theorem common (x : Option (Words n)) (y : Words n) :
    merged x y = Hazards.merge x y ∧ queued x y = Hazards.enqueue x y := by
  simp only [queued,merged,undef_merge,undef_empty,undef_combine,undef_changed,undef_visit]
  exact ⟨rfl,rfl⟩

theorem requeue (x : Option (Words n)) (y : Words n) :
    queued x y = false ↔ some (merged x y) = x := by
  rw [(common x y).2,(common x y).1,stable]

def contains (rs : List Interval) (a : Nat) := !(HazardRanges.ranges rs a).isEmpty

theorem contains_iff (rs : List Interval) (a : Nat) :
    contains rs a ↔ ∃ k r, r ∈ rs ∧ r.atBit a k := by
  simp only [contains,Bool.not_eq_true',List.isEmpty_eq_false_iff]
  constructor
  · intro h
    obtain ⟨span,m⟩ := List.exists_mem_of_ne_nil _ h
    refine ⟨span.1,(HazardRanges.coverage rs).mp ?_⟩
    exact ⟨span,m,Nat.le_refl _,HazardRanges.valid rs a span m⟩
  · rintro ⟨k,r,m,bit⟩
    obtain ⟨span,mem,_⟩ := (HazardRanges.coverage rs).mpr ⟨r,m,bit⟩
    exact List.ne_nil_of_mem mem

variable [DecidableEq α] (p : Program α)

/-- As in Rust, no segments means no diagnostics and no traversal. -/
def hazards := if p.model.table.isEmpty then [] else reports p.model

theorem defined_read {a k : Nat} (has : tracked p a k)
    (ok : contains (hazards p) a = false)
    {x b} (path : Walk p a k x b) {before after : List Event} {q : Option Interval}
    (eq : p.events x = before ++ .observe q :: after)
    (overlap : ∀ v, q = some v → v.atBit a k) :
    before.foldl (fire a k) b = false := by
  apply Bool.eq_false_iff.mpr
  intro undef
  obtain ⟨row,m,_⟩ := covered p has
  have populated : p.model.table.isEmpty = false := by
    apply List.isEmpty_eq_false_iff.mpr
    intro nil
    simp [nil] at m
  have report := observation p has path eq undef overlap
  rw [hazards,if_neg (by simp [populated])] at ok
  exact Bool.false_ne_true (ok.symm.trans ((contains_iff _ a).mpr ⟨k,report⟩))
#print axioms common
#print axioms requeue
#print axioms contains_iff
#print axioms defined_read
end Optimizer.Sir.Execution.Undefined

namespace Optimizer.Sir.Execution.Undefined
open Hazards
variable {α β : Type} {n : Nat}

variable (p : Program α)
variable {x : α} {a k : Nat} {b : Bool} {before after : List Event} {r : Interval}

def checkRange (r : Interval) : List Event := [.bounds r,.observe (some r)]

theorem includes (eq : p.events x = before ++ checkRange r ++ after)
    (bit : r.atBit a k) : tracked p a k := by
  refine ⟨r,p.contains x ?_,bit⟩
  simp only [eq,checkRange,List.flatMap_append]
  exact List.mem_append_left _ (List.mem_append_right _ List.mem_cons_self)

theorem input_defined [DecidableEq α] (ok : contains (hazards p) a = false)
    (path : Walk p a k x b) (eq : p.events x = before ++ checkRange r ++ after)
    (bit : r.atBit a k) : before.foldl (fire a k) b = false := by
  have next : p.events x = (before ++ [.bounds r]) ++ .observe (some r) :: after := by
    simp [eq,checkRange]
  have safe := defined_read p (includes p eq bit) ok path next
    (fun _ h => Option.some.inj h ▸ bit)
  simpa only [List.foldl_append,List.foldl_cons,List.foldl_nil,fire] using safe

/-- One uncovered bit suffices, even when the whole read fits in a
    single word and the other incoming path is fully initialized. -/
private def diamond : Program (Fin 3) where
  nodes := List.finRange 3
  all := by simp
  entry := 0
  successors x := if x = 0 then [1,2] else if x = 1 then [2] else []
  events x :=
    if x = 0 then [.define ⟨7,0,63⟩]
    else if x = 1 then [.define ⟨7,63,64⟩] else checkRange ⟨7,0,64⟩

theorem partial_bit : contains (hazards diamond) 7 := by
  have visit : Walk diamond 7 63 2 true :=
    Walk.edge (Walk.entry (p := diamond) (a := 7) (k := 63)) (by decide)
  cases h : contains (hazards diamond) 7 with
  | true => rfl
  | false =>
    have no := input_defined diamond h visit (before := []) (r := ⟨7,0,64⟩)
      (after := []) rfl ⟨rfl,by decide,by decide⟩
    contradiction
#print axioms includes
#print axioms input_defined
#print axioms partial_bit
end Optimizer.Sir.Execution.Undefined
