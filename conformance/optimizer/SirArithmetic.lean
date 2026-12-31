import Projected
import SirLattice
import SvLogic
import SvNumeric

namespace Optimizer.Sir.Execution.Sccp
open Projected

variable {w : Nat → Nat} {r j : Nat} {a b t : Table w}

namespace Table

def Le (a b : Table w) := ∀ r, Fact.Le (a r) (b r)

theorem Le.refl (a : Table w) : Le a a := fun _ => .refl _
theorem Le.trans (ab : Le a b) (bt : Le b t) : Le a t := fun _ => (ab _).trans (bt _)

theorem Le.between (ab : Le a b) (bt : Le b t) (same : a r = t r) : b r = t r := by
  apply Classical.byContradiction
  intro different
  have less := (bt r).decreases.2 different
  rw [← same] at less
  exact Nat.not_lt_of_ge (ab r).decreases.1 less

def merge (a : Table w) (r : Nat) (x : Fact (Word (w r))) : Table w :=
  fun j => if h : j = r then h.symm ▸ sccpJoin (a r) x else a j

@[simp] theorem hit (a : Table w) (r : Nat) (x : Fact (Word (w r))) :
    merge a r x r = Fact.join (a r) x := by simp [merge, sccp_join]

theorem miss {x : Fact (Word (w r))} (h : j ≠ r) : merge a r x j = a j := by
  simp [merge, h]

theorem grows (a : Table w) (r : Nat) (x : Fact (Word (w r))) : Le a (merge a r x) := by
  intro j
  by_cases eq : j = r
  · subst j; rw [hit]; exact (Fact.upper _ _).1
  · rw [miss eq]; exact .refl _

theorem bound (a : Table w) (r : Nat) (x : Fact (Word (w r))) : Fact.Le x (merge a r x r) := by
  rw [hit]; exact (Fact.upper _ _).2

def initial (w : Nat → Nat) (params : List Nat) : Table w := fun r =>
  if r ∈ params then sccpEntry _ else .unknown

theorem caller (w : Nat → Nat) (params : List Nat) (x : (r : Nat) → Word (w r)) :
    ∀ r ∈ params, Fact.holds (x r) (initial w params r) := by
  intro r m
  simp [initial, m, sccp_entry, Fact.holds]

end Table

structure Analysis (w : Nat → Nat) where
  executable : Nat → Bool
  values : Table w

namespace Analysis
variable {s t u : Analysis w}

def activate (s : Analysis w) (pc : Nat) : Analysis w :=
  { s with executable := fun b => decide (pc = b) || s.executable b }

def Le (s t : Analysis w) :=
  Table.Le s.values t.values ∧ ∀ pc, s.executable pc → t.executable pc

theorem Le.refl (s : Analysis w) : Le s s := ⟨.refl _, fun _ => id⟩

theorem Le.trans (h : Le s t) (g : Le t u) : Le s u :=
  ⟨h.1.trans g.1, fun _ m => g.2 _ (h.2 _ m)⟩

theorem activate_grows (s : Analysis w) (b : Nat) : Le s (s.activate b) :=
  ⟨.refl _, fun k m => by simp [activate, m]⟩

end Analysis

#print axioms Table.grows
#print axioms Table.bound
#print axioms Table.caller
#print axioms Analysis.Le.trans
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.SV
open Sir
variable {w k : Nat}

def byCount (op : Shift) (n : Nat) (x : BitVec w) : BitVec w :=
  match op with
  | .left => x <<< n
  | .right => x >>> n
  | .signedRight => x.sshiftRight n

def shiftWord (op : Shift) (x : Word w) (c : Word k) : Word w :=
  if c.mask = 0 then
    ⟨byCount op c.payload.toNat x.payload, byCount op c.payload.toNat x.mask⟩
  else unknown w

theorem shift_word (op : Shift) (x : Word w) (c : Word k) :
    decode (shiftWord op x c) = shift op (decode x) (decode c) := by
  simp only [shiftWord, shift, clear_mask]
  split
  · rename_i clear
    rw [unsigned_clear c clear]
    generalize c.payload.toNat = n
    funext i
    cases op with
    | left =>
      simp only [byDistance, decode, byCount, BitVec.getLsbD_shiftLeft,
        decide_eq_true i.isLt, Bool.true_and]
      split
      · rename_i h; simp [Nat.not_lt.mpr h]
      · rename_i h; simp [Nat.lt_of_not_ge h, logic, ofBit]
    | right =>
      simp only [byDistance, decode, shr, byCount, BitVec.getLsbD_ushiftRight, Nat.add_comm n]
      split
      · rfl
      · rename_i h
        simp only [BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt h)]
        rfl
    | signedRight =>
      simp only [byDistance, decode, byCount, BitVec.getLsbD_sshiftRight, Nat.add_comm n,
        decide_eq_false (Nat.not_le_of_lt i.isLt), Bool.not_false, Bool.true_and,
        BitVec.msb_eq_getLsbD_last]
      split <;> rfl
  · exact decode_unknown _

theorem zero_count (op : Shift) (x : Word w) (c : Word k) (clear : c.mask = 0)
    (zero : c.payload = 0) : shiftWord op x c = x := by
  cases op <;> simp [shiftWord, clear, zero, byCount]

#print axioms shift_word
#print axioms zero_count
end Optimizer.SV

/- SIR operates on declared register types. The narrow evaluator sign
   promotes only the left operand, while its wide counterpart pads both
   operands with zero. Keep this separate from SV context sizing. -/
namespace Optimizer.Sir.Execution.Alu
open SV
variable {u v w : Nat}

inductive Numeric where
  | arith (op : Arithmetic)
  | band | bor | bxor
  deriving DecidableEq

def Numeric.word (op : Numeric) (x y : Word w) :=
  match op with
  | .arith a => arithmeticWord a x y
  | .band => andWord x y
  | .bor => orWord x y
  | .bxor => xorWord x y

def Numeric.spec (op : Numeric) (x y : Vec w) : Vec w :=
  match op with
  | .arith a => arithmetic a x y
  | .band => fun i => bitAnd (x i) (y i)
  | .bor => fun i => bitOr (x i) (y i)
  | .bxor => fun i => bitXor (x i) (y i)

def trim (n : Nat) (x : Word w) : Word n :=
  ⟨x.payload.setWidth n, x.mask.setWidth n⟩

def size (u v w : Nat) := max (max u v) w

def eval (op : Numeric) (signed : Bool) (w : Nat) (x : Word u) (y : Word v) :=
  let n := size u v w
  trim w (op.word (castWord n signed x) (trim n y))

def shifted (op : Shift) (signed : Bool) (w : Nat) (x : Word u) (k : Word v) :=
  let n := max u w
  let sign := if op == .left then signed else op == .signedRight
  let p : Word n := if sign then ⟨x.payload.signExtend n, x.mask.signExtend n⟩ else trim n x
  trim w (shiftWord op p k)

theorem same (x : Word w) : trim w x = x := by simp [trim]

theorem cast_same (s : Bool) (x : Word w) : castWord w s x = x := by simp [castWord]

theorem typed_eval (op : Numeric) (sign : Bool) (x y : Word w) :
    eval op sign w x y = op.word x y := by
  unfold eval
  rw [show size w w w = w by unfold size; omega]
  simp [same, cast_same]

theorem numeric_word (op : Numeric) (x y : Word w) :
    decode (op.word x y) = op.spec (decode x) (decode y) := by
  cases op
  · exact arithmetic_word ..
  · exact and_word ..
  · exact or_word ..
  · exact xor_word ..

theorem conforms (op : Numeric) (sign : Bool) (x y : Word w) :
    decode (eval op sign w x y) = op.spec (decode x) (decode y) := by
  rw [typed_eval, numeric_word]

theorem typed_shift (op : Shift) (sign : Bool) (x : Word w) (k : Word v) :
    shifted op sign w x k = shiftWord op x k := by
  unfold shifted
  rw [Nat.max_self]
  simp [same]

theorem shift_conforms (op : Shift) (sign : Bool) (x : Word w) (k : Word v) :
    decode (shifted op sign w x k) = shift op (decode x) (decode k) := by
  rw [typed_shift, shift_word]

theorem neutral_shift (op : Shift) (sign : Bool) (x : Word w) (k : Word v)
    (zero : k.payload = 0) (known : k.mask = 0) :
    shifted op sign w x k = castWord w sign x := by
  rw [typed_shift, zero_count op x k known zero, cast_same]

/-- Explicit link to the signedness selected by the compiler dump. -/
theorem folded (op : Numeric) (left right dst : Bool) (x : Word u) (y : Word v) :
    eval op (Projected.sccpBinary left right dst) w x y = eval op left w x y := by
  rw [Projected.sccp_binary]

#print axioms typed_eval
#print axioms numeric_word
#print axioms conforms
#print axioms typed_shift
#print axioms shift_conforms
#print axioms neutral_shift
#print axioms folded
end Optimizer.Sir.Execution.Alu

namespace Optimizer.Sir.Execution.Alu
open SV
variable {u v w n : Nat}

def Numeric.simple : Numeric → BitVec n → BitVec n → BitVec n
  | .arith .add, x,y => x + y
  | .arith .sub, x,y => x - y
  | .arith .mul, x,y => x * y
  | .band, x,y => x &&& y
  | .bor, x,y => x ||| y
  | .bxor, x,y => x ^^^ y

theorem Numeric.known (op : Numeric) {x y : Word n} (hx : x.mask = 0) (hy : y.mask = 0) :
    op.word x y = ⟨op.simple x.payload y.payload, 0⟩ := by
  cases op with
  | arith a => cases a <;> simp [word, arithmeticWord, hx, hy, simple]
  | _ => simp [word, andWord, orWord, xorWord, simple, hx, hy]

theorem sub_truncate (x y : BitVec n) (h : w ≤ n) :
    (x - y).setWidth w = x.setWidth w - y.setWidth w := by
  by_cases zero : n = 0
  · have : w = 0 := by omega
    subst w; exact Subsingleton.elim ..
  rw [BitVec.sub_eq_add_neg, BitVec.sub_eq_add_neg, BitVec.neg_eq_not_add,
    BitVec.neg_eq_not_add, BitVec.setWidth_add _ _ h, BitVec.setWidth_add _ _ h,
    BitVec.setWidth_not h, BitVec.setWidth_ofNat_one_eq_ofNat_one_of_lt (by omega : 0 < n)]

theorem Numeric.truncate (op : Numeric) (x y : BitVec n) (h : w ≤ n) :
    (op.simple x y).setWidth w = op.simple (x.setWidth w) (y.setWidth w) := by
  cases op with
  | arith a =>
    cases a with
    | add => exact BitVec.setWidth_add x y h
    | sub => exact sub_truncate x y h
    | mul => exact BitVec.setWidth_mul x y h
  | _ => simp [simple]

def left (sign : Bool) (n w : Nat) (x : BitVec u) :=
  if sign && u < n && n ≤ 64 then (x.signExtend n).setWidth w else x.setWidth w

theorem narrow (op : Numeric) (sign : Bool) (w : Nat) {x : Word u} {y : Word v}
    (hx : x.mask = 0) (hy : y.mask = 0) :
    eval op sign w x y = ⟨op.simple (left sign (size u v w) w x.payload)
      (y.payload.setWidth w),0⟩ := by
  let n := size u v w
  have le : w ≤ n := Nat.le_max_right _ _
  have clear : (castWord n sign x).mask = 0 := by
    unfold castWord
    split <;> simp [hx, BitVec.signExtend]
  have same : (castWord n sign x).payload.setWidth w = left sign n w x.payload := by
    unfold castWord left
    split <;> simp [le]
  change trim w (op.word (castWord n sign x) (trim n y)) = _
  rw [op.known clear (by simp [trim,hy])]
  simp [trim, op.truncate _ _ le, same, le, n]

#print axioms Numeric.known
#print axioms sub_truncate
#print axioms Numeric.truncate
#print axioms narrow
end Optimizer.Sir.Execution.Alu

namespace Optimizer.Sir.Execution.Alu
open Projected
variable {u v w n : Nat}

theorem low_sign (x : BitVec u) (hw : w ≤ u) (hn : w ≤ n) :
    (x.signExtend n).setWidth w = x.setWidth w := by
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  have h := Nat.lt_of_lt_of_le hi hn
  simp only [BitVec.getLsbD_setWidth, BitVec.getLsbD_signExtend, if_pos (Nat.lt_of_lt_of_le hi hw),
    decide_eq_true h, Bool.true_and]

theorem cancel_left (sign : Bool) (x : BitVec u) (h : sccpCancel sign w u)
    (hn : w ≤ n) : left sign n w x = x.setWidth w := by
  rw [sccp_cancel] at h
  unfold left
  split
  · apply low_sign x _ hn
    simp only [Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq] at h
    grind
  · rfl

theorem left_same (sign : Bool) (n : Nat) (x : BitVec u) (h : u ≤ n) :
    left sign n u x = x := by
  rw [cancel_left sign x (by simp [sccp_cancel]) h, BitVec.setWidth_eq]

theorem one_width (b : BitVec u) (h : b.toNat = 1) : 0 < u ∧ b = 1 := by
  have pos : 0 < u := by
    have hi := b.isLt
    by_cases z : u = 0
    · simp [h,z] at hi
    · omega
  exact ⟨pos, by rw [← BitVec.setWidth_eq b, ← BitVec.ofNat_toNat, h]; rfl⟩

theorem one_right (b : BitVec u) (h : b.toNat = 1) : b.setWidth w = 1 := by
  obtain ⟨pos,rfl⟩ := one_width b h
  exact BitVec.setWidth_ofNat_one_eq_ofNat_one_of_lt pos

theorem one_left (b : BitVec u) (h : b.toNat = 1) (sign : Bool)
    (ok : positiveOne sign u) (le : w ≤ n) : left sign n w b = 1 := by
  unfold left
  split
  · rename_i promoted
    have u2 : u > 1 := by simp [positive_one] at ok; grind
    have msb : b.msb = false := by
      obtain ⟨_,rfl⟩ := one_width b h
      simp [BitVec.msb_one, show u ≠ 1 by omega]
    rw [BitVec.signExtend_eq_setWidth_of_msb_false msb,
      BitVec.setWidth_setWidth_of_le _ le, one_right _ h]
  · exact one_right b h

theorem zero_left (sign : Bool) (n w u : Nat) : left sign n w (0 : BitVec u) = 0 := by
  unfold left
  split <;> simp [BitVec.signExtend]

#print axioms low_sign
#print axioms cancel_left
#print axioms left_same
#print axioms one_left
#print axioms one_right
#print axioms zero_left
end Optimizer.Sir.Execution.Alu

namespace Optimizer.Sir.Execution.Alu
open SV Projected
variable {u v w : Nat}

theorem low_le (u v w : Nat) : w ≤ size u v w := Nat.le_max_right _ _

theorem cancel {op : Numeric} (sign : Bool) (x : Word u)
    (hop : op = .arith .sub ∨ op = .bxor)
    (h : sccpCancel sign w u) (hx : x.mask = 0) :
    eval op sign w x x = ⟨0,0⟩ := by
  rw [narrow op sign w hx hx, cancel_left sign _ h (low_le u u w)]
  rcases hop with rfl | rfl <;> simp [Numeric.simple]

private theorem clear_word {x : Word w} (h : x.mask = 0) : Word.mk x.payload 0 = x := by
  rw [← h]

theorem idempotent {op : Numeric} (sign : Bool) (x : Word w)
    (hop : op = .band ∨ op = .bor) (hx : x.mask = 0) : eval op sign w x x = x := by
  rw [typed_eval, op.known hx hx]
  rcases hop with rfl | rfl <;> simp [Numeric.simple] <;> exact clear_word hx

def usesZero (op : Numeric) : Prop :=
  op = .arith .add ∨ op = .bor ∨ op = .bxor

theorem zero_lhs {op : Numeric} (sign : Bool) (x : Word u) (y : Word w)
    (hop : usesZero op) (zero : x.payload = 0) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval op sign w x y = y := by
  rw [narrow op sign w hx hy, zero, zero_left]
  rcases hop with rfl | rfl | rfl <;> simp [Numeric.simple] <;> exact clear_word hy

theorem zero_rhs {op : Numeric} (sign : Bool) (x : Word w) (y : Word v)
    (hop : usesZero op) (zero : y.payload = 0) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval op sign w x y = x := by
  rw [narrow op sign w hx hy, zero, left_same sign _ _ (low_le w v w)]
  rcases hop with rfl | rfl | rfl <;> simp [Numeric.simple] <;> exact clear_word hx

theorem one_lhs (sign : Bool) (x : Word u) (y : Word w)
    (ok : positiveOne sign u) (one : x.payload.toNat = 1)
    (hx : x.mask = 0) (hy : y.mask = 0) :
    eval (.arith .mul) sign w x y = y := by
  rw [narrow _ sign w hx hy, one_left _ one sign ok (low_le u w w)]
  simp [Numeric.simple]
  exact clear_word hy

theorem one_rhs (sign : Bool) (x : Word w) (y : Word v)
    (one : y.payload.toNat = 1) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval (.arith .mul) sign w x y = x := by
  rw [narrow _ sign w hx hy, one_right _ one, left_same sign _ _ (low_le w v w)]
  simp [Numeric.simple]
  exact clear_word hx

theorem ones_lhs (sign : Bool) (x y : Word w)
    (ones : x.payload = BitVec.allOnes w) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval .band sign w x y = y := by
  rw [typed_eval, Numeric.known _ hx hy, ones]
  simp [Numeric.simple]
  exact clear_word hy

theorem ones_rhs (sign : Bool) (x y : Word w)
    (ones : y.payload = BitVec.allOnes w) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval .band sign w x y = x := by
  rw [typed_eval, Numeric.known _ hx hy, ones]
  simp [Numeric.simple]
  exact clear_word hx

theorem mul_lhs (sign : Bool) (x : Word u) (y : Word v)
    (hz : x.payload = 0) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval (.arith .mul) sign w x y = ⟨0,0⟩ := by
  rw [narrow _ sign w hx hy, hz, zero_left]
  simp [Numeric.simple]

theorem mul_rhs (sign : Bool) (x : Word u) (y : Word v)
    (hz : y.payload = 0) (hx : x.mask = 0) (hy : y.mask = 0) :
    eval (.arith .mul) sign w x y = ⟨0,0⟩ := by
  rw [narrow _ sign w hx hy, hz]
  simp [Numeric.simple]

theorem and_lhs (sign : Bool) (x : Word u) (y : Word v)
    (hz : x.payload = 0) (hx : x.mask = 0) :
    eval .band sign w x y = ⟨0,0⟩ := by
  simp only [eval, castWord]
  split <;> simp [trim, Numeric.word, andWord, hz, hx, BitVec.signExtend]

theorem and_rhs (sign : Bool) (x : Word u) (y : Word v)
    (hz : y.payload = 0) (hy : y.mask = 0) :
    eval .band sign w x y = ⟨0,0⟩ := by
  simp [eval, trim, Numeric.word, andWord, hz, hy]

#print axioms cancel
#print axioms idempotent
#print axioms zero_lhs
#print axioms zero_rhs
#print axioms one_lhs
#print axioms one_rhs
#print axioms ones_lhs
#print axioms ones_rhs
#print axioms mul_lhs
#print axioms mul_rhs
#print axioms and_lhs
#print axioms and_rhs
end Optimizer.Sir.Execution.Alu

namespace Optimizer.Sir.Execution.Alu
open Projected SV
variable {u v n w : Nat}

theorem cast_low (x : Word u) (sg : Bool) (h : sccpCancel sg w u) (le : w ≤ n) :
    trim w (castWord n sg x) = trim w x := by
  have plane (p : BitVec u) :
      ((if sg && u < n && n ≤ 64 then p.signExtend n else p.setWidth n).setWidth w) =
        p.setWidth w := by
    have eq := cancel_left sg p h le
    unfold left at eq
    split
    · rename_i test
      rw [if_pos test] at eq
      exact eq
    · simp [le]
  simp only [castWord, trim]
  split
  · rename_i test
    have a := plane x.payload
    have b := plane x.mask
    simp only [test, ↓reduceIte] at a b
    simp only [a, b]
  · simp [le]

theorem cast_clear (x : Word u) (sg : Bool) (h : u ≤ n) :
    (castWord n sg x).mask = 0 ↔ x.mask = 0 := by
  constructor
  · intro zero
    have eq := congrArg Word.mask (cast_low x sg (w := u) (by simp [sccp_cancel]) h)
    simp [trim, zero] at eq
    exact eq.symm
  · intro zero
    unfold castWord
    split <;> simp [BitVec.signExtend, zero]

theorem Numeric.low (op : Numeric) (a b y : Word n) (h : trim w a = trim w b)
    (le : w ≤ n) (mask : a.mask = 0 ↔ b.mask = 0) :
    trim w (op.word a y) = trim w (op.word b y) := by
  have p : a.payload.setWidth w = b.payload.setWidth w := congrArg Word.payload h
  have m : a.mask.setWidth w = b.mask.setWidth w := congrArg Word.mask h
  cases op with
  | arith op =>
    unfold word
    simp only [arithmeticWord, mask]
    split
    · cases op with
      | add => simp [trim, BitVec.setWidth_add _ _ le, p]
      | sub => simp [trim, sub_truncate _ _ le, p]
      | mul => simp [trim, BitVec.setWidth_mul _ _ le, p]
    · rfl
  | _ => simp [Numeric.word, trim, andWord, orWord, xorWord, p, m]

#print axioms cast_low
#print axioms cast_clear
#print axioms Numeric.low
end Optimizer.Sir.Execution.Alu
