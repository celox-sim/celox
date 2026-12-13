import Std

/- Observable behavior of a deterministic machine. A transition can be silent
   or emit several events. A stopped machine has no outgoing transitions. -/
namespace Optimizer.Sir.Trace

variable {S T E R : Type}

inductive Step (S E R : Type) where
  | more (events : List E) (next : S)
  | stop (result : R)

abbrev Machine (S E R : Type) := S → Step S E R

inductive Path (step : Machine S E R) : S → List E → S → Prop where
  | refl (s) : Path step s [] s
  | cons {s t u es rest} (head : step s = .more es t) (tail : Path step t rest u) :
      Path step s (es ++ rest) u

theorem Path.append {step : Machine S E R} {s t u : S} {es fs : List E}
    (a : Path step s es t) (b : Path step t fs u) : Path step s (es ++ fs) u := by
  induction a with
  | refl => exact b
  | cons head _ ih => rw [List.append_assoc]; exact .cons head (ih b)

/-- Prefixes include observations made before a divergent computation.
    Only a complete trace records a result. -/
inductive Observation (E R : Type) where
  | seen (events : List E)
  | finished (events : List E) (result : R)

def observe (step : Machine S E R) (s : S) : Observation E R → Prop
  | .seen es => ∃ more t, Path step s (es ++ more) t
  | .finished es r => ∃ t, Path step s es t ∧ step t = .stop r

def diverges (step : Machine S E R) (s : S) : Prop :=
  ¬ ∃ es r, observe step s (.finished es r)

/-- A single direction is a refinement. Zero matching steps are allowed.
    The reverse direction below prevents silent divergence from being lost. -/
structure Simulation (a : Machine S E R) (b : Machine T E R) (rel : S → T → Prop) : Prop where
  advance : ∀ {s t es s'}, rel s t → a s = .more es s' →
    ∃ t', Path b t es t' ∧ rel s' t'
  finish : ∀ {s t r}, rel s t → a s = .stop r →
    ∃ t', Path b t [] t' ∧ b t' = .stop r

variable {a : Machine S E R} {b : Machine T E R} {rel : S → T → Prop}

theorem Simulation.path (sim : Simulation a b rel) {s s' t es}
    (p : Path a s es s') (h : rel s t) : ∃ t', Path b t es t' ∧ rel s' t' := by
  induction p generalizing t with
  | refl => exact ⟨_, .refl _, h⟩
  | cons head _ ih =>
    obtain ⟨_, first, related⟩ := sim.advance h head
    obtain ⟨_, rest, last⟩ := ih related
    exact ⟨_, first.append rest, last⟩

theorem Simulation.preserves (sim : Simulation a b rel) {s t} (h : rel s t)
    (o : Observation E R) : observe a s o → observe b t o := by
  cases o with
  | seen es =>
    rintro ⟨more, _, p⟩
    obtain ⟨_, q, _⟩ := sim.path p h
    exact ⟨more, _, q⟩
  | finished es r =>
    rintro ⟨_, p, stop⟩
    obtain ⟨_, q, related⟩ := sim.path p h
    obtain ⟨_, silent, result⟩ := sim.finish related stop
    exact ⟨_, by simpa using q.append silent, result⟩

theorem simulation_sound {back : T → S → Prop}
    (ab : Simulation a b rel) (ba : Simulation b a back) {s t}
    (h : rel s t) (k : back t s) : observe a s = observe b t := by
  funext o
  exact propext ⟨ab.preserves h o, ba.preserves k o⟩

theorem divergence_iff {s t} (eq : observe a s = observe b t) :
    diverges a s ↔ diverges b t := by
  unfold diverges
  rw [eq]

/-- Removing a silent transition at the current PC does not change behavior,
    even when its successor loops forever or returns to this PC. -/
theorem silent {s t : S} (h : a s = .more [] t) : observe a s = observe a t := by
  funext o
  apply propext
  cases o with
  | seen es =>
    constructor
    · rintro ⟨more, u, p⟩
      generalize he : es ++ more = xs at p
      cases p with
      | refl => exact ⟨more, _, he.symm ▸ Path.refl t⟩
      | cons head tail =>
        rw [h] at head
        cases head
        exact ⟨more, _, by rw [he]; exact tail⟩
    · rintro ⟨more, _, p⟩
      exact ⟨more, _, Path.cons (es := []) h p⟩
  | finished es r =>
    constructor
    · rintro ⟨_, p, stop⟩
      cases p with
      | refl => rw [h] at stop; contradiction
      | cons head tail =>
        rw [h] at head
        cases head
        exact ⟨_, tail, stop⟩
    · rintro ⟨_, p, stop⟩
      exact ⟨_, .cons h p, stop⟩

/-- Executable evaluator for examples. Fuel exhaustion is inconclusive.
    The definition of equivalence never compares fuel budgets. -/
def eval (step : Machine S E R) : Nat → S → Option (List E × R)
  | 0, _ => none
  | n+1, s =>
    match step s with
    | .stop r => some ([], r)
    | .more es t => (eval step n t).map fun (fs, r) => (es ++ fs, r)

theorem eval_sound {n s es r} (h : eval a n s = some (es, r)) :
    observe a s (.finished es r) := by
  induction n generalizing s es with
  | zero => contradiction
  | succ n ih =>
    cases next : a s with
    | stop result =>
      simp only [eval, next, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      exact ⟨s, .refl _, next⟩
    | more events t =>
      simp only [eval, next] at h
      obtain ⟨⟨fs, value⟩, tail, eq⟩ := Option.map_eq_some_iff.mp h
      cases eq
      obtain ⟨u, p, stop⟩ := ih tail
      exact ⟨u, .cons next p, stop⟩

theorem eval_complete {s es r} (h : observe a s (.finished es r)) :
    ∃ n, eval a n s = some (es, r) := by
  obtain ⟨t, p, result⟩ := h
  induction p with
  | refl => exact ⟨1, by simp [eval, result]⟩
  | cons head _ ih =>
    obtain ⟨n, tail⟩ := ih result
    exact ⟨n + 1, by simp [eval, head, tail]⟩

theorem finished_unique {s es fs r v} (h : observe a s (.finished es r))
    (k : observe a s (.finished fs v)) : es = fs ∧ r = v := by
  obtain ⟨u, p, result⟩ := h
  obtain ⟨t, q, other⟩ := k
  induction p generalizing fs with
  | refl =>
    cases q with
    | refl => rw [result] at other; cases other; exact ⟨rfl, rfl⟩
    | cons head => rw [result] at head; contradiction
  | cons head _ ih =>
    cases q with
    | refl => rw [head] at other; contradiction
    | cons same tail =>
      rw [head] at same
      cases same
      obtain ⟨rfl, rfl⟩ := ih result tail
      exact ⟨rfl, rfl⟩

#print axioms eval_complete
#print axioms eval_sound
#print axioms finished_unique
#print axioms simulation_sound
#print axioms divergence_iff
#print axioms silent
end Optimizer.Sir.Trace
