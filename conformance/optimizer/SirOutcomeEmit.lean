import Projected
import SirAlgebraic
import SirAllocation
import SirBranchFacts
import SirLogic

namespace Optimizer.Sir.Execution.Subst
open SSA Dce
variable {w : Nat → Nat} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
  {f : Subst w sg} {i : Instruction w} {xs : Code w} {k : Terminator} {r : Nat}

/-- A substitution across frames. The replacement may have a different
    SSA name, but must agree in both value planes and width. -/
structure Match (f : Subst w sg) (a : SSA.Set) (s t : Frame w) : Prop where
  world : s.world = t.world
  regs : ∀ r, a r → val s r = val t (f.name r)

def Stable (f : Subst w sg) (xs : Code w) :=
  ∀ d ∈ written xs, ∀ x, f.name x = d ↔ x = d

theorem explicit (f : Subst w sg) (i : Instruction w) :
    (info (f.inst i)).readsAll = (info i).readsAll := by
  cases i with
  | localOp op =>
    cases op with
    | other e => cases e <;> rfl
    | _ => rfl
  | store _ _ n | observedStore _ _ n => cases n <;> rfl
  | _ => rfl

/-- Use the original values only at names being replaced. -/
def shadow (f : Subst w sg) (s t : Frame w) : Frame w :=
  {t with regs := fun r => if f.name r = r then t.regs r else s.regs r}

def image (f : Subst w sg) (a : SSA.Set) : SSA.Set := fun r => ∃ x, a x ∧ f.name x = r

theorem Match.source (h : f.Match a s t) : FrameLink a s (f.shadow s t) := by
  refine ⟨h.world,?_⟩
  intro r hr
  simp only [shadow]
  split
  · rename_i same
    have eq := h.regs _ hr
    rw [same] at eq
    exact eq_of_heq (Value.mk.inj eq).2
  · rfl

theorem target (f : Subst w sg) (a : SSA.Set) (s t : Frame w)
    (idem : ∀ r, f.name (f.name r) = f.name r) : FrameLink (f.image a) (f.shadow s t) t := by
  refine ⟨rfl,?_⟩
  rintro _ ⟨x,_,rfl⟩
  simp [shadow,idem]

theorem Match.same (h : f.Match a s t) (idem : ∀ r, f.name (f.name r) = f.name r) :
    f.Same a (f.shadow s t) := by
  intro r hr
  simp only [val, (target f a s t idem).regs _ ⟨r,hr,rfl⟩, ← h.source.regs r hr]
  exact (h.regs r hr).symm

theorem Match.chosen (h : f.Match a s t) (idem : ∀ r, f.name (f.name r) = f.name r)
    (ok : ∀ r ∈ termUses k, a r) :
    choose (f.term k) t = Sum.map f.edge id (choose k s) := by
  have mapped : ∀ r ∈ termUses (f.term k), f.image a r := by
    rw [f.termUses_map]
    intro r hr
    obtain ⟨x,m,rfl⟩ := List.mem_map.mp hr
    exact ⟨_,ok x m,rfl⟩
  rw [(target f a s t idem).chosen mapped, (h.same idem).choose _ ok, h.source.chosen ok]


#print axioms Match.source
#print axioms target
#print axioms Match.same
#print axioms Match.chosen
end Optimizer.Sir.Execution.Subst

namespace Optimizer.Sir.Execution.Subst
open SSA Dce
variable {w : Nat → Nat} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
  {f : Subst w sg} {i : Instruction w} {xs : Code w} {k : Terminator} {r : Nat}

/-- A replacement value can itself have a definition in this block.
    When processing it, none of the names mapped to it may yet be live. -/
def StableAt (f : Subst w sg) (a : SSA.Set) (xs : Code w) :=
  ∀ d ∈ written xs, f.name d = d ∧ ∀ x, a x → f.name x = d → x = d

theorem Match.step_at (h : f.Match a s t) (idem : ∀ r, f.name (f.name r) = f.name r)
    (ready : ∀ r ∈ required i, a r) (read : (info i).readsAll = false)
    (fixed : ∀ d, (info i).dst = some d → f.name d = d ∧ ∀ x, a x → f.name x = d → x = d) (four : Bool) :
    let p := execute four sg i s
    let q := execute four sg (f.inst i) t
    p.1 = q.1 ∧ p.2.2 = q.2.2 ∧ f.Match (afterDef a i) p.2.1 q.2.1 := by
  have mapped : ∀ r ∈ required (f.inst i), f.image a r := by
    rw [f.uses]
    intro r hr
    obtain ⟨x,m,rfl⟩ := List.mem_map.mp hr
    exact ⟨_,ready x m,rfl⟩
  obtain ⟨e₁,stop₁,before⟩ := h.source.step ready read four sg
  obtain ⟨e₂,stop₂,result⟩ := (target f a s t idem).step mapped
    ((f.explicit i).trans read) four sg
  rw [(h.same idem).execute i ready four] at e₂ stop₂ result
  refine ⟨e₁.trans e₂,stop₁.trans stop₂,before.world.trans result.world,?_⟩
  intro r hr
  by_cases new : (info i).dst = some r
  · have other : (info (f.inst i)).dst = some r := (f.dst i).trans new
    rw [show f.name r = r from (fixed r new).1]
    simp only [val,before.regs r hr,result.regs r (Or.inr other)]
  · have old := Or.resolve_right hr new
    have different : (info (f.inst i)).dst ≠ some (f.name r) := by
      rw [f.dst]
      intro bad
      exact new (bad.trans (congrArg some ((fixed _ bad).2 r old rfl).symm))
    rw [keeps _ _ _ _ read new,keeps _ _ _ _ ((f.explicit _).trans read) different,h.regs r old]

theorem Match.body_at (h : f.Match a s t) (idem : ∀ r, f.name (f.name r) = f.name r)
    (ok : defined k xs a) (read : ∀ i ∈ xs, (info i).readsAll = false)
    (stable : f.StableAt a xs) (four : Bool) :
    let p := Execution.body four sg xs s
    let q := Execution.body four sg (xs.map f.inst) t
    p.1 = q.1 ∧ p.2.2 = q.2.2 ∧ p.2.1.world = q.2.1.world ∧
      (p.2.2 = none → f.Match (after a xs) p.2.1 q.2.1) := by
  induction xs generalizing a s t with
  | nil => rw [after_nil]; exact ⟨rfl,rfl,h.world,fun _ => h⟩
  | cons i xs ih =>
    have hd : ∀ d, (info i).dst = some d → f.name d = d ∧ ∀ x, a x → f.name x = d → x = d :=
      fun d e => stable d (List.mem_filterMap.mpr ⟨i,List.mem_cons_self,e⟩)
    have tl : f.StableAt (afterDef a i) xs := by
      intro d m
      have prior := stable d ((List.Sublist.cons i (.refl xs)).filterMap _ |>.subset m)
      refine ⟨prior.1,?_⟩
      rintro x (prev | hit) eq
      · exact prior.2 x prev eq
      · have fixed := (stable x (List.mem_filterMap.mpr ⟨i,List.mem_cons_self,hit⟩)).1
        exact fixed.symm.trans eq
    obtain ⟨events,stop,state⟩ := h.step_at idem ok.1 (read i List.mem_cons_self) hd four
    have rest := ih state ok.2 (fun _ m => read _ (List.mem_cons_of_mem _ m)) tl
    rw [after_cons,List.map_cons,Execution.body,Execution.body]
    generalize execute four sg i s = l, execute four sg (f.inst i) t = r at *
    obtain ⟨es, p, status⟩ := l
    obtain ⟨fs, q, mode⟩ := r
    simp only at events stop
    subst fs mode
    cases status with
    | some => exact ⟨rfl,rfl,state.world,by simp⟩
    | none =>
      simp only at rest ⊢
      exact ⟨congrArg (es ++ ·) rest.1,rest.2⟩

#print axioms Match.step_at
#print axioms Match.body_at

theorem Match.step (h : f.Match a s t) (idem : ∀ r, f.name (f.name r) = f.name r)
    (ready : ∀ r ∈ required i, a r) (read : (info i).readsAll = false)
    (fixed : ∀ d, (info i).dst = some d → ∀ x, f.name x = d ↔ x = d) (four : Bool) :
    let p := execute four sg i s
    let q := execute four sg (f.inst i) t
    p.1 = q.1 ∧ p.2.2 = q.2.2 ∧ f.Match (afterDef a i) p.2.1 q.2.1 :=
  h.step_at idem ready read
    (fun d hd => ⟨(fixed d hd d).mpr rfl,fun x _ => (fixed d hd x).mp⟩) four

theorem Match.body (h : f.Match a s t) (idem : ∀ r, f.name (f.name r) = f.name r)
    (ok : defined k xs a) (read : ∀ i ∈ xs, (info i).readsAll = false)
    (stable : f.Stable xs) (four : Bool) :
    let p := Execution.body four sg xs s
    let q := Execution.body four sg (xs.map f.inst) t
    p.1 = q.1 ∧ p.2.2 = q.2.2 ∧ p.2.1.world = q.2.1.world ∧
      (p.2.2 = none → f.Match (after a xs) p.2.1 q.2.1) :=
  h.body_at idem ok read
    (fun d hd => ⟨(stable d hd d).mpr rfl,fun x _ => (stable d hd x).mp⟩) four

#print axioms Match.step
#print axioms Match.body
end Optimizer.Sir.Execution.Subst

/- Compress the Boolean columns carried by a set of incoming edges.
   Each column is a function of the edge index. A singleton false set
   needs just one inequality, and a larger true set uses disjunction. -/
namespace Optimizer.Sir.Execution.OutcomePhi

def width (n : Nat) := (n - 1).log2 + 1

def tag (n i : Nat) := BitVec.ofNat (width n) i

variable {n i j : Nat}

/-- The Rust word size can vary. At least one incoming edge makes
    the subtraction before leading_zeros defined. -/
theorem selector_width (bits : Nat) (pos : 0 < n) (fit : n < 2 ^ bits) :
    Projected.phiWidth bits n = width n := by
  rw [Projected.phi_width,width]
  let x := BitVec.ofNat bits (n-1)
  have val : x.toNat = n-1 :=
    (BitVec.toNat_ofNat ..).trans (Nat.mod_eq_of_lt (by omega))
  by_cases h : n = 1
  · subst n
    simp [BitVec.clz_eq_iff_eq_zero.mpr (rfl : (0#bits) = 0#bits), Nat.mod_eq_of_lt (Nat.lt_two_pow_self (n := bits))]
  have nz : x.toNat ≠ 0 := by omega
  have ne : x ≠ 0 := fun eq => nz (by simp [eq])
  have size : 0 < bits := Nat.pos_of_ne_zero (by rintro rfl; simp at fit; omega)
  have lo := (Nat.le_log2 nz).mpr (BitVec.two_pow_sub_clz_le_toNat_of_ne_zero size ne)
  have hi := (Nat.log2_lt nz).mpr (BitVec.toNat_lt_two_pow_sub_clz (x := x))
  rw [val] at lo hi
  change max (bits - x.clz.toNat) 1 = _
  omega

theorem fits (h : i < n) : i < 2 ^ width n :=
  Nat.lt_of_le_of_lt (by omega : i ≤ n-1) Nat.lt_log2_self

theorem number (h : i < n) : (tag n i).toNat = i := by
  rw [tag,BitVec.toNat_ofNat,Nat.mod_eq_of_lt (fits h)]

theorem same (hi : i < n) (hj : j < n) : tag n i = tag n j ↔ i = j := by
  constructor
  · intro eq
    rw [← number hi, ← number hj, eq]
  · exact fun eq => congrArg (tag n) eq

inductive Test where
  | compare (matchTrue : Bool) (index : Nat)
  | union (indices : List Nat)

def Test.run (t : Test) (n : Nat) (selector : BitVec (width n)) : Bool :=
  match t with
  | .compare sense j => (selector == tag n j) == sense
  | .union xs => xs.any (fun j => selector == tag n j)

def build (n : Nat) (truth : Nat → Bool) : Test :=
  let yes := (List.range n).filter truth
  if yes.length = 1 then .compare (Projected.phiSense true) (yes.headD n)
  else if n - yes.length = 1 then .compare (Projected.phiSense false) (((List.range n).filter fun i => !truth i).headD n)
  else .union yes

def Test.bounded (n : Nat) : Test → Prop
  | .compare _ j => j < n
  | .union js => ∀ j ∈ js, j < n

theorem count (truth : Nat → Bool) (xs : List Nat) :
    (xs.filter truth).length + (xs.filter fun i => !truth i).length = xs.length := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    cases h : truth x <;> simp [h] <;> omega

theorem test (truth : Nat → Bool) (n : Nat) :
    (build n truth).bounded n ∧
    ∀ i < n, (build n truth).run n (tag n i) = truth i := by
  have one (p : Nat → Bool) (k : Nat) (unique : (List.range n).filter p = [k]) :
      k < n ∧ ∀ i < n, (tag n i == tag n k) = p i := by
    have hk : k < n := List.mem_range.mp (List.mem_filter.mp (unique.symm ▸ List.mem_singleton_self k)).1
    refine ⟨hk,?_⟩
    intro i hi
    have ev : i ∈ (List.range n).filter p ↔ p i := by simp [hi]
    rw [unique,List.mem_singleton] at ev
    apply Bool.eq_iff_iff.mpr
    rw [beq_iff_eq, same hi hk, ev]
  unfold build
  dsimp only
  split
  · rename_i h
    obtain ⟨k,hk⟩ := List.length_eq_one_iff.mp h
    simpa [Test.bounded,Test.run,Projected.phi_sense,hk] using one truth k hk
  split
  · rename_i h
    have parts := count truth (List.range n)
    rw [List.length_range] at parts
    obtain ⟨k,hk⟩ := List.length_eq_one_iff.mp
      (show ((List.range n).filter fun i => !truth i).length = 1 by omega)
    obtain ⟨lt,eq⟩ := one _ k hk
    refine ⟨by simpa [Test.bounded,hk] using lt,?_⟩
    intro i hi
    simp [Test.run,Projected.phi_sense,hk,eq i hi]
  refine ⟨fun j m => List.mem_range.mp (List.mem_filter.mp m).1,?_⟩
  intro i hi
  apply Bool.eq_iff_iff.mpr
  simp only [Test.run,List.any_eq_true,List.mem_filter,List.mem_range,beq_iff_eq]
  constructor
  · rintro ⟨j,⟨hj,yes⟩,eq⟩
    rwa [(same hi hj).mp eq]
  · exact fun h => ⟨i,⟨hi,h⟩,rfl⟩

#print axioms selector_width
#print axioms number
#print axioms same
#print axioms test
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}

def encoded (n i : Nat) : Word (width n) := ⟨tag n i,0⟩

theorem compare_value (sense : Bool) (i j n : Nat) :
    Sccp.equality .logical (!sense) (encoded n i) (encoded n j) =
      Logic.bit ((tag n i == tag n j) == sense) := by
  unfold Sccp.equality
  rw [Nat.max_self]
  simp only [Alu.same]
  simp [encoded,SV.eqWord,SV.mismatches,SV.ambiguous,BitVec.xor_eq_zero_iff]
  by_cases h : tag n i = tag n j
  · simp [h]; cases sense <;> rfl
  · simp [h,beq_eq_false_iff_ne.mpr h]; cases sense <;> rfl

theorem or_value (p q : Bool) :
    Alu.eval .bor false 1 (Logic.bit p) (Logic.bit q) = Logic.bit (Projected.phiCombine p q) := by
  cases p <;> cases q <;> rfl

def compare (w : Nat → Nat) (src tmp dst : Nat) (sense : Bool) :=
  Alu.binary w dst src tmp fun x y => Alu.trim _ (Sccp.equality .logical (!sense) x y)

def combine (w : Nat → Nat) (prev tmp dst : Nat) :=
  Alu.binary w dst prev tmp (Alu.eval .bor false (w dst))

def literal (w : Nat → Nat) (tmp j : Nat) : Instruction w :=
  .imm tmp ⟨.ofNat (w tmp) j,0⟩

def holds (s : Frame w) (src n i : Nat) : Prop := val s src = ⟨_,encoded n i⟩

def flag (s : Frame w) (r : Nat) (p : Bool) : Prop := val s r = ⟨1,Logic.bit p⟩

theorem literal_value (s : Frame w) (j : Nat) (fit : w tmp = width n) :
    ∃ u, execute four sg (literal w tmp j) s = ([],u,none) ∧ holds u tmp n j ∧
      FrameLink (fun r => tmp ≠ r) s u := by
  simp only [literal,execute,ite_self]
  refine ⟨_,rfl,?_,rfl,fun r ne => by simp [write,ne]⟩
  simp only [holds,val,write,↓reduceDIte,encoded,tag]
  exact congrArg (fun k => Value.mk k ⟨BitVec.ofNat k j,0⟩) fit

theorem compare_step (left : holds s src n i) (right : holds s tmp n j)
    (sense : Bool) (size : w dst = 1) :
    ∃ u, execute four sg (compare w src tmp dst sense) s = ([],u,none) ∧
      flag u dst ((tag n i == tag n j) == sense) ∧
      FrameLink (fun r => dst ≠ r) s u := by
  simp only [compare,Alu.binary_value]
  refine ⟨_,rfl,?_,rfl,fun r ne => by simp [write,ne]⟩
  have eq := Subst.value_congr (fun x => fun y : Word (w tmp) => Sccp.equality .logical (!sense) x y) left
  have eq' := Subst.value_congr (fun y => Sccp.equality .logical (!sense) (encoded n i) y) right
  simp only [flag,val,write,↓reduceDIte]
  refine (congrArg (fun k => Value.mk k (Alu.trim k (Sccp.equality .logical (!sense) (s.regs src) (s.regs tmp)))) size).trans ?_
  simp only [eq,eq',compare_value,Alu.same]

theorem combine_step {p q : Bool} (left : flag s prev p) (right : flag s tmp q) (size : w dst = 1) :
    ∃ u, execute four sg (combine w prev tmp dst) s = ([],u,none) ∧
      flag u dst (p || q) ∧ FrameLink (fun r => dst ≠ r) s u := by
  simp only [combine,Alu.binary_value]
  refine ⟨_,rfl,?_,rfl,fun r ne => by simp [write,ne]⟩
  have eq := Subst.value_congr (fun x => fun y : Word (w tmp) => Alu.eval .bor false 1 x y) left
  have eq' := Subst.value_congr (fun y => Alu.eval .bor false 1 (Logic.bit p) y) right
  simp only [flag,val,write,↓reduceDIte]
  refine (congrArg (fun k => Value.mk k (Alu.eval .bor false k (s.regs prev) (s.regs tmp))) size).trans ?_
  simp only [eq,eq',or_value,Projected.phi_combine]

#print axioms compare_value
#print axioms combine_step
#print axioms compare_step
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}

def add (a : SSA.Set) (r : Nat) : SSA.Set := fun x => a x ∨ x = r

theorem extend {u : Frame w} (h : FrameLink a s t) (free : ¬a dst)
    (step : FrameLink (fun x => dst ≠ x) t u) : FrameLink a s u := by
  refine ⟨h.world.trans step.world,fun r live => (h.regs _ live).trans (step.regs r ?_)⟩
  intro eq; exact free (eq ▸ live)

theorem holds.read (h : holds s src n i) (link : FrameLink a s t) (live : a src) :
    holds t src n i := by simpa only [holds,val,← link.regs src live] using h

theorem flag.read {p : Bool} (h : flag s prev p) (link : FrameLink a s t) (live : a prev) :
    flag t prev p := by simpa only [flag,val,← link.regs prev live] using h

def pair (w : Nat → Nat) (src tmp dst : Nat) (sense : Bool) (j : Nat) : Code w :=
  [literal w tmp j,compare w src tmp dst sense]

def Result (four : Bool) (sg : Nat → Bool) (s : Frame w) (a : SSA.Set)
    (xs : Code w) (dst : Nat) (p : Bool) :=
  ∃ u, body four sg xs s = ([],u,none) ∧ FrameLink a s u ∧ flag u dst p

theorem first (sel : holds s src n i) (live : a src)
    (fresh : ¬a tmp) (fit : w tmp = width n) (free : ¬a dst) (size : w dst = 1)
    (sense : Bool) (j : Nat) :
    Result four sg s a (pair w src tmp dst sense j) dst ((tag n i == tag n j) == sense) := by
  obtain ⟨t,beg,value,mid⟩ := literal_value (four := four) (sg := sg) s j fit
  have keep := extend (FrameLink.refl a s) fresh mid
  obtain ⟨u,last,done,kept⟩ := compare_step (four := four) (sg := sg)
    (sel.read keep live) value sense size
  exact ⟨u,by simp [pair,body,beg,last],extend keep free kept,done⟩

def moreSlots (n : Nat) (js : List Nat) := js.flatMap (fun _ => [width n,1,1])

def extendCode (w : Nat → Nat) (src : Nat) :
    Nat → List Nat → List Nat → Option (Code w × Nat)
  | prev, [], [] => some ([],prev)
  | prev, j::js, tmp::eq::dst::ds => do
    let (rest,last) ← extendCode w src dst js ds
    return (pair w src tmp eq Projected.phiMember j ++ combine w prev eq dst :: rest,last)
  | _, _, _ => none

theorem tail (sel : holds s src n i) (live : a src)
    {p : Bool} (old : flag s prev p) (usable : a prev)
    {js ids : List Nat} (fresh : Fresh.Slots w a (moreSlots n js) ids) :
    ∃ xs d, extendCode w src prev js ids = some (xs,d) ∧
      Result four sg s a xs d (p || js.any (fun j => tag n i == tag n j)) := by
  induction js generalizing ids prev s a p with
  | nil =>
    cases fresh
    exact ⟨[],prev,rfl,s,rfl,FrameLink.refl a s,by simpa using old⟩
  | cons j js ih =>
    simp only [moreSlots,List.flatMap_cons,List.cons_append,List.nil_append] at fresh
    cases fresh with | cons freeT wt rest =>
    cases rest with | cons freeE we rest =>
    cases rest with | cons freeD wd rest =>
    rename_i tmp eq d ds
    have e : ¬a eq := fun h => freeE (.inl h)
    have f : ¬a d := fun h => freeD (.inl (.inl h))
    obtain ⟨t,beg,keep,cmp⟩ := first (sg := sg) (four := four) sel live freeT wt e we Projected.phiMember j
    obtain ⟨u,step,out,kept⟩ := combine_step (sg := sg) (four := four)
      (old.read keep usable) cmp wd
    have same := extend keep f kept
    have slots : Fresh.Slots w (add a d) (moreSlots n js) ds :=
      rest.restrict (by
        rintro x (h|h)
        · exact .inl (.inl (.inl h))
        · exact .inr h)
    obtain ⟨ys,last,gen,v,run,both,bit⟩ := ih (sel.read same live) (Or.inl live) out (.inr rfl) slots
    refine ⟨_,last,by rw [extendCode,gen]; rfl,v,?_,?_,?_⟩
    · simp [body_append,beg,body,step,run]
    · exact ⟨same.world.trans both.world, fun x h =>
        (same.regs _ h).trans (both.regs _ (Or.inl h))⟩
    · simpa [Projected.phi_member,Bool.or_assoc] using bit

#print axioms first
#print axioms tail
end Optimizer.Sir.Execution.OutcomePhi

namespace Optimizer.Sir.Execution.OutcomePhi
open SSA Dce
variable {n i j : Nat} {w : Nat → Nat} {s t : Frame w} {a : SSA.Set}
  {four : Bool} {sg : Nat → Bool} {src tmp dst prev : Nat}

/-- The first comparison defines the accumulator. Every further tag
    adds a constant, an equality and a fresh disjunction. -/
def Test.start : Test → Option (Bool × Nat × List Nat)
  | .compare b k => some (b,k,[])
  | .union (k::ks) => some (Projected.phiMember,k,ks)
  | .union [] => none

def widths (n : Nat) (t : Test) : List Nat :=
  match t.start with
  | none => []
  | some (_,_,ks) => width n :: 1 :: moreSlots n ks

def emit (w : Nat → Nat) (src : Nat) (t : Test) (ids : List Nat) :
    Option (Code w × Nat) := do
  let (b,k,ks) ← t.start
  let tmp::eq::ds := ids | none
  let (rest,last) ← extendCode w src eq ks ds
  return (pair w src tmp eq b k ++ rest,last)

theorem Test.start_value {t : Test} {b : Bool} {k : Nat} {ks : List Nat}
    (start : t.start = some (b,k,ks)) :
    t.run n (tag n i) =
      (((tag n i == tag n k) == b) || ks.any (fun j => tag n i == tag n j)) := by
  cases t with
  | compare => cases start; simp [run]
  | union js => cases js <;> cases start; simp [run,Projected.phi_member]

theorem prepare {truth : Nat → Bool} (yes : ∃ i < n, truth i) :
    (build n truth).start ≠ none := by
  obtain ⟨i,hi,h⟩ := yes
  have elem : i ∈ (List.range n).filter truth := by simp [hi,h]
  unfold build
  dsimp only
  split
  · simp [Test.start]
  split
  · simp [Test.start]
  generalize (List.range n).filter truth = js at *
  cases js
  · contradiction
  · simp [Test.start]

theorem generated (sel : holds s src n i) (live : a src)
    {ids : List Nat} {t : Test} (start : t.start ≠ none)
    (slots : Fresh.Slots w a (widths n t) ids) :
    ∃ xs d, emit w src t ids = some (xs,d) ∧ Result four sg s a xs d (t.run n (tag n i)) := by
  obtain ⟨⟨b,k,ks⟩,kind⟩ := Option.ne_none_iff_exists'.mp start
  simp only [widths,kind] at slots
  cases slots with | cons fresh fit later =>
  cases later with | cons free size rest =>
  rename_i tmp eq ds
  obtain ⟨mid,beg,keep,bit⟩ := first (sg := sg) (four := four) sel live fresh fit
    (fun h => free (.inl h)) size b k
  have slots : Fresh.Slots w (add a eq) (moreSlots n ks) ds :=
    rest.restrict (by
      rintro _ (h|h)
      · exact .inl (.inl h)
      · exact .inr h)
  obtain ⟨ys,last,gen,u,run,link,out⟩ := tail (four := four) (sg := sg)
    (sel.read keep live) (Or.inl live) bit (.inr rfl) slots
  refine ⟨pair w src tmp eq b k ++ ys,last,?_,u,?_,?_,?_⟩
  · simp [emit,kind,gen]
  · simp [body_append,beg,run]
  · exact ⟨keep.world.trans link.world,fun x h => (keep.regs x h).trans (link.regs x (.inl h))⟩
  · rwa [Test.start_value kind]

theorem column {truth : Nat → Bool} (yes : ∃ j < n, truth j) (hi : i < n)
    (sel : holds s src n i) (live : a src) {ids : List Nat}
    (slots : Fresh.Slots w a (widths n (build n truth)) ids) :
    ∃ xs d, emit w src (build n truth) ids = some (xs,d) ∧
      Result four sg s a xs d (truth i) := by
  obtain ⟨xs,d,gen,run⟩ := generated (four := four) (sg := sg) sel live (prepare yes) slots
  rw [(test truth n).2 i hi] at run
  exact ⟨xs,d,gen,run⟩

#print axioms prepare
#print axioms generated
#print axioms column
end Optimizer.Sir.Execution.OutcomePhi
