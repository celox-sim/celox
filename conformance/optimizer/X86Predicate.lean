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

end Optimizer.X86

#print axioms Optimizer.X86.low_byte_sound
#print axioms Optimizer.X86.movzx_sound
#print axioms Optimizer.X86.full_test_counterexample
