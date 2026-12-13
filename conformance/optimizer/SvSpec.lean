import Std

/- IEEE 1800-2023. Pure integral expressions after elaboration has selected
   the operand widths and signedness. Index zero is the least significant bit.
   This specification has no dependency on the SIR representation. -/
namespace Optimizer.SV

inductive Logic where
  | zero | one | x | z
  deriving DecidableEq

abbrev Vec (w : Nat) := Fin w → Logic

variable {w c : Nat}

/-- 6.3.1 and 6.11.2. Conversion to a two-state type clears both X and Z. -/
def toBit : Logic → Bool
  | .one => true
  | _ => false

def ofBit (b : Bool) : Logic := if b then .one else .zero

def toTwo (v : Vec w) : Vec w := fun i => ofBit (toBit (v i))

/-- 6.11.2 and 11.8.2. The caller supplies the propagated sign. -/
def resize (n : Nat) (signed : Bool) (v : Vec w) : Vec n := fun i =>
  if h : i.val < w then v ⟨i.val, h⟩
  else if h : signed = true ∧ 0 < w then v ⟨w - 1, by omega⟩
  else .zero

/-- 11.4.8. Operands are already sized, so these act pointwise. -/
def bitAnd : Logic → Logic → Logic
  | .zero, _ | _, .zero => .zero
  | .one, .one => .one
  | _, _ => .x

def bitXor : Logic → Logic → Logic
  | .zero, .zero | .one, .one => .zero
  | .one, .zero | .zero, .one => .one
  | _, _ => .x

/-- 11.4.10. Logical right shift by a known unsigned count. -/
def shr (v : Vec w) (k : Nat) : Vec w := fun i =>
  if h : i.val + k < w then v ⟨i.val + k, h⟩ else .zero

inductive Truth where
  | yes | no | ambiguous
  deriving DecidableEq

def truth (v : Vec c) : Truth :=
  if ∃ i, v i = .one then .yes
  else if ∀ i, v i = .zero then .no
  else .ambiguous

/-- 11.4.5 and 11.4.11, Table 11-20. A logical equality result of one
    requires known matching bits, already covered by the first two cases.
    In particular, two Z bits merge to X under an ambiguous condition. -/
def merge : Logic → Logic → Logic
  | .zero, .zero => .zero
  | .one, .one => .one
  | _, _ => .x

def conditional (cond : Vec c) (yes no : Vec w) : Vec w :=
  match truth cond with
  | .yes => yes
  | .no => no
  | .ambiguous => fun i => merge (yes i) (no i)

inductive XorTree (w : Nat) where
  | bit (i : Fin w)
  | xor (l r : XorTree w)

def evalXor (v : Vec w) : XorTree w → Logic
  | .bit i => v i
  | .xor l r => bitXor (evalXor v l) (evalXor v r)

theorem two_idempotent (v : Vec w) : toTwo (toTwo v) = toTwo v := by
  funext i
  simp only [toTwo]
  cases v i <;> rfl

example : truth (c := 1) (fun _ => .z) = .ambiguous := by decide
example : truth (c := 2) (fun i => if i.val = 0 then .x else .one) = .yes := by decide

#print axioms two_idempotent
end Optimizer.SV
