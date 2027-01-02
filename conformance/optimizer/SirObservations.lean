import SirEndpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

inductive Event where
  | stage (span : Interval)
  | publish (span : Interval)
  | flush (span : Interval)
  | input (span : Interval)
  | write (object : Nat)
  | observe (q : Option Interval)
  | opaqueAccess

def Event.request : Event → Option Request
  | .stage q => some ⟨.staged,q⟩
  | .publish q | .flush q => some ⟨.committed,q⟩
  | .input q => some ⟨.input,q⟩
  | _ => none

def Event.compile (qs : List Request) : Event → List Action
  | .stage q => set qs ⟨.staged,q⟩
  | .publish q => set qs ⟨.committed,q⟩
  | .flush r => entire (collect qs) r.object .sparse
  | .input _ => []
  | .write obj => entire (collect qs) obj .call
  | .observe q => [.observe q]
  | .opaqueAccess => [.opaqueAccess]

def fire (a k : Nat) (b : Bool) : Event → Bool
  | .stage q => if q.object = a ∧ q.lo ≤ k ∧ k < q.hi then true else b
  | .publish q => if q.object = a ∧ q.lo ≤ k ∧ k < q.hi then false else b
  | .flush q => if q.object = a then false else b
  | .write obj => if obj = a then true else b
  | .opaqueAccess => true
  | _ => b

variable {qs : List Request}

theorem event (e : Event) (b : Bool) (all : ∀ q, e.request = some q → q ∈ qs)
    (slot : (s,i) ∈ (table (collect qs)).zipIdx) (bit : s.atBit a k) :
    (e.compile qs).foldl (advance i) b = fire a k b e := by
  cases e with
  | stage => exact exact_change qs (all _ rfl) (by simp) slot bit b
  | publish => exact exact_change qs (all _ rfl) (by simp) slot bit b
  | flush q => exact exact_object _ q.object .sparse slot bit b
  | write obj => exact exact_object _ obj .call slot bit b
  | _ => rfl

theorem events (es : List Event) (b : Bool) (all : es.filterMap Event.request ⊆ qs)
    (slot : (s,i) ∈ (table (collect qs)).zipIdx) (bit : s.atBit a k) :
    (es.flatMap (Event.compile qs)).foldl (advance i) b = es.foldl (fire a k) b := by
  induction es generalizing b with
  | nil => rfl
  | cons e es ih =>
    have h := event e b (fun q h => all (List.mem_filterMap.mpr ⟨e,by simp,h⟩)) slot bit
    have sub : es.filterMap Event.request ⊆ qs := by
      intro q m
      obtain ⟨x,mem,hit⟩ := List.mem_filterMap.mp m
      exact all (List.mem_filterMap.mpr ⟨x,List.mem_cons_of_mem _ mem,hit⟩)
    rw [List.flatMap_cons,List.foldl_append,h,List.foldl_cons,ih _ sub]
#print axioms event
#print axioms events
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

structure Program (α : Type) where
  nodes : List α
  all : ∀ a, a ∈ nodes
  entry : α
  successors : α → List α
  events : α → List Event

variable {α : Type} (p : Program α)

def Program.requests := p.nodes.flatMap fun x => (p.events x).filterMap Event.request

def Program.model : Model α where
  nodes := p.nodes
  all := p.all
  entry := p.entry
  successors := p.successors
  table := table (collect p.requests)
  actions x := (p.events x).flatMap (Event.compile p.requests)

theorem Program.contains (x : α) :
    (p.events x).filterMap Event.request ⊆ p.requests :=
  fun _ m => List.mem_flatMap.mpr ⟨x,p.all x,m⟩

theorem Program.prefix (x : α) {es tail} (eq : p.events x = es ++ tail) :
    es.filterMap Event.request ⊆ p.requests := by
  have h := p.contains x
  rw [eq,List.filterMap_append] at h
  exact fun _ m => h (List.mem_append_left _ m)

inductive Walk (p : Program α) (a k : Nat) : α → Bool → Prop where
  | entry : Walk p a k p.entry false
  | edge {x z b} : Walk p a k x b → z ∈ p.successors x →
      Walk p a k z ((p.events x).foldl (fire a k) b)

theorem lift {x b} (path : Walk p a k x b) (slot : (s,i) ∈ p.model.table.zipIdx)
    (bit : s.atBit a k) : Path p.model i x b := by
  induction path with
  | entry => exact .entry
  | @edge x z b path edge ih =>
    have go := Path.edge (z := z) ih edge
    have active : (p.model.successors x).isEmpty = false :=
      List.isEmpty_eq_false_iff.mpr (List.ne_nil_of_mem edge)
    rw [Model.code,active] at go
    simp only [Bool.false_eq_true,↓reduceIte,List.append_nil] at go
    change Path _ _ _ (((p.events x).flatMap (Event.compile p.requests)).foldl (advance i) b) at go
    rw [events _ _ (p.contains x) slot bit] at go
    exact go
#print axioms Program.contains
#print axioms Program.prefix
#print axioms lift
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

variable {α : Type} (p : Program α)

def tracked (p : Program α) (a k : Nat) :=
  ∃ q ∈ p.requests, q.kind ≠ .input ∧ q.span.atBit a k

inductive Reads (a k : Nat) : Event → Prop where
  | interval {s : Interval} : s.atBit a k → Reads a k (.observe (some s))
  | fault : Reads a k (.observe none)
  | opaqueAccess : Reads a k .opaqueAccess

theorem watches {e : Event} (h : Reads a k e) (qs : List Request) :
    ∃ op q, e.compile qs = [op] ∧
      (op = .observe q ∨ (op = .opaqueAccess ∧ q = none)) ∧
      ∀ v, q = some v → v.atBit a k := by
  cases h with
  | interval bit => exact ⟨_,_,rfl,.inl rfl,fun _ h => Option.some.inj h ▸ bit⟩
  | fault => exact ⟨_,_,rfl,.inl rfl,by simp⟩
  | opaqueAccess => exact ⟨_,_,rfl,.inr ⟨rfl,rfl⟩,by simp⟩

variable [DecidableEq α]

def hazard (p : Program α) (a k : Nat) := ∃ r ∈ p.model.hazards, r.atBit a k

theorem observation (candidate : tracked p a k) {x b} (path : Walk p a k x b)
    {before after : List Event} {e : Event} (eq : p.events x = before ++ e :: after)
    (pending : before.foldl (fire a k) b = true) (access : Reads a k e) :
    hazard p a k := by
  obtain ⟨q,m,active,atBit⟩ := candidate
  obtain ⟨⟨s,i⟩,row,bit⟩ := covered p.requests m active atBit
  have seen := lift p path row bit
  obtain ⟨op,obs,compiled,watch,hit⟩ := watches access p.requests
  let actions := before.flatMap (Event.compile p.requests)
  have form : ∃ rest, p.model.code x = actions ++ op :: rest := by
    refine ⟨after.flatMap (Event.compile p.requests) ++
      (if (p.successors x).isEmpty then [.observe none] else []),?_⟩
    simp only [actions,Model.code,Program.model,eq,List.flatMap_append,List.flatMap_cons,
      compiled,List.cons_append,List.nil_append,List.append_assoc]
    rfl
  obtain ⟨rest,occurs⟩ := form
  apply all_paths p.model row bit seen occurs _ watch hit
  exact (events before b (p.prefix x eq) row bit).trans pending

theorem exit_hazard (candidate : tracked p a k) {x b} (path : Walk p a k x b)
    (exit : p.successors x = []) (pending : (p.events x).foldl (fire a k) b = true) :
    hazard p a k := by
  obtain ⟨q,m,active,atBit⟩ := candidate
  obtain ⟨⟨s,i⟩,row,bit⟩ := covered p.requests m active atBit
  exact terminal p.model row bit (lift p path row bit) exit
    ((events _ _ (p.contains x) row bit).trans pending)
#print axioms watches
#print axioms observation
#print axioms exit_hazard
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

variable {α : Type} [DecidableEq α] (p : Program α)

/-- For a proposed store or publication, no reported hazard on any
    bit rules out observing an outstanding write on every path. -/
def Safe (p : Program α) (region : Interval) :=
  ∀ k, region.lo ≤ k → k < region.hi → ¬hazard p region.object k

theorem clean_read {q : Request} (candidate : q ∈ p.requests)
    (real : q.kind ≠ .input) (safe : Safe p q.span)
    (lo : q.span.lo ≤ k) (hi : k < q.span.hi)
    {x b} (path : Walk p q.span.object k x b)
    {before after : List Event} {e : Event} (eq : p.events x = before ++ e :: after)
    (access : Reads q.span.object k e) :
    before.foldl (fire q.span.object k) b = false := by
  apply Bool.eq_false_iff.mpr
  intro pending
  exact safe k lo hi (observation p ⟨q,candidate,real,rfl,lo,hi⟩ path eq pending access)

theorem clean_exit {q : Request} (candidate : q ∈ p.requests) (real : q.kind ≠ .input)
    (safe : Safe p q.span) (lo : q.span.lo ≤ k) (hi : k < q.span.hi)
    {x b} (path : Walk p q.span.object k x b) (exit : p.successors x = []) :
    (p.events x).foldl (fire q.span.object k) b = false := by
  apply Bool.eq_false_iff.mpr
  intro pending
  exact safe k lo hi (exit_hazard p ⟨q,candidate,real,rfl,lo,hi⟩ path exit pending)
#print axioms clean_read
#print axioms clean_exit
end Optimizer.Sir.Execution.Endpoints
