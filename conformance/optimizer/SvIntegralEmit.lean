import SvIntegral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open Sir.Execution.SSA Sir.Execution.Dce
variable {env : SSA.Set} {s : Regs w}

structure Atom (w d : Nat) where
  row : Line w
  value : Regs w → Sir.Word w
  dst : (info (row.inst mode)).dst = some d
  uses : ∀ r ∈ required (row.inst mode), r < d
  exec : ∀ s, execute true (fun _ => false) (row.inst mode) s =
    ([],Sir.write id s d (value s),none)

def Tape.add (x : Tape w i) (op : Atom w x.next) :=
  x.append (single _ op.row op.value op.dst op.uses op.exec)

theorem Tape.result (x : Tape w i) (op : Atom w x.next) (s : Regs w) :
    ((x.add op).eval s).regs x.next = op.value (x.eval s) := by
  change (Sir.write id (x.eval s) x.next (op.value (x.eval s))).regs x.next = _
  simp [Sir.write]

theorem Tape.prior (x : Tape w i) (op : Atom w x.next) (s : Regs w) (lt : k < x.next) :
    ((x.add op).eval s).regs k = (x.eval s).regs k := by
  change (Sir.write id (x.eval s) x.next (op.value (x.eval s))).regs k = _
  simp [Sir.write,show x.next ≠ k from Nat.ne_of_gt lt]

def emitExpr (e : Typed.Expr) (fits : e.Fits (widths w) d) (uses : ∀ r ∈ e.uses, r < d) :
    Atom w d where
  row := .expr d e fits
  value s := e.eval mode d s
  dst := e.dst fits
  uses := by
    change ∀ r ∈ required (e.row (widths w) mode d fits).src, r < d
    rw [e.operands_eq]; exact uses
  exec := e.execute_eq fits

def read (addr : Nat) : Atom w d where
  row := .other (.load d addr 0)
  value s := load s.world addr 0 w
  dst := by rw [Typed.Line.other_inst]; rfl
  uses := by rw [Typed.Line.other_inst]; simp [required,info,pureDef]
  exec := by rw [Typed.Line.other_inst]; intro s; rfl

def literal (v : Vec w) : Atom w d :=
  emitExpr (.imm (encode v).payload.toNat (encode v).mask.toNat) trivial (by simp [Typed.Expr.uses])

theorem literal_value (v : Vec w) (s : Regs w) :
    (literal (d := d) v).value s = encode v := by
  change (⟨BitVec.ofNat w (encode v).payload.toNat,
    BitVec.ofNat w (encode v).mask.toNat⟩ : Sir.Word w) = _
  simp

def bin (op : Binary) (ha : a < d) (hb : b < d) : Atom w d :=
  emitExpr (.binary op.opcode a b) trivial (by simp [Typed.Expr.uses,ha,hb])

def un (op : Unary) (ha : a < d) : Atom w d :=
  match op with
  | .minus => emitExpr (.unary .minus a) rfl (by simp [Typed.Expr.uses,ha])
  | .bitNot => emitExpr (.unary .bitNot a) rfl (by simp [Typed.Expr.uses,ha])
  | .twoState => emitExpr (.unary .twoState a) rfl (by simp [Typed.Expr.uses,ha])
  | other => {
      row := .other (Alu.unary (widths w) d a other.apply)
      value := fun s => other.apply (s.regs a)
      dst := by rw [Typed.Line.other_inst]; rfl
      uses := by rw [Typed.Line.other_inst]; simp [Alu.unary,required,info,pureDef,ha]
      exec := by rw [Typed.Line.other_inst]; exact fun s => Alu.unary_value s _
    }

theorem un_value (op : Unary) (ha : a < d) (s : Regs w) :
    (un op ha).value s = op.apply (s.regs a) := by cases op <;> rfl

#print axioms Tape.result
#print axioms Tape.prior
#print axioms emitExpr
#print axioms read
#print axioms literal_value
#print axioms bin
#print axioms un
#print axioms un_value
end Optimizer.SV.NBA.Integral

namespace Optimizer.SV.NBA.Integral
open Sir.Execution
variable {w i j k d a b : Nat}

open Sir.Execution.SSA Sir.Execution.Dce
variable {env : SSA.Set} {s : Regs w}

def chooseWord (hc : k < d) (ha : a < d) (hb : b < d) : Atom w d :=
  emitExpr (.mux k a b) ⟨rfl,rfl⟩ (by simp [Typed.Expr.uses,hc,ha,hb])

def normalize (hc : k < d) (ha : a < d) : Atom w d where
  row := .other (.normalizeConditional d k a rfl)
  value s := normalizeConditional (s.regs k) (s.regs a)
  dst := by rw [Typed.Line.other_inst]; rfl
  uses := by rw [Typed.Line.other_inst]; simp [required,info,pureDef,ha,hc]
  exec := by rw [Typed.Line.other_inst]; intro s; rfl

structure Result (w i : Nat) (f : State w → Vec w) where
  tape : Tape w i
  dst : Nat
  bound : dst < tape.next
  correct : ∀ s, decode ((tape.eval s).regs dst) = f (view w s.world)

variable {f g h : State w → Vec w}

def produce (x : Tape w i) (op : Atom w x.next)
    (eq : ∀ s, decode (op.value (x.eval s)) = f (view w s.world)) : Result w i f where
  tape := x.add op
  dst := x.next
  bound := Nat.lt_succ_self _
  correct s := by rw [Tape.result]; exact eq s

def Result.readAt (w i addr : Nat) : Result w i (fun s => s addr) :=
  produce (.empty w i) (read addr) (fun _ => rfl)

def Result.constant (i : Nat) (v : Vec w) : Result w i (fun _ => v) :=
  produce (.empty w i) (literal v) (by intro s; rw [literal_value,decode_encode])

def Result.one (x : Result w i f) (op : Unary) : Result w i (fun s => op.eval (f s)) :=
  produce x.tape (un op x.bound) (by intro s; rw [un_value,unary,x.correct])

def Result.two (x : Result w i f) (y : Result w x.tape.next g) (op : Binary) :
    Result w i (fun s => op.eval (f s) (g s)) :=
  produce (x.tape.append y.tape) (bin op (Nat.lt_of_lt_of_le x.bound y.tape.lower) y.bound) (by
    intro s
    change decode (op.apply _ _ _ ((y.tape.eval (x.tape.eval s)).regs x.dst)
      ((y.tape.eval (x.tape.eval s)).regs y.dst)) = _
    rw [binary,y.tape.keeps _ x.dst x.bound,y.correct,x.correct,x.tape.world])

def Result.select (c : Result w i f) (x : Result w c.tape.next g) (y : Result w x.tape.next h) :
    Result w i (fun s => conditional (f s) (g s) (h s)) :=
  let z := (c.tape.append x.tape).append y.tape
  have hc : c.dst < z.next := Nat.lt_of_lt_of_le c.bound (Nat.le_trans x.tape.lower y.tape.lower)
  have hx : x.dst < z.next := Nat.lt_of_lt_of_le x.bound y.tape.lower
  let raw := chooseWord (w := w) hc hx y.bound
  produce (z.add raw) (normalize (Nat.lt_succ_of_lt hc) (Nat.lt_succ_self _)) (by
    intro s
    change decode (normalizeConditional (((z.add raw).eval s).regs c.dst)
      (((z.add raw).eval s).regs z.next)) = _
    rw [Tape.prior _ _ _ hc,Tape.result]
    change decode (normalizeConditional ((z.eval s).regs c.dst) (Sir.mux ((z.eval s).regs c.dst)
      (Alu.trim w ((z.eval s).regs x.dst)) (Alu.trim w ((z.eval s).regs y.dst)))) = _
    rw [Alu.same,Alu.same,normalize_sound]
    change conditional (decode ((y.tape.eval (x.tape.eval (c.tape.eval s))).regs c.dst))
      (decode ((y.tape.eval (x.tape.eval (c.tape.eval s))).regs x.dst))
      (decode ((y.tape.eval (x.tape.eval (c.tape.eval s))).regs y.dst)) = _
    rw [y.tape.keeps _ _ (Nat.lt_of_lt_of_le c.bound x.tape.lower),
      y.tape.keeps _ _ x.bound,x.tape.keeps _ _ c.bound,c.correct,x.correct,y.correct,
      x.tape.world,c.tape.world])

def compile (i : Nat) : (e : Expr w) → Result w i (fun s => e.eval s)
  | .read addr => .readAt w i addr
  | .literal v => .constant i v
  | .unary op e => (compile i e).one op
  | .binary op a b =>
    let x := compile i a
    x.two (compile x.tape.next b) op
  | .conditional c a b =>
    let q := compile i c
    let x := compile q.tape.next a
    q.select x (compile x.tape.next b)

#print axioms chooseWord
#print axioms normalize
#print axioms produce
#print axioms Result.readAt
#print axioms Result.constant
#print axioms Result.one
#print axioms Result.two
#print axioms Result.select
#print axioms compile
end Optimizer.SV.NBA.Integral
