import MirDce
import MirIdentity

/- Arithmetic fragment shared by the ARM and x86 scalar passes. Registers
   carry 64 bits. A narrow operation wraps at 32 bits and clears the top half.
   A comparison immediate is sign extended, even in an unsigned comparison. -/
namespace Optimizer.Mir.Arithmetic
open MirDce

inductive Cmp where
  | eq | ne | ltU | ltS | leU | leS | gtU | gtS | geU | geS
  deriving DecidableEq

def test (kind : Cmp) (x y : Word) : Bool :=
  match kind with
  | .eq => decide (x = y)
  | .ne => decide (x ≠ y)
  | .ltU => decide (x.toNat < y.toNat)
  | .ltS => decide (x.toInt < y.toInt)
  | .leU => decide (x.toNat ≤ y.toNat)
  | .leS => decide (x.toInt ≤ y.toInt)
  | .gtU => decide (x.toNat > y.toNat)
  | .gtS => decide (x.toInt > y.toInt)
  | .geU => decide (x.toNat ≥ y.toNat)
  | .geS => decide (x.toInt ≥ y.toInt)

inductive Alu where
  | add | sub | mul | and | or | xor
  deriving DecidableEq

def operate {n : Nat} (op : Alu) (x y : BitVec n) : BitVec n :=
  match op with
  | .add => x + y
  | .sub => x - y
  | .mul => x * y
  | .and => x &&& y
  | .or => x ||| y
  | .xor => x ^^^ y

inductive Binary where
  | wide (op : Alu)
  | narrow (op : Alu)
  | shl | shr | sar
  deriving DecidableEq

def binary (op : Binary) (x y : Word) : Word :=
  match op with
  | .wide f => operate f x y
  | .narrow f => (operate f (x.setWidth 32) (y.setWidth 32)).setWidth 64
  | .shl => x <<< y.toNat
  | .shr => x >>> y.toNat
  | .sar => x.sshiftRight y.toNat

def flag (p : Bool) : Word := if p then 1 else 0

/-- Scalar AArch64 bit queries, including the architectural result
    for a zero input. Bsr emits a wrapping subtraction after CLZ. -/
inductive BitQuery where
  | popcnt | bsf | bsr
  deriving DecidableEq

def query (op : BitQuery) (x : Word) : Word :=
  match op with
  | .popcnt => x.cpop
  | .bsf => x.ctz
  | .bsr => 63 - x.clz

def multiplyImmediate (small : Bool) (x : Word) (k : BitVec 32) : Word :=
  if small then ((x.setWidth 32) * k).setWidth 64 else x * k.signExtend 64

def reverseScan (x : Word) (zero : BitVec 8) : Word :=
  if x = 0 then zero.setWidth 64 else query .bsr x

inductive Expr where
  | mulImm (small : Bool) (src : Reg) (imm : BitVec 32)
  | bsrOr (src : Reg) (zero : BitVec 8)
  | literal (value : Word)
  | query (op : BitQuery) (src : Reg)
  | unary (invert : Bool) (src : Reg)
  | immediate (mode : Target) (src : Reg) (rhs : Mir.Rhs)
  | binary (op : Binary) (x y : Reg)
  | cmp (kind : Cmp) (x y : Reg)
  | cmpImm (kind : Cmp) (x : Reg) (imm : BitVec 32)
  | select (cond y n : Reg)
  | cmpSelect (kind : Cmp) (x z y n : Reg)
  | cmpImmSelect (kind : Cmp) (x : Reg) (imm : BitVec 32) (y n : Reg)
  deriving DecidableEq

namespace Expr

def inputs : Expr → List Reg
  | .literal _ => []
  | .mulImm _ x _ | .bsrOr x _ | .query _ x | .unary _ x | .immediate _ x _ | .cmpImm _ x _ => [x]
  | .binary _ x y | .cmp _ x y => [x,y]
  | .select x y n | .cmpImmSelect _ x _ y n => [x,y,n]
  | .cmpSelect _ x z y n => [x,z,y,n]

def value (r : File) : Expr → Word
  | .literal k => k
  | .mulImm small x k => multiplyImmediate small (r x) k
  | .bsrOr x z => reverseScan (r x) z
  | .query op x => Arithmetic.query op (r x)
  | .unary inv x => if inv then ~~~r x else -(r x)
  | .immediate mode x rhs => Mir.eval mode (r x) rhs
  | .binary op x y => Arithmetic.binary op (r x) (r y)
  | .cmp kind x y => flag (test kind (r x) (r y))
  | .cmpImm kind x k => flag (test kind (r x) (k.signExtend 64))
  | .select x y n => if r x != 0 then r y else r n
  | .cmpSelect kind x z y n => if test kind (r x) (r z) then r y else r n
  | .cmpImmSelect kind x k y n => if test kind (r x) (k.signExtend 64) then r y else r n

theorem same {e : Expr} {r s : File} (h : ∀ x ∈ e.inputs, r x = s x) :
    value r e = value s e := by
  cases e <;> simp only [inputs, List.mem_cons, List.not_mem_nil, or_false] at h <;>
    simp only [value] <;> grind

end Expr

theorem flag_le (b : Bool) : (flag b).toNat ≤ 1 := by cases b <;> decide

def encoded (v : Word) : Option (BitVec 32) :=
  if (v.setWidth 32).signExtend 64 = v then some (v.setWidth 32) else none

def power (x : Nat) := decide (x = 2 ^ x.log2)

def lowMask (x : Word) :=
  x != 0 && (x == 0xffffffffffffffff || power (x.toNat + 1))

def strength (x : Reg) (v : Word) : Option Expr :=
  if v = 0 then some (.literal 0)
  else if v = 1 then some (.immediate .arm64 x .mov)
  else if power v.toNat then some (.immediate .arm64 x (.shlImm (v.ctz.setWidth 8)))
  else none

#print axioms Expr.same
#print axioms flag_le
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Native
open MirDce

/-- Temporary expressions for fact-based rewrites that need two instructions.
    The final lowering allocates a fresh register for the first result. -/
inductive PairExpr where
  | mask (imm : Word)
  | invertAnd (bitwise : Bool)
  | shiftAdd (shift : BitVec 8) (imm : BitVec 32)
  | shiftMask (shift : BitVec 8) (mask : BitVec 32)
  | constShift (value : Word)
  | scale (factor : Word)
  deriving DecidableEq

def PairExpr.eval (x y : Word) : PairExpr → Word
  | .mask m => x &&& m
  | .invertAnd bitwise =>
    let inv := if bitwise then ~~~x else Arithmetic.flag (decide (x = 0))
    Arithmetic.binary (.narrow .and) inv y
  | .shiftAdd shift imm => (x >>> count .x86 shift) + imm.signExtend 64
  | .shiftMask shift bits => (x >>> count .x86 shift) &&& bits.setWidth 64
  | .constShift value => value >>> x.toNat
  | .scale factor => x * factor

end Optimizer.Mir.Native

/- BSR is unspecified at zero. On nonzero inputs Rust's checked_ilog2
   gives exactly the index obtained from the leading zero count. -/
namespace Optimizer.Mir.Arithmetic
open MirDce

def checkedLog (x : Word) : Option Word :=
  if x = 0 then none else some (BitVec.ofNat 64 x.toNat.log2)

theorem log_index (x : Word) (nx : x ≠ 0) : checkedLog x = some (query .bsr x) := by
  have nz : x.toNat ≠ 0 := fun eq => nx (BitVec.toNat_inj.mp eq)
  have lo := (Nat.le_log2 nz).mpr (BitVec.two_pow_sub_clz_le_toNat_of_ne_zero (by decide) nx)
  have hi := (Nat.log2_lt nz).mpr (BitVec.toNat_lt_two_pow_sub_clz (x := x))
  have bound : x.clz.toNat ≤ 63 := by omega
  have eq : x.toNat.log2 = 63 - x.clz.toNat := by omega
  rw [checkedLog, if_neg nx, query, eq, Option.some.injEq, ← BitVec.toNat_inj,
    BitVec.toNat_sub_of_le (show x.clz ≤ (63 : Word) from bound), BitVec.toNat_ofNat,
    Nat.mod_eq_of_lt (by omega)]
  rfl

theorem fallback (x : Word) (z : BitVec 8) :
    (checkedLog x).getD (z.setWidth 64) = reverseScan x z := by
  by_cases h : x = 0
  · simp [h, checkedLog, reverseScan]
  · rw [log_index x h, reverseScan, if_neg h]; rfl

theorem fill (x : Word) {n : Nat} (big : 64 ≤ n) : x.sshiftRight 63 = x.sshiftRight n := by
  ext i hi
  rw [BitVec.getElem_sshiftRight, BitVec.getElem_sshiftRight, dif_neg (by omega : ¬ n + i < 64)]
  split
  · have : i = 0 := by omega
    subst i
    rfl
  · rfl

#print axioms log_index
#print axioms fallback
#print axioms fill
end Optimizer.Mir.Arithmetic
