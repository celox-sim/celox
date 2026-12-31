import Projected
import SirVisibility

/- Descending enumeration of one address's BTreeMap. Sorting and
   deduplicating the removal keys do not change membership. -/
namespace Optimizer.Sir.Execution.Forwarding

structure Entry where
  off : Nat
  bits : Nat
  src : Nat
  deriving DecidableEq

def Entry.stop (p : Entry) := p.off + p.bits
def before (p q : Entry) := p.stop ≤ q.off
def disjoint (p q : Entry) := before p q ∨ before q p
abbrev Index := List Entry

structure Ordered (t : Index) : Prop where
  order : t.Pairwise (fun hi lo => before lo hi)
  active : ∀ x ∈ t, 0 < x.bits

def previous (t : Index) (k : Nat) := t.find? (fun p => decide (p.off ≤ k))

def remove (t : Index) (p q : Entry) : Bool :=
  ((previous t p.off).any fun x =>
    x.off == q.off && Projected.previousStore x.off x.bits p.off) ||
    decide (p.off ≤ q.off ∧ q.off < p.stop)

variable {t : Index} {p q : Entry} {k : Nat}

theorem prior {x : Entry} (hit : previous t k = some x) : x ∈ t ∧ x.off ≤ k := by
  unfold previous at hit
  exact ⟨List.mem_of_find?_eq_some hit, by simpa using List.find?_some hit⟩

theorem predecessor (ord : Ordered t) (mem : q ∈ t) (lo : q.off ≤ k) (hi : k < q.stop) :
    previous t k = some q := by
  induction t with
  | nil => contradiction
  | cons x xs ih =>
    rw [previous, List.find?_cons]
    rcases List.mem_cons.mp mem with rfl | m
    · simp [lo]
    · have top := (List.pairwise_cons.mp ord.order).1 _ m
      have lt := Nat.lt_of_lt_of_le hi top
      rw [decide_eq_false (Nat.not_le.mpr lt)]
      exact ih ⟨(List.pairwise_cons.mp ord.order).2,
        fun p hp => ord.active p (List.mem_cons_of_mem _ hp)⟩ m

theorem unique (ord : Ordered t) (p q : Entry) (hp : p ∈ t) (hq : q ∈ t)
    (same : p.off = q.off) : p = q := by
  have pos := ord.active _ hp
  have pos' := ord.active _ hq
  have a := predecessor ord hp (Nat.le_refl _) (by unfold Entry.stop; omega)
  have b := predecessor ord hq (Nat.le_refl _) (by unfold Entry.stop; omega)
  rw [same, b] at a
  exact (Option.some.inj a).symm

theorem removed (ord : Ordered t) (pos : 0 < p.bits) (mem : q ∈ t) :
    remove t p q = true ↔ ¬disjoint p q := by
  have nq := ord.active _ mem
  simp only [remove, Bool.or_eq_true, Option.any_eq_true, Bool.and_eq_true,
    beq_iff_eq, Projected.previous_store, decide_eq_true_eq]
  unfold disjoint before Entry.stop
  constructor
  · rintro (⟨x, hit, same, lt⟩ | right)
    · obtain ⟨hx, lo⟩ := prior hit
      cases unique ord _ _ hx mem same
      omega
    · omega
  · intro overlap
    by_cases lo : q.off ≤ p.off
    · exact .inl ⟨q, predecessor ord mem lo (by unfold Entry.stop; omega), rfl, by omega⟩
    · exact .inr (by omega)

def insert (t : Index) (p : Entry) :=
  let kept := t.filter (fun q => !remove t p q)
  kept.filter (fun q => decide (p.off < q.off)) ++
    p :: kept.filter (fun q => decide (q.off < p.off))

theorem member (ord : Ordered t) (pos : 0 < p.bits) :
    q ∈ insert t p ↔ q = p ∨ q ∈ t ∧ disjoint p q := by
  simp only [insert, List.mem_append, List.mem_filter, List.mem_cons, Bool.not_eq_true',
    decide_eq_true_eq]
  by_cases mem : q ∈ t
  · have live := removed ord pos mem
    have act := ord.active q mem
    unfold disjoint before Entry.stop at *
    cases result : remove t p q <;> rw [result] at live <;> simp [mem] at * <;> grind
  · simp [mem]

#print axioms prior
#print axioms predecessor
#print axioms unique
#print axioms removed
#print axioms member
end Optimizer.Sir.Execution.Forwarding

namespace Optimizer.Sir.Execution.Forwarding
variable {t : Index} {p q : Entry} {k n limit : Nat}

theorem Ordered.filter (ord : Ordered t) (f : Entry → Bool) : Ordered (t.filter f) :=
  ⟨ord.order.filter _, fun _ h => ord.active _ (List.mem_filter.mp h).1⟩

theorem Ordered.inserted (ord : Ordered t) (pos : 0 < p.bits) : Ordered (insert t p) := by
  constructor
  · let kept := t.filter (fun q => !remove t p q)
    have ordered := (ord.filter (fun q => !remove t p q)).order
    have apart (q : Entry) (mem : q ∈ kept) : disjoint p q := by
      obtain ⟨m, good⟩ := List.mem_filter.mp mem
      apply Classical.byContradiction
      intro clash
      rw [(removed ord pos m).mpr clash] at good
      contradiction
    have upper (q) (mem : q ∈ kept.filter (fun q => decide (p.off < q.off))) : before p q := by
      obtain ⟨m, lt⟩ := List.mem_filter.mp mem
      have h := apart q m
      unfold disjoint before Entry.stop at *
      simp only [decide_eq_true_eq] at lt
      omega
    have lower (q) (mem : q ∈ kept.filter (fun q => decide (q.off < p.off))) : before q p := by
      obtain ⟨m, lt⟩ := List.mem_filter.mp mem
      have h := apart q m
      unfold disjoint before Entry.stop at *
      simp only [decide_eq_true_eq] at lt
      omega
    refine List.pairwise_append.mpr ⟨ordered.filter _, List.pairwise_cons.mpr ⟨lower,
      ordered.filter _⟩, ?_⟩
    intro x a y b
    have hi := upper x a
    rcases List.mem_cons.mp b with rfl | m
    · exact hi
    · have lo := lower _ m
      unfold before Entry.stop at *
      omega
  · intro q m
    rcases (member ord pos).mp m with rfl | ⟨mem,_⟩
    · exact pos
    · exact ord.active _ mem

/-- On an unrepresentable Store drop the object table. On an
    unrepresentable Load do not substitute a register. -/
def put (limit : Nat) (t : Index) (k n x : Nat) : Index :=
  if k + n ≤ limit then
    if n = 0 then t else insert t ⟨k,n,x⟩
  else []

def find (limit : Nat) (t : Index) (k n : Nat) : Option Entry :=
  if k + n ≤ limit then
    (previous t k).filter fun e => Projected.coversLoad e.off e.bits (k+n)
  else none

structure Bounded (limit : Nat) (t : Index) : Prop extends Ordered t where
  endAt : ∀ q ∈ t, q.stop ≤ limit

theorem empty (limit : Nat) : Bounded limit [] where
  order := .nil
  active := by simp
  endAt := by simp

theorem Bounded.filter (h : Bounded limit t) (f : Entry → Bool) : Bounded limit (t.filter f) :=
  ⟨h.toOrdered.filter f, fun _ m => h.endAt _ (List.mem_filter.mp m).1⟩

theorem Bounded.put (h : Bounded limit t) (k n x : Nat) :
    Bounded limit (Forwarding.put limit t k n x) := by
  unfold Forwarding.put
  split
  · rename_i fit
    split
    · exact h
    · have ok : 0 < (Entry.mk k n x).bits := by simp; omega
      refine ⟨h.inserted ok, ?_⟩
      intro q m
      rcases (member h.toOrdered ok).mp m with eq | ⟨mem,_⟩
      · cases eq; exact fit
      · exact h.endAt _ mem
  · exact empty _

theorem found (hit : find limit t k n = some p) : p ∈ t ∧ p.off ≤ k ∧ k+n ≤ p.stop := by
  unfold find at hit
  split at hit
  · obtain ⟨prev, test⟩ := Option.filter_eq_some_iff.mp hit
    exact ⟨(prior prev).1, (prior prev).2, (Projected.covers_load ..).mp test⟩
  · contradiction

theorem complete (h : Bounded limit t) (m : p ∈ t) (pos : 0 < n)
    (lo : p.off ≤ k) (hi : k + n ≤ p.stop) : find limit t k n = some p := by
  rw [find, if_pos (Nat.le_trans hi (h.endAt _ m)), Option.filter_eq_some_iff]
  exact ⟨predecessor h.toOrdered m lo (by omega), (Projected.covers_load ..).mpr hi⟩

#print axioms Ordered.inserted
#print axioms Bounded.put
#print axioms found
#print axioms complete
end Optimizer.Sir.Execution.Forwarding

/- One pass over each block, carrying a table of available expressions.
   A transformation can introduce operands from the table. It must justify
   both the values and their availability at this use. -/
namespace Optimizer.Sir.Execution
open SSA Dce

variable {w : Nat → Nat} {T : Type} {sg : Nat → Bool} {four : Bool}

abbrev afterDef (a : SSA.Set) (i : Instruction w) : SSA.Set :=
  fun r => a r ∨ (info i).dst = some r

structure Scan (w : Nat → Nat) (sg : Nat → Bool) (T : Type) (four : Bool) where
  empty : T
  advance : T → Instruction w → T
  rewrite : T → Instruction w → Instruction w
  valid : T → SSA.Set → Frame w → Prop
  start : ∀ a s, valid empty a s
  dest : ∀ t i, (info (rewrite t i)).dst = (info i).dst
  step : ∀ t a s i, valid t a s → (∀ r ∈ required i, a r) →
    execute four sg (rewrite t i) s = execute four sg i s ∧
    (∀ r ∈ required (rewrite t i), a r) ∧
    valid (advance t i) (afterDef a i) (execute four sg i s).2.1

namespace Scan
variable (f : Scan w sg T four)

def run : T → Code w → Code w
  | _, [] => []
  | t, i :: xs => f.rewrite t i :: run (f.advance t i) xs

theorem definitions (xs : Code w) (t : T) : written (f.run t xs) = written xs := by
  induction xs generalizing t with
  | nil => rfl
  | cons i xs ih =>
    simp only [run, written, List.filterMap_cons, f.dest]
    unfold written at ih
    rw [ih]

theorem same (xs : Code w) {t : T} {a : SSA.Set} {s : Frame w}
    (ok : f.valid t a s) (all : ∀ r, a r) :
    body four sg xs s = body four sg (f.run t xs) s := by
  induction xs generalizing t a s with
  | nil => rfl
  | cons i xs ih =>
    obtain ⟨eq, _, next⟩ := f.step _ _ _ i ok (fun r _ => all r)
    simp only [run, body, eq]
    generalize h : execute four sg i s = out at *
    obtain ⟨ev, u, status⟩ := out
    cases status with
    | some => rfl
    | none => simp only [← ih next (fun r => .inl (all r))]

theorem uses (xs rest : Code w) {t : T} {a : SSA.Set} {s : Frame w}
    (ok : f.valid t a s) (k : Terminator) (h : defined k (xs ++ rest) a) :
    defined k (f.run t xs ++ rest) a := by
  induction xs generalizing t a s with
  | nil => exact h
  | cons i xs ih =>
    obtain ⟨_, safe, next⟩ := f.step _ _ _ i ok h.1
    refine ⟨safe, ?_⟩
    rw [f.dest]
    exact ih next h.2

theorem correct (xs : Code w) : Change four sg xs (f.run f.empty xs) where
  same s := f.same xs (f.start (fun _ => True) s) (fun _ => trivial)
  defs := (f.definitions xs f.empty).symm ▸ List.Perm.refl _
  valid k a rest := f.uses xs rest
    (f.start a (initial w (fun _ _ => ⟨false, false⟩))) k

#print axioms definitions
#print axioms same
#print axioms uses
#print axioms correct
end Scan
end Optimizer.Sir.Execution
