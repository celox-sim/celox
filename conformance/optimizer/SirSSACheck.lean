import SirSccp
import SirSccpQueue

/- An executable characterization of inclusive dominance. Removing
   outgoing edges from d leaves exactly paths that can reach a block
   without visiting d earlier. It works on arbitrary finite CFGs. -/
namespace Optimizer.Sir.Execution.SSA
open Worklist
variable {u : FiniteUnit} {i d pc : Nat}

theorem located {q : Nat} (hit : q ∈ edges u i) :
    (∃ b, u.code.blocks i = some b) ∧ ∃ b, u.code.blocks q = some b := by
  cases hb : u.code.blocks i with
  | none => simp [edges, hb] at hit
  | some b =>
    simp only [edges, hb, Option.map_some, Option.getD_some] at hit
    obtain ⟨e, he, rfl⟩ := List.mem_map.mp hit
    obtain ⟨t, ht, _⟩ := FiniteUnit.target_block hb he
    exact ⟨⟨_, rfl⟩, _, ht⟩

def excluding (u : FiniteUnit) (d : Nat) :=
  u.keys.map fun i => (i, if d = i then [] else edges u i)

def bypass (u : FiniteUnit) (d : Nat) := mark .onPop (excluding u d) [u.code.entry]

theorem bypass_path :
    pc ∈ bypass u d ↔ ∃ ys, Path u.code.entry (edges u) pc ys ∧ d ∉ ys := by
  classical
  have spec := mark_spec .onPop (excluding u d) [u.code.entry]
  constructor
  · intro m
    let safe := u.keys.filter fun i => decide (∃ ys, Path u.code.entry (edges u) i ys ∧ d ∉ ys)
    have closed : Closed (excluding u d) safe := by
      intro i mem q link
      obtain ⟨ys, path, fresh⟩ := of_decide_eq_true (List.mem_filter.mp mem).2
      obtain ⟨next, hit, target⟩ := mem_inputs.mp link
      obtain ⟨j, _, eq⟩ := List.mem_map.mp hit
      obtain ⟨rfl, rfl⟩ := Prod.mk.inj eq
      split at target
      · contradiction
      · rename_i ne
        obtain ⟨b, hb⟩ := (located target).2
        exact List.mem_filter.mpr ⟨u.covers q b hb, decide_eq_true
          ⟨_, .step path target, by simp [ne, fresh]⟩⟩
    have start : [u.code.entry] ⊆ safe := by
      obtain ⟨b, hb⟩ := u.entry_block
      intro i hit
      obtain rfl := List.mem_singleton.mp hit
      exact List.mem_filter.mpr ⟨u.covers _ _ hb, decide_eq_true ⟨_, .start, List.not_mem_nil⟩⟩
    exact of_decide_eq_true (List.mem_filter.mp (spec.2.2 safe closed start m)).2
  · rintro ⟨ys, path, fresh⟩
    induction path with
    | start => exact spec.1 List.mem_cons_self
    | @step src _ _ pre link ih =>
      obtain ⟨b, hb⟩ := (located link).1
      simp only [List.mem_cons, not_or] at fresh
      have row : (src, edges u src) ∈ excluding u d :=
        List.mem_map.mpr ⟨src, u.covers _ _ hb, by simp [fresh.1]⟩
      exact spec.2.1.row row (ih fresh.2) link

def inside (u : FiniteUnit) (d i : Nat) := d == i || decide (i ∉ bypass u d)

@[simp] theorem inside_iff : inside u d i ↔ d = i ∨ dominates u d i := by
  simp [inside, bypass_path, dominates]

theorem inside_prev {q : Nat} (here : inside u d q) (ne : d ≠ q) (link : q ∈ edges u i) :
    inside u d i := by
  rw [inside_iff] at *
  by_cases eq : d = i
  · exact .inl eq
  · exact .inr (fun _ p => (List.mem_cons.mp (here.resolve_left ne _ (.step p link))).resolve_left eq)

#print axioms located
#print axioms bypass_path
#print axioms inside_iff
#print axioms inside_prev
end Optimizer.Sir.Execution.SSA

/- A decidable characterization of the SSA preconditions used by the
   pass proofs. It is independent of the pass and the input data. -/
namespace Optimizer.Sir.Execution.SSA
open Dce
variable {w : Nat → Nat} {u : FiniteUnit} {pc r : Nat} {ps : List Nat}

def ready (u : FiniteUnit) (pc : Nat) (ps : List Nat) (r : Nat) :=
  ps.contains r || u.keys.any fun src =>
    src != pc && inside u src pc && (u.code.blocks src).any (fun b =>
      b.params.contains r || (written b.instructions).contains r)

theorem ready_iff : ready u pc ps r ↔ available u pc ps r := by
  simp only [ready, Bool.or_eq_true, List.contains_iff_mem, List.any_eq_true, Bool.and_eq_true,
    bne_iff_ne, inside_iff, available]
  apply or_congr Iff.rfl
  constructor
  · rintro ⟨src, _, ⟨ne, dom⟩, h⟩
    cases hb : u.code.blocks src with
    | none => simp [hb] at h
    | some b => exact ⟨_, _, hb, ne, dom.resolve_left ne, by simpa [hb] using h⟩
  · rintro ⟨src,b,hb,ne,dom,uses⟩
    exact ⟨src, u.covers _ _ hb, ⟨ne, .inr dom⟩, by simpa [hb] using uses⟩

def uses (k : Terminator) : Code w → (Nat → Bool) → Bool
  | [], a => (termUses k).all a
  | i::xs, a => (required i).all a &&
      uses k xs (fun r => a r || (info i).dst == some r)

theorem uses_iff (k : Terminator) (xs : Code w) (f : Nat → Bool) (a : SSA.Set)
    (eq : ∀ r, f r ↔ a r) : uses k xs f ↔ defined k xs a := by
  induction xs generalizing f a with
  | nil => simp [uses, defined, eq]
  | cons i tail ih =>
    simp only [uses, Bool.and_eq_true, List.all_eq_true, eq, defined]
    exact and_congr Iff.rfl (ih _ _ (by intro r; simp [eq]))

def check (u : FiniteUnit) :=
  u.keys.all (fun i => (Reachable.reachable u).contains i) && decide (sites u).Nodup &&
    u.keys.all fun i => (u.code.blocks i).all fun b =>
      uses b.term b.instructions (ready u i b.params)

theorem check_iff : check u ↔ Valid u := by
  simp only [check, Bool.and_eq_true, List.all_eq_true, List.contains_iff_mem, decide_eq_true_eq]
  constructor
  · rintro ⟨⟨reach, uniq⟩, blocks⟩
    refine ⟨fun i hit => reachable_path (reach i hit), uniq, ?_⟩
    intro i b hb
    have ok := blocks i (u.covers _ _ hb)
    rw [hb, Option.all_some] at ok
    exact (uses_iff _ _ _ _ (fun _ => ready_iff)).mp ok
  · intro h
    refine ⟨⟨?_, h.unique⟩, ?_⟩
    · intro i m
      obtain ⟨_, path⟩ := h.reachable _ m
      exact path_reachable path
    · intro i _
      cases hb : u.code.blocks i with
      | none => rfl
      | some b => exact (uses_iff _ _ _ _ (fun _ => ready_iff)).mpr (h.uses _ _ hb)

#print axioms ready_iff
#print axioms uses_iff
#print axioms check_iff
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Caller
open SSA Dce

/-- The second argument is dead. It must still be present at both calls
    to the header, with the same position in the caller's signature. -/
def loop : FiniteUnit where
  code := ⟨fun _ => 1, fun _ => false, 0, fun pc => match pc with
    | 0 => some ⟨[1,0], [.imm 2 ⟨0,0⟩, .imm 3 ⟨1,0⟩, .runtimeEvent 9 [1]],
            .branch 1 ⟨0,[2,3]⟩ ⟨1,[]⟩⟩
    | 1 => some ⟨[], [], .ret⟩
    | _ => none⟩
  keys := [0,1]
  covers := by
    intro pc b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps t hit e he
    simp only [layout] at hit
    split at hit <;> simp at hit
    · rcases hit with ⟨rfl,rfl⟩
      simp [successors] at he
      rcases he with rfl | rfl <;> exact ⟨_,_,rfl,rfl⟩
    · rcases hit with ⟨rfl,rfl⟩
      contradiction

theorem well_formed : Valid loop := by
  apply check_iff.mp
  decide +kernel

private def roots : Roots FiniteUnit := ⟨[loop], fun _ _ => none⟩
private def output := roots.map fun u =>
  ((Sccp.Layout.basic u true (fun _ => true)).optimize Sccp.fifo).code

theorem equivalent (m : Memory) (inputs : List Input) :
    observe true id output m inputs = observe true id (roots.map FiniteUnit.code) m inputs := by
  symm
  apply equivalent_of_units (⟨[()], fun _ _ => none⟩ : Roots Unit) (fun _ => loop.code)
    (fun _ => ((Sccp.Layout.basic loop true (fun _ => true)).optimize Sccp.fifo).code) true id
  exact fun _ => (Sccp.Layout.basic loop true (fun _ => true)).sound Sccp.fifo well_formed

/-- X takes the payload-true edge. Neither the zero on the loop edge
    nor the ignored Z argument describes the first activation. -/
theorem backedge (m : Memory) :
    observe true id output m [⟨[],.observe,[[(1,1),(0,1)]]⟩]
      (.finished [.emit (.site 9 [⟨1,⟨1,1⟩⟩]), .emit (.site 9 [⟨1,⟨0,0⟩⟩]),
        .completed .observe m] (.returned,m)) := by
  rw [equivalent]
  exact Trace.eval_sound (n := 7) rfl

theorem arity (m : Memory) :
    observe true id output m [⟨[],.observe,[[(1,0)]]⟩] (.finished [] (.invalid,m)) := by
  rw [equivalent]
  exact Trace.eval_sound (n := 2) rfl

#print axioms well_formed
#print axioms equivalent
#print axioms backedge
#print axioms arity
end Optimizer.Sir.Execution.Caller

/- FIFO has a static iteration bound. Replenishing the queue can add
   at most one entry per allocated block and consumes at least one
   change of a watched fact. The executable kernel model uses that bound. -/
namespace Optimizer.Sir.Execution.Sccp
open SSA
variable {u : FiniteUnit} {s t : Analysis u.code.width}

theorem dedup (xs : List Nat) : xs.eraseDups.length ≤ xs.length := by
  cases xs with
  | nil => simp
  | cons x xs =>
    rw [List.eraseDups_cons, List.length_cons,List.length_cons]
    exact Nat.succ_le_succ (Nat.le_trans (dedup _) (List.length_filter_le _ _))
termination_by xs.length
decreasing_by exact Nat.lt_succ_of_le (List.length_filter_le _ _)

def budget (u : FiniteUnit) (s : Analysis u.code.width) (todo : List Nat) :=
  remaining u s * u.keys.length + todo.length

theorem fifo_decreases (h : s.Le t) (pc : Nat) (tail : List Nat) :
    budget u t (queue u fifo s t tail) < budget u s (pc::tail) := by
  have le := Nat.mul_le_mul_right u.keys.length (Score.le u.keys (score_le h))
  simp only [budget, List.length_cons, queue]
  split
  · unfold remaining; omega
  · rename_i nonempty
    obtain ⟨q,mem⟩ := List.exists_mem_of_ne_nil _ nonempty
    obtain ⟨hit,wakeUp⟩ := List.mem_filter.mp mem
    have room := Nat.mul_le_mul_right u.keys.length (drops h hit wakeUp)
    rw [Nat.succ_mul] at room
    have short := dedup (tail ++ u.keys.filter (wake u s t))
    rw [List.length_append] at short
    have small := List.length_filter_le (l := u.keys) (p := wake u s t)
    simp only [fifo]
    omega

namespace Layout
variable (l : Layout u)

def fifoSteps : Nat → Analysis u.code.width → List Nat → Analysis u.code.width
  | 0, s, _ | _+1, s, [] => s
  | n+1, s, pc::tail =>
    let t := l.visit pc s
    fifoSteps n t (queue u fifo s t tail)

theorem fifo_complete {n : Nat} {todo : List Nat} (enough : budget u s todo ≤ n) :
    l.drain fifo s todo = l.fifoSteps n s todo := by
  induction n generalizing s todo with
  | zero =>
    cases todo with
    | nil => rw [drain]; rfl
    | cons => simp [budget] at enough
  | succ n ih =>
    cases todo with
    | nil => rw [drain]; rfl
    | cons pc tail =>
      rw [drain,fifoSteps]
      exact ih (Nat.le_of_lt_succ (Nat.lt_of_lt_of_le (fifo_decreases (l.grows pc s) pc tail) enough))

def run := l.fifoSteps (budget u (init u) [u.code.entry]) (init u) [u.code.entry]

theorem solve_eq_run : l.solve fifo = l.run := l.fifo_complete (Nat.le_refl _)

#print axioms dedup
#print axioms fifo_decreases
#print axioms fifo_complete
#print axioms solve_eq_run
end Layout
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp.Examples

private def width (r : Nat) := if r = 0 then 4 else 1
private def off (_ : Nat) := false

/-- The entry value is narrowed to one bit before it is passed to
    the loop header. Only a true condition can take the backedge. -/
private def exampleUnit (seed : Word 4) (next : Word 1) : FiniteUnit where
  code := ⟨width, off, 2, fun pc => match pc with
    | 2 => some ⟨[], [.imm 0 seed, .localOp (.ident 1 0)], .jump ⟨1,[1]⟩⟩
    | 1 => some ⟨[2], [.imm 3 next], .branch 2 ⟨1,[3]⟩ ⟨0,[]⟩⟩
    | 0 => some ⟨[], [.runtimeEvent 0 [2]], .ret⟩
    | _ => none⟩
  keys := [0,1,2]
  covers := by
    intro pc b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_, _, rfl⟩, ?_⟩
    intro pc ps t hit e he
    simp only [layout] at hit
    split at hit <;> simp at hit
    · rcases hit with ⟨rfl, rfl⟩
      simp [successors] at he
      subst e
      exact ⟨_, _, rfl, rfl⟩
    · rcases hit with ⟨rfl, rfl⟩
      simp [successors] at he
      rcases he with rfl | rfl <;> exact ⟨_, _, rfl, rfl⟩
    · rcases hit with ⟨rfl, rfl⟩
      contradiction

private def result (four : Bool) (seed : Word 4) (next : Word 1) :=
  (Layout.basic (exampleUnit seed next) four off).solve fifo

theorem narrow :
    (result true ⟨2,0⟩ ⟨1,0⟩).values 2 = .constant ⟨0,0⟩ := by
  unfold result
  rw [Layout.solve_eq_run]
  decide +kernel

theorem repeats :
    (result true ⟨1,0⟩ ⟨0,0⟩).values 2 = .over ∧
    (result true ⟨1,0⟩ ⟨0,0⟩).executable 0 = true := by
  unfold result
  rw [Layout.solve_eq_run]
  decide +kernel

theorem spinning :
    (result true ⟨1,0⟩ ⟨1,0⟩).executable 0 = false := by
  unfold result
  rw [Layout.solve_eq_run]
  decide +kernel

theorem mask_matters :
    (result true ⟨1,1⟩ ⟨1,0⟩).values 2 = .over ∧
    (result true ⟨1,1⟩ ⟨1,0⟩).executable 0 = true ∧
    (result false ⟨1,1⟩ ⟨1,0⟩).values 2 = .constant ⟨1,0⟩ ∧
    (result false ⟨1,1⟩ ⟨1,0⟩).executable 0 = false := by
  unfold result
  rw [Layout.solve_eq_run, Layout.solve_eq_run]
  decide +kernel

#print axioms narrow
#print axioms repeats
#print axioms spinning
#print axioms mask_matters
end Optimizer.Sir.Execution.Sccp.Examples
