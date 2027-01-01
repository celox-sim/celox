import MirBranchPipeline
import MirVisitor

/- An observable x86 instruction can have both a definition and uses.
   The guard determines which scalar fields are present before the
   visitor and the emitter choose an operand. -/
namespace Optimizer.Mir.Publication
open MirDce TargetPass
variable {E : Type}

inductive Predicate where
  | compare (lhs rhs : Reg)
  | compareImm (lhs : Reg)
  | bitTest (lhs : Reg)
  | testImm (lhs : Reg)
  | memory
  | range

inductive Condition where
  | scalar (value : Reg)
  | folded (predicate : Predicate)

def Condition.inputs : Condition → List Reg
  | .scalar r => [r]
  | .folded (.compare x y) => [x,y]
  | .folded (.compareImm x) | .folded (.bitTest x) | .folded (.testImm x) => [x]
  | .folded .memory | .folded .range => []

def Condition.label : Condition → String
  | .scalar _ => "BranchlessFlagPublishCondition"
  | .folded (.compare ..) => "BranchlessFlagPublishCompare"
  | .folded (.compareImm ..) => "BranchlessFlagPublishCompareImm"
  | .folded (.bitTest ..) => "BranchlessFlagPublishBitTest"
  | .folded (.testImm ..) => "BranchlessFlagPublishTestImm"
  | .folded .memory => "BranchlessFlagPublishMemoryNonZero"
  | .folded .range => "BranchlessFlagPublishMemoryRangeNonZero"

def registerFirst (c : Option Reg) (p : Option Predicate) :=
  (c.map Condition.scalar).or (p.map Condition.folded)

def predicateFirst (c : Option Reg) (p : Option Predicate) :=
  (p.map Condition.folded).or (c.map Condition.scalar)

theorem agree (c : Option Reg) (p : Option Predicate) :
    Projected.rejectFlagCondition c.isSome p.isSome = false ↔
      ∃ k, registerFirst c p = some k ∧ predicateFirst c p = some k := by
  cases c <;> cases p <;>
    simp [registerFirst, predicateFirst, Projected.flag_condition, Option.or]

/-- The effect function may read or change either memory domain and emit
    events. It receives the scalar values in visitation order, including
    repeated operands. No assumption about the scratch result is needed. -/
abbrev Action (E : Type) := E → List Word → E × Word

def lower (k : Condition) (scratch : Reg) (act : Action E) : Option (Op E) :=
  let fields : Visitor.Fields := fun i => (k.inputs ++ [scratch])[i]?.getD 0
  (Projected.operands.lookup k.label).map fun layout =>
    .effect (layout.dest fields) (layout.uses fields) act

theorem lower_fields (k : Condition) (scratch : Reg) (act : Action E) :
    lower k scratch act = some (.effect (some scratch) k.inputs act) := by
  cases k with
  | scalar => rfl
  | folded p => cases p <;> rfl

/-- Both phi policies retain the publication, even if no use of scratch
    exists. The worklist includes each register read by the condition. -/
theorem retained (k : Condition) (scratch : Reg) (act : Action E) (i : Op E)
    (hit : lower k scratch act = some i) (p : MirDce.Program E) (mem : i ∈ p.flatten)
    (remove : Bool) {bits : Bitmap.Bits} (done : Marks remove p bits) :
    i ∈ (x86Sweep remove bits p).flatten ∧
    (∀ r ∈ k.inputs, bits r = true) ∧
    ∀ pc : E → Nat, trace pc (x86Sweep remove bits p) = trace pc p := by
  rw [lower_fields] at hit
  cases hit
  rw [x86_sweep remove p done]
  refine ⟨?_, ?_, fun pc => worklist_sound remove pc p⟩
  · obtain ⟨b, hb, hi⟩ := List.mem_flatten.mp mem
    exact List.mem_flatten.mpr ⟨_, List.mem_map_of_mem hb, List.mem_filter.mpr ⟨hi, rfl⟩⟩
  · intro r hr
    have eq : bits = (live remove p.flatten).contains :=
      Bitmap.Drains.unique done (Bitmap.terminates _ _)
    rw [eq]
    exact List.contains_iff_mem.mpr ((live_spec remove p.flatten).2 _ mem rfl _ hr)

#print axioms agree
#print axioms lower_fields
#print axioms retained
end Optimizer.Mir.Publication
