import MirKnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def conflict (a b : KnownBits) (op : Cmp) :=
  if a.zero &&& b.one ||| a.one &&& b.zero ≠ 0 then
    match op with
    | .eq => some false
    | .ne => some true
    | _ => none
  else none

def compare (a b : KnownBits) (op : Cmp) : KnownBits :=
  match a.value, b.value with
  | some x,some y => constant (flag (test op x y))
  | _,_ =>
    match (conflict a b op).or (range op a b) with
    | some v => constant (flag v)
    | none => unknown.truncate 1

theorem conflict_ok (h : a.Holds x) (k : b.Holds y) (op : Cmp) {v : Bool}
    (hit : conflict a b op = some v) : v = test op x y := by
  unfold conflict at hit
  split at hit
  next diff =>
    have ne := impossible h k diff
    cases op <;> cases hit <;> simp [test,ne]
  next => contradiction

theorem for_flag (v : Bool) : (unknown.truncate 1).Holds (flag v) := by
  apply limited
  cases v <;> decide +kernel

theorem comparison (h : a.Holds x) (k : b.Holds y) (op : Cmp) :
    (a.compare b op).Holds (flag (test op x y)) := by
  unfold compare
  split
  next u v a1 b1 =>
    rw [determined h a1,determined k b1]
    exact exact_value _
  next =>
    split
    next v hit =>
      have eq : v = test op x y := by
        cases f : conflict a b op with
        | some z =>
          rw [f] at hit
          cases hit
          exact conflict_ok h k op f
        | none =>
          rw [f] at hit
          exact range_ok h k op hit
      rw [eq]
      exact exact_value _
    next => exact for_flag _

#print axioms conflict_ok
#print axioms for_flag
#print axioms comparison
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def shl (a : KnownBits) (n : Nat) : KnownBits := ⟨~~~(~~~a.zero <<< n),a.one <<< n⟩
def shr (a : KnownBits) (n : Nat) : KnownBits := ⟨~~~(~~~a.zero >>> n),a.one >>> n⟩

theorem left (h : a.Holds x) (n : Nat) : (a.shl n).Holds (x <<< n) := by
  intro i hi
  have prev := h (i-n) (by omega)
  simp only [shl,BitVec.getElem_shiftLeft,BitVec.getElem_not]
  grind

theorem right (h : a.Holds x) (n : Nat) : (a.shr n).Holds (x >>> n) := by
  intro i hi
  simp only [shr,BitVec.getElem_ushiftRight,BitVec.getElem_not]
  by_cases le : n+i < 64
  · have prev := h (n+i) le
    simp only [BitVec.getLsbD_eq_getElem le,BitVec.getElem_not]
    grind
  · simp only [BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt le)]
    decide

def shift (a b : KnownBits) (left : Bool) : KnownBits :=
  if a.value = some 0 then constant 0
  else match b.value with
  | some v => if left then a.shl (min v.toNat 64) else a.shr (min v.toNat 64)
  | none => unknown

theorem shift_ok (h : a.Holds x) (k : b.Holds y) (dir : Bool) :
    (a.shift b dir).Holds (if dir then x <<< y.toNat else x >>> y.toNat) := by
  unfold shift
  split
  next hit =>
    rw [← determined h hit]
    cases dir <;> simpa using exact_value 0
  next =>
    split
    next v hit =>
      rw [determined k hit]
      by_cases small : y.toNat ≤ 64
      · rw [Nat.min_eq_left small]
        cases dir
        · exact right h _
        · exact left h _
      · have big := Nat.le_of_not_ge small
        rw [Nat.min_eq_right big]
        cases dir
        · have eq : x >>> y.toNat = x >>> 64 := by
            ext i hi
            rw [BitVec.getElem_ushiftRight,BitVec.getElem_ushiftRight,
              BitVec.getLsbD_of_ge _ _ (by omega),BitVec.getLsbD_of_ge _ _ (by omega)]
          rw [eq]; exact right h _
        · have eq : x <<< y.toNat = x <<< 64 := by
            ext i hi
            simp only [BitVec.getElem_shiftLeft,decide_eq_true hi,
              decide_eq_true (by omega : i < y.toNat),Bool.not_true,Bool.false_and]
          rw [eq]; exact left h _
    next => exact any _

#print axioms left
#print axioms right
#print axioms shift_ok
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

theorem low_zeros (h : a.Holds x) (le : n ≤ (~~~a.zero).ctz.toNat) :
    2^n ∣ x.toNat := by
  rw [Nat.dvd_iff_mod_eq_zero]
  apply Nat.eq_of_testBit_eq
  intro i
  rw [Nat.testBit_mod_two_pow,BitVec.testBit_toNat]
  by_cases lt : i < n
  · have small := Nat.lt_of_lt_of_le lt le
    have hi := Nat.lt_of_lt_of_le small (trailing _)
    have z := BitVec.getLsbD_false_of_lt_ctz (x := ~~~a.zero) small
    rw [BitVec.getLsbD_eq_getElem hi,BitVec.getElem_not,Bool.not_eq_false'] at z
    rw [BitVec.getLsbD_eq_getElem hi]
    simp [(h i hi).2 z]
  · simp [lt]

theorem move_add (h : a.Holds x) (le : n ≤ (~~~a.zero).ctz.toNat)
    (nw : (~~~a.zero).toNat + y.toNat < 2^64) :
    (x+y) >>> n = (x >>> n) + (y >>> n) := by
  have upper := BitVec.le_def.mp (bounds h).2
  have eq : (x.toNat+y.toNat) / 2^n = x.toNat / 2^n + y.toNat / 2^n := by
    obtain ⟨k,hk⟩ := low_zeros h le
    rw [hk,Nat.mul_add_div (Nat.two_pow_pos _),Nat.mul_div_cancel_left _ (Nat.two_pow_pos _)]
  rw [← BitVec.toNat_inj]
  simp only [BitVec.toNat_ushiftRight,BitVec.toNat_add,Nat.shiftRight_eq_div_pow,
    Nat.mod_eq_of_lt (show x.toNat + y.toNat < 2^64 by omega),← eq]
  exact (Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.div_le_self _ _) (by omega))).symm

theorem move_mul (h : a.Holds x) (le : n ≤ y.ctz.toNat)
    (nw : (~~~a.zero).toNat * y.toNat < 2^64) :
    (x*y) >>> n = x * (y >>> n) := by
  have dvd := Nat.dvd_trans (Nat.pow_dvd_pow 2 le) (trailing_dvd y)
  have upper := Nat.mul_le_mul_right y.toNat (BitVec.le_def.mp (bounds h).2)
  rw [← BitVec.toNat_inj]
  simp only [BitVec.toNat_ushiftRight,BitVec.toNat_mul,Nat.shiftRight_eq_div_pow,
    Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt upper nw),← Nat.mul_div_assoc _ dvd]
  exact (Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.div_le_self _ _)
    (Nat.lt_of_le_of_lt upper nw))).symm

def shifted (k : BitVec 32) (n : Nat) : BitVec 32 := ((k.signExtend 64) >>> n).setWidth 32

theorem shifted_eq {k : BitVec 32} (pos : 0 ≤ k.toInt) (n : Nat) :
    (shifted k n).signExtend 64 = k.signExtend 64 >>> n := by
  have small : 2 * k.toNat < 2^32 := by
    rw [BitVec.toInt_eq_toNat_cond] at pos
    have bound := k.isLt
    split at pos <;> omega
  have high : 2 * (k.signExtend 64 >>> n).toNat < 2^32 := by
    rw [BitVec.signExtend_eq_setWidth_of_msb_false (BitVec.msb_eq_false_iff_two_mul_lt.mpr small),
      BitVec.toNat_ushiftRight,BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64),Nat.shiftRight_eq_div_pow]
    have le := Nat.div_le_self k.toNat (2^n)
    omega
  unfold shifted
  generalize k.signExtend 64 >>> n = v at high ⊢
  have eq : (v.setWidth 32).toNat = v.toNat := by
    rw [BitVec.toNat_setWidth,Nat.mod_eq_of_lt (by omega)]
  rw [BitVec.signExtend_eq_setWidth_of_msb_false
    (BitVec.msb_eq_false_iff_two_mul_lt.mpr (by rw [eq]; exact high))]
  exact BitVec.eq_of_toNat_eq (by rw [BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64),eq])

#print axioms low_zeros
#print axioms move_add
#print axioms move_mul
#print axioms shifted_eq
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

theorem move_shl (h : a.Holds x) (le : ~~~a.zero ≤ BitVec.allOnes 64 >>> i) (n : Nat) :
    (x <<< i) >>> n = if n ≤ i then x <<< (i-n) else x >>> (n-i) := by
  have upper := Nat.le_trans (BitVec.le_def.mp (bounds h).2) (BitVec.le_def.mp le)
  rw [BitVec.toNat_ushiftRight,BitVec.toNat_allOnes,Nat.shiftRight_eq_div_pow] at upper
  have hi := (Nat.le_div_iff_mul_le (Nat.two_pow_pos _)).mp upper
  have nw : x.toNat * 2^i < 2^64 := by omega
  rw [← BitVec.toNat_inj,BitVec.toNat_ushiftRight,BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow,Nat.shiftLeft_eq,Nat.mod_eq_of_lt nw]
  split
  next sn =>
    have eq := Nat.pow_add 2 (i-n) n
    rw [Nat.sub_add_cancel sn] at eq
    have small : x.toNat * 2^(i-n) < 2^64 := by
      apply Nat.lt_of_le_of_lt _ nw
      exact Nat.mul_le_mul_left _ (Nat.pow_le_pow_right (by decide) (Nat.sub_le ..))
    rw [eq,← Nat.mul_assoc,Nat.mul_div_cancel _ (Nat.two_pow_pos _),BitVec.toNat_shiftLeft,
      Nat.shiftLeft_eq,Nat.mod_eq_of_lt small]
  next sn =>
    have eq := Nat.pow_add 2 i (n-i)
    rw [Nat.add_sub_of_le (by omega)] at eq
    rw [eq,← Nat.div_div_eq_div_mul,Nat.mul_div_cancel _ (Nat.two_pow_pos _),
      BitVec.toNat_ushiftRight,Nat.shiftRight_eq_div_pow]

theorem count_lt {k : BitVec 8} (lt : k.toNat < 64) : count .x86 k = k.toNat :=
  Nat.mod_eq_of_lt lt

theorem count_sub {k s : BitVec 8} (lt : k.toNat < 64) (le : s.toNat ≤ k.toNat) :
    count .x86 (k-s) = k.toNat-s.toNat := by
  rw [count,BitVec.toNat_sub_of_le (BitVec.le_def.mpr le),Nat.mod_eq_of_lt (by omega)]

#print axioms move_shl
#print axioms count_lt
#print axioms count_sub
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Native
open MirDce
open Arithmetic (KnownBits Cmp Expr)
open Arithmetic.KnownBits

namespace Fold

inductive Plan where
  | single (value : Expr)
  | pair (x y : Reg) (action : PairExpr)
  deriving DecidableEq

def mov (x : Reg) : Plan := .single (.immediate .x86 x .mov)

def byPower (x : Reg) (rem : Bool) (k : Word) : Plan :=
  if rem then
    if k-1 ≤ (BitVec.allOnes 32).setWidth 64 then .single (.immediate .x86 x (.andImm (k-1)))
    else .pair x x (.mask (k-1))
  else
    if k = 1 then mov x
    else .single (.immediate .x86 x (.shrImm (k.ctz.setWidth 8)))

def copyTest (u : Reg → KnownBits) (x : Reg) (k : Cmp) (v : BitVec 32) :=
  if ((k = .ne ∧ v = 0) ∨ (k = .eq ∧ v = 1)) ∧ (u x).boolean then some (mov x) else none

def optimized (u : Reg → KnownBits) (bmi : Bool) (c t f : Reg) : Option Plan :=
  if (u t).value = some 0 ∧ (u f).value = some 1 then
    some (.single (.cmpImm .eq c 0))
  else if (u t).value = some 1 ∧ (u f).value = some 0 then
    if (u c).boolean then some (mov c) else some (.single (.cmpImm .ne c 0))
  else if (u f).value = some 0 ∧ (u c).boolean ∧ (u t).boolean then
    some (.single (.binary (.narrow .and) c t))
  else if (u t).value = some 1 ∧ (u c).boolean ∧ (u f).boolean then
    some (.single (.binary (.narrow .or) c f))
  else if (u t).value = some 0 ∧ (u f).boolean then
    some (.pair c f (.invertAnd (bmi && (u c).boolean)))
  else none

def scale (u : Reg → KnownBits) (x y : Reg) (n : Nat) : Option Plan := do
  let factor ← (u y).value
  if n ≤ factor.ctz.toNat ∧ (~~~(u x).zero).toNat * factor.toNat < 2^64 then
    some (.pair x x (.scale (factor >>> n)))
  else none

def left (u : Reg → KnownBits) (x : Reg) (m k : BitVec 8) : Option Plan :=
  if m.toNat < 64 ∧ ~~~(u x).zero ≤ BitVec.allOnes 64 >>> m.toNat then
    some (.single (.immediate .x86 x
      (if k.toNat ≤ m.toNat then .shlImm (m-k) else .shrImm (k-m))))
  else none

def add (u : Reg → KnownBits) (x : Reg) (m : BitVec 32) (k : BitVec 8) : Option Plan :=
  if 0 ≤ m.toInt ∧ k.toNat ≤ (~~~(u x).zero).ctz.toNat ∧
      (~~~(u x).zero).toNat + (m.signExtend 64).toNat < 2^64 then
    some (.pair x x (.shiftAdd k (shifted m k.toNat)))
  else none

def multiply (u : Reg → KnownBits) (x : Reg) (m : BitVec 32) (k : BitVec 8) : Option Plan :=
  if 0 < m.toInt ∧ k.toNat ≤ (m.signExtend 64).ctz.toNat ∧
      (~~~(u x).zero).toNat * (m.signExtend 64).toNat < 2^64 then
    some (.single (.mulImm false x (shifted m k.toNat)))
  else none

def sameArm (t f : Reg) := decide (t = f)

def pairedShift (a b : KnownBits) (n : BitVec 8) (i : BitVec 32) :=
  decide (1 ≤ n.toNat ∧ n.toNat ≤ 63 ∧ ~~~a.zero ≤ BitVec.allOnes 64 >>> n.toNat ∧
    i.toInt = (n.toNat : Int) ∧ (~~~b.zero).toNat < 64 - n.toNat)

def constShift (v : Word) (b : KnownBits) (i : BitVec 32) :=
  decide (1 ≤ i.toInt ∧ i.toInt ≤ 63 ∧ v.ctz.toNat ≥ i.toNat ∧
    (~~~b.zero).toNat < 64 - i.toNat)

def redundantInput (small right : Bool) (a : KnownBits) (mask : Word) : Bool :=
  if small then
    let rest := (~~~a.zero &&& ((BitVec.allOnes 32).setWidth 64)) &&& ~~~(mask &&& ((BitVec.allOnes 32).setWidth 64))
    if right then decide (rest = 0) else decide (rest = 0)
  else
    let rest := ~~~a.zero &&& ~~~mask
    if right then decide (rest = 0) else decide (rest = 0)

def scatterBool (a : KnownBits) := decide (a.zero &&& ~~~1 = ~~~1)

def projectBit (small : Bool) (mask v : Word) (k : BitVec 8) :=
  let bit := (v >>> k.toNat) &&& 1
  if small then decide (mask = 1 ∧ k.toNat < 64 ∧ bit = 1)
  else decide (mask = 1 ∧ k.toNat < 64 ∧ bit = 1)

def absent (small left : Bool) (bits : KnownBits) (orMask effective : Word) : Bool :=
  let active := (~~~bits.zero &&& orMask) &&& effective
  if small then
    if left then decide (active = 0) else decide (active = 0)
  else
    if left then decide (active = 0) else decide (active = 0)

def retain (small left : Bool) (x : Reg) (bits : KnownBits) (effective : Word) : Plan :=
  let extra := ~~~bits.zero &&& ~~~effective
  let ready :=
    if small then
      if left then decide (extra = 0) else decide (extra = 0)
    else
      if left then decide (extra = 0) else decide (extra = 0)
  if ready then mov x
  else if small || decide (effective ≤ ((BitVec.allOnes 32).setWidth 64)) then
    .single (.immediate .x86 x (.andImm32 (effective.setWidth 32)))
  else .single (.immediate .x86 x (.andImm effective))

def shiftTwice (x : Reg) (n : Nat) : Plan :=
  if n < 64 then .single (.immediate .x86 x (.shrImm (BitVec.ofNat 8 n)))
  else .single (.literal 0)

def lastBit (mask : Word) (k : BitVec 8) := decide (mask >>> k.toNat = 1)

def maskedShift (x : Reg) (bits : KnownBits) (n occurrences : Nat) (mask : Word) : Option Plan :=
  if n < 64 then
    let k := BitVec.ofNat 8 n
    if ((~~~bits.zero) >>> n) &&& ~~~mask = 0 then
      some (.single (.immediate .x86 x (.shrImm k)))
    else if occurrences = 1 ∧ mask ≤ ((BitVec.allOnes 32).setWidth 64) then
      some (.pair x x (.shiftMask k (mask.setWidth 32)))
    else none
  else none

def validShift (k : BitVec 8) := decide (0 < k.toNat ∧ k.toNat < 64)

theorem range (k : BitVec 8) : validShift k ↔ 1 ≤ k.toNat ∧ k.toNat ≤ 63 := by
  rw [validShift,decide_eq_true_eq]
  omega

end Fold

#print axioms Fold.range
end Optimizer.Mir.Native
