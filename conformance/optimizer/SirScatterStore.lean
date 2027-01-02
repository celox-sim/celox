import SirLogic
import SirPacking
import SirScatterIndex
import SvNumeric

namespace Optimizer.Sir.Execution.Scatter.Group
open Projected.Scatter Projected.Scatter.Build Index
open Coalesce (cat concat cat_bit)
open Sccp (cut)
variable {rootWidth w count first start maxKey lane limit bytes k bits baseStart : Nat}
  {r : Split} {g : Option Bool} {v : BitVec bits} {root : Word rootWidth} {value : Word w}

def clear (v : BitVec bits) : Word bits := ⟨v,0⟩

def test (v : BitVec bits) (key : Nat) : Word 1 :=
  (SV.eqWord .logical (clear v) (clear (BitVec.ofNat bits key))).word

theorem test_eq (fits : k < 2^bits) (v : BitVec bits) :
    test v k = Logic.bit (v.toNat == k) := by
  have e : v = BitVec.ofNat bits k ↔ v.toNat = k := by
    rw [← BitVec.toNat_inj, BitVec.toNat_ofNat, Nat.mod_eq_of_lt fits]
  simp [test,SV.eqWord,SV.mismatches,SV.ambiguous,clear,BitVec.xor_eq_zero_iff,e]
  by_cases same : v.toNat = k
  · simp [same]; rfl
  · simp [same,beq_eq_false_iff_ne.mpr same]; rfl

def guarded (g : Option Bool) (yes no : Word w) :=
  match g with
  | none => yes
  | some b => mux (Logic.bit b) yes no

def sourceLane (g : Option Bool) (v : BitVec bits) (key : Nat) (value base : Word w) :=
  guarded g (mux (test v key) value base) base

theorem mux_bit (a b : Word w) (on : Bool) :
    mux (Logic.bit on) a b = if on then a else b := by
  cases on <;> rfl

theorem guarded_eq (g : Option Bool) (x y : Word w) :
    guarded g x y = if enabled g then x else y := by
  cases g
  · rfl
  · exact mux_bit _ _ _

theorem lane_eq (fits : k < 2^bits) (g : Option Bool) (v : BitVec bits) (x y : Word w) :
    sourceLane g v k x y = if enabled g = true ∧ k = v.toNat then x else y := by
  rw [sourceLane,test_eq fits,guarded_eq,mux_bit]
  simp only [beq_iff_eq]
  split <;> split <;> grind

def piece (g : Option Bool) (v : BitVec bits) (first baseStart : Nat)
    (root : Word rootWidth) (value : Word w) (i : Nat) : Value :=
  ⟨w,sourceLane g v (first + i) value (cut w (baseStart + w * i) root)⟩

def packed (g : Option Bool) (v : BitVec bits) (first baseStart : Nat)
    (root : Word rootWidth) (value : Word w) (count : Nat) :=
  concat (((List.range count).map (piece g v first baseStart root value)).reverse)

theorem packed_succ (g : Option Bool) (v : BitVec bits) (first baseStart : Nat)
    (root : Word rootWidth) (value : Word w) (n : Nat) :
    packed g v first baseStart root value (n+1) =
      cat (packed g v (first+1) (baseStart+w) root value n) (piece g v first baseStart root value 0) := by
  have e : piece g v first baseStart root value ∘ Nat.succ =
      piece g v (first+1) (baseStart+w) root value := by
    funext i
    simp only [Function.comp_apply,piece,Nat.mul_succ]
    rw [show first+i.succ = first+1+i by omega, show baseStart+(w*i+w) = baseStart+w+w*i by omega]
  simp [packed,List.range_succ_eq_map,e,concat]

#print axioms test_eq
#print axioms mux_bit
#print axioms guarded_eq
#print axioms lane_eq
#print axioms packed_succ
end Optimizer.Sir.Execution.Scatter.Group

namespace Optimizer.Sir.Execution.Scatter.Group
open Projected.Scatter Projected.Scatter.Build Index
open Coalesce (cat concat cat_bit)
open Sccp (cut)
variable {rootWidth w count first start maxKey lane limit bytes k bits baseStart : Nat}
  {r : Split} {g : Option Bool} {v : BitVec bits} {root : Word rootWidth} {value : Word w}

variable {i j : Nat}

theorem packed_bit (g : Option Bool) (v : BitVec bits) (root : Word rootWidth) (value : Word w)
    (baseStart : Nat) (inRange : i < count) (within : j < w) (fit : first + count ≤ 2^bits) :
    unpack (packed g v first baseStart root value count).word (w*i+j) =
      if enabled g ∧ first + i = v.toNat then unpack value j else unpack root (baseStart+(w*i+j)) := by
  induction count generalizing first baseStart i with
  | zero => omega
  | succ count ih =>
    rw [packed_succ,cat_bit]
    cases i with
    | zero =>
      simp only [piece, Nat.mul_zero, Nat.zero_add, Nat.add_zero, within, ↓reduceIte]
      rw [lane_eq (by omega)]
      split <;> simp [Packing.cut_bit _ _ within]
    | succ i =>
      have lt : i < count := by omega
      have width : (piece g v first baseStart root value 0).width = w := rfl
      rw [Nat.mul_succ,if_neg (by omega),width,show w*i+w+j-w = w*i+j by omega,
        ih (baseStart+w) lt (first := first+1) (by omega)]
      rw [show first+1+i = first+i.succ by omega, show baseStart+w+(w*i+j) = baseStart+(w*i+w+j) by omega]

/-- Reusing the entire source is a special case of a slice. -/
def baseCopy (n baseStart : Nat) (root : Word rootWidth) : Word n :=
  if fromRoot baseStart && entire n rootWidth then
    ⟨root.payload.setWidth n,root.mask.setWidth n⟩
  else cut n baseStart root

theorem copy_bit (root : Word rootWidth) (baseStart : Nat) (inside : i < count) :
    unpack (baseCopy count baseStart root) i = unpack root (baseStart+i) := by
  unfold baseCopy
  split
  next same =>
    simp [fromRoot,entire] at same
    obtain ⟨rfl,rfl⟩ := same
    simp
  · exact Packing.cut_bit _ _ inside

def patchBit (g : Option Bool) (v : BitVec bits) (first count : Nat) (value : Word w)
    (old : Nat → Cell) (i : Nat) :=
  match selected g first count v.toNat with
  | none => old i
  | some n => if w*n ≤ i ∧ i < w*n + w then unpack value (i - w*n) else old i

theorem lane_unique (within : j < w) {n : Nat} :
    (w*n ≤ w*i+j ∧ w*i+j < w*n+w) ↔ n = i := by
  constructor
  · rintro ⟨a,b⟩
    rcases Nat.lt_trichotomy n i with lt|eq|gt
    · have := Nat.mul_le_mul_left w (Nat.succ_le_of_lt lt)
      rw [Nat.mul_succ] at this
      omega
    · exact eq
    · have := Nat.mul_le_mul_left w (Nat.succ_le_of_lt gt)
      rw [Nat.mul_succ] at this
      omega
  · rintro rfl
    omega

theorem patch_bit (g : Option Bool) (v : BitVec bits) (value : Word w) (old : Nat → Cell)
    (first : Nat) (inRange : i < count) (within : j < w) :
    patchBit g v first count value old (w*i+j) =
      if enabled g ∧ first+i = v.toNat then unpack value j else old (w*i+j) := by
  unfold patchBit
  cases e : selected g first count v.toNat with
  | none =>
    rw [selected_none] at e
    rw [if_neg (by exact fun h => e ⟨h.1,i,inRange,h.2⟩)]
  | some n =>
    obtain ⟨ok,lt,eq⟩ := (selected_iff _).mp e
    simp only [lane_unique within,ok,true_and]
    split
    next same =>
      subst n
      simp [eq]
    next diff =>
      rw [if_neg (by omega)]

theorem value_eq (g : Option Bool) (v : BitVec bits) (root : Word rootWidth) (value : Word w)
    (baseStart : Nat) (pos : 0 < w) (fit : first + count ≤ 2^bits) (inside : i < w*count) :
    unpack (packed g v first baseStart root value count).word i =
      patchBit g v first count value (unpack (baseCopy (w*count) baseStart root)) i := by
  have hi : i/w < count := (Nat.div_lt_iff_lt_mul pos).mpr (by rwa [Nat.mul_comm])
  have hj := Nat.mod_lt i pos
  have e : w*(i/w)+i%w = i := by rw [Nat.add_comm,Nat.mod_add_div]
  have a := packed_bit g v root value baseStart hi hj fit
  have b := patch_bit g v value (unpack (baseCopy (w*count) baseStart root)) first hi hj
  rw [e] at a b
  rw [a,b,copy_bit root baseStart inside]

#print axioms packed_bit
#print axioms copy_bit
#print axioms lane_unique
#print axioms patch_bit
#print axioms value_eq
end Optimizer.Sir.Execution.Scatter.Group

namespace Optimizer.Sir.Execution.Scatter.Group
open Projected.Scatter Projected.Scatter.Build Index
open Coalesce (cat concat cat_bit)
open Sccp (cut)
variable {rootWidth w count first start maxKey lane limit bytes k bits baseStart : Nat}
  {r : Split} {g : Option Bool} {v : BitVec bits} {root : Word rootWidth} {value : Word w}

/-- a is the canonical storage object, shared by aliases. -/
structure Destination where
  a : Nat
  shape : Shape

def write (targets : List Destination) (m : Memory) (start n : Nat) (data : Nat → Cell) :=
  targets.foldl (fun mem t => store mem t.a start n data) m

theorem write_cells (targets : List Destination) (m : Memory) (start n : Nat) (data : Nat → Cell)
    (a j : Nat) :
    write targets m start n data a j =
      if a ∈ targets.map Destination.a ∧ start ≤ j ∧ j < start + n
      then data (j-start) else m a j := by
  induction targets generalizing m with
  | nil => simp [write]
  | cons t ts ih =>
    change write ts (store m t.a start n data) start n data a j = _
    rw [ih,List.map_cons]
    simp only [store,List.mem_cons]
    split <;> split <;> grind

def edits (ts : List Destination) (m : Memory) (whereAt : Shape → Option Nat) (value : Word w) :=
  ts.foldl (fun mem t =>
    match whereAt t.shape with
    | none => mem
    | some k => store mem t.a k w (unpack value)) m

def update (ts : List Destination) (m : Memory) (atBit : Option Nat) (value : Word w) :=
  match atBit with
  | none => m
  | some i => write ts m i w (unpack value)

theorem edits_same {ts : List Destination} {whereAt : Shape → Option Nat} {atBit : Option Nat}
    (same : ∀ s ∈ ts.map Destination.shape, whereAt s = atBit)
    (m : Memory) (value : Word w) :
    edits ts m whereAt value = update ts m atBit value := by
  induction ts generalizing m with
  | nil => cases atBit <;> rfl
  | cons t ts ih =>
    rw [List.map_cons] at same
    have head := same _ List.mem_cons_self
    have tail := ih (fun s mem => same s (List.mem_cons_of_mem t.shape mem))
    unfold edits
    rw [List.foldl_cons,head]
    cases atBit with
    | none => exact tail m
    | some k => exact tail (store m t.a k w (unpack value))

variable {ts : List Destination} {i : Nat}

theorem selected_end (e : selected g first count v.toNat = some i) (w : Nat) : w*i+w ≤ w*count := by
  have lt := ((selected_iff _).mp e).2.1
  simpa [Nat.mul_succ] using Nat.mul_le_mul_left w (Nat.succ_le_of_lt lt)

theorem update_cells (ts : List Destination) (m : Memory) (base : Nat → Cell)
    (g : Option Bool) (v : BitVec bits) (value : Word w) (first start count a j : Nat) :
    update ts (write ts m start (w*count) base)
      ((selected g first count v.toNat).map (fun i => start + w*i)) value a j =
      if a ∈ ts.map Destination.a ∧ start ≤ j ∧ j < start + w*count
      then patchBit g v first count value base (j-start) else m a j := by
  unfold patchBit
  cases e : selected g first count v.toNat with
  | none => exact write_cells _ _ _ _ _ _ _
  | some i =>
    have := selected_end e w
    simp only [Option.map_some,update,write_cells]
    rw [show j - (start + w*i) = j - start - w*i by omega]
    split <;> split <;> grind

def original (ts : List Destination) (m : Memory) (g : Option Bool)
    (v : BitVec bits) (first start baseStart count : Nat) (root : Word rootWidth) (value : Word w) :=
  write ts m start (w*count) (unpack (packed g v first baseStart root value count).word)

def rewritten (ts : List Destination) (m : Memory) (g : Option Bool)
    (v : BitVec bits) (first start baseStart count : Nat) (root : Word rootWidth) (value : Word w)
    (r : Split) :=
  let head := write ts m start (w*count) (unpack (baseCopy (w*count) baseStart root))
  edits ts head (generated g first (2^bits-1) start w r v (ts.map Destination.shape)) value

/-- All cells of the final memory, including mask planes, for any
    initial memory and any alias multiplicity. These contiguous stores
    have empty capture and trigger lists. -/
theorem all_inputs (legalShapes : ∀ s ∈ ts.map Destination.shape, legal w start s)
    (pos : 0 < w) (bound : limit < 2^64)
    (fit : first + count ≤ 2^bits)
    (plan : plan? limit (2^bits-1) first start w count = some r)
    (m : Memory) (g : Option Bool) (v : BitVec bits) (baseStart : Nat)
    (root : Word rootWidth) (value : Word w) :
    original ts m g v first start baseStart count root value =
      rewritten ts m g v first start baseStart count root value r := by
  unfold original rewritten
  rw [edits_same (all_addresses legalShapes pos bound plan v g)]
  funext a j
  rw [write_cells,update_cells]
  split
  next h => exact value_eq g v root value baseStart pos fit (by omega)
  · rfl

#print axioms write_cells
#print axioms edits_same
#print axioms selected_end
#print axioms update_cells
#print axioms all_inputs
end Optimizer.Sir.Execution.Scatter.Group

namespace Optimizer.Sir.Execution.Scatter.Group
open Projected.Scatter Projected.Scatter.Build Index
open Coalesce (cat concat cat_bit)
open Sccp (cut)
variable {rootWidth w count first start maxKey lane limit bytes k bits baseStart : Nat}
  {r : Split} {g : Option Bool} {v : BitVec bits} {root : Word rootWidth} {value : Word w}

namespace Examples

def both : List Destination := [⟨2,none⟩,⟨9,some 8⟩,⟨2,none⟩]
def splitAtFour : Split := ⟨4,[5]⟩
def baseWord : Word 32 := ⟨0x44332211,0⟩
def laneWord : Word 8 := ⟨0x95,0x81⟩

def sample (g : Option Bool) (v : BitVec 3) : Memory :=
  rewritten both (fun _ _ => ⟨false,false⟩) g v 2 8 0 4 baseWord laneWord splitAtFour

end Examples
open Examples

theorem mixed_plan : plan? 1000 7 2 8 8 4 = some splitAtFour := by decide

theorem mixed (m : Memory) (g : Option Bool) (v : BitVec 3) (baseWord : Word 32) (laneWord : Word 8) :
    original both m g v 2 8 0 4 baseWord laneWord =
      rewritten both m g v 2 8 0 4 baseWord laneWord splitAtFour := by
  apply all_inputs (limit := 1000) _ (by decide) (by decide) (by decide) mixed_plan
  simp [both,legal]

theorem repeated_scalar : load (sample none 3) 2 8 32 = ⟨0x44339511,0x00008100⟩ := by decide
theorem array_peeled : load (sample (some true) 5) 9 8 32 = ⟨0x95332211,0x81000000⟩ := by decide
theorem disabled : load (sample (some false) 3) 2 8 32 = baseWord := by decide
theorem outside : load (sample none 1) 9 8 32 = baseWord := by decide

#print axioms mixed_plan
#print axioms mixed
#print axioms repeated_scalar
#print axioms array_peeled
#print axioms disabled
#print axioms outside
end Optimizer.Sir.Execution.Scatter.Group
