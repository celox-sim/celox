import SirArithmetic
import SirSSACheck
import SirSccp
import SirSccpQueue
import SirSccpValue
import SvNumeric

namespace Optimizer.Sir.Execution.Alu
open Projected SV
variable {u v w : Nat} {op : Numeric}

theorem unpromoted (op : Numeric) (x : Word u) (y : Word v) (sg : Bool)
    (h : sccpCancel sg w u) :
    eval op sg w x y = eval op false w x y := by
  unfold eval
  apply op.low
  · exact (cast_low x sg h (low_le u v w)).trans
      (cast_low x false (by simp [sccp_cancel]) (low_le u v w)).symm
  · exact low_le _ _ _
  · have le : u ≤ size u v w := by unfold size; omega
    rw [cast_clear _ _ le, cast_clear _ _ le]

theorem swap_spec (op : Numeric) (x y : Vec w) (ok : op ≠ .arith .sub) :
    op.spec x y = op.spec y x := by
  cases op with
  | arith a =>
    cases a with
    | sub => contradiction
    | add => simp [Numeric.spec, arithmetic, and_comm, Nat.add_comm]
    | mul => simp [Numeric.spec, arithmetic, and_comm, Nat.mul_comm]
  | _ =>
    funext i
    simp only [Numeric.spec]
    cases x i <;> cases y i <;> rfl

theorem swap_word (op : Numeric) (x y : Word w) (ok : op ≠ .arith .sub) :
    op.word x y = op.word y x := by
  rw [← encode_decode (op.word x y), ← encode_decode (op.word y x), numeric_word,
    numeric_word, swap_spec _ _ _ ok]

theorem swapped (x : Word u) (y : Word v) (sg t : Bool)
    (ok : op ≠ .arith .sub) (l : sccpCancel sg w u) (r : sccpCancel t w v) :
    eval op sg w x y = eval op t w y x := by
  rw [unpromoted _ _ _ _ l, unpromoted _ _ _ _ r]
  unfold eval size
  rw [Nat.max_comm u v]
  change trim w (op.word (trim _ x) (trim _ y)) = trim w (op.word (trim _ y) (trim _ x))
  rw [swap_word _ _ _ ok]

theorem swapped_logic (x : Word u) (y : Word v) (isOr : Bool) :
    Sir.Logic.eval isOr x y = Sir.Logic.eval isOr y x := by
  rw [Sir.Logic.interp, Sir.Logic.interp]
  cases isOr <;> simp [logical, or_comm, and_comm]

theorem swapped_eq (x : Word u) (y : Word v) (op : Equality) (neg : Bool)
    (ok : op ≠ .wildcard) :
    Sccp.equality op neg x y = Sccp.equality op neg y x := by
  unfold Sccp.equality
  rw [Nat.max_comm u v]
  cases op with
  | wildcard => contradiction
  | _ => simp [eqWord, mismatches, ambiguous, BitVec.or_comm, BitVec.xor_comm]

#print axioms unpromoted
#print axioms swap_spec
#print axioms swap_word
#print axioms swapped
#print axioms swapped_logic
#print axioms swapped_eq
end Optimizer.Sir.Execution.Alu

/- All integer binary opcodes share this lowering. A floating point
   instruction is opaque in the input syntax, since its operation and
   precision are additional fields of the Rust variant. -/
namespace Optimizer.Sir.Execution.Sccp
open Projected Alu

def ordinary (w : Nat → Nat) (m : Mode) (d x y : Nat) (fold : Bool)
    (f : Function2 w d x y) : Rule w m d x y where
  apply := f
  infer := fun a b => if fold then Fact.both f a b else .over
  simplify := fun _ _ => .keep
  correct := by
    intro s a b left right _ _
    refine ⟨?_,rfl⟩
    split
    · exact Fact.combined left right _
    · trivial

def binaryRule (w : Nat → Nat) (m : Mode) (d x y : Nat) (op : Opcode) (valid : op ≠ .Float) : Rule w m d x y :=
  let relation := fun cmp sg => ordinary w m d x y true fun a b =>
    trim (w d) (SV.relationWord cmp sg a b)
  let div := fun sg rem => ordinary w m d x y false (SV.divWord m.four sg rem (w d))
  match op with
  | .Add => numeric w m d x y (.arith .add)
  | .Sub => numeric w m d x y (.arith .sub)
  | .Mul => numeric w m d x y (.arith .mul)
  | .DivU => div false false
  | .DivS => div true false
  | .RemU => div false true
  | .RemS => div true true
  | .And => numeric w m d x y .band
  | .Or => numeric w m d x y .bor
  | .Xor => numeric w m d x y .bxor
  | .Shl => shift w m d x y .left
  | .Shr => shift w m d x y .right
  | .Sar => shift w m d x y .signedRight
  | .Eq => compare w m d x y .logical false
  | .Ne => compare w m d x y .logical true
  | .EqCase => compare w m d x y .caseEq false
  | .NeCase => compare w m d x y .caseEq true
  | .EqWildcard => compare w m d x y .wildcard false
  | .NeWildcard => compare w m d x y .wildcard true
  | .LtU => relation .lt false
  | .LtS => relation .lt true
  | .LeU => relation .le false
  | .LeS => relation .le true
  | .GtU => relation .gt false
  | .GtS => relation .gt true
  | .GeU => relation .ge false
  | .GeS => relation .ge true
  | .LogicAnd => logic w m d x y false
  | .LogicOr => logic w m d x y true
  | .Float => False.elim (valid rfl)

variable {w : Nat → Nat} {m : Mode} {d x y : Nat} {op : Opcode}

/-- Compilation is independent of the evolving abstract facts. -/
theorem static_application (w : Nat → Nat) (m : Mode) (d x y : Nat) (op : Opcode)
    (valid : op ≠ .Float) (clear : Nat → Bool) :
    (binaryRule w { m with clear } d x y op valid).apply = (binaryRule w m d x y op valid).apply := by
  cases op <;> first | contradiction | rfl

theorem exchange (valid : op ≠ .Float) (s : Frame w) (h : commutative op)
    (ok : orderIndependent (w d) (w x) (w y) (m.signed x) (m.signed y)) :
    (binaryRule w m d x y op valid).apply (s.regs x) (s.regs y) =
    (binaryRule w m d y x op valid).apply (s.regs y) (s.regs x) := by
  rw [commutative_table] at h
  rw [order_independent, ← sccp_cancel, ← sccp_cancel] at ok
  obtain ⟨l,r⟩ := Bool.and_eq_true_iff.mp ok
  cases op <;> try exact Bool.noConfusion h
  case Add => exact swapped _ _ _ _ (op := .arith .add) (by decide) l r
  case Mul => exact swapped _ _ _ _ (op := .arith .mul) (by decide) l r
  case And => exact swapped _ _ _ _ (op := .band) (by decide) l r
  case Or => exact swapped _ _ _ _ (op := .bor) (by decide) l r
  case Xor => exact swapped _ _ _ _ (op := .bxor) (by decide) l r
  case LogicAnd => exact congrArg (trim (w d)) (swapped_logic (s.regs x) (s.regs y) false)
  case LogicOr => exact congrArg (trim (w d)) (swapped_logic (s.regs x) (s.regs y) true)
  all_goals
    simp only [binaryRule, compare]
    exact congrArg (trim (w d)) (swapped_eq _ _ _ _ (by decide))

#print axioms ordinary
#print axioms binaryRule
#print axioms static_application
#print axioms exchange
end Optimizer.Sir.Execution.Sccp

/- The typed syntax supplies operands hidden by Instruction.pureOp.
   Every source row has a concrete execution in the same small-step model. -/
namespace Optimizer.Sir.Execution.Typed
open Alu Projected Dce SSA

inductive Unary where
  | ident | twoState | minus | bitNot | logicNot | redAnd | redOr | redXor
  deriving DecidableEq

abbrev IntegerOp := { o : Opcode // o ≠ .Float }

inductive Expr where
  | imm (payload mask : Nat)
  | unary (op : Unary) (x : Nat)
  | binary (op : IntegerOp) (x y : Nat)
  | mux (c x y : Nat)
  | concat (xs : List Nat)
  | slice (x offset : Nat)
  deriving DecidableEq

def Unary.apply {u : Nat} (op : Unary) (n : Nat) (sg : Bool) (v : Word u) : Word n :=
  match op with
  | .ident => castWord n sg v
  | .twoState => toTwoState n v
  | .minus => trim n (SV.negateWord v)
  | .bitNot => trim n (SV.bitNotWord v)
  | .logicNot => Alu.logicNot n v
  | .redAnd => trim n (SV.andReduction v)
  | .redOr => trim n (Logic.reduction v)
  | .redXor => trim n (SV.xorReduction v)

namespace Expr
variable {w : Nat → Nat} {m : Sccp.Mode} {d : Nat}

def uses : Expr → List Nat
  | .imm .. => []
  | .unary _ x | .slice x _ => [x]
  | .binary _ x y => [x,y]
  | .mux c x y => [c,x,y]
  | .concat xs => xs

def Fits (w : Nat → Nat) (d : Nat) : Expr → Prop
  | .mux _ x y => w x = w d ∧ w y = w d
  | .unary .minus x | .unary .bitNot x | .unary .twoState x => w x = w d
  | .unary .ident _ => True
  | .unary .. => w d = 1
  | _ => True

def word (n p k : Nat) : Word n := ⟨.ofNat n p, .ofNat n k⟩

def eval (m : Sccp.Mode) (d : Nat) (s : Frame w) : Expr → Word (w d)
  | .imm p k => Sccp.effective m.four (word _ p k)
  | .unary op x => op.apply (w d) (m.signed x) (s.regs x)
  | .binary op x y => (Sccp.binaryRule w m d x y op.val op.property).apply (s.regs x) (s.regs y)
  | .mux c x y => Sir.mux (s.regs c) (trim _ (s.regs x)) (trim _ (s.regs y))
  | .concat xs => Sccp.packWord _ (operands s xs)
  | .slice x k => Sccp.cut _ k (s.regs x)

def row (w : Nat → Nat) (m : Sccp.Mode) (d : Nat) :
    (e : Expr) → Fits w d e → Sccp.Row w m
  | .imm p k, _ => (Sccp.literal w m d (word _ p k)).only
  | .unary .ident x, _ => (Sccp.identity w m d x).only
  | .unary op x, _ => (Sccp.unaryOp w m d x (op.apply _)).only
  | .binary op x y, _ => (Sccp.binaryRule w m d x y op.val op.property).row
  | .mux c x y, h =>
    .fold (Sccp.select m d c x y h.1 h.2) (Sccp.selectFallback m d c x y h.1 h.2)
  | .concat xs, _ => (Sccp.concatOp w m d xs).only
  | .slice x k, _ => (Sccp.slice w m d x k).only

theorem operands_eq (e : Expr) (h : Fits w d e) :
    required (row w m d e h).src = e.uses := by
  cases e with
  | unary op => cases op <;> rfl
  | _ => rfl

theorem dst (e : Expr) (h : Fits w d e) :
    (info (row w m d e h).src).dst = some d := by
  cases e with
  | unary op => cases op <;> rfl
  | _ => rfl

theorem source_clear (e : Expr) (h : Fits w d e) (clear : Nat → Bool) :
    (row w {m with clear} d e h).src = (row w m d e h).src := by
  cases e with
  | unary op => cases op <;> rfl
  | binary op x y =>
    change Alu.binary w d x y _ = Alu.binary w d x y _
    rw [Sccp.static_application]
  | _ => rfl

theorem cast_trim {u n : Nat} (v : Word u) (h : u = n) :
    (h ▸ v : Word n) = trim n v := by subst n; exact (Alu.same _).symm

theorem execute_eq (e : Expr) (h : Fits w d e) (s : Frame w) :
    execute m.four m.signed (row w m d e h).src s =
      ([], write id s d (e.eval m d s), none) := by
  cases e with
  | unary op =>
    cases op with
    | ident => rfl
    | _ => exact unary_value ..
  | binary => exact binary_value ..
  | mux c x y =>
    change ([], write id s d (Sir.mux (s.regs c) (h.1 ▸ s.regs x) (h.2 ▸ s.regs y)), none) = _
    rw [cast_trim _ h.1, cast_trim _ h.2]
    rfl
  | _ => rfl

#print axioms operands_eq
#print axioms dst
#print axioms source_clear
#print axioms execute_eq
end Expr
end Optimizer.Sir.Execution.Typed

namespace Optimizer.Sir.Execution.Typed.Expr
open Alu Projected Sccp
variable {w : Nat → Nat} {m : Mode} {d r : Nat} {e f : Expr}

def key (w : Nat → Nat) (m : Mode) (d : Nat) : Expr → Expr
  | .binary op x y =>
    let args := (gvnBinary op.val x y (w d) (w x) (w y) (m.signed x) (m.signed y)).2
    .binary op args.1 args.2
  | .mux c x y =>
    let args := gvnMux c x y
    .mux args.1 args.2.1 args.2.2
  | p => p

theorem canonical (e : Expr) (m : Mode) (d : Nat) (s : Frame w) :
    eval m d s (e.key w m d) = eval m d s e := by
  cases e with
  | binary op x y =>
    simp only [key, gvn_binary]
    split
    · rename_i h
      simp only [Bool.and_eq_true] at h
      exact (exchange op.property s h.1.1 h.2).symm
    · rfl
  | mux => simp [key, gvn_mux]
  | _ => rfl

theorem eval_same (e : Expr) (m : Mode) (d : Nat) (s t : Frame w)
    (h : ∀ x ∈ e.uses, s.regs x = t.regs x) :
    eval m d s e = eval m d t e := by
  cases e with
  | imm => rfl
  | concat xs =>
    have eq : operands s xs = operands t xs := by
      apply List.map_congr_left
      intro x mem
      exact congrArg (Value.mk (w x)) (h x mem)
    simp [eval, eq]
  | unary op x | slice x k => simp only [eval, h x List.mem_cons_self]
  | binary op x y =>
    change ∀ r ∈ [x,y], _ at h
    simp only [eval, h x (by simp), h y (by simp)]
  | mux c x y =>
    change ∀ r ∈ [c,x,y], _ at h
    simp only [eval, h c (by simp), h x (by simp), h y (by simp)]

theorem eval_width (e : Expr) (m : Mode) (s : Frame w) (h : w d = w r) :
    Value.mk (w d) (e.eval m d s) = Value.mk (w r) (e.eval m r s) := by
  cases e with
  | binary op x y =>
    obtain ⟨op,valid⟩ := op
    cases op <;> first | contradiction |
      simp only [eval, binaryRule, numeric, Sccp.logic, shift, Sccp.compare, ordinary] <;> rw [h]
  | _ => simp only [eval] <;> rw [h]

theorem collision (s : Frame w) (fit : w d = w r) (same : e.key w m d = f.key w m r) :
    Value.mk (w d) (e.eval m d s) = Value.mk (w r) (f.eval m r s) := by
  rw [← canonical e, ← canonical f, same]
  exact eval_width _ _ _ fit

#print axioms canonical
#print axioms eval_same
#print axioms eval_width
#print axioms collision
end Optimizer.Sir.Execution.Typed.Expr

namespace Optimizer.Sir.Execution.Typed
open Dce SSA

inductive Line (w : Nat → Nat) where
  | expr (d : Nat) (e : Expr) (h : e.Fits w d)
  | other (i : Instruction w)

namespace Line
variable {w : Nat → Nat}

def row (m : Sccp.Mode) : Line w → Sccp.Row w m
  | .expr d e h => e.row w m d h
  | .other i => Sccp.core m i

def inst (m : Sccp.Mode) (l : Line w) := (l.row m).src
def dst (m : Sccp.Mode) (l : Line w) := (info (l.inst m)).dst

@[simp] theorem other_inst (m : Sccp.Mode) (i : Instruction w) :
    inst m (.other i) = i := Sccp.core_src ..

@[simp] theorem expr_dst (m : Sccp.Mode) (d : Nat) (e : Expr) (h : e.Fits w d) :
    dst m (.expr d e h) = some d := Expr.dst e h

theorem fixed (m : Sccp.Mode) (l : Line w) (clear : Nat → Bool) :
    (l.row { m with clear }).src = l.inst m := by
  cases l with
  | expr => exact Expr.source_clear _ _ _
  | other => simp [row]

end Line

def mode (u : FiniteUnit) (four : Bool) (bit : Nat → Bool) : Sccp.Mode :=
  ⟨four, u.code.signed, bit, fun _ => false⟩

structure Layout (u : FiniteUnit) (four : Bool) where
  bit : Nat → Bool
  lines : Nat → List (Line u.code.width)
  source : ∀ pc b, u.code.blocks pc = some b →
    (lines pc).map (Line.inst (mode u four bit)) = b.instructions

namespace Layout
variable {u : FiniteUnit} {four : Bool}

def basic (u : FiniteUnit) (four : Bool) (bit : Nat → Bool) : Layout u four where
  bit := bit
  lines := fun pc => ((u.code.blocks pc).map fun b => b.instructions.map Line.other).getD []
  source := by intro pc b h; simp [h, List.map_map, Function.comp_def]

variable (l : Layout u four)

abbrev config := mode u four l.bit

def all := u.rows fun pc _ => l.lines pc

theorem erase :
    l.all.map (Line.inst l.config) = instructions u := by
  simp only [all, instructions, FiniteUnit.rows, List.map_flatMap]
  apply congrArg (fun f => u.keys.flatMap f)
  funext pc
  cases hb : u.code.blocks pc with
  | none => rfl
  | some b => exact l.source pc b hb

def specialize (cert : Plane.Certificate u four) : Sccp.Layout u where
  four := four
  bit := l.bit
  cert := cert
  rows := fun pc => (l.lines pc).map (Line.row {l.config with clear := cert.mark})
  source := by
    intro pc b h
    rw [← l.source _ _ h]
    unfold Sccp.original
    rw [List.map_map]
    exact List.map_congr_left fun i _ => Line.fixed _ i _

#print axioms Line.fixed
#print axioms erase
#print axioms specialize
end Layout
end Optimizer.Sir.Execution.Typed
