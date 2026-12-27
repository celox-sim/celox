import Std

namespace Optimizer.X86

theorem self_test (x : BitVec 64) : ((x &&& x) = 0 ↔ x = 0) := by simp

theorem dword_result (x : BitVec 32) :
    (x.zeroExtend 64 = 0 ↔ x = 0) := by
  simp [← BitVec.toNat_inj]
  have h := x.isLt
  omega

abbrev Gprs := Fin 16 → BitVec 64

/-- MOV, SETcc and CMOV preserve the flags. Even a conditional or partial
    write can be modeled by an arbitrary new value of the destination GPR. -/
theorem preserve_zero (regs : Gprs) (src dst : Fin 16) (v : BitVec 64)
    (zf take : Bool) (different : src ≠ dst) (valid : zf = true ↔ regs src = 0) :
    let after := fun r => if r = dst ∧ take then v else regs r
    zf = true ↔ after src = 0 := by
  simp [different, valid]

theorem narrow_counterexample :
    (4294967296 : BitVec 64).truncate 32 = 0 ∧ (4294967296 : BitVec 64) ≠ 0 := by decide

end Optimizer.X86

#print axioms Optimizer.X86.self_test
#print axioms Optimizer.X86.dword_result
#print axioms Optimizer.X86.preserve_zero
#print axioms Optimizer.X86.narrow_counterexample
