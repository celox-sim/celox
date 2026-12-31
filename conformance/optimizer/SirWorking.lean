import SirSlots

/- Inline commit forwarding. A proposed slice has arbitrary endpoints.
   The code computes the list of redirected stores, checks that the sets
   of staged and published bits agree, and rejects dangerous observers. -/
namespace Optimizer.Sir.Execution.Publication.Inline
open Visibility (Access Allowed reads Sim)
open Projected (coversCommit)
variable {w : Nat → Nat} {p : Range}

def region (p : Range) : ReadRanges.Range := (p.off, p.off + p.bits)

/-- Object-wide or unknown access can read every bit under consideration. -/
def footprint (p : Range) : Access → List ReadRanges.Range
  | .none => []
  | .range a k n => if a = p.src then [(k, k+n)] else []
  | .object a => if a = p.src then [region p] else []
  | .all => [region p]

def observers (p : Range) (xs : List (Instruction w)) :=
  xs.flatMap fun i => footprint p (reads i)

def exclusive (p : Range) (xs : List (Instruction w)) :=
  decide (region p ∈ ReadRanges.exclusive (region p :: observers p xs))

theorem exclusive_ok {xs : List (Instruction w)} (h : exclusive p xs)
    (i : Instruction w) (hi : i ∈ xs) : Allowed p.publicCell (reads i) := by
  have no (j : Nat) (hj : p.inside j) (y : ReadRanges.Range) (hy : y ∈ footprint p (reads i)) :
      ¬ReadRanges.has j y := by
    exact ReadRanges.other_reads (pre := []) (post := observers p xs)
      (q := region p) (of_decide_eq_true h) (decide_eq_true hj) y
      (List.mem_flatMap.mpr ⟨i, hi, hy⟩)
  cases hr : reads i with
  | none => trivial
  | range a k n =>
    rintro j lo high ⟨eq, hj⟩
    exact no j hj (k,k+n) (by simp [hr, footprint, eq]) (decide_eq_true ⟨lo, high⟩)
  | object a =>
    rintro j ⟨eq, hj⟩
    exact no j hj (region p) (by simp [hr, footprint, eq]) (decide_eq_true hj)
  | all =>
    rintro a j ⟨_, hj⟩
    exact no j hj (region p) (by simp [hr, footprint]) (decide_eq_true hj)

def classify (p : Range) (i : Instruction w) : Option (Action p w) :=
  if h : Sink.safe p i then some (.other i (Sink.safe_ok h)) else
  match i with
  | .store a k n r fit => if a = p.src then some (.stage k n r fit) else none
  | _ => none

theorem original {i : Instruction w} {a : Action p w} (h : classify p i = some a) :
    lower p.src a = i := by
  unfold classify at h
  split at h
  · cases h; rfl
  · cases i with
    | store b k n r fit =>
      by_cases eq : b = p.src
      · subst b
        simp at h
        cases h
        rfl
      · simp [eq] at h
    | _ => contradiction

def scan (p : Range) : List (Instruction w) → Option (List (Action p w))
  | [] => some []
  | i :: xs => do
    let a ← classify p i
    let rest ← scan p xs
    pure (a :: rest)

theorem scan_ok {xs : List (Instruction w)} {as : List (Action p w)}
    (h : scan p xs = some as) : as.map (lower p.src) = xs := by
  induction xs generalizing as with
  | nil => cases h; rfl
  | cons i xs ih =>
    cases ha : classify p i with
    | none => simp [scan, ha] at h
    | some a =>
      cases hr : scan p xs with
      | none => simp [scan, ha, hr] at h
      | some ys =>
        simp [scan, ha, hr] at h
        subst as
        simp only [List.map_cons, original ha, ih hr]

abbrev Keep := SSA.Edit (w := w) (v := w) (fun _ => true)

theorem prepend (xs : List (Instruction w)) {ys zs} (h : Keep ys zs) :
    Keep (xs ++ ys) (xs ++ zs) := by
  induction xs with
  | nil => exact h
  | cons _ _ ih => exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih

theorem edit (as : List (Action p w)) (post : List (Instruction w)) :
    Keep (as.map (lower p.src) ++ publish p :: post) (as.map (lower p.dst) ++ post) := by
  induction as with
  | nil => exact .drop (by intro _ h; contradiction) (by simpa using prepend post .nil)
  | cons a as ih =>
    cases a with
    | stage k n => cases n <;> exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih
    | other => exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih

structure Change (p : Range) (xs : List (Instruction w)) where
  result : List (Instruction w)
  agrees : Sim p.publicCell xs result
  valid : Keep xs result

def make {xs : List (Instruction w)} (pre post : List (Instruction w)) (as : List (Action p w))
    (input : xs = pre ++ (as.map (lower p.src) ++ publish p :: post))
    (ok : exclusive p (pre ++ post)) {limit}
    (exactCover : coversCommit limit p.off p.bits ((ranges as).mergeSort ReadRanges.le)) :
    Change p xs where
  result := pre ++ (as.map (lower p.dst) ++ post)
  agrees := by
    rw [input]
    apply Sim.append (Sim.unchanged (fun i h => exclusive_ok ok i (List.mem_append_left _ h)))
    have mid := sim as (List.mergeSort_perm (ranges as) ReadRanges.le).symm exactCover
    have tail : Sim p.publicCell post post :=
      .unchanged (fun i h => exclusive_ok ok i (List.mem_append_right _ h))
    simpa only [List.append_assoc, List.singleton_append] using mid.append tail
  valid := by rw [input]; exact prepend pre (edit as post)

#print axioms exclusive_ok
#print axioms scan_ok
#print axioms edit
end Optimizer.Sir.Execution.Publication.Inline

namespace Optimizer.Sir.Execution.Publication.Inline
open Visibility (Sim)
variable {w : Nat → Nat} {p : Range}

structure Site where
  start : Nat
  count : Nat
  limit : Nat

def stay (p : Range) (xs : List (Instruction w)) : Option (Change p xs) :=
  if ok : exclusive p xs then
    some ⟨xs, Sim.unchanged (exclusive_ok ok), by simpa using prepend xs .nil⟩
  else none

def attempt (p : Range) (site : Site) (xs : List (Instruction w)) : Option (Change p xs) := do
  let pre := xs.take site.start
  let rest := xs.drop site.start
  let code := rest.take site.count
  match eq : scan p code, h : rest.drop site.count with
  | some actions, .commit a b k n [] :: post =>
    if pub : a = p.src ∧ b = p.dst ∧ k = p.off ∧ n = p.bits then
      if ok : exclusive p (pre ++ post) then
        if cover : Projected.coversCommit site.limit p.off p.bits
            ((ranges actions).mergeSort ReadRanges.le) then
          some (make pre post actions (by
            have inner := List.take_append_drop site.count rest
            rw [h] at inner
            have outer : pre ++ rest = xs := List.take_append_drop site.start xs
            rw [← inner] at outer
            obtain ⟨rfl, rfl, rfl, rfl⟩ := pub
            rw [scan_ok eq]
            exact outer.symm) ok cover)
        else none
      else none
    else none
  | _, _ => none

def plan (p : Range) (site : Site) (xs : List (Instruction w)) :=
  (attempt p site xs).orElse fun _ => stay p xs

def apply (p : Range) (site : Site) (xs : List (Instruction w)) :=
  ((plan p site xs).map Change.result).getD xs

theorem validEdit (p : Range) (site : Site) (xs : List (Instruction w)) :
    Keep xs (apply p site xs) := by
  unfold apply
  cases plan p site xs with
  | none => simpa using prepend xs .nil
  | some q => exact q.valid

abbrev Choice := FiniteUnit → Nat → Site

def check (p : Range) (select : Choice) (u : FiniteUnit) :=
  (u.rows fun pc b => [(plan p (select u pc) b.instructions).isSome]).all id

def transform (p : Range) (select : Choice) (u : FiniteUnit) :=
  Visibility.apply u fun pc => apply p (select u pc)

theorem valid (p : Range) (select : Choice) {u : FiniteUnit} (h : SSA.Valid u) :
    SSA.Valid (transform p select u) :=
  preserves h (fun pc b _ => validEdit p (select u pc) b.instructions)

theorem unit_sound (four : Bool) (p : Range) (select : Choice) (u : FiniteUnit)
    (ok : check p select u) :
    RelatedOn (Visibility.Same p.publicCell) (Execution.lower four u.code)
      (Execution.lower four (transform p select u).code) := by
  apply Visibility.unit_sound four u (fun pc => apply p (select u pc))
  intro pc b hb
  have hit : (plan p (select u pc) b.instructions).isSome :=
    List.all_eq_true.mp ok _ (FiniteUnit.rows_subset hb
      (fun pc b => [(plan p (select u pc) b.instructions).isSome]) List.mem_cons_self)
  unfold apply
  cases h : plan p (select u pc) b.instructions with
  | none => rw [h] at hit; contradiction
  | some q => exact q.agrees

/-- Both addresses and site proposals can be arbitrary. Even blocks not
    modified must pass the observation test if publication is redirected. -/
def optimize (p : Range) (select : Choice) (a : Inventory) :=
  a.checked (check p select) (transform p select)

theorem sound (four : Bool) (p : Range) (select : Choice) (a : Inventory) :
    Equivalent four p.view (a.original.map FiniteUnit.code)
      ((optimize p select a).map FiniteUnit.code) :=
  a.checked_sound four p _ _ (unit_sound four p select)

#print axioms valid
#print axioms unit_sound
#print axioms sound
end Optimizer.Sir.Execution.Publication.Inline

/- Backward working-store liveness. Track a static read as an interval.
   Any overlap requires the old value, while only a complete overwrite
   can kill its demand. The unknown-read bit has no static kill. -/
namespace Optimizer.Sir.Execution.Working
open Visibility

structure Key where
  addr : Nat
  off : Nat
  bits : Nat
  deriving DecidableEq

def Key.contains (r : Key) (a j : Nat) :=
  r.addr = a ∧ r.off ≤ j ∧ j < r.off + r.bits

def overlaps (w r : Key) :=
  Projected.workingOverlap w.addr w.off w.bits r.addr r.off r.bits

def covers (w r : Key) :=
  Projected.workingCovers w.addr w.off w.bits r.addr r.off r.bits

theorem meet {w r : Key} {a i : Nat} (hw : w.contains a i) (hr : r.contains a i) :
    overlaps w r := by
  rw [overlaps, Projected.working_overlap, decide_eq_true_eq]
  unfold Key.contains at *
  omega

theorem kill {w r : Key} {a i : Nat} (h : covers w r) (hr : r.contains a i) :
    w.contains a i := by
  rw [covers, Projected.working_covers, decide_eq_true_eq] at h
  unfold Key.contains at *
  omega

structure Config where
  working : Nat → Bool
  limit : Nat
  external : Bool

variable {w : Nat → Nat}

def index (c : Config) (a k n : Nat) :=
  if Projected.workingKey (c.working a) k n c.limit then some (Key.mk a k n) else none

def writer (c : Config) : Instruction w → Option Key
  | .store a k n .. => index c a k n
  | .commit src dst k n [] => if c.working src then none else index c dst k n
  | _ => none

inductive Demand where
  | ignore
  | range (r : Key)
  | unknown

def need (c : Config) : Access → Demand
  | .none => .ignore
  | .all => .unknown
  | .object a => if c.working a then .unknown else .ignore
  | .range a k n =>
    if c.working a then
      if Projected.workingKey true k n c.limit then .range ⟨a,k,n⟩ else .unknown
    else .ignore

def reader (c : Config) (i : Instruction w) : Option Key :=
  match need c (reads i) with
  | .range r => some r
  | _ => none

structure Universe extends Config where
  stores : List Key
  loads : List Key

def inventory (c : Config) (u : FiniteUnit) : Universe :=
  ⟨c, u.rows (fun _ b => b.instructions.filterMap (writer c)),
    u.rows (fun _ b => b.instructions.filterMap (reader c))⟩

abbrev LiveIn := Option Key → Bool

namespace Universe
variable (u : Universe)

def keys := u.stores ++ u.loads

def exit : LiveIn
  | some r => u.external && u.stores.contains r
  | none => false

def unknown (q : Option Key) := if u.external then u.exit q else q.isNone

def gen (i : Instruction w) (q : Option Key) :=
  match need u.toConfig (reads i) with
  | .unknown => u.unknown q
  | .range k => q == some k
  | .ignore =>
    match i with
    | .runtimeEvent .. => u.exit q
    | _ => false

def step (i : Instruction w) (out : LiveIn) : LiveIn := fun q =>
  u.gen i q || match writer u.toConfig i, q with
    | some w, some r => out q && !covers w r
    | _, _ => out q

def before (xs : List (Instruction w)) (out : LiveIn) := xs.foldr u.step out

def keep (i : Instruction w) (out : LiveIn) :=
  match writer u.toConfig i with
  | none => true
  | some k => Projected.workingKeep (out none)
      (u.keys.any (fun r => overlaps k r && out (some r)))

def rewrite : List (Instruction w) → LiveIn → List (Instruction w)
  | [], _ => []
  | i :: xs, out =>
    if u.keep i (u.before xs out) then i :: rewrite xs out else rewrite xs out

def indexed (i : Instruction w) :=
  (∀ k, writer u.toConfig i = some k → k ∈ u.stores) ∧
  (∀ k, reader u.toConfig i = some k → k ∈ u.loads)

theorem included (c : Config) {v : FiniteUnit} {pc b} (h : v.code.blocks pc = some b)
    (i : Instruction v.code.width) (m : i ∈ b.instructions) :
    (inventory c v).indexed i := by
  constructor
  · exact fun _ eq => FiniteUnit.rows_subset h (fun _ b => b.instructions.filterMap (writer c))
      (List.mem_filterMap.mpr ⟨_, m, eq⟩)
  · exact fun _ eq => FiniteUnit.rows_subset h (fun _ b => b.instructions.filterMap (reader c))
      (List.mem_filterMap.mpr ⟨_, m, eq⟩)

end Universe
#print axioms meet
#print axioms kill
#print axioms Universe.included
end Optimizer.Sir.Execution.Working

namespace Optimizer.Sir.Execution.Working.Universe
open Visibility
variable {u : Universe} {w : Nat → Nat} {i : Instruction w} {out : LiveIn}
  {a j : Nat} {r : Key}

def base (u : Universe) : Live := fun a j =>
  ¬u.working a ∨ (u.external ∧ ∀ k ∈ u.stores, ¬ k.contains a j)

def visible (u : Universe) (l : LiveIn) : Live := fun a j =>
  u.base a j ∨ l none ∨ ∃ k ∈ u.keys, l (some k) ∧ k.contains a j

def publicCell (c : Config) : Live := fun a _ => c.external ∨ ¬ c.working a

theorem full (h : ∀ q, u.unknown q → out q) : Allowed (u.visible out) .all := by
  intro a j
  by_cases ext : u.external
  · by_cases inside : ∃ k ∈ u.stores, k.contains a j
    · obtain ⟨k, m, hit⟩ := inside
      exact .inr (.inr ⟨k, List.mem_append_left _ m, h _ (by simp [unknown, ext, exit, m]), hit⟩)
    · exact .inl (.inr ⟨ext, fun k m hit => inside ⟨k,m,hit⟩⟩)
  · exact .inr (.inl (h _ (by simp [unknown, ext])))

theorem at_exit (u : Universe) (a j : Nat) (h : publicCell u.toConfig a j) :
    u.visible u.exit a j := by
  rcases h with ext | other
  · exact full (u := u) (out := u.exit) (fun _ => by simp [unknown, ext]) a j
  · exact .inl (.inl other)

theorem generated (h : u.gen i r') : u.step i out r' := by simp [step, h]

theorem unknown_read (h : need u.toConfig (reads i) = .unknown) :
    Allowed (u.visible (u.step i out)) .all :=
  full (fun q active => generated (by simp [gen, h, active]))

theorem required (h : u.indexed i) (out : LiveIn) :
    Allowed (u.visible (u.step i out)) (reads i) := by
  cases access : reads i with
  | none => trivial
  | all => exact unknown_read (by rw [access]; rfl)
  | object b =>
    by_cases wk : u.working b
    · exact unknown_read (by simp [access, need, wk]) b
    · exact fun _ => .inl (.inl wk)
  | range b k n =>
    by_cases wk : u.working b
    · by_cases valid : Projected.workingKey true k n u.limit
      · let key : Key := ⟨b,k,n⟩
        have kind : need u.toConfig (reads i) = .range key := by simp [access, need, wk, valid, key]
        have mem : key ∈ u.loads := h.2 _ (by simp [reader, kind])
        intro j lo hi
        exact .inr (.inr ⟨_, List.mem_append_right _ mem,
          generated (by simp [gen, kind]), rfl, lo, hi⟩)
      · have all : Allowed (u.visible (u.step i out)) .all :=
          unknown_read (by simp [access, need, wk, valid])
        exact fun j _ _ => all b j
    · exact fun _ _ _ => .inl (.inl wk)

theorem before_other (live : u.visible out a j)
    (apart : ∀ k, writer u.toConfig i = some k → ¬ k.contains a j) :
    u.visible (u.step i out) a j := by
  rcases live with base | unk | ⟨key, mem, active, cell⟩
  · exact .inl base
  · exact .inr (.inl (by simp [step, unk]))
  · refine .inr (.inr ⟨key, mem, ?_, cell⟩)
    cases hit : writer u.toConfig i with
    | none => simp [step, hit, active]
    | some k =>
      have no : ¬covers k key := fun cov => apart k hit (kill cov cell)
      simp [step, hit, active, no]

theorem writable (h : writer u.toConfig i = some r) : u.working r.addr := by
  have get (b k n) (eq : index u.toConfig b k n = some r) : u.working r.addr := by
    unfold index at eq
    split at eq
    · rename_i valid
      cases eq
      rw [Projected.working_key] at valid
      exact (Bool.and_eq_true_iff.mp valid).1
    · contradiction
  cases i with
  | store => exact get _ _ _ h
  | commit src dst k n tr =>
    cases tr with
    | cons => contradiction
    | nil =>
      simp only [writer] at h
      split at h
      · contradiction
      · exact get _ _ _ h
  | _ => contradiction

theorem dead (indexed : u.indexed i) (drop : ¬ u.keep i out)
    (write : writer u.toConfig i = some r) (target : r.contains a j) :
    ¬ u.visible out a j := by
  simp only [keep, write, Projected.working_keep, Bool.or_eq_true, not_or] at drop
  rintro ((other | ⟨_, outside⟩) | unk | ⟨key, m, active, cell⟩)
  · rw [← target.1] at other
    exact other (writable write)
  · exact outside r (indexed.1 _ write) target
  · exact drop.1 unk
  · exact drop.2 (List.any_eq_true.mpr ⟨key, m, Bool.and_eq_true_iff.mpr ⟨meet target cell, active⟩⟩)

#print axioms at_exit
#print axioms required
#print axioms before_other
#print axioms dead
end Optimizer.Sir.Execution.Working.Universe

namespace Optimizer.Sir.Execution.Working.Universe
open Visibility

variable {u : Universe} {w : Nat → Nat} {i : Instruction w} {out : LiveIn}
  {s t : Frame w} {r : Key} {four : Bool} {sg : Nat → Bool}

def write (s : Frame w) (r : Key) (v : Nat → Cell) : Outcome w :=
  ([], {s with world := store s.world r.addr r.off r.bits v}, none)

theorem key_eq {c a k n} (h : index c a k n = some r) : r = ⟨a,k,n⟩ := by
  unfold index at h
  split at h <;> cases h
  rfl

/-- Plain stores and stable-to-working seeds write the same value
    in both runs. Other operations cannot be removed by this pass. -/
theorem writing (hit : writer u.toConfig i = some r)
    (h : Agree (u.visible (u.step i out)) s t) (four : Bool) (sg : Nat → Bool) :
    ∃ v, execute four sg i s = write s r v ∧ execute four sg i t = write t r v := by
  cases i with
  | store a k n x =>
    rw [key_eq (show index u.toConfig a k n = some r from hit)]
    rw [execute, execute, congrFun h.regs x]
    exact ⟨_, rfl, rfl⟩
  | commit a b k n tr =>
    cases tr with
    | cons => contradiction
    | nil =>
      simp only [writer] at hit
      split at hit
      · contradiction
      · rename_i stable
        rw [key_eq hit]
        have same : s.world a = t.world a := funext fun j => h.world a j (.inl (.inl stable))
        rw [execute, execute, same]
        exact ⟨_, rfl, rfl⟩
  | _ => contradiction

theorem retained (tracked : u.indexed i) (h : Agree (u.visible (u.step i out)) s t)
    (four : Bool) (sg : Nat → Bool) :
    Match (u.visible out) (execute four sg i s) (execute four sg i t) := by
  cases hit : writer u.toConfig i with
  | none =>
    obtain ⟨events, eq, frame⟩ := execute_same four sg i h (required tracked out)
    exact ⟨events, eq, frame.regs, fun a j live =>
      frame.world a j (before_other live (by simp [hit]))⟩
  | some k =>
    obtain ⟨v, left, right⟩ := writing hit h four sg
    rw [left, right]
    refine ⟨rfl, rfl, h.regs, fun a j live => ?_⟩
    simp only [write, store]
    split
    · rfl
    · rename_i miss
      apply h.world
      apply before_other live
      rintro r' hr' inside
      rw [hit] at hr'
      cases hr'
      exact miss ⟨inside.1.symm, inside.2⟩

theorem removed (tracked : u.indexed i) (h : Agree (u.visible (u.step i out)) s t)
    (drop : ¬u.keep i out) (four : Bool) (sg : Nat → Bool) :
    Match (u.visible out) (execute four sg i s) ([], t, none) := by
  cases hit : writer u.toConfig i with
  | none => exact False.elim (drop (by simp [keep, hit]))
  | some k =>
    obtain ⟨v, left, _⟩ := writing hit h four sg
    rw [left]
    refine ⟨rfl, rfl, h.regs, fun a j live => ?_⟩
    have away : ∀ key, writer u.toConfig i = some key → ¬ key.contains a j :=
      fun _ e cell => dead tracked drop e cell live
    have no : ¬(a = k.addr ∧ k.off ≤ j ∧ j < k.off + k.bits) :=
      fun inRange => away k hit ⟨inRange.1.symm, inRange.2⟩
    simp only [write, store, if_neg no]
    exact h.world a j (before_other live away)

theorem stopped (h : Agree (u.visible (u.step i out)) s t)
    (err : (execute four sg i t).2.2 ≠ none) : s = t := by
  apply h.full
  cases i with
  | effect => exact unknown_read rfl
  | _ => exact False.elim (err rfl)

theorem edit (xs : List (Instruction w)) (u : Universe) (out : LiveIn) :
    SSA.Edit (fun _ => true) xs (u.rewrite xs out) := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    rw [rewrite]
    split
    · exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih
    · rename_i drop
      refine .drop ?_ ih
      intro d dst
      cases i <;> first | contradiction | exact False.elim (drop rfl)

#print axioms writing
#print axioms retained
#print axioms removed
#print axioms stopped
#print axioms edit
end Optimizer.Sir.Execution.Working.Universe
