import SirSparseEntry

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


/-- Keep the original site for the analysis, even when the interpreter
    expands its access width. A sparse slot cannot be read as WORKING. -/
def allowed (l : Rewrite.Layout) (p : Range) (a : Action p w) : Bool :=
  (full p a).legal && aligned l p a &&
    match a with
    | .staged .. | .seed .. => false
    | .publish k _ => k == 0
    | _ => true

def bodyOK (l : Rewrite.Layout) (p : Range) (u : FiniteUnit) :=
  (script p (Access.code u)).all (allowed l p)

structure Region (l : Rewrite.Layout) (p : Range) : Prop where
  sparse : l.sparse p.src
  stable : l.stable p.dst
  same : l.object p.dst = l.object p.src
  fits : p.off + p.bits ≤ l.limit

def safe (l : Rewrite.Layout) (g : Pair) (p : Range) :=
  Undefined.contains g.graph.program.model.hazards (key l p) = false

structure Accepted (l : Rewrite.Layout) (g : Pair) (p : Range) : Prop where
  layout : g.layout = l.toGraph
  region : Region l p
  instructions : ∀ phase, bodyOK l p (g.unit phase)
  report : safe l g p

theorem no_conflict (ok : safe l g p) (i : Nat) : ¬Endpoints.hazard g.graph.program (key l p) i :=
  fun bad => Bool.false_ne_true (ok.symm.trans ((Undefined.contains_iff ..).mpr ⟨i,bad⟩))

/-- Every bit of an initialized logical object has a value, irrespective
    of which dirty chunks have been materialized. -/
structure Mark (l : Rewrite.Layout) (g : Pair) (p : Range) (j : Nat) (x : Flag) (old : Bool) : Prop where
  defined : x ≠ .uninitialized
  pending : x = .pending → old ∧ Endpoints.tracked g.graph.program (key l p) j

theorem defined (a : Action p w) (h : x ≠ .uninitialized) :
    (full p a).op.next j x ≠ .uninitialized := by
  unfold Op.next
  split
  · cases (full p a).op.kind <;> first | exact h | intro e; contradiction
  · exact h

theorem store_site (ok : Region l p) (k n r : Nat) (fit : n ≤ w r) :
    changes l p (w := w) (.write k n r fit) =
      [.stage (EventGraph.span l.toGraph p.src k n)] := by
  simp [changes,Action.source,EventGraph.events,EventGraph.write,EventGraph.staged,ok.sparse]

#print axioms no_conflict
#print axioms defined
#print axioms store_site
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable {a : Action p w} {node : g.graph.Node} {left right : List Endpoints.Event}

theorem advance (ok : Region l p) (inside : p.inside j) (legal : allowed l p a)
    (prev : Mark l g p j x old)
    (site : g.graph.program.events node = left ++ changes l p a ++ right) :
    Mark l g p j ((full p a).op.next j x) (written l p j a old) := by
  refine ⟨defined a prev.defined,?_⟩
  intro next
  obtain ⟨⟨valid,compatible⟩,kind⟩ := by
    simpa only [allowed,Bool.and_eq_true] using legal
  have fits := Checks.bound _ _ ok.fits _ valid
  unfold written
  cases a with
  | seed | staged => contradiction
  | publish k n =>
    obtain rfl : k = 0 := eq_of_beq kind
    simp [full,Action.op,Op.next,Op.hit,inside.1,inside.2] at next
  | other i =>
    obtain ⟨active,tracked⟩ := prev.pending (by simpa [full,Action.op,Op.next] using next)
    rw [active]
    exact ⟨Undefined.Sites.no_publication l p compatible j,tracked⟩
  | old d k =>
    obtain ⟨active,tracked⟩ := prev.pending (by simpa [full,Action.op,Op.next] using next)
    exact ⟨by simp [changes,Action.source,EventGraph.events,EventGraph.read,ok.stable,
      Endpoints.fire,active],tracked⟩
  | write k n r fit =>
    change k+n ≤ l.limit at fits
    rw [store_site ok] at site ⊢
    by_cases hit : k ≤ j ∧ j < k+n
    · have tracked := g.graph.program.contains node
      rw [site] at tracked
      have member : ⟨.staged,EventGraph.span l.toGraph p.src k n⟩ ∈ g.graph.program.requests := by
        apply tracked
        simp [Endpoints.Event.request]
      have bit := (Checks.hit l p (k := k) (n := n) fits j).mpr hit
      exact ⟨by simp [Endpoints.fire,key,EventGraph.span,Projected.Coalesce.coalesce_stop,
        Nat.min_eq_right fits,hit],_,member,by simp,bit⟩
    · obtain ⟨active,tracked⟩ := prev.pending (by simpa [full,Action.op,Op.next,Op.hit,hit] using next)
      exact ⟨by simp [Endpoints.fire,active],tracked⟩

#print axioms advance
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable {node : g.graph.Node} {before after : List Endpoints.Event}
variable {a : Action p w}

theorem observation (ok : Region l p) (legal : allowed l p a)
    (reads : (full p a).op.kind = .seed ∨ (full p a).op.kind = .old)
    (hit : (full p a).op.hit j) :
    ∃ q, changes l p a = [.observe (some q)] ∧ q.atBit (key l p) j := by
  obtain ⟨⟨valid,_⟩,kind⟩ := by simpa only [allowed,Bool.and_eq_true] using legal
  have fits := Checks.bound _ _ ok.fits _ valid
  cases a with
  | old d k =>
    refine ⟨EventGraph.span l.toGraph p.dst k (w d),?_,?_⟩
    · simp [changes,Action.source,EventGraph.events,EventGraph.read,ok.stable]
    · exact (Undefined.Sites.hit (a := p.dst) (k := k) (n := w d) l fits (key l p) j).mpr
          ⟨ok.same,of_decide_eq_true hit⟩
  | seed => contradiction
  | publish k => cases k <;> simp [full,Action.op] at reads
  | _ => simp [full,Action.op] at reads

theorem ready (ok : Region l p) (report : safe l g p)
    (previous : Endpoints.Walk g.graph.program (key l p) j node old)
    (site : g.graph.program.events node = before ++ changes l p a ++ after)
    (legal : allowed l p a)
    (link : Mark l g p j x (before.foldl (Endpoints.fire (key l p) j) old)) :
    (full p a).op.ready j x := by
  apply Checks.ready_of_no_conflict p (full p a)
  · intro reads active pending
    obtain ⟨q,eq,bit⟩ := observation ok legal reads active
    obtain ⟨waiting,tracked⟩ := link.pending pending
    rw [eq,List.append_assoc,List.cons_append,List.nil_append] at site
    exact no_conflict report j (Endpoints.observation _ tracked previous site waiting (.interval bit))
  · exact fun _ _ => link.defined

#print axioms observation
#print axioms ready
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable {node : g.graph.Node} {before : List Endpoints.Event}

theorem block (ok : Region l p) (report : safe l g p) (hit : p.inside j)
    (previous : Endpoints.Walk g.graph.program (key l p) j node old)
    (xs : List (Action p w)) (legal : ∀ a ∈ xs, allowed l p a)
    (site : g.graph.program.events node = before ++ xs.flatMap (changes l p))
    (link : Mark l g p j x (before.foldl (Endpoints.fire (key l p) j) old)) :
    RoundTrip.ready j (ops (xs.map (full p))) x ∧
    Mark l g p j (walk j (ops (xs.map (full p))) x)
      ((g.graph.program.events node).foldl (Endpoints.fire (key l p) j) old) := by
  induction xs generalizing before x with
  | nil =>
    rw [site,List.flatMap_nil,List.append_nil]
    exact ⟨rfl,link⟩
  | cons a xs ih =>
    rw [List.flatMap_cons,← List.append_assoc] at site
    have allowedHere := legal _ List.mem_cons_self
    have per := ready ok report previous site allowedHere link
    have next := advance ok hit allowedHere link site
    obtain ⟨rest,out⟩ := ih (x := (full p a).op.next j x)
      (fun _ m => legal _ (List.mem_cons_of_mem _ m)) site
      (by rw [List.foldl_append]; exact next)
    exact ⟨Bool.and_eq_true_iff.mpr ⟨per,rest⟩,out⟩

def Seen (l : Rewrite.Layout) (g : Pair) (p : Range) (j pc : Nat) (x : Flag) :=
  ∃ (m : pc ∈ g.graph.keys), ∃ old, Endpoints.Walk g.graph.program (key l p) j ⟨pc,m⟩ old ∧
    Mark l g p j x old

def reach (l : Rewrite.Layout) (g : Pair) (p : Range) (pc : Nat) (f : Facts) :=
  ∀ i, p.inside i → Seen l g p i pc (f i)

theorem start (l : Rewrite.Layout) (g : Pair) (p : Range) :
    reach l g p (g.id false g.evaluation.code.entry) (fun _ => .clean) :=
  fun _ _ => ⟨g.graph.start,false,.entry,by intro h; contradiction,fun bad => by contradiction⟩

#print axioms block
#print axioms start
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


open Undefined.Sites (node)
variable {phase : Bool} {b : Block (g.unit phase).code.width}

theorem local_actions (ok : Accepted l g p) (hit : (g.unit phase).code.blocks pc = some b)
    (a : Action p (g.unit phase).code.width) (m : a ∈ script p b.instructions) :
    allowed l p a := by
  have inc : script p b.instructions ⊆ script p (Access.code (g.unit phase)) :=
    List.map_subset _ (fun _ h => Access.contains hit h)
  exact List.all_eq_true.mp (ok.instructions phase) _ (inc m)

theorem transfer (ok : Accepted l g p) (hit : (g.unit phase).code.blocks pc = some b)
    (inside : p.inside j) (visit : Seen l g p j (g.id phase pc) x) :
    let xs := ops (script p (decode p b.instructions))
    RoundTrip.ready j xs x ∧
    (g.next phase pc = [] → walk j xs x ≠ .pending) ∧
    ∀ dst ∈ g.next phase pc, Seen l g p j dst (walk j xs x) := by
  obtain ⟨m,old,path,link⟩ := visit
  have site := (Checks.source_events (p := p) ok.layout hit).1
  obtain ⟨per,next⟩ := block (before := []) (node := node g hit)
    (x := x) ok.region ok.report inside path _ (local_actions ok hit) site link
  dsimp only
  rw [decoding]
  refine ⟨per,?_,?_⟩
  · intro stop pending
    obtain ⟨active,tracked⟩ := next.pending pending
    exact no_conflict ok.report j
      (Endpoints.exit_hazard _ tracked path (Undefined.Sites.no_edges g hit stop) active)
  · intro dst edge
    have mem := g.graph.closed _ m edge
    have actual := (Undefined.Sites.follows l g hit ⟨dst,mem⟩).mpr edge
    exact ⟨mem,_,.edge path actual,next⟩

#print axioms local_actions
#print axioms transfer
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}


variable {phase : Bool} {b : Block (g.unit phase).code.width} {f : Facts}

theorem checked (ok : Accepted l g p) (hit : (g.unit phase).code.blocks pc = some b)
    (visit : reach l g p (g.id phase pc) f) :
    Checked g p phase pc (decoded (decode p) b) f := by
  refine ⟨?_,fun i hi => (transfer ok hit hi (visit i hi)).1,
    fun done i hi => (transfer ok hit hi (visit i hi)).2.1 done⟩
  simp only [decoded,decoding]
  apply List.all_eq_true.mpr
  intro a m
  obtain ⟨v,hv,rfl⟩ := List.mem_map.mp m
  have law := local_actions ok hit _ hv
  simp only [allowed,Bool.and_eq_true] at law
  exact law.1.1

def flow (ok : Accepted l g p) : Flow g p where
  decode := decode p
  erase xs := erase p xs
  entry := seeded p
  seen := reach l g p
  start m n h := ⟨_,start l g p,opening p m n h⟩
  safe hit seen := checked ok hit seen
  follow hit seen := fun {_} edge i hi => (transfer ok hit hi (seen i hi)).2.2 _ edge

def waiting (l : Rewrite.Layout) (g : Pair) (p : Range) := cut g p (reach l g p)

def logical (four : Bool) (p : Range) (u : FiniteUnit) :=
  lower four (Visibility.rewrite u.code fun _ => decode p)

theorem evaluate (ok : Accepted l g p) :
    Sequence.Piece (Dense.visible p) (Dense.visible p) (waiting l g p)
      (enter (snapshot p) (logical four p g.evaluation))
      (lower four (RoundTrip.rewrite p g.evaluation).code) :=
  eval (Dense.step g p (flow ok) false)

theorem apply (ok : Accepted l g p) :
    Sequence.Piece (Dense.visible p) (waiting l g p) (Dense.visible p)
      (logical four p g.application) (lower four (RoundTrip.rewrite p g.application).code) :=
  Dense.step g p (flow ok) true

#print axioms checked
#print axioms evaluate
#print axioms apply
end Optimizer.Sir.Execution.Parallel.Lazy
