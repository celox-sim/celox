import SvSpec
import SirExecution

namespace Optimizer.SV
open Sir Sir.Execution
variable {w c : Nat}

def logic (payload mask : Bool) : Logic :=
  if mask then (if payload then .x else .z) else ofBit payload

def cell : Logic → Cell
  | .zero => ⟨false, false⟩
  | .one => ⟨true, false⟩
  | .x => ⟨true, true⟩
  | .z => ⟨false, true⟩

def decode (v : Word w) : Vec w := fun i =>
  logic (v.payload.getLsbD i.val) (v.mask.getLsbD i.val)

private def plane (f : Fin w → Bool) : BitVec w :=
  (BitVec.ofBoolListLE (List.ofFn f)).setWidth w

def encode (v : Vec w) : Word w :=
  ⟨plane (fun i => (cell (v i)).payload), plane (fun i => (cell (v i)).mask)⟩

private theorem plane_bit (f : Fin w → Bool) (i : Fin w) :
    (plane f).getLsbD i.val = f i := by
  unfold plane
  rw [BitVec.getLsbD_setWidth, BitVec.getLsbD_ofBoolListLE]
  simp [i.isLt, List.getD]

theorem decode_encode (v : Vec w) : decode (encode v) = v := by
  funext i
  simp only [decode, encode, plane_bit]
  cases v i <;> rfl

theorem encode_decode (x : Word w) : encode (decode x) = x := by
  cases x with
  | mk p m =>
    simp only [encode, Word.mk.injEq]
    constructor <;> apply BitVec.eq_of_getLsbD_eq <;> intro i hi <;>
      rw [plane_bit _ ⟨i, hi⟩] <;> simp only [decode] <;>
      cases p.getLsbD i <;> cases m.getLsbD i <;> rfl

/-- Ordinary immediate path in two_state::canonicalize_unit. A wildcard
    pattern uses its mask for matching and is not a data conversion. -/
def canonical (x : Word w) : Word w :=
  ⟨x.payload ^^^ (x.payload &&& x.mask), 0⟩

theorem canonical_sound (x : Word w) :
    decode (canonical x) = toTwo (decode x) := by
  funext i
  simp [decode, canonical, toTwo]
  cases x.payload[i.val] <;> cases x.mask[i.val] <;> rfl

/-- The two-state interpreter only drops the mask. Compose it with the
    preceding canonicalization before comparing with the language. -/
theorem immediate_sound (width : Nat → Nat) (s : Frame width) (signed : Nat → Bool)
    (dst : Nat) (v : Vec (width dst)) :
    decode ((execute false signed (.imm dst (canonical (encode v))) s).2.1.regs dst) =
      toTwo v := by
  have h := canonical_sound (encode v)
  rw [decode_encode] at h
  simpa [execute, write, canonical] using h

/-- Width adaptation by Ident. A signed extension past 64 bits requires
    separate lowering. Truncation and unsigned extension have no such limit. -/
theorem resize_sound (x : Word w) (n : Nat) (signed : Bool)
    (positive : 0 < w) (supported : signed = true → w < n → n ≤ 64) :
    decode (castWord n signed x) = resize n signed (decode x) := by
  funext i
  by_cases h : i.val < w
  · unfold castWord
    split <;> simp only [decode, resize, dif_pos h, BitVec.getLsbD_signExtend,
      BitVec.getLsbD_setWidth, decide_eq_true i.isLt, Bool.true_and, if_pos h]
  · have lt : w < n := by omega
    cases signed with
    | false =>
      simp [castWord, resize, decode, h, BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt h), logic, ofBit]
    | true =>
      have small := supported rfl lt
      simp only [castWord, lt, small, decide_true, Bool.and_self, ↓reduceIte, resize,
        dif_neg h, positive, and_self, decode, BitVec.getLsbD_signExtend,
        decide_eq_true i.isLt, Bool.true_and, if_neg h, BitVec.msb_eq_getLsbD_last]
      rfl

#print axioms decode_encode
#print axioms encode_decode
#print axioms canonical_sound
#print axioms immediate_sound
#print axioms resize_sound
end Optimizer.SV
