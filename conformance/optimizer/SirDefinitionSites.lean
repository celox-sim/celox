import SirUndefined

namespace Optimizer.Sir.Execution.Undefined.Sites
open Hazards Parallel
open Projected.Undefined
variable {w : Nat → Nat} {a b k n : Nat}

variable (l : Rewrite.Layout)

def dense (r : Nat) := Projected.Undefined.reads (Rewrite.region l r)

def seed (a b : Nat) := Projected.Undefined.source (Rewrite.region l a) && destination (Rewrite.region l b) &&
  same (l.object a) (l.object b)

def publishes (a b : Nat) := l.stable b && EventGraph.staged l.toGraph a && (l.object a == l.object b)

theorem dense_eq (a : Nat) :
    dense l a = l.working a ∧ whole (Rewrite.region l a) = l.working a ∧
    Projected.Undefined.store (Rewrite.region l a) = l.working a ∧
    destination (Rewrite.region l a) = l.working a := by
  unfold dense Rewrite.region
  cases l.working a <;> cases l.sparse a <;> cases l.stable a <;> exact ⟨rfl,rfl,rfl,rfl⟩

theorem stable (a : Nat) : Projected.Undefined.source (Rewrite.region l a) = l.stable a := by
  by_cases stable : l.stable a
  · have clean := EventGraph.exclusive_region l.toGraph stable
    obtain ⟨hw,hs⟩ := Bool.or_eq_false_iff.mp clean
    simp [Rewrite.region,hw,hs,stable,Projected.Undefined.source]
  · cases h : l.working a <;> cases s : l.sparse a <;> simp [Rewrite.region,h,s,stable,Projected.Undefined.source]

theorem seed_iff : seed l a b ↔ l.stable a ∧ l.working b ∧ l.object a = l.object b := by
  simp [seed,stable,(dense_eq l b).2.2.2,same,and_assoc]

theorem publishes_iff :
    publishes l a b ↔ l.stable b ∧ EventGraph.staged l.toGraph a ∧ l.object a = l.object b := by
  simp [publishes,and_assoc]

def span := EventGraph.span l.toGraph

theorem hit (fit : k+n ≤ l.limit) (j i : Nat) :
    (span l a k n).atBit j i ↔ l.object a = j ∧ k ≤ i ∧ i < k+n := by
  simp only [span,EventGraph.span,Interval.atBit,Projected.Coalesce.coalesce_stop,Nat.min_eq_right fit]
#print axioms dense_eq
#print axioms stable
#print axioms seed_iff
#print axioms publishes_iff
#print axioms hit
end Optimizer.Sir.Execution.Undefined.Sites

namespace Optimizer.Sir.Execution.Undefined.Sites
open Hazards Parallel
open Projected.Undefined
variable {w : Nat → Nat} {a b k n : Nat}

variable (l : Rewrite.Layout)

def positive (r : Interval) : List Event := if r.lo < r.hi then [.bounds r] else []

def reserve : Instruction w → List Event
  | .load d a k => if inputs && dense l a then [.bounds (span l a k (w d))] else []
  | .store a k n .. | .observedStore a k n .. =>
    if EventGraph.staged l.toGraph a then positive (span l a k n) else []
  | .commit a b k n _ =>
    if inputs && seed l a b then [.bounds (span l b k n)]
    else if publishes l a b then positive (span l a k n) else []
  | _ => []

def observe : Visibility.Access → List Event
  | .range r k n => if dense l r then [.observe (some (span l r k n))] else []
  | .object r =>
    if whole (Rewrite.region l r) then [.observe (some ⟨l.object r,0,limit l.limit⟩)] else []
  | .all => [.observe none]
  | .none => []

def constant (a k n : Nat) : List Event :=
  if k+n ≤ l.limit then [.define (span l a k n)] else []

def define : Instruction w → List Event
  | .store a k n .. | .observedStore a k n .. =>
    if Projected.Undefined.store (Rewrite.region l a) then constant l a k n else []
  | .commit a b k n _ => if seed l a b then constant l b k n else []
  | _ => []

/-- Bounds do not affect the incoming state. Reads precede definitions,
    so a capture on a store cannot use the value it is about to write. -/
def events (i : Instruction w) :=
  reserve l i ++ observe l (Visibility.reads i) ++ define l i

theorem overflow (tooBig : l.limit < k+n) :
    constant l a k n = [] := by simp [constant,Nat.not_le_of_gt tooBig]

theorem trigger (hw : l.working a) (x : Nat) (fit : 0 ≤ w x)
    (t : Trigger) (ts : List Trigger) (sites : List Nat) :
    events l (.observedStore a k 0 x fit (t::ts) sites) =
      reserve l (.observedStore a k 0 x fit (t::ts) sites) ++
      [.observe (some ⟨l.object a,0,l.limit⟩)] ++ constant l a k 0 := by
  simp [events,observe,Visibility.reads,Projected.storeReads,limit,define,
    (dense_eq l a).2.1,(dense_eq l a).2.2.1,hw]
#print axioms overflow
#print axioms trigger
end Optimizer.Sir.Execution.Undefined.Sites

namespace Optimizer.Sir.Execution.Undefined.Sites
open Hazards Parallel
open Projected.Undefined
variable {w : Nat → Nat} {a b k n : Nat}

variable (l : Rewrite.Layout)

theorem load (hw : l.working a) (d : Nat) :
    events (w := w) l (.load d a k) = checkRange (span l a k (w d)) := by
  simp [events,reserve,observe,define,Visibility.reads,(dense_eq l a).1,hw,inputs,checkRange]

theorem write (hw : l.working a) (bound : k+n ≤ l.limit) (x : Nat) (fit : n ≤ w x) :
    events l (.store a k n x fit) =
      positive (span l a k n) ++ [.define (span l a k n)] := by
  simp [events,reserve,observe,define,Visibility.reads,(dense_eq l a).2.2.1,
    EventGraph.staged,hw,constant,bound]

theorem copy (hw : l.working a) (hs : l.stable b) (eq : l.object b = l.object a)
    (bound : k+n ≤ l.limit) (tr : List Trigger) :
    events (w := w) l (.commit b a k n tr) =
      [.bounds (span l a k n),.define (span l a k n)] := by
  have on := (seed_iff l).mpr ⟨hs,hw,eq⟩
  have off : l.working b = false := Bool.eq_false_iff.mpr (fun h => l.distinct _ h hs)
  simp [events,reserve,observe,define,Visibility.reads,(dense_eq l b).1,
    on,off,inputs,constant,bound]

theorem commit (hw : l.working a) (hs : l.stable b) (eq : l.object b = l.object a)
    (tr : List Trigger) :
    events (w := w) l (.commit a b k n tr) =
      positive (span l a k n) ++ [.observe (some (span l a k n))] := by
  have on := (publishes_iff l).mpr ⟨hs,by simp [EventGraph.staged,hw],eq.symm⟩
  have off : seed l a b = false := Bool.eq_false_iff.mpr
    (fun h => l.distinct a hw ((seed_iff l).mp h).1)
  simp [events,reserve,observe,define,Visibility.reads,(dense_eq l a).1,on,off,hw]

theorem stable_load (hs : l.stable a) (d : Nat) :
    events (w := w) l (.load d a k) = [] := by
  have off : l.working a = false := Bool.eq_false_iff.mpr (fun h => l.distinct _ h hs)
  simp [events,reserve,observe,define,Visibility.reads,(dense_eq l a).1,off]

theorem publication (hw : l.working a) (hs : l.stable b) (eq : l.object b = l.object a)
    {i obj : Nat} (bit : (span l a k n).atBit obj i) (tr : List Trigger) :
    events (w := w) l (.commit a b k n tr) = checkRange (span l a k n) := by
  rw [commit l hw hs eq tr]
  simp [positive,checkRange,Nat.lt_of_le_of_lt bit.2.1 bit.2.2]
#print axioms load
#print axioms write
#print axioms copy
#print axioms commit
#print axioms stable_load
#print axioms publication
end Optimizer.Sir.Execution.Undefined.Sites

namespace Optimizer.Sir.Execution.Undefined.Sites
open Hazards Parallel
open Projected.Undefined
variable {w : Nat → Nat} {a b k n : Nat}

variable (l : Rewrite.Layout) (g : Dense.Pair)

def block (u : FiniteUnit) (pc : Nat) :=
  ((u.code.blocks pc).map fun b => b.instructions.flatMap (events l)).getD []

def program : Program g.graph.Node where
  nodes := g.graph.program.nodes
  all := g.graph.program.all
  entry := g.graph.program.entry
  successors := g.graph.program.successors
  events p :=
    let base := EventGraph.space (EventGraph.unit g.layout g.evaluation)
    if p.val < base then block l g.evaluation p.val else block l g.application (p.val - base)

variable {phase : Bool} {pc : Nat} {b : Block (g.unit phase).code.width}

theorem allocated (hit : (g.unit phase).code.blocks pc = some b) :
    g.id phase pc ∈ g.graph.keys :=
  (EventGraph.original g.layout _ _ _ hit (g.joined phase)).1

def node (hit : (g.unit phase).code.blocks pc = some b) : g.graph.Node :=
  ⟨_,allocated g hit⟩

theorem pending (hit : (g.unit phase).code.blocks pc = some b) :
    g.graph.program.events (node g hit) = b.instructions.flatMap (EventGraph.events g.layout) :=
  (EventGraph.original g.layout _ _ _ hit (g.joined phase)).2.1

theorem undefined (hit : (g.unit phase).code.blocks pc = some b) :
    (program l g).events (node g hit) = b.instructions.flatMap (events l) := by
  cases phase with
  | false =>
    have key := (EventGraph.block g.layout _ hit).1
    have lt : pc < EventGraph.space (EventGraph.unit g.layout g.evaluation) :=
      EventGraph.below key
    change g.evaluation.code.blocks pc = some b at hit
    simp [program,node,Dense.Pair.id,Dense.Pair.before,EventGraph.offset,lt,block,hit]
    rfl
  | true =>
    change g.application.code.blocks pc = some b at hit
    simp [program,node,Dense.Pair.id,Dense.Pair.before,EventGraph.offset,block,hit]
    rw [if_neg (by omega)]
    rfl

theorem follows (hit : (g.unit phase).code.blocks pc = some b) (x : g.graph.Node) :
    x ∈ (program l g).successors (node g hit) ↔ x.val ∈ g.next phase pc :=
  EventGraph.follows _ _ _

theorem no_edges (hit : (g.unit phase).code.blocks pc = some b) (out : g.next phase pc = []) :
    g.graph.program.successors (node g hit) = [] := by
  simp only [EventGraph.Flow.program,node]
  change (g.next phase pc).attach.map _ = []
  exact List.map_eq_nil_iff.mpr (by simp [out])
#print axioms allocated
#print axioms pending
#print axioms undefined
#print axioms follows
#print axioms no_edges
end Optimizer.Sir.Execution.Undefined.Sites

namespace Optimizer.Sir.Execution.Undefined.Sites
open Hazards Parallel
open Projected.Undefined
variable {w : Nat → Nat} {a b k n : Nat}

open Publication (Range)
variable (l : Rewrite.Layout) (p : Range) {i : Instruction w} {x : Nat}

theorem untouched (ok : Dense.aligned l p (.other i))
    (m : x ∈ Access.direct i) (staged : EventGraph.staged l.toGraph x) :
    l.object x ≠ l.object p.src := by
  have off : ∀ a ∈ Access.direct i, Rewrite.chosen l (Dense.select l p) a = false := by
    simpa [Dense.aligned] using ok
  intro same
  exact Bool.false_ne_true ((off x m).symm.trans
    ((Rewrite.chosen_iff ..).mpr ⟨staged,by simp [Dense.select,same]⟩))

theorem bound_change (r : Interval) (a j : Nat) (old : Bool) :
    (positive r).foldl (fire a j) old = old := by
  unfold positive
  split <;> rfl

theorem no_definition (ok : Dense.aligned l p (.other i)) (j : Nat) (old : Bool) :
    (events l i).foldl (fire (l.object p.src) j) old = old := by
  have unchanged (x k n : Nat) (off : l.object x ≠ l.object p.src) :
      (constant l x k n).foldl (fire (l.object p.src) j) old = old := by
    simp only [constant]
    split
    · simp [fire,span,EventGraph.span,off]
    · rfl
  have noRead (a : Visibility.Access) :
      (observe l a).foldl (fire (l.object p.src) j) old = old := by
    cases a <;> simp only [observe] <;> first | rfl | split <;> rfl
  have bounds : (reserve l i).foldl (fire (l.object p.src) j) old = old := by
    cases i <;> simp only [reserve] <;> repeat' first | rfl | apply bound_change | split
  rw [events,List.foldl_append,List.foldl_append,bounds,noRead]
  cases i with
  | store a | observedStore a =>
    rw [define,(dense_eq l a).2.2.1]
    split
    · rename_i hw
      exact unchanged _ _ _ (untouched l p ok List.mem_cons_self
        (by simp [EventGraph.staged,hw]))
    · rfl
  | commit a b =>
    rw [define]
    split
    · rename_i copy
      have hw := ((seed_iff l).mp copy).2.1
      exact unchanged _ _ _ (untouched l p ok (List.mem_cons_of_mem _ List.mem_cons_self)
        (by simp [EventGraph.staged,hw]))
    · rfl
  | _ => rfl
#print axioms untouched
#print axioms bound_change
#print axioms no_definition
end Optimizer.Sir.Execution.Undefined.Sites

namespace Optimizer.Sir.Execution.Undefined.Sites
open Hazards Parallel
open Projected.Undefined
variable {w : Nat → Nat} {a b k n : Nat}

open Publication (Range)
variable (l : Rewrite.Layout) (p : Range) {i : Instruction w}

theorem no_publication (ok : Dense.aligned l p (.other i)) (j : Nat) :
    (EventGraph.events l.toGraph i).foldl (Endpoints.fire (l.object p.src) j) true = true := by
  have read (a k n : Nat) : (EventGraph.read l.toGraph a k n).foldl
      (Endpoints.fire (l.object p.src) j) true = true := by
    unfold EventGraph.read
    repeat' first | rfl | split
  have write (a k n : Nat) : (EventGraph.write l.toGraph a k n).foldl
      (Endpoints.fire (l.object p.src) j) true = true := by
    unfold EventGraph.write
    split
    · simp [Endpoints.fire]
    · split <;> rfl
  cases i with
  | load => exact read ..
  | store => exact write ..
  | observedStore =>
    rw [EventGraph.events,List.foldl_append]
    split <;> exact write ..
  | commit a b =>
    rw [EventGraph.events,List.foldl_append,read,EventGraph.transfer]
    split
    · split
      · rename_i active
        have off := untouched l p ok (x := a) List.mem_cons_self (Bool.and_eq_true_iff.mp active).1
        split <;> simp [Endpoints.fire,EventGraph.span,off]
      · rfl
    · rfl
  | localOp op =>
    cases op <;> try rfl
    case other e => cases e <;> rfl
  | _ => rfl
#print axioms no_publication
end Optimizer.Sir.Execution.Undefined.Sites
