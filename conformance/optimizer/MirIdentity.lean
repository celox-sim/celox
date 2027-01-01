import Program

/- All rules in AArch64 canonicalize_identity_operations and the corresponding
   immediate identities in x86-64 algebraic_simplify. The other x86-64
   simplifications, including those using definition maps, need separate proofs. -/
namespace Optimizer.Mir

inductive Target
  | arm64
  | x86
  deriving DecidableEq

inductive Rhs
  | mov
  | mov32
  | orImm (k : BitVec 64)
  | xorImm (k : BitVec 64)
  | xorImm32 (k : BitVec 32)
  | shrImm (k : BitVec 8)
  | shlImm (k : BitVec 8)
  | sarImm (k : BitVec 8)
  | addImm (k : BitVec 32)
  | subImm (k : BitVec 32)
  | andImm (k : BitVec 64)
  | andImm32 (k : BitVec 32)
  deriving DecidableEq

def fold (t : Target) : Rhs → Rhs
  | .orImm k => if k = 0 then .mov else .orImm k
  | .shrImm k => if k = 0 then .mov else .shrImm k
  | .shlImm k => if k = 0 then .mov else .shlImm k
  | .sarImm k => if k = 0 then .mov else .sarImm k
  | .addImm k => if t = .arm64 ∧ k = 0 then .mov else .addImm k
  | .subImm k => if t = .arm64 ∧ k = 0 then .mov else .subImm k
  | .andImm k => if k = 0xffffffffffffffff then .mov else .andImm k
  | .andImm32 k => if k = 0xffffffff then .mov32 else .andImm32 k
  | e => e

-- The x86-64 optimizer runs after shift legalization. For these rules
-- only the zero count can be rewritten.
def count : Target → BitVec 8 → Nat
  | .arm64, k => k.toNat
  | .x86, k => k.toNat % 64

def eval (t : Target) (x : BitVec 64) : Rhs → BitVec 64
  | .mov => x
  | .mov32 => (x.truncate 32).zeroExtend 64
  | .orImm k => x ||| k
  | .xorImm k => x ^^^ k
  | .xorImm32 k => (x.setWidth 32 ^^^ k).setWidth 64
  | .shrImm k => x >>> count t k
  | .shlImm k => x <<< count t k
  | .sarImm k => x.sshiftRight (count t k)
  | .addImm k => x + k.signExtend 64
  | .subImm k => x - k.signExtend 64
  | .andImm k => x &&& k
  | .andImm32 k => x &&& k.zeroExtend 64

theorem fold_sound (t : Target) (e : Rhs) (x : BitVec 64) :
    eval t x (fold t e) = eval t x e := by
  cases e <;> simp only [fold] <;> first | rfl | split
  all_goals first | rfl | simp_all [eval]
  case andImm.isTrue => exact BitVec.and_allOnes.symm
  case andImm32.isTrue =>
    change (x.setWidth 32).setWidth 64 = x &&& (BitVec.allOnes 32).setWidth 64
    ext i hi
    simp only [BitVec.getElem_setWidth, BitVec.getLsbD_setWidth, BitVec.getElem_and,
      BitVec.getLsbD_allOnes, BitVec.getLsbD_eq_getElem hi, Bool.and_comm]
  all_goals cases t <;> simp [count]

/-- A full-width move would leak bit 32 when the original result is zero. -/
theorem mov32_required (t : Target) :
    eval t 0x100000000 .mov ≠ eval t 0x100000000 (.andImm32 0xffffffff) := by
  cases t <;> decide

abbrev Reg := BitVec 32

inductive Inst (Other : Type)
  | assign (dst src : Reg) (e : Rhs)
  | other (op : Other)

structure Machine (PC Extra : Type) where
  pc : PC
  regs : Reg → BitVec 64
  extra : Extra

variable {PC Extra Event Other : Type}

def rewrite (t : Target) : Inst Other → Inst Other
  | .assign dst src e => .assign dst src (fold t e)
  | .other op => .other op

/-- The shared continuation handles every untouched instruction. It may
    branch, modify registers or memory, emit events or observe external inputs.
    These identities only write a destination register and advance the PC. -/
def step (t : Target) (next : PC → PC) (silent : Event)
    (other : Other → Machine PC Extra → Event × Machine PC Extra) :
    Inst Other → Machine PC Extra → Event × Machine PC Extra
  | .other op, s => other op s
  | .assign dst src e, s =>
    let result := eval t (s.regs src) e
    (silent, { s with pc := next s.pc, regs := fun r => if r = dst then result else s.regs r })

theorem identities_sound (t : Target) (next : PC → PC) (silent : Event)
    (other : Other → Machine PC Extra → Event × Machine PC Extra)
    (p : Program PC (Inst Other)) :
    run (step t next silent other) Machine.pc (p.map (rewrite t)) =
      run (step t next silent other) Machine.pc p := by
  apply program_sound
  intro i s
  cases i <;> simp [rewrite, step, fold_sound]

#print axioms identities_sound
#print axioms mov32_required
end Optimizer.Mir
