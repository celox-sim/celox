import SirPending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

structure Layout where
  working : Nat → Bool
  stable : Nat → Bool
  distinct : ∀ x, working x → stable x → False
  object : Nat → Nat
  limit : Nat

def silent (tr : List Trigger) (sites : List Nat) :=
  Projected.Pending.triggers tr.isEmpty && Projected.Pending.sites sites.isEmpty

theorem silent_iff {tr : List Trigger} {sites : List Nat} :
    silent tr sites ↔ tr = [] ∧ sites = [] := by
  simp [silent,Projected.Pending.pending_triggers,Projected.Pending.pending_sites]

def normalize : Instruction w → Instruction w
  | .observedStore a k n x fit tr sites =>
    if silent tr sites then .store a k n x fit else .observedStore a k n x fit tr sites
  | i => i

theorem normalization (i : Instruction w) :
    Change four sg [i] [normalize i] := by
  cases i with
  | observedStore a k n x fit tr sites =>
    rw [normalize]
    split
    · rename_i ok
      obtain ⟨rfl,rfl⟩ := silent_iff.mp ok
      refine ⟨?_,.refl _,?_⟩
      · intro s
        simp [body,execute,storeEvents]
      · cases n <;> exact fun _ _ _ => id
    · exact .refl _
  | _ => exact .refl _

theorem normalize_all (xs : Code w) : Change four sg xs (xs.map normalize) := by
  induction xs with
  | nil => exact .refl _
  | cons x xs ih => exact ((normalization x).append xs).trans (ih.cons _)

inductive Kind where
  | publish (object : Nat)
  | load (object : Nat)
  | write (object : Nat)
  | pure
  | barrier

variable (l : Layout)

def plain (src dst off bits : Nat) (tr : List Trigger) :=
  Projected.plainPublication (l.working src) (l.stable dst) (l.object src == l.object dst)
    tr.isEmpty off bits l.limit

def localValue (i : Instruction w) :=
  Schedule.movable i && (info i).dst.isSome &&
    match Visibility.reads i with
    | .none => true
    | _ => false

def kind : Instruction w → Kind
  | .commit src dst off bits tr =>
    if plain l src dst off bits tr then .publish (l.object dst) else .barrier
  | .load _ addr _ =>
    if Projected.Pending.stable (l.stable addr) then .load (l.object addr) else .barrier
  | .store addr .. =>
    if Projected.Pending.working (l.working addr) then .write (l.object addr) else .barrier
  | i => if Projected.Pending.pure (localValue i) then .pure else .barrier

inductive Classified (l : Layout) : Instruction w → Kind → Prop where
  | publish {src dst off bits} (target : l.stable dst) (eq : l.object src = l.object dst) :
      Classified l (.commit src dst off bits []) (.publish (l.object dst))
  | load {d b off} (h : l.stable b) : Classified l (.load d b off) (.load (l.object b))
  | write {a k n x : Nat} {fit : n ≤ w x} (h : l.working a) : Classified l (.store a k n x fit) (.write (l.object a))
  | pure {i : Instruction w} (h : ∀ a, Cross a i) : Classified l i .pure
  | barrier {i : Instruction w} : Classified l i .barrier

theorem local_cross (h : Projected.Pending.pure (localValue i)) : ∀ a, Cross a i := by
  rw [Projected.Pending.pending_pure] at h
  obtain ⟨p,r⟩ := Bool.and_eq_true_iff.mp h
  obtain ⟨can,dst⟩ := Bool.and_eq_true_iff.mp p
  cases e : Visibility.reads i <;> simp [e] at r
  exact fun a => .pure can e dst

theorem classified (i : Instruction w) : Classified l i (kind l i) := by
  cases i with
  | commit src dst off bits tr =>
    rw [kind]
    split
    · rename_i ok
      simp only [plain,Projected.publication_guard,Bool.and_eq_true_iff,beq_iff_eq,
        List.isEmpty_iff] at ok
      obtain ⟨⟨⟨⟨_,dst⟩,eq⟩,rfl⟩,_⟩ := ok
      exact .publish dst eq
    · exact .barrier
  | load =>
    rw [kind,Projected.Pending.pending_stable]
    split
    · exact .load (by assumption)
    · exact .barrier
  | store =>
    rw [kind,Projected.Pending.pending_working]
    split
    · exact .write (by assumption)
    · exact .barrier
  | _ =>
    simp only [kind]
    split
    · exact .pure (local_cross (by assumption))
    · exact .barrier
#print axioms silent_iff
#print axioms normalization
#print axioms normalize_all
#print axioms local_cross
#print axioms classified
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

structure State where
  publications : Nat → Bool
  last : Nat → Option Nat

def empty : State := ⟨fun _ => false,fun _ => none⟩

def replace {β : Type} (f : Nat → β) (obj : Nat) (x : β) : Nat → β :=
  fun k => if k = obj then x else f k

def next (observed : Nat → Bool) (n : Nat) (s : State) : Kind → State
  | .publish a =>
    let pubs := if Projected.Pending.unseen (observed a) then
        replace s.publications a true else s.publications
    ⟨pubs,replace s.last a none⟩
  | .load a =>
    if Projected.Pending.published (s.publications a) then
      ⟨s.publications,replace s.last a ((s.last a).orElse fun _ => some n)⟩
    else s
  | .write _ | .pure => s
  | .barrier => empty

def destination (s : State) : Kind → Option Nat
  | .write a => s.last a
  | _ => none

structure Record (w : Nat → Nat) where
  inst : Instruction w
  key : Nat × Bool

def record (n : Nat) (s : State) (i : Instruction w) (t : Kind) : Record w :=
  ⟨i,Projected.Pending.key n (destination s t)⟩

def score (r : Record w) := 2*r.key.1 + if r.key.2 then 1 else 0

def le (r s : Record w) := decide (score r ≤ score s)

theorem lex (r s : Record w) : le r s ↔ r.key.1 < s.key.1 ∨
    (r.key.1 = s.key.1 ∧ (r.key.2 → s.key.2)) := by
  simp only [le,score,decide_eq_true_eq]
  cases r.key.2 <;> cases s.key.2 <;> simp <;> omega

theorem stable (r s : Record w) (eq : r.key = s.key) : le r s := by
  simp [le,score,eq]

def scan (l : Layout) (observed : Nat → Bool) : Nat → Code w → State × List (Record w)
  | _, [] => (empty,[])
  | n, i :: xs =>
    let (s,out) := scan l observed (n+1) xs
    let t := kind l i
    (next observed n s t,record n s i t :: out)

theorem original (l : Layout) (observed : Nat → Bool) (n : Nat) (xs : Code w) :
    (scan l observed n xs).2.map Record.inst = xs := by
  induction xs generalizing n with
  | nil => rfl
  | cons i xs ih =>
    simp only [scan,record,List.map_cons,ih]

/-- At the left edge of any suffix, every recorded delay is forward.
    Exactly the records strictly smaller than the moved store's key can
    precede it after the stable sort. They must be safe to cross. -/
structure Window (l : Layout) (n : Nat) (s : State) (out : List (Record w)) : Prop where
  starts : ∀ r ∈ out, 2*n ≤ score r
  forward : ∀ a j, s.last a = some j → n ≤ j
  cross : ∀ a j, l.working a → s.last (l.object a) = some j →
    ∀ r ∈ out, score r < 2*j+1 → Cross a r.inst
#print axioms lex
#print axioms stable
#print axioms original
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

variable {l : Layout} {s : State} {out : List (Record w)} {t : Kind} {obs : Nat → Bool}

theorem target (h : (next obs n s t).last a = some k) :
    s.last a = some k ∨ k = n := by
  cases t with
  | barrier => contradiction
  | write | pure => exact Or.inl h
  | publish obj =>
    simp only [next,replace] at h
    split at h
    · contradiction
    · exact Or.inl h
  | load obj =>
    simp only [next] at h
    split at h
    · simp only [replace] at h
      split at h
      · rename_i eq
        subst a
        cases old : s.last obj <;> simp [old] at h ⊢ <;> grind
      · exact Or.inl h
    · exact Or.inl h

theorem head (h : Window l (n+1) s out) (i : Instruction w) (t : Kind) :
    2*n ≤ score (record n s i t) := by
  unfold score record
  cases t with
  | write obj =>
    cases old : s.last obj with
    | none => simp [destination,old,Projected.Pending.pending_still]
    | some j =>
      have valid := h.forward obj j old
      simp [destination,old,Projected.Pending.pending_moved]
      omega
  | _ => simp [destination,Projected.Pending.pending_still]

theorem cross_head (typed : Classified l i t) (active : l.working a)
    (hit : (next obs n s t).last (l.object a) = some k)
    (passed : score (record n s i t) < 2*k+1) : Cross a i := by
  cases typed with
  | pure safe => exact safe _
  | barrier => contradiction
  | load stable => exact .load _ _ _ (fun eq => l.distinct _ (eq ▸ active) stable)
  | @publish src dst off bits stable eq =>
    refine .publish _ _ _ _ ?_ (fun same => l.distinct _ (same ▸ active) stable)
    intro same
    subst a
    simp [next,replace,eq] at hit
  | @write b k' size y fits _ =>
    refine .store _ _ _ _ _ ?_
    intro eq
    subst a
    change s.last (l.object b) = some k at hit
    simp [score,record,destination,hit,Projected.Pending.pending_moved] at passed

theorem extend (h : Window l (n+1) s out) (typed : Classified l i t) :
    Window l n (next obs n s t) (record n s i t :: out) := by
  constructor
  · intro r m
    rcases List.mem_cons.mp m with rfl | later
    · exact head h _ _
    · have bound := h.starts _ later
      omega
  · intro x j hit
    rcases target hit with old | rfl
    · exact Nat.le_trans (Nat.le_succ _) (h.forward _ _ old)
    · exact Nat.le_refl _
  · intro x j active hit r m passed
    rcases List.mem_cons.mp m with rfl | later
    · exact cross_head typed active hit passed
    rcases target hit with old | rfl
    · exact h.cross x j active old r later passed
    · have bound := h.starts _ later
      omega

theorem invariant (l : Layout) (observed : Nat → Bool) (n : Nat) (xs : Code w) :
    Window l n (scan l observed n xs).1 (scan l observed n xs).2 := by
  induction xs generalizing n with
  | nil => exact ⟨by simp [scan],by simp [scan,empty],by simp [scan,empty]⟩
  | cons i xs ih => exact extend (ih (n+1)) (classified l i)
#print axioms target
#print axioms head
#print axioms cross_head
#print axioms extend
#print axioms invariant
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

variable {l : Layout} {s : State} {out : List (Record w)} {t : Kind} {obs : Nat → Bool}

theorem trans (u v z : Record w) (h : le u v) (g : le v z) : le u z :=
  decide_eq_true (Nat.le_trans (of_decide_eq_true h) (of_decide_eq_true g))

theorem total (u v : Record w) : le u v || le v u := by
  simp [le]
  omega

abbrev strip (rs : List (Record w)) := rs.map Record.inst

theorem insert (h : Window l (n+1) s out) (typed : Classified l i t)
    (earlier : ∀ j ∈ strip out, Schedule.Before i j)
    (left right : List (Record w)) (mem : left ⊆ out)
    (passed : ∀ r ∈ left, !le (record n s i t) r) :
    Change four sg (i :: (strip left ++ strip right))
      (strip left ++ i :: strip right) := by
  have less (r : Record w) (m : r ∈ left) : score r < score (record n s i t) := by
    simpa [le] using passed r m
  cases dest : destination s t with
  | none =>
    have no : left = [] := by
      cases left with
      | nil => rfl
      | cons r tail =>
        have lt := less r List.mem_cons_self
        have ge := h.starts _ (mem List.mem_cons_self)
        simp [score,record,dest,Projected.Pending.pending_still] at lt ge
        omega
    rw [no]
    exact .refl _
  | some k =>
    cases typed with
    | write active =>
      apply delay
      intro j mj
      obtain ⟨r,m,rfl⟩ := List.mem_map.mp mj
      have lt := less r m
      simp only [score,record,dest,Projected.Pending.pending_moved,↓reduceIte] at lt
      exact ⟨h.cross _ _ active dest r (mem m) lt,earlier _ (List.mem_map_of_mem (mem m))⟩
    | _ => contradiction

def arrange (l : Layout) (observed : Nat → Bool) (n : Nat) (xs : Code w) :=
  strip ((scan l observed n xs).2.mergeSort le)

theorem sorted (l : Layout) (observed : Nat → Bool) (n : Nat) (xs : Code w)
    (well : xs.Pairwise Schedule.Before) : Change four sg xs (arrange l observed n xs) := by
  induction xs generalizing n with
  | nil =>
    simp only [arrange,scan,List.mergeSort_nil,strip,List.map_nil]
    exact .refl _
  | cons i xs ih =>
    let state := (scan l observed (n+1) xs).1
    let tail := (scan l observed (n+1) xs).2
    let item := record n state i (kind l i)
    obtain ⟨left,right,all,rest,small⟩ := List.mergeSort_cons trans total item tail
    obtain ⟨start,after⟩ := List.pairwise_cons.mp well
    have src : strip tail = xs := original _ _ _ _
    have perm : List.Perm (left ++ right) tail := rest ▸ List.mergeSort_perm tail le
    have sub : left ⊆ tail := fun _ m => perm.mem_iff.mp (List.mem_append_left _ m)
    have earlier : ∀ j ∈ strip tail, Schedule.Before i j := src.symm ▸ start
    have move := insert (four := four) (sg := sg) (invariant l observed (n+1) xs)
      (classified l i) earlier left right sub small
    apply ((ih (n+1) after).cons i).trans
    change Change _ _ (i :: strip (tail.mergeSort le)) (strip ((item :: tail).mergeSort le))
    rw [all,rest]
    simp only [strip,List.map_append,List.map_cons] at move ⊢
    exact move
#print axioms trans
#print axioms total
#print axioms insert
#print axioms sorted
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

def normal (four : Bool) : Change.Rule four where
  rewrite := fun _ _ xs => xs.map normalize
  correct := fun _ _ _ => normalize_all _

private instance beforeTest (i j : Instruction w) : Decidable (Schedule.Before i j) :=
  inferInstanceAs (Decidable (Schedule.movable i → Schedule.registers j i = true))

def rule (l : Layout) (obs : Nat → Bool) (four : Bool) : Change.Rule four where
  rewrite := fun _ _ xs =>
    if xs.Pairwise Schedule.Before then arrange l obs 0 xs else xs
  correct := by
    intro _ _ xs
    split
    · exact sorted _ _ _ _ (by assumption)
    · exact .refl _

def transform (l : Layout) (obs : Nat → Bool) (four : Bool) (u : FiniteUnit) :=
  (rule l obs four).apply ((normal four).apply u)

theorem unit_sound (l : Layout) (obs : Nat → Bool) (four : Bool) (u : FiniteUnit) :
    lower four (transform l obs four u).code = lower four u.code :=
  ((rule l obs four).lower_eq _).trans ((normal four).lower_eq _)

theorem valid (l : Layout) (obs : Nat → Bool) (four : Bool)
    {u : FiniteUnit} (ok : SSA.Valid u) : SSA.Valid (transform l obs four u) :=
  (rule l obs four).valid ((normal four).valid ok)

/-- The defensive fallback in the total change rule is never taken on
    legal inputs. Every block executes the reverse scan and stable sort. -/
theorem actual (l : Layout) (obs : Nat → Bool) (four : Bool) {u : FiniteUnit} (ok : SSA.Valid u)
    {pc b} (hb : u.code.blocks pc = some b) :
    (transform l obs four u).code.blocks pc =
      some { b with instructions := arrange l obs 0 (b.instructions.map normalize) } := by
  let v := (normal four).apply u
  let t := { b with instructions := b.instructions.map normalize }
  have someBlock : v.code.blocks pc = some t := by
    simp only [v,t,Change.Rule.apply,Change.Rule.unit,normal,hb,Option.map_some]
  have ssa := Schedule.ssa ((normal four).valid ok) someBlock
  change ((rule l obs four).unit v.code).blocks pc = some { t with
    instructions := arrange l obs 0 t.instructions }
  simp only [Change.Rule.unit,someBlock,rule]
  change some { t with instructions :=
      (if t.instructions.Pairwise Schedule.Before then arrange l obs 0 t.instructions else t.instructions) } = _
  split
  · rfl
  · exact False.elim (by apply ‹¬ _›; exact ssa)
#print axioms unit_sound
#print axioms valid
#print axioms actual
end Optimizer.Sir.Execution.Pending
