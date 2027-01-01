import SirAlgebraic
import SirPartial

namespace Optimizer.Sir.Execution.Sccp
open Projected Alu

variable {w : Nat → Nat} {m : Mode} {d x y : Nat} {s : Frame w} {op : Numeric}
variable {a : Fact (Word (w x))} {b : Fact (Word (w y))}

def cancels (op : Numeric) (w : Nat → Nat) (m : Mode) (d x y : Nat) :=
  knownSelf (m.clear x) (x == y) && (op == .arith .sub || op == .bxor) &&
  sccpCancel (m.signed x) (w d) (w x)

theorem cancellation (h : cancels op w m d x y)
    (l : Accurate (w d) (s.regs x) (describe w m d x a)) :
    eval op (m.signed x) (w d) (s.regs x) (s.regs y) = ⟨0,0⟩ := by
  simp only [cancels, known_self, Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq] at h
  rcases h with ⟨⟨⟨clear,rfl⟩,choice⟩,ok⟩
  exact cancel _ _ choice ok (l.clear clear)

def zeroNumeric (op : Numeric) (l r : Algebraic) (ta tb : Option Bool) :=
  match op with
  | .band => controls false ta tb
  | .arith .mul => zeroProduct l r (ta == some false) (tb == some false)
  | _ => false

theorem numeric_zero {u v n : Nat} {x : Word u} {y : Word v}
    {a : Fact (Word u)} {b : Fact (Word v)} {l r : Algebraic}
    (sg : Bool) (ha : Fact.holds x a) (hb : Fact.holds y b)
    (hl : Accurate n x l) (hr : Accurate n y r)
    (h : zeroNumeric op l r (sccpTruth a) (sccpTruth b)) :
    eval op sg n x y = ⟨0,0⟩ := by
  match op with
  | .band => exact zeroAnd_value sg ha hb h
  | .arith .mul => exact zeroProduct_value sg ha hb hl hr h
  | .arith .add | .arith .sub | .bor | .bxor => contradiction

def neutral (op : Numeric) (l r : Algebraic) (pos : Bool) : Option Bool :=
  match op with
  | .arith .add | .bor | .bxor => neutralId l r false pos
  | .arith .mul => neutralId l r true pos
  | .band => andId l r
  | .arith .sub => none

theorem neutral_sound {u v n : Nat} {x : Word u} {y : Word v} {l r : Algebraic}
    {side : Bool} (sg t : Bool) (a : Accurate n x l) (b : Accurate n y r)
    (h : neutral op l r (positiveOne sg u) = some side) :
    eval op sg n x y = copied n sg t side x y := by
  match op with
  | .band => exact all_ones_value a b h
  | .arith .mul => exact neutral_value (mul := true) a b rfl h
  | .arith .add | .bor | .bxor =>
    exact neutral_value (mul := false) a b (by simp [usesZero]) h
  | .arith .sub => contradiction

def identitySide (op : Numeric) (w : Nat → Nat) (m : Mode) (d x y : Nat)
    (a : Fact (Word (w x))) (b : Fact (Word (w y))) :=
  let l := describe w m d x a
  let r := describe w m d y b
  if (op == .band || op == .bor) && x == y && l.clear then selfId l l true
  else neutral op l r (positiveOne (m.signed x) (w x))

theorem identity_value {side : Bool}
    (hl : Accurate (w d) (s.regs x) (describe w m d x a))
    (hr : Accurate (w d) (s.regs y) (describe w m d y b))
    (h : identitySide op w m d x y a b = some side) :
    eval op (m.signed x) (w d) (s.regs x) (s.regs y) =
      copied (w d) (m.signed x) (m.signed y) side (s.regs x) (s.regs y) := by
  simp only [identitySide] at h
  split at h
  · rename_i test
    simp only [Bool.and_eq_true, Bool.or_eq_true, beq_iff_eq] at test
    obtain ⟨⟨op,rfl⟩,_⟩ := test
    exact same_value hl op h
  · exact neutral_sound _ _ hl hr h

def numeric (w : Nat → Nat) (m : Mode) (d x y : Nat) (op : Numeric) : Rule w m d x y where
  apply := eval op (m.signed x) (w d)
  infer := fun a b =>
    if cancels op w m d x y ||
        zeroNumeric op (describe w m d x a) (describe w m d y b) (sccpTruth a) (sccpTruth b)
    then .constant ⟨0,0⟩
    else Fact.both (eval op (sccpBinary (m.signed x) (m.signed y) (m.signed d)) (w d)) a b
  simplify := fun a b =>
    if cancels op w m d x y then .zero else .use .ident (identitySide op w m d x y a b)
  correct := by
    intro s a b ha hb hl hr
    constructor
    · split
      · rename_i h
        rcases Bool.or_eq_true_iff.mp h with c | z
        · exact cancellation c hl
        · exact numeric_zero _ ha hb hl hr z
      · rw [sccp_binary]
        exact Fact.combined ha hb _
    · split
      · rename_i h
        exact (cancellation h hl).symm
      · cases h : identitySide op w m d x y a b with
        | none => rfl
        | some side => exact (identity_value hl hr h).symm

#print axioms cancellation
#print axioms numeric_zero
#print axioms neutral_sound
#print axioms identity_value
#print axioms numeric
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Projected Alu

def shift (w : Nat → Nat) (m : Mode) (d x y : Nat) (op : SV.Shift) : Rule w m d x y where
  apply := shifted op (m.signed x) (w d)
  infer := fun a b =>
    if op == .signedRight then .over
    else Fact.both (shifted op (sccpBinary (m.signed x) (m.signed y) (m.signed d)) (w d)) a b
  simplify := fun a b => .use .ident (unshift (describe w m d x a) (describe w m d y b))
  correct := by
    intro s a b ha hb hl hr
    constructor
    · split
      · trivial
      · rw [sccp_binary]; exact Fact.combined ha hb _
    · cases h : unshift (describe w m d x a) (describe w m d y b) with
      | none => rfl
      | some side => exact (shift_value hl hr op h).symm

def compare (w : Nat → Nat) (m : Mode) (d x y : Nat) (op : SV.Equality) (neg : Bool) :
    Rule w m d x y where
  apply := fun a b => trim (w d) (equality op neg a b)
  infer := fun a b =>
    if op == .logical && knownSelf (m.clear x) (x == y) then .constant (trim (w d) (selfCmp neg))
    else Fact.both (fun a b => trim (w d) (equality op neg a b)) a b
  simplify := fun _ _ => .keep
  correct := by
    intro s a b ha hb hl hr
    refine ⟨?_, rfl⟩
    split
    · rename_i h
      simp only [known_self, Bool.and_eq_true, beq_iff_eq] at h
      obtain ⟨rfl,clear,rfl⟩ := h
      exact congrArg (trim (w d)) (self_value neg (hl.clear clear))
    · exact Fact.combined ha hb _

def logicSide {u v : Nat} (isOr : Bool) (a : Fact (Word u)) (b : Fact (Word v)) :=
  reduceLogic isOr (condition Logic.isZero a) (condition Logic.isOne a)
    (condition Logic.isZero b) (condition Logic.isOne b)

def logic (w : Nat → Nat) (m : Mode) (d x y : Nat) (isOr : Bool) : Rule w m d x y where
  apply := fun a b => trim (w d) (Logic.eval isOr a b)
  infer := fun a b =>
    if controls isOr (sccpTruth a) (sccpTruth b)
    then .constant (trim (w d) (Word.mk (BitVec.ofBool isOr) 0))
    else Fact.both (fun a b => trim (w d) (Logic.eval isOr a b)) a b
  simplify := fun a b => .use .reduce (logicSide isOr a b)
  correct := by
    intro s a b ha hb hl hr
    constructor
    · split
      · rename_i h
        exact congrArg (trim (w d)) (control_value isOr ha hb h)
      · exact Fact.combined ha hb _
    · cases h : logicSide isOr a b with
      | none => rfl
      | some side =>
        exact congrArg (trim (w d))
          (Logic.rewrite isOr _ _ hl.logic hr.logic (right := side) h).symm

theorem logic_conforms {u v : Nat} (isOr : Bool) (x : Word u) (y : Word v) :
    SV.decode (trim 1 (Logic.eval isOr x y)) =
      fun _ => if isOr then SV.logicalOr (SV.decode x) (SV.decode y)
        else SV.logicalAnd (SV.decode x) (SV.decode y) := by
  rw [Alu.same, Logic.interp, SV.logical_word]

#print axioms shift
#print axioms compare
#print axioms logic
#print axioms logic_conforms
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Projected Alu Coalesce
variable {w : Nat → Nat} {m : Mode} {d x n u : Nat} {a b : Table w} {s : Frame w}

def Row.Pure.only (p : Row.Pure w m d) : Row w m :=
  .fold p (Row.unchangedCode p)

/-- Unary transfer for the admitted instructions. Width and signedness
    are already fixed by the source register map. -/
def unaryOp (w : Nat → Nat) (m : Mode) (d x : Nat)
    (f : Bool → Word (w x) → Word (w d)) : Row.Pure w m d where
  inst := unary w d x (f (m.signed x))
  dst := rfl
  value := fun s => f (m.signed x) (s.regs x)
  sem := fun s => unary_value s _
  eval := fun a => Fact.map (f (sccpUnary (m.signed x) (m.signed d))) (a x)
  depends := fun _ _ h => congrArg _ (h x List.mem_cons_self)
  sound := by
    intro a s h
    rw [sccp_unary]
    exact Fact.mapped (h.fact x List.mem_cons_self) _

def plain : Fact (Word u) → Fact (Word u)
  | .constant v => if v.mask = 0 then .constant v else .over
  | f => f

theorem plain_ok {v : Word u} {f : Fact (Word u)} (h : Fact.holds v f) :
    Fact.holds v (plain f) := by
  cases f with
  | constant => rw [plain]; split; exact h; trivial
  | _ => exact h

def cut (n k : Nat) (v : Word u) : Word n :=
  ⟨(v.payload >>> k).setWidth n, (v.mask >>> k).setWidth n⟩

def slice (w : Nat → Nat) (m : Mode) (d x k : Nat) : Row.Pure w m d where
  inst := Partial.slice d x k
  dst := rfl
  value := fun s => cut (w d) k (s.regs x)
  sem := fun _ => rfl
  eval := fun a => Fact.map (cut (w d) k) (plain (a x))
  depends := fun _ _ h => congrArg (fun v => Fact.map _ (plain v)) (h x List.mem_cons_self)
  sound := fun _ _ h => Fact.mapped (plain_ok (h.fact x List.mem_cons_self)) _

/-- The rightmost lane is visited first. Unknown and overdefined operands
    cause immediate return, even in the presence of the other kind. -/
def collect (a : Table w) : List Nat → Fact (List Value)
  | [] => .constant []
  | x::xs =>
    match collect a xs with
    | .constant vs => Fact.map (fun v => Value.mk (w x) v :: vs) (plain (a x))
    | .unknown => .unknown
    | .over => .over

theorem collect_dep {xs : List Nat} (h : Same xs a b) :
    collect a xs = collect b xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    rw [collect, collect, ih (fun _ m => h _ (List.mem_cons_of_mem x m)), h x List.mem_cons_self]

theorem collected {xs : List Nat} (h : ∀ r ∈ xs, Fact.holds (s.regs r) (a r)) :
    Fact.holds (operands s xs) (collect a xs) := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    have rest := ih (fun _ mem => h _ (List.mem_cons_of_mem x mem))
    rw [collect]
    cases eq : collect a xs with
    | unknown => rw [eq] at rest; contradiction
    | over => trivial
    | constant vs =>
      rw [eq] at rest
      change operands s xs = vs at rest
      subst vs
      exact Fact.mapped (plain_ok (h x List.mem_cons_self))
        (fun v => Value.mk (w x) v :: operands s xs)

def packWord (n : Nat) (vs : List Value) : Word n := (low n (concat vs)).word

def concatOp (w : Nat → Nat) (m : Mode) (d : Nat) (args : List Nat) :
    Row.Pure w m d where
  inst := packReg d args
  dst := rfl
  value := fun s => packWord (w d) (operands s args)
  sem := fun _ => rfl
  eval := fun a => Fact.map (packWord (w d)) (collect a args)
  depends := fun _ _ h => congrArg _ (collect_dep (xs := args) h)
  sound := fun _ _ h => Fact.mapped (collected h.fact) _

#print axioms unaryOp
#print axioms plain_ok
#print axioms slice
#print axioms collect_dep
#print axioms collected
#print axioms concatOp
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Projected SSA Dce

variable {w : Nat → Nat}

def select (m : Mode) (d c y n : Nat) (hy : w y = w d) (hn : w n = w d) :
    Row.Pure w m d where
  inst := .localOp (.mux d c y n hy hn)
  dst := rfl
  value := fun s => mux (s.regs c) (hy ▸ s.regs y) (hn ▸ s.regs n)
  sem := fun _ => rfl
  eval := fun a => chooseValue (a c) (Fact.map (fun x => hy ▸ x) (a y))
    (Fact.map (fun x => hn ▸ x) (a n))
  depends := by
    intro a b same
    change Same [c,y,n] a b at same
    rw [same c (by simp), same y (by simp), same n (by simp)]
  sound := by
    intro a s args
    have h : ∀ r ∈ [c,y,n], Fact.holds (s.regs r) (a r) := args.fact
    exact choice_ok (h c (by simp)) (Fact.mapped (h y (by simp)) _) (Fact.mapped (h n (by simp)) _)

def selectFallback (m : Mode) (d c y n : Nat) (hy : w y = w d) (hn : w n = w d) :
    Row.Fallback (select m d c y n hy hn) where
  inst := fun a =>
    if y = n then .localOp (.ident d y)
    else match sccpTruth (a c) with
      | some test => .localOp (.ident d (if test then y else n))
      | none => .localOp (.mux d c y n hy hn)
  dst := by
    intro a
    split
    · rfl
    · split <;> rfl
  uses := by
    intro a
    split
    · exact (show [y] ⊆ [c,y,n] by simp)
    · split
      · rename_i test _
        change [if test then y else n] ⊆ [c,y,n]
        split <;> simp
      · exact List.Subset.refl _
  same := by
    intro a s args
    split
    · subst n
      simp only [select, execute, step, mux_same, cast_same hy]
    · split
      · rename_i test eq
        have h := pick (n := w d) (args.fact c List.mem_cons_self) eq
        cases test <;> simp only [Bool.false_eq_true, ↓reduceIte] <;>
          simp only [select, execute, step, h, Bool.false_eq_true,
          ↓reduceIte, cast_same hy, cast_same hn]
      · rfl

def core (m : Mode) : Instruction w → Row w m
  | .imm d x =>
    let p := literal w m d x
    .fold p (Row.unchangedCode p)
  | .localOp (.ident d x) =>
    let p := identity w m d x
    .fold p (Row.unchangedCode p)
  | .localOp (.mux d c y n hy hn) =>
    .fold (select m d c y n hy hn) (selectFallback m d c y n hy hn)
  | i => .dynamic m i

@[simp] theorem core_src (m : Mode) (i : Instruction w) : (core m i).src = i := by
  cases i with
  | localOp op => cases op <;> rfl
  | _ => rfl

#print axioms select
#print axioms selectFallback
#print axioms core_src
end Optimizer.Sir.Execution.Sccp
