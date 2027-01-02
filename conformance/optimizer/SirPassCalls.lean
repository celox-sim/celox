import SirLateLanes

namespace Optimizer.Sir.Execution.Postprocess.Calls
open Projected.CallGate Projected.SirBuilder
variable {α : Type} {four : Bool}

abbrev Member := Projected.CallGate.Pass

/-- Recover the Rust receiver. Both if-conversion modes call the same
    method. The post-GVN cleanup has its own implementation. -/
def receiver : Task → Member
  | .forward => .StoreLoadForwarding
  | .partialForward => .PartialForward
  | .control => .ControlFlowSimplify
  | .gvn => .Gvn
  | .parity => .XorChainFolding
  | .hoist => .HoistCommonBranchLoads
  | .extract => .BitExtractPeephole
  | .splitCommits => .SplitWideCommits
  | .sinkRegion => .GuardedRegionSinking
  | .branchify => .BranchifyMux
  | .loopIdiom => .LoopIdiom
  | .deadWorking => .EliminateDeadWorkingStores
  | .schedule => .Reschedule
  | .sinkCommit => .CommitSinking
  | .indexed => .IndexedStoreRecovery
  | .arrayAny => .MaskedArrayAny
  | .circular => .CircularPriority
  | .concat => .ConcatFolding
  | .blocks _ => .OptimizeBlocks
  | .coalesce => .CoalesceStores
  | .vectorize => .VectorizeConcat
  | .dispatch => .SparseCaseDispatch
  | .splitStores => .SplitCoalescedStores
  | .diamond | .guarded => .IfConversion
  | .cleanup => .PostGvnCfgCleanup
  | .dead => .DeadCodeElimination

def late : Step → Member
  | .loop => .LoopIdiom
  | .scatter => .PackedScatterStore
  | .indexed => .IndexedStoreRecovery
  | .sink | .repair => .GuardedRegionSinking
  | .dispatch => .SparseCaseDispatch
  | .branch => .BranchifyMux
  | .compress => .PhiOutcomeCompression
  | .gvn => .Gvn
  | .simplify => .ControlFlowSimplify

theorem supports (p : Member) : handles p = true := by cases p <;> rfl

theorem same_guard (support calls : Bool) :
    manager support calls = single support calls := by cases support <;> cases calls <;> rfl

theorem honor (p : Member) (calls : Bool) :
    manager (handles p) calls = true ∧ single (handles p) calls = true := by
  rw [supports,same_guard]
  exact ⟨rfl,rfl⟩

theorem late_gate (x : Step) (support calls : Bool) :
    allowed x support calls = single support calls := call_check x support calls

theorem call_support (x : Step) (calls : Bool) :
    allowed x (handles (late x)) calls = true := by
  rw [late_gate]
  exact (honor _ _).2

theorem coverage (x : Member) : (∃ t, receiver t = x) ∨ (∃ v, late v = x) := by
  let tasks : List Task :=
    [.forward,.partialForward,.control,.gvn,.parity,.hoist,.extract,.splitCommits,
     .sinkRegion,.branchify,.loopIdiom,.deadWorking,.schedule,.sinkCommit,.indexed,
     .arrayAny,.circular,.concat,.blocks false,.coalesce,.vectorize,.dispatch,.splitStores,
     .diamond,.cleanup,.guarded,.dead]
  have m : x ∈ tasks.map receiver ++ order.map late := by cases x <;> decide
  rcases List.mem_append.mp m with left|right
  · obtain ⟨t,_,h⟩ := List.mem_map.mp left
    exact .inl ⟨t,h⟩
  · obtain ⟨v,_,h⟩ := List.mem_map.mp right
    exact .inr ⟨v,h⟩
#print axioms supports
#print axioms same_guard
#print axioms honor
#print axioms late_gate
#print axioms call_support
#print axioms coverage
end Optimizer.Sir.Execution.Postprocess.Calls

namespace Optimizer.Sir.Execution.Postprocess.Calls
open Projected.CallGate Projected.SirBuilder
variable {α : Type} {four : Bool}

open Optimization

def filter (calls : Bool) (tasks : List Task) :=
  tasks.filter fun t => manager (handles (receiver t)) calls

theorem unfiltered (calls : Bool) (tasks : List Task) : filter calls tasks = tasks := by
  apply List.filter_eq_self.mpr
  intro t _
  exact (honor _ _).1

def enter (calls : Bool) : Builder.Entry → Bool
  | .function => function
  | _ => calls

theorem force_function (calls : Bool) : enter calls .function = true := by rfl

def run (c : Context α) (o : Builder.Options α four) (calls : Bool)
    (on : Projected.SirBuilder.Enabled) (e : Builder.Entry) (p : Optimization.Program α) :=
  let actual := filter (enter calls e) (Builder.tasks on e)
  Builder.run c (actual.flatMap (Builder.expand c o)) p

theorem all_inputs (c : Context α) (o : Builder.Options α four) (calls : Bool)
    (on : Projected.SirBuilder.Enabled) (e : Builder.Entry) (p : Optimization.Program α) :
    Builder.Preserves c four p (run c o calls on e p) := by
  rw [run,unfiltered]
  exact Builder.all_inputs _ _ _ _ _

def control (calls : FiniteUnit → Bool)
    (expand : Step → α → Nat → List (Builder.Op α four)) : Controller α four :=
  ⟨fun x => handles (late x),calls,expand⟩

theorem admitted (calls : FiniteUnit → Bool) (expand : Step → α → Nat → List (Builder.Op α four))
    (v : Visit α) (p : Optimization.Program α) :
    admits (control calls expand) v p = true := call_support _ _

theorem dispatch [DecidableEq α] (c : Context α) (calls : FiniteUnit → Bool)
    (expand : Step → α → Nat → List (Builder.Op α four)) (v : Visit α)
    (marks : α → Nat) (p : Optimization.Program α) :
    visit c (control calls expand) marks p v =
      Focus.run c (fun a => decide (a = v.owner)) (expand v.step v.owner (marks v.owner)) p := by
  rw [visit,if_pos (admitted ..)]
  rfl
#print axioms unfiltered
#print axioms force_function
#print axioms all_inputs
#print axioms admitted
#print axioms dispatch
end Optimizer.Sir.Execution.Postprocess.Calls
