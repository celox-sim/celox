import SirDefinitionSites

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable (l : Rewrite.Layout) (p : Range)

def key := l.object p.src

def changes (a : Action p w) := EventGraph.events l.toGraph a.source
def inputs (a : Action p w) := Undefined.Sites.events l a.source

def written (j : Nat) (a : Action p w) (b : Bool) :=
  (changes l p a).foldl (Endpoints.fire (key l p) j) b

def missing (j : Nat) (a : Action p w) (b : Bool) :=
  (inputs l p a).foldl (Undefined.fire (key l p) j) b

def bounded (a : Action p w) := a.op.off + a.op.bits ≤ l.limit

theorem bound (fits : p.off + p.bits ≤ l.limit) (a : Action p w)
    (legal : a.legal) : bounded l p a := by
  unfold bounded
  cases a with
  | other => simp [Action.op]
  | _ =>
    simp only [Action.legal,RoundTrip.inside,decide_eq_true_eq] at legal
    exact Nat.le_trans legal.2 fits

theorem staged (ok : Regions l p) : EventGraph.staged l.toGraph p.src := by
  simp [EventGraph.staged,ok.working]

theorem hit {k n : Nat} (fits : k+n ≤ l.limit) (j : Nat) :
    (EventGraph.span l.toGraph p.src k n).atBit (key l p) j ↔ k ≤ j ∧ j < k+n := by
  simpa [key] using (Undefined.Sites.hit (a := p.src) l fits (key l p) j)

theorem stable_hit {k n : Nat} (ok : Regions l p) (fits : k+n ≤ l.limit) (j : Nat) :
    (EventGraph.span l.toGraph p.dst k n).atBit (key l p) j ↔ k ≤ j ∧ j < k+n := by
  simpa [key,ok.same] using (Undefined.Sites.hit (a := p.dst) l fits (key l p) j)
#print axioms bound
#print axioms staged
#print axioms hit
#print axioms stable_hit
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable (l : Rewrite.Layout) (p : Range)
open Undefined.Sites

/-- The undefined worklist only clears a bit on a proven definition.
    The abstract round-trip flag additionally distinguishes clean from
    pending writes. -/
theorem missing_step (ok : Regions l p) (a : Action p w)
    (alignedOK : aligned l p a) (fits : bounded l p a)
    (prev : x = .uninitialized → undef = true) (next : a.op.next j x = .uninitialized) :
    missing l p j a undef = true := by
  unfold missing inputs
  cases a with
  | other i =>
    rw [Action.source,key,no_definition l p alignedOK]
    exact prev (by simpa [Action.op,Op.next] using next)
  | old d k =>
    rw [Action.source,stable_load l ok.stable]
    exact prev (by simpa [Action.op,Op.next] using next)
  | staged d k =>
    rw [Action.source,Undefined.Sites.load l ok.working]
    exact prev (by simpa [Action.op,Op.next] using next)
  | publish k n =>
    rw [Action.source,commit l ok.working ok.stable ok.same,List.foldl_append,bound_change]
    apply prev
    simp only [Action.op,Op.next] at next
    split at next <;> first | contradiction | assumption
  | seed k n =>
    change k+n ≤ l.limit at fits
    rw [Action.source,copy l ok.working ok.stable ok.same fits]
    simp only [Action.op,Op.next,Op.hit,decide_eq_true_eq] at next
    split at next
    · contradiction
    · rename_i no
      simp [Undefined.fire,span,EventGraph.span,Projected.Coalesce.coalesce_stop,key,
        Nat.min_eq_right fits,no,prev next]
  | write k n r fit =>
    change k+n ≤ l.limit at fits
    rw [Action.source,Undefined.Sites.write l ok.working fits,List.foldl_append,bound_change]
    simp only [Action.op,Op.next,Op.hit,decide_eq_true_eq] at next
    split at next
    · contradiction
    · rename_i no
      simp [Undefined.fire,span,EventGraph.span,Projected.Coalesce.coalesce_stop,key,
        Nat.min_eq_right fits,no,prev next]
#print axioms missing_step
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable (l : Rewrite.Layout) (p : Range)

theorem store_events (ok : Regions l p) (k n r : Nat) (fit : n ≤ w r) :
    changes l p (w := w) (.write k n r fit) =
      [.stage (EventGraph.span l.toGraph p.src k n)] := by
  simp [changes,Action.source,EventGraph.events,EventGraph.write,staged l p ok]

theorem seed_events (ok : Regions l p) (k n : Nat) :
    changes l p (w := w) (.seed k n) =
      [.observe (some (EventGraph.span l.toGraph p.dst k n))] := by
  have no := Bool.eq_false_iff.mpr (l.distinct p.src ok.working)
  simp [changes,Action.source,EventGraph.events,EventGraph.read,EventGraph.transfer,
    ok.stable,no]

theorem pending_step (ok : Regions l p) (a : Action p w)
    (alignedOK : aligned l p a) (fits : bounded l p a)
    (prev : x = .pending → old = true) (next : a.op.next j x = .pending) :
    written l p j a old = true := by
  unfold written
  cases a with
  | other i =>
    have active := prev (by simpa [Action.op,Op.next] using next)
    rw [active]
    exact Undefined.Sites.no_publication l p alignedOK j
  | old d k =>
    have active := prev (by simpa [Action.op,Op.next] using next)
    simp [changes,Action.source,EventGraph.events,EventGraph.read,ok.stable,Endpoints.fire,active]
  | staged d k =>
    have active := prev (by simpa [Action.op,Op.next] using next)
    have no := Bool.eq_false_iff.mpr (l.distinct p.src ok.working)
    simp [changes,Action.source,EventGraph.events,EventGraph.read,no,ok.working,Endpoints.fire,active]
  | seed k n =>
    rw [seed_events l p ok]
    apply prev
    simp only [Action.op,Op.next] at next
    split at next <;> first | contradiction | assumption
  | publish k n =>
    change k+n ≤ l.limit at fits
    rw [changes,Action.source,EventGraph.clean_commit l.toGraph ok.working ok.stable ok.same.symm]
    simp only [Action.op,Op.next,Op.hit,decide_eq_true_eq] at next
    split at next
    · contradiction
    · rename_i no
      simp [Endpoints.fire,key,EventGraph.span,Projected.Coalesce.coalesce_stop,
        Nat.min_eq_right fits,no,prev next]
  | write k n r fit =>
    change k+n ≤ l.limit at fits
    rw [store_events l p ok]
    simp only [Action.op,Op.next,Op.hit,decide_eq_true_eq] at next
    simp [Endpoints.fire,key,EventGraph.span,Projected.Coalesce.coalesce_stop,Nat.min_eq_right fits]
    split at next
    · simp_all
    · simp [prev next]
#print axioms store_events
#print axioms seed_events
#print axioms pending_step
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable (l : Rewrite.Layout) (g : Pair) (p : Range)

def keep := Projected.canRedirect
  (Undefined.contains g.graph.program.model.hazards (key l p))
  (Undefined.contains (Undefined.hazards (Undefined.Sites.program l g)) (key l p))

theorem filters (ok : keep l g p) :
    (∀ i, ¬Endpoints.hazard g.graph.program (key l p) i) ∧
    Undefined.contains (Undefined.hazards (Undefined.Sites.program l g)) (key l p) = false := by
  rw [keep,Projected.can_redirect] at ok
  simp only [Bool.and_eq_true,Bool.not_eq_true'] at ok
  refine ⟨?_,ok.2⟩
  intro i bad
  exact Bool.false_ne_true (ok.1.symm.trans ((Undefined.contains_iff ..).mpr ⟨i,bad⟩))

/-- Track an arbitrary bit along any reachable path. A pending mark
    has a witness in the segment table, even if this bit never appears
    in a read. -/
structure Marks (j : Nat) (x : Flag) (old undef : Bool) : Prop where
  pending : x = .pending → old ∧ Endpoints.tracked g.graph.program (key l p) j
  initial : x = .uninitialized → undef = true

variable {g p l} {a : Action p w} {node : g.graph.Node}
variable {left right : List Endpoints.Event}

theorem covered (ok : Regions l p) (fits : bounded l p a) (prev : Marks l g p j x old undef)
    (site : g.graph.program.events node = left ++ changes l p a ++ right)
    (next : a.op.next j x = .pending) :
    Endpoints.tracked g.graph.program (key l p) j := by
  by_cases same : x = .pending
  · exact (prev.pending same).2
  cases a <;> simp only [Action.op,Op.next,Op.hit,decide_eq_true_eq] at next <;>
    split at next <;> first | contradiction | skip
  · rename_i k n r fit inside
    have tracked := g.graph.program.contains node
    rw [site,store_events l p ok] at tracked
    have member : ⟨.staged,EventGraph.span l.toGraph p.src k n⟩ ∈ g.graph.program.requests := by
      apply tracked
      simp [Endpoints.Event.request]
    exact ⟨_,member,by simp,(hit l p (k := k) (n := n) fits j).mpr inside⟩

theorem update (ok : Regions l p) (fits : bounded l p a) (related : aligned l p a)
    (prev : Marks l g p j x old undef)
    (site : g.graph.program.events node = left ++ changes l p a ++ right) :
    Marks l g p j (a.op.next j x) (written l p j a old) (missing l p j a undef) :=
  ⟨fun next => ⟨pending_step l p ok _ related fits (fun h => (prev.pending h).1) next,
    covered ok fits prev site next⟩,missing_step l p ok _ related fits prev.initial⟩
#print axioms filters
#print axioms covered
#print axioms update
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable (l : Rewrite.Layout) (p : Range) (a : Action p w)

theorem observation (ok : Regions l p) (fits : bounded l p a)
    (reads : a.op.kind = .seed ∨ a.op.kind = .old) (active : a.op.hit j) :
    ∃ q, changes l p a = [.observe (some q)] ∧ q.atBit (key l p) j := by
  cases a with
  | seed k n =>
    refine ⟨_,seed_events l p ok k n,(stable_hit (k := k) (n := n) l p ok fits j).mpr ?_⟩
    exact of_decide_eq_true active
  | old d k =>
    refine ⟨_,?_,(stable_hit (k := k) (n := w d) l p ok fits j).mpr (of_decide_eq_true active)⟩
    simp [changes,Action.source,EventGraph.events,EventGraph.read,ok.stable]
  | _ => simp [Action.op] at reads

theorem read (ok : Regions l p) (fits : bounded l p a)
    (reads : a.op.kind = .publish ∨ a.op.kind = .staged) (active : a.op.hit j) :
    ∃ q, inputs l p a = Undefined.checkRange q ∧ q.atBit (key l p) j := by
  cases a with
  | publish k n =>
    have bit := (hit (k := k) (n := n) l p fits j).mpr (of_decide_eq_true active)
    exact ⟨_,Undefined.Sites.publication l ok.working ok.stable ok.same bit [],bit⟩
  | staged d k =>
    exact ⟨_,Undefined.Sites.load l ok.working d,
      (hit (k := k) (n := w d) l p fits j).mpr (of_decide_eq_true active)⟩
  | _ => simp [Action.op] at reads

theorem ready_of_no_conflict
    (before : (a.op.kind = .seed ∨ a.op.kind = .old) → a.op.hit j → x ≠ .pending)
    (after : (a.op.kind = .publish ∨ a.op.kind = .staged) → a.op.hit j → x ≠ .uninitialized) :
    a.op.ready j x := by
  rw [Op.ready_eq]
  cases h : a.op.hit j with
  | false => rfl
  | true =>
    have clean r := before r h
    have defined r := after r h
    cases f : a.op.kind <;> simp [f] at clean defined ⊢ <;> assumption
#print axioms observation
#print axioms read
#print axioms ready_of_no_conflict
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable {l : Rewrite.Layout} {g : Pair} {node : g.graph.Node}
variable {before after : List Endpoints.Event} {prefix' rest : List Undefined.Event}
variable {a : Action p w}

theorem step (ok : Regions l p) (safety : keep l g p)
    (previous : Endpoints.Walk g.graph.program (key l p) j node old)
    (definitions : Undefined.Walk (Undefined.Sites.program l g) (key l p) j node undef)
    (site : g.graph.program.events node = before ++ changes l p a ++ after)
    (uses : (Undefined.Sites.program l g).events node = prefix' ++ inputs l p a ++ rest)
    (fits : bounded l p a)
    (link : Marks l g p j x (before.foldl (Endpoints.fire (key l p) j) old)
      (prefix'.foldl (Undefined.fire (key l p) j) undef)) :
    a.op.ready j x := by
  apply ready_of_no_conflict p a
  · intro reads active pending
    obtain ⟨q,eq,bit⟩ := observation l p a ok fits reads active
    obtain ⟨waiting,tracked⟩ := link.pending pending
    rw [eq,List.append_assoc,List.cons_append,List.nil_append] at site
    exact (filters l g p safety).1 j
      (Endpoints.observation _ tracked previous site waiting (.interval bit))
  · intro reads active uninitialized
    obtain ⟨q,eq,bit⟩ := read l p a ok fits reads active
    rw [eq] at uses
    have clear := Undefined.input_defined _ (filters l g p safety).2 definitions uses bit
    exact Bool.false_ne_true (clear.symm.trans (link.initial uninitialized))
#print axioms step
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable {l : Rewrite.Layout} {g : Pair} {node : g.graph.Node}
variable {before : List Endpoints.Event} {prefix' : List Undefined.Event}

theorem block (ok : Regions l p) (safety : keep l g p)
    (previous : Endpoints.Walk g.graph.program (key l p) j node old)
    (definitions : Undefined.Walk (Undefined.Sites.program l g) (key l p) j node undef)
    (xs : List (Action p w))
    (legal : ∀ a ∈ xs, bounded l p a ∧ aligned l p a)
    (oldSite : g.graph.program.events node = before ++ xs.flatMap (changes l p))
    (defSite : (Undefined.Sites.program l g).events node = prefix' ++ xs.flatMap (inputs l p))
    (link : Marks l g p j x (before.foldl (Endpoints.fire (key l p) j) old)
      (prefix'.foldl (Undefined.fire (key l p) j) undef)) :
    ready j (ops xs) x ∧ Marks l g p j (walk j (ops xs) x)
      ((g.graph.program.events node).foldl (Endpoints.fire (key l p) j) old)
      (((Undefined.Sites.program l g).events node).foldl (Undefined.fire (key l p) j) undef) := by
  induction xs generalizing before prefix' x with
  | nil =>
    rw [oldSite,defSite,List.flatMap_nil,List.flatMap_nil,List.append_nil,List.append_nil]
    exact ⟨rfl,link⟩
  | cons a xs ih =>
    rw [List.flatMap_cons,← List.append_assoc] at oldSite defSite
    obtain ⟨fits,compatible⟩ := legal a List.mem_cons_self
    have allowed := step ok safety previous definitions oldSite defSite fits link
    have next := update ok fits compatible link oldSite
    obtain ⟨rest,out⟩ := ih (x := a.op.next j x) (fun _ m => legal _ (List.mem_cons_of_mem _ m))
      oldSite defSite (by rw [List.foldl_append,List.foldl_append]; exact next)
    exact ⟨Bool.and_eq_true_iff.mpr ⟨allowed,rest⟩,out⟩

/-- If the merged control flow exits here, there cannot be a pending
    bit. A return wired to the application is an ordinary edge. -/
theorem done (safety : keep l g p) (previous : Endpoints.Walk g.graph.program (key l p) j node old)
    (link : Marks l g p j x
      ((g.graph.program.events node).foldl (Endpoints.fire (key l p) j) old) undef)
    (stop : g.graph.program.successors node = []) : x ≠ .pending := by
  intro waiting
  obtain ⟨active,tracked⟩ := link.pending waiting
  exact (filters l g p safety).1 j (Endpoints.exit_hazard _ tracked previous stop active)
#print axioms block
#print axioms done
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

open Undefined.Sites (node)

variable (l : Rewrite.Layout) (g : Pair) (p : Range)

def wellFormed (u : FiniteUnit) :=
  (script p (Access.code u)).all Action.legal && compatible l p u

structure Accepted : Prop where
  layout : g.layout = l.toGraph
  regions : Regions l p
  fits : p.off + p.bits ≤ l.limit
  instructions : ∀ phase, wellFormed l p (g.unit phase)
  safe : keep l g p

/-- At a particular program point there is a control-flow walk for
    each mark. The two worklists may process the blocks in different
    orders. No path bound is needed. -/
def Seen (j : Nat) (pc : Nat) (x : Flag) :=
  ∃ (m : pc ∈ g.graph.keys), ∃ old undef,
    Endpoints.Walk g.graph.program (key l p) j ⟨pc,m⟩ old ∧
    Undefined.Walk (Undefined.Sites.program l g) (key l p) j ⟨pc,m⟩ undef ∧
    Marks l g p j x old undef

theorem start (j : Nat) : Seen l g p j g.graph.entry .uninitialized :=
  ⟨g.graph.start,false,true,.entry,.entry,(fun h => by contradiction),fun _ => rfl⟩

variable {l g p} {phase : Bool} {b : Block (g.unit phase).code.width}

theorem local_actions (ok : Accepted l g p) (hit : (g.unit phase).code.blocks pc = some b)
    (a : Action p (g.unit phase).code.width) (m : a ∈ script p b.instructions) :
    a.legal ∧ aligned l p a := by
  have inc : script p b.instructions ⊆ script p (Access.code (g.unit phase)) :=
    List.map_subset _ (fun _ h => Access.contains hit h)
  obtain ⟨first,second⟩ := Bool.and_eq_true_iff.mp (ok.instructions phase)
  exact ⟨List.all_eq_true.mp first _ (inc m),List.all_eq_true.mp second _ (inc m)⟩

theorem source_events (layout : g.layout = l.toGraph)
    (hit : (g.unit phase).code.blocks pc = some b) :
    g.graph.program.events (node g hit) =
      (script p b.instructions).flatMap (changes l p) ∧
    (Undefined.Sites.program l g).events (node g hit) =
      (script p b.instructions).flatMap (inputs l p) := by
  rw [Undefined.Sites.pending g hit,Undefined.Sites.undefined l g hit]
  simp [changes,inputs,script,List.flatMap_map,Action.source_decode,layout]
#print axioms start
#print axioms local_actions
#print axioms source_events
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

open Undefined.Sites (node)
variable {l : Rewrite.Layout} {g : Pair} {phase : Bool}
variable {b : Block (g.unit phase).code.width}

/-- Each edge of the dependency graph carries both marks of its
    predecessor. A terminal block discharges the pending-write mark. -/
theorem transfer (ok : Accepted l g p) (hit : (g.unit phase).code.blocks pc = some b)
    (visit : Seen l g p j (g.id phase pc) x) :
    let xs := ops (script p b.instructions)
    ready j xs x ∧
    (g.next phase pc = [] → walk j xs x ≠ .pending) ∧
    ∀ dst ∈ g.next phase pc, Seen l g p j dst (walk j xs x) := by
  obtain ⟨m,old,undef,left,right,link⟩ := visit
  obtain ⟨oldSite,defSite⟩ := source_events (p := p) ok.layout hit
  have boundedAndAligned (a) (ha : a ∈ script p b.instructions) :=
    And.intro (bound l p ok.fits a (local_actions ok hit a ha).1) (local_actions ok hit a ha).2
  obtain ⟨per,next⟩ := block (before := []) (prefix' := []) (node := node g hit)
    (x := x) ok.regions ok.safe left right _ boundedAndAligned oldSite defSite link
  refine ⟨per,fun stop => done ok.safe left next (Undefined.Sites.no_edges g hit stop),?_⟩
  intro dst edge
  have mem := g.graph.closed _ m edge
  have actual := (Undefined.Sites.follows l g hit ⟨dst,mem⟩).mpr edge
  exact ⟨mem,_,_,.edge left actual,.edge right actual,next⟩
#print axioms transfer
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable {l : Rewrite.Layout} {g : Pair} {phase : Bool}

theorem in_rows {u : FiniteUnit} {α : Type} {f : Nat → Block u.code.width → List α} {x : α}
    (m : x ∈ u.rows f) : ∃ pc b, u.code.blocks pc = some b ∧ x ∈ f pc b := by
  obtain ⟨pc,_,here⟩ := List.mem_flatMap.mp m
  cases h : u.code.blocks pc with
  | none => simp [h] at here
  | some b => exact ⟨pc,b,h,by simpa [h] using here⟩

theorem next_seen (ok : Accepted l g p)
    {src dst : Node} {outs : List Node}
    (entry : (src,outs) ∈ (g.unit phase).rows (row g p phase j))
    (edge : dst ∈ outs) (visit : Seen l g p j src.1 src.2) :
    Seen l g p j dst.1 dst.2 := by
  obtain ⟨pc,b,hit,mem⟩ := in_rows entry
  obtain ⟨state,_,eq⟩ := List.mem_map.mp mem
  cases eq
  obtain ⟨target,step,rfl⟩ := List.mem_map.mp edge
  exact (transfer ok hit visit).2.2 target step

theorem reachable (ok : Accepted l g p) (m : (pc,x) ∈ live g p j) :
    Seen l g p j pc x := by
  classical
  let seen := fun a : Node => Seen l g p j a.1 a.2
  let good := (live g p j).filter fun a => decide (seen a)
  have least := Worklist.mark_spec .onPush (dependencies g p j) [(g.graph.entry,Flag.uninitialized)]
  have closed : Worklist.Closed (dependencies g p j) good := by
    intro src entry dst edge
    obtain ⟨present,valid⟩ := List.mem_filter.mp entry
    refine List.mem_filter.mpr ⟨least.2.1 _ present edge,decide_eq_true ?_⟩
    obtain ⟨out,mem,next⟩ := Worklist.mem_inputs.mp edge
    rcases List.mem_append.mp mem with left|right
    · exact next_seen (phase := false) ok left next (of_decide_eq_true valid)
    · exact next_seen (phase := true) ok right next (of_decide_eq_true valid)
  have sub : [(g.graph.entry,Flag.uninitialized)] ⊆ good := by
    intro a h
    obtain rfl := List.mem_singleton.mp h
    exact List.mem_filter.mpr ⟨least.1 List.mem_cons_self,decide_eq_true (start _ _ _ _)⟩
  exact of_decide_eq_true (List.mem_filter.mp (least.2.2 _ closed sub m)).2
#print axioms in_rows
#print axioms next_seen
#print axioms reachable
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable {l : Rewrite.Layout} {g : Pair} {phase : Bool}

theorem accepted (ok : Accepted l g p) : accepts g p := by
  have each (phase : Bool) : phaseOK g p phase := by
    apply List.all_eq_true.mpr
    intro _ here
    obtain ⟨pc,b,hit,elem⟩ := in_rows here
    obtain rfl := List.mem_singleton.mp elem
    apply Bool.and_eq_true_iff.mpr
    refine ⟨List.all_eq_true.mpr (fun _ m => (local_actions ok hit _ m).1),?_⟩
    apply List.all_eq_true.mpr
    intro j _
    apply List.all_eq_true.mpr
    intro x _
    change (if _ then _ else _) = true
    split
    · rename_i h
      obtain ⟨ready,done,_⟩ := transfer ok hit (reachable ok h)
      refine Bool.and_eq_true_iff.mpr ⟨ready,?_⟩
      by_cases halt : g.next phase pc = []
      · exact Bool.or_eq_true_iff.mpr (.inr (decide_eq_true (done halt)))
      · simp [halt]
    · rfl
  exact Bool.and_eq_true_iff.mpr ⟨each false,each true⟩

theorem check_pair {ev ap : Lane Annotated}
    (ok : Accepted l (endpoints l ev ap) p) : check l p ev ap := by
  have left := (Bool.and_eq_true_iff.mp (ok.instructions false)).2
  have right := (Bool.and_eq_true_iff.mp (ok.instructions true)).2
  exact Bool.and_eq_true_iff.mpr ⟨Bool.and_eq_true_iff.mpr ⟨left,right⟩,accepted ok⟩
#print axioms accepted
#print axioms check_pair
end Optimizer.Sir.Execution.Parallel.Dense.Checks

namespace Optimizer.Sir.Execution.Parallel.Dense.Checks
open Optimization RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j pc : Nat} {x : Flag} {old undef : Bool}

variable (l : Rewrite.Layout) (f : Access.Effects) (p : Range)
variable (test : Rewrite.Trial) (k : Kernel Annotated)

/-- After a successful trial, use both packed reports to derive
    per-bit readiness and the simulation through the entire kernel. -/
theorem compare (one : only l f p k test) (yes : decides l f k test i (key l p))
    {ev ap : Lane Annotated} (x : k.evaluations[i]? = some ev)
    (y : k.applications[i]? = some ap)
    (summaries : ∀ a ∈ k.units, Access.Sound f a.unit)
    (ok : Accepted l (endpoints l ev ap) p) :
    Sequence.Chain (visible p) (visible p) (visible p) (Sequence.all four k)
      (Sequence.all four (Rewrite.publish l f k test)) :=
  Dense.compare l f p test ok.regions k (.publish one yes x y summaries (check_pair ok))

theorem all_inputs {V : Type} (view : Memory → V)
    (observes : ∀ m n, visible p m n → view m = view n)
    (ok : Regions l p) (src : Program Annotated) (obs : inactive f p src.observe)
    (events : ∀ e k, src.events e = some k →
      ((∀ j obj, decides l f k test j obj = false) ∧ inactive f p k.units) ∨
      (only l f p k test ∧ (∀ a ∈ k.units, Access.Sound f a.unit) ∧
        ∃ i ev ap, decides l f k test i (key l p) ∧
          k.evaluations[i]? = some ev ∧ k.applications[i]? = some ap ∧
          Accepted l (endpoints l ev ap) p))
    (m : Memory) (inputs : List Input) (valid : Sequence.valid four src inputs) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m inputs =
      Execution.observe four view ((publish l f test src).roots.map fun a => a.unit.code) m inputs := by
  refine Dense.all_inputs l f p test view (Visibility.observes view observes) ok src obs ?_ m inputs valid
  intro e k hit
  rcases events e k hit with ⟨none,rest⟩ | ⟨one,summaries,i,ev,ap,yes,x,y,checked⟩
  · exact .untouched none rest
  · exact .publish one yes x y summaries (check_pair checked)
#print axioms compare
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Dense.Checks
