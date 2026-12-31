

/- Finite dependency graphs for SIR and MIR. A row lists the inputs
   demanded by one output. Multiple incoming edges can contribute rows
   for the same block parameter. A register without a definition is a leaf. -/
namespace Optimizer.Worklist

abbrev Graph (α : Type) := List (α × List α)
variable {α : Type} [DecidableEq α]

def inputs (v : α) : Graph α → List α
  | [] => []
  | (d, src) :: g => (if v = d then src else []) ++ inputs v g

theorem mem_inputs {v x : α} {g : Graph α} :
    x ∈ inputs v g ↔ ∃ src, (v, src) ∈ g ∧ x ∈ src := by
  induction g with
  | nil => simp [inputs]
  | cons row g ih =>
    obtain ⟨d, src⟩ := row
    by_cases h : v = d
    · subst d
      simp [inputs, ih, or_and_right, exists_or]
    · simp [inputs, ih, h]

def Closed (g : Graph α) (live : List α) := ∀ v ∈ live, inputs v g ⊆ live

theorem Closed.row {g : Graph α} {live : List α} (h : Closed g live)
    {d : α} {src : List α} (member : (d, src) ∈ g) (needed : d ∈ live) : src ⊆ live :=
  fun _ hx => h d needed (mem_inputs.mpr ⟨_, member, hx⟩)

/-- SIR tests and inserts on pop. x86-64 marks on push, so the live
    bitmap represents the union of the processed and pending sets. -/
inductive Mode where
  | onPop | onPush

def push (mode : Mode) (done todo : List α) (x : α) : List α :=
  match mode with
  | .onPop => x :: todo
  | .onPush => if x ∈ done ∨ x ∈ todo then todo else x :: todo

def enqueue (mode : Mode) (done todo args : List α) := args.foldl (push mode done) todo

theorem enqueue_mem (m : Mode) (done todo args : List α) (x : α) :
    x ∈ done ∨ x ∈ enqueue m done todo args ↔ x ∈ done ∨ x ∈ todo ∨ x ∈ args := by
  induction args generalizing todo with
  | nil => simp [enqueue]
  | cons a args ih =>
    change x ∈ done ∨ x ∈ enqueue m done (push m done todo a) args ↔ _
    rw [ih, List.mem_cons]
    cases m with
    | onPop => simp only [push, List.mem_cons]; grind only
    | onPush =>
      simp only [push]
      split
      · by_cases e : x = a
        · subst x; grind only
        · grind only
      · simp only [List.mem_cons]; grind only

private theorem enqueue_length (m : Mode) (done todo args : List α) :
    (enqueue m done todo args).length ≤ todo.length + args.length := by
  induction args generalizing todo with
  | nil => simp [enqueue]
  | cons a args ih =>
    specialize ih (push m done todo a)
    have bound : (push m done todo a).length ≤ todo.length + 1 := by
      cases m <;> simp [push]
      split <;> simp
    change (enqueue m done (push m done todo a) args).length ≤ _
    rw [List.length_cons]
    omega

-- Each unseen operand edge can put at most one item on the stack, even
-- for a cyclic graph. Consuming the head thus decreases the total budget.
private def remaining (done : List α) : Graph α → Nat
  | [] => 0
  | (d, src) :: g => (if d ∈ done then 0 else src.length) + remaining done g

private theorem remaining_cons (done : List α) (v : α) (fresh : v ∉ done) (g : Graph α) :
    remaining (v :: done) g + (inputs v g).length = remaining done g := by
  induction g with
  | nil => simp [remaining, inputs]
  | cons row g ih =>
    obtain ⟨d, src⟩ := row
    by_cases h : v = d
    · subst d
      simp [remaining, inputs, fresh]
      omega
    · simp [remaining, inputs, h, Ne.symm h]
      omega

def run (m : Mode) (g : Graph α) (done todo : List α) : List α :=
  match todo with
  | [] => done
  | x :: tail =>
    if x ∈ done then run m g done tail else
    run m g (x :: done) (enqueue m (x :: done) tail (inputs x g))
termination_by remaining done g + todo.length
decreasing_by
  · simp
  · have := remaining_cons done x (by assumption) g
    have := enqueue_length m (x :: done) tail (inputs x g)
    simp only [List.length_cons]
    omega

/-- Structural version for reduction by the kernel. The bound counts
    pending items and all edges of as yet unvisited nodes. -/
private def loop (m : Mode) (g : Graph α) : Nat → List α → List α → List α
  | 0, done, _ | _+1, done, [] => done
  | n+1, done, x::tail =>
    if x ∈ done then loop m g n done tail else
    loop m g n (x :: done) (enqueue m (x :: done) tail (inputs x g))

private theorem complete (m : Mode) (g : Graph α) (done todo : List α) (n : Nat)
    (enough : remaining done g + todo.length ≤ n) :
    loop m g n done todo = run m g done todo := by
  induction n generalizing done todo with
  | zero =>
    cases todo with
    | nil => rw [loop, run]
    | cons => simp at enough
  | succ n ih =>
    cases todo with
    | nil => rw [loop, run]
    | cons x tail =>
      rw [loop, run]
      simp only [List.length_cons] at enough
      split
      · apply ih; omega
      · apply ih
        have := remaining_cons done x (by assumption) g
        have := enqueue_length m (x :: done) tail (inputs x g)
        omega

def mark (m : Mode) (g : Graph α) (roots : List α) :=
  let todo := enqueue m [] [] roots
  loop m g (remaining [] g + todo.length) [] todo

theorem mark_eq_run (m : Mode) (g : Graph α) (roots : List α) :
    mark m g roots = run m g [] (enqueue m [] [] roots) :=
  complete _ _ _ _ _ (Nat.le_refl _)

private theorem run_spec (m : Mode) (g : Graph α) (done todo : List α) :
    let out := run m g done todo
    done ⊆ out ∧ todo ⊆ out ∧
    (∀ x ∈ out, x ∉ done → inputs x g ⊆ out) ∧
    (∀ u, Closed g u → done ⊆ u → todo ⊆ u → out ⊆ u) := by
  fun_induction run m g done todo

  case case1 =>
    exact ⟨fun _ h => h, List.nil_subset _, fun _ h absent => False.elim (absent h),
      fun _ _ sub _ => sub⟩
  case case2 done x tail seen ih =>
    obtain ⟨ds, ts, closed, least⟩ := ih
    exact ⟨ds, List.cons_subset.mpr ⟨ds seen, ts⟩, closed,
      fun u hu d t => least u hu d (List.cons_subset.mp t).2⟩
  case case3 done x tail _ ih =>
    obtain ⟨ds, ts, closed, least⟩ := ih
    have both (y : α) (hy : y ∈ tail ∨ y ∈ inputs x g) :=
      ((enqueue_mem m (x :: done) tail (inputs x g) y).mpr (.inr hy)).elim
        (fun h => ds h) (fun h => ts h)
    refine ⟨(List.cons_subset.mp ds).2, List.cons_subset.mpr
      ⟨(List.cons_subset.mp ds).1, fun y h => both y (.inl h)⟩, ?_, ?_⟩
    · intro y hy new
      by_cases e : y = x
      · subst y; exact fun z hz => both z (.inr hz)
      · exact closed y hy (by simp [e, new])
    · intro u hu d t
      obtain ⟨hx, ht⟩ := List.cons_subset.mp t
      have seen : x :: done ⊆ u := List.cons_subset.mpr ⟨hx, d⟩
      apply least u hu seen
      intro z hz
      rcases (enqueue_mem m (x :: done) tail (inputs x g) z).mp (.inr hz) with old | next | dep
      · exact seen old
      · exact ht next
      · exact hu x hx dep

theorem mark_spec (m : Mode) (g : Graph α) (roots : List α) :
    roots ⊆ mark m g roots ∧ Closed g (mark m g roots) ∧
    ∀ u, Closed g u → roots ⊆ u → mark m g roots ⊆ u := by
  rw [mark_eq_run]
  have first (x : α) : x ∈ enqueue m [] [] roots ↔ x ∈ roots := by
    simpa using enqueue_mem m [] [] roots x
  obtain ⟨_, seed, closed, least⟩ := run_spec m g [] (enqueue m [] [] roots)
  exact ⟨fun k h => seed ((first k).mpr h), fun k h => closed k h (by simp),
    fun u hu sub => least u hu (List.nil_subset _) (fun k hk => sub ((first k).mp hk))⟩

/-- Stack discipline and the time at which duplicates are discarded
    cannot affect the set retained by a sweep. -/
theorem same_live (g : Graph α) (roots : List α) (r : α) :
    r ∈ mark .onPush g roots ↔ r ∈ mark .onPop g roots := by
  obtain ⟨pa, ca, la⟩ := mark_spec .onPush g roots
  obtain ⟨pb, cb, lb⟩ := mark_spec .onPop g roots
  exact ⟨fun h => la _ cb pb h, fun h => lb _ ca pa h⟩

#print axioms mark_eq_run
#print axioms mark_spec
#print axioms same_live
end Optimizer.Worklist

/- Compilers index a definition by destination. The specification lists
   dependency rows. Establish when the two lookups give the same operands. -/
namespace Optimizer.Worklist

variable {α : Type} [DecidableEq α]

/-- A left fold models overwriting an existing slot on insertion. -/
def table (g : Graph α) : α → Option (List α) :=
  g.foldl (fun acc row k => if k = row.1 then some row.2 else acc k) (fun _ => none)

private theorem fold_lookup (k : α) (g : Graph α) (acc : α → Option (List α))
    (fresh : k ∉ g.map Prod.fst) :
    g.foldl (fun t row x => if x = row.1 then some row.2 else t x) acc k = acc k := by
  induction g generalizing acc with
  | nil => rfl
  | cons row g ih =>
    simp only [List.map_cons, List.mem_cons, not_or] at fresh
    simp only [List.foldl_cons, ih _ fresh.2, if_neg fresh.1]

theorem lookup_none {k : α} {g : Graph α} (absent : k ∉ g.map Prod.fst) : table g k = none :=
  fold_lookup k g _ absent

theorem lookup_row {k : α} {src : List α} {g : Graph α} (ssa : (g.map Prod.fst).Nodup)
    (h : (k, src) ∈ g) : table g k = some src := by
  induction g with
  | nil => contradiction
  | cons row g ih =>
    obtain ⟨fresh, nd⟩ := List.nodup_cons.mp ssa
    rcases List.mem_cons.mp h with rfl | later
    · unfold table
      simp only [List.foldl_cons, fold_lookup _ _ _ fresh, ↓reduceIte]
    · have ne : k ≠ row.1 := fun e => fresh (e ▸ List.mem_map.mpr ⟨_, later, rfl⟩)
      have congr (rs : Graph α) (a b : α → Option (List α)) (eq : a k = b k) :
          rs.foldl (fun t row x => if x = row.1 then some row.2 else t x) a k =
          rs.foldl (fun t row x => if x = row.1 then some row.2 else t x) b k := by
        induction rs generalizing a b with
        | nil => exact eq
        | cons r rs rest => exact rest _ _ (by simp [eq])
      exact (congr g _ (fun _ => none) (by simp [ne])).trans (ih nd later)

theorem inputs_none {k : α} {g : Graph α} (absent : k ∉ g.map Prod.fst) : inputs k g = [] := by
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro r hr
  obtain ⟨src, h, _⟩ := mem_inputs.mp hr
  exact absent (List.mem_map.mpr ⟨_, h, rfl⟩)

theorem lookup_eq (g : Graph α) (ssa : (g.map Prod.fst).Nodup) (k : α) :
    (table g k).getD [] = inputs k g := by
  induction g with
  | nil => rfl
  | cons row g ih =>
    obtain ⟨d, src⟩ := row
    obtain ⟨fresh, nd⟩ := List.nodup_cons.mp ssa
    by_cases eq : k = d
    · subst d
      rw [lookup_row ssa List.mem_cons_self, inputs, inputs_none fresh]
      simp
    · simp only [inputs, if_neg eq, List.nil_append]
      rw [← ih nd]
      by_cases present : k ∈ g.map Prod.fst
      · obtain ⟨⟨_, src⟩, h, rfl⟩ := List.mem_map.mp present
        rw [lookup_row ssa (List.mem_cons_of_mem _ h), lookup_row nd h]
      · rw [lookup_none (by simp [eq, present]), lookup_none present]

theorem inputs_append (k : α) (a b : Graph α) :
    inputs k (a ++ b) = inputs k a ++ inputs k b := by
  induction a with
  | nil => rfl
  | cons row a ih =>
    obtain ⟨d, src⟩ := row
    simp [inputs, ih, List.append_assoc]

/-- SIR looks up the instruction first and consults the parameter table
    only on a miss. The parameter table can have many rows per key. -/
theorem lookup_or_inputs (defs params : Graph α) (unique : (defs.map Prod.fst).Nodup)
    (disjoint : ∀ k ∈ defs.map Prod.fst, k ∉ params.map Prod.fst) (k : α) :
    (table defs k).getD (inputs k params) = inputs k (defs ++ params) := by
  rw [inputs_append]
  by_cases member : k ∈ defs.map Prod.fst
  · rw [inputs_none (disjoint k member), List.append_nil, lookup_eq defs unique]
  · rw [lookup_none member, inputs_none member]
    rfl

#print axioms lookup_eq
#print axioms lookup_or_inputs
end Optimizer.Worklist
