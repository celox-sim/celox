import SirScatterBounds
import SvNumeric

namespace Optimizer.Sir.Execution.Scatter.Index
open Projected.Scatter Projected.Scatter.Build
variable {w count first start maxKey lane limit bytes k bits : Nat} {r : Split}

abbrev U := BitVec 64
def imm (n : Nat) : U := BitVec.ofNat 64 n

def arithmetic : Build.Op → U → U → U
  | .add => (· + ·)
  | .sub => (· - ·)
  | .mul => (· * ·)

def meaning : Build.Op → SV.Arithmetic
  | .add => .add
  | .sub => .sub
  | .mul => .mul

theorem sv_arithmetic (op : Build.Op) (x y : U) :
    SV.decode (Word.mk (arithmetic op x y) 0) =
      SV.arithmetic (meaning op) (SV.decode ⟨x,0⟩) (SV.decode ⟨y,0⟩) := by
  rw [← SV.arithmetic_word]
  cases op <;> simp [SV.arithmeticWord,arithmetic,meaning]

def widen (v : BitVec bits) : U :=
  if direct bits then v.setWidth 64 else extendValue (v.setWidth tempBits)

theorem widen_eq (v : BitVec bits) : widen v = imm v.toNat := by
  rw [imm, BitVec.ofNat_toNat]
  unfold widen
  split <;> rfl

def scale (w : Nat) (v : U) : U :=
  if unitWidth w then v else arithmetic scaleOp v (imm w)

theorem scale_eq (w key : Nat) : scale w (imm key) = imm (key * w) := by
  unfold scale unitWidth
  split
  next h => simp [beq_iff_eq.mp h]
  · exact (BitVec.ofNat_mul key w).symm

/-- The generated arithmetic is wrapping, including the multiplication
    before a negative bias. Require representability only when converting
    the final address to a natural number. -/
def adjust (plus minus : Build.Op) (upward : Bool) (skip : Nat → Bool)
    (dest base : Nat) (value : U) : U :=
  let delta := if upward then dest - base else base - dest
  if skip delta then value else arithmetic (if upward then plus else minus) value (imm delta)

theorem adjust_eq (dest base extra : Nat) :
    adjust .add .sub (decide (dest ≥ base)) (· == 0) dest base (imm (base + extra)) =
      imm (dest + extra) := by
  by_cases h : dest ≥ base
  · simp only [adjust,decide_eq_true h,↓reduceIte,beq_iff_eq]
    split
    next zero => rw [show dest = base by omega]
    · change imm (base + extra) + imm (dest - base) = _
      rw [imm, imm, ← BitVec.ofNat_add, show base + extra + (dest - base) = dest + extra by omega]
      rfl
  · simp only [adjust, decide_eq_false h, Bool.false_eq_true, ↓reduceIte, beq_iff_eq]
    rw [if_neg (show base - dest ≠ 0 by omega)]
    change imm (base + extra) - imm (base - dest) = _
    rw [show base + extra = dest + extra + (base - dest) by omega]
    unfold imm
    rw [BitVec.ofNat_add (dest+extra), BitVec.add_sub_cancel]

def scalar (start w first : Nat) (v : U) : U :=
  adjust positive negative (up start (origin first w)) skipBias start (origin first w) (scale w v)

def element (start w first : Nat) (v : U) : U :=
  adjust indexPositive indexNegative (indexUp (units start w) first)
    skipIndex (units start w) first v

theorem scalar_eq (start w first i : Nat) :
    scalar start w first (imm (first + i)) = imm (start + w * i) := by
  rw [scalar,scale_eq,Nat.add_mul,Nat.mul_comm i]
  exact adjust_eq start (first*w) (w*i)

theorem element_eq (start w first i : Nat) :
    element start w first (imm (first + i)) = imm (start / w + i) :=
  adjust_eq (start / w) first i

#print axioms sv_arithmetic
#print axioms widen_eq
#print axioms scale_eq
#print axioms adjust_eq
#print axioms scalar_eq
#print axioms element_eq
end Optimizer.Sir.Execution.Scatter.Index

namespace Optimizer.Sir.Execution.Scatter.Index
open Projected.Scatter Projected.Scatter.Build
variable {w count first start maxKey lane limit bytes k bits : Nat} {r : Split}

theorem imm_exact {n : Nat} (lt : n < 2^64) : (imm n).toNat = n := by
  rw [imm,BitVec.toNat_ofNat,Nat.mod_eq_of_lt lt]

/-- None denotes a packed scalar. Some e denotes an unpacked array
    with e bits per element. The static stores are bit addressed. -/
abbrev Shape := Option Nat

def legal (w start : Nat) : Shape → Prop
  | none => True
  | some e => e = w ∧ e ∣ start

def address (start w first : Nat) (v : U) : Shape → Nat
  | none => (scalar start w first v).toNat
  | some e => (element start w first v).toNat * e + elementBit

theorem unscaled_lt {n : Nat} (pos : 0 < w) (endFits : start + w * n < 2^64) :
    start / w + n < 2^64 := by
  have a := Nat.div_le_self start w
  have b := Nat.mul_le_mul_right n pos
  rw [Nat.one_mul] at b
  omega

theorem address_eq {shape : Shape} (pos : 0 < w)
    (fits : start + w * lane < 2^64) (ok : legal w start shape) :
    address start w first (imm (first + lane)) shape = start + w * lane := by
  cases shape with
  | none => rw [address,scalar_eq,imm_exact fits]
  | some e =>
    obtain ⟨rfl,aligned⟩ := ok
    rw [address,element_eq,imm_exact (unscaled_lt pos fits),Nat.add_mul,Nat.div_mul_cancel aligned,
      Nat.mul_comm lane,elementBit,Nat.add_zero]

def staticBit (start w first key : Nat) :=
  staticOffset start (relative w (laneIndex first key))

theorem static_eq (start w first i : Nat) :
    staticBit start w first (first+i) = start + w * i := by
  simp [staticBit,staticOffset,relative,laneIndex]

structure Prepared (w first start : Nat) (v : U) where
  offset : Option U
  index : Option U

def prepare (start w first : Nat) (v : U) (shapes : List Shape) : Prepared w first start v :=
  let arrays := shapes.map Option.isSome
  ⟨if needsScalar arrays then some (scalar start w first v) else none,
   if needsArray arrays then some (element start w first v) else none⟩

def Prepared.at? {v : U} (p : Prepared w first start v) : Shape → Option Nat
  | none => p.offset.map BitVec.toNat
  | some e => p.index.map fun i => i.toNat * e + elementBit

theorem prepare_at {t : List Shape} {s : Shape} (mem : s ∈ t) (v : U) :
    (prepare start w first v t).at? s = some (address start w first v s) := by
  cases s with
  | none =>
    have someScalar : needsScalar (t.map Option.isSome) = true :=
      List.any_eq_true.mpr ⟨false,List.mem_map.mpr ⟨none,mem,rfl⟩,rfl⟩
    simp [Prepared.at?,prepare,someScalar,address]
  | some e =>
    have someArray : needsArray (t.map Option.isSome) = true :=
      List.any_eq_true.mpr ⟨true,List.mem_map.mpr ⟨some e,mem,rfl⟩,rfl⟩
    simp [Prepared.at?,prepare,someArray,address]

theorem targets {t : List Shape} {s : Shape} (mem : s ∈ t) (ok : legal w start s)
    (a : Accepted limit maxKey first start w count bytes r) (bound : limit < 2^64)
    (inRange : lane < count) (v : BitVec bits) (selected : v.toNat = first + lane) :
    (prepare start w first (widen v) t).at? s =
      some (staticBit start w first v.toNat) := by
  have := (a.covers inRange).1
  have := a.fits
  rw [prepare_at mem,widen_eq,selected,static_eq,address_eq a.positive (by omega) ok]

-- 2^64 is reached during the multiply. A negative bias recovers an
-- in-bounds address for the second lane.
theorem wrap : (scalar 8 2 (2^63-1) (imm (2^63))).toNat = 10 := by decide

#print axioms imm_exact
#print axioms unscaled_lt
#print axioms address_eq
#print axioms static_eq
#print axioms prepare_at
#print axioms targets
#print axioms wrap
end Optimizer.Sir.Execution.Scatter.Index

namespace Optimizer.Sir.Execution.Scatter.Index
open Projected.Scatter Projected.Scatter.Build
variable {w count first start maxKey lane limit bytes k bits : Nat} {r : Split}

def enabled (g : Option Bool) := g.getD true

def combine (g : Option Bool) (rhs : Bool) : Option Bool :=
  match g with
  | none => some rhs
  | some lhs => some (andGate lhs rhs)

def condition (g : Option Bool) (first last maximum v : Nat) : Option Bool :=
  let c := if testLower first then combine g (Build.lower v first) else g
  if testUpper last maximum then combine c (Build.upper v last) else c

def peeledTest (g : Option Bool) (v key : Nat) : Bool :=
  enabled (combine g (exactKey v key))

variable {g : Option Bool} {v : Nat}

theorem combine_iff (b : Bool) : enabled (combine g b) = true ↔ enabled g = true ∧ b = true := by
  cases g <;> simp [combine,enabled,andGate]

theorem peeled_iff (key : Nat) : peeledTest g v key = true ↔ enabled g = true ∧ v = key := by
  rw [peeledTest, combine_iff, exactKey, beq_iff_eq]

theorem condition_iff (valid : v ≤ maxKey) :
    enabled (condition g first r.upper maxKey v) = true ↔ enabled g = true ∧ window first r v := by
  unfold condition testUpper testLower
  split <;> split <;> simp only [combine_iff,Build.upper,Build.lower,decide_eq_true_eq,window] <;>
    simp only [bne_iff_ne] at * <;> grind

theorem absent_iff :
    condition g first r.upper maxKey v = none ↔
      g = none ∧ first = 0 ∧ r.upper = maxKey := by
  unfold condition testUpper testLower
  split <;> split <;> cases g <;> simp_all [combine]

theorem branch_iff :
    branch (condition g first r.upper maxKey v) = false ↔
      g = none ∧ first = 0 ∧ r.upper = maxKey := by
  rw [← absent_iff (v := v)]
  simp [branch]

theorem first_match {xs : List Nat} :
    xs.find? (peeledTest g v) = some k ↔ enabled g = true ∧ k = v ∧ v ∈ xs := by
  induction xs with
  | nil => simp
  | cons a xs ih =>
    rw [List.find?_cons]
    split
    next ok =>
      obtain ⟨h,rfl⟩ := (peeled_iff a).mp ok
      simp [h,eq_comm]
    next bad =>
      rw [ih, List.mem_cons]
      rw [← Bool.not_eq_true,peeled_iff] at bad
      grind

inductive Path where
  | dynamic
  | peeled (key : Nat)
  | skip
  deriving DecidableEq, Repr

/-- If the optional condition was elided the builder already put the
    dynamic stores at the end of the head. Otherwise the negative branch
    falls through the per-key decisions in order. -/
def choose (g : Option Bool) (first maximum v : Nat) (r : Split) : Path :=
  let c := condition g first r.upper maximum v
  if !branch c || enabled c then .dynamic
  else match r.peeled.find? (peeledTest g v) with
       | some n => .peeled n
       | none => .skip

theorem choose_dynamic (valid : v ≤ maxKey) :
    choose g first maxKey v r = .dynamic ↔ enabled g = true ∧ window first r v := by
  rw [← condition_iff valid]
  unfold choose
  cases condition g first r.upper maxKey v with
  | none => simp [enabled,branch]
  | some yes =>
    cases yes
    · simp [enabled,branch]
      split <;> simp
    · simp [enabled,branch]

theorem choose_peeled (a : Accepted limit maxKey first start w count bytes r) (valid : v ≤ maxKey) :
    choose g first maxKey v r = .peeled k ↔ enabled g = true ∧ k = v ∧ v ∈ r.peeled := by
  rw [← first_match]
  have dyn := choose_dynamic (g := g) (first := first) (r := r) valid
  unfold choose at *
  dsimp only at *
  split
  next hit =>
    have inside := (dyn.mp (if_pos hit)).2
    simp only [first_match]
    exact iff_of_false (by simp) fun h => a.disjoint h.2.2 inside
  · cases r.peeled.find? (peeledTest g v) <;> simp

theorem choose_skip (a : Accepted limit maxKey first start w count bytes r) (valid : v ≤ maxKey) :
    choose g first maxKey v r = .skip ↔
      ¬ (enabled g = true ∧ ∃ i, i < count ∧ first + i = v) := by
  rw [← a.exact_keys]
  have d := choose_dynamic (g := g) (first := first) (r := r) valid
  have s := choose_peeled (g := g) (k := v) a valid
  cases h : choose g first maxKey v r with
  | skip => rw [h] at d s; simp at d s; grind
  | dynamic => exact iff_of_false (by simp) (fun e => e ⟨(d.mp h).1,Or.inl (d.mp h).2⟩)
  | peeled k =>
    obtain ⟨gate,_,mem⟩ := (choose_peeled a valid).mp h
    exact iff_of_false (by simp) (fun e => e ⟨gate,Or.inr mem⟩)

#print axioms combine_iff
#print axioms peeled_iff
#print axioms condition_iff
#print axioms absent_iff
#print axioms branch_iff
#print axioms first_match
#print axioms choose_dynamic
#print axioms choose_peeled
#print axioms choose_skip
end Optimizer.Sir.Execution.Scatter.Index

namespace Optimizer.Sir.Execution.Scatter.Index
open Projected.Scatter Projected.Scatter.Build
variable {w count first start maxKey lane limit bytes k bits : Nat} {r : Split}

variable {g : Option Bool}

def generated (g : Option Bool) (first maxKey start w : Nat) (r : Split)
    (v : BitVec bits) (destinations : List Shape) (shape : Shape) : Option Nat :=
  match choose g first maxKey v.toNat r with
  | .dynamic => (prepare start w first (widen v) destinations).at? shape
  | .peeled key => some (staticBit start w first key)
  | .skip => none

def selected (g : Option Bool) (first count value : Nat) : Option Nat :=
  if enabled g ∧ first ≤ value ∧ value < first + count then some (value - first) else none

theorem selected_iff (v : Nat) :
    selected g first count v = some lane ↔
      enabled g ∧ lane < count ∧ first + lane = v := by
  unfold selected
  split <;> simp only [Option.some.injEq,reduceCtorEq] <;> grind

theorem selected_none (v : Nat) :
    selected g first count v = none ↔ ¬ (enabled g ∧ ∃ i, i < count ∧ first + i = v) := by
  constructor
  · rintro h ⟨on,i,hi,e⟩
    have eq := (selected_iff v).mpr ⟨on,hi,e⟩
    rw [h] at eq
    contradiction
  · intro h
    cases e : selected g first count v with
    | none => rfl
    | some i =>
      obtain ⟨on,hi,z⟩ := (selected_iff v).mp e
      exact (h ⟨on,i,hi,z⟩).elim

theorem generated_eq {t : List Shape} {s : Shape} (mem : s ∈ t) (ok : legal w start s)
    (a : Accepted limit maxKey first start w count bytes r) (bound : limit < 2^64)
    (v : BitVec bits) (valid : v.toNat ≤ maxKey) :
    generated g first maxKey start w r v t s =
      (selected g first count v.toNat).map (fun i => start + w * i) := by
  unfold generated
  cases choice : choose g first maxKey v.toNat r with
  | skip =>
    rw [(selected_none _).mpr ((choose_skip a valid).mp choice)]
    rfl
  | dynamic =>
    obtain ⟨on,h⟩ := (choose_dynamic valid).mp choice
    obtain ⟨i,lt,eq⟩ := a.exact_keys.mp (Or.inl h)
    rw [(selected_iff _).mpr ⟨on,lt,eq⟩,targets mem ok a bound lt v eq.symm,←eq,static_eq]
    rfl
  | peeled key =>
    obtain ⟨on,rfl,mem⟩ := (choose_peeled a valid).mp choice
    obtain ⟨i,lt,eq⟩ := a.exact_keys.mp (Or.inr mem)
    rw [(selected_iff _).mpr ⟨on,lt,eq⟩,←eq]
    exact congrArg some (static_eq start w first i)

theorem selector_valid (v : BitVec bits) : v.toNat ≤ 2^bits - 1 := by
  have := v.isLt
  omega

theorem all_addresses {t : List Shape} (legalShapes : ∀ s ∈ t, legal w start s)
    (pos : 0 < w) (bound : limit < 2^64)
    (plan : plan? limit (2^bits-1) first start w count = some r)
    (v : BitVec bits) (g : Option Bool) :
    ∀ s ∈ t, generated g first (2^bits-1) start w r v t s =
      (selected g first count v.toNat).map (fun i => start + w * i) := by
  obtain ⟨_,a⟩ := plan_accepted pos plan
  exact fun s mem => generated_eq mem (legalShapes s mem) a bound v (selector_valid v)

#print axioms selected_iff
#print axioms selected_none
#print axioms generated_eq
#print axioms selector_valid
#print axioms all_addresses
end Optimizer.Sir.Execution.Scatter.Index
