import Std

/- The old destination is arbitrary, including bits left by a previous
   occupant of the register. SETcc changes only the low byte. -/
namespace Optimizer.X86

def canonical (p : Bool) : BitVec 64 := if p then 1 else 0

def setcc (old : BitVec 64) (p : Bool) : BitVec 64 :=
  (old &&& 0xffffffffffffff00) ||| canonical p

theorem low_byte_sound (old : BitVec 64) (p : Bool) :
    (setcc old p).truncate 8 = (canonical p).truncate 8 ∧
    ((setcc old p).truncate 8 ≠ 0 ↔ p = true) := by
  unfold setcc canonical
  cases p <;> simp <;> bv_decide

theorem movzx_sound (old : BitVec 64) (p : Bool) :
    ((setcc old p).truncate 8).zeroExtend 64 = canonical p := by
  unfold setcc canonical
  cases p <;> simp <;> bv_decide

theorem full_test_counterexample : setcc 256 false ≠ canonical false := by decide

theorem clean_setcc (old : BitVec 64) (p : Bool) (h : old ≤ 255) :
    setcc old p = canonical p := by
  have lo : old &&& 255 = old := by
    apply BitVec.eq_of_toNat_eq
    rw [BitVec.toNat_and]
    exact Nat.and_two_pow_sub_one_of_lt_two_pow (n := 8) (by
      rw [BitVec.le_def] at h
      change old.toNat ≤ 255 at h
      omega)
  unfold setcc
  rw [← lo, BitVec.and_assoc]
  simp

theorem masked_byte (x mask : BitVec 64) (h : mask ≤ 255) :
    (x &&& mask) ≤ 255 := by
  rw [BitVec.le_def, BitVec.toNat_and]
  exact Nat.le_trans Nat.and_le_right (BitVec.le_def.mp h)

theorem extended_byte (x : BitVec 8) : x.zeroExtend 64 ≤ 255 := by
  rw [BitVec.le_def]
  simp
  have h := x.isLt
  omega

end Optimizer.X86

#print axioms Optimizer.X86.low_byte_sound
#print axioms Optimizer.X86.movzx_sound
#print axioms Optimizer.X86.full_test_counterexample
#print axioms Optimizer.X86.clean_setcc
#print axioms Optimizer.X86.masked_byte
#print axioms Optimizer.X86.extended_byte
