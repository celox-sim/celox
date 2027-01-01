import MirAlgebra
import MirNativePlace

namespace Optimizer.Mir.Arithmetic.Shift
open MirDce Flow Projected Projected.Shifts
variable {E : Type} {p : Program E} {s : Scope} {x y d a : Reg} {r : File}
    {b : Bool} {h k : BitVec 8} {m : Word} {i : Expr}

/-- The shifted AND can be done after the shift. Both the full-width
    move and the zero special case are valid for every source word. -/
theorem moved (x a : Reg) (lt : k.toNat < 64) (n : Nat)
    {z : Option Expr} {out : Expr}
    (hit : wide a x k m n = some (z,out)) :
    (z = none ∧ out = .literal 0 ∧ (∀ w : Word, (w &&& m) >>> k.toNat = 0)) ∨
    (n = 1 ∧ z = some (op true a k) ∧ ∃ rhs,
      out = .immediate .x86 x rhs ∧ ∀ w : Word,
        eval .x86 (w >>> count .x86 k) rhs = (w &&& m) >>> count .x86 k) := by
  rw [shift_exclusive] at hit
  dsimp only at hit
  split at hit
  · rename_i zero
    cases hit
    exact .inl ⟨rfl,rfl,fun w => by rw [BitVec.ushiftRight_and_distrib,zero]; simp⟩
  · split at hit <;> try contradiction
    rename_i small
    cases hit
    refine .inr ⟨small.1,rfl,_,rfl,fun w => ?_⟩
    rw [show count .x86 k = k.toNat from Nat.mod_eq_of_lt lt,BitVec.ushiftRight_and_distrib]
    split
    · rename_i full
      rw [full,← BitVec.ushiftRight_and_distrib,BitVec.and_allOnes]; rfl
    · rw [eval, BitVec.zeroExtend,Algebra.short_mask _ small.2]

def apply (b : Bool) (k : Nat) (w : Word) := if b then w >>> k else w <<< k

theorem distributes (x y : Word) (k : Nat) (b : Bool) :
    apply b k (x &&& y) = apply b k x &&& apply b k y := by
  cases b <;> simp [apply, BitVec.ushiftRight_and_distrib, BitVec.shiftLeft_and_distrib]

theorem contains (w : Word) (k : Nat) (b : Bool) :
    apply b k w &&& apply b k (BitVec.allOnes 64) = apply b k w := by
  rw [← distributes, BitVec.and_allOnes]

theorem opposite (w : Word) (k : Nat) (b : Bool) :
    apply b k (apply (!b) k w) = w &&& apply b k (BitVec.allOnes 64) := by
  cases b
  · exact BitVec.shiftLeft_ushiftRight
  · change w <<< k >>> k = w &&& (BitVec.allOnes 64 >>> k)
    ext i hi
    simp only [BitVec.getElem_ushiftRight,BitVec.getElem_and,BitVec.getLsbD_shiftLeft,
      BitVec.getLsbD_allOnes, show ¬(k+i < k) by omega, decide_false, Bool.not_false,
      Bool.true_and, Nat.add_sub_cancel_left,BitVec.getLsbD_eq_getElem hi,Bool.and_comm]

theorem opposite_mask (w m : Word) (k : Nat) (b : Bool) :
    apply b k (apply (!b) k w &&& m) = w &&& apply b k m := by
  rw [distributes,opposite,BitVec.and_assoc,BitVec.and_comm (apply b k (BitVec.allOnes 64)),
      contains]

theorem count_eq (lt : k.toNat < 64) : count .x86 k = k.toNat :=
  Nat.mod_eq_of_lt lt

theorem value (r : File) (b : Bool) (x : Reg) (lt : k.toNat < 64) :
    (op b x k).value r = apply b k.toNat (r x) := by
  cases b <;> simp [op,Expr.value,eval,count_eq lt,apply]

theorem compose (b : Bool) (v : Word) (n l : Nat) :
    apply b l (apply b n v) = apply b (n+l) v := by
  cases b <;> simp [apply, BitVec.shiftLeft_add, BitVec.shiftRight_add]

theorem chain_ok (b : Bool) (x : Reg) (h k : BitVec 8) :
    (chain b x h k).inputs ⊆ [x] ∧
    ∀ r, (chain b x h k).value r = apply b k.toNat (apply b h.toNat (r x)) := by
  rw [shift_chain]
  split
  · rename_i ge
    refine ⟨List.nil_subset _, fun r => ?_⟩
    rw [compose]
    cases b <;> simp [apply,Expr.value,BitVec.ushiftRight_eq_zero ge,BitVec.shiftLeft_eq_zero ge]
  · rename_i small
    have hn : (BitVec.ofNat 8 (h.toNat + k.toNat)).toNat = h.toNat + k.toNat := by
      rw [BitVec.toNat_ofNat,Nat.mod_eq_of_lt (by omega)]
    refine ⟨List.Subset.refl _, fun r => ?_⟩
    rw [compose,value _ _ _ (by rw [hn]; omega),hn]

theorem high_mask (n : Nat) :
    ~~~(((1 : Word) <<< n) - 1) = BitVec.allOnes 64 <<< n := by
  change ~~~(((1#64) <<< n) - 1#64) = _
  rw [← BitVec.not_neg ((1#64) <<< n),BitVec.not_not,← BitVec.neg_one_eq_allOnes,
      BitVec.shiftLeft_eq_mul_twoPow,BitVec.shiftLeft_eq_mul_twoPow,BitVec.neg_mul]

theorem low_mask (n : Nat) (ge : 32 ≤ n) :
    ((BitVec.allOnes 64 >>> n).setWidth 32).setWidth 64 = BitVec.allOnes 64 >>> n := by
  ext i hi
  by_cases sm : i < 32
  · simp [BitVec.getElem_setWidth,sm]
  · have high : 64 ≤ n+i := by omega
    simp [BitVec.getElem_setWidth,BitVec.getLsbD_of_ge _ _ (Nat.le_of_not_gt sm), high]

theorem cancel_ok (hit : cancel b x h k = some i) :
    h = k ∧ i.inputs ⊆ [x] ∧ ∀ r, i.value r = apply b k.toNat (apply (!b) k.toNat (r x)) := by
  cases b
  · rw [shift_cancel_left] at hit
    split at hit <;> try contradiction
    split at hit <;> try contradiction
    cases hit
    refine ⟨by simp_all, List.Subset.refl _,fun r => ?_⟩
    rw [opposite, Expr.value, eval, high_mask]; rfl
  · rw [shift_cancel_right] at hit
    split at hit <;> try contradiction
    split at hit <;> try contradiction
    rename_i bound
    cases hit
    refine ⟨by simp_all, List.Subset.refl _,fun r => ?_⟩
    rw [opposite, Expr.value, eval, BitVec.zeroExtend, low_mask _ bound.1]; rfl

theorem masked_ok (fits : Word → Bool) (lt : k.toNat < 64)
    (hit : masked fits b x k m = some i) :
    i.inputs ⊆ [x] ∧ ∀ r, i.value r = apply b k.toNat (apply (!b) k.toNat (r x) &&& m) := by
  have eq : (if b then m >>> k.toNat else m <<< k.toNat) = apply b k.toNat m := rfl
  simp only [masked,Nat.mod_eq_of_lt lt,eq,ite_self] at hit
  split at hit
  · rename_i zero
    cases hit
    refine ⟨List.nil_subset _,fun r => ?_⟩
    rw [opposite_mask,zero]; simp [Expr.value]
  · split at hit
    · rename_i small
      cases hit
      refine ⟨List.Subset.refl _,fun r => ?_⟩
      rw [opposite_mask,Expr.value,eval,BitVec.zeroExtend,Algebra.short_mask _ small]
    · split at hit <;> try contradiction
      cases hit
      refine ⟨List.Subset.refl _,fun r => ?_⟩
      rw [opposite_mask]; rfl

#print axioms moved
#print axioms opposite
#print axioms compose
#print axioms chain_ok
#print axioms cancel_ok
#print axioms masked_ok
end Optimizer.Mir.Arithmetic.Shift

namespace Optimizer.Mir.Arithmetic.Shift
open MirDce Flow Projected Projected.Shifts
variable {E : Type} {p : Program E} {s : Scope} {x y d a : Reg} {r : File}
    {b : Bool} {h k : BitVec 8} {m : Word} {i : Expr}

def constant (p : Program E) (y : Reg) : Option Word :=
  match Normalize.lookup y p.flatten with
  | some (.literal m) => if xAndFits m then none else some m
  | _ => none

def large (p : Program E) (x : Reg) : Option (Reg × Word) := do
  let .binary (.wide .and) a b ← Normalize.lookup x p.flatten | none
  return ← ((constant p b).map (a, ·)).or ((constant p a).map (b, ·))

theorem known (h : constant p x = some m) (live : s x) (actual : Actual p s r) : r x = m := by
  unfold constant at h
  split at h
  · rename_i v hit
    split at h <;> try contradiction
    cases h
    exact actual _ live _ (Normalize.found hit)
  · contradiction

theorem large_ok (hit : large p x = some (a,m)) :
    ∃ l t, Inst.calc x (.binary (.wide .and) l t) ∈ p.flatten ∧
      a ∈ [l,t] ∧ ∀ s r, (∀ z ∈ [l,t], s z) → Actual p s r → r l &&& r t = r a &&& m := by
  obtain ⟨e,old,h⟩ := Option.bind_eq_some_iff.mp hit
  change (match e with
    | .binary (.wide .and) j k => _
    | _ => _) = _ at h
  split at h <;> try contradiction
  rename_i j k
  refine ⟨j,k,Normalize.found old,?_⟩
  cases left : constant p k with
  | some w =>
    simp only [left,Option.map_some,Option.or] at h
    obtain ⟨rfl,rfl⟩ := h
    exact ⟨List.mem_cons_self,fun _ _ live act => by
      rw [known left (live _ (List.mem_cons_of_mem _ List.mem_cons_self)) act]⟩
  | none =>
    cases right : constant p j with
    | some w =>
      simp only [left,right,Option.map_none,Option.map_some,Option.or] at h
      obtain ⟨rfl,rfl⟩ := h
      exact ⟨List.mem_cons_of_mem _ List.mem_cons_self,fun _ _ live act => by
        rw [known right (live _ List.mem_cons_self) act,BitVec.and_comm]⟩
    | none => simp [left,right] at h

def emptyHigh (p : Program E) (b : Bool) (x : Reg) (k : BitVec 8) : Option Expr := do
  if !b then none else
    let (a,m) ← large p x
    let (none,out) ← wide a x k m (Component.users p x).length | none
    some out

theorem empty_ok (hit : emptyHigh p b x k = some i) (lt : k.toNat < 64) :
    i = .literal 0 ∧ ∀ s r, Ready p s → s x → Actual p s r → apply b k.toNat (r x) = 0 := by
  cases b
  · contradiction
  · obtain ⟨⟨a,m⟩,large_hit,rest⟩ := Option.bind_eq_some_iff.mp hit
    obtain ⟨⟨z,out⟩,choice,eq⟩ := Option.bind_eq_some_iff.mp rest
    cases z <;> cases eq
    rcases moved _ _ lt _ choice with ⟨_,rfl,rule⟩ | ⟨_,bad,_⟩
    · obtain ⟨l,t,src,_,val⟩ := large_ok large_hit
      refine ⟨rfl,fun s r deps live act => ?_⟩
      rw [act _ live _ src]
      change (r l &&& r t) >>> k.toNat = 0
      rw [val _ _ (deps _ live _ src) act,rule]
    · contradiction

/-- Keep a shift whose input can be overwritten in the delayed wide-AND
    edit out of the table. A later fold must not bypass that shift. -/
def prior (p : Program E) (x : Reg) : Option (Bool × Reg × BitVec 8) :=
  match Normalize.lookup x p.flatten with
  | some (.immediate .x86 a (.shrImm n)) =>
    if 0 < n.toNat ∧ n.toNat < 64 ∧ large p a = none then some (true,a,n) else none
  | some (.immediate .x86 a (.shlImm n)) =>
    if 0 < n.toNat ∧ n.toNat < 64 then some (false,a,n) else none
  | _ => none

theorem previous (deps : Ready p s) (live : s x) (prev : prior p x = some (b,a,h)) :
    s a ∧ h.toNat < 64 ∧ ∀ r, Actual p s r → r x = apply b h.toNat (r a) := by
  unfold prior at prev
  split at prev
  · rename_i z n hit
    split at prev <;> try contradiction
    rename_i good
    cases prev
    exact ⟨deps _ live _ (Normalize.found hit) _ List.mem_cons_self,good.2.1,
      fun r act => (act _ live _ (Normalize.found hit)).trans (value r true _ good.2.1)⟩
  · rename_i z n hit
    split at prev <;> try contradiction
    rename_i good
    cases prev
    exact ⟨deps _ live _ (Normalize.found hit) _ List.mem_cons_self,good.2,
      fun r act => (act _ live _ (Normalize.found hit)).trans (value r false _ good.2)⟩
  · contradiction

def through (p : Program E) (b : Bool) (x : Reg) (k : BitVec 8) : Option Expr := do
  let (y,m) ← Algebra.old p x
  let (side,a,n) ← prior p y
  if side = !b ∧ n = k then masked xAndFits b a k m.value else none

def candidate (p : Program E) (b : Bool) (x : Reg) (k : BitVec 8) : Option Expr :=
  if 0 < k.toNat ∧ k.toNat < 64 then
    match prior p x with
    | some (side,a,n) => if side = b then some (chain b a n k) else cancel b a n k
    | none => (through p b x k).or (emptyHigh p b x k)
  else none

def Local (p : Program E) (e i : Expr) :=
  ∀ s, Ready p s → (∀ x ∈ e.inputs, s x) →
    (∀ x ∈ i.inputs, s x) ∧ ∀ r, Actual p s r → i.value r = e.value r

theorem local_refl (p : Program E) (e : Expr) : Local p e e :=
  fun _ _ live => ⟨live,fun _ _ => rfl⟩

theorem pass_mask (lt : k.toNat < 64) (hit : through p b x k = some i) :
    Local p (op b x k) i := by
  intro s deps live
  have sx := live x List.mem_cons_self
  obtain ⟨⟨y,m⟩,find,rest⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨⟨side,a,n⟩,prev,out⟩ := Option.bind_eq_some_iff.mp rest
  obtain ⟨sa,_,read⟩ := previous deps (Algebra.operand deps sx y m find) prev
  dsimp only at out
  split at out <;> try contradiction
  rename_i eq
  obtain ⟨rfl,rfl⟩ := eq
  obtain ⟨only,law⟩ := masked_ok xAndFits lt out
  refine ⟨?_,fun r act => ?_⟩
  · intro d h
    exact List.mem_singleton.mp (only h) ▸ sa
  · rw [law, value r b x lt, Algebra.prior act sx find,read r act]

theorem selected (hit : candidate p b x k = some i) : Local p (op b x k) i := by
  unfold candidate at hit
  split at hit <;> try contradiction
  rename_i small
  split at hit
  · rename_i side a n prev
    intro s deps live
    have sx := live x List.mem_cons_self
    obtain ⟨sa,_,read⟩ := previous deps sx prev
    split at hit
    · rename_i eq
      subst side
      cases hit
      obtain ⟨only,law⟩ := chain_ok b a n k
      refine ⟨fun d h => ?_,fun r act => ?_⟩
      · exact List.mem_singleton.mp (only h) ▸ sa
      · rw [law, value r b x small.2, read r act]
    · rename_i diff
      obtain ⟨rfl,only,law⟩ := cancel_ok hit
      have opposite : side = !b := by cases side <;> cases b <;> simp_all
      refine ⟨fun d h => ?_,fun r act => ?_⟩
      · exact List.mem_singleton.mp (only h) ▸ sa
      · rw [law, value r b x small.2, read r act,opposite]
  · cases arg : through p b x k with
    | some e =>
      rw [arg] at hit
      cases hit
      exact pass_mask small.2 arg
    | none =>
      rw [arg] at hit
      obtain ⟨rfl,rule⟩ := empty_ok hit small.2
      refine fun s deps live => ⟨by simp [Expr.inputs], fun r act => ?_⟩
      rw [value r b x small.2,rule _ _ deps (live _ List.mem_cons_self) act]; rfl

def edit (p : Program E) (b : Bool) (x : Reg) (k : BitVec 8) :=
  (candidate p b x k).getD (op b x k)

def rewrite (p : Program E) : Rule
  | .immediate .x86 x (.shrImm k) => edit p true x k
  | .immediate .x86 x (.shlImm k) => edit p false x k
  | e => e

theorem fallback (p : Program E) (b : Bool) (x : Reg) (k : BitVec 8) :
    Local p (op b x k) (edit p b x k) := by
  unfold edit
  cases out : candidate p b x k with
  | none => exact local_refl _ _
  | some e => exact selected out

theorem good (p : Program E) (e : Expr) : Local p e (rewrite p e) := by
  unfold rewrite
  split
  · exact fallback p true _ _
  · exact fallback p false _ _
  · exact local_refl _ _

theorem line (p : Program E) (d : Reg) (e : Expr) (facts : Facts) :
    Line p facts (.calc d e) (.calc d (rewrite p e)) := by
  constructor
  · simp only [calc_dst]
  · intro s ready h
    rw [calc_args] at h ⊢
    exact (good p e s ready h).1
  · intro s a snap r deps live base act _
    rw [calc_args] at live
    change MirDce.step snap (code d (rewrite p e)) _ = MirDce.step snap (code d e) _
    rw [evaluates,evaluates,(good p e s deps live).2 r act]

#print axioms large_ok
#print axioms empty_ok
#print axioms previous
#print axioms pass_mask
#print axioms selected
#print axioms good
#print axioms line
end Optimizer.Mir.Arithmetic.Shift

namespace Optimizer.Mir.Native.Shifts
open MirDce Named Arithmetic.Shift
variable {E : Type} {xs : Input E} {ins : Flow.Scope}

def act (xs : Input E) : Inst E → Inst E
  | .scalar (.calc d e) => .scalar (.calc d (Arithmetic.Shift.rewrite (code xs) e))
  | a => a

def single (xs : Input E) := change xs (act xs)

theorem single_ok (ok : Valid xs ins) :
    Valid (single xs) ins ∧ Equivalent xs (single xs) := by
  have inv := Arithmetic.Constants.seed_facts .x86 (Typed.valid ok).ssa
  refine Typed.Rewrite.sound (changed ?_) ok inv
  intro _ _ i _
  cases i with
  | extra | mem => exact .refl ..
  | scalar i =>
    cases i with
    | «calc» d e => exact ⟨fun _ => calc_valid .., line (code xs) d e _⟩
    | _ => exact .refl ..

#print axioms single_ok
end Optimizer.Mir.Native.Shifts
