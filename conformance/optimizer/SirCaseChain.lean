import SirAlgebraic
import SvNumeric

namespace Optimizer.Sir.Execution.CaseSplit
open SV

/-- The list is ordered from the branch back to the comparison. -/
inductive Alias where
  | copy | convert | invert
  deriving DecidableEq

def Alias.run : Alias → Word 1 → Word 1
  | .copy => castWord 1 false
  | .convert => Alu.toTwoState 1
  | .invert => Alu.logicNot 1

def Alias.truth : Alias → Truth → Truth
  | .copy, t => t
  | .convert, .ambiguous => .no
  | .convert, t => t
  | .invert, t => t.invert

theorem one (a : Alias) (t : Truth) : a.run t.word = (a.truth t).word := by
  cases a <;> cases t <;> rfl

def executeAliases : List Alias → Word 1 → Word 1
  | [], x => x
  | a::xs, x => a.run (executeAliases xs x)

/-- The outcome of the suffix on a definite or an ambiguous input.
    A raw X takes the true edge because Branch reads its payload. -/
structure Outcomes where
  inverted : Bool
  unknownEdge : Bool

def raw : Outcomes := ⟨false,Projected.initialUnknown⟩

def Outcomes.add (s : Outcomes) : Alias → Outcomes
  | .copy => s
  | .invert => { s with inverted := !s.inverted }
  | .convert => { s with unknownEdge := s.inverted }

def Outcomes.test (s : Outcomes) : Truth → Bool
  | .no => s.inverted
  | .yes => !s.inverted
  | .ambiguous => s.unknownEdge

def through (xs : List Alias) (t : Truth) := xs.foldr Alias.truth t

theorem add_test (s : Outcomes) (a : Alias) (t : Truth) : (s.add a).test t = s.test (a.truth t) := by
  cases a <;> cases t <;> simp [Outcomes.add, Outcomes.test, Alias.truth, Truth.invert]

theorem fold_test (xs : List Alias) (s : Outcomes) (t : Truth) :
    (xs.foldl Outcomes.add s).test t = s.test (through xs t) := by
  induction xs generalizing s with
  | nil => rfl
  | cons a xs ih => rw [List.foldl_cons, ih, add_test]; rfl

theorem forward (xs : List Alias) (t : Truth) : executeAliases xs t.word = (through xs t).word := by
  induction xs with
  | nil => rfl
  | cons a xs ih => rw [executeAliases, ih, one]; rfl

def outcomes (xs : List Alias) := xs.foldl Outcomes.add raw

theorem backward (xs : List Alias) (t : Truth) :
    ((executeAliases xs t.word).payload != 0) = (outcomes xs).test t := by
  rw [outcomes, fold_test, forward]
  cases through xs t <;> rfl

#print axioms one
#print axioms fold_test
#print axioms forward
#print axioms backward
end Optimizer.Sir.Execution.CaseSplit

/- The exact case test is directional. The selector and the constant
   have equal widths throughout the accepted copy chain. -/
namespace Optimizer.Sir.Execution.CaseSplit
open SV Projected

structure Test (n : Nat) where
  op : Equality
  negative : Bool
  right : Bool
  value : BitVec n
  aliases : List Alias

namespace Test
variable {n : Nat} (c : Test n) (x : Word n)

def constant : Word n := ⟨c.value, 0⟩

def base := if c.right then eqWord c.op c.constant x else eqWord c.op x c.constant

def taken := (executeAliases c.aliases ((c.base x).negative c.negative).word).payload != 0

def equalEdge := Projected.equalEdge (!c.negative) (outcomes c.aliases).inverted

def wildcardRhs := wildcardRight (c.op == .wildcard) c.right

def allow (known : Bool) := provesEquality known (c.op == .caseEq) c.wildcardRhs
  (outcomes c.aliases).unknownEdge c.equalEdge

theorem outcome : c.taken x = match c.base x with
    | .yes => c.equalEdge
    | .no => !c.equalEdge
    | .ambiguous => (outcomes c.aliases).unknownEdge := by
  rw [taken, backward]
  unfold equalEdge
  generalize outcomes c.aliases = result
  cases result with
  | mk inverted unknownEdge => cases c.base x <;> cases c.negative <;> cases inverted <;> rfl

theorem exact (clear : x.mask = 0) :
    c.base x = if x.payload = c.value then .yes else .no := by
  unfold base
  cases c.op <;> cases c.right <;>
    simp [constant, eqWord, mismatches, ambiguous, clear] <;> grind

theorem case_mask (kind : c.op = .caseEq) (dirty : x.mask ≠ 0) : c.base x = .no := by
  simp [base, kind, eqWord, mismatches, constant, BitVec.or_eq_zero_iff]
  grind

theorem unknown (kind : c.op ≠ .caseEq) (plain : c.wildcardRhs = false) (dirty : x.mask ≠ 0) :
    c.base x = .no ∨ c.base x = .ambiguous := by
  cases h : c.op <;> cases f : c.right <;>
    simp [wildcardRhs, Projected.wildcard_right, h, f, base, eqWord, ambiguous, constant] at kind plain ⊢ <;> grind

/-- A taken matching edge is evidence of an exact, unmasked value. -/
theorem establishes {known : Bool} (safe : known → x.mask = 0) (allowed : c.allow known) :
    c.taken x = c.equalEdge ↔ x = c.constant := by
  by_cases clear : x.mask = 0
  · rw [outcome, c.exact x clear]
    have same : x = c.constant ↔ x.payload = c.value := by
      cases x; simp_all [constant]
    rw [same]
    by_cases hit : x.payload = c.value <;> cases c.equalEdge <;> simp [hit]
  · have ne : x ≠ c.constant := fun e => clear (by rw [e]; rfl)
    simp only [ne, iff_false]
    have noMatch (bad : c.base x = .no) : ¬ c.taken x = c.equalEdge := by
      rw [outcome, bad]; cases c.equalEdge <;> simp
    by_cases kind : c.op = .caseEq
    · exact noMatch (c.case_mask x kind clear)
    have no := mt safe clear
    simp only [allow, proves_equality, Bool.or_eq_true, Bool.and_eq_true, Bool.not_eq_true',
      beq_iff_eq, bne_iff_ne, no, kind, Bool.false_eq_true, false_or] at allowed
    rcases c.unknown x kind allowed.1 clear with miss | maybe
    · exact noMatch miss
    · rw [outcome, maybe]
      exact allowed.2

#print axioms establishes
#print axioms outcome
#print axioms exact
#print axioms case_mask
#print axioms unknown
end Test
end Optimizer.Sir.Execution.CaseSplit

namespace Optimizer.Sir.Execution.CaseSplit
open Projected
variable {n : Nat}

def positions (k : BitVec n) : Nat → List (Test n) → List Nat
  | _, [] => []
  | i, c :: cs =>
    let rest := positions k (i+1) cs
    if c.value = k then i :: rest else rest

theorem ordered (k : BitVec n) (cs : List (Test n)) (i : Nat) :
    (positions k i cs).Pairwise (· < ·) ∧ ∀ j ∈ positions k i cs, i ≤ j := by
  induction cs generalizing i with
  | nil => simp [positions]
  | cons c cs ih =>
    obtain ⟨ord, lo⟩ := ih (i+1)
    simp only [positions]
    split
    · exact ⟨List.pairwise_cons.mpr ⟨lo, ord⟩, fun j mem =>
        (List.mem_cons.mp mem).elim (fun eq => eq ▸ Nat.le_refl i)
          (fun later => Nat.le_of_lt (lo _ later))⟩
    · exact ⟨ord, fun j m => Nat.le_of_lt (lo j m)⟩

theorem partition (xs : List Nat) (i : Nat) :
    casePresent xs i = false ↔ ∀ j ∈ xs, j < i := by
  simp only [case_present, decide_eq_false_iff_not]
  induction xs with
  | nil => simp
  | cons j js ih =>
    by_cases h : j < i
    · simp [h, ih]
    · simp [h]

theorem before (k : BitVec n) (cs : List (Test n)) (i j : Nat) :
    (∀ p ∈ positions k i cs, p < i + j) ↔ ∀ c ∈ cs.drop j, c.value ≠ k := by
  induction cs generalizing i j with
  | nil => simp [positions]
  | cons c cs ih =>
    cases j with
    | zero =>
      have next := ih (i+1) 0
      simp only [Nat.add_zero, List.drop_zero] at next ⊢
      by_cases eq : c.value = k
      · simp [positions, eq]
      · have lo := (ordered k cs (i+1)).2
        simp only [positions, ↓reduceIte, List.forall_mem_cons, eq, ne_eq, not_false_eq_true,
          true_and, ← next]
        exact forall_congr' fun p => imp_congr_right fun m => by have := lo p m; omega
    | succ j =>
      have eq : i + (j+1) = (i+1) + j := by omega
      rw [eq, List.drop_succ_cons, ← ih (i+1) j]
      simp only [positions]
      split
      · simp [show i < i+1+j by omega]
      · exact Iff.rfl

theorem no_later (k : BitVec n) (cs : List (Test n)) (i : Nat) :
    casePresent (positions k 0 cs) i = false ↔ ∀ c ∈ cs.drop i, c.value ≠ k := by
  rw [partition]
  simpa using before k cs 0 i

#print axioms ordered
#print axioms partition
#print axioms no_later
end Optimizer.Sir.Execution.CaseSplit

namespace Optimizer.Sir.Execution.CaseSplit
open Projected
variable {n : Nat} {k : BitVec n} {x : Word n} {cs : List (Test n)}

def select (x : Word n) (cs : List (Test n)) := cs.find? fun t => t.taken x == t.equalEdge

theorem misses (different : ∀ c ∈ cs, c.value ≠ k) : select ⟨k,0⟩ cs = none := by
  change List.find? _ cs = none
  apply List.find?_eq_none.mpr
  intro c m
  have ne := Ne.symm (different c m)
  rw [c.outcome, c.exact ⟨k,0⟩ rfl, if_neg ne]
  cases c.equalEdge <;> simp

theorem thread {source : Test n} {known : Bool} {i : Nat}
    (clear : known → x.mask = 0) (allowed : source.allow known)
    (matched : source.taken x = source.equalEdge)
    (absent : casePresent (positions source.value 0 cs) i = false) :
    select x (cs.drop i) = none := by
  rw [(source.establishes x clear allowed).mp matched]
  exact misses ((no_later _ _ _).mp absent)

/-- X can take the equal edge of raw ==. A conversion after equality
    makes that impossible. A wildcard on the selector still matches. -/
private def rawTest : Test 2 := ⟨.logical, false, true, 0, []⟩
private def wildcard : Test 2 := { rawTest with op := .wildcard }
private def checked : Test 2 := { rawTest with aliases := [.convert] }
private def masked : Word 2 := ⟨1,1⟩

theorem ambiguous :
    rawTest.taken masked = rawTest.equalEdge ∧ rawTest.allow false = false ∧
    wildcard.taken masked = wildcard.equalEdge ∧ wildcard.allow false = false ∧
    checked.taken masked ≠ checked.equalEdge ∧ checked.allow false = true ∧
    ({ checked with op := .wildcard }).allow false = false := by decide

theorem order :
    ({ checked with aliases := [.invert,.convert] }).allow false = true ∧
    ({ checked with aliases := [.convert,.invert] }).allow false = false := by decide

theorem repeated :
    let tests := [checked, { checked with value := 2 }, checked]
    casePresent (positions 0 0 tests) 1 = true ∧
    casePresent (positions 0 0 tests) 2 = true ∧
    casePresent (positions 0 0 tests) 3 = false := by decide

#print axioms misses
#print axioms thread
#print axioms ambiguous
#print axioms order
#print axioms repeated
end Optimizer.Sir.Execution.CaseSplit

/- Reconstruct a comparison with an immediate on either side and an
   arbitrary sequence of one-bit aliases consumed by a branch. -/
namespace Optimizer.Sir.Execution.CaseSplit
open SV
variable {w : Nat → Nat} {x : Nat}

structure Flag (w : Nat → Nat) where
  reg : Nat
  one : w reg = 1

def resize {n m : Nat} (h : n = m) (v : Word n) : Word m := h ▸ v

theorem resize_back {n m : Nat} (h : n = m) (v : Word n) :
    resize h.symm (resize h v) = v := by cases h; rfl

def Flag.get (d : Flag w) (s : Frame w) : Word 1 := resize d.one (s.regs d.reg)

def Flag.set (d : Flag w) (s : Frame w) (v : Word 1) :=
  write id s d.reg (resize d.one.symm v)

theorem Flag.read (d : Flag w) (s : Frame w) (v : Word 1) :
    d.get (d.set s v) = v := by
  simp only [get, set, write, ↓reduceDIte]
  exact resize_back d.one.symm v

theorem Flag.raw (d : Flag w) (s : Frame w) :
    (s.regs d.reg).payload = 0 ↔ (d.get s).payload = 0 := by
  have aux {n m : Nat} (eq : n = m) (v : Word n) :
      v.payload = 0 ↔ (resize eq v).payload = 0 := by cases eq; rfl
  exact aux d.one _

inductive Decision (w : Nat → Nat) (x : Nat) where
  | compare (op : Equality) (negative right : Bool) (value : BitVec (w x))
      (k : Nat) (fit : w k = w x) (sep : k ≠ x) (dst : Flag w)
  | unary (a : Alias) (dst : Flag w) (input : Decision w x)

namespace Decision

def dst : Decision w x → Flag w
  | .compare _ _ _ _ _ _ _ d | .unary _ d _ => d

def test : Decision w x → Test (w x)
  | .compare op neg right value .. => ⟨op, neg, right, value, []⟩
  | .unary a _ c => { c.test with aliases := a :: c.test.aliases }

def cmp {n : Nat} (op : Equality) (neg : Bool) (a b : Word n) :=
  ((eqWord op a b).negative neg).word

def code : Decision w x → Code w
  | .compare op neg right v k fit _ d =>
    [.imm k (resize fit.symm ⟨v,0⟩),
      if right then Alu.binary w d.reg k x fun a b =>
        resize d.one.symm (cmp op neg (resize fit a) b)
      else Alu.binary w d.reg x k fun a b =>
        resize d.one.symm (cmp op neg a (resize fit b))]
  | .unary a d c =>
    c.code ++ [Alu.unary w d.reg c.dst.reg fun z =>
      resize d.one.symm (a.run (resize c.dst.one z))]

def result (c : Decision w x) (y : Word (w x)) :=
  executeAliases c.test.aliases ((c.test.base y).negative c.test.negative).word

def run (s : Frame w) : Decision w x → Frame w
  | .compare op neg right v k fit sep d =>
    d.set (write id s k (resize fit.symm ⟨v,0⟩))
      ((compare op neg right v k fit sep d).result (s.regs x))
  | .unary a d c => d.set (run s c) (a.run (c.dst.get (run s c)))

theorem value (s : Frame w) (c : Decision w x) : c.dst.get (c.run s) = c.result (s.regs x) := by
  induction c with
  | compare => exact Flag.read ..
  | unary a d c ih => rw [run, dst, Flag.read, ih]; rfl

theorem world (s : Frame w) (c : Decision w x) : (c.run s).world = s.world := by
  induction c with
  | compare => rfl
  | unary a d c ih => exact ih

private theorem constant (s : Frame w) {k : Nat} (fit : w k = w x)
    (v : BitVec (w x)) (four : Bool) (sg : Nat → Bool) :
    execute four sg (.imm k (resize fit.symm ⟨v,0⟩)) s =
      ([], write id s k (resize fit.symm ⟨v,0⟩), none) := by
  have zero {n m : Nat} (eq : n = m) (b : BitVec n) :
      (resize eq ⟨b,0⟩).mask = 0 := by cases eq; rfl
  simp only [execute, ← zero fit.symm v]
  split <;> rfl

theorem evaluate (s : Frame w) (c : Decision w x) (four : Bool) (sg : Nat → Bool) :
    body four sg c.code s = ([], c.run s, none) := by
  induction c with
  | compare op neg right v k fit sep d =>
    cases right <;>
      simp only [code, body, constant s fit v four sg, Alu.binary_value, List.append_nil, write,
        ↓reduceDIte, sep, resize_back fit.symm, run, Flag.set, result, test, executeAliases,
        Test.base, Test.constant, Bool.false_eq_true, ↓reduceIte, cmp]
  | unary a d c ih =>
    rw [code, body_append, ih]
    simp only [body, Alu.unary_value, List.append_nil]
    rfl

#print axioms Flag.read
#print axioms Flag.raw
#print axioms value
#print axioms world
#print axioms evaluate
end Decision
end Optimizer.Sir.Execution.CaseSplit
