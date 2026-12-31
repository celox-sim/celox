import SvLogic
import SvOperators
import SvSpec
import SvValues

/- IEEE 1800-2023 §§11.4.5 and 11.4.6. Integral operands have
   already been extended to the common width by elaboration. -/
namespace Optimizer.SV
inductive Equality where
  | logical | caseEq | wildcard
  deriving DecidableEq

def Truth.invert : Truth → Truth
  | .yes => .no
  | .no => .yes
  | .ambiguous => .ambiguous

def Truth.negative (ne : Bool) (v : Truth) := if ne then v.invert else v

def bitEquality : Equality → Logic → Logic → Truth
  | .caseEq, a, b => if a = b then .yes else .no
  | .wildcard, _, .x | .wildcard, _, .z => .yes
  | _, .zero, .zero | _, .one, .one => .yes
  | _, .zero, .one | _, .one, .zero => .no
  | _, _, _ => .ambiguous

def equal {n : Nat} (op : Equality) (x y : Vec n) :=
  if ∃ i, bitEquality op (x i) (y i) = .no then Truth.no
  else if ∃ i, bitEquality op (x i) (y i) = .ambiguous then Truth.ambiguous
  else Truth.yes

def comparison {n : Nat} (op : Equality) (ne : Bool) (x y : Vec n) :=
  (equal op x y).negative ne |>.asLogic

theorem wildcard_right :
    bitEquality .wildcard .one .z = .yes ∧ bitEquality .wildcard .z .one = .ambiguous :=
  ⟨rfl, rfl⟩

theorem known_mismatch :
    equal (n := 2) .logical (fun i => if i.val = 0 then .x else .one) (fun _ => .zero) = .no :=
  by decide

#print axioms wildcard_right
#print axioms known_mismatch
end Optimizer.SV

namespace Optimizer.SV
open Sir
variable {n : Nat}

def mismatches (op : Equality) (a b : Word n) : BitVec n :=
  match op with
  | .caseEq => (a.payload ^^^ b.payload) ||| (a.mask ^^^ b.mask)
  | .logical => (a.payload ^^^ b.payload) &&& ~~~(a.mask ||| b.mask)
  | .wildcard => (a.payload ^^^ b.payload) &&& (~~~b.mask &&& ~~~a.mask)

def ambiguous (op : Equality) (a b : Word n) : BitVec n :=
  match op with
  | .caseEq => 0
  | .logical => a.mask ||| b.mask
  | .wildcard => a.mask &&& ~~~b.mask

def eqWord (op : Equality) (a b : Word n) :=
  if mismatches op a b ≠ 0 then Truth.no
  else if ambiguous op a b ≠ 0 then Truth.ambiguous
  else Truth.yes

def Truth.word : Truth → Word 1
  | .yes => ⟨1,0⟩
  | .no => ⟨0,0⟩
  | .ambiguous => ⟨1,1⟩

theorem bit_compare (op : Equality) (a b : Word n) (i : Fin n) :
    (bitEquality op (decode a i) (decode b i) = .no ↔
      (mismatches op a b).getLsbD i.val) ∧
    (bitEquality op (decode a i) (decode b i) = .ambiguous ↔
      (ambiguous op a b).getLsbD i.val) := by
  cases op <;> simp only [decode, ambiguous, mismatches, BitVec.getLsbD_or, BitVec.getLsbD_and,
    BitVec.getLsbD_xor, BitVec.getLsbD_not, show (0 : BitVec n).getLsbD i.val = false by simp, decide_eq_true i.isLt, Bool.true_and]
  all_goals cases a.payload.getLsbD i.val <;> cases a.mask.getLsbD i.val <;>
    cases b.payload.getLsbD i.val <;> cases b.mask.getLsbD i.val <;> decide

theorem nz (v : BitVec n) : (∃ i : Fin n, v.getLsbD i.val = true) ↔ v ≠ 0 := by
  constructor
  · rintro ⟨i, hit⟩ rfl
    simp at hit
  · intro ne
    apply Classical.byContradiction
    intro h
    apply ne
    apply BitVec.eq_of_getLsbD_eq
    intro j hj
    simpa using Bool.eq_false_iff.mpr (fun hit => h ⟨⟨j,hj⟩, hit⟩)

theorem equal_word (op : Equality) (a b : Word n) :
    equal op (decode a) (decode b) = eqWord op a b := by
  simp only [equal, eqWord, (bit_compare op a b _).1, (bit_compare op a b _).2, nz]

theorem comparison_word (op : Equality) (ne : Bool) (a b : Word n) :
    decode ((eqWord op a b).negative ne).word =
      fun _ => comparison op ne (decode a) (decode b) := by
  funext i
  have eq : i = 0 := Subsingleton.elim _ _
  subst i
  simp only [comparison, equal_word]
  cases (eqWord op a b).negative ne <;> rfl

#print axioms bit_compare
#print axioms equal_word
#print axioms comparison_word
end Optimizer.SV

/- IEEE 1800-2023 §§11.4.3, 11.6 and 11.8. Inputs have already
   been extended to the expression width. In that width signed and
   unsigned addition, subtraction and multiplication agree modulo 2^w. -/
namespace Optimizer.SV
inductive Arithmetic where
  | add | sub | mul
  deriving DecidableEq

variable {w v : Nat}

def determinate (x : Vec w) := ∀ i, x i = .zero ∨ x i = .one

instance (x : Vec w) : Decidable (determinate x) := by unfold determinate; infer_instance

def unsigned (x : Vec w) :=
  ((BitVec.ofBoolListLE (List.ofFn fun i => toBit (x i))).setWidth w).toNat

def number (w n : Nat) : Vec w := fun i => ofBit (n.testBit i.val)

def arithmetic (op : Arithmetic) (x y : Vec w) : Vec w :=
  if determinate x ∧ determinate y then
    let a := unsigned x
    let b := unsigned y
    number w ((match op with
      | .add => a+b
      | .sub => a+2^w-b
      | .mul => a*b) % 2^w)
  else fun _ => .x

inductive Shift where
  | left | right | signedRight
  deriving DecidableEq

def byDistance (op : Shift) (x : Vec w) (n : Nat) : Vec w :=
  match op with
  | .left => fun i => if h : n ≤ i.val then x ⟨i.val - n, by omega⟩ else .zero
  | .right => shr x n
  | .signedRight => fun i =>
      if h : i.val + n < w then x ⟨i.val + n,h⟩ else x ⟨w-1, by omega⟩

/-- §11.4.10. The count is self-determined and always unsigned. -/
def shift (op : Shift) (x : Vec w) (k : Vec v) : Vec w :=
  if determinate k then byDistance op x (unsigned k) else fun _ => .x

theorem unknown_product (x y : Vec w) (h : ¬determinate y) :
    arithmetic .mul x y = fun _ => .x := by simp [arithmetic, h]

theorem unknown_distance (x : Vec w) (k : Vec v) (h : ¬determinate k) (op : Shift) :
    shift op x k = fun _ => .x := by simp [shift,h]

#print axioms unknown_product
#print axioms unknown_distance
end Optimizer.SV

namespace Optimizer.SV
open Sir
variable {w v : Nat}

def unknown (w : Nat) : Word w := ⟨.allOnes w,.allOnes w⟩

theorem decode_unknown (w : Nat) : decode (unknown w) = fun _ => .x := by
  funext i
  simp only [decode, unknown, BitVec.getLsbD_allOnes, decide_eq_true i.isLt]
  rfl

theorem clear_mask (x : Word w) : determinate (decode x) ↔ x.mask = 0 := by
  constructor
  · intro h
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    have good := h ⟨i,hi⟩
    cases m : x.mask.getLsbD i
    · simp
    · cases p : x.payload.getLsbD i <;> simp [decode, m, p, logic] at good
  · intro zero i
    cases p : x.payload.getLsbD i.val <;> simp [decode, zero, p, logic, ofBit]

theorem unsigned_clear (x : Word w) (ok : x.mask = 0) :
    unsigned (decode x) = x.payload.toNat := by
  unfold unsigned
  apply congrArg BitVec.toNat
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  rw [BitVec.getLsbD_setWidth, BitVec.getLsbD_ofBoolListLE]
  simp [List.getD, hi, decode, ok, logic]
  cases x.payload[i] <;> rfl

theorem decode_number (p : BitVec w) : decode ⟨p,0⟩ = number w p.toNat := by
  funext i
  simp [decode, logic, number, BitVec.getElem_eq_testBit_toNat]

def arithmeticWord (op : Arithmetic) (x y : Word w) : Word w :=
  if x.mask = 0 ∧ y.mask = 0 then
    ⟨match op with
      | .add => x.payload + y.payload
      | .sub => x.payload - y.payload
      | .mul => x.payload * y.payload, 0⟩
  else unknown w

theorem arithmetic_word (op : Arithmetic) (x y : Word w) :
    decode (arithmeticWord op x y) = arithmetic op (decode x) (decode y) := by
  simp only [arithmeticWord, arithmetic, clear_mask]
  split
  · rename_i ok
    rw [decode_number, unsigned_clear x ok.1, unsigned_clear y ok.2]
    cases op with
    | add | mul => rfl
    | sub =>
      have hl := y.payload.isLt
      rw [BitVec.toNat_sub, show 2^w - y.payload.toNat + x.payload.toNat =
        x.payload.toNat + 2^w - y.payload.toNat by omega]
  · exact decode_unknown w

def xorWord (x y : Word w) : Word w :=
  let m := x.mask ||| y.mask
  ⟨(x.payload ^^^ y.payload) ||| m,m⟩

theorem xor_word (x y : Word w) :
    decode (xorWord x y) = fun i => bitXor (decode x i) (decode y i) := by
  funext i
  simp only [xorWord, decode, BitVec.getLsbD_or, BitVec.getLsbD_xor]
  cases x.payload.getLsbD i <;> cases y.payload.getLsbD i <;>
    cases x.mask.getLsbD i <;> cases y.mask.getLsbD i <;> rfl

#print axioms decode_unknown
#print axioms clear_mask
#print axioms unsigned_clear
#print axioms arithmetic_word
#print axioms xor_word
end Optimizer.SV

/- IEEE 1800-2023 §§11.4.3 and 11.4.4. The signedness flag is that of
   the entire expression after the sizing and type decisions in §11.8. -/
namespace Optimizer.SV
variable {w : Nat}

inductive Relation where
  | lt | le | gt | ge
  deriving DecidableEq

def Relation.test (op : Relation) (a b : Int) :=
  match op with
  | .lt => decide (a < b)
  | .le => decide (a ≤ b)
  | .gt => decide (a > b)
  | .ge => decide (a ≥ b)

def integer (sg : Bool) (x : Vec w) : Int :=
  let n := unsigned x
  if sg && 2*n ≥ 2^w then (n : Int) - (2^w : Nat) else (n : Int)

def relational (op : Relation) (sg : Bool) (x y : Vec w) : Logic :=
  if determinate x ∧ determinate y then ofBit (op.test (integer sg x) (integer sg y))
  else .x

/-- Int.tdiv truncates toward zero. Its paired remainder takes the sign
    of the dividend. Reduction modulo the destination width is last. -/
def quotient (rem : Bool) (a b : Int) := if rem then a.tmod b else a.tdiv b

def divide (sg rem : Bool) (x y : Vec w) : Vec w :=
  if determinate x ∧ determinate y ∧ unsigned y ≠ 0 then
    number w ((quotient rem (integer sg x) (integer sg y)) % (2^w : Int)).toNat
  else fun _ => .x

theorem division_zero (sg rem : Bool) (x y : Vec w) (h : unsigned y = 0) :
    divide sg rem x y = fun _ => .x := by simp [divide,h]

theorem uncomparable (op : Relation) (sg : Bool) (x y : Vec w) (h : ¬determinate y) :
    relational op sg x y = .x := by simp [relational, h]

#print axioms division_zero
#print axioms uncomparable
end Optimizer.SV

namespace Optimizer.SV
open Sir
variable {w u : Nat}

def intOf (sg : Bool) (p : BitVec w) := if sg then p.toInt else (p.toNat : Int)

theorem int_clear (x : Word w) (sg : Bool) (hx : x.mask = 0) :
    integer sg (decode x) = intOf sg x.payload := by
  simp only [integer, unsigned_clear x hx, intOf, BitVec.toInt_eq_toNat_cond]
  cases sg
  · rfl
  · simp only [Bool.true_and, decide_eq_true_eq, ↓reduceIte]
    split <;> split <;> first | rfl | omega

def relationWord (op : Relation) (sg : Bool) (x : Word w) (y : Word u) : Word 1 :=
  if x.mask = 0 ∧ y.mask = 0 then ⟨BitVec.ofBool (op.test (intOf sg x.payload) (intOf sg y.payload)),0⟩
  else unknown 1

theorem relation_word (op : Relation) (sg : Bool) (x y : Word w) :
    decode (relationWord op sg x y) = fun _ => relational op sg (decode x) (decode y) := by
  funext i
  have e : i = 0 := Subsingleton.elim _ _
  subst i
  simp only [relationWord, relational, clear_mask]
  split
  · rename_i known
    rw [int_clear _ _ known.1, int_clear _ _ known.2]
    cases op.test (intOf sg x.payload) (intOf sg y.payload) <;> rfl
  · rfl

def divWord (four sg rem : Bool) (n : Nat) (x : Word w) (y : Word u) : Word n :=
  if x.mask = 0 ∧ y.mask = 0 then
    if y.payload = 0 then if four then unknown n else ⟨0,0⟩
    else ⟨BitVec.ofInt n (quotient rem (intOf sg x.payload) (intOf sg y.payload)),0⟩
  else unknown n

theorem div_word (sg rem : Bool) (x y : Word w) :
    decode (divWord true sg rem w x y) = divide sg rem (decode x) (decode y) := by
  simp only [divWord, divide, clear_mask]
  by_cases good : x.mask = 0 ∧ y.mask = 0
  · rw [if_pos good, int_clear _ _ good.1, int_clear _ _ good.2, unsigned_clear _ good.2]
    by_cases zero : y.payload = 0
    · simp [good.1, good.2, zero, decode_unknown]
    · have nz : y.payload.toNat ≠ 0 := fun h => zero (BitVec.eq_of_toNat_eq h)
      rw [if_neg zero, if_pos ⟨good.1,good.2,nz⟩, decode_number, BitVec.toNat_ofInt]
      simp
  · rw [if_neg good, if_neg (fun h => good ⟨h.1,h.2.1⟩),decode_unknown]

theorem clear_relation (op : Relation) (sg : Bool) (x : Word w) (y : Word u)
    (hx : x.mask = 0) (hy : y.mask = 0) : (relationWord op sg x y).mask = 0 := by
  simp [relationWord, hx, hy]

#print axioms int_clear
#print axioms relation_word
#print axioms div_word
#print axioms clear_relation
end Optimizer.SV

/- §11.4.9, Tables 11-16 to 11-18. Fold from the least significant
   bit, with the neutral input so that a lone Z is converted to X. -/
namespace Optimizer.SV

def complement : Logic → Logic
  | .one => .zero
  | .zero => .one
  | _ => .x

def reductionAnd : List Logic → Logic
  | [] => .one
  | v::xs => bitAnd v (reductionAnd xs)

def reductionOr : List Logic → Logic
  | [] => .zero
  | v::xs => bitOr v (reductionOr xs)

def reductionXor : List Logic → Logic
  | [] => .zero
  | v::xs => bitXor v (reductionXor xs)

theorem reduce_and (xs : List Logic) :
    reductionAnd xs = if .zero ∈ xs then .zero else if ∀ v ∈ xs, v = .one then .one else .x := by
  induction xs with
  | nil => simp [reductionAnd]
  | cons v xs ih =>
    rw [reductionAnd, ih]
    cases v <;> simp <;> grind [bitAnd, bitOr]

theorem reduce_or (xs : List Logic) :
    reductionOr xs = if .one ∈ xs then .one else if ∀ v ∈ xs, v = .zero then .zero else .x := by
  induction xs with
  | nil => simp [reductionOr]
  | cons v xs ih =>
    rw [reductionOr, ih]
    cases v <;> simp <;> grind [bitAnd, bitOr]

def parity (xs : List Bool) : Bool := xs.foldr (· ^^ ·) false

theorem reduce_xor (xs : List Logic) :
    reductionXor xs =
      if ∀ v ∈ xs, v = .zero ∨ v = .one then ofBit (parity (xs.map toBit)) else .x := by
  induction xs with
  | nil => simp [reductionXor, parity, ofBit]
  | cons v xs ih =>
    rw [reductionXor, ih]
    simp only [List.forall_mem_cons, List.map_cons, parity, List.foldr_cons]
    cases v <;> cases e : (xs.map toBit).foldr (· ^^ ·) false <;> simp [toBit] <;>
      split <;> rfl

theorem reduce_truth {w : Nat} (v : Vec w) :
    reductionOr (List.ofFn v) = (truth v).asLogic := by
  rw [reduce_or]
  simp [truth]
  split <;> first | rfl | (split <;> rfl)

#print axioms reduce_and
#print axioms reduce_or
#print axioms reduce_xor
#print axioms reduce_truth
end Optimizer.SV
