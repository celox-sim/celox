import SirExecution

/- Small executable witnesses for the observation boundary. -/
namespace Optimizer.Sir.Execution.Examples

private def bits (_ : Nat) := 1
private def empty : Memory := fun _ _ => ⟨false, false⟩
private def output (m : Memory) := m 0 0
private def x : Word 1 := ⟨1, 1⟩
private def z : Word 1 := ⟨0, 1⟩

private def unit (code : List (Instruction bits)) (term : Terminator := .ret) : ExecutionUnit :=
  ⟨bits, fun _ => false, 0, fun pc => if pc = 0 then some ⟨[], code, term⟩ else none⟩

private def program (u : ExecutionUnit) : SirProgram := ⟨[u], fun _ _ => none⟩

private def run (p : SirProgram) :=
  machine output (p.map (lower true))

private def start := Cursor.ready empty [⟨[], .observe, []⟩]

theorem two_state_imm {width : Nat → Nat} (signed : Nat → Bool) (s : Frame width)
    (dst : Nat) (payload mask : BitVec (width dst)) :
    execute false signed (.imm dst ⟨payload, mask⟩) s =
      execute false signed (.imm dst ⟨payload, 0⟩) s := rfl

-- Read X and Z directly and as Mux conditions. In two-state mode only
-- their payloads survive. In four-state mode both Mux results are X.
private def immediates : SirProgram :=
  program (unit [
    .imm 0 x, .imm 1 z, .imm 2 ⟨1, 0⟩, .imm 3 ⟨0, 0⟩,
    .localOp (.mux 4 0 2 3 rfl rfl), .localOp (.mux 5 1 2 3 rfl rfl),
    .runtimeEvent 8 [0, 1, 4, 5]])

example : Trace.eval (machine output (immediates.map (lower false))) 5 start =
    some ([.emit (.site 8 [⟨1, ⟨1, 0⟩⟩, ⟨1, ⟨0, 0⟩⟩, ⟨1, ⟨1, 0⟩⟩, ⟨1, ⟨0, 0⟩⟩]),
           .completed .observe (output empty)], .returned, output empty) := rfl

example : Trace.eval (run immediates) 5 start =
    some ([.emit (.site 8 [⟨1, x⟩, ⟨1, z⟩, ⟨1, x⟩, ⟨1, x⟩]),
           .completed .observe (output empty)], .returned, output empty) := rfl

-- The input patch itself keeps both planes. Only the narrow two-state
-- Load drops the mask, before either the event or the Mux reads it.
private def loaded : SirProgram :=
  program (unit [
    .load 0 0 0, .imm 1 ⟨1, 0⟩, .imm 2 ⟨0, 0⟩,
    .localOp (.mux 3 0 1 2 rfl rfl), .runtimeEvent 9 [0, 3]])

private def patched := Cursor.ready empty [⟨[⟨0, 0, 1, x⟩], .observe, []⟩]

example : Trace.eval (machine output (loaded.map (lower false))) 5 patched =
    some ([.emit (.site 9 [⟨1, ⟨1, 0⟩⟩, ⟨1, ⟨1, 0⟩⟩]),
           .completed .observe ⟨true, true⟩], .returned, ⟨true, true⟩) := rfl

example : Trace.eval (run loaded) 5 patched =
    some ([.emit (.site 9 [⟨1, x⟩, ⟨1, x⟩]),
           .completed .observe ⟨true, true⟩], .returned, ⟨true, true⟩) := rfl

-- The interpreter switches to its wide load path above 64 bits.
theorem loaded_word {width : Nat → Nat} (signed : Nat → Bool) (s : Frame width)
    (dst addr offset : Nat) (four : Bool) :
    let mem := load s.world addr offset (width dst)
    let reg := (execute four signed (.load dst addr offset) s).2.1.regs dst
    reg.payload = mem.payload ∧
      reg.mask = (if four = false ∧ width dst < 65 then 0 else mem.mask) := by
  cases four <;> by_cases h : width dst ≤ 64 <;> simp [execute, write, h, Nat.lt_succ_iff]

-- A parallel transfer swaps X and Z. Sequential assignment would lose X.
private def swapped : Option (Word 1 × Word 1) := do
  let s := write id (write id (initial bits empty) 0 x) 1 z
  let t ← transfer s [0, 1] [1, 0] s
  return (t.regs 0, t.regs 1)

example : swapped = some (z, x) := by decide

example : transfer (initial bits empty) [0] [] (initial bits empty) = none := rfl

-- Branch and switch use the raw payload, unlike a Mux with an unknown selector.
example : choose (.branch 0 ⟨1, []⟩ ⟨2, []⟩) (write id (initial bits empty) 0 x) =
    .inl ⟨1, []⟩ := rfl

example : choose (.switch 0 [(0, 1), (1, 2)] 3) (write id (initial bits empty) 0 z) =
    .inl ⟨1, []⟩ := rfl

-- Removing the equal-arm guard would turn an X result into Z.
private def guarded (bad : Bool) : SirProgram :=
  program (unit [
    .imm 0 x, .imm 1 z, .imm 2 ⟨0, 0⟩,
    .localOp (if bad then .ident 3 1 else .mux 3 0 1 2 rfl rfl),
    .store 0 0 1 3 (by decide)])

private theorem original :
    Trace.eval (run (guarded false)) 5 start =
      some ([.completed .observe ⟨true, true⟩], .returned, ⟨true, true⟩) := rfl

private theorem mutant :
    Trace.eval (run (guarded true)) 5 start =
      some ([.completed .observe ⟨false, true⟩], .returned, ⟨false, true⟩) := rfl

theorem rejects_bad_mux : ¬ Equivalent true output (guarded false) (guarded true) := by
  intro eq
  have same : Trace.observe (run (guarded false)) start = Trace.observe (run (guarded true)) start :=
    eq empty [⟨[], .observe, []⟩]
  have h := Trace.eval_sound original
  rw [same] at h
  have conflict := (Trace.finished_unique h (Trace.eval_sound mutant)).2
  contradiction

-- The error follows all preceding events and suppresses the completion event.
private def fail : SirProgram :=
  program (unit [.runtimeEvent 4 [], .runtimeEvent 7 []] (.error 9))

example : Trace.eval (run fail) 4 start =
    some ([.emit (.site 4 []), .emit (.site 7 [])], .fatal 9, ⟨false, false⟩) := rfl

-- FromInputs first refreshes observation units when no direct root exists.
-- The update sees the driven Z and commits both planes to the visible object.
private def fallback : SirProgram :=
  ⟨[unit [.load 0 1 3, .store 2 0 1 0 (by decide), .runtimeEvent 4 [0]]],
   fun _ entry => match entry with
    | .transition => some [unit [.commit 2 0 0 1 []]]
    | _ => none⟩

example : Trace.eval (run fallback) 7
    (.ready empty [⟨[⟨1, 3, 1, z⟩], .update 0 .fromInputs, []⟩]) =
    some ([.emit (.site 4 [⟨1, z⟩]), .completed (.update 0 .fromInputs) ⟨false, true⟩],
          .returned, ⟨false, true⟩) := rfl

-- A silent loop and an immediate return have the same runtime events.
-- A finite timeout alone could not establish this distinction.
private def loop : SirProgram := program (unit [] (.jump ⟨0, []⟩))

theorem loop_diverges : Trace.diverges (run loop) start := by
  let active := Cursor.active (lower true (unit [] (.jump ⟨0, []⟩))) 0
    (initial bits empty) [] ⟨[], .observe, []⟩ []
  have cycle : run loop active = .more [] active := rfl
  have forever (n : Nat) : Trace.eval (run loop) n active = none := by
    induction n with
    | zero => rfl
    | succ n ih => simp [Trace.eval, cycle, ih]
  rintro ⟨es, r, h⟩
  obtain ⟨n, done⟩ := Trace.eval_complete h
  cases n with
  | zero => contradiction
  | succ n =>
    cases n with
    | zero => contradiction
    | succ n =>
      change ((Trace.eval (run loop) n active).map _).map _ = some _ at done
      rw [forever] at done
      contradiction

#print axioms two_state_imm
#print axioms loaded_word
#print axioms loop_diverges
#print axioms rejects_bad_mux
end Optimizer.Sir.Execution.Examples
