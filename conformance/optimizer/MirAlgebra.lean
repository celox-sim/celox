import MirCse
import MirNativeAddress
import MirNativePass
import MirUpperWalk

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

open Aliases (collapse resolve collapse_ok resolve_ok)
variable {xs : Input E} {ins : Flow.Scope}

abbrev arithmetic (xs : Input E) := Typed.lower (lower xs)

def aliases (xs : Input E) :=
  Copies.table .x86 (Arithmetic.Upper.bounds (arithmetic xs)) (project xs)

def compressed (xs : Input E) :=
  collapse (definitions (Branch.source (project xs))) (aliases xs)

def root (xs : Input E) (d : Reg) := (compressed xs d).getD d
def retained (xs : Input E) (d : Reg) := (compressed xs d).isNone

def copy (xs : Input E) := prune (root xs) (retained xs) xs

theorem program_copy (xs : Input E) :
    program (Edit.graph (retained xs) (root xs) (graph xs)) =
      Copies.run .x86 (definitions (Branch.source (project xs)))
        (Arithmetic.Upper.bounds (arithmetic xs)) (project xs) := by
  rw [Edit.program_eq,← source_eq]
  have eq : (Edit.keep (retained xs) : Op (Frame E) → _) =
      Flow.retain (compressed xs) := by funext i; cases i <;> rfl
  simp only [Copies.run,Flow.x86,Flow.propagate,Flow.sweep,
    Flow.renamed,List.map_map,Function.comp_def]
  unfold Edit.row
  rw [eq]
  rfl

theorem paths (ok : Valid xs ins) :
    Edit.Routes (retained xs) (root xs) (graph xs) ins := by
  have ready := (Typed.valid ok).ssa
  have tracks := Copies.tracks .x86 (Arithmetic.Upper.bounds (arithmetic xs))
    (p := project xs) ready
  have via := resolve_ok tracks.covered (tracks.forest ready)
  intro i y _ _ r _ old
  rw [program_copy,Copies.run,
    Flow.x86_eq _ tracks.covered via,root,compressed,aliases,(collapse_ok tracks.covered via r).2]
  rw [← source_eq] at old
  exact Flow.linked_outgoing ready tracks via i r old

theorem copy_ok (ok : Valid xs ins) :
    Valid (copy xs) ins ∧ Equivalent xs (copy xs) := by
  have valid := Typed.valid ok
  obtain ⟨ssa,tr⟩ := Arithmetic.Upper.copy_correct (p := arithmetic xs) valid.ssa valid.ctrl.realizes
  have shape := Edit.shape (retained xs) (root xs) (graph xs)
  change Legal (graph (copy xs)) ins ∧ ∀ e r,
    Sir.Trace.observe (Named.run (graph (copy xs))) (start (graph (copy xs)) e r) =
    Sir.Trace.observe (Named.run (graph xs)) (start (graph xs) e r)
  rw [copy,graph_eq]
  refine ⟨Edit.legal _ _ ok ?_ (paths ok), shape.all_inputs ?_⟩
  · rw [program_copy]; exact ssa
  · intro e r m
    rw [program_copy,← source_eq]
    exact tr _ (start_entry _ _ e r) r m

#print axioms program_copy
#print axioms paths
#print axioms copy_ok
end Optimizer.Mir.Native

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

theorem count64 (pow : power k.toNat) (nz : k ≠ 0) :
    Mir.count .x86 (k.ctz.setWidth 8) = (k.ctz.setWidth 8).toNat := by
  apply Nat.mod_eq_of_lt
  apply Classical.byContradiction
  intro bad
  have zero : BitVec.twoPow 64 (k.ctz.setWidth 8).toNat = 0 := by
    ext i hi
    rw [← BitVec.getLsbD_eq_getElem hi,BitVec.getLsbD_twoPow]
    rw [decide_eq_false bad]; simp
  exact nz ((shift_count pow nz).symm.trans zero)

theorem product (a b : Reg) {e : Expr} (ok : stores (u b) (r b)) (eq : e.value r = r a * r b) :
    (algProduct (u b) a e).value r = r a * r b := by
  unfold algProduct
  split
  next v hv =>
    rw [ok _ hv] at eq ⊢
    split
    · next h => simp [Expr.value,h]
    next nz =>
      split
      · next h => simp [Expr.value,Mir.eval,h]
      · split
        · next pow =>
          rw [Expr.value,Mir.eval,count64 pow nz,BitVec.shiftLeft_eq_mul_twoPow,shift_count pow nz]
        · exact eq
  next => exact eq

theorem product_args (a : Reg) (c : Option Word) (e : Expr) :
    (algProduct c a e).inputs ⊆ a :: e.inputs := by
  unfold algProduct
  split <;> repeat' split
  all_goals first | exact List.subset_cons_of_subset _ (List.Subset.refl _) | simp [Expr.inputs]

theorem narrow {v : BitVec 32} (ok : stores (u x) (r x))
    (h : (u x).map (BitVec.setWidth 32) = some v) :
    (r x).setWidth 32 = v := by
  obtain ⟨c,hc,rfl⟩ := Option.map_eq_some_iff.mp h
  rw [ok _ hc]

#print axioms count64
#print axioms product
#print axioms product_args
#print axioms narrow
end Optimizer.Mir.Arithmetic.Algebra

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

variable {sub : Reg → Reg → Bool}

theorem args (u : Table) (sub : Reg → Reg → Bool) (op : Binary) (x y : Reg) :
    (algBinary u sub x y op).inputs ⊆ [x,y] := by
  cases op
  case' wide a => cases a
  case' narrow a => cases a
  all_goals simp only [algBinary]
  all_goals repeat' split
  all_goals
    first
    | exact (product_args ..).trans (List.cons_subset.mpr ⟨List.mem_cons_self,
        (product_args ..).trans (List.cons_subset.mpr ⟨by simp,List.Subset.refl _⟩)⟩)
    | simp [Expr.inputs]

theorem binary_value (left : stores (u x) (r x)) (right : stores (u y) (r y))
    (xy : sub x y → r x ||| r y = r y) (yx : sub y x → r x ||| r y = r x) :
    (algBinary u sub x y op).value r = binary op (r x) (r y) := by
  have low {a b : Word} (e : a ||| b = b) : a.setWidth 32 ||| b.setWidth 32 = b.setWidth 32 :=
    by rw [← BitVec.setWidth_or, e]
  have low' {a b : Word} (e : a ||| b = a) : a.setWidth 32 ||| b.setWidth 32 = a.setWidth 32 :=
    by rw [← BitVec.setWidth_or, e]
  cases op
  case' wide a => cases a
  case' narrow a => cases a
  all_goals simp only [algBinary]
  all_goals repeat' split
  all_goals
    first
    | rfl
    | apply product x y right
      rw [BitVec.mul_comm]
      apply product y x left
      rw [BitVec.mul_comm]
      rfl
    | rename_i h
      simp only [Expr.value,Mir.eval,binary,operate,BitVec.zeroExtend,BitVec.truncate]
      first
      | subst y
      | rw [left _ h]
      | rw [right _ h]
      | rw [narrow left h]
      | rw [narrow right h]
      | rw [xy h]
      | rw [yx h]
      | rw [low (xy h)]
      | rw [low' (yx h)]
      all_goals try solve | rfl | simp
      all_goals
        try apply congrArg (BitVec.setWidth 64 (w := 32))
        first | exact BitVec.and_allOnes.symm | (rw [BitVec.and_comm]; exact BitVec.and_allOnes.symm)

#print axioms args
#print axioms binary_value
end Optimizer.Mir.Arithmetic.Algebra

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

theorem combine (a b : AndMask) : (a.combine b).value = a.value &&& b.value := by
  cases a <;> cases b <;> first | rfl | ext i hi
  all_goals simp only [AndMask.combine,AndMask.value,BitVec.getElem_setWidth,
    BitVec.getElem_and,BitVec.getLsbD_and,BitVec.getLsbD_setWidth,BitVec.getLsbD_eq_getElem hi]
  all_goals by_cases lt : i < 32
  all_goals first | (simp [lt]; done) | simp [lt,BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt lt)]

theorem trunc (v : Word) :
    (v.setWidth 32).setWidth 64 = v &&& (0xffffffff : BitVec 32).setWidth 64 := by
  exact fold_sound .x86 (.andImm32 0xffffffff) v

theorem joined (a : AndMask) (x : Reg) :
    (algJoined x a).inputs ⊆ [x] ∧ ∀ r, (algJoined x a).value r = r x &&& a.value := by
  cases a <;> simp only [algJoined]
  all_goals repeat' split
  all_goals first
    | exact ⟨List.Subset.refl _,fun _ => rfl⟩
    | subst_vars; exact ⟨List.Subset.refl _,fun _ => trunc _⟩
    | subst_vars; exact ⟨List.Subset.refl _,fun _ => BitVec.and_allOnes.symm⟩
    | subst_vars; simp [Expr.inputs,Expr.value,AndMask.value]

theorem restored (v k : Word) (h : v ||| k = 0xffffffffffffffff) (a : Word) :
    (a &&& v) ||| k = a ||| k := by
  ext i hi
  have joined := congrArg (fun y : Word => y[i]) h
  change (v ||| k)[i] = (BitVec.allOnes 64)[i] at joined
  rw [BitVec.getElem_allOnes] at joined
  simp only [BitVec.getElem_or,BitVec.getElem_and] at joined ⊢
  grind

theorem stored (n : Nat) (v : Word) (ok : v &&& (BitVec.allOnes 64 >>> (64-n)) =
    BitVec.allOnes 64 >>> (64-n)) (w : Word) :
    (w &&& v).setWidth n = w.setWidth n := by
  ext i hi
  by_cases h : i < 64
  · have inRange : 64 - n + i < 64 := by omega
    have bit := congrArg (fun a : Word => a.getLsbD i) ok
    simp only [BitVec.getLsbD_and,BitVec.getLsbD_ushiftRight,BitVec.getLsbD_allOnes,inRange,
      decide_true,Bool.and_true] at bit
    simp only [BitVec.getElem_setWidth,BitVec.getLsbD_and,bit,Bool.and_true]
  · simp [BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt h)]

#print axioms combine
#print axioms trunc
#print axioms joined
#print axioms restored
#print axioms stored
end Optimizer.Mir.Arithmetic.Algebra

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

def mask : Expr → Option (Reg × AndMask)
  | .immediate .x86 x (.andImm k) => some (x,.wide k)
  | .immediate .x86 x (.andImm32 k) => some (x,.small k)
  | _ => none

def old (p : Program E) (x : Reg) := (Normalize.lookup x p.flatten).bind mask

theorem mask_value {a : AndMask} {e : Expr} (eq : mask e = some (x,a)) :
    e.inputs = [x] ∧ ∀ r, e.value r = r x &&& a.value := by
  unfold mask at eq
  split at eq <;> first | contradiction | cases eq; exact ⟨rfl,fun _ => rfl⟩

theorem prior (valid : Actual p s r) (m : s x) {a : Reg} {k : AndMask}
    (h : old p x = some (a,k)) : r x = r a &&& k.value := by
  obtain ⟨e,lookup,eq⟩ := Option.bind_eq_some_iff.mp h
  exact (valid _ m _ (Normalize.found lookup)).trans ((mask_value eq).2 r)

theorem operand (deps : Ready p s) (m : s x) (a : Reg) (k : AndMask)
    (h : old p x = some (a,k)) : s a := by
  obtain ⟨e,lookup,eq⟩ := Option.bind_eq_some_iff.mp h
  exact deps x m e (Normalize.found lookup) a (by rw [(mask_value eq).1]; exact List.mem_cons_self)

def subsetOf (p : Program E) (x y : Reg) : Bool :=
  match Normalize.lookup x p.flatten with
  | some (.binary (.wide .and) a b) | some (.binary (.narrow .and) a b) => a == y || b == y
  | some e => (mask e).any (fun z => z.1 == y)
  | none => false

theorem or_left (x y : Word) : (x &&& y) ||| x = x := by ext; simp; grind

theorem or_low (x y : Word) :
    ((x.setWidth 32 &&& y.setWidth 32).setWidth 64) ||| x = x := by
  rw [BitVec.setWidth_and,trunc,BitVec.and_assoc]
  exact or_left ..

theorem subset (valid : Actual p s r) (m : s x) (h : subsetOf p x y) :
    r x ||| r y = r y := by
  unfold subsetOf at h
  split at h
  · rename_i a b hit
    rw [valid _ m _ (Normalize.found hit),Expr.value,binary,operate]
    rcases Bool.or_eq_true_iff.mp h with left | right
    · rw [beq_iff_eq.mp left,or_left]
    · rw [BitVec.and_comm,beq_iff_eq.mp right,or_left]
  · rename_i a b hit
    rw [valid _ m _ (Normalize.found hit),Expr.value,binary,operate]
    rcases Bool.or_eq_true_iff.mp h with left | right
    · rw [beq_iff_eq.mp left,or_low]
    · rw [BitVec.and_comm,beq_iff_eq.mp right,or_low]
  · rename_i e _ _ hit
    cases eq : mask e with
    | none => rw [eq] at h; contradiction
    | some z =>
      obtain ⟨a,k⟩ := z
      rw [eq] at h
      rw [valid _ m _ (Normalize.found hit),(mask_value eq).2,show a = y from beq_iff_eq.mp h,or_left]
  · contradiction

#print axioms mask_value
#print axioms prior
#print axioms operand
#print axioms or_left
#print axioms or_low
#print axioms subset
end Optimizer.Mir.Arithmetic.Algebra

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

theorem chain_uses (deps : Ready p s) (m : s x) (a : AndMask) :
    ∀ y ∈ (algAnd x (old p x) a).inputs, s y := by
  have direct {y : Reg} (k : AndMask) (h : old p x = some (y,k)) :
      ∀ z ∈ (algJoined y (k.combine a)).inputs, s z := by
    intro z hz
    have mem := (joined _ _).1 hz
    rw [List.mem_singleton] at mem
    exact mem.symm ▸ operand deps m _ _ h
  cases a <;> simp only [algAnd.eq_def]
  all_goals repeat' split
  all_goals first
    | exact direct _ (by assumption) | simp [Expr.inputs,m]

theorem chain (valid : Actual p s r) (m : s x) (a : AndMask) :
    (algAnd x (old p x) a).value r = r x &&& a.value := by
  cases a <;> simp only [algAnd.eq_def]
  all_goals repeat' split
  all_goals first
    | rfl
    | subst_vars; exact trunc _
    | subst_vars; exact BitVec.and_allOnes.symm
    | rename_i h; rw [(joined ..).2,combine,prior valid m h,BitVec.and_assoc]
    | subst_vars; simp [Expr.value,AndMask.value]

theorem restore_uses (deps : Ready p s) (m : s x) :
    ∀ y ∈ (algOr x (old p x) k).inputs, s y := by
  unfold algOr
  repeat' split
  all_goals first
    | simp [Expr.inputs,m]; done
    | rename_i a v h _; simp [Expr.inputs,operand deps m _ _ h]

theorem restore (valid : Actual p s r) (m : s x) :
    (algOr x (old p x) k).value r = r x ||| k := by
  unfold algOr
  repeat' split
  all_goals first
    | rfl | subst_vars; simp [Expr.value,Mir.eval]; done
    | rename_i a v h hv; rw [prior valid m h]; exact (restored _ _ hv _).symm

theorem store_uses (deps : Ready p s) (m : s x) (n : Nat) :
    s (algStore x (old p x) n) := by
  unfold algStore
  dsimp only
  split
  · rename_i a v h
    split
    · exact operand deps m _ _ h
    · exact m
  · exact m

theorem store (valid : Actual p s r) (m : s x) (n : Nat) :
    (r (algStore x (old p x) n)).setWidth n = (r x).setWidth n := by
  unfold algStore
  dsimp only
  split
  · rename_i a v h
    split
    · rename_i hv
      rw [prior valid m h,stored n _ hv]
    · rfl
  · rfl

#print axioms chain_uses
#print axioms chain
#print axioms restore_uses
#print axioms restore
#print axioms store_uses
#print axioms store
end Optimizer.Mir.Arithmetic.Algebra

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

def imm (p : Program E) (u : Table) (x : Reg) : Rhs → Expr
  | .andImm imm => algAnd x (old p x) (.wide imm)
  | .andImm32 imm => algAnd x (old p x) (.small imm)
  | .orImm imm => algOr x (old p x) imm
  | .mov => algMove x (u x)
  | imm => .immediate .x86 x (x86Rules imm)

theorem short_mask (v : Word) (h : v.toNat ≤ 4294967295) :
    (v.setWidth 32).setWidth 64 = v := by
  apply BitVec.eq_of_toNat_eq
  rw [BitVec.toNat_setWidth_of_le (by decide : 32 ≤ 64), BitVec.toNat_setWidth,
    Nat.mod_eq_of_lt (by omega)]

theorem joined_or (a k l : Word) :
    ((a &&& k).setWidth 32 ||| (a &&& l).setWidth 32).setWidth 64 =
      a &&& (k.setWidth 32 ||| l.setWidth 32).setWidth 64 := by
  rw [BitVec.setWidth_and,BitVec.setWidth_and,← BitVec.and_or_distrib_left,BitVec.setWidth_and]
  generalize k.setWidth 32 ||| l.setWidth 32 = v
  ext i hi
  by_cases small : i < 32
  · simp [BitVec.getElem_setWidth,small,BitVec.getLsbD_eq_getElem hi]
  · simp [BitVec.getElem_setWidth,BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt small)]

theorem merge_inputs (deps : Ready p s) (l : s x) {y : Reg} {e : Expr}
    (ok : ∀ a ∈ e.inputs, s a) (op : Binary) :
    ∀ a ∈ (algMerge xAndFits op x y (old p x) (old p y) e).inputs, s a := by
  unfold algMerge
  split
  · split
    · rename_i a k b v ha hb
      have src := operand deps l a k ha
      split
      · split
        · rw [alg_masks]
          dsimp only
          repeat' split
          all_goals first | exact ok | simpa [Expr.inputs] using src
        · rw [alg_masks32]
          dsimp only
          split <;> simpa [Expr.inputs] using src
        · exact ok
      · exact ok
    · exact ok
  · exact ok

theorem merge_value (valid : Actual p s r) (l : s x) (q : s y) (op : Binary) (e : Expr) :
    (algMerge xAndFits op x y (old p x) (old p y) e).value r = e.value r := by
  unfold algMerge
  split
  · subst e
    split
    · rename_i a k b v ha hb
      have left := prior valid l ha
      have right := prior valid q hb
      split
      · subst b
        split
        · rw [alg_masks]
          dsimp only
          change _ = (r x ||| r y)
          rw [left,right,← BitVec.and_or_distrib_left]
          split
          · rename_i full
            rw [full]; exact BitVec.and_allOnes.symm
          · split
            · rename_i fit
              exact congrArg (r a &&& ·) (short_mask _ fit)
            · split
              · rfl
              · change r x ||| r y = _
                rw [left,right,BitVec.and_or_distrib_left]
        · rw [alg_masks32]
          dsimp only
          change _ = ((r x).setWidth 32 ||| (r y).setWidth 32).setWidth 64
          rw [left,right,joined_or]
          split
          · rename_i full
            rw [full]; exact trunc _
          · rfl
        · rfl
      · rfl
    · rfl
  · rfl

def simplify (p : Program E) (u : Table) : Rule
  | .binary op x y => algMerge xAndFits op x y (old p x) (old p y) (algBinary u (subsetOf p) x y op)
  | .immediate .x86 x v => imm p u x v
  | .select c y n => algSelect c y n (u c)
  | .unary inv x => algUnary inv x (u x) (Normalize.lookup x p.flatten)
  | e => e

theorem uses (deps : Ready p s) (u : Table) {e : Expr} (h : ∀ a ∈ e.inputs, s a) :
    ∀ a ∈ (simplify p u e).inputs, s a := by
  cases e with
  | binary op x y =>
    exact merge_inputs deps (h x List.mem_cons_self)
      (fun a m => h a (args u _ op x y m)) op
  | immediate t x op =>
    cases t with
    | arm64 => exact h
    | x86 =>
      have xOk := h x List.mem_cons_self
      cases op with
      | andImm k => exact chain_uses deps xOk (.wide k)
      | andImm32 k => exact chain_uses deps xOk (.small k)
      | orImm k => exact restore_uses (k := k) deps xOk
      | mov =>
        change ∀ a ∈ (algMove x (u x)).inputs, s a
        cases a : u x <;> simp [algMove,Expr.inputs,xOk]
      | _ => exact h
  | select c y n =>
    simp [Expr.inputs] at h
    rw [simplify]
    unfold algSelect; repeat' split
    all_goals simp [Expr.inputs,h]
  | unary inv x =>
    have ok := h x List.mem_cons_self
    rw [simplify,algUnary.eq_def]
    split
    · split
      · rename_i a eq
        have src := deps x ok _ (Normalize.found eq) a List.mem_cons_self
        simpa [Expr.inputs] using src
      · exact h
    · simp [Expr.inputs]
  | _ => exact h

theorem value (valid : Actual p s r) (h : Have (facts u) s r) {e : Expr}
    (live : ∀ a ∈ e.inputs, s a) :
    (simplify p u e).value r = e.value r := by
  cases e with
  | binary op x y =>
    have l := live x List.mem_cons_self
    have q := live y (List.mem_cons_of_mem _ List.mem_cons_self)
    rw [simplify,merge_value valid l q]
    exact binary_value (op := op) (sub := subsetOf p) (h x l) (h y q) (subset valid l)
      (fun m => (BitVec.or_comm ..).trans (subset valid q m))
  | immediate t x op =>
    cases t with
    | arm64 => rfl
    | x86 =>
      have m := live x List.mem_cons_self
      cases op with
      | andImm k => exact chain valid m (.wide k)
      | andImm32 k => exact chain valid m (.small k)
      | orImm k => exact restore (k := k) valid m
      | mov =>
        change (algMove x (u x)).value r = r x
        unfold algMove
        split
        · rfl
        · rename_i v hv; exact (h _ m v hv).symm
      | _ =>
        simp only [simplify]
        unfold imm
        simp only [x86_eq,Expr.value]
        exact fold_sound ..
  | select c y n =>
    rw [simplify,algSelect.eq_def]
    split
    · rfl
    · rename_i k hk
      conv => rhs; simp only [Expr.value,h _ (live c List.mem_cons_self) k hk,bne_iff_ne]
      split <;> rfl
  | unary inv x =>
    rw [simplify,algUnary.eq_def]
    split
    · split
      · rename_i a eq
        have src : r x = ~~~(r a) := valid _ (live x List.mem_cons_self) _ (Normalize.found eq)
        change r a = ~~~(r x)
        rw [src, BitVec.not_not]
      · rfl
    · rename_i k hk; rw [Expr.value,Expr.value,h _ (live x List.mem_cons_self) k hk]
  | _ => rfl

#print axioms short_mask
#print axioms joined_or
#print axioms merge_inputs
#print axioms merge_value
#print axioms uses
#print axioms value
end Optimizer.Mir.Arithmetic.Algebra

namespace Optimizer.Mir.Arithmetic.Algebra
open MirDce Constants Flow Projected
variable {E : Type} {p : Program E} {s : Scope} {u : Table} {r : File}
  {x y z : Reg} {k : Word} {op : Binary}

def original (p : Program E) := facts (seeds .x86 p)

/-- The running table refers to earlier results of this very scan.
    It is valid in the original program at every use of each entry. -/
def Known (p : Program E) (u : Table) := ∀ s r, Ready p s → Actual p s r →
  Have (original p) s r → Have (facts u) s r

def learn (u : Table) (d : Reg) : Expr → Table
  | .literal v => fun k => if k = d then some v else u k
  | _ => u

theorem learned {d : Reg} {e : Expr} (known : Known p u) (mem : Inst.calc d e ∈ p.flatten) :
    Known p (learn u d (simplify p u e)) := by
  intro s r deps act base x live
  have prior := known s r deps act base
  unfold learn
  split
  next v result =>
    by_cases eq : x = d
    · subst x
      intro k hk
      simp only [↓reduceIte,Option.some.injEq] at hk
      subst k
      rw [act d live e mem,← value act prior (deps d live e mem), result]; rfl
    · simp only [facts,if_neg eq]; exact prior x live
  next => exact prior x live

theorem one (known : Known p u) (d : Reg) (e : Expr) :
    Line p (original p) (.calc d e) (.calc d (simplify p u e)) := by
  constructor
  · simp only [calc_dst]
  · intro s ready h
    rw [calc_args] at h ⊢
    exact uses ready _ h
  · intro s a snap r deps live base act _
    rw [calc_args] at live
    change MirDce.step snap (code d (simplify p u e)) _ = MirDce.step snap (code d e) _
    rw [evaluates,evaluates, value act (known s r deps act base) live]

#print axioms learned
#print axioms one
end Optimizer.Mir.Arithmetic.Algebra
