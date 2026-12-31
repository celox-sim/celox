import SirMux
import SirParity
import SirExtract

/- Combine the three modeled SIR rules. Instructions at PCs denote either
   individual operations or matched single-entry regions. Region boundaries
   hide their private temporaries. -/
namespace Optimizer.Sir
open Parity

variable {width : Nat → Nat} {PC World Addr Event : Type}
variable {read : State width PC World → Addr → Nat → Bool}

inductive Extra (width : Nat → Nat) (read : State width PC World → Addr → Nat → Bool)
    (Event : Type) where
  | chain (dst src : Nat) (one : width dst = 1) (l r : Tree (width src))
  | masked (dst src : Nat) (one : width dst = 1) (m : Mask)
  | region (body : Extract.Region read Event)

abbrev Inst (read : State width PC World → Addr → Nat → Bool) (Event : Type) :=
  Op width (Extra width read Event)

/-- A register already contains both planes. Even a two-state unit can
    receive masked arguments from its caller. -/
def source {w : Nat} (v : Word w) : Source := fun i =>
  if v.mask.getLsbD i then
    if v.payload.getLsbD i then .x else .z
  else if v.payload.getLsbD i then .one else .zero

def bitWord : Bit → Word 1
  | .zero => ⟨0, 0⟩
  | .one => ⟨1, 0⟩
  | .x => ⟨1, 1⟩
  | .z => ⟨0, 1⟩

variable (four : Bool) (next : PC → PC) (signed : Nat → Bool)

def extraStep (i : Extra width read Event) (s : State width PC World) :
    Option (List Event) × State width PC World :=
  match i with
  | .chain dst src one l r =>
    let b := eval (source (s.regs src)) (.xor l r)
    (none, write next s dst (one.symm ▸ bitWord b))
  | .masked dst src one m =>
    let b := reduce (source (s.regs src)) m (width src)
    (none, write next s dst (one.symm ▸ bitWord b))
  | .region body =>
    let (es, t) := Extract.step body s
    (some es, t)

inductive Pass where
  | mux | extract | parity

def canFold (count n : Nat) : Bool :=
  decide (count ≥ 3 ∧ n ≠ 0 ∧ (four = false ∨ n = count))

def transform : Pass → Inst read Event → Inst read Event
  | .mux, i => foldMux i
  | .extract, .other (.region body) =>
    if four then .other (.region body) else .other (.region (Extract.rewrite body))
  | .parity, .other (.chain dst src one l r) =>
    let t := Tree.xor l r
    let m := mask t
    let n := weight m (width src)
    -- The local pass has no evidence about the source register.
    if canFold true (leaves t) n
    then .other (.masked dst src one m)
    else .other (.chain dst src one l r)
  | _, i => i

theorem chain_eq {w : Nat} (v : Word w) (l r : Tree w)
    (h : v.mask = 0 ∨ weight (mask (.xor l r)) w = leaves (.xor l r)) :
    reduce (source v) (mask (.xor l r)) w = eval (source v) (.xor l r) := by
  apply xor_chain_sound
  apply h.imp_left
  intro clear i _
  simp [source, clear]
  split <;> rfl

theorem transform_step (pass : Pass) (i : Inst read Event) (s : State width PC World) :
    step signed next (extraStep next) (transform four pass i) s =
      step signed next (extraStep next) i s := by
  cases pass with
  | mux => exact foldMux_step _ _ _ _ _
  | extract =>
    cases i with
    | other x =>
      cases x with
      | region body =>
        cases four <;> simp [transform, step, extraStep, Extract.rewrite_step]
      | _ => rfl
    | _ => rfl
  | parity =>
    cases i with
    | other x =>
      cases x with
      | chain dst src one l r =>
        simp only [transform, canFold, decide_eq_true_eq]
        split
        · next h =>
          simp only [step, extraStep, chain_eq (s.regs src) l r (.inr (h.2.2.resolve_left (by decide)))]
        · rfl
      | _ => rfl
    | _ => rfl

/-- The chosen sites may depend on the current program at every pass. -/
abbrev Stage (read : State width PC World → Addr → Nat → Bool) (Event : Type) :=
  Pass × (Program PC (Inst read Event) → PC → Bool)

def optimize : List (Stage read Event) → Program PC (Inst read Event) → Program PC (Inst read Event)
  | [], p => p
  | (pass, select) :: rest, p =>
    optimize rest (fun pc => if select p pc then transform four pass (p pc) else p pc)

theorem pipeline_sound (passes : List (Stage read Event)) (p : Program PC (Inst read Event)) :
    run (step signed next (extraStep next)) State.pc (optimize four passes p) =
      run (step signed next (extraStep next)) State.pc p := by
  induction passes generalizing p with
  | nil => rfl
  | cons stage rest ih =>
    rcases stage with ⟨pass, select⟩
    rw [optimize, ih]
    exact sites_sound _ _ _ (transform_step four next signed pass) p (select p)

#print axioms pipeline_sound
end Optimizer.Sir
