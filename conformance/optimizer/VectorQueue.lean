

/- One column of a finite dataflow problem, with independent Boolean
   cells. Starting at false computes the least fixed point. Starting at
   true computes the greatest one, preserving live-on-exit bits on paths
   that do not leave a cycle. No bound on the length of execution. -/
namespace Optimizer.BooleanFlow

abbrev Bits := Nat → Bool
abbrev Transfer := Bits → Bits

def Le (s t : Bits) := ∀ k, s k → t k
def Monotone (f : Transfer) := ∀ s t, Le s t → Le (f s) (f t)

def advance (init : Bool) (s t : Bits) := ∀ k, s k ≠ init → t k ≠ init

def step (keys : List Nat) (init : Bool) (f : Transfer) (s : Bits) : Bits :=
  fun k => if k ∈ keys then f s k else init

def iter (keys : List Nat) (init : Bool) (f : Transfer) : Nat → Bits
  | 0 => fun _ => init
  | n+1 => step keys init f (iter keys init f n)

def solve (keys : List Nat) (init : Bool) (f : Transfer) := iter keys init f keys.length

variable {keys : List Nat} {init : Bool} {f : Transfer} {s t : Bits}

theorem mono (h : Monotone f) (a : advance init s t) : advance init (f s) (f t) := by
  cases init with
  | false =>
    simp only [advance, Bool.not_eq_false] at a ⊢
    exact h _ _ a
  | true =>
    have inv : Le t s := by
      intro i hi
      by_cases v : s i
      · exact v
      · exact False.elim (a i v hi)
    exact fun _ m k => m (h _ _ inv _ k)

theorem increasing (h : Monotone f) (keys : List Nat) (init : Bool) (n : Nat) :
    advance init (iter keys init f n) (iter keys init f (n+1)) := by
  induction n with
  | zero => exact fun _ m => False.elim (m rfl)
  | succ n ih =>
    intro k
    rw [iter, iter, step, step]
    by_cases m : k ∈ keys
    · rw [if_pos m, if_pos m]
      exact mono h ih k
    · simp [m]

def active (keys : List Nat) (init : Bool) (s : Bits) := keys.filter (fun k => s k != init)

theorem subset (a : advance init s t) (keys : List Nat) :
    (active keys init s).Sublist (active keys init t) := by
  induction keys with
  | nil => exact .slnil
  | cons i xs ih =>
    simp only [active, List.filter_cons, bne_iff_ne]
    by_cases m : s i ≠ init
    · rw [if_pos m, if_pos (a i m)]; exact ih.cons_cons _
    · rw [if_neg m]; split
      · exact ih.cons _
      · exact ih

theorem changed (a : advance init s t) (outside : ∀ k, k ∉ keys → s k = t k) (ne : s ≠ t) :
    (active keys init s).length < (active keys init t).length := by
  have sub := subset a keys
  apply Nat.lt_of_le_of_ne sub.length_le
  intro eq
  have same := sub.length_eq.mp eq
  apply ne
  funext k
  by_cases m : k ∈ keys
  · have iff : s k ≠ init ↔ t k ≠ init := by
      simpa [active, m] using (show k ∈ active keys init s ↔ k ∈ active keys init t by rw [same])
    cases init <;> cases hs : s k <;> cases ht : t k <;> simp_all
  · exact outside k m

theorem progress (h : Monotone f) (n : Nat)
    (ne : iter keys init f n ≠ iter keys init f (n+1)) :
    n+1 ≤ (active keys init (iter keys init f (n+1))).length := by
  have inc := changed (keys := keys) (increasing h keys init n) (fun k m => by
    cases n <;> simp [iter, step, m]) ne
  induction n with
  | zero => omega
  | succ n ih =>
    have old : iter keys init f n ≠ iter keys init f (n+1) := by
      intro eq
      exact ne (congrArg (step keys init f) eq)
    have lower := ih old (changed (keys := keys) (increasing h keys init n) (fun k m => by
      cases n <;> simp [iter, step, m]) old)
    omega

theorem fixed (h : Monotone f) (keys : List Nat) (init : Bool) :
    step keys init f (solve keys init f) = solve keys init f := by
  symm
  change iter keys init f keys.length = iter keys init f (keys.length+1)
  apply Classical.byContradiction
  intro ne
  have n := progress h _ ne
  have lt : (active keys init (iter keys init f (keys.length+1))).length ≤ keys.length :=
    List.filter_sublist.length_le
  omega

theorem value (h : Monotone f) (init : Bool) {k : Nat} (m : k ∈ keys) :
    solve keys init f k = f (solve keys init f) k := by
  exact (congrFun (fixed h keys init) k).symm.trans (if_pos m)

#print axioms increasing
#print axioms changed
#print axioms progress
#print axioms fixed
#print axioms value
end Optimizer.BooleanFlow

/- An asynchronous predecessor worklist computes the same result as the
   bounded column iteration. A queue entry may represent a change in some
   other column. Redundant visits and duplicate suppression are permitted. -/
namespace Optimizer.BooleanFlow

variable {keys : List Nat} {init : Bool} {f : Transfer} {s t z : Bits}

theorem advance.refl (init : Bool) (s : Bits) : advance init s s := fun _ => id

theorem advance.trans (a : advance init s t) (b : advance init t z) :
    advance init s z := fun _ m => b _ (a _ m)

theorem advance.antisymm (a : advance init s t) (b : advance init t s) : s = t := by
  funext i
  specialize a i
  specialize b i
  cases init <;> cases hs : s i <;> cases ht : t i <;> simp_all

theorem extremal (h : Monotone f) (eq : step keys init f t = t) :
    advance init (solve keys init f) t := by
  have lower (n : Nat) : advance init (iter keys init f n) t := by
    induction n with
    | zero => exact fun _ m => False.elim (m rfl)
    | succ n ih =>
      intro k m
      rw [iter, step] at m
      split at m
      · rename_i inside
        have done : t k = f t k := (congrFun eq k).symm.trans (if_pos inside)
        rw [done]
        exact mono h ih k m
      · contradiction
  exact lower _

def update (f : Transfer) (s : Bits) (b : Nat) : Bits :=
  fun k => if k = b then f s b else s k

/-- All blocks that can depend on b occur among its predecessors. -/
def Depends (f : Transfer) (pred : Nat → List Nat) :=
  ∀ s b k, k ∉ pred b → f (update f s b) k = f s k

inductive Drains (keys : List Nat) (pred : Nat → List Nat) (f : Transfer) :
    Bits → List Nat → Bits → Prop where
  | nil (s : Bits) : Drains keys pred f s [] s
  | pop {b : Nat} {s z : Bits} {tail todo : List Nat}
      (known : b ∈ keys) (pending : tail ⊆ todo)
      (queue : f s b ≠ s b → pred b ⊆ todo)
      (rest : Drains keys pred f (update f s b) todo z) :
      Drains keys pred f s (b :: tail) z

structure Invariant (keys : List Nat) (init : Bool) (f : Transfer) (s : Bits) (todo : List Nat) :
    Prop where
  other : ∀ k, k ∉ keys → s k = init
  checked : ∀ k ∈ keys, k ∉ todo → s k = f s k
  bounded : advance init s (solve keys init f)
  moving : advance init s (step keys init f s)

variable {pred : Nat → List Nat} {todo tail : List Nat} {b : Nat}

theorem start (all : keys ⊆ todo) : Invariant keys init f (fun _ => init) todo :=
  ⟨fun _ _ => rfl, fun _ m absent => False.elim (absent (all m)),
    fun _ m => False.elim (m rfl), fun _ m => False.elim (m rfl)⟩

theorem Invariant.pop (h : Invariant keys init f s (b :: tail))
    (m : Monotone f) (dep : Depends f pred) (known : b ∈ keys)
    (pending : tail ⊆ todo) (queue : f s b ≠ s b → pred b ⊆ todo) :
    Invariant keys init f (update f s b) todo := by
  have moved : advance init s (update f s b) := by
    intro k old
    by_cases eq : k = b
    · subst k
      simpa [update, step, known] using h.moving b old
    · simpa [update, eq] using old
  constructor
  · intro k outside
    have ne : k ≠ b := fun eq => outside (eq.symm ▸ known)
    simp [update, ne, h.other k outside]
  · intro k inside left
    have stable : f (update f s b) k = f s k := by
      by_cases unchanged : f s b = s b
      · have eq : update f s b = s := by
          funext j; by_cases hj : j = b <;> simp [update, hj, unchanged]
        rw [eq]
      · exact dep s b k (fun affected => left (queue unchanged affected))
    rw [stable, update]
    split
    · subst k; rfl
    · rename_i ne
      exact h.checked k inside (fun mem => left (pending ((List.mem_cons.mp mem).resolve_left ne)))
  · intro k live
    by_cases eq : k = b
    · subst k
      rw [value m init known]
      exact mono m h.bounded b (by simpa [update] using live)
    · exact h.bounded k (by simpa [update, eq] using live)
  · intro k live
    rw [step]
    split
    · rename_i inside
      apply mono m moved k
      by_cases eq : k = b
      · subst k; simpa [update] using live
      · have prev := h.moving k (by simpa [update, eq] using live)
        simpa [step, inside] using prev
    · rename_i outside
      have ne : k ≠ b := fun eq => outside (eq.symm ▸ known)
      simp [update, ne, h.other k outside] at live

theorem drained (h : Monotone f) (dep : Depends f pred)
    (run : Drains keys pred f s todo z) (inv : Invariant keys init f s todo) :
    z = solve keys init f := by
  induction run with
  | nil s =>
    apply inv.bounded.antisymm
    apply extremal h
    funext k
    by_cases m : k ∈ keys
    · exact (if_pos m).trans (inv.checked k m (by simp)).symm
    · exact (if_neg m).trans (inv.other k m).symm
  | pop known pending queue _ ih => exact ih (inv.pop h dep known pending queue)

#print axioms extremal
#print axioms start
#print axioms Invariant.pop
#print axioms drained
end Optimizer.BooleanFlow

/- A single queue revisits all columns of a row together. A column
   projection can stutter during a visit. In that case the re-enqueue
   condition in Drains is vacuous for this column. -/
namespace Optimizer.VectorQueue
open BooleanFlow

abbrev Table (α : Type) := Nat → α
abbrev Rules (α : Type) := Table α → Table α
variable {α : Type} {keys todo : List Nat} {pred : Nat → List Nat} {F : Rules α}
  {s t : Table α}

def put (F : Rules α) (s : Table α) (b : Nat) : Table α :=
  fun k => if k = b then F s b else s k

inductive Run (keys : List Nat) (pred : Nat → List Nat) (F : Rules α) :
    Table α → List Nat → Table α → Prop where
  | nil (s : Table α) : Run keys pred F s [] s
  | pop {b : Nat} {s t : Table α} {tail todo : List Nat}
      (known : b ∈ keys) (pending : tail ⊆ todo)
      (queue : F s b ≠ s b → pred b ⊆ todo)
      (rest : Run keys pred F (put F s b) todo t) :
      Run keys pred F s (b :: tail) t

theorem project (run : Run keys pred F s todo t)
    (column : Table α → Bits) (f : Transfer) (inv : Table α → Prop)
    (start : inv s) (preserve : ∀ x b, inv x → inv (put F x b))
    (commute : ∀ x b, inv x → column (put F x b) = update f (column x) b) :
    Drains keys pred f (column s) todo (column t) := by
  induction run with
  | nil => exact .nil _
  | @pop b x y tail next known pending queue _ ih =>
    refine .pop known pending (fun change => queue ?_) ?_
    · intro same
      have nop : put F x b = x := by
        funext j
        by_cases eq : j = b <;> simp [put, eq, same]
      have h := congrFun (commute _ b start) b
      rw [nop] at h
      exact change (by simpa [update] using h.symm)
    · rw [← commute _ _ start]
      exact ih (preserve _ _ start)

#print axioms project
end Optimizer.VectorQueue

/- Finite progress for a shared queue. A row change marks at least
   one previously unchanged cell. On visits that do not change a cell,
   the head is permanently popped until a later change. -/
namespace Optimizer.VectorQueue
variable {α : Type}

abbrev Row (α : Type) := α → Bool

def Moves (z x y : Row α) := ∀ a, x a ≠ z a → y a ≠ z a

theorem Moves.refl (z x : Row α) : Moves z x x := fun _ => id

theorem Moves.trans {z x y t : Row α} (h : Moves z x y) (k : Moves z y t) :
    Moves z x t := fun _ m => k _ (h _ m)

theorem Moves.equal {z x y : Row α} (h : Moves z x y) (a : α) (ne : x a ≠ z a) :
    y a = x a := by
  have diff := h a ne
  cases hx : x a <;> cases hy : y a <;> cases hz : z a <;> simp_all

def Increasing (z : Row α) (s t : Table (Row α)) := ∀ j, Moves z (s j) (t j)

def Bounded (cols : List α) (s : Table (Row α)) (z : Row α) :=
  ∀ k i, i ∉ cols → s k i = z i

def marked (cells : List (Nat × α)) (z : Row α) (s : Table (Row α)) :=
  cells.filter fun (k,i) => s k i != z i

variable {s t : Table (Row α)} {z : Row α} {keys : List Nat} {cols : List α}

theorem grows (cells : List (Nat × α)) (inc : Increasing z s t) :
    (marked cells z s).Sublist (marked cells z t) := by
  induction cells with
  | nil => exact .slnil
  | cons item xs ih =>
    obtain ⟨k, i⟩ := item
    simp only [marked, List.filter_cons, bne_iff_ne]
    by_cases m : s k i ≠ z i
    · rw [if_pos m, if_pos (inc k i m)]; exact ih.cons_cons _
    · rw [if_neg m]; split
      · exact ih.cons _
      · exact ih

def grid (keys : List Nat) (cols : List α) :=
  keys.flatMap fun k => cols.map (fun i => (k,i))

@[simp] theorem mem_grid {k : Nat} {i : α} : (k,i) ∈ grid keys cols ↔ k ∈ keys ∧ i ∈ cols := by
  simp [grid]

def remaining (keys : List Nat) (cols : List α) (z : Row α) (s : Table (Row α)) :=
  (grid keys cols).length - (marked (grid keys cols) z s).length

theorem progress (inc : Increasing z s t) (hs : Bounded cols s z) (ht : Bounded cols t z)
    (k : Nat) (m : k ∈ keys) (ne : t k ≠ s k) :
    remaining keys cols z t < remaining keys cols z s := by
  have sub := grows (grid keys cols) inc
  have lt : (marked (grid keys cols) z s).length < (marked (grid keys cols) z t).length := by
    apply Nat.lt_of_le_of_ne sub.length_le
    intro eq
    have same := sub.length_eq.mp eq
    apply ne
    funext i
    by_cases inside : i ∈ cols
    · have iff : s k i ≠ z i ↔ t k i ≠ z i := by
        simpa [marked, m, inside] using
          (show (k,i) ∈ marked (grid keys cols) z s ↔
            (k,i) ∈ marked (grid keys cols) z t by rw [same])
      by_cases changed : s k i ≠ z i
      · exact (inc k).equal i changed
      · exact (Classical.byContradiction (mt iff.mpr changed)).trans (Classical.byContradiction changed).symm
    · rw [ht k i inside, hs k i inside]
  have cap : (marked (grid keys cols) z t).length ≤ (grid keys cols).length :=
    List.filter_sublist.length_le
  unfold remaining
  omega

#print axioms grows
#print axioms progress
end Optimizer.VectorQueue

namespace Optimizer.VectorQueue

variable {α : Type} {keys todo : List Nat} {cols : List α} {pred : Nat → List Nat}
  {F : Rules (Row α)} {s : Table (Row α)} {z : Row α} {ok : Row α → Prop}

structure Finite (F : Rules (Row α)) (z : Row α) (cols : List α) (ok : Row α → Prop) : Prop where
  base : ok z
  safe : ∀ x, (∀ j, ok (x j)) → ∀ k, ok (F x k)
  closed : ∀ x, Bounded cols x z → Bounded cols (F x) z
  monotone : ∀ x y, (∀ j, ok (x j)) → (∀ j, ok (y j)) →
    Increasing z x y → Increasing z (F x) (F y)

structure Ready (F : Rules (Row α)) (z : Row α) (cols : List α) (ok : Row α → Prop)
    (s : Table (Row α)) : Prop where
  legal : ∀ j, ok (s j)
  bounded : Bounded cols s z
  moves : Increasing z s (F s)

theorem Ready.start (h : Finite F z cols ok) : Ready F z cols ok (fun _ => z) :=
  ⟨fun _ => h.base, fun _ _ _ => rfl, fun _ _ ne => False.elim (ne rfl)⟩

theorem Ready.inc (r : Ready F z cols ok s) (k : Nat) : Increasing z s (put F s k) := by
  intro j
  by_cases eq : j = k
  · subst j
    simpa only [put, ↓reduceIte] using r.moves k
  · simpa only [put, if_neg eq] using Moves.refl z (s j)

theorem Ready.next (r : Ready F z cols ok s) (h : Finite F z cols ok) (k : Nat) :
    Ready F z cols ok (put F s k) := by
  have legal : ∀ j, ok (put F s k j) := by
    intro j
    unfold put
    split
    · exact h.safe s r.legal _
    · exact r.legal _
  refine ⟨legal, ?_, ?_⟩
  · intro j i outside
    unfold put
    split
    · exact h.closed s r.bounded _ _ outside
    · exact r.bounded _ _ outside
  · intro j
    have next := h.monotone _ _ r.legal legal (r.inc k) j
    by_cases eq : j = k
    · subst j
      simpa only [put, ↓reduceIte] using next
    · exact Moves.trans (show Moves z (put F s k j) (F s j) by
        simpa only [put, if_neg eq] using r.moves j) next

/-- The policy may push at the back, deduplicate, or reorder visits. -/
structure Policy where
  merge : List Nat → List Nat → List Nat
  members : ∀ a b, ∀ j, j ∈ merge a b ↔ j ∈ a ∨ j ∈ b

inductive Follows (p : Policy) (keys : List Nat) (pred : Nat → List Nat) (F : Rules (Row α)) :
    Table (Row α) → List Nat → Table (Row α) → Prop where
  | nil (s : Table (Row α)) : Follows p keys pred F s [] s
  | same {s t : Table (Row α)} {k : Nat} {tail : List Nat}
      (m : k ∈ keys) (eq : F s k = s k) (rest : Follows p keys pred F s tail t) :
      Follows p keys pred F s (k :: tail) t
  | change {s t : Table (Row α)} {k : Nat} {tail : List Nat}
      (m : k ∈ keys) (ne : F s k ≠ s k)
      (rest : Follows p keys pred F (put F s k) (p.merge tail (pred k)) t) :
      Follows p keys pred F s (k :: tail) t

theorem Follows.run {p : Policy} {t : Table (Row α)} (r : Follows p keys pred F s todo t) :
    Run keys pred F s todo t := by
  induction r with
  | nil => exact .nil _
  | @same x _ k _ m eq _ ih =>
    have equal : put F x k = x := by
      funext j
      by_cases hit : j = k <;> simp [put, hit, eq]
    exact .pop m (List.Subset.refl _) (fun diff => False.elim (diff eq))
      (by rw [equal]; exact ih)
  | change m _ _ ih =>
    exact .pop m (fun _ h => (p.members _ _ _).mpr (.inl h))
      (fun _ _ h => (p.members _ _ _).mpr (.inr h)) ih

theorem finish (p : Policy) (h : Finite F z cols ok) (edges : ∀ k, pred k ⊆ keys)
    (s : Table (Row α)) (todo : List Nat) (r : Ready F z cols ok s) (inside : todo ⊆ keys) :
    ∃ t, Follows p keys pred F s todo t := by
  cases todo with
  | nil => exact ⟨_, .nil _⟩
  | cons k tail =>
    have member : k ∈ keys := inside List.mem_cons_self
    have sub : tail ⊆ keys := fun _ m => inside (List.mem_cons_of_mem _ m)
    have next := r.next h k
    by_cases same : F s k = s k
    · obtain ⟨t, run⟩ := finish p h edges s tail r sub
      exact ⟨_, .same member same run⟩
    · have less := progress (r.inc k) r.bounded next.bounded k member (by simpa [put] using same)
      have bound : p.merge tail (pred k) ⊆ keys := by
        intro j m
        exact ((p.members _ _ _).mp m).elim (fun e => sub e) (fun e => edges _ e)
      obtain ⟨t, run⟩ := finish p h edges (put F s k) (p.merge tail (pred k)) next bound
      exact ⟨_, .change member same run⟩
termination_by (remaining keys cols z s, todo.length)
decreasing_by
  all_goals decreasing_tactic

#print axioms Ready.start
#print axioms Ready.next
#print axioms Follows.run
#print axioms finish
end Optimizer.VectorQueue
