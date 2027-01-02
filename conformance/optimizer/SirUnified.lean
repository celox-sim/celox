import SirPendingEvent

namespace Optimizer.Sir.Execution.Unified
open Optimization GroupCache Projected.Unified
variable {α H : Type} {four : Bool}

variable (b : Batch α) (a : Nat)

def restrict (ha : a ∈ b.addresses) : Batch α where
  addresses := [a]
  unique := by simp
  group := b.group
  locate x := (b.locate x).filter fun pair => pair.1 == a
  position := by
    intro x k i
    simp only [Option.filter_eq_some_iff,b.position,List.mem_singleton,beq_iff_eq]
    exact ⟨fun h => ⟨h.2,h.1.2⟩,fun h => ⟨⟨h.1.symm ▸ ha,h.2⟩,h.1⟩⟩

def atUnit (x y : α) :=
  match b.locate x with
  | none => false
  | some k => b.locate y == some k

theorem unique {x y : α} (hit : atUnit b x y) : x = y := by
  unfold atUnit at hit
  split at hit
  · contradiction
  · rename_i k hx
    obtain ⟨a,n⟩ := k
    have left := ((b.position x a n).mp hx).2
    have right := ((b.position y a n).mp (beq_iff_eq.mp hit)).2
    exact Option.some.inj (left.symm.trans right)

theorem included {x : α} (ha : a ∈ b.addresses) (m : x ∈ b.group a) :
    atUnit b x x := by
  obtain ⟨i,hi⟩ := List.mem_iff_getElem?.mp m
  simp only [atUnit,(b.position x a i).mpr ⟨ha,hi⟩,beq_self_eq_true]

theorem absent (ha : a ∈ b.addresses) {x : α} (m : x ∉ b.group a) :
    (restrict b a ha).locate x = none := by
  cases hit : (restrict b a ha).locate x with
  | none => rfl
  | some k =>
    obtain ⟨t,n⟩ := k
    obtain ⟨addr,ix⟩ := ((restrict b a ha).position x t n).mp hit
    have ht : t = a := List.mem_singleton.mp addr
    subst t
    exact False.elim (m (List.mem_of_getElem? ix))
#print axioms unique
#print axioms included
#print axioms absent
end Optimizer.Sir.Execution.Unified

namespace Optimizer.Sir.Execution.Unified
open Optimization GroupCache Projected.Unified
variable {α H : Type} {four : Bool}

/-- Site selectors consume the same hazard snapshot and the current
    unit. They provide offsets, joins and choices, never output code.
    No soundness assumption on the selector is needed. -/
structure Sites (H : Type) where
  inspect : Scope → List FiniteUnit → H
  sink : H → FiniteUnit → List (Nat × Nat)
  forward : H → FiniteUnit → List (Publication.Range × Publication.Inline.Choice)

def actions (sites : Sites H) (h : H) (u : FiniteUnit) : Projected.Unified.Op → List Optimization.Pass
  | .sink => (sites.sink h u).map (fun t => .phase (.unit (.sinkCommit t.1 t.2)))
  | .forward => (sites.forward h u).map (fun t => .phase (.forward t.1 t.2))

variable (c : Context α) (b : Batch α) (sites : Sites H) (h : H) (op : Projected.Unified.Op) (four : Bool)

def applyUnit (p : Optimization.Program α) (x : α) :=
  Focus.passes c (atUnit b x) four (actions sites h (p.units x) op) p

def driver (xs : List α) (p : Optimization.Program α) :=
  xs.foldl (applyUnit c b sites h op four) p

theorem visit (x : α) (p : Optimization.Program α) :
    Every c four p (applyUnit c b sites h op four p x) := by
  intro roots
  have sound := Focus.passes_sound (Slots.replay c roots) (atUnit b x) four
    (actions sites h (p.units x) op) p
  have eq : Focus.pass (Slots.replay c roots) (atUnit b x) four =
      Focus.pass c (atUnit b x) four := by
    funext q f
    unfold Focus.pass
    rw [Slots.pass_eq]
  unfold Focus.passes at sound
  rw [eq] at sound
  exact sound

theorem loop (xs : List α) (p : Optimization.Program α) :
    Every c four p (driver c b sites h op four xs p) := by
  induction xs generalizing p with
  | nil => exact unchanged c p
  | cons x xs ih => exact chain (visit c b sites h op four x p) (ih _)

theorem skip (xs : List α) (x : α) (out : x ∉ xs) (p : Optimization.Program α) :
    (driver c b sites h op four xs p).units x = p.units x := by
  induction xs generalizing p with
  | nil => rfl
  | cons y ys ih =>
    have off : atUnit b y x = false := Bool.eq_false_iff.mpr fun t =>
      out (List.mem_cons.mpr (.inl (unique b t).symm))
    exact (ih (fun m => out (List.mem_cons_of_mem y m)) _).trans
      (Focus.passes_off c _ x off four _ p)
#print axioms visit
#print axioms loop
#print axioms skip
end Optimizer.Sir.Execution.Unified

namespace Optimizer.Sir.Execution.Unified
open Optimization GroupCache Projected.Unified
variable {α H : Type} {four : Bool}

variable (c : Context α) (b : Batch α) (sites : Sites H) (l : Pending.Layout)
variable (four sink forward : Bool) (a : Nat) (ha : a ∈ b.addresses)

def prepare (ha : a ∈ b.addresses) (p : Optimization.Program α) :=
  if schedule sink forward then Pending.event l (restrict b a ha) four p else p

def enabled (flag : Bool) (op : Projected.Unified.Op) (h : H) (p : Optimization.Program α) :=
  if flag then driver c b sites h op four (b.group a) p else p

def address (ha : a ∈ b.addresses) (p : Optimization.Program α) :=
  if (!sink && !forward) || (b.group a).isEmpty then p else
    let q := prepare b l four sink forward a ha p
    let hazards := sites.inspect (analyze (b.group a).length) (Pending.group b q a)
    let r := enabled c b sites four a (first sink forward) before hazards q
    enabled c b sites four a (second sink forward) afterPass hazards r

theorem prepared (p : Optimization.Program α) (ha : a ∈ b.addresses) :
    Every c four p (prepare b l four sink forward a ha p) := by
  unfold prepare
  split
  · exact Pending.sound _ _ _ _ _
  · exact unchanged _ _

theorem ran (flag : Bool) (op : Projected.Unified.Op) (h : H) (p : Optimization.Program α) :
    Every c four p (enabled c b sites four a flag op h p) := by
  unfold enabled
  split
  · exact loop _ _ _ _ _ _ _ _
  · exact unchanged _ _

theorem address_ok (ha : a ∈ b.addresses) (p : Optimization.Program α) :
    Every c four p (address c b sites l four sink forward a ha p) := by
  unfold address
  split
  · exact unchanged _ _
  · exact chain (prepared c b l four sink forward a p ha)
      (chain (ran _ _ _ _ _ _ _ _ _) (ran _ _ _ _ _ _ _ _ _))

theorem away {x : α} (out : x ∉ b.group a) (ha : a ∈ b.addresses) (p : Optimization.Program α) :
    (address c b sites l four sink forward a ha p).units x = p.units x := by
  have keep (flag op h q) : (enabled c b sites four a flag op h q).units x = q.units x := by
    unfold enabled
    split
    · exact skip _ _ _ _ _ _ _ _ out _
    · rfl
  unfold address
  split
  · rfl
  · simp only [keep]
    unfold prepare
    split
    · exact Pending.outside _ _ _ _ _ (absent b a ha out)
    · rfl

theorem disabled (ha : a ∈ b.addresses) (p : Optimization.Program α) :
    address c b sites l four false false a ha p = p := by simp [address]

theorem empty (ha : a ∈ b.addresses) (p : Optimization.Program α) (e : b.group a = []) :
    address c b sites l four sink forward a ha p = p := by simp [address,e]
#print axioms prepared
#print axioms ran
#print axioms address_ok
#print axioms away
#print axioms disabled
#print axioms empty
end Optimizer.Sir.Execution.Unified

namespace Optimizer.Sir.Execution.Unified
open Optimization GroupCache Projected.Unified
variable {α H : Type} {four : Bool}

variable (c : Context α) (b : Batch α) (sites : Sites H) (l : Pending.Layout)
variable (four sink forward : Bool)

theorem order (a : Nat) (ha : a ∈ b.addresses) (p : Optimization.Program α)
    (active : sink || forward) (present : b.group a ≠ []) :
    address c b sites l four sink forward a ha p =
      let q := if forward then Pending.event l (restrict b a ha) four p else p
      let scope := if (b.group a).length = 1 then Scope.single else Scope.merged
      let h := sites.inspect scope (Pending.group b q a)
      let r := if sink then driver c b sites h .sink four (b.group a) q else q
      if forward then driver c b sites h .forward four (b.group a) r else r := by
  have gate : ((!sink && !forward) || (b.group a).isEmpty) = false := by
    have ne : (b.group a).isEmpty = false := List.isEmpty_eq_false_iff.mpr present
    cases sink <;> cases forward <;> simp_all
  simp only [address,gate,Bool.false_eq_true,↓reduceIte,prepare,enabled,unified_pending,
    unified_count,unified_sink,unified_inline,unified_first,unified_last]

def next (p : Optimization.Program α) (a : {a // a ∈ b.addresses}) :=
  address c b sites l four sink forward a.val a.property p

def run (p : Optimization.Program α) :=
  b.addresses.attach.foldl (next c b sites l four sink forward) p

theorem correct (p : Optimization.Program α) :
    Every c four p (run c b sites l four sink forward p) := by
  unfold run
  induction b.addresses.attach generalizing p with
  | nil => exact unchanged _ _
  | cons a xs ih =>
    exact chain (address_ok c b sites l four sink forward a.val a.property p) (ih _)

theorem elsewhere (p : Optimization.Program α) (x : α) (off : b.locate x = none) :
    (run c b sites l four sink forward p).units x = p.units x := by
  have out (a : {a // a ∈ b.addresses}) : x ∉ b.group a.val := by
    intro mem
    have h := included b _ a.property mem
    simp [atUnit,off] at h
  unfold run
  induction b.addresses.attach generalizing p with
  | nil => rfl
  | cons a xs ih =>
    exact (ih _).trans (away c b sites l four sink forward a.val (out a) a.property p)
#print axioms order
#print axioms correct
#print axioms elsewhere
end Optimizer.Sir.Execution.Unified

namespace Optimizer.Sir.Execution.Unified
open Optimization GroupCache Projected.Unified
variable {α H : Type} {four : Bool}

open Dispatching

structure Options (s : Slots.Source) (four : Bool) (H : Type) where
  main : Dispatching.Options s four
  filters : Kind → Manager → Optimization.Program (Slots.Id s) → Grouping.Filters Nat
  layout : Pending.Layout
  sites : Sites H

variable (s : Slots.Source) (i : Slots.Interface s) (opts : Options s four H)
variable [DecidableEq ExecutionUnit]

def executeJob (p : Optimization.Program (Slots.Id s)) : Work → Optimization.Program (Slots.Id s)
  | .cached e m =>
    GroupCache.optimize (s.context i) (GroupCache.batch s (GroupCache.entry e)) (opts.filters e m p) p
      (opts.main.config m,opts.main.flags,mode m)
  | .direct r m => Focus.pipeline (s.context i) [invoke s opts.main r m] p
  | .complete e sink forward =>
    run (s.context i) (GroupCache.batch s (GroupCache.entry e)) opts.sites opts.layout four sink forward p

theorem job_ok (p : Optimization.Program (Slots.Id s)) (w : Work) :
    Every (s.context i) four p (executeJob s i opts p w) := by
  cases w with
  | cached => exact GroupCache.valid _ _ _ _ _
  | direct => exact GroupCache.run _ _ _
  | complete => exact correct _ _ _ _ _ _ _ _

theorem compose (p : Optimization.Program (Slots.Id s)) (jobs : List Work) :
    Every (s.context i) four p (jobs.foldl (executeJob s i opts) p) := by
  induction jobs generalizing p with
  | nil => exact unchanged _ _
  | cons w ws ih => exact chain (job_ok s i opts p w) (ih _)

def result := (jobs s opts.main).foldl (executeJob s i opts) s.original

theorem required_only (off : opts.main.enabled = false) : result s i opts = s.original := by
  simp [result,jobs,Projected.Sparse.sparse_disabled,off]

theorem any_roots : Every (s.context i) four s.original (result s i opts) :=
  compose _ _ _ _ _

theorem restored {V : Type} (view : List (Nat → Cell) → V) :
    Equivalent four ((s.context i).view view) (s.event.roots.map FiniteUnit.code)
      ((s.context i).program (result s i opts).units) := by
  rw [← Slots.roots_eq s]
  exact (any_roots s i opts s.roots).2 view

/-- Compose required sparse canonicalization with the dispatched main
    pipeline. Both complete-event passes use the same hazard inventory.
    Site lists and cache filters may depend on the current program. -/
theorem all_inputs {V : Type} (l : Sparse.Layout) (ok : Sparse.EventOk l s.event.roots)
    (info : Slots.Interface (s.prepare l)) (config : Options (s.prepare l) four H)
    (view : List (Nat → Cell) → V) (m : Memory) (inputs : List Input) :
    let r := s.prepare l
    let c := r.context info
    Sparse.before l four (c.view view) s.event.roots m inputs =
      observe four (c.view view) (c.program (result r info config).units) m inputs :=
  (Sparse.all_requests ok four _ m inputs).trans
    (restored (s.prepare l) info config view m inputs)
#print axioms job_ok
#print axioms compose
#print axioms required_only
#print axioms any_roots
#print axioms restored
#print axioms all_inputs
end Optimizer.Sir.Execution.Unified
