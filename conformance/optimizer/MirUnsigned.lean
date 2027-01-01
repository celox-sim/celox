import MirConstants

/- Conservative unsigned upper bounds. Natural-number intermediates
   give checked operations their mathematical result until the final cap.
   Overflow can only lose precision. -/
namespace Optimizer.Mir.Arithmetic.Unsigned
open MirDce

def limit (width : Nat) := 2^width - 1
def top := limit 64
def cap (v : Nat) := min v top

def enclose (v : Nat) := if v = 0 then 0 else limit (v.log2 + 1)

theorem fit {w : Nat} (x : BitVec w) : x.toNat ≤ limit w := by
  have h := x.isLt
  unfold limit
  omega

theorem capped {x : Word} {v : Nat} (le : x.toNat ≤ v) : x.toNat ≤ cap v :=
  Nat.le_min.mpr ⟨le, fit x⟩

theorem cast32 (v : Word) : ((v.setWidth 32).setWidth 64).toNat ≤ min v.toNat (limit 32) := by
  rw [BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64)]
  exact Nat.le_min.mpr ⟨by rw [BitVec.toNat_setWidth]; exact Nat.mod_le _ _, fit _⟩

theorem pair {x y high : Nat} (a : x ≤ high) (b : y ≤ high) :
    x ||| y ≤ enclose high ∧ x ^^^ y ≤ enclose high := by
  unfold enclose
  split
  · have ax : x = 0 := by omega
    have by' : y = 0 := by omega
    simp [ax, by']
  · have lt := Nat.lt_log2_self (n := high)
    have l := Nat.lt_of_le_of_lt a lt
    have r := Nat.lt_of_le_of_lt b lt
    unfold limit
    have := Nat.or_lt_two_pow l r
    have := Nat.xor_lt_two_pow l r
    omega

def alu (t : Target) (op : Alu) (l r : Nat) : Nat :=
  match op with
  | .and => min l r
  | .add => if t = Target.arm64 then cap (l+r) else top
  | .mul => if t = Target.arm64 then cap (l*r) else top
  | .or | .xor =>
    if t = Target.arm64 then enclose (max l r) else if l ≤ 1 ∧ r ≤ 1 then 1 else top
  | .sub => top

variable {x y : Word} {l r : Nat}

theorem wide (t : Target) (op : Alu) (a : x.toNat ≤ l) (b : y.toNat ≤ r) :
    (operate op x y).toNat ≤ alu t op l r := by
  cases op with
  | sub => exact fit _
  | add =>
    simp only [operate, alu]
    split
    · apply capped
      rw [BitVec.toNat_add]
      exact Nat.le_trans (Nat.mod_le _ _) (Nat.add_le_add a b)
    · exact fit _
  | mul =>
    simp only [operate, alu]
    split
    · apply capped
      rw [BitVec.toNat_mul]
      exact Nat.le_trans (Nat.mod_le _ _) (Nat.mul_le_mul a b)
    · exact fit _
  | and =>
    simp only [operate, alu, BitVec.toNat_and]
    exact Nat.le_min.mpr ⟨Nat.le_trans Nat.and_le_left a, Nat.le_trans Nat.and_le_right b⟩
  | or | xor =>
    have high := pair (Nat.le_trans a (Nat.le_max_left l r)) (Nat.le_trans b (Nat.le_max_right l r))
    simp only [alu, operate]
    split
    · simp only [BitVec.toNat_or, BitVec.toNat_xor] <;> first | exact high.1 | exact high.2
    · split
      · have one := pair (high := 1) (x := x.toNat) (y := y.toNat) (by omega) (by omega)
        simp only [BitVec.toNat_or, BitVec.toNat_xor] <;> first | exact one.1 | exact one.2
      · exact fit _

def pairBound (t : Target) (l r : Nat) : Binary → Nat
  | .wide op => alu t op l r
  | .narrow .and => if t = Target.arm64 then min l r else limit 32
  | .narrow .or | .narrow .xor => if t = Target.arm64 then enclose (max l r) else limit 32
  | .narrow _ => limit 32
  | _ => top

theorem narrow (op : Alu) (x y : Word) : (binary (.narrow op) x y).toNat ≤ limit 32 := by
  rw [binary, BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64)]
  exact fit _

theorem pair_ok (t : Target) (op : Binary) (a : x.toNat ≤ l) (b : y.toNat ≤ r) :
    (binary op x y).toNat ≤ pairBound t l r op := by
  cases op with
  | wide f => exact wide t f a b
  | narrow f =>
    cases t with
    | x86 => cases f <;> exact narrow _ _ _
    | arm64 =>
      have ax : (x.setWidth 32).toNat ≤ l := by
        rw [BitVec.toNat_setWidth]; exact Nat.le_trans (Nat.mod_le _ _) a
      have by' : (y.setWidth 32).toNat ≤ r := by
        rw [BitVec.toNat_setWidth]; exact Nat.le_trans (Nat.mod_le _ _) b
      have high := pair (Nat.le_trans ax (Nat.le_max_left l r)) (Nat.le_trans by' (Nat.le_max_right l r))
      cases f with
      | and =>
        rw [binary, BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64), operate, BitVec.toNat_and]
        exact Nat.le_min.mpr ⟨Nat.le_trans Nat.and_le_left ax, Nat.le_trans Nat.and_le_right by'⟩
      | or =>
        rw [binary, BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64), operate, BitVec.toNat_or]
        exact high.1
      | xor =>
        rw [binary, BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64), operate, BitVec.toNat_xor]
        exact high.2
      | _ => exact narrow _ _ _
  | _ => exact fit _

#print axioms capped
#print axioms cast32
#print axioms pair
#print axioms wide
#print axioms pair_ok
end Optimizer.Mir.Arithmetic.Unsigned

namespace Optimizer.Mir.Arithmetic.Unsigned
open MirDce Flow

def unary (t mode : Target) (b : Nat) : Mir.Rhs → Nat
  | .mov => b
  | .mov32 => if t = .arm64 then min b (limit 32) else limit 32
  | .andImm k => min b k.toNat
  | .andImm32 k => if t = .arm64 then min b k.toNat else k.toNat
  | .orImm k => if t = .arm64 then enclose (max b k.toNat) else top
  | .addImm k => if t = .arm64 && !k.msb then cap (b + (k.signExtend 64).toNat) else top
  | .shrImm k => b >>> Mir.count mode k
  | .shlImm k => if t = .arm64 then cap (b <<< Mir.count mode k) else top
  | _ => top

theorem unary_ok (t mode : Target) (op : Mir.Rhs) {x : Word} {b : Nat} (h : x.toNat ≤ b) :
    (Mir.eval mode x op).toNat ≤ unary t mode b op := by
  cases op with
  | mov => exact h
  | mov32 =>
    rw [unary]
    have a := Nat.le_min.mp (cast32 x)
    split
    · exact Nat.le_min.mpr ⟨Nat.le_trans a.1 h, a.2⟩
    · exact a.2
  | andImm k =>
    rw [Mir.eval, unary, BitVec.toNat_and]
    exact Nat.le_min.mpr ⟨Nat.le_trans Nat.and_le_left h, Nat.and_le_right⟩
  | andImm32 k =>
    change (x &&& k.setWidth 64).toNat ≤ _
    rw [BitVec.toNat_and, BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64), unary]
    split
    · exact Nat.le_min.mpr ⟨Nat.le_trans Nat.and_le_left h, Nat.and_le_right⟩
    · exact Nat.and_le_right
  | orImm k =>
    rw [unary]
    split
    · rw [Mir.eval, BitVec.toNat_or]
      exact (pair (Nat.le_trans h (Nat.le_max_left _ _)) (Nat.le_max_right _ _)).1
    · exact fit _
  | addImm k =>
    rw [unary]
    split
    · apply capped
      rw [Mir.eval, BitVec.toNat_add]
      exact Nat.le_trans (Nat.mod_le _ _) (Nat.add_le_add_right h _)
    · exact fit _
  | shrImm =>
    rw [unary, Mir.eval, BitVec.toNat_ushiftRight, Nat.shiftRight_eq_div_pow, Nat.shiftRight_eq_div_pow]
    exact Nat.div_le_div_right h
  | shlImm =>
    rw [unary]
    split
    · apply capped
      rw [Mir.eval, BitVec.toNat_shiftLeft, Nat.shiftLeft_eq, Nat.shiftLeft_eq]
      exact Nat.le_trans (Nat.mod_le _ _) (Nat.mul_le_mul_right _ h)
    · exact fit _
  | _ => exact fit _

def bound (t : Target) (u : Info Nat) : Expr → Nat
  | .literal v => v.toNat
  | .mulImm true .. => limit 32
  | .binary op x y => pairBound t (u x) (u y) op
  | .immediate mode src rhs => unary t mode (u src) rhs
  | .cmp .. | .cmpImm .. => 1
  | .select _ y n | .cmpSelect _ _ _ y n | .cmpImmSelect _ _ _ y n => max (u y) (u n)
  | _ => top

def facts (u : Info Nat) : Facts := fun d v => v.toNat ≤ u d

theorem bound_ok (t : Target) (u : Info Nat) (x : Expr) (r : File)
    (args : Available (facts u) x.inputs r) : (x.value r).toNat ≤ bound t u x := by
  cases x with
  | literal => exact Nat.le_refl _
  | unary | query | bsrOr => exact fit _
  | mulImm small =>
    cases small
    · exact fit _
    · simp only [Expr.value,multiplyImmediate,↓reduceIte,BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64)]
      exact fit _
  | binary op x y =>
    exact pair_ok t op (args x List.mem_cons_self)
      (args y (List.mem_cons_of_mem _ List.mem_cons_self))
  | immediate mode x op => exact unary_ok _ _ _ (args x List.mem_cons_self)
  | cmp | cmpImm => exact flag_le _
  | select _ y n | cmpSelect _ _ _ y n | cmpImmSelect _ _ _ y n =>
    have yes := Nat.le_trans (args y (by simp [Expr.inputs]) : (r y).toNat ≤ u y) (Nat.le_max_left _ (u n))
    have no := Nat.le_trans (args n (by simp [Expr.inputs]) : (r n).toNat ≤ u n) (Nat.le_max_right (u y) _)
    rw [Expr.value, bound]
    split
    · exact yes
    · exact no

def analysis (E : Type) (t : Target) : Analysis E Nat where
  top := top
  put := min
  holds := fun b v => v.toNat ≤ b
  infer := fun u i => match i with
    | .calc _ e => bound t u e
    | .load _ width _ => limit (min width 64)
    | .other _ => top
  free := fit
  weaker := fun _ _ _ h => (Nat.le_min.mp h).1
  tighten := fun _ _ _ a b => Nat.le_min.mpr ⟨a,b⟩
  estimate := by
    intro u i d dst e snap r args
    cases i with
    | «calc» _ x =>
      rw [calc_dst] at dst
      cases dst
      rw [calc_args] at args
      change ((MirDce.step snap (code d x) (e,r)).2 d).toNat ≤ bound t u x
      rw [evaluates]
      simpa only [MirDce.write, ↓reduceIte] using bound_ok t u x r args
    | load k n read =>
      change some k = some d at dst
      cases dst
      simp only [MirDce.step, Inst.op, Inst.lower, Branch.lower, Branch.Rhs.inputs, Branch.Rhs.value,
        exec, ↓reduceIte, MirDce.write]
      rcases Nat.le_total n 64 with le | ge
      · rw [Nat.min_eq_left le, BitVec.toNat_setWidth_of_le le]; exact fit _
      · rw [Nat.min_eq_right ge]; exact fit _
    | other => exact fit _

theorem valid {E : Type} {g : Graph} {p : Program E} (t : Target) (h : SSA g (source p)) (n : Nat) :
    Invariant g p (facts ((analysis E t).analyze p n)) :=
  (analysis E t).analyze_ok h n

#print axioms unary_ok
#print axioms bound_ok
#print axioms valid
end Optimizer.Mir.Arithmetic.Unsigned
