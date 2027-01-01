import SirTypedPipeline
import SvLowerNBA

/- Establish the entry conditions of every SSA pass directly from the
   source batch, including an empty batch and duplicate destinations. -/
namespace Optimizer.SV.NBA
open Sir.Execution Sir.Execution.SSA Sir.Execution.Dce
variable {w i : Nat} {a : SSA.Set}

private theorem append_ok {xs ys : List (Op w)}
    (h : defined .ret xs a) (tail : defined .ret ys (after a xs)) :
    defined .ret (xs ++ ys) a := by
  induction xs generalizing a with
  | nil => rw [after_nil] at tail; exact tail
  | cons x xs ih =>
    rw [after_cons] at tail
    exact ⟨h.1, ih h.2 tail⟩

private theorem one_ok (i : Nat) (rhs : RHS) (a : SSA.Set) :
    let xs := capture (w := w) i rhs
    (written xs).Nodup ∧ i ∈ written xs ∧
    (∀ r ∈ written xs, i ≤ r ∧ r < i+5) ∧ defined .ret xs a := by
  cases rhs with
  | read =>
    simp [written, capture, info, pureDef, defined, required, termUses, Projected.controlUses,
      successors]
  | select c y n =>
    by_cases h : y = n <;>
      simp [capture, h, written, info, pureDef, defined, required, termUses,
        Projected.controlUses, successors] <;> grind

private theorem captures_ok (i : Nat) (xs : List Assignment) (a : SSA.Set) :
    let code := captures w i xs
    (written code).Nodup ∧ (∀ r ∈ written code, i ≤ r) ∧ defined .ret code a := by
  induction xs generalizing i a with
  | nil => simp [captures, written, defined, termUses, Projected.controlUses, successors]
  | cons x xs ih =>
    obtain ⟨nd, _, range, ok⟩ := one_ok (w := w) i x.rhs a
    obtain ⟨unique, later, tail⟩ := ih (i+5) (after a (capture i x.rhs))
    simp only [captures, written, List.filterMap_append]
    refine ⟨List.nodup_append.mpr ⟨nd, unique, ?_⟩, ?_, append_ok ok tail⟩
    · rintro r m _ n rfl
      exact (Nat.not_lt.mpr (later r n)) (range r m).2
    · intro r m
      rcases List.mem_append.mp m with early | late
      · exact (range r early).1
      · exact Nat.le_trans (by omega) (later r late)

private theorem stores_none (i : Nat) (xs : List Assignment) :
    written (stores w i xs) = [] := by
  induction xs generalizing i with
  | nil => rfl
  | cons x xs ih =>
    simp only [stores, written, List.filterMap_cons, info, effect]
    exact ih _

private theorem stores_ok (i : Nat) (xs : List Assignment)
    (ready : ∀ r ∈ written (captures w i xs), a r) : defined .ret (stores w i xs) a := by
  induction xs generalizing i a with
  | nil => simp [stores, defined, termUses, Projected.controlUses, successors]
  | cons x xs ih =>
    have first := (one_ok (w := w) i x.rhs a).2.1
    simp only [captures, written, List.filterMap_append] at ready
    constructor
    · intro r m
      have eq : r = i := by cases w <;> simp_all [required, info, effect]
      exact ready r (List.mem_append_left _ (eq.symm ▸ first))
    · exact ih _ (fun r m => .inl (ready _ (List.mem_append_right _ m)))

theorem valid_ssa (w : Nat) (xs : List Assignment) : SSA.Valid (finite w xs) := by
  constructor
  · intro pc h
    obtain rfl : pc = 0 := List.mem_singleton.mp h
    exact ⟨_, .start⟩
  · have eq : written (code w xs) = written (captures w 0 xs) := by
      have tail := stores_none (w := w) 0 xs
      unfold written at tail
      simp only [code, written, List.filterMap_append, tail, List.append_nil]
    simpa [sites, FiniteUnit.rows, finite, unit, eq] using
      (captures_ok (w := w) 0 xs (fun _ => False)).1
  · intro pc b h
    simp only [finite, unit] at h
    split at h
    · cases h
      exact append_ok (captures_ok 0 xs _).2.2 (stores_ok 0 xs fun _ m => .inr m)
    · contradiction

def input (w : Nat) (xs : List Assignment) : Optimization.Program Unit :=
  ⟨fun _ => finite w xs, fun _ => valid_ssa w xs⟩

theorem source_to_ssa_optimizer (s : State w) (xs : List Assignment) (exposed : List Nat)
    (passes : List Optimization.Pass) :
    let c := interface exposed
    let final := exposed.map (slot s xs)
    observe true (c.view (readout w))
      (c.program (c.optimize true passes (input w xs)).units)
      (memory s) inputs (.finished [.completed request final] (.returned, final)) := by
  intro c final
  rw [← c.all_inputs true (readout w) passes (input w xs) (memory s) inputs]
  exact source_to_optimizer s xs exposed []

theorem source_to_schedule (s : State w) (xs : List Assignment) (exposed : List Nat)
    (out : Optimization.Program Unit)
    (steps : Optimization.Context.Schedule (interface exposed) true (input w xs) out) :
    let c := interface exposed
    let final := exposed.map (slot s xs)
    observe true (c.view (readout w)) (c.program out.units) (memory s) inputs
      (.finished [.completed request final] (.returned, final)) := by
  intro c final
  rw [← c.schedule_sound (readout w) steps (memory s) inputs]
  exact source_to_optimizer s xs exposed []

#print axioms source_to_schedule
#print axioms valid_ssa
#print axioms source_to_ssa_optimizer
end Optimizer.SV.NBA
