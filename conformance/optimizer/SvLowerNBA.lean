import SvNBA
import SvOperators
import SirOptimization

namespace Optimizer.SV.NBA
open Sir.Execution
variable {w : Nat}

abbrev Regs (w : Nat) := Frame (fun _ => w)
abbrev Op (w : Nat) := Instruction (fun _ => w)

def view (w : Nat) (m : Memory) : State w := fun a => decode (load m a 0 w)

/-- The region following the ordinary Mux implements the reference
    translation, including when both arms are the same register. -/
theorem normalize_sound {c : Nat} (cond : Sir.Word c) (yes no : Sir.Word w) :
    decode (normalizeConditional cond (Sir.mux cond yes no)) =
      conditional (decode cond) (decode yes) (decode no) := by
  rw [← conditional_sound]
  unfold normalizeConditional lowerConditional
  have hz (x : BitVec w) : x ^^^ 0 = x := by simp
  by_cases one : cond.payload &&& ~~~cond.mask = 0
  · simp only [one, ne_eq, not_true_eq_false, ↓reduceIte, true_and, hz]
    by_cases known : cond.mask = 0 <;> simp only [known, not_true_eq_false, ↓reduceIte,
      not_false_eq_true] <;> rfl
  · simp only [ne_eq, one, not_false_eq_true, ↓reduceIte, false_and]
    rfl

/-- Five fresh register IDs per assignment. Reuse the operand register
    for identical arms so the projected equal-arm rule can actually fire. -/
def capture (i : Nat) : RHS → List (Op w)
  | .read src => [.load i src 0]
  | .select cond yes no =>
    [.load (i+1) cond 0, .load (i+2) yes 0] ++
    (if yes = no then [.localOp (.mux (i+4) (i+1) (i+2) (i+2) rfl rfl)]
    else [.load (i+3) no 0, .localOp (.mux (i+4) (i+1) (i+2) (i+3) rfl rfl)]) ++
    [.normalizeConditional i (i+1) (i+4) rfl]

def captures (w i : Nat) : List Assignment → List (Op w)
  | [] => []
  | a :: xs => capture i a.rhs ++ captures w (i+5) xs

def stores (w i : Nat) : List Assignment → List (Op w)
  | [] => []
  | a :: xs => .store a.dst 0 w i (Nat.le_refl _) :: stores w (i+5) xs

abbrev run (code : List (Op w)) (s : Regs w) := body true (fun _ => false) code s

private theorem run_append (xs ys : List (Op w)) (s : Regs w) :
    run (xs ++ ys) s =
      let (es, t, stop) := run xs s
      match stop with
      | some status => (es, t, some status)
      | none =>
        let (fs, u, result) := run ys t
        (es ++ fs, u, result) := body_append true (fun _ => false) xs ys s

private theorem one (i : Nat) (rhs : RHS) (s : Regs w) :
    ∃ t : Regs w, run (capture i rhs) s = ([], t, none) ∧ t.world = s.world ∧
      decode (t.regs i) = evaluate (view w s.world) rhs ∧
      ∀ j < i, t.regs j = s.regs j := by
  cases rhs with
  | read src =>
    simp [run, body, execute, capture, evaluate, view, Sir.write]
    intro j hj
    simp [show i ≠ j by omega]
  | select c y n =>
    have mux : decode (normalizeConditional (load s.world c 0 w)
        (Sir.mux (load s.world c 0 w) (load s.world y 0 w) (load s.world n 0 w))) =
        evaluate (view w s.world) (.select c y n) := normalize_sound _ _ _
    by_cases same : y = n
    · subst n
      simp [run, body, execute, capture, Sir.step, Sir.write, Sir.mux_same] at mux ⊢
      exact ⟨mux, fun j hj => by simp [show i ≠ j by omega, show i+1 ≠ j by omega, show i+2 ≠ j by omega, show i+4 ≠ j by omega]⟩
    · simp [run, body, execute, capture, same, Sir.step, Sir.write]
      exact ⟨mux, fun j hj => by
        simp [show i ≠ j by omega, show i+1 ≠ j by omega, show i+2 ≠ j by omega, show i+4 ≠ j by omega, show i+3 ≠ j by omega]⟩

/-- Interpret the live result registers as an ordered queue of NBA updates. -/
def queued (i : Nat) (s : Regs w) : List Assignment → List (Update w)
  | [] => []
  | a :: xs => (a.dst, decode (s.regs i)) :: queued (i+5) s xs

theorem capture_sound (xs : List Assignment) (i : Nat) (s : Regs w) :
    ∃ t : Regs w, run (captures w i xs) s = ([], t, none) ∧ t.world = s.world ∧
      queued i t xs = sample (view w s.world) xs ∧
      ∀ j < i, t.regs j = s.regs j := by
  induction xs generalizing i s with
  | nil => exact ⟨s, rfl, rfl, rfl, fun _ _ => rfl⟩
  | cons a xs ih =>
    obtain ⟨t, first, mem, value, older⟩ := one i a.rhs s
    obtain ⟨u, rest, mem', values, kept⟩ := ih (i+5) t
    refine ⟨u, ?_, mem'.trans mem, ?_, fun j hj => (kept j (by omega)).trans (older j hj)⟩
    · simp only [captures, run_append, first, rest, List.nil_append]
    · rw [queued, values, mem, kept i (by omega), value]
      rfl

private theorem view_store (m : Memory) (dst : Nat) (x : Sir.Word w) :
    view w (store m dst 0 w (unpack x)) = put (view w m) dst (decode x) := by
  funext a
  by_cases same : a = dst
  · subst a; simp [view, put, load_store]
  · simp [view, put, load, store, same]

theorem publish_sound (xs : List Assignment) (i : Nat) (s : Regs w) :
    ∃ t : Regs w, run (stores w i xs) s = ([], t, none) ∧
      view w t.world = publish (queued i s xs) (view w s.world) := by
  induction xs generalizing i s with
  | nil => exact ⟨s, rfl, rfl⟩
  | cons a xs ih =>
    let next := { s with world := store s.world a.dst 0 w (unpack (s.regs i)) }
    obtain ⟨t, rest, result⟩ := ih (i+5) next
    refine ⟨t, ?_, ?_⟩
    · unfold run at rest ⊢
      simp only [stores, body, execute, List.nil_append]
      exact rest
    · have same : queued (i+5) next xs = queued (i+5) s xs := by
        suffices ∀ (k : Nat) (ys : List Assignment), queued k next ys = queued k s ys from this _ _
        intro k ys
        induction ys generalizing k with
        | nil => rfl
        | cons a ys hyp => rw [queued, queued, hyp]
      rw [result, same, queued, publish]
      simp only [next, view_store]

def code (w : Nat) (xs : List Assignment) : List (Op w) :=
  captures w 0 xs ++ stores w 0 xs

theorem slot_sound (xs : List Assignment) (s : Regs w) :
    ∃ t : Regs w, run (code w xs) s = ([], t, none) ∧ view w t.world = slot (view w s.world) xs := by
  obtain ⟨t, captured, unchanged, queue, _⟩ := capture_sound xs 0 s
  obtain ⟨u, stored, result⟩ := publish_sound xs 0 t
  refine ⟨u, ?_, ?_⟩
  · simp only [code, run_append, captured, stored, List.nil_append]
  · rw [result, queue, unchanged]; rfl

def unit (w : Nat) (xs : List Assignment) : ExecutionUnit :=
  ⟨fun _ => w, fun _ => false, 0, fun pc =>
    if pc = 0 then some ⟨[], code w xs, .ret⟩ else none⟩

def program (w : Nat) (xs : List Assignment) : SirProgram :=
  ⟨[], fun event entry => match event, entry with
    | 0, .transition => some [unit w xs]
    | _, _ => none⟩

def request := Request.update 0 .transition
def inputs : List Input := [⟨[], request, []⟩]

theorem valid_program (w : Nat) (xs : List Assignment) : ValidRoots (program w xs) := by
  constructor
  · simp [program]
  · intro e entry units root u mem
    cases e <;> cases entry <;> simp [program] at root
    subst units
    simp only [List.mem_singleton] at mem
    subst u
    constructor
    · exact ⟨_, .ret, rfl⟩
    · intro pc ps term eq
      cases pc <;> simp [layout, unit] at eq
      obtain ⟨rfl, rfl⟩ := eq
      simp [successors]

private theorem completed {V : Type} (project : State w → V) (xs : List Assignment) (m : Memory) :
    let final := project (slot (view w m) xs)
    Sir.Trace.eval (machine (project ∘ view w) ((program w xs).map (lower true))) 5 (.ready m inputs) =
      some ([.completed request final], .returned, final) := by
  obtain ⟨t, codeResult, result⟩ := slot_sound xs (initial (fun _ => w) m)
  unfold run initial at codeResult
  unfold initial at result
  simp only [Sir.Trace.eval, machine, inputs, request, select, Roots.map, program, unit, lower,
    Option.map_some, List.map_cons, List.map_nil, ↓reduceIte, Input.drive, List.foldl_nil,
    signature, Option.getD_some, List.headD_nil, List.length_nil, bindArguments, List.zip_nil_left,
    codeResult, finish, choose, Function.comp_apply, result]
  rfl

/-- Composition with the Rust-projected rules. Only the unoptimized trace
    uses a concrete evaluator budget. The conclusion has no fuel parameter. -/
theorem optimized_slot (xs : List Assignment) (m : Memory) (stages : List Stage) :
    let final := slot (view w m) xs
    observe true (view w) (optimize true stages (program w xs)) m inputs
      (.finished [.completed request final] (.returned, final)) := by
  rw [← optimizer_correct true (view w) stages (program w xs) m inputs]
  exact Sir.Trace.eval_sound (completed id xs m (w := w))

def memory (s : State w) : Memory := fun a => unpack (encode (s a))

theorem view_memory (s : State w) : view w (memory s) = s := by
  funext a
  have round (v : Sir.Word w) : load (fun _ => unpack v) a 0 w = v := by
    cases v with
    | mk p m =>
      simp only [load, Sir.Word.mk.injEq]
      constructor <;> apply BitVec.eq_of_getLsbD_eq <;> intro i hi <;>
        unfold pack <;> rw [BitVec.getLsbD_setWidth, BitVec.getLsbD_ofBoolListLE] <;>
        simp [unpack, List.getD, hi]
  change decode (load (fun _ => unpack (encode (s a))) a 0 w) = s a
  rw [round, decode_encode]

theorem source_to_optimized (s : State w) (xs : List Assignment) (stages : List Stage) :
    observe true (view w) (optimize true stages (program w xs)) (memory s) inputs
      (.finished [.completed request (slot s xs)] (.returned, slot s xs)) := by
  simpa only [view_memory] using
    optimized_slot xs (memory s) stages (w := w)

def finite (w : Nat) (xs : List Assignment) : FiniteUnit where
  code := unit w xs
  keys := [0]
  covers := by
    intro pc b hb
    cases pc <;> simp_all [unit]
  valid :=
    (valid_program w xs).2 0 .transition [unit w xs] rfl _ List.mem_cons_self

def roots (w : Nat) (xs : List Assignment) : Roots FiniteUnit :=
  ⟨[], fun event entry => match event, entry with
    | 0, .transition => some [finite w xs]
    | _, _ => none⟩

theorem source_to_pipeline (s : State w) (xs : List Assignment) (phases : List Pipeline.Phase) :
    observe true (view w) (Pipeline.optimize true phases (roots w xs)) (memory s) inputs
      (.finished [.completed request (slot s xs)] (.returned, slot s xs)) := by
  have original : (roots w xs).map FiniteUnit.code = program w xs := by
    unfold Roots.map roots program
    congr 1
    funext event entry
    cases event <;> cases entry <;> rfl
  rw [← Pipeline.sound true (view w) phases (roots w xs) (memory s) inputs, original]
  exact source_to_optimized s xs []

#print axioms source_to_pipeline

def interface (exposed : List Nat) : Optimization.Context Unit where
  ids := [()]
  complete := by simp
  roots := ⟨[], fun event entry => match event, entry with
    | 0, .transition => some [()]
    | _, _ => none⟩
  comb := fun _ => false
  exposed := exposed

def readout (w : Nat) (rows : List (Nat → Cell)) : List (Vec w) :=
  rows.map fun row => decode (load (fun _ => row) 0 0 w)

/-- The caller can observe any finite set of signals. Each intermediate
    optimization derives its own guards from its current input. -/
theorem source_to_optimizer (s : State w) (xs : List Assignment) (exposed : List Nat)
    (phases : List Optimization.Phase) :
    let c := interface exposed
    let final := exposed.map (slot s xs)
    observe true (c.view (readout w)) (c.program (c.run true phases (fun _ => finite w xs)))
      (memory s) inputs (.finished [.completed request final] (.returned, final)) := by
  intro c final
  have original : c.program (fun _ => finite w xs) = program w xs := by
    unfold Optimization.Context.program Roots.map program
    congr 1
    funext event entry
    cases event <;> cases entry <;> rfl
  let project := fun st : State w => exposed.map st
  have watched : c.view (readout w) = project ∘ view w := by
    funext m
    simp only [Optimization.Context.view, readout, List.map_map, Function.comp_def]
    rfl
  rw [← c.sound true (readout w) phases (fun _ => finite w xs) (memory s) inputs,
      original, watched]
  have result := Sir.Trace.eval_sound (completed project xs (memory s))
  rw [view_memory] at result
  exact result

#print axioms source_to_optimizer

-- The selector is 2'b0x. The two arms are 2'bz0 and 2'bz1. The
-- completed request must expose X at the shared Z position.
private def sharedZ : State 2
  | 0 => decode ⟨1, 1⟩
  | 1 => decode ⟨0, 2⟩
  | _ => decode ⟨1, 2⟩

private def batch : List Assignment := [⟨3, .select 0 1 2⟩]

theorem shared_z_observable (stages : List Stage) :
    let bit := fun m => view 2 m 3 1
    observe true bit (optimize true stages (program 2 batch)) (memory sharedZ) inputs
      (.finished [.completed request .x] (.returned, .x)) := by
  intro bit
  rw [← optimizer_correct true bit stages (program 2 batch) (memory sharedZ) inputs]
  apply Sir.Trace.eval_sound (n := 5)
  rfl

#print axioms normalize_sound
#print axioms view_memory
#print axioms source_to_optimized
#print axioms shared_z_observable
#print axioms capture_sound
#print axioms publish_sound
#print axioms slot_sound
#print axioms valid_program
#print axioms optimized_slot
end Optimizer.SV.NBA
