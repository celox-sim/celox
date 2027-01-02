import SirGrouping

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

variable (c : Context α) (p q : Optimization.Program α)

def code (p : Optimization.Program α) (x : α) := (p.units x).code

def redirect (q : Optimization.Program α) (f : α → α) : Optimization.Program α :=
  ⟨fun x => q.units (f x),fun x => q.valid (f x)⟩

def Every (c : Context α) (four : Bool) (p q : Optimization.Program α) :=
  ∀ roots, Builder.Preserves (Slots.replay c roots) four p q

theorem unchanged : Every c four p p := fun _ =>
  ⟨fun x => ⟨rfl,p.valid x⟩,fun {_} _ _ _ => rfl⟩

theorem run (calls : List (Focus.Call α four)) :
    Every c four p (Focus.pipeline c calls p) :=
  fun r => Slots.any_roots c r _ _

theorem chain {c : Context α} {p q t : Optimization.Program α}
    (first : Every c four p q) (second : Every c four q t) : Every c four p t :=
  fun r => (first r).trans (second r)

theorem map_map (r : Roots α) (f : α → α) (g : α → ExecutionUnit) :
    (r.map f).map g = r.map (fun a => g (f a)) := by
  simp [Roots.map,List.map_map,Option.map_map,Function.comp_def]

/-- Each invocation of an alias is replayed against the representative
    at precisely that point of the trace. This proof needs no independence
    of memory accesses or equivalence of the *optimized* bodies. -/
theorem reuse (f : α → α) (same : ∀ x, code p x = code p (f x))
    (work : Every c four p q) : Every c four p (redirect q f) := by
  intro roots
  have h := work (roots.map f)
  refine ⟨fun x => ⟨(congrArg signature (same x)).trans (h.1 _).1,q.valid (f x)⟩,?_⟩
  intro _ view
  have result := h.2 view
  change Equivalent four (c.view view) ((roots.map f).map (code p))
    ((roots.map f).map (code q)) at result
  rw [map_map,map_map,← funext same] at result
  exact result
#print axioms unchanged
#print axioms run
#print axioms chain
#print axioms map_map
#print axioms reuse
end Optimizer.Sir.Execution.GroupCache

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

/-- A group is identified by event address. All occurrence metadata
    concerns the input, including empty groups and absent addresses. -/
structure Batch (α : Type) where
  addresses : List Nat
  unique : addresses.Nodup
  group : Nat → List α
  locate : α → Option (Nat × Nat)
  position : ∀ x a i, locate x = some (a,i) ↔
    a ∈ addresses ∧ (group a)[i]? = some x

variable (b : Batch α) (f : Grouping.Filters Nat) (p : Optimization.Program α)

def pick (b : Batch α) (lines : Nat → List α) (x : α) :=
  match b.locate x with
  | none => x
  | some (a,i) => (lines a)[i]?.getD x

/- Equality concerns the stored source code. The Lean model permits
    any exact decision procedure, including one based on syntax. The
    order of a finite inventory is not part of an executable's code. -/
variable [DecidableEq ExecutionUnit]

def copies := Grouping.rows b.group (code p) f b.addresses id

def assign := pick b (copies b f p)

def selected (x : α) :=
  match b.locate x with
  | none => false
  | some (a,_) => (Grouping.classes b.group (code p) f b.addresses).any (fun c => c.rep == a)

theorem belongs {x : α} {a i : Nat} (loc : b.locate x = some (a,i)) :
    ∃ y, (copies b f p a)[i]? = some y ∧ code p x = code p y := by
  obtain ⟨addr,pos⟩ := (b.position x a i).mp loc
  obtain ⟨rep,_,eq,_,out⟩ := Grouping.result b.group (code p) f b.addresses b.unique addr
  have lookup := congrArg (fun xs => xs[i]?) eq
  simp only [List.getElem?_map,pos,Option.map_some] at lookup
  cases hit : (b.group rep)[i]? with
  | none => simp [hit] at lookup
  | some y =>
    refine ⟨y,?_,by simpa [hit] using lookup⟩
    simp [copies,out,hit]

theorem same (x : α) : code p x = code p (assign b f p x) := by
  unfold assign pick
  split
  · rfl
  · rename_i a i loc
    obtain ⟨y,hit,e⟩ := belongs b f p loc
    rw [hit]
    exact e

theorem untouched {x : α} (noneHere : b.locate x = none) :
    assign b f p x = x ∧ selected b f p x = false := by
  simp [assign,pick,selected,noneHere]

theorem active {x : α} (inQueue : x ∈ Grouping.representatives b.group (code p) f b.addresses) :
    selected b f p x = true := by
  obtain ⟨g,row,m⟩ := List.mem_flatten.mp inQueue
  obtain ⟨c,hc,rfl⟩ := List.mem_map.mp row
  have addr : c.rep ∈ b.addresses :=
    (Grouping.classification _ _ b.addresses).2.mem_iff.mp
      (List.mem_flatMap.mpr ⟨c,hc,Grouping.own c⟩)
  obtain ⟨i,hit⟩ := List.mem_iff_getElem?.mp m
  have found := (b.position _ _ _).mpr ⟨addr,hit⟩
  rw [selected,found]
  exact List.any_eq_true.mpr ⟨c,hc,beq_self_eq_true _⟩
#print axioms belongs
#print axioms same
#print axioms untouched
#print axioms active
end Optimizer.Sir.Execution.GroupCache

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

variable (c : Context α) (b : Batch α) (f : Grouping.Filters Nat) (p : Optimization.Program α)
variable [DecidableEq ExecutionUnit]

theorem representative {x : α} {a i : Nat} (loc : b.locate x = some (a,i)) :
    selected b f p (assign b f p x) = true := by
  obtain ⟨addr,_⟩ := (b.position x a i).mp loc
  obtain ⟨rep,_,_,contained,out⟩ := Grouping.result b.group (code p) f b.addresses b.unique addr
  obtain ⟨y,hit,_⟩ := belongs b f p loc
  rw [assign,pick,loc]
  simp only [hit,Option.getD_some]
  apply active
  apply contained
  exact List.mem_iff_getElem?.mpr ⟨i,by simpa [copies,out] using hit⟩

theorem schedule_rows {a : Nat} (h : a ∈ b.addresses) (result : α → β) :
    (b.group a).map (fun x => result (assign b f p x)) =
      Grouping.rows b.group (code p) f b.addresses result a := by
  obtain ⟨rep,_,eq,_,out⟩ := Grouping.result b.group (code p) f b.addresses b.unique h
  rw [out]
  apply List.ext_getElem
  · simpa using congrArg List.length eq
  intro i lhs rhs
  rw [List.getElem_map,List.getElem_map]
  have left : i < (b.group a).length := by simpa using lhs
  have right : i < (b.group rep).length := by simpa using rhs
  have loc := (b.position (b.group a)[i] a i).mpr ⟨h,List.getElem?_eq_getElem left⟩
  simp [assign,pick,loc,copies,out,List.getElem?_eq_getElem right]

def optimize (call : Builder.Invocation α four) :=
  let work := Focus.pipeline c [(selected b f p,call)] p
  redirect work (assign b f p)

theorem valid (call : Builder.Invocation α four) :
    Every c four p (optimize c b f p call) :=
  reuse c p _ _ (same b f p) (run _ _ _)

theorem inactive {x : α} (absent : b.locate x = none) (call : Builder.Invocation α four) :
    (optimize c b f p call).units x = p.units x := by
  obtain ⟨off,no⟩ := untouched b f p absent
  unfold optimize redirect
  simp only [off]
  apply Focus.unselected
  simp [no]
#print axioms representative
#print axioms schedule_rows
#print axioms valid
#print axioms inactive
end Optimizer.Sir.Execution.GroupCache

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

open Slots

theorem numbered {owner : Owner} {xs : List FiniteUnit} {i j : Nat} {x : Slot}
    (h : (number owner i xs)[j]? = some x) : x.owner = owner ∧ x.ordinal = i + j := by
  induction xs generalizing i j with
  | nil => simp [number] at h
  | cons u rest ih =>
    cases j with
    | zero =>
      simp only [number,List.getElem?_cons_zero,Option.some.injEq] at h
      subst x
      exact ⟨rfl,rfl⟩
    | succ j =>
      obtain ⟨same,eq⟩ := ih (i := i+1) (j := j) h
      exact ⟨same,by omega⟩

variable (s : Source)

def row (a : Nat) (e : Entry) := (s.indexed a e).getD []

theorem indices (a : Nat) (e : Entry) :
    (row s a e).map Subtype.val = number (.update a e) 0 ((s.get a e).getD []) := by
  unfold row Source.indexed
  split
  · rename_i hit
    rw [hit]
    rfl
  · rename_i hit
    simp [hit,Slots.attach,List.map_map,Function.comp_def]

theorem index (x : Slots.Id s) (a : Nat) (e : Entry) (i : Nat) :
    (row s a e)[i]? = some x ↔
    (number (.update a e) 0 ((s.get a e).getD []))[i]? = some x.val := by
  rw [← indices,List.getElem?_map]
  cases (row s a e)[i]? <;> simp [Subtype.ext_iff]

theorem present (x : Slots.Id s) {a : Nat} {e : Entry} (own : x.val.owner = .update a e) :
    x.val ∈ number (.update a e) 0 ((s.get a e).getD []) := by
  rcases List.mem_append.mp x.property with obs | rest
  · have eq := (Slots.lookup _ _ _ obs).1
    rw [own] at eq
    contradiction
  rcases List.mem_append.mp rest with evt | aux
  · obtain ⟨b,_,entries⟩ := List.mem_flatMap.mp evt
    obtain ⟨k,_,mem⟩ := List.mem_flatMap.mp entries
    have eq := (Slots.lookup _ _ _ mem).1
    rw [own] at eq
    cases eq
    exact mem
  rcases List.mem_append.mp aux with process | fn
  · have eq := (Slots.lookup _ _ _ process).1
    rw [own] at eq
    contradiction
  · have eq := (Slots.lookup _ _ _ fn).1
    rw [own] at eq
    contradiction

theorem position (x : Slots.Id s) (a i : Nat) (e : Entry) :
    (row s a e)[i]? = some x ↔ x.val.owner = .update a e ∧ x.val.ordinal = i := by
  rw [index]
  constructor
  · intro h
    simpa using numbered h
  · rintro ⟨h,ord⟩
    obtain ⟨j,get⟩ := List.mem_iff_getElem?.mp (present s x h)
    have same := (numbered get).2
    rw [show i = j by omega]
    exact get
#print axioms numbered
#print axioms indices
#print axioms index
#print axioms present
#print axioms position
end Optimizer.Sir.Execution.GroupCache

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

open Slots

theorem unique (xs : List Nat) : xs.eraseDups.Nodup := by
  cases xs with
  | nil => simp
  | cons x rest =>
    rw [List.eraseDups_cons,List.nodup_cons]
    exact ⟨by simp [List.mem_eraseDups],unique _⟩
termination_by xs.length
decreasing_by
  have short := List.length_filter_le (fun y => !(y == x)) rest
  simp only [List.length_cons]
  omega

variable (s : Source) (e : Entry)

def addresses := (s.event.keys.filter fun a => (s.get a e).isSome).eraseDups.mergeSort

theorem addr (a : Nat) :
    a ∈ addresses s e ↔ (s.get a e).isSome = true := by
  simp only [addresses,List.mem_mergeSort,List.mem_eraseDups,List.mem_filter]
  refine ⟨And.right,fun h => ⟨?_,h⟩⟩
  obtain ⟨_,hit⟩ := Option.isSome_iff_exists.mp h
  exact s.event.coverage hit

def locate (x : Slots.Id s) :=
  match x.val.owner with
  | .update a k =>
    if Sparse.tag k = Sparse.tag e then some (a,x.val.ordinal) else none
  | _ => none

theorem same_entry {x y : Entry} : Sparse.tag x = Sparse.tag y ↔ x = y := by
  cases x <;> cases y <;> simp [Sparse.tag]

theorem located (x : Slots.Id s) (a i : Nat) :
    locate s e x = some (a,i) ↔ a ∈ addresses s e ∧ (row s a e)[i]? = some x := by
  have covered (h : x.val.owner = .update a e) : a ∈ addresses s e := by
    rw [addr]
    have m := present s x h
    cases hit : s.get a e with
    | none => simp [hit,number] at m
    | some => rfl
  rw [position,← and_assoc,and_iff_right_of_imp covered]
  unfold locate
  cases h : x.val.owner <;> simp [same_entry]
  exact ⟨fun t => ⟨⟨t.2.1,t.1⟩,t.2.2⟩,fun t => ⟨t.1.2,t.1.1,t.2⟩⟩

def batch : Batch (Slots.Id s) where
  addresses := addresses s e
  unique := (List.mergeSort_perm _ _).nodup_iff.mpr (unique _)
  group := fun a => row s a e
  locate := locate s e
  position := located s e
#print axioms unique
#print axioms addr
#print axioms same_entry
#print axioms located
end Optimizer.Sir.Execution.GroupCache

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

open Dispatching

abbrev GroupPass (α : Type) := (α → Bool) × Optimization.Pass

def one (c : Context α) (four : Bool) (inGroup : α → Bool)
    (p : Optimization.Program α) (step : GroupPass α) :=
  Focus.pass c (fun x => inGroup x && step.1 x) four p step.2

theorem whole (c : Context α) (inGroup : α → Bool) (p : Optimization.Program α)
    (passes : List (GroupPass α)) :
    Every c four p (passes.foldl (one c four inGroup) p) := by
  induction passes generalizing p with
  | nil => exact unchanged c p
  | cons hd tl ih =>
    refine chain (q := one c four inGroup p hd) ?_ (ih _)
    intro roots
    have h := Focus.pass_sound (Slots.replay c roots) (fun x => inGroup x && hd.1 x) four p hd.2
    unfold Focus.pass at h
    rw [Slots.pass_eq] at h
    exact h

def entry : Kind → Entry
  | .transition => .transition
  | .fromInputs => .fromInputs
  | .sample => .sample
  | .publish => .publish

theorem tag (kind : Kind) : Sparse.tag (entry kind) = kind := by cases kind <;> rfl

structure Config (s : Slots.Source) (four : Bool) where
  main : Options s four
  filters : Kind → Manager → Optimization.Program (Slots.Id s) → Grouping.Filters Nat
  /-- Whole-event analysis can select primitive passes and addresses,
      including the empty list. It does not supply resulting code. -/
  complete : Kind → Bool → Bool → Optimization.Program (Slots.Id s) → List (GroupPass (Slots.Id s))

variable (s : Slots.Source) (i : Slots.Interface s) (cfg : Config s four)
variable [DecidableEq ExecutionUnit]

def step (p : Optimization.Program (Slots.Id s)) : Work → Optimization.Program (Slots.Id s)
  | .cached e b =>
    optimize (s.context i) (batch s (entry e)) (cfg.filters e b p) p
      (cfg.main.config b,cfg.main.flags,mode b)
  | .direct r b => Focus.pipeline (s.context i) [invoke s cfg.main r b] p
  | .complete e sink forward =>
    (cfg.complete e sink forward p).foldl
      (one (s.context i) four (Dispatching.select s (.event e))) p

theorem step_correct (p : Optimization.Program (Slots.Id s)) (w : Work) :
    Every (s.context i) four p (step s i cfg p w) := by
  cases w with
  | cached => exact valid _ _ _ _ _
  | direct => exact run _ _ _
  | complete => exact whole _ _ _ _

theorem schedule_correct (p : Optimization.Program (Slots.Id s)) (work : List Work) :
    Every (s.context i) four p (work.foldl (step s i cfg) p) := by
  induction work generalizing p with
  | nil => exact unchanged _ _
  | cons w ws ih => exact chain (step_correct s i cfg p w) (ih _)
#print axioms whole
#print axioms tag
#print axioms step_correct
#print axioms schedule_correct
end Optimizer.Sir.Execution.GroupCache

namespace Optimizer.Sir.Execution.GroupCache
open Optimization
variable {α β : Type} {four : Bool}

variable (s : Slots.Source) (i : Slots.Interface s) (cfg : Config s four)
variable [DecidableEq ExecutionUnit]

def output := (Dispatching.jobs s cfg.main).foldl (step s i cfg) s.original

theorem off (h : cfg.main.enabled = false) : output s i cfg = s.original := by
  simp [output,Dispatching.jobs,Projected.Sparse.sparse_disabled,h]

theorem all_roots (r : Roots (Slots.Id s)) :
    Builder.Preserves (Slots.replay (s.context i) r) four s.original (output s i cfg) :=
  schedule_correct _ _ _ _ _ _

theorem restored {V : Type} (view : List (Nat → Cell) → V) :
    Equivalent four ((s.context i).view view) (s.event.roots.map FiniteUnit.code)
      ((s.context i).program (output s i cfg).units) := by
  rw [← Slots.roots_eq s]
  exact (all_roots s i cfg s.roots).2 view

/-- Reclassify the current program before *each* cached invocation.
    Arbitrary counter values, shape and fingerprint collisions, alias
    multiplicity and scheduling choices do not change its observation.
    Whole-event work is parameterized by lists of typed primitives. -/
theorem all_inputs {V : Type} (l : Sparse.Layout) (ok : Sparse.EventOk l s.event.roots)
    (info : Slots.Interface (s.prepare l)) (options : Config (s.prepare l) four)
    (view : List (Nat → Cell) → V) (m : Memory) (inputs : List Input) :
    let r := s.prepare l
    let c := r.context info
    Sparse.before l four (c.view view) s.event.roots m inputs =
      observe four (c.view view) (c.program (output r info options).units) m inputs :=
  (Sparse.all_requests ok four _ m inputs).trans
    (restored (s.prepare l) info options view m inputs)
#print axioms off
#print axioms all_roots
#print axioms restored
#print axioms all_inputs
end Optimizer.Sir.Execution.GroupCache
