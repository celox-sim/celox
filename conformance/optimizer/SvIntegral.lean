import SirJoinPredicate
import SirJumps
import SvActivations

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

/-- Integral binary expressions after context sizing. A signed
    operation carries its interpretation explicitly. Comparisons and
    logical expressions produce a single unsigned bit. -/
inductive Binary where
  | numeric (op : Alu.Numeric)
  | shift (op : Shift)
  | divide (signed remainder : Bool)
  | equal (op : Equality) (negated : Bool)
  | relation (op : Relation) (signed : Bool)
  | logic (isOr : Bool)

def flag (w : Nat) (v : Logic) : Vec w := resize w false (fun _ : Fin 1 => v)

def Binary.eval (x y : Vec w) : Binary → Vec w
  | .numeric op => op.spec x y
  | .shift op => SV.shift op x y
  | .divide sg rem => SV.divide sg rem x y
  | .equal op neg => flag w (comparison op neg x y)
  | .relation op sg => flag w (relational op sg x y)
  | .logic wantOr => flag w (if wantOr then logicalOr x y else logicalAnd x y)

def Binary.opcode : Binary → Typed.IntegerOp
  | .numeric (.arith .add) => ⟨.Add,by decide⟩
  | .numeric (.arith .sub) => ⟨.Sub,by decide⟩
  | .numeric (.arith .mul) => ⟨.Mul,by decide⟩
  | .numeric .band => ⟨.And,by decide⟩
  | .numeric .bor => ⟨.Or,by decide⟩
  | .numeric .bxor => ⟨.Xor,by decide⟩
  | .shift .left => ⟨.Shl,by decide⟩
  | .shift .right => ⟨.Shr,by decide⟩
  | .shift .signedRight => ⟨.Sar,by decide⟩
  | .divide false false => ⟨.DivU,by decide⟩
  | .divide false true => ⟨.RemU,by decide⟩
  | .divide true false => ⟨.DivS,by decide⟩
  | .divide true true => ⟨.RemS,by decide⟩
  | .equal .logical false => ⟨.Eq,by decide⟩
  | .equal .logical true => ⟨.Ne,by decide⟩
  | .equal .caseEq false => ⟨.EqCase,by decide⟩
  | .equal .caseEq true => ⟨.NeCase,by decide⟩
  | .equal .wildcard false => ⟨.EqWildcard,by decide⟩
  | .equal .wildcard true => ⟨.NeWildcard,by decide⟩
  | .relation .lt false => ⟨.LtU,by decide⟩
  | .relation .lt true => ⟨.LtS,by decide⟩
  | .relation .le false => ⟨.LeU,by decide⟩
  | .relation .le true => ⟨.LeS,by decide⟩
  | .relation .gt false => ⟨.GtU,by decide⟩
  | .relation .gt true => ⟨.GtS,by decide⟩
  | .relation .ge false => ⟨.GeU,by decide⟩
  | .relation .ge true => ⟨.GeS,by decide⟩
  | .logic false => ⟨.LogicAnd,by decide⟩
  | .logic true => ⟨.LogicOr,by decide⟩

def mode : Sccp.Mode := ⟨true,fun _ => false,fun _ => false,fun _ => false⟩
abbrev widths (w : Nat) := fun _ : Nat => w
abbrev Line (w : Nat) := Typed.Line (widths w)

def Binary.apply (op : Binary) (d a b : Nat) (x y : Sir.Word w) : Sir.Word w :=
  (Sccp.binaryRule (widths w) mode d a b op.opcode.val op.opcode.property).apply x y

theorem extended (x : Sir.Word 1) (v : Logic) (eq : decode x = fun _ => v) (w : Nat) :
    decode (Alu.trim w x) = flag w v := by
  have h := resize_sound x w false (by decide) (by intro h; contradiction)
  rw [eq] at h
  simpa [Sir.castWord,Alu.trim,flag] using h

theorem binary (op : Binary) (d a b : Nat) (x y : Sir.Word w) :
    decode (op.apply d a b x y) = op.eval (decode x) (decode y) := by
  cases op with
  | numeric op =>
    have ok := Alu.conforms op false x y
    cases op with
    | arith f => cases f <;> exact ok
    | _ => exact ok
  | shift op =>
    have ok := Alu.shift_conforms op false x y
    cases op <;> exact ok
  | divide sg rem =>
    have ok := div_word sg rem x y
    cases sg <;> cases rem <;> exact ok
  | equal op neg =>
    have ok := extended _ _ (Sccp.equality_conforms op neg x y) w
    cases op <;> cases neg <;> exact ok
  | relation op sg =>
    have ok := extended _ _ (relation_word op sg x y) w
    cases op <;> cases sg <;> exact ok
  | logic wantOr =>
    have ok := extended _ _ (logical_word wantOr x y) w
    rw [← Sir.Logic.interp] at ok
    cases wantOr <;> exact ok

#print axioms extended
#print axioms binary
end Optimizer.SV.NBA.Integral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

inductive Unary where
  | twoState | minus | bitNot | logicNot | redAnd | redOr | redXor

def Unary.eval (x : Vec w) : Unary → Vec w
  | .twoState => toTwo x
  | .minus => arithmetic .sub (fun _ => .zero) x
  | .bitNot => fun i => complement (x i)
  | .logicNot => flag w (complement (truth x).asLogic)
  | .redAnd => flag w (reductionAnd (List.ofFn x))
  | .redOr => flag w (reductionOr (List.ofFn x))
  | .redXor => flag w (reductionXor (List.ofFn x))

def Unary.apply (op : Unary) (x : Sir.Word w) : Sir.Word w :=
  match op with
  | .twoState => Alu.toTwoState w x
  | .minus => Alu.trim w (negateWord x)
  | .bitNot => Alu.trim w (bitNotWord x)
  | .logicNot => Alu.trim w (Alu.logicNot 1 x)
  | .redAnd => Alu.trim w (andReduction x)
  | .redOr => Alu.trim w (Sir.Logic.reduction x)
  | .redXor => Alu.trim w (xorReduction x)

theorem unary (op : Unary) (x : Sir.Word w) :
    decode (op.apply x) = op.eval (decode x) := by
  cases op with
  | twoState =>
    funext i
    simp [Unary.eval,Unary.apply,decode,toTwo,Alu.toTwoState]
    cases x.payload[i] <;> cases x.mask[i] <;> rfl
  | minus =>
    have zero : decode (Sir.Word.mk (0 : BitVec w) 0) = fun _ => .zero := by
      funext i; simp [decode,logic,ofBit]
    rw [Unary.eval,Unary.apply,Alu.same,negate_word,zero]
  | bitNot => rw [Unary.eval,Unary.apply,Alu.same,bit_not_word]
  | logicNot => exact extended _ _ (logic_not_word x) w
  | redAnd => exact extended _ _ (and_reduction x) w
  | redOr =>
    rw [Unary.eval,reduce_truth]
    exact extended _ _ (Sir.Logic.reduce_value x) w
  | redXor => exact extended _ _ (xor_reduction x) w

inductive Expr (w : Nat) where
  | read (address : Nat)
  | literal (value : Vec w)
  | unary (op : Unary) (arg : Expr w)
  | binary (op : Binary) (x y : Expr w)
  | conditional (test yes no : Expr w)

def Expr.eval (s : State w) : Expr w → Vec w
  | .read address => s address
  | .literal x => x
  | .unary op arg => op.eval (arg.eval s)
  | .binary op x y => op.eval (x.eval s) (y.eval s)
  | .conditional c x y => SV.conditional (c.eval s) (x.eval s) (y.eval s)

#print axioms unary
end Optimizer.SV.NBA.Integral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open Sir.Execution.SSA Sir.Execution.Dce
variable {env : SSA.Set} {s : Regs w}

def lines (ls : List (Line w)) := ls.map (Typed.Line.inst mode)

/-- A calculation reserves an interval of consecutive SSA names.
    It reads memory but does not publish an update. -/
structure Tape (w i : Nat) where
  next : Nat
  rows : List (Line w)
  eval : Regs w → Regs w
  lower : i ≤ next
  unique : (written (lines rows)).Nodup
  writes : ∀ k, k ∈ written (lines rows) ↔ i ≤ k ∧ k < next
  ready : ∀ a : SSA.Set, (∀ r < i, a r) → defined .ret (lines rows) a
  runs : ∀ s, run (lines rows) s = ([],eval s,none)
  world : ∀ s, (eval s).world = s.world
  keeps : ∀ s k, k < i → (eval s).regs k = s.regs k

theorem Tape.available (x : Tape w i) (prev : ∀ r < i, env r) :
    ∀ r < x.next, after env (lines x.rows) r := by
  intro r lt
  by_cases h : r < i
  · exact .inl (prev r h)
  · exact .inr ((x.writes r).mpr ⟨by omega,lt⟩)

def Tape.empty (w i : Nat) : Tape w i where
  next := i
  rows := []
  eval := id
  lower := Nat.le_refl _
  unique := .nil
  writes := by intro k; simp [lines,written]
  ready := by simp [lines,defined,termUses,Projected.controlUses,successors]
  runs := fun _ => rfl
  world := fun _ => rfl
  keeps := fun _ _ _ => rfl

def Tape.append (x : Tape w i) (y : Tape w x.next) : Tape w i where
  next := y.next
  rows := x.rows ++ y.rows
  eval s := y.eval (x.eval s)
  lower := Nat.le_trans x.lower y.lower
  unique := by
    rw [lines,List.map_append,written_append]
    refine List.nodup_append.mpr ⟨x.unique,y.unique,?_⟩
    rintro k a _ b rfl
    exact Nat.not_lt_of_ge ((y.writes k).mp b).1 ((x.writes k).mp a).2
  writes := by
    intro r
    rw [lines,List.map_append,written_append,List.mem_append]
    change (r ∈ written (lines x.rows) ∨ r ∈ written (lines y.rows)) ↔ _
    rw [x.writes,y.writes]
    have := x.lower
    have := y.lower
    omega
  ready := by
    intro a prev
    rw [lines,List.map_append]
    exact (x.ready _ prev).append (y.ready _ (x.available prev))
  runs := by
    intro s
    rw [lines,List.map_append]
    change run (lines x.rows ++ lines y.rows) s = _
    have result := body_append true (fun _ => false) (lines x.rows) (lines y.rows) s
    have left := x.runs s
    have right := y.runs (x.eval s)
    unfold run at left right ⊢
    simp only [result,left,right,List.nil_append]
  world s := (y.world _).trans (x.world s)
  keeps s r lt := (y.keeps _ r (Nat.lt_of_lt_of_le lt x.lower)).trans (x.keeps _ r lt)

/-- Compile one definition after its operands. -/
def single (i : Nat) (l : Line w) (value : Regs w → Sir.Word w)
    (dst : (info (l.inst mode)).dst = some i)
    (refs : ∀ r ∈ required (l.inst mode), r < i)
    (exec : ∀ s, execute true (fun _ => false) (l.inst mode) s =
      ([],Sir.write id s i (value s),none)) : Tape w i where
  next := i+1
  rows := [l]
  eval s := Sir.write id s i (value s)
  lower := by omega
  unique := by simp [lines,written,dst]
  writes := by intro k; simp [lines,written,dst]; omega
  ready := by
    intro a prev
    exact ⟨fun _ h => prev _ (refs _ h),by simp [defined,termUses,Projected.controlUses,successors]⟩
  runs := by intro s; simp [lines,run,body,exec]
  world := fun _ => rfl
  keeps := by intro s r lt; simp [Sir.write,show i ≠ r by omega]

#print axioms Tape.available
#print axioms Tape.empty
#print axioms Tape.append
#print axioms single
end Optimizer.SV.NBA.Integral
