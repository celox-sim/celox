import Projected
import SirDce

/- The Rust pass collects (index, replacement) pairs in forward order.
   Removing the originals in reverse order preserves the indices of all
   earlier edits. Include both Vec bounds checks in the model. -/
namespace Optimizer.Sir.Splice
variable {α : Type}

def insertAll : Nat → List α → List α → Option (List α)
  | _, [], xs => some xs
  | i, y :: ys, xs =>
    if i ≤ xs.length then insertAll (i+1) ys (xs.insertIdx i y) else none

def edit (e : Nat × List α) (xs : List α) : Option (List α) :=
  if e.1 < xs.length then insertAll e.1 e.2 (xs.eraseIdx e.1) else none

def collect (pick : α → Option (List α)) : Nat → List α → List (Nat × List α)
  | _, [] => []
  | i, x :: xs =>
    let tail := collect pick (i+1) xs
    match pick x with
    | none => tail
    | some ys => (i, ys) :: tail

def apply (xs : List α) (edits : List (Nat × List α)) : Option (List α) :=
  edits.reverse.foldlM (fun rest e => edit e rest) xs

private theorem insert_at (pre post : List α) (x : α) :
    (pre ++ post).insertIdx pre.length x = pre ++ x :: post := by
  induction pre with
  | nil => rfl
  | cons y pre ih => exact congrArg (List.cons y) ih

private theorem insert_all (pre post ys : List α) :
    insertAll pre.length ys (pre ++ post) = some (pre ++ ys ++ post) := by
  induction ys generalizing pre with
  | nil => simp [insertAll]
  | cons y ys ih =>
    rw [insertAll, if_pos (by simp), insert_at]
    simpa using ih (pre ++ [y])

theorem edit_at (pre post : List α) (x : α) (ys : List α) :
    edit (pre.length, ys) (pre ++ x :: post) = some (pre ++ ys ++ post) := by
  unfold edit
  simp only [if_pos (show pre.length < (pre ++ x :: post).length by simp),
    List.eraseIdx_append_of_length_le (Nat.le_refl _), Nat.sub_self, List.eraseIdx_cons_zero]
  exact insert_all pre post ys

private theorem schedule (pick : α → Option (List α)) (pre xs : List α) :
    apply (pre ++ xs) (collect pick pre.length xs) =
      some (pre ++ xs.flatMap fun x => (pick x).getD [x]) := by
  induction xs generalizing pre with
  | nil => simp [apply, collect]
  | cons x xs ih =>
    have tail := ih (pre ++ [x])
    simp only [List.length_append, List.length_cons, List.length_nil, List.append_assoc,
      List.cons_append, List.nil_append] at tail
    rw [collect, List.flatMap_cons]
    cases h : pick x with
    | none => exact tail
    | some ys =>
      simp only [apply, List.reverse_cons, List.foldlM_append] at tail ⊢
      rw [tail]
      simpa using edit_at pre (xs.flatMap fun x => (pick x).getD [x]) x ys

theorem correct (pick : α → Option (List α)) (xs : List α) :
    apply xs (collect pick 0 xs) = some (xs.flatMap fun x => (pick x).getD [x]) :=
  schedule pick [] xs

#print axioms edit_at
#print axioms correct
end Optimizer.Sir.Splice

/- split_wide_commits. Each selected range copies payload and mask from
   the same object, at the same bit positions. No intermediate memory
   can be observed. Trigger notifications must remain whole. -/
namespace Optimizer.Sir.Execution.SplitCommit
open Projected

variable {w : Nat → Nat}

def copy (m : Memory) (src dst off bits : Nat) :=
  store m dst off bits (fun i => m src (off + i))

theorem cell (m : Memory) (src dst off bits a i : Nat) :
    copy m src dst off bits a i =
      if a = dst ∧ off ≤ i ∧ i < off + bits then m src i else m a i := by
  unfold copy store
  split
  · simp only [Nat.add_sub_of_le (show off ≤ i by omega)]
  · rfl

theorem join (m : Memory) (src dst off left right : Nat) :
    copy (copy m src dst off left) src dst (off+left) right =
    copy m src dst off (left+right) := by
  funext a i
  simp only [cell]
  split <;> split <;> split <;> first | rfl | omega

/-- A possible source of a candidate is a zero-width alias notification.
    Every piece emitted by a successful split meets TYPE.COMMIT_NON_ZERO. -/
theorem widths {limit off bits : Nat} {parts : List (Nat × Nat)}
    (accepted : coversCommit limit off bits parts) :
    ∀ p ∈ parts, 0 < p.2 ∧ p.1 + p.2 ≤ limit := by
  induction parts generalizing off bits with
  | nil => simp
  | cons p ps ih =>
    obtain ⟨rfl, positive, _, fits, tail⟩ := (covers_step ..).mp accepted
    exact List.forall_mem_cons.mpr ⟨⟨positive, fits⟩, ih tail⟩

/-- The generated loop guard is sufficient for *every* candidate list.
    No sortedness, coverage or non-overflow premise is supplied by the caller. -/
theorem parts_sound (four : Bool) (signed : Nat → Bool) (s : Frame w)
    (limit src dst off bits : Nat) (parts : List (Nat × Nat))
    (accepted : coversCommit limit off bits parts) :
    body four signed (parts.map (commitPart src dst)) s =
      ([], {s with world := copy s.world src dst off bits}, none) := by
  induction parts generalizing off bits s with
  | nil =>
    have eq : bits = 0 := (covers_nil _ _ _).mp accepted
    have same : copy s.world src dst off bits = s.world := by
      funext a i
      rw [cell, if_neg (by omega)]
    rw [same]
    rfl
  | cons part parts ih =>
    obtain ⟨start, n⟩ := part
    obtain ⟨rfl, _, within, _, rest⟩ := (covers_step _ _ _ _ _ _).mp accepted
    let t := {s with world := copy s.world src dst start n}
    simp only [List.map_cons, commit_part, body, execute, List.isEmpty_nil, ↓reduceIte,
      List.nil_append]
    change body four signed (parts.map (commitPart src dst)) t = _
    rw [ih t _ _ rest]
    simp only [t, join, Nat.add_sub_of_le within]

structure Candidate where
  working : Bool
  stable : Bool
  sameObject : Bool
  ranges : List (Nat × Nat)

abbrev Choose := Nat → Nat → Nat → Nat → Option Candidate

structure Plan where
  limit : Nat
  choose : ExecutionUnit → Nat → Choose

def replacement (limit : Nat) (pick : Choose) : Instruction w → Option (List (Instruction w))
  | .commit src dst off bits targets => do
    let c ← pick src dst off bits
    if plainPublication c.working c.stable c.sameObject targets.isEmpty off bits limit &&
        coversCommit limit off bits c.ranges then
      some (c.ranges.map (commitPart src dst))
    else none
  | _ => none

def expand (limit : Nat) (pick : Choose) (i : Instruction w) : List (Instruction w) :=
  (replacement limit pick i).getD [i]

def applyEdits (limit : Nat) (pick : Choose) (code : List (Instruction w)) :=
  Splice.apply code (Splice.collect (replacement limit pick) 0 code)

theorem edits_eq (limit : Nat) (pick : Choose) (code : List (Instruction w)) :
    applyEdits limit pick code = some (code.flatMap (expand limit pick)) :=
  Splice.correct _ _

theorem triggered (limit : Nat) (pick : Choose) (src dst off bits : Nat) (tr : Trigger)
    (more : List Trigger) :
    expand (w := w) limit pick (.commit src dst off bits (tr :: more)) =
      [.commit src dst off bits (tr :: more)] := by
  cases h : pick src dst off bits <;> simp [expand, replacement, h, publication_guard]

private theorem single (four : Bool) (signed : Nat → Bool) (i : Instruction w) (s : Frame w) :
    body four signed [i] s = execute four signed i s := by
  simp only [body]
  cases h : execute four signed i s with
  | mk es rest =>
    obtain ⟨x, status⟩ := rest
    cases status <;> simp

theorem expand_sound (limit : Nat) (pick : Choose) (four : Bool) (signed : Nat → Bool)
    (i : Instruction w) (s : Frame w) :
    body four signed (expand limit pick i) s = execute four signed i s := by
  cases i with
  | commit src dst off bits targets =>
    cases targets with
    | cons => rw [triggered, single]
    | nil =>
      cases hp : pick src dst off bits with
      | none => simp [expand, replacement, hp, single]
      | some c =>
        simp only [expand, replacement, hp, Option.bind_eq_bind, Option.bind_some]
        split
        · rename_i h
          exact parts_sound four signed s limit src dst off bits _ (Bool.and_eq_true_iff.mp h).2
        · exact single ..
  | _ => exact single ..

theorem body_sound (limit : Nat) (pick : Choose) (four : Bool) (signed : Nat → Bool)
    (code : List (Instruction w)) (s : Frame w) :
    body four signed (code.flatMap (expand limit pick)) s = body four signed code s := by
  induction code generalizing s with
  | nil => rfl
  | cons i code ih =>
    rw [List.flatMap_cons, body_append, expand_sound, body]
    simp only [ih]

def rewrite (plan : Plan) (u : ExecutionUnit) : ExecutionUnit :=
  {u with blocks := fun pc => (u.blocks pc).map fun b =>
    {b with instructions := b.instructions.flatMap (expand plan.limit (plan.choose u pc))}}

def apply (plan : Plan) (u : FiniteUnit) : FiniteUnit where
  code := rewrite plan u.code
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨t, ht, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers pc t ht
  valid := by
    have same : layout (rewrite plan u.code) = layout u.code := by
      funext pc
      simp only [layout, rewrite, Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact u.valid

private theorem finish_eq (plan : Plan) (u : ExecutionUnit) (k : Terminator) (s : Frame u.width) :
    finish (rewrite plan u) k s = finish u k s := by
  simp only [finish, rewrite]
  cases choose k s with
  | inr => rfl
  | inl e =>
    simp only
    cases u.blocks e.target with
    | none => rfl
    | some b =>
      simp only [Option.map_some, Option.bind_some]
      cases transfer s b.params e.args s <;> rfl

theorem lower_eq (plan : Plan) (four : Bool) (u : ExecutionUnit) :
    lower four (rewrite plan u) = lower four u := by
  unfold lower
  congr 1
  · simp [signature, rewrite, Option.map_map, Function.comp_def]
  funext pc s
  simp only [finish_eq]
  simp only [rewrite]
  cases u.blocks pc with
  | none => rfl
  | some b => simp only [Option.map_some, body_sound]

/-- A lossy rewrite can preserve every bit of the result and still
    change the trace. This counterexample holds for every initial state. -/
theorem lost_notification (four : Bool) (signed : Nat → Bool) (s : Frame w)
    (src dst off a b : Nat) (trigger : Trigger) :
    let before := execute four signed (.commit src dst off (a + b) [trigger]) s
    let after := body four signed [.commit src dst off a [], .commit src dst (off + a) b []] s
    before.2 = after.2 ∧ before.1 ≠ after.1 := by
  change (_, {s with world := copy s.world src dst off (a + b)}, none).2 =
      ([], {s with world := copy (copy s.world src dst off a) src dst (off+a) b}, none).2 ∧ _
  constructor
  · simp only [join]
  · simp [execute, body]

#print axioms edits_eq
#print axioms lost_notification
#print axioms join
#print axioms widths
#print axioms parts_sound
#print axioms triggered
#print axioms lower_eq
end Optimizer.Sir.Execution.SplitCommit

/- The two address ranges involved in a contiguous publication.
   A frame can differ at those cells and nowhere else. -/
namespace Optimizer.Sir.Execution.Publication
open SplitCommit

structure Range where
  src : Nat
  dst : Nat
  off : Nat
  bits : Nat
  distinct : src ≠ dst

def Range.inside (p : Range) (i : Nat) := p.off ≤ i ∧ i < p.off + p.bits
def Range.privateCell (p : Range) (a i : Nat) :=
  (a = p.src ∨ a = p.dst) ∧ p.inside i
def Range.disjoint (p : Range) (a k n : Nat) :=
  ∀ i, k ≤ i → i < k + n → ¬p.privateCell a i

variable {w : Nat → Nat} {p : Range} {s t : Frame w}

structure Apart (p : Range) (s t : Frame w) : Prop where
  regs : s.regs = t.regs
  memory : ∀ a i, ¬p.privateCell a i → s.world a i = t.world a i

def Preserved (p : Range) (s t : Frame w) :=
  ∀ a i, p.privateCell a i → t.world a i = s.world a i

theorem Apart.refl (p : Range) (s : Frame w) : Apart p s s := ⟨rfl, fun _ _ _ => rfl⟩

theorem Apart.load_eq (h : Apart p s t) {a k n} (safe : p.disjoint a k n) :
    load s.world a k n = load t.world a k n := by
  exact load_eq_of_cells fun _ lo hi => h.memory _ _ (safe _ lo hi)

/-- These intervening instructions never leave the block early. Arbitrary
    register-only computation covers operations untouched by the pass. -/
inductive Safe (p : Range) : Instruction w → Prop where
  | imm (d x) : Safe p (.imm d x)
  | compute (d args) (f : Bool → List Value → Word (w d)) :
      Safe p (.pureOp d args (fun four _ xs => f four xs))
  | notify (site args) : Safe p (.runtimeEvent site args)
  | load (d a k) (disjoint : p.disjoint a k (w d)) : Safe p (.load d a k)
  | store (a k n r fit) (disjoint : p.disjoint a k n) : Safe p (.store a k n r fit)
  | commit (a b k n) (left : p.disjoint a k n) (right : p.disjoint b k n) :
      Safe p (.commit a b k n [])

theorem safe_step {i : Instruction w} (ok : Safe p i)
    (four : Bool) (signed : Nat → Bool) (h : Apart p s t) :
    let a := execute four signed i s
    let b := execute four signed i t
    a.1 = b.1 ∧ a.2.2 = none ∧ b.2.2 = none ∧ Apart p a.2.1 b.2.1 ∧
      Preserved p s a.2.1 ∧ Preserved p t b.2.1 := by
  have args (xs : List Nat) : operands s xs = operands t xs := by simp [operands, h.regs]
  have assign (d) (x : Word (w d)) : Apart p (write id s d x) (write id t d x) :=
    ⟨by simp [write, h.regs], h.memory⟩
  cases ok with
  | imm => exact ⟨rfl, rfl, rfl, assign _ _, fun _ _ _ => rfl, fun _ _ _ => rfl⟩
  | compute =>
    simp only [execute, args]
    exact ⟨trivial, trivial, trivial, assign _ _, fun _ _ _ => rfl, fun _ _ _ => rfl⟩
  | notify => exact ⟨by simp [execute, args], rfl, rfl, h, fun _ _ _ => rfl, fun _ _ _ => rfl⟩
  | load d a k safe =>
    simp only [execute, h.load_eq safe]
    exact ⟨trivial, trivial, trivial, assign _ _, fun _ _ _ => rfl, fun _ _ _ => rfl⟩
  | store a k n r fit safe =>
    simp only [execute]
    have untouched (m : Memory) (v : Nat → Cell) (b j) (hp : p.privateCell b j) :
        Execution.store m a k n v b j = m b j := by
      unfold Execution.store
      split
      · rename_i h
        exact False.elim (safe j h.2.1 h.2.2 (h.1 ▸ hp))
      · rfl
    refine ⟨trivial, trivial, trivial, ⟨h.regs, ?_⟩, untouched _ _, untouched _ _⟩
    intro b j hj
    simp only [Execution.store, h.regs, h.memory _ _ hj]
  | commit a b k n left right =>
    have untouched (m : Memory) (c j) (hp : p.privateCell c j) : copy m a b k n c j = m c j := by
      rw [cell, if_neg]
      rintro ⟨rfl, l, r⟩
      exact right j l r hp
    refine ⟨rfl, rfl, rfl, ⟨h.regs, ?_⟩, untouched _, untouched _⟩
    intro c j hj
    change copy s.world a b k n c j = copy t.world a b k n c j
    simp only [cell]
    split
    · rename_i inside
      exact h.memory _ _ (left _ inside.2.1 inside.2.2)
    · exact h.memory _ _ hj

theorem safe_body {xs : List (Instruction w)} (ok : ∀ i ∈ xs, Safe p i)
    (four : Bool) (signed : Nat → Bool) (h : Apart p s t) :
    let a := body four signed xs s
    let b := body four signed xs t
    a.1 = b.1 ∧ a.2.2 = none ∧ b.2.2 = none ∧ Apart p a.2.1 b.2.1 ∧
      Preserved p s a.2.1 ∧ Preserved p t b.2.1 := by
  induction xs generalizing s t with
  | nil => exact ⟨rfl, rfl, rfl, h, fun _ _ _ => rfl, fun _ _ _ => rfl⟩
  | cons i xs ih =>
    obtain ⟨events, left, right, rel, lp, rp⟩ := safe_step (ok i List.mem_cons_self) four signed h
    obtain ⟨rest, le, re, res, ls, rs⟩ :=
      ih (fun j hj => ok j (List.mem_cons_of_mem _ hj)) rel
    simp only [body, left, right, events, rest]
    exact ⟨trivial, le, re, res, fun a i ha => (ls a i ha).trans (lp a i ha),
      fun a i ha => (rs a i ha).trans (rp a i ha)⟩

#print axioms safe_step
#print axioms safe_body
end Optimizer.Sir.Execution.Publication

/- exclusive_working_reads. Ranges are half-open, per object. A call
   can contribute an entire object. Sorting retains duplicates. -/
namespace Optimizer.Sir.Execution.ReadRanges
open Projected
abbrev Range := Nat × Nat

def has (i : Nat) (x : Range) := decide (x.1 ≤ i ∧ i < x.2)

def scan : Nat → List Range → List Range
  | _, [] => []
  | prior, x :: xs =>
    let v := exclusiveStep prior x.1 x.2 (xs.head?.map Prod.fst)
    if v.1 then x :: scan v.2 xs else scan v.2 xs

private theorem after {stop : Nat} {xs : List Range}
    (ordered : xs.Pairwise fun a b => a.1 ≤ b.1)
    (h : (xs.head?.map Prod.fst).all fun n => decide (stop ≤ n)) :
    ∀ y ∈ xs, stop ≤ y.1 := by
  cases xs with
  | nil => simp
  | cons a xs =>
    have ha : stop ≤ a.1 := by simpa using h
    intro y hy
    rcases List.mem_cons.mp hy with rfl | hy
    · exact ha
    · exact Nat.le_trans ha ((List.pairwise_cons.mp ordered).1 _ hy)

theorem unique_bit {prior i : Nat} {xs : List Range} {q : Range}
    (ordered : xs.Pairwise fun a b => a.1 ≤ b.1)
    (selected : q ∈ scan prior xs) (inside : has i q) :
    prior ≤ i ∧ xs.countP (has i) = 1 := by
  induction xs generalizing prior with
  | nil => simp [scan] at selected
  | cons x xs ih =>
    have sorted := (List.pairwise_cons.mp ordered).2
    have tail (h : q ∈ scan (max prior x.2) xs) :
        prior ≤ i ∧ (x :: xs).countP (has i) = 1 := by
      obtain ⟨le, count⟩ := ih sorted h
      rw [List.countP_cons_of_neg (by simp only [has, decide_eq_true_eq]; omega)]
      exact ⟨by omega, count⟩
    simp only [scan, exclusive_step] at selected
    split at selected
    · rename_i guard
      rcases List.mem_cons.mp selected with rfl | h
      · obtain ⟨le, next⟩ := Bool.and_eq_true_iff.mp guard
        have rest := after sorted next
        have none : xs.countP (has i) = 0 := by
          apply List.countP_eq_zero.mpr
          intro y hy
          specialize rest y hy
          simp only [has, decide_eq_true_eq] at inside ⊢
          omega
        rw [List.countP_cons_of_pos inside, none]
        simp only [has, decide_eq_true_eq] at inside le
        exact ⟨by omega, rfl⟩
      · exact tail h
    · exact tail selected

def le (x y : Range) := decide (x.1 < y.1 ∨ x.1 = y.1 ∧ x.2 ≤ y.2)
def exclusive (xs : List Range) := scan 0 (xs.mergeSort le)

/-- Every accepted bit has one reader in the original, unsorted multiset. -/
theorem one_reader {i : Nat} {xs : List Range} {q : Range}
    (selected : q ∈ exclusive xs) (inside : has i q) : xs.countP (has i) = 1 := by
  rw [← (List.mergeSort_perm xs le).countP_eq]
  apply (unique_bit _ selected inside).2
  have ordered : (xs.mergeSort le).Pairwise fun a b => le a b = true :=
    List.pairwise_mergeSort (le := le)
      (by intro a b c; simp [le]; omega) (by intro a b; simp [le]; omega) xs
  exact ordered.imp (by intro a b; simp [le]; omega)

/-- The publishing Commit itself accounts for that reader. All other
    instructions in the event can only read outside its range. -/
theorem other_reads {pre post : List Range} {q : Range}
    (selected : q ∈ exclusive (pre ++ q :: post))
    {i : Nat} (inside : has i q) (y : Range) (hy : y ∈ pre ++ post) :
    ¬ has i y := by
  have h := one_reader selected inside
  rw [List.countP_append, List.countP_cons_of_pos inside] at h
  have zero : (pre ++ post).countP (has i) = 0 := by rw [List.countP_append]; omega
  exact List.countP_eq_zero.mp zero _ hy

#print axioms unique_bit
#print axioms one_reader
#print axioms other_reads
end Optimizer.Sir.Execution.ReadRanges
