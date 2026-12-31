import SirExecution
import Projected

namespace Optimizer.Sir.Execution

variable {width : Nat → Nat} {View : Type}

/-- A stage may inspect the current unit and select different sites in
    different blocks. The transformation itself is one of the proved rules. -/
structure Stage where
  rule : Pass
  select : (u : ExecutionUnit) → Nat → Instruction u.width → Bool

open Parity

/-- Mux and the two guard decisions come from the generated rustc MIR
    projection. Region recognition, construction of the mask and creation
    of the replacement load are still modeled. An unrepresentable load
    width is outside the selected Rust target and is left alone. -/
def projected (four : Bool) : Pass → Local width → Local width
  | .mux, i => muxRule i
  | .extract, .other (.region (.shiftAnd a addr actions extend write)) =>
    .other (.region (if a.n ≤ 2^64 - 1 ∧
       extractRule a (2^64 - 1) four (actions.any (fun act => act.writes addr)) then
      .loadField a addr actions write
    else .shiftAnd a addr actions extend write))
  | .parity, .other (.chain dst src one l r) =>
    let t := Tree.xor l r
    let m := mask t
    if parityRule true (leaves t) (weight m (width src))
    then .other (.masked dst src one m)
    else .other (.chain dst src one l r)
  | _, i => i

/-- A proven clear register allows repeated positions to cancel.
    With no such evidence the population count must cover every leaf.
    The execution mode alone never supplies this premise. -/
theorem projected_parity {w : Nat} (v : Word w) (l r : Tree w)
    (mayMask : Bool) (clear : mayMask = false → v.mask = 0)
    (accepted : parityRule mayMask (leaves (.xor l r)) (weight (mask (.xor l r)) w)) :
    reduce (source v) (mask (.xor l r)) w = eval (source v) (.xor l r) := by
  rw [parity_guard, canFold, decide_eq_true_eq] at accepted
  exact chain_eq v l r (accepted.2.2.imp_left clear)

#print axioms projected_parity

private theorem projected_step (four : Bool) (signed : Nat → Bool) (rule : Pass)
    (op : Local width) (s : Frame width) :
    step signed id (extraStep id) (projected four rule op) s =
      step signed id (extraStep id) op s := by
  have model := transform_step four id signed rule op s
  cases rule with
  | mux => simpa only [projected, mux_eq, transform] using model
  | parity =>
    cases op with
    | other extra =>
      cases extra with
      | chain => simpa only [projected, parity_guard, transform] using model
      | _ => rfl
    | _ => rfl
  | extract =>
    cases op with
    | other extra =>
      cases extra with
      | region region =>
        cases region with
        | shiftAnd a addr actions extend write =>
          by_cases fits : a.n ≤ 2^64 - 1
          · cases four with
            | true => simp [projected, fits, extract_guard a _ fits]
            | false => simpa [projected, fits, extract_guard a _ fits, transform, Extract.rewrite] using model
          · simp [projected, fits]
        | _ => rfl
      | _ => rfl
    | _ => rfl

def rewrite (four : Bool) (rule : Pass) : Instruction width → Instruction width
  | .localOp op => .localOp (projected four rule op)
  | i => i

theorem execute_rewrite (four : Bool) (signed : Nat → Bool) (rule : Pass)
    (i : Instruction width) (s : Frame width) :
    execute four signed (rewrite four rule i) s = execute four signed i s := by
  cases i with
  | localOp op => simp only [rewrite, execute, projected_step]
  | _ => rfl

def rewriteUnit (four : Bool) (stage : Stage) (u : ExecutionUnit) : ExecutionUnit :=
  { u with blocks := fun pc => (u.blocks pc).map fun b =>
    { b with instructions := b.instructions.map fun i =>
      if stage.select u pc i then rewrite four stage.rule i else i } }

theorem body_rewrite (four : Bool) (signed : Nat → Bool) (rule : Pass)
    (select : Instruction width → Bool) (instructions : List (Instruction width)) (s : Frame width) :
    body four signed (instructions.map fun i => if select i then rewrite four rule i else i) s =
      body four signed instructions s := by
  induction instructions generalizing s with
  | nil => rfl
  | cons i rest ih =>
    cases h : select i <;> simp only [List.map_cons, h, Bool.false_eq_true, ↓reduceIte,
      body, execute_rewrite, ih]

private theorem finish_rewrite (four : Bool) (stage : Stage) (u : ExecutionUnit)
    (term : Terminator) (s : Frame u.width) :
    finish (rewriteUnit four stage u) term s = finish u term s := by
  simp only [finish, rewriteUnit]
  cases choose term s with
  | inr => rfl
  | inl edge =>
    simp only
    cases u.blocks edge.target with
    | none => rfl
    | some b =>
      simp only [Option.map_some, Option.bind_some]
      cases transfer s b.params edge.args s <;> rfl

theorem lower_rewrite (four : Bool) (stage : Stage) (u : ExecutionUnit) :
    lower four (rewriteUnit four stage u) = lower four u := by
  unfold lower
  congr 1
  · simp [signature, rewriteUnit, Option.map_map, Function.comp_def]
  funext pc s
  simp only [finish_rewrite]
  simp only [rewriteUnit]
  cases u.blocks pc with
  | none => rfl
  | some b => simp only [Option.map_some, body_rewrite]

def optimize (four : Bool) : List Stage → SirProgram → SirProgram
  | [], p => p
  | stage :: rest, p => optimize four rest (p.map (rewriteUnit four stage))

theorem valid_rewrite (four : Bool) (stage : Stage) (u : ExecutionUnit) :
    validCFG (rewriteUnit four stage u) ↔ validCFG u := by
  have same : layout (rewriteUnit four stage u) = layout u := by
    funext pc
    simp only [layout, rewriteUnit, Option.map_map]
    rfl
  unfold validCFG
  rw [same]
  rfl

theorem valid_optimize (four : Bool) (stages : List Stage) (p : SirProgram)
    (h : ValidRoots p) : ValidRoots (optimize four stages p) := by
  induction stages generalizing p with
  | nil => exact h
  | cons stage rest ih =>
    apply ih
    constructor
    · intro u hu
      obtain ⟨v, hv, rfl⟩ := List.mem_map.mp hu
      exact (valid_rewrite four stage v).mpr (h.1 v hv)
    · intro event entry units eq u hu
      obtain ⟨orig, root, rfl⟩ := Option.map_eq_some_iff.mp eq
      obtain ⟨v, hv, rfl⟩ := List.mem_map.mp hu
      exact (valid_rewrite four stage v).mpr (h.2 event entry orig root v hv)

private theorem lower_optimize (four : Bool) (stages : List Stage) (p : SirProgram) :
    (optimize four stages p).map (lower four) = p.map (lower four) := by
  induction stages generalizing p with
  | nil => rfl
  | cons stage rest ih =>
    rw [optimize, ih]
    have h : lower four ∘ rewriteUnit four stage = lower four :=
      funext (lower_rewrite four stage)
    have lift : List.map (lower four) ∘ List.map (rewriteUnit four stage) = List.map (lower four) := by
      funext xs
      simp only [Function.comp_apply, List.map_map, h]
    simp only [Roots.map, List.map_map, Option.map_map, h, lift]

/-- All initial memories, all finite schedules and every event prefix.
    Includes errors and nontermination inside any requested update. -/
theorem optimizer_correct (four : Bool) (view : Memory → View)
    (stages : List Stage) (p : SirProgram) :
    Equivalent four view p (optimize four stages p) := by
  intro m inputs
  unfold observe
  rw [lower_optimize]

theorem Equivalent.divergence {four : Bool} {view : Memory → View} {p q : SirProgram}
    (h : Equivalent four view p q) (m : Memory) (inputs : List Input) :
    Trace.diverges (machine view (p.map (lower four))) (.ready m inputs) ↔
    Trace.diverges (machine view (q.map (lower four))) (.ready m inputs) :=
  Trace.divergence_iff (h m inputs)

/-- Passes that restructure the CFG may use different internal cursors
    and match one block by zero or more blocks in the other program. -/
theorem equivalent_of_simulations (four : Bool) (view : Memory → View) (p q : SirProgram)
    (forward backward : Cursor → Cursor → Prop)
    (ab : Trace.Simulation (machine view (p.map (lower four)))
      (machine view (q.map (lower four))) forward)
    (ba : Trace.Simulation (machine view (q.map (lower four)))
      (machine view (p.map (lower four))) backward)
    (start : ∀ m inputs, forward (.ready m inputs) (.ready m inputs) ∧
      backward (.ready m inputs) (.ready m inputs)) : Equivalent four view p q := by
  intro m inputs
  exact Trace.simulation_sound ab ba (start m inputs).1 (start m inputs).2

/-- At a parameter-free jump, bypassing an empty block takes one fewer
    step. The remaining units, requests, and successor code are arbitrary. -/
theorem bypass_empty_jump (four : Bool) (view : Memory → View) (p : Roots Executable)
    (u : ExecutionUnit) (pc dst : Nat) (s : Frame u.width) (us req rest)
    (jump : u.blocks pc = some ⟨[], [], .jump ⟨dst, []⟩⟩)
    (target : ∃ b, u.blocks dst = some b ∧ b.params = []) :
    Trace.observe (machine view p) (.active (lower four u) pc s us req rest) =
    Trace.observe (machine view p) (.active (lower four u) dst s us req rest) := by
  obtain ⟨b, existsBlock, params⟩ := target
  apply Trace.silent
  simp [machine, lower, jump, body, finish, choose, existsBlock, params, transfer]

#print axioms valid_optimize
#print axioms bypass_empty_jump
#print axioms optimizer_correct
#print axioms Equivalent.divergence
#print axioms equivalent_of_simulations
end Optimizer.Sir.Execution
