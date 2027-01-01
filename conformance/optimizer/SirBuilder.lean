import SirArrayScan
import SirBlockCache
import SirCircularRun
import SirCofactorPlan
import SirCount
import SirDispatch
import SirFan
import SirIndexed
import SirSplitStores

/- Programs enter the optimizer through several different Rust builders.
   A projected task expands to stages of the current typed program or to
   unit-local actions. Each new layout refers to that stage's input. -/
namespace Optimizer.Sir.Execution.Builder
open Optimization
variable {α : Type} {four : Bool}

inductive Op (α : Type) (four : Bool) where
  | expandRegion (edit : Expansion.Action α four)
  | reconstruct (edit : Reconstruction.Action α four)
  | localSteps (steps : List (Process.Action α four))
  | typed (make : ∀ p : Optimization.Program α, Optimization.Stage four p)

abbrev Gen (α : Type) (four : Bool) :=
  (p : Optimization.Program α) → (∀ a, (p.units a).keys.Nodup) → Optimization.Stage four p

def guarded (c : Context α) (f : Gen α four) : Op α four :=
  .typed fun p =>
    if h : c.ids.all (fun a => decide (p.units a).keys.Nodup) then
      f p (fun a => of_decide_eq_true (List.all_eq_true.mp h a (c.complete a)))
    else .passes []

def family (p : Optimization.Program α) : Process.Family α := fun a => ⟨p.units a,p.valid a⟩

def wrap (q : Process.Family α) : Optimization.Program α := ⟨fun a => (q a).val, fun a => (q a).property⟩

def step (c : Context α) (p : Optimization.Program α) : Op α four → Optimization.Program α
  | .expandRegion edit => wrap (Expansion.run (family p) edit)
  | .reconstruct edit => wrap (Reconstruction.run (family p) edit)
  | .localSteps xs => wrap (Process.execute xs (family p))
  | .typed make => c.applyStage p (make p)

def run (c : Context α) (xs : List (Op α four)) (p : Optimization.Program α) :=
  xs.foldl (step c) p

def Preserves (c : Context α) (four : Bool) (p q : Optimization.Program α) :=
  (∀ a, signature (p.units a).code = signature (q.units a).code ∧ SSA.Valid (q.units a)) ∧
  ∀ {Result : Type} (view : List (Nat → Cell) → Result),
    Equivalent four (c.view view) (c.program p.units) (c.program q.units)

theorem Preserves.trans {c : Context α} {p q t : Optimization.Program α} (h : Preserves c four p q)
    (g : Preserves c four q t) : Preserves c four p t := by
  refine ⟨fun a => ⟨(h.1 a).1.trans (g.1 a).1,t.valid a⟩,?_⟩
  intro _ view m req
  exact (h.2 view m req).trans (g.2 view m req)

theorem step_correct (c : Context α) (p : Optimization.Program α) (op : Op α four) :
    Preserves c four p (step c p op) := by
  cases op with
  | typed make =>
    exact ⟨fun a => ⟨c.stage_signature (make p) a,(c.applyStage p (make p)).valid a⟩,
      fun {_} view => c.stage_sound (make p) view⟩
  | expandRegion edit =>
    exact ⟨fun a => ⟨Expansion.signature_eq (family p) edit a,
      (Expansion.run (family p) edit a).property⟩,
      fun {_} view => Expansion.all_inputs (family p) edit c.roots (c.view view)⟩
  | reconstruct edit =>
    exact ⟨fun a => ⟨Reconstruction.signature_eq (family p) edit a,
      (Reconstruction.run (family p) edit a).property⟩,
      fun {_} view => Reconstruction.all_inputs (family p) edit c.roots (c.view view)⟩
  | localSteps xs =>
    have ok := Process.preserves xs (family p) c.roots (fun m => m)
    exact ⟨fun a => ⟨ok.1 a,(Process.execute xs (family p) a).property⟩,
      fun {_} view => (Process.preserves xs (family p) c.roots (c.view view)).2⟩

theorem all_stages (c : Context α) (xs : List (Op α four)) (p : Optimization.Program α) :
    Preserves c four p (run c xs p) := by
  induction xs generalizing p with
  | nil => exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩
  | cons op xs ih => exact (step_correct c p op).trans (ih _)

#print axioms Preserves.trans
#print axioms step_correct
#print axioms all_stages
end Optimizer.Sir.Execution.Builder

namespace Optimizer.Sir.Execution.Builder
open Optimization Projected.SirBuilder
variable {α : Type} {four : Bool}

abbrev Selection (α : Type) :=
  α → (u : ExecutionUnit) → Nat → Instruction u.width → Bool

abbrev SinkSite (α : Type) := α → FiniteUnit → Option (Nat × Nat)

/-- Inputs to the modeled analyses and matchers. These can restrict which
    optimization opportunities to take, including leaving a site alone.
    They cannot supply a replacement program or a semantic premise. -/
structure Options (α : Type) (four : Bool) where
  rounds : Bool → List (Process.Round α four)
  layout : α → ∀ u, Typed.Layout u four
  mark : α → Nat → Bool
  limit : Nat
  permit : α → FiniteUnit → Forwarding.Allow
  parity : Selection α
  extract : Selection α
  hoist : α → Hoist.Policy
  diamond : Bool → α → Diamond.Policy four
  branchify : α → Branchify.Policy four
  concat : Bool → α → Packing.Policy four
  blocks : BlockCache.Options α
  commits : SplitCommit.Plan
  split : α → FiniteUnit → SplitStore.Plan
  indexed : List (IndexedStore.Policy α)
  region : List (Cofactor.Policy α four)
  array : List (ArraySearch.Policy α)
  circular : List (Circular.Policy α)
  count : List (Count.Policy α)
  dispatch : List (Dispatch.Policy α)
  sinking : List (SinkSite α)
  working : Working.Config
  inflight : Nat

def sink (site : SinkSite α) : Process.Action α four := fun a u =>
  match site a u.val with
  | some (join,index) => Process.phase (.sinkCommit join index) u
  | none => Process.keep u

def localRule (rule : Sir.Pass) (select : Selection α) : Op α four :=
  .localSteps [fun a => Process.phase (.localRule ⟨rule,select a⟩)]

def control (o : Options α four) (post : Bool) : Op α four :=
  .localSteps (Process.control post (o.rounds post) (fun _ => true) false)

/-- The match is exhaustive over the Rust task vocabulary. A new task
    needs an implementation here before the model can type check. -/
def expand (c : Context α) (o : Options α four) : Task → List (Op α four)
  | .forward => [.localSteps [
      fun a u => Process.phase (.storeForward o.limit (o.permit a u.val)) u, fun _ => Process.copies]]
  | .partialForward => [.localSteps [fun _ => Process.phase (.partialForward o.limit)]]
  | .control => [control o false]
  | .cleanup => [control o true]
  | .gvn => [.typed fun p => .gvn (fun a => o.layout a (p.units a)) o.mark]
  | .parity => [localRule .parity o.parity]
  | .hoist => [.typed fun _ => .hoist o.hoist]
  | .extract => [localRule .extract o.extract]
  | .splitCommits => [.localSteps [fun _ => Process.phase (.splitWideCommits o.commits)]]
  | .splitStores => [.localSteps [
      fun a u => SplitStore.action (o.split a u.val) u (o.layout a u.val)]]
  | .branchify => [guarded c fun _ keys => .branchifyLocal keys o.branchify]
  | .deadWorking => [.typed fun _ => .passes [.phase (.workingStores o.working)]]
  | .schedule => [.localSteps [fun _ => Process.phase (.reschedule o.inflight)]]
  | .sinkCommit => [.localSteps (o.sinking.map sink)]
  | .concat => [
      .typed fun p => .foldConcat (fun a => o.layout a (p.units a)) .inner,
      guarded c fun _ keys => .mergeConcat keys (o.concat false)]
  | .blocks skip => [.localSteps (BlockCache.stages o.blocks skip)]
  | .coalesce => [.localSteps [
      fun a u => Process.phase (.coalesceStores (o.blocks.stores a u.val)) u]]
  | .vectorize => [
      guarded c fun _ keys => .mergeConcat keys (o.concat true),
      .typed fun p => .foldConcat (fun a => o.layout a (p.units a)) .privateFields]
  | .diamond => [guarded c fun _ keys => .diamonds keys (o.diamond false)]
  | .guarded => [guarded c fun _ keys => .diamonds keys (o.diamond true)]
  | .indexed => [.localSteps (o.indexed.map IndexedStore.action)]
  | .dead => [.localSteps [fun _ => Process.clean]]
  | .sinkRegion => (o.region.map fun f => .expandRegion (Cofactor.action f))
  | .dispatch => ((o.dispatch.map fun f => Op.expandRegion (Dispatch.action f)) ++
      [.localSteps [fun _ => Process.clean]])
  | .loopIdiom => [.localSteps (o.count.map Count.action)]
  | .arrayAny => (o.array.map fun f => Op.expandRegion (ArraySearch.action f))
  | .circular => o.circular.map fun f => .reconstruct (Circular.action f)

#print axioms expand
end Optimizer.Sir.Execution.Builder

namespace Optimizer.Sir.Execution.Builder
open Projected Projected.SirBuilder

inductive Entry where
  | function
  | applyOnly
  | evalOnly
  | fusedFF
  | fusedPost
  | fusedCombFF
  | fusedLate
  | combinational
  | process

def processTask : ProcessPass → Task
  | .control => .control
  | .dead => .dead

def tasks (on : Enabled) : Entry → List Task
  | .function => function on
  | .applyOnly => apply_only on
  | .evalOnly => eval_only on
  | .fusedFF => fused_ff on
  | .fusedPost => fused_ff_post on
  | .fusedCombFF => fused_comb_ff on
  | .fusedLate => fused_comb_ff_late on
  | .combinational => combinational on
  | .process => (processPasses (on .control) (on .gvn)).map processTask

#print axioms tasks
end Optimizer.Sir.Execution.Builder

namespace Optimizer.Sir.Execution.Builder
open Optimization Projected.SirBuilder
variable {α : Type} {four : Bool}

def optimize (c : Context α) (o : Options α four) (on : Enabled) (e : Entry)
    (p : Optimization.Program α) :=
  run c ((tasks on e).flatMap (expand c o)) p

/-- Every builder, including the fully enabled combinational pipeline.
    The options supply analysis results and structurally typed sites.
    No assumption of semantic correctness is made about the choices. -/
theorem all_inputs (c : Context α) (o : Options α four) (on : Enabled) (e : Entry)
    (p : Optimization.Program α) :
    (∀ a, signature (p.units a).code = signature ((optimize c o on e p).units a).code ∧
      SSA.Valid ((optimize c o on e p).units a)) ∧
    ∀ {V : Type} (view : List (Nat → Cell) → V),
      Equivalent four (c.view view) (c.program p.units)
        (c.program (optimize c o on e p).units) :=
  all_stages _ _ _

/-- The schedule can change options before every invocation. -/
abbrev Invocation (α : Type) (four : Bool) := Options α four × Enabled × Entry

def pipeline (c : Context α) : List (Invocation α four) →
    Optimization.Program α → Optimization.Program α
  | [], p => p
  | (o,f,e) :: more, p => pipeline c more (optimize c o f e p)

theorem arbitrary (c : Context α) (calls : List (Invocation α four))
    (p : Optimization.Program α) : Preserves c four p (pipeline c calls p) := by
  induction calls generalizing p with
  | nil => exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩
  | cons call rest ih =>
    obtain ⟨o,f,e⟩ := call
    exact Preserves.trans (all_inputs c o f e p) (ih _)

#print axioms all_inputs
#print axioms arbitrary
end Optimizer.Sir.Execution.Builder

namespace Optimizer.Sir.Execution.Builder.Examples
open SSA Dce Optimization Projected.SirBuilder

/-- One concrete set of matchers, including a control round and a
    declaration-aware forwarding decision. -/
def options (four : Bool) : Builder.Options Unit four where
  rounds := fun _ => [Process.Round.basic (fun _ => ⟨false,false,false⟩) (fun _ _ => false)]
  layout := fun _ u => Typed.Layout.basic u four (fun _ => false)
  mark := fun _ _ => true
  limit := 2^64-1
  permit := fun _ u d x => u.code.signed d == u.code.signed x
  parity := fun _ _ _ _ => true
  extract := fun _ _ _ _ => true
  hoist := fun _ => ⟨fun _ => false,fun _ _ => 99⟩
  diamond := fun _ _ s => Diamond.Scan.general (Plane.analyze s.unit four)
  branchify := fun _ _ _ => none
  concat := fun _ _ _ _ _ => none
  blocks := ⟨fun _ _ _ _ => [],fun _ _ _ _ _ => [],
    fun _ _ => ⟨fun _ _ => true,fun _ _ => true,fun _ => true⟩⟩
  commits := ⟨64,fun _ _ _ _ _ _ => none⟩
  split := fun _ _ => ⟨⟨2^64-1,128⟩,fun _ _ => 0,fun _ r => r⟩
  indexed := []
  region := []
  array := []
  circular := []
  count := []
  dispatch := []
  sinking := []
  working := ⟨fun _ => false,2^64-1,true⟩
  inflight := 8

private def context : Context Unit where
  ids := [()]
  complete := by simp
  roots := ⟨[()],fun _ _ => some [()]⟩
  comb := fun _ => false
  exposed := [2]

private def source : FiniteUnit where
  code := ⟨fun _ => 1,fun _ => false,0,fun i =>
    if i = 0 then some ⟨[0],[.store 2 0 1 0 (by decide),.load 1 2 0,.runtimeEvent 42 [1]],.ret⟩
    else none⟩
  keys := [0]
  covers := by intro i b h; dsimp only at h; split at h <;> simp_all
  valid := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps k h e m
    simp only [layout] at h
    split at h <;> simp at h
    obtain ⟨_,rfl⟩ := h
    contradiction

private def input : Optimization.Program Unit :=
  ⟨fun _ => source,fun _ => check_iff.mp (show check source by decide)⟩

private def loads : Enabled := fun f => decide (f = .blocks)

private def observed (four : Bool) :=
  let p := Builder.optimize context (options four) loads .function input
  (instructions (p.units ())).map (fun i => (info i).uses)

theorem applied : observed true = [[0],[0]] := by decide
theorem retained : observed false = [[0],[],[1]] := by decide

theorem enabled (o : Builder.Options Unit four) (p : Optimization.Program Unit) :
    Preserves context four p
      (Builder.optimize context o (fun _ => true) .combinational p) :=
  all_inputs context o _ _ _

theorem replay (on : Enabled) (four : Bool) :
    Preserves context four input (Builder.optimize context (options four) on .function input) :=
  all_inputs _ _ _ _ _

#print axioms applied
#print axioms retained
#print axioms enabled
#print axioms replay
end Optimizer.Sir.Execution.Builder.Examples
