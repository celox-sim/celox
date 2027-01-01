import MirAlgebra
import MirConstants
import Projected

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce Projected
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

abbrev low32 := (BitVec.allOnes 32).setWidth 64

def alu (a b : KnownBits) : Alu → KnownBits
  | .add => kbAdd a b
  | .sub => kbSub a b
  | .mul => kbMul a b
  | .and => kbAnd a b
  | .or => kbOr a b
  | .xor => kbXor a b

abbrev pair (a b : KnownBits) := kbPair a b

theorem wide (h : a.Holds x) (k : b.Holds y) (op : Alu) :
    (a.alu b op).Holds (operate op x y) := by
  cases op
  · exact sum h k
  · exact difference h k
  · rw [alu,kb_mul]; exact product h k
  · exact and_ok h k
  · exact or_ok h k
  · exact xor_ok h k

theorem reduced (op : Alu) (x y : Word) :
    (operate op x y).setWidth 32 = operate op (x.setWidth 32) (y.setWidth 32) := by
  have le : 32 ≤ 64 := by decide
  cases op <;> simp only [operate,BitVec.sub_eq_add_neg,BitVec.neg_eq_not_add,BitVec.setWidth_not le,
    BitVec.setWidth_add _ _ le,BitVec.setWidth_mul _ _ le,BitVec.setWidth_and,
    BitVec.setWidth_or,BitVec.setWidth_xor]
  rfl

theorem narrow (h : a.Holds x) : (a.truncate low32).Holds ((x.setWidth 32).setWidth 64) := by
  rw [Algebra.trunc]; exact trunc h _

theorem binary_ok (h : a.Holds x) (k : b.Holds y) (op : Binary) :
    (a.pair b op).Holds (binary op x y) := by
  rw [pair,kb_binary]
  cases op with
  | wide op => exact wide h k op
  | narrow op => rw [binary,← reduced]; exact narrow (wide h k op)
  | shl => exact shift_ok h k true
  | shr => exact shift_ok h k false
  | sar => exact any _

abbrev scale (a : KnownBits) := kbScale a

theorem scale_ok (h : a.Holds x) (small : Bool) (imm : BitVec 32) :
    (a.scale small imm).Holds (multiplyImmediate small x imm) := by
  rw [scale,kb_scale,kb_mul]
  have out := product h (exact_value (imm.signExtend 64))
  cases small
  · exact out
  · have short := narrow out
    have eq : (imm.signExtend 64).setWidth 32 = imm := by
      ext i hi
      rw [BitVec.getElem_setWidth,BitVec.getLsbD_eq_getElem (by omega),BitVec.getElem_signExtend,
          dif_pos hi]
    rw [BitVec.setWidth_mul _ _ (by decide : 32 ≤ 64),eq] at short
    exact short

#print axioms wide
#print axioms reduced
#print axioms narrow
#print axioms binary_ok
#print axioms scale_ok
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce Projected
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

abbrev withImmediate (a : KnownBits) := kbImmediate a

theorem immediate (h : a.Holds x) (t : Target) (op : Rhs) :
    (a.withImmediate t op).Holds (eval t x op) := by
  cases op with
  | mov => exact h
  | mov32 => exact narrow h
  | orImm => exact or_ok h (exact_value _)
  | xorImm => exact xor_ok h (exact_value _)
  | xorImm32 k =>
    have low := narrow (xor_ok h (exact_value (k.setWidth 64)))
    rw [BitVec.setWidth_xor, BitVec.setWidth_setWidth_of_le _ (by decide : 32 ≤ 64),
      BitVec.setWidth_eq] at low
    exact low
  | andImm => exact and_ok h (exact_value _)
  | andImm32 => exact and_ok h (exact_value _)
  | addImm => exact sum h (exact_value _)
  | subImm => rw [eval,BitVec.sub_eq_add_neg]; exact sum h (exact_value _)
  | shrImm => exact right h _
  | shlImm => exact left h _
  | sarImm => exact any _

abbrev bitQuery := kbQuery

theorem query_ok (op : BitQuery) (x : Word) : (bitQuery op).Holds (query op x) := by
  cases op with
  | popcnt =>
    have le : x.cpop.toNat ≤ 64 := by rw [BitVec.toNat_cpop]; exact BitVec.cpopNatRec_le _
    apply limited
    apply low_bits (m := 0x7f) (by decide +kernel)
    exact BitVec.le_def.mpr (Nat.le_trans le (by decide))
  | _ => exact any _

abbrev scan := kbScan

theorem scan_ok (x : Word) (v : BitVec 8) : (scan v).Holds (reverseScan x v) := by
  apply limited
  rw [reverseScan]
  split
  · ext; simp; grind
  next nz =>
    have bound : x.clz.toNat < 64 :=
      BitVec.lt_def.mp (BitVec.clz_lt_iff_ne_zero.mpr nz)
    have le : x.clz ≤ (63 : Word) := BitVec.le_def.mpr (Nat.le_of_lt_succ bound)
    have sub : query .bsr x ≤ (0x3f : Word) := by
      rw [query,BitVec.le_def,BitVec.toNat_sub_of_le le]
      exact Nat.sub_le ..
    have eq := low_bits (m := 0x3f) (by decide +kernel) sub
    ext i hi
    have t := congrArg (fun w : Word => w[i]) eq
    simp only [BitVec.getElem_and,BitVec.getElem_or] at t ⊢
    grind

#print axioms immediate
#print axioms query_ok
#print axioms scan_ok
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

def Matches (decision : Option Bool) (v : Bool) := ∀ b, decision = some b → b = v

abbrev pick := Projected.kbPick

abbrev both := Projected.kbGuard

theorem choose {d : Option Bool} {v : Bool} (cond : Matches d v) (t : a.Holds x) (f : b.Holds y) :
    (pick d a b).Holds (if v then x else y) := by
  cases d with
  | some k =>
    have h := cond k rfl
    subst v
    cases k
    · exact f
    · exact t
  | none =>
    apply joined
    split
    · exact .inl t
    · exact .inr f

theorem guarded {p q : Option Bool} {b c : Bool} (h : Matches p b) (k : Matches q c) :
    Matches (both p q) (b && c) := by
  unfold Matches at h k ⊢
  intro v hit
  cases p with
  | none => cases q with
    | none => contradiction
    | some y => cases y <;> cases hit <;> simp [← k _ rfl]
  | some x =>
    have hit' := h _ rfl
    cases q with
    | none => cases x <;> cases hit <;> simp [← hit']
    | some y => cases x <;> cases y <;> cases hit <;> simp [← hit',← k _ rfl]

def check (a b : KnownBits) (op : Cmp) := Projected.kbTruth (Projected.kbCompare a b op)

theorem checks (h : a.Holds x) (k : b.Holds y) (op : Cmp) :
    Matches (a.check b op) (test op x y) := by
  intro z hit
  rw [check,Projected.kb_compare] at hit
  rw [test_of_truth (comparison h k op) hit]
  cases test op x y <;> rfl

theorem condition (h : a.Holds x) : Matches a.truth (x != 0) :=
  fun _ hit => test_of_truth h hit

#print axioms choose
#print axioms guarded
#print axioms checks
#print axioms condition
end Optimizer.Mir.Arithmetic.KnownBits

namespace Optimizer.Mir.Arithmetic.KnownBits
open MirDce Projected
variable {a b c : KnownBits} {x y z m : Word} {i n : Nat}

abbrev Table := Info KnownBits

def facts (u : Table) : Flow.Facts := fun d => (u d).Holds

def compute (u : Table) : Expr → KnownBits
  | .literal v => kbConstant v
  | .unary true x => kbNot (u x)
  | .unary false x => kbSub (kbConstant 0) (u x)
  | .bsrOr _ z => scan z
  | .mulImm small x k => (u x).scale small k
  | .query op _ => bitQuery op
  | .binary op x y => (u x).pair (u y) op
  | .immediate t x rhs => (u x).withImmediate t rhs
  | .cmp k x y => kbCompare (u x) (u y) k
  | .cmpImm k x v => kbCompare (u x) (kbConstant (v.signExtend 64)) k
  | .select c t f => pick (kbTruth (u c)) (u t) (u f)
  | .cmpSelect k x y t f => pick ((u x).check (u y) k) (u t) (u f)
  | .cmpImmSelect k x v t f => pick ((u x).check (constant (v.signExtend 64)) k) (u t) (u f)

theorem correct {u : Table} {e : Expr} {r : File} (h : Available (facts u) e.inputs r) :
    (compute u e).Holds (e.value r) := by
  cases e with
  | literal => exact exact_value _
  | unary inv x =>
    cases inv
    · have sub := difference (exact_value (0#64)) (h _ List.mem_cons_self)
      rw [BitVec.zero_sub] at sub
      exact sub
    · exact KnownBits.inv (h _ List.mem_cons_self)
  | bsrOr => exact scan_ok _ _
  | mulImm => exact scale_ok (h _ List.mem_cons_self) _ _
  | query => exact query_ok _ _
  | binary => exact binary_ok (h _ List.mem_cons_self) (h _ (by simp [Expr.inputs])) _
  | immediate => exact immediate (h _ List.mem_cons_self) _ _
  | cmp => rw [compute,kb_compare]; exact comparison (h _ List.mem_cons_self) (h _ (by simp [Expr.inputs])) _
  | cmpImm => rw [compute,kb_compare]; exact comparison (h _ List.mem_cons_self) (exact_value _) _
  | select =>
    exact choose (condition (h _ List.mem_cons_self)) (h _ (by simp [Expr.inputs])) (h _ (by simp [Expr.inputs]))
  | cmpSelect =>
    exact choose (checks (h _ List.mem_cons_self) (h _ (by simp [Expr.inputs])) _)
      (h _ (by simp [Expr.inputs])) (h _ (by simp [Expr.inputs]))
  | cmpImmSelect =>
    exact choose (checks (h _ List.mem_cons_self) (exact_value _) _)
      (h _ (by simp [Expr.inputs])) (h _ (by simp [Expr.inputs]))

#print axioms correct
end Optimizer.Mir.Arithmetic.KnownBits
