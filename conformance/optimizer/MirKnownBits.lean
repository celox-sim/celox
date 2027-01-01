import MirArithmetic

namespace Optimizer.Mir.Arithmetic
open MirDce

/-- Machine-width facts. Both masks start at zero. A bit can be learned
    at most once for any destination reached by the machine. -/
structure KnownBits where
  zero : Word
  one : Word
  deriving DecidableEq

namespace KnownBits
variable {a b : KnownBits} {x y : Word}

def unknown : KnownBits := ⟨0,0⟩
def constant (v : Word) : KnownBits := ⟨~~~v,v⟩
def refine (a b : KnownBits) : KnownBits := ⟨a.zero ||| b.zero,a.one ||| b.one⟩
def join (a b : KnownBits) : KnownBits := ⟨a.zero &&& b.zero,a.one &&& b.one⟩

def Holds (a : KnownBits) (x : Word) :=
  ∀ i (hi : i < 64), (a.one[i] → x[i]) ∧ (a.zero[i] → ¬x[i])

theorem any (x : Word) : unknown.Holds x := by simp [unknown,Holds]

theorem exact_value (x : Word) : (constant x).Holds x := by simp [constant,Holds]

theorem refined : (a.refine b).Holds x ↔ a.Holds x ∧ b.Holds x := by
  simp only [refine,Holds,BitVec.getElem_or,Bool.or_eq_true]
  grind

theorem joined (h : a.Holds x ∨ b.Holds x) : (a.join b).Holds x := by
  intro i hi
  have f := Or.imp (fun e => e i hi) (fun e => e i hi) h
  simp only [join,BitVec.getElem_and,Bool.and_eq_true]
  grind

theorem agree (h : a.Holds x) (i : Nat) (hi : i < 64)
    (hk : (a.zero ||| a.one)[i]) : a.one[i] = x[i] := by
  have eq := h i hi
  simp only [BitVec.getElem_or,Bool.or_eq_true] at hk
  grind

theorem bounds (h : a.Holds x) : a.one ≤ x ∧ x ≤ ~~~a.zero := by
  have below (u v : Word) (m : ∀ i (hi : i < 64), u[i] → v[i]) : u ≤ v := by
    have eq : u &&& v = u := by
      ext i hi
      have a := m i hi
      simp only [BitVec.getElem_and]
      grind
    exact BitVec.le_def.mpr (calc
      u.toNat = (u &&& v).toNat := by rw [eq]
      _ ≤ v.toNat := by rw [BitVec.toNat_and]; exact Nat.and_le_right)
  refine ⟨below _ _ (fun i hi => (h i hi).1),below _ _ ?_⟩
  intro i hi hx
  simp only [BitVec.getElem_not]
  have eq := h i hi
  grind

end KnownBits

#print axioms KnownBits.any
#print axioms KnownBits.exact_value
#print axioms KnownBits.refined
#print axioms KnownBits.joined
#print axioms KnownBits.agree
#print axioms KnownBits.bounds
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def value (a : KnownBits) := if a.zero ||| a.one = BitVec.allOnes 64 then some a.one else none
def truth (a : KnownBits) :=
  if a.one ≠ 0 then some true else if a.zero = BitVec.allOnes 64 then some false else none
def boolean (a : KnownBits) := decide (a.zero &&& (~~~1) = ~~~1)

theorem determined (h : a.Holds x) (hit : a.value = some y) : y = x := by
  obtain ⟨eq,rfl⟩ := (Option.ite_none_right_eq_some.mp hit).imp_right Option.some.inj
  ext i hi
  apply agree h i hi
  rw [eq]; exact BitVec.getElem_allOnes i hi

theorem all_zero (h : a.Holds x) (all : a.zero = BitVec.allOnes 64) : x = 0 := by
  have hi := BitVec.le_def.mp (bounds h).2
  simp [all] at hi
  exact BitVec.eq_of_toNat_eq hi

theorem test_of_truth (h : a.Holds x) {b : Bool} (hit : a.truth = some b) :
    b = (x != 0) := by
  unfold truth at hit
  split at hit
  next ne =>
    cases hit
    have nz : x ≠ 0 := by
      intro e
      apply ne
      have lo := BitVec.le_def.mp (bounds h).1
      simp [e] at lo
      exact BitVec.eq_of_toNat_eq lo
    exact (bne_iff_ne.mpr nz).symm
  next =>
    obtain ⟨eq,rfl⟩ := (Option.ite_none_right_eq_some.mp hit).imp_right Option.some.inj
    rw [all_zero h eq]; rfl

theorem bool_value (h : a.Holds x) (bit : a.boolean) : x = 0 ∨ x = 1 := by
  have fixed : a.zero &&& ~~~1 = ~~~1 := of_decide_eq_true bit
  have narrow : x &&& 1 = x := by
    ext i hi
    have pair := h i hi
    have e := congrArg (fun v : Word => v[i]) fixed
    simp only [BitVec.getElem_and,BitVec.getElem_not] at e ⊢
    grind
  have le : x.toNat ≤ 1 := calc
    x.toNat = (x &&& 1).toNat := by rw [narrow]
    _ ≤ (1 : Word).toNat := by rw [BitVec.toNat_and]; exact Nat.and_le_right
  rcases (show x.toNat = 0 ∨ x.toNat = 1 by omega) with f | f
  · exact .inl (BitVec.eq_of_toNat_eq f)
  · exact .inr (BitVec.eq_of_toNat_eq f)

#print axioms determined
#print axioms all_zero
#print axioms test_of_truth
#print axioms bool_value
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def truncate (a : KnownBits) (m : Word) : KnownBits := ⟨a.zero ||| ~~~m,a.one &&& m⟩
def invert (a : KnownBits) : KnownBits := ⟨a.one,a.zero⟩
def band (a b : KnownBits) : KnownBits := ⟨a.zero ||| b.zero,a.one &&& b.one⟩
def bor (a b : KnownBits) : KnownBits := ⟨a.zero &&& b.zero,a.one ||| b.one⟩
def bxor (a b : KnownBits) : KnownBits :=
  ⟨a.zero &&& b.zero ||| a.one &&& b.one, a.zero &&& b.one ||| a.one &&& b.zero⟩

theorem trunc (h : a.Holds x) (m : Word) : (a.truncate m).Holds (x &&& m) := by
  intro i hi
  have eq := h i hi
  simp only [truncate,BitVec.getElem_or,BitVec.getElem_and,BitVec.getElem_not]
  grind

theorem limited (eq : x &&& m = x) : (unknown.truncate m).Holds x := by
  simpa only [eq] using trunc (any x) m

theorem inv (h : a.Holds x) : a.invert.Holds (~~~x) := by
  intro i hi
  have eq := h i hi
  simp only [invert,BitVec.getElem_not]
  grind

theorem and_ok (h : a.Holds x) (k : b.Holds y) : (a.band b).Holds (x &&& y) := by
  intro i hi
  have l := h i hi
  have r := k i hi
  simp only [band,BitVec.getElem_or,BitVec.getElem_and]
  grind

theorem or_ok (h : a.Holds x) (k : b.Holds y) : (a.bor b).Holds (x ||| y) := by
  intro i hi
  have l := h i hi
  have r := k i hi
  simp only [bor,BitVec.getElem_or,BitVec.getElem_and]
  grind

theorem xor_ok (h : a.Holds x) (k : b.Holds y) : (a.bxor b).Holds (x ^^^ y) := by
  intro i hi
  have l := h i hi
  have r := k i hi
  simp only [bxor,BitVec.getElem_or,BitVec.getElem_and,BitVec.getElem_xor]
  grind

theorem impossible (h : a.Holds x) (k : b.Holds y)
    (diff : a.zero &&& b.one ||| a.one &&& b.zero ≠ 0) : x ≠ y := by
  rintro rfl
  apply diff
  ext i hi
  have l := h i hi
  have r := k i hi
  simp [BitVec.getElem_zero]
  grind

#print axioms trunc
#print axioms limited
#print axioms inv
#print axioms and_ok
#print axioms or_ok
#print axioms xor_ok
#print axioms impossible
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def subset (u v : Word) := ∀ i (hi : i < 64), u[i] → v[i]

theorem between (h : a.Holds x) : subset a.one x ∧ subset x (~~~a.zero) := by
  refine ⟨fun i hi => (h i hi).1,fun i hi => ?_⟩
  have k := (h i hi).2
  rw [BitVec.getElem_not]
  grind

theorem monotone {l r : Word} (left : subset l x) (right : subset r y)
    (hi : i ≤ 64) (carry : BitVec.carry i l r false) : BitVec.carry i x y false := by
  induction i with
  | zero => simp at carry
  | succ i ih =>
    have lt : i < 64 := hi
    have pre := ih (Nat.le_of_lt lt)
    have a := left i lt
    have b := right i lt
    simp only [BitVec.carry_succ, BitVec.getLsbD_eq_getElem lt, Bool.atLeastTwo] at carry ⊢
    grind

def carries (x y : Word) : Word := x+y ^^^ x ^^^ y

theorem computed (hi : i < 64) (x y : Word) :
    (carries x y)[i] = BitVec.carry i x y false := by
  simp only [carries,BitVec.getElem_xor,BitVec.getElem_add]
  grind

theorem carry_eq (h : a.Holds x) (k : b.Holds y) (hi : i < 64)
    (eq : (carries a.one b.one)[i] = (carries (~~~a.zero) (~~~b.zero))[i]) :
    BitVec.carry i a.one b.one false = BitVec.carry i x y false := by
  rw [computed,computed] at eq
  have lower := monotone (between h).1 (between k).1 (Nat.le_of_lt hi)
  have upper := monotone (between h).2 (between k).2 (Nat.le_of_lt hi)
  exact Bool.eq_iff_iff.mpr ⟨lower,fun yes => eq.trans (upper yes)⟩

#print axioms between
#print axioms monotone
#print axioms computed
#print axioms carry_eq
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def fixed (a b : KnownBits) : Word :=
  (a.zero ||| a.one) &&& (b.zero ||| b.one) &&&
    ~~~(carries a.one b.one ^^^ carries (~~~a.zero) (~~~b.zero))

def add (a b : KnownBits) : KnownBits :=
  ⟨~~~(a.one + b.one) &&& fixed a b, (a.one+b.one) &&& fixed a b⟩

def sub (a b : KnownBits) : KnownBits := (a.invert.add b).invert

theorem fixed_sum (h : a.Holds x) (k : b.Holds y) (hi : i < 64)
    (mask : (fixed a b)[i]) : (a.one + b.one)[i] = (x + y)[i] := by
  simp only [fixed,BitVec.getElem_and,Bool.and_eq_true,BitVec.getElem_xor,
    BitVec.getElem_not,Bool.not_eq_true'] at mask
  have eq : (carries a.one b.one)[i] = (carries (~~~a.zero) (~~~b.zero))[i] :=
    by have diff := mask.2; grind
  rw [BitVec.getElem_add,BitVec.getElem_add,carry_eq h k hi eq,
    agree h i hi mask.1.1,agree k i hi mask.1.2]

theorem sum (h : a.Holds x) (k : b.Holds y) : (a.add b).Holds (x+y) := by
  intro i hi
  have e := fixed_sum h k hi
  simp only [add,BitVec.getElem_and,BitVec.getElem_not]
  grind

theorem difference (h : a.Holds x) (k : b.Holds y) : (a.sub b).Holds (x-y) := by
  have out := inv (sum (inv h) k)
  simpa only [BitVec.not_add_eq_not_neg,BitVec.not_not] using out

#print axioms fixed_sum
#print axioms sum
#print axioms difference
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def firstUnknown (a : KnownBits) := (~~~(a.zero ||| a.one)).ctz.toNat

theorem trailing (x : Word) : x.ctz.toNat ≤ 64 := by
  rw [BitVec.ctz_eq_reverse_clz]
  exact BitVec.le_def.mp BitVec.clz_le

theorem trailing_dvd (x : Word) : 2 ^ x.ctz.toNat ∣ x.toNat := by
  rw [Nat.dvd_iff_mod_eq_zero]
  apply Nat.eq_of_testBit_eq
  intro i
  rw [Nat.testBit_mod_two_pow,BitVec.testBit_toNat]
  by_cases hi : i < x.ctz.toNat
  · rw [BitVec.getLsbD_false_of_lt_ctz hi]; simp
  · simp [hi]

theorem agrees_low (h : a.Holds x) :
    x.toNat % 2^a.firstUnknown = a.one.toNat % 2^a.firstUnknown := by
  apply Nat.eq_of_testBit_eq
  intro i
  simp only [Nat.testBit_mod_two_pow,BitVec.testBit_toNat]
  by_cases hi : i < a.firstUnknown
  · have lt := Nat.lt_of_lt_of_le hi (trailing _)
    have z := BitVec.getLsbD_false_of_lt_ctz (x := ~~~(a.zero ||| a.one)) hi
    rw [BitVec.getLsbD_eq_getElem lt,BitVec.getElem_not,Bool.not_eq_false'] at z
    rw [BitVec.getLsbD_eq_getElem lt,BitVec.getLsbD_eq_getElem lt,agree h i lt z]
  · simp [hi]

theorem delta (h : a.Holds x) : 2^a.firstUnknown ∣ x.toNat - a.one.toNat := by
  have larger := Nat.mod_add_div x.toNat (2^a.firstUnknown)
  have smaller := Nat.mod_add_div a.one.toNat (2^a.firstUnknown)
  rw [agrees_low h] at larger
  have eq : x.toNat - a.one.toNat =
      2^a.firstUnknown * (x.toNat / 2^a.firstUnknown) -
      2^a.firstUnknown * (a.one.toNat / 2^a.firstUnknown) := by omega
  rw [eq]
  exact Nat.dvd_sub (Nat.dvd_mul_right ..) (Nat.dvd_mul_right ..)

#print axioms trailing
#print axioms trailing_dvd
#print axioms agrees_low
#print axioms delta
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def knownLow (a b : KnownBits) :=
  min (min (min (a.firstUnknown + b.one.ctz.toNat)
    (b.firstUnknown + a.one.ctz.toNat)) (a.firstUnknown+b.firstUnknown)) 64

theorem power {u v k l n : Nat} (du : 2^k ∣ u) (dv : 2^l ∣ v)
    (le : n ≤ k+l) : 2^n ∣ u*v :=
  Nat.dvd_trans (Nat.pow_dvd_pow 2 le) (by rw [Nat.pow_add]; exact Nat.mul_dvd_mul du dv)

theorem residue (h : a.Holds x) (k : b.Holds y) :
    (x*y).toNat % 2^(knownLow a b) = (a.one*b.one).toNat % 2^(knownLow a b) := by
  let m := 2^(knownLow a b)
  have size : knownLow a b ≤ 64 := Nat.min_le_right ..
  let u := x.toNat - a.one.toNat
  let v := y.toNat - b.one.toNat
  have du := delta h
  have dv := delta k
  have div : m ∣ a.one.toNat*v + u*b.one.toNat + u*v := by
    apply Nat.dvd_add
    · apply Nat.dvd_add
      · rw [Nat.mul_comm]
        exact power dv (trailing_dvd a.one) (by unfold knownLow; omega)
      · exact power du (trailing_dvd b.one) (by unfold knownLow; omega)
    · exact power du dv (by unfold knownLow; omega)
  have expand : x.toNat*y.toNat =
      a.one.toNat*b.one.toNat + (a.one.toNat*v + u*b.one.toNat + u*v) := by
    have ex : x.toNat = a.one.toNat + u := (Nat.add_sub_of_le (BitVec.le_def.mp (bounds h).1)).symm
    have ey : y.toNat = b.one.toNat + v := (Nat.add_sub_of_le (BitVec.le_def.mp (bounds k).1)).symm
    rw [ex,ey,Nat.add_mul,Nat.mul_add,Nat.mul_add]
    omega
  rw [BitVec.toNat_mul,BitVec.toNat_mul,Nat.mod_mod_of_dvd _ (Nat.pow_dvd_pow 2 size),
    Nat.mod_mod_of_dvd _ (Nat.pow_dvd_pow 2 size),expand,Nat.add_mod,Nat.mod_eq_zero_of_dvd div,
    Nat.add_zero,Nat.mod_mod]

theorem same_low (h : a.Holds x) (k : b.Holds y) (hi : i < 64) (lt : i < knownLow a b) :
    (a.one*b.one)[i] = (x*y)[i] := by
  have eq := congrArg (fun z : Nat => z.testBit i) (residue h k).symm
  simpa only [Nat.testBit_mod_two_pow,BitVec.testBit_toNat,decide_eq_true lt,Bool.true_and,
    BitVec.getLsbD_eq_getElem hi] using eq

#print axioms power
#print axioms residue
#print axioms same_low
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def low (n : Nat) := BitVec.allOnes 64 >>> (64 - n)
def above (maximum : Word) := BitVec.allOnes 64 <<< (64 - maximum.clz.toNat)

theorem low_bit (n : Nat) (hi : i < 64) : (low n)[i] = decide (i < n) := by
  rw [low,BitVec.getElem_ushiftRight,BitVec.getLsbD_allOnes]
  exact decide_eq_decide.mpr (by omega)

theorem high_bit (le : x ≤ m) (hi : i < 64) (bit : (above m)[i]) : ¬x[i] := by
  rw [above,BitVec.getElem_shiftLeft] at bit
  have index : 64 - m.clz.toNat ≤ i := by
    apply Nat.le_of_not_gt
    intro bad
    have lt : i < 64 - m.clz.toNat := by omega
    simp only [decide_eq_true lt,Bool.not_true,Bool.false_and] at bit
    contradiction
  have small := Nat.lt_of_le_of_lt (BitVec.le_def.mp le) BitVec.toNat_lt_two_pow_sub_clz
  have b := Nat.testBit_lt_two_pow (Nat.lt_of_lt_of_le small (Nat.pow_le_pow_right (by decide) index))
  rw [BitVec.testBit_toNat,BitVec.getLsbD_eq_getElem hi] at b
  simp only [b,Bool.false_eq_true,not_false_eq_true]

def high (a b : KnownBits) :=
  if (~~~a.zero).toNat * (~~~b.zero).toNat < 2^64 then above (~~~a.zero * ~~~b.zero)
  else 0

def mul (a b : KnownBits) : KnownBits :=
  let product := a.one*b.one
  let mask := low (knownLow a b)
  ⟨(~~~product &&& mask) ||| high a b,product &&& mask⟩

theorem high_zero (h : a.Holds x) (k : b.Holds y) (hi : i < 64)
    (bit : (high a b)[i]) : ¬(x*y)[i] := by
  unfold high at bit
  split at bit
  next safe =>
    have le := Nat.mul_le_mul (BitVec.le_def.mp (bounds h).2) (BitVec.le_def.mp (bounds k).2)
    apply high_bit _ hi bit
    rw [BitVec.le_def,BitVec.toNat_mul,BitVec.toNat_mul,Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt le safe),
      Nat.mod_eq_of_lt safe]
    exact le
  next => simp at bit

theorem product (h : a.Holds x) (k : b.Holds y) : (a.mul b).Holds (x*y) := by
  intro i hi
  have hi0 := high_zero h k hi
  have agree := same_low h k hi
  simp only [mul,BitVec.getElem_and,BitVec.getElem_not,BitVec.getElem_or,low_bit,
    decide_eq_true_eq,Bool.or_eq_true,Bool.and_eq_true]
  grind

#print axioms low_bit
#print axioms high_bit
#print axioms high_zero
#print axioms product
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def sign : Word := BitVec.twoPow 64 63

theorem flip (x : Word) : x ^^^ sign = x + sign := by
  have clear (i : Nat) (hi : i ≤ 63) : BitVec.carry i x sign false = false := by
    induction i with
    | zero => simp
    | succ i ih =>
      rw [BitVec.carry_succ,ih (by omega)]
      have ne : 63 ≠ i := by omega
      simp [sign,BitVec.getLsbD_twoPow,ne,Bool.atLeastTwo]
  ext i hi
  rw [BitVec.getElem_add,clear i (by omega),BitVec.getElem_xor,Bool.xor_false]

theorem biased (x : Word) :
    ((x ^^^ sign).toNat : Int) = x.toInt + 2^63 := by
  rw [flip,BitVec.toNat_add,BitVec.toInt_eq_toNat_cond]
  rw [sign,BitVec.toNat_twoPow_of_lt (by decide : 63 < 64)]
  split <;> omega

def signed : Cmp → Bool
  | .ltS | .leS | .gtS | .geS => true
  | _ => false

def bias (k : Cmp) (x : Word) := if signed k then x ^^^ sign else x

def order (k : Cmp) (a : KnownBits) :=
  if signed k then a.bxor (constant sign) else a

theorem ordered (h : a.Holds x) (k : Cmp) : (order k a).Holds (bias k x) := by
  unfold order bias
  split
  · exact xor_ok h (exact_value _)
  · exact h

#print axioms flip
#print axioms biased
#print axioms ordered
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def interval (k : Cmp) (l u r v : Nat) : Option Bool :=
  match k with
  | .ltU | .ltS => if u < r then some true else if l ≥ v then some false else none
  | .leU | .leS => if u ≤ r then some true else if l > v then some false else none
  | .gtU | .gtS => if l > v then some true else if u ≤ r then some false else none
  | .geU | .geS => if l ≥ v then some true else if u < r then some false else none
  | _ => none

def range (k : Cmp) (a b : KnownBits) :=
  let l := order k a
  let r := order k b
  interval k l.one.toNat (~~~l.zero).toNat r.one.toNat (~~~r.zero).toNat

theorem bound (h : a.Holds x) (k : Cmp) :
    (order k a).one.toNat ≤ (bias k x).toNat ∧
    (bias k x).toNat ≤ (~~~(order k a).zero).toNat :=
  ⟨BitVec.le_def.mp (bounds (ordered h k)).1,BitVec.le_def.mp (bounds (ordered h k)).2⟩

theorem interval_ok (op : Cmp) {l u r v : Nat} {flag : Bool}
    (left : l ≤ (bias op x).toNat ∧ (bias op x).toNat ≤ u)
    (right : r ≤ (bias op y).toNat ∧ (bias op y).toNat ≤ v)
    (hit : interval op l u r v = some flag) : flag = test op x y := by
  have hx := biased x
  have hy := biased y
  cases op <;> simp only [interval,test,signed,bias,Bool.false_eq_true,if_false,if_true] at left right hit ⊢
  all_goals repeat' split at hit
  all_goals cases hit
  all_goals first | exact (decide_eq_true (by omega)).symm | exact (decide_eq_false (by omega)).symm

theorem range_ok (h : a.Holds x) (k : b.Holds y) (op : Cmp) {v : Bool}
    (hit : range op a b = some v) : v = test op x y :=
  interval_ok op (bound h op) (bound k op) hit

#print axioms bound
#print axioms interval_ok
#print axioms range_ok
end Optimizer.Mir.Arithmetic.KnownBits
