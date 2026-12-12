import MirIdentity
import MirDce

namespace Optimizer.Mir
open MirDce

variable {E : Type}

/-- MIR blocks with the immediate operations distinguished from opaque
    instructions whose read sets and effects are supplied by the caller. -/
abbrev Blocks (E : Type) := List (List (Inst (Op E)))

def lower (t : Target) : Inst (Op E) → Op E
  | .other op => op
  | .assign dst src rhs =>
    .defn dst false [src] (fun _ args => eval t (args.headD 0) rhs)

def interpret (t : Target) (p : Blocks E) := p.map (List.map (lower t))

/-- The rewrite preserves the dependencies as well as the value, so
    elimination may use exactly the same operand list after folding. -/
theorem lower_rewrite (t : Target) (i : Inst (Op E)) :
    lower t (rewrite t i) = lower t i := by
  cases i <;> simp [lower, rewrite, fold_sound]

theorem interpret_rewrite (t : Target) (p : Blocks E) :
    interpret t (p.map (List.map (rewrite t))) = interpret t p := by
  simp [interpret, List.map_map, Function.comp_def, lower_rewrite]

def optimize (t : Target) (p : Blocks E) : MirDce.Program E :=
  let folded := interpret t (p.map (List.map (rewrite t)))
  match t with
  | .arm64 => dce folded
  | .x86 => markSweep folded

/-- All observed block prefixes coincide for both modeled pipelines.
    The trace hides dead registers but retains control and external effects. -/
theorem pipeline_sound (t : Target) (pc : E → Nat) (p : Blocks E) :
    trace pc (optimize t p) = trace pc (interpret t p) := by
  cases t <;> simp [optimize, interpret_rewrite, dce_sound, mark_sound]

#print axioms pipeline_sound
end Optimizer.Mir
