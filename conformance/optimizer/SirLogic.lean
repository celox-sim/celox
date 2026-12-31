import Projected
import SvLogic

namespace Optimizer.Sir.Logic
open SV SV.TruthBounds
variable {w u v : Nat}

def isZero (x : Word w) := x.payload == 0 && x.mask == 0
def isOne (x : Word w) := x.payload.toNat == 1 && x.mask == 0
def known (x : Word w) := x.payload &&& ~~~x.mask != 0

def eval (isOr : Bool) (x : Word u) (y : Word v) : Word 1 :=
  if isOr then logical true x y
  else Projected.interpAnd (isZero x) (known x) (isZero y) (known y)

theorem interp (isOr : Bool) (x : Word u) (y : Word v) : eval isOr x y = logical isOr x y := by
  cases isOr
  · simp [eval, Projected.interp_and, isZero, known, logical, bne_iff_ne]
  · rfl

theorem native (x : Word u) (y : Word v) :
    let l := flags x
    let r := flags y
    let finish (m : Bool) : Word 1 := ⟨BitVec.ofBool ((l.raw && r.raw) || m), BitVec.ofBool m⟩
    finish (Projected.x86AndMask l.possible l.definite r.possible r.definite) = eval false x y ∧
    finish (Projected.armAndMask l.possible l.definite r.possible r.definite) = eval false x y := by
  rw [interp, ← scalar]
  exact ⟨rfl, rfl⟩

/-- UnaryOp::Or is reduction OR, including normalization of Z to X. -/
def reduction (x : Word w) : Word 1 :=
  if x.payload &&& ~~~x.mask ≠ 0 then ⟨1,0⟩ else if x.mask ≠ 0 then ⟨1,1⟩ else ⟨0,0⟩

theorem reduce_value (x : Word w) :
    decode (reduction x) = fun _ => (truth (decode x)).asLogic := by
  funext j
  have e : j = 0 := Subsingleton.elim _ _
  subst j
  rw [truth_sound]
  simp only [reduction, ne_eq, ite_not]
  split <;> first | rfl | (split <;> rfl)

private theorem constant (x : Word w) (isOr : Bool)
    (h : (if isOr then isZero x else isOne x) = true) :
    truth (decode x) = if isOr then .no else .yes := by
  rw [truth_sound]
  cases isOr
  · simp [isOne] at h
    have hp : x.payload ≠ 0 := fun e => by simp [e] at h
    simp [h.2]
    exact hp
  · simp [isZero] at h
    simp [h]

theorem neutral_left (x : Word u) (y : Word v) (isOr : Bool)
    (h : (if isOr then isZero x else isOne x) = true) : eval isOr x y = reduction y := by
  rw [interp, ← encode_decode (logical ..), ← encode_decode (reduction ..),
    logical_word, reduce_value]
  apply congrArg encode
  funext i
  simp only [logicalOr, logicalAnd, constant x isOr h]
  cases isOr <;> cases truth (decode y) <;> rfl

theorem neutral_right (x : Word u) (y : Word v) (isOr : Bool)
    (h : (if isOr then isZero y else isOne y) = true) : eval isOr x y = reduction x := by
  rw [interp, ← encode_decode (logical ..), ← encode_decode (reduction ..),
    logical_word, reduce_value]
  apply congrArg encode
  funext i
  simp only [logicalOr, logicalAnd, constant y isOr h]
  cases isOr <;> cases truth (decode x) <;> rfl

/-- The fact table need only be sound on the current path. An unknown
    operand can still be reduced when the other input is a neutral element. -/
structure Facts (x : Word w) where
  zero : Bool
  one : Bool
  zero_ok : zero = true → isZero x = true
  one_ok : one = true → isOne x = true

theorem Facts.sound {x : Word w} (f : Facts x) (isOr : Bool) :
    (if isOr then f.zero else f.one) = true → (if isOr then isZero x else isOne x) = true := by
  cases isOr
  · exact f.one_ok
  · exact f.zero_ok

theorem rewrite (isOr : Bool) (x : Word u) (y : Word v) (l : Facts x) (r : Facts y)
    {right : Bool} (h : Projected.reduceLogic isOr l.zero l.one r.zero r.one = some right) :
    eval isOr x y = if right then reduction y else reduction x := by
  rw [Projected.reduce_logic] at h
  by_cases hl : (if isOr then l.zero else l.one) = true
  · rw [if_pos hl] at h
    cases h
    exact neutral_left x y isOr (l.sound isOr hl)
  · rw [if_neg hl] at h
    by_cases hr : (if isOr then r.zero else r.one) = true
    · rw [if_pos hr] at h
      cases h
      exact neutral_right x y isOr (r.sound isOr hr)
    · rw [if_neg hr] at h
      contradiction

#print axioms interp
#print axioms native
#print axioms reduce_value
#print axioms neutral_left
#print axioms neutral_right
#print axioms rewrite
end Optimizer.Sir.Logic

namespace Optimizer.Sir.Logic
open SV

def bit (b : Bool) : Word 1 := ⟨BitVec.ofBool b, 0⟩

theorem two (x : Word 1) (h : x.mask = 0) : ∃ b, x = bit b := by
  refine ⟨x.payload.getLsbD 0, ?_⟩
  have hp : x.payload = BitVec.ofBool (x.payload.getLsbD 0) := by
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    have hz : i = 0 := by omega
    subst i
    cases x.payload.getLsbD 0 <;> rfl
  exact Word.mk.injEq _ _ _ _ |>.mpr ⟨hp, h⟩

def boolean (isOr logicalOp : Bool) (x y : Word 1) :=
  if logicalOp then eval isOr x y else if isOr then orWord x y else andWord x y

theorem concrete (isOr logicOp a b : Bool) :
    boolean isOr logicOp (bit a) (bit b) = bit (TruthBounds.combine isOr a b) := by
  cases isOr <;> cases logicOp <;> cases a <;> cases b <;> rfl

theorem idempotent (isOr logicOp : Bool) (x : Word 1) (known : x.mask = 0) :
    boolean isOr logicOp x x = x := by
  obtain ⟨b, rfl⟩ := two x known
  simp [concrete, TruthBounds.combine]

/-- The type guard protects later uses, including an arbitrary extension
    of this one-bit result. Here the only type component observable by
    Ident in addition to width is signedness. -/
theorem alias (logicOp : Bool) (x y : Word 1) (srcSign dstSign : Bool) (n : Nat)
    (known : x.mask = 0)
    (ok : Projected.sameOr (decide (x = y)) (srcSign == dstSign)) :
    castWord n dstSign (boolean true logicOp x y) = castWord n srcSign x := by
  rw [Projected.or_alias, decide_eq_true_eq, beq_iff_eq] at ok
  obtain ⟨rfl, rfl⟩ := ok
  rw [idempotent _ _ _ known]

theorem different_types :
    let x := bit true
    (castWord 8 false (boolean true false x x)).payload = 1 ∧
    (castWord 8 true x).payload = 255 ∧ Projected.sameOr true false = false :=
  ⟨rfl, rfl, rfl⟩

theorem z_is_not_an_identity (isOr logicOp : Bool) :
    boolean isOr logicOp ⟨0,1⟩ ⟨0,1⟩ = ⟨1,1⟩ := by
  cases isOr <;> cases logicOp <;> rfl

theorem selection (outer left right : Bool) (c y n : Bool) :
    boolean true outer (boolean false left (bit c) (bit y))
      (boolean false right (bit (!c)) (bit n)) =
    mux (bit c) (bit y) (bit n) := by
  rw [concrete, concrete, concrete]
  cases c <;> cases y <;> cases n <;> rfl

theorem mux_one (c n : Bool) : mux (bit c) (bit true) (bit n) = orWord (bit c) (bit n) := by
  cases c <;> cases n <;> rfl

theorem mux_zero (c y : Bool) : mux (bit c) (bit y) (bit false) = andWord (bit c) (bit y) := by
  cases c <;> cases y <;> rfl

#print axioms concrete
#print axioms idempotent
#print axioms alias
#print axioms different_types
#print axioms z_is_not_an_identity
#print axioms selection
#print axioms mux_one
#print axioms mux_zero
end Optimizer.Sir.Logic
