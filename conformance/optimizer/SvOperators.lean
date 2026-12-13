import SvValues

namespace Optimizer.SV
open Sir
variable {w c : Nat}

private theorem zero_iff (v : BitVec w) :
    v = 0 ↔ ∀ i : Fin w, v.getLsbD i.val = false := by
  constructor
  · intro h; simp [h]
  · intro h
    apply BitVec.eq_of_getLsbD_eq
    intro i hi
    simpa using h ⟨i, hi⟩

private theorem known_one (p m : Bool) :
    logic p m = .one ↔ (p && !m) = true := by cases p <;> cases m <;> decide

private theorem zero_bit (p m : Bool) :
    logic p m = .zero ↔ (p && !m) = false ∧ m = false := by
  cases p <;> cases m <;> decide

theorem truth_sound (x : Word c) :
    truth (decode x) =
      if x.payload &&& ~~~x.mask ≠ 0 then .yes
      else if x.mask = 0 then .no else .ambiguous := by
  have one : (∃ i, decode x i = .one) ↔ x.payload &&& ~~~x.mask ≠ 0 := by
    simp only [decode, known_one, ne_eq, zero_iff, BitVec.getLsbD_and, BitVec.getLsbD_not,
      decide_eq_true (Fin.isLt _), Bool.true_and, Classical.not_forall, Bool.not_eq_false]
  have zero : (∀ i, decode x i = .zero) ↔ x.payload &&& ~~~x.mask = 0 ∧ x.mask = 0 := by
    simp only [decode, zero_bit, zero_iff, BitVec.getLsbD_and, BitVec.getLsbD_not,
      decide_eq_true (Fin.isLt _), Bool.true_and, forall_and]
  unfold truth
  simp only [one, zero]
  by_cases h : x.payload &&& ~~~x.mask = 0 <;> simp only [h, ne_eq, not_false_eq_true, ↓reduceIte, true_and]

/-- Reference lowering for an integral conditional. An ambiguous selector
    needs a final Z-to-X normalization. Applying it on known selectors would
    corrupt a selected Z. This extra operation is not part of SIR Mux. -/
def lowerConditional (cond : Word c) (yes no : Word w) : Word w :=
  let out := mux cond yes no
  if cond.payload &&& ~~~cond.mask = 0 ∧ cond.mask ≠ 0 then
    ⟨out.payload ||| out.mask, out.mask⟩
  else out

def NoSharedZ (yes no : Word w) : Prop :=
  ∀ i, ¬ (decode yes i = .z ∧ decode no i = .z)

private theorem merged_bit (a b m n : Bool) :
    let d := (a ^^ b) || (m ^^ n)
    logic ((a || d) || (m || d)) (m || d) = merge (logic a m) (logic b n) ∧
    (logic (a || d) (m || d) = merge (logic a m) (logic b n) ↔
      ¬ (logic a m = .z ∧ logic b n = .z)) := by
  cases a <;> cases b <;> cases m <;> cases n <;> decide

theorem conditional_sound (cond : Word c) (yes no : Word w) :
    decode (lowerConditional cond yes no) = conditional (decode cond) (decode yes) (decode no) := by
  unfold conditional lowerConditional
  rw [truth_sound]
  by_cases known : cond.payload &&& ~~~cond.mask = 0
  · by_cases clear : cond.mask = 0
    · simp only [mux, known, ne_eq, not_true_eq_false, ↓reduceIte, true_and]; simp [clear]
    · funext i
      simp only [known, clear, mux, ne_eq, not_true_eq_false, not_false_eq_true, and_self, ↓reduceIte,
        decode, BitVec.getLsbD_or, BitVec.getLsbD_xor]
      exact (merged_bit _ _ _ _).1
  · simp only [mux, known, ne_eq, not_false_eq_true, false_and, ↓reduceIte] <;> simp

/-- Exact condition under which the unmodified SIR Mux implements Table 11-20. -/
theorem direct_mux_iff (cond : Word c) (yes no : Word w) :
    decode (mux cond yes no) = conditional (decode cond) (decode yes) (decode no) ↔
    (truth (decode cond) = .ambiguous → NoSharedZ yes no) := by
  unfold conditional
  rw [truth_sound]
  by_cases known : cond.payload &&& ~~~cond.mask = 0
  · by_cases clear : cond.mask = 0
    · simp only [mux, known, ne_eq, not_true_eq_false, ↓reduceIte]; simp [clear]
    · simp only [known, clear, mux, ne_eq, not_true_eq_false, ↓reduceIte,
        true_implies, funext_iff, decode, BitVec.getLsbD_or, BitVec.getLsbD_xor, NoSharedZ]
      exact forall_congr' fun _ => (merged_bit _ _ _ _).2
  · simp only [mux, known, ne_eq, not_false_eq_true, ↓reduceIte] <;> simp

-- X ? 2'bz0 : 2'bz1. The low bits definitely disagree. The high bit
-- distinguishes the table's XX from the SIR merge's ZX.
theorem shared_z_counterexample :
    let cond : Word 1 := ⟨1, 1⟩
    let a : Word 2 := ⟨0, 2⟩
    let b : Word 2 := ⟨1, 2⟩
    mux cond a b = ⟨1, 3⟩ ∧ lowerConditional cond a b = ⟨3, 3⟩ := by decide

/-- Connect the independent four-state XOR table to both the original
    slice tree and the guarded parity-mask replacement. -/
def fromParity : Parity.Bit → Logic
  | .zero => .zero
  | .one => .one
  | .x => .x
  | .z => .z

def tree : XorTree w → Parity.Tree w
  | .bit i => .slice i
  | .xor l r => .xor (tree l) (tree r)

private theorem xor_bit (a b : Parity.Bit) :
    fromParity (Parity.plus a b) = bitXor (fromParity a) (fromParity b) := by
  cases a <;> cases b <;> rfl

theorem xor_sound (x : Word w) (t : XorTree w) :
    fromParity (Parity.eval (source true x) (tree t)) = evalXor (decode x) t := by
  induction t with
  | bit i =>
    simp only [tree, Parity.eval, source, evalXor, decode]
    cases x.mask.getLsbD i.val <;> cases x.payload.getLsbD i.val <;> rfl
  | xor l r ih jh => rw [tree, Parity.eval, xor_bit, ih, jh, evalXor]

theorem parity_sound (x : Word w) (l r : XorTree w)
    (guard : Parity.known (source true x) w ∨
      Parity.weight (Parity.mask (tree (.xor l r))) w = Parity.leaves (tree (.xor l r))) :
    fromParity (Parity.reduce (source true x) (Parity.mask (tree (.xor l r))) w) =
      evalXor (decode x) (.xor l r) := by
  rw [← xor_sound, tree, Parity.xor_chain_sound _ _ _ guard]

/-- The corresponding unsigned, two-state expression. The intermediate
    register can be narrower than both the load and the result. -/
def shiftedMask (a : Extract.Shape) (mem : Nat → Bool) : Vec a.r :=
  let v : Vec a.n := fun i => ofBit (mem (a.base + i.val))
  let t := resize a.t false (shr v a.k)
  fun i => bitAnd (resize a.r false t i) (ofBit (decide (i.val < a.w)))

theorem field_sound (a : Extract.Shape) (mem : Nat → Bool)
    (bounds : a.k + a.w ≤ a.n) (kept : min a.w a.r ≤ a.t) (j : Fin a.r) :
    shiftedMask a mem j = ofBit (Extract.field a mem j) := by
  by_cases low : j.val < a.w
  · have h : j.val < a.t := by omega
    have inside : j.val + a.k < a.n := by omega
    have low' : j.val < min a.w a.r := by omega
    have addr : a.base + (j.val + a.k) = a.base + a.k + j.val := by omega
    simp [shiftedMask, shr, resize, low, h, show j.val < a.n by omega, inside, addr, Extract.field, low']
    cases mem (a.base + a.k + j.val) <;> rfl
  · have high : ¬ j.val < min a.w a.r := by omega
    have clear (v : Logic) : bitAnd v (ofBit false) = .zero := by cases v <;> rfl
    simp only [shiftedMask, low, decide_false, clear, Extract.field, if_neg high]
    rfl

#print axioms xor_sound
#print axioms parity_sound
#print axioms field_sound
#print axioms truth_sound
#print axioms conditional_sound
#print axioms direct_mux_iff
#print axioms shared_z_counterexample
end Optimizer.SV
