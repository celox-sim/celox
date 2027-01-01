import MirConstants
import MirImmediate
import MirUnsigned
import MirUpperWalk

/- The low-mask rewrite may emit a full 64-bit move even for an AND32.
   It therefore needs both the mask shape and the unsigned source bound. -/
namespace Optimizer.Mir.Arithmetic.Masks
open MirDce Flow Unsigned

def word (b : Nat) : Word := BitVec.ofNat 64 (cap b)

theorem words {x : Word} {b : Nat} (le : x.toNat ≤ b) : x ≤ word b := by
  have lt : cap b < 2^64 := by unfold cap top limit; omega
  rw [BitVec.le_def, word, BitVec.toNat_ofNat, Nat.mod_eq_of_lt lt]
  exact capped le

def rewrite (u : Info Nat) : Rule
  | .immediate mode x (.andImm k) =>
    if Projected.removeMask false (word (u x)) k then .immediate mode x .mov
    else .immediate mode x (.andImm k)
  | .immediate mode x (.andImm32 k) =>
    if Projected.removeMask true (word (u x)) (k.setWidth 64) then .immediate mode x .mov
    else .immediate mode x (.andImm32 k)
  | e => e

theorem correct (u : Info Nat) : Correct (facts u) (rewrite u) := by
  constructor
  · intro e
    cases e with
    | immediate mode x rhs =>
      cases rhs <;> simp only [rewrite] <;> first | exact List.Subset.refl _ | split
      all_goals exact List.Subset.refl _
    | _ => exact List.Subset.refl _
  · intro e r a
    cases e with
    | immediate mode x rhs =>
      have fits := words (b := u x) (x := r x) (a x List.mem_cons_self)
      cases rhs <;> simp only [rewrite] <;> first | rfl | split
      all_goals first | rfl | (rename_i used; exact (mask_ok _ used fits).symm)
    | _ => rfl

def optimize {E : Type} (rounds : Nat) (p : Program E) :=
  change (rewrite ((analysis E .arm64).analyze p rounds)) p

theorem all_inputs {E : Type} {g : Graph} {p : Program E} (h : SSA g (source p))
    {c : Control E} (ctrl : Realizes g (source p) c) (rounds : Nat) :
    let q := optimize rounds p
    SSA g (source q) ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) :=
  ⟨ssa (correct _).inputs h,
    fun _ entry => Arithmetic.sound h ctrl (valid _ h rounds) (correct _) entry⟩

theorem both_checks :
    (0b0101#64 &&& 0b0010#64) ≠ 0b0010#64 ∧
    Mir.eval .arm64 0x100000001 (.andImm32 0xffffffff) ≠ (0x100000001#64) := by decide

#print axioms words
#print axioms correct
#print axioms all_inputs
#print axioms both_checks
end Optimizer.Mir.Arithmetic.Masks

/- x86 fold_proven_comparisons. The RHS must be a literal definition or
   a positive signed immediate. Only an unsigned strict comparison can
   take this shortcut. -/
namespace Optimizer.Mir.Arithmetic.Less
open MirDce Flow
variable {E : Type} {p : Program E} {g : Graph} {c : Control E}

def rewrite (known : Constants.Table) (bounds : Info Nat) : Rule
  | .cmpSelect .ltU x z y n =>
    if (known z).any (fun v => v.toNat > 0 && Projected.below false (bounds x) v.toNat)
    then .immediate .x86 y .mov else .cmpSelect .ltU x z y n
  | .cmpImmSelect .ltU x k y n =>
    if k.toInt > 0 && Projected.below true (bounds x) (k.signExtend 64).toNat
    then .immediate .x86 y .mov else .cmpImmSelect .ltU x k y n
  | e => e

def facts (known : Constants.Table) (bounds : Info Nat) : Facts :=
  fun d w => Constants.facts known d w ∧ Unsigned.facts bounds d w

theorem invariant (h : SSA g (source p)) :
    Invariant g p (facts (Constants.seeds .x86 p) (Upper.proven p)) := by
  have exact := Constants.seed_facts .x86 h
  have upper := Upper.valid h (Upper.comparisons (Constants.seeds .x86 p))
  constructor
  · intro d live w; exact ⟨exact.inputs d live w, upper.inputs d live w⟩
  · intro i m d dst e snap r args
    exact ⟨exact.inst i m d dst e snap r (fun x a => (args x a).1),
      upper.inst i m d dst e snap r (fun x a => (args x a).2)⟩

theorem correct (known : Constants.Table) (bounds : Info Nat) :
    Correct (facts known bounds) (rewrite known bounds) := by
  constructor
  · intro e
    unfold rewrite
    split
    · split <;> simp [Expr.inputs]
    · split <;> simp [Expr.inputs]
    · exact List.Subset.refl _
  · intro e r args
    unfold rewrite
    split
    · rename_i x z y n
      split
      · rename_i hit
        obtain ⟨v, found, active⟩ := (Option.any_eq_true _ _).mp hit
        have lt := (Bool.and_eq_true_iff.mp active).2
        rw [Projected.below_eq] at lt
        have bound : (r x).toNat ≤ bounds x := (args x List.mem_cons_self).2
        have eq := (args z (by simp [Expr.inputs])).1 v found
        have yes : (r x).toNat < (r z).toNat := eq.symm ▸ Nat.lt_of_le_of_lt bound (of_decide_eq_true lt)
        simp [Expr.value, Mir.eval, test, yes]
      · rfl
    · rename_i x k y n
      split
      · rename_i hit
        have lt := (Bool.and_eq_true_iff.mp hit).2
        rw [Projected.below_eq] at lt
        have bound : (r x).toNat ≤ bounds x := (args x List.mem_cons_self).2
        have yes := Nat.lt_of_le_of_lt bound (of_decide_eq_true lt)
        simp [Expr.value, Mir.eval, test, yes]
      · rfl
    · rfl

def optimize (p : Program E) :=
  change (rewrite (Constants.seeds .x86 p) (Upper.proven p)) p

theorem all_inputs (h : SSA g (source p)) (ctrl : Realizes g (source p) c) :
    let q := optimize p
    SSA g (source q) ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) :=
  ⟨ssa (correct _ _).inputs h,
    fun _ entry => Arithmetic.sound h ctrl (invariant h) (correct _ _) entry⟩

#print axioms invariant
#print axioms correct
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Less

namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow
variable {E : Type} {p : Program E} {g : Graph} {s : Scope}
  {xs : List (Inst E)} {f : Rule} {facts : Facts}

theorem Rewrites.defined (sub : Rewrites p facts f) (h : SSA g (source p))
    (deps : Ready p s) (mem : xs ⊆ p.flatten) (ok : Defined s (xs.map Inst.op)) :
    Defined s (edit f xs) := by
  induction xs generalizing s with
  | nil => trivial
  | cons i xs ih =>
    have args := ok.1
    have used : ∀ x ∈ ordinary (applyRule f i).op, s x := by
      cases i with
      | «calc» d e =>
        simp only [applyRule, calc_args] at args ⊢
        exact sub.inputs e _ deps args
      | _ => exact args
    have eq : add s (applyRule f i).op = add s i.op := by funext r; simp only [add, changed_dst]
    have next := ih (deps.extend h (mem List.mem_cons_self) ok.1)
      (fun _ hi => mem (List.mem_cons_of_mem _ hi)) ok.2
    refine ⟨used, ?_⟩
    change Defined (add s (applyRule f i).op) (edit f xs)
    rw [eq]
    exact next

theorem Rewrites.ssa (sub : Rewrites p facts f) (h : SSA g (source p)) :
    SSA g (source (change f p)) := by
  apply (edits _ _).ssa h
  intro b
  rw [block_edit]
  apply sub.defined h (ready h b) global
  rw [← block_eq]
  exact h.uses b

#print axioms Rewrites.defined
#print axioms Rewrites.ssa
end Optimizer.Mir.Arithmetic

/- x86 fold_boolean_normalizations. Nonzero tests of proven flags become
   copies. A single-use comparison tested for zero is evaluated again at
   its consumer using the inverse comparison. All lookups use the input. -/
namespace Optimizer.Mir.Arithmetic.Normalize
open MirDce Flow Unsigned

variable {E : Type} {p : Program E} {g : Graph} {c : Control E}
  {d : Reg} {e z : Expr} {r : File} {s : Scope}

def lookup (d : Reg) : List (Inst E) → Option Expr
  | [] => none
  | .calc k x :: xs => if d = k then some x else lookup d xs
  | _ :: xs => lookup d xs

theorem found {xs : List (Inst E)} (h : lookup d xs = some e) : Inst.calc d e ∈ xs := by
  induction xs with
  | nil => contradiction
  | cons i xs ih =>
    cases i with
    | «calc» k x =>
      rw [lookup] at h
      split at h
      · subst k; cases h; exact List.mem_cons_self
      · exact List.mem_cons_of_mem _ (ih h)
    | _ => exact List.mem_cons_of_mem _ (ih h)

def remat (p : Program E) (x : Reg) :=
  if Projected.invertUse ((MirDce.used (source p)).count x)
  then (lookup x p.flatten).bind Projected.invert else none

theorem inverse (h : Projected.invert e = some z) (r : File) :
    z.inputs = e.inputs ∧ z.value r = flag (test .eq (e.value r) 0) := by
  cases e with
  | cmp k x y =>
    cases h
    refine ⟨rfl, ?_⟩
    rw [Expr.value, Expr.value, Projected.inverted_eq]
    cases test k (r x) (r y) <;> rfl
  | cmpImm k x v =>
    cases h
    refine ⟨rfl, ?_⟩
    rw [Expr.value, Expr.value, Projected.inverted_eq]
    cases test k (r x) (v.signExtend 64) <;> rfl
  | _ => contradiction

theorem prior (h : remat p d = some z) :
    ∃ e, Inst.calc d e ∈ p.flatten ∧ Projected.invert e = some z := by
  unfold remat at h
  split at h
  · obtain ⟨e, eq, right⟩ := Option.bind_eq_some_iff.mp h
    exact ⟨_, found eq, right⟩
  · contradiction

def rewrite (p : Program E) (u : Info Nat) : Rule
  | .cmpImm .ne x k =>
    if k == 0 && Projected.normalize true (u x)
    then .immediate .x86 x .mov else .cmpImm .ne x k
  | .cmp .ne x y =>
    if u y == 0 && Projected.normalize false (u x)
    then .immediate .x86 x .mov else .cmp .ne x y
  | .cmpImm .eq x k =>
    if k = 0 then (remat p x).getD (.cmpImm .eq x k) else .cmpImm .eq x k
  | x => x

theorem flag_copy (v : Word) (le : v.toNat ≤ 1) : v = flag (test .ne v 0) := by
  have range : v = 0 ∨ v = 1 := by
    rcases Nat.eq_zero_or_pos v.toNat with empty | pos
    · exact .inl (BitVec.eq_of_toNat_eq empty)
    · exact .inr (BitVec.eq_of_toNat_eq (show v.toNat = 1 by omega))
  rcases range with rfl | rfl <;> decide

theorem correct (p : Program E) (u : Info Nat) : Rewrites p (facts u) (rewrite p u) := by
  constructor
  · intro e s ready args
    unfold rewrite
    split
    · split <;> exact args
    · split
      · intro d m; simp [Expr.inputs] at m; subst d; exact args _ List.mem_cons_self
      · exact args
    · rename_i x k
      split
      · cases hit : remat p x with
        | none => exact args
        | some z =>
          obtain ⟨orig, mem, eq⟩ := prior hit
          have deps := ready _ (args x List.mem_cons_self) orig mem
          rw [← (inverse eq (fun _ => 0)).1] at deps
          exact deps
      · exact args
    · exact args
  · intro e s r args haveFacts actual
    have one (x : Reg) (active : s x) (b : Bool) (h : Projected.normalize b (u x)) :
        r x = flag (test .ne (r x) 0) := by
      rw [Projected.normalize_eq] at h
      exact flag_copy _ (Nat.le_trans (haveFacts x active) (of_decide_eq_true h))
    unfold rewrite
    split
    · rename_i x k
      split
      · rename_i h
        obtain ⟨zero, hit⟩ := Bool.and_eq_true_iff.mp h
        rw [beq_iff_eq.mp zero]
        exact one x (args _ List.mem_cons_self) true hit
      · rfl
    · rename_i x y
      split
      · rename_i h
        obtain ⟨zero, hit⟩ := Bool.and_eq_true_iff.mp h
        have bound : (r y).toNat ≤ u y :=
          haveFacts y (args _ (List.mem_cons_of_mem _ List.mem_cons_self))
        rw [beq_iff_eq.mp zero] at bound
        have empty : r y = 0 := BitVec.eq_of_toNat_eq (Nat.eq_zero_of_le_zero bound)
        rw [Expr.value, Expr.value, empty]
        exact one x (args _ List.mem_cons_self) false hit
      · rfl
    · rename_i x k
      split
      · subst k
        cases hit : remat p x with
        | none => rfl
        | some z =>
          obtain ⟨orig, mem, eq⟩ := prior hit
          change z.value r = flag (test .eq (r x) 0)
          rw [actual x (args _ List.mem_cons_self) _ mem]
          exact (inverse eq r).2
      · rfl
    · rfl

def optimize (p : Program E) :=
  change (rewrite p (Upper.analyze p Upper.booleans)) p

theorem all_inputs (h : SSA g (source p)) (ctrl : Realizes g (source p) c) :
    let q := optimize p
    SSA g (source q) ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) :=
  ⟨(correct _ _).ssa h,
    fun _ entry => Rewrites.sound h ctrl (Upper.valid h Upper.booleans) (correct _ _) entry⟩

#print axioms found
#print axioms inverse
#print axioms prior
#print axioms flag_copy
#print axioms correct
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Normalize
