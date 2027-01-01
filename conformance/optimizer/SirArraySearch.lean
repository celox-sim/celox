import SirSubgraph
import SvNumeric

namespace Optimizer.Sir.Execution.ArraySearch
open Count
variable {n : Nat}

def clear (x : BitVec n) := x &&& (x - 1#n)
def nz (x : BitVec n) := decide (x ≠ 0)

/-- The carry in x + (-1) is set exactly above the lowest set bit. -/
theorem carry (x : BitVec n) {j : Nat} (h : j ≤ n) :
    BitVec.carry j x (BitVec.allOnes n) false = decide (first x < j) := by
  induction j with
  | zero => simp
  | succ j ih =>
    rw [BitVec.carry_succ,ih (by omega)]
    have lt : j < n := by omega
    rcases Nat.lt_trichotomy j (first x) with a|a|a
    · rw [before x a]
      simp [lt,show ¬first x < j by omega,
        show ¬first x < j+1 by omega]
    · subst j; simp [lt,hit x lt]
    · simp [lt,a,show first x < j+1 by omega]

theorem cleared (x : BitVec n) {j : Nat} (h : j < n) :
    (clear x).getLsbD j = (x.getLsbD j && decide (first x < j)) := by
  rw [clear,BitVec.getLsbD_and,BitVec.sub_eq_add_neg,BitVec.neg_one_eq_allOnes,
    BitVec.getLsbD_add h,carry x (by omega),BitVec.getLsbD_allOnes,decide_eq_true h]
  cases x.getLsbD j <;> cases decide (first x < j) <;> rfl

theorem valid (x : BitVec n) (h : x ≠ 0) : first x < n := by
  simpa [first,Nat.mod_eq_of_lt Nat.lt_two_pow_self] using
    BitVec.lt_def.mp (BitVec.ctz_lt_iff_ne_zero.mpr h)

theorem progress (x : BitVec n) (h : x ≠ 0) :
    n - first (clear x) < n - first x := by
  have lt := valid x h
  by_cases done : first (clear x) = n
  · omega
  have le := bound (clear x)
  have few := hit (clear x) (by omega)
  rw [cleared x (by omega),Bool.and_eq_true,decide_eq_true_eq] at few
  omega

theorem witness (x : BitVec n) :
    nz x = true ↔ ∃ j < n, x.getLsbD j = true := by
  rw [nz,decide_eq_true_eq]
  constructor
  · exact fun h => ⟨_,valid x h,hit _ (valid x h)⟩
  · rintro ⟨j,_,set⟩ rfl
    simp at set

theorem step (x y : BitVec n) (h : x ≠ 0) :
    nz (x &&& y) = (y.getLsbD (first x) || nz (clear x &&& y)) := by
  apply Bool.eq_iff_iff.mpr
  rw [witness,Bool.or_eq_true,witness]
  constructor
  · rintro ⟨j,lt,set⟩
    rw [BitVec.getLsbD_and,Bool.and_eq_true] at set
    rcases Nat.lt_trichotomy j (first x) with a|a|a
    · simp [before x a] at set
    · exact .inl (a ▸ set.2)
    · exact .inr ⟨j,lt,by simp [cleared x lt,a,set]⟩
  · rintro (found|⟨j,lt,both⟩)
    · exact ⟨first x,valid x h,by simp [found,hit x (valid x h)]⟩
    · simp only [BitVec.getLsbD_and,cleared x lt,Bool.and_eq_true] at both
      exact ⟨j,lt,by simp [both]⟩

theorem eager (outer flags gate tests : BitVec n) :
    nz (outer &&& (flags ||| gate &&& tests)) =
      (nz (outer &&& flags) || nz (outer &&& gate &&& tests)) := by
  apply Bool.eq_iff_iff.mpr
  rw [witness,Bool.or_eq_true,witness,witness]
  simp only [BitVec.getLsbD_and,BitVec.getLsbD_or,Bool.and_eq_true,Bool.or_eq_true]
  grind

#print axioms carry
#print axioms cleared
#print axioms valid
#print axioms progress
#print axioms witness
#print axioms step
#print axioms eager
end Optimizer.Sir.Execution.ArraySearch

namespace Optimizer.Sir.Execution.ArraySearch
open Count
variable {n e : Nat}

def known (v : BitVec n) : Word n := ⟨v,0⟩
def reduce (x : Word n) := SV.logical true x (known (0#1))
def compare (x : Word e) (v : BitVec e) :=
  (SV.eqWord .logical x (known v)).word

theorem compare_ok (x r : BitVec e) :
    compare (known x) r = flag (x == r) := by
  simp [compare,known,SV.eqWord,SV.mismatches,SV.ambiguous,BitVec.xor_eq_zero_iff]
  by_cases same : x = r
  · simp [same];rfl
  · simp [same,beq_eq_false_iff_ne.mpr same];rfl

theorem reduce_ok (x : BitVec n) : reduce (known x) = flag (nz x) := by
  by_cases h : x = 0#n <;> simp [reduce,known,SV.logical,nz,h] <;> rfl

theorem and_ok (x y : BitVec n) : SV.andWord (known x) (known y) = known (x &&& y) := by
  simp [known,SV.andWord]
theorem or_ok (x y : BitVec n) : SV.orWord (known x) (known y) = known (x ||| y) := by
  simp [known,SV.orWord]

/-- A column puts the comparison of element zero at the least
    significant end. Static and dynamic offsets are measured in bits. -/
structure Array (e : Nat) where
  address : Nat
  narrow : e ≤ 64

namespace Array
variable (a : Array e) (mem : Memory)
def lane (j : Nat) := (load mem a.address (j * e) e).payload
def get (j : Nat) :=
  let raw := load mem a.address (j * e) e
  if e ≤ 64 then known raw.payload else raw

def column (n : Nat) (r : BitVec e) : Word n :=
  let eq := fun i => compare (a.get mem (Projected.ArraySearch.lane n (n-1-i))) r
  ⟨pack n (fun i => (eq i).payload.getLsbD 0),pack n (fun i => (eq i).mask.getLsbD 0)⟩

def columns (n : Nat) : List (BitVec e) → Word n
  | [] => known 0
  | r :: keys => SV.orWord (a.column mem n r) (columns n keys)

def tests (n : Nat) (keys : List (BitVec e)) :=
  pack n fun i => keys.any fun v => a.lane mem i == v

theorem read_known (j : Nat) : a.get mem j = known (a.lane mem j) := by
  simp [get,lane,a.narrow]

theorem bit (f : Nat → Bool) {i : Nat} (h : i < n) : (pack n f).getLsbD i = f i := by
  unfold pack
  rw [BitVec.getLsbD_setWidth,BitVec.getLsbD_ofBoolListLE]
  simp [h,List.getD]

theorem test (keys : List (BitVec e)) {i : Nat} (h : i < n) :
    (a.tests mem n keys).getLsbD i = (keys.any fun v => a.lane mem i == v) :=
  bit _ h

theorem convert (n : Nat) (keys : List (BitVec e)) :
    a.columns mem n keys = known (a.tests mem n keys) := by
  induction keys with
  | nil =>
    simp only [columns,known,tests,Word.mk.injEq,and_true]
    ext i hi
    rw [← BitVec.getLsbD_eq_getElem hi,← BitVec.getLsbD_eq_getElem hi,bit _ hi]
    simp
  | cons v keys ih =>
    have col : a.column mem n v = known (a.tests mem n [v]) := by
      simp only [column,read_known,compare_ok]
      simp only [known,Word.mk.injEq]
      constructor <;> ext i hi <;>
        rw [← BitVec.getLsbD_eq_getElem hi,← BitVec.getLsbD_eq_getElem hi,bit _ hi]
      · rw [test _ _ _ hi,Projected.ArraySearch.array_lane,show n-1-(n-1-i) = i by omega]
        simp only [List.any_cons,List.any_nil,Bool.or_false]
        cases a.lane mem i == v <;> rfl
      · simp [flag]
    rw [columns,ih,col,or_ok]
    apply congrArg known
    ext i hi
    rw [← BitVec.getLsbD_eq_getElem hi,← BitVec.getLsbD_eq_getElem hi,BitVec.getLsbD_or,
      test _ _ _ hi,test _ _ _ hi,test _ _ _ hi]
    simp

#print axioms read_known
#print axioms test
#print axioms convert
end Array
#print axioms compare_ok
#print axioms reduce_ok
#print axioms and_ok
#print axioms or_ok
end Optimizer.Sir.Execution.ArraySearch

namespace Optimizer.Sir.Execution.ArraySearch
open Count
open Dispatch (Slot)
open CaseSplit (resize)
variable {w : Nat → Nat} {n e k : Nat}

/-- In this source grammar the mask operands have explicit two-state
    leaves. Even a caller passing X or Z is covered. -/
def bits (v : Word n) := (Alu.toTwoState n v).payload
def active (a b : Word n) := SV.andWord (known (bits a)) (known (bits b))

structure Source (w : Nat → Nat) (n e : Nat) where
  array : Array e
  outer : Slot w n
  gate : Slot w n
  flags : Option (Slot w n)
  dst : Slot w 1

namespace Source
variable (a : Source w n e) (s : Frame w)

def fast := match a.flags with
  | some f => nz (bits (a.outer.read s) &&& bits (f.read s))
  | none => false
def initial := bits (a.outer.read s) &&& bits (a.gate.read s)

def result (keys : List (BitVec e)) :=
  a.fast s || nz (a.initial s &&& a.array.tests s.world n keys)

def eval (m : Memory) (keys : List (BitVec e)) (x g f : Word n) :=
  reduce (SV.andWord (known (bits x))
    (SV.orWord (known (bits f)) (SV.andWord (known (bits g)) (a.array.columns m n keys))))

/-- Denotation of the eager expression, with one packed column per key.
    No instruction inside the expression can change the memory version. -/
def expr (keys : List (BitVec e)) : Instruction w :=
  .pureOp a.dst.reg ([a.outer.reg,a.gate.reg] ++ a.flags.toList.map Slot.reg)
    fun _ m vs => resize a.dst.fit.symm (match vs with
      | [x,g,f] => a.eval m keys (Alu.atWidth n x) (Alu.atWidth n g) (Alu.atWidth n f)
      | [x,g] => a.eval m keys (Alu.atWidth n x) (Alu.atWidth n g) (known 0)
      | _ => known 0)

theorem decode (r : Slot w n) :
    Alu.atWidth n ⟨w r.reg,s.regs r.reg⟩ = r.read s := by
  simp [Alu.atWidth,r.fit,Slot.read,resize]

theorem compute (keys : List (BitVec e)) (sg : Nat → Bool) :
    body false sg [a.expr keys] s = ([],a.dst.set s (flag (a.result s keys)),none) := by
  cases h : a.flags <;>
    simp only [expr,h,Option.toList_none,Option.toList_some,List.map_nil,List.map_cons,
      List.cons_append,List.nil_append,body,execute,operands,decode,Slot.set,eval,
      Array.convert,and_ok,or_ok,reduce_ok,eager,result,fast,initial]
  · simp [bits,Alu.toTwoState,known,nz]

#print axioms compute
end Source

def unary (d : Slot w k) (r : Slot w n) (f : Word n → Word k) :=
  Alu.unary w d.reg r.reg fun v => resize d.fit.symm (f (resize r.fit v))

theorem one (d : Slot w k) (r : Slot w n) (f : Word n → Word k)
    (s : Frame w) (sg : Nat → Bool) : execute false sg (unary d r f) s =
      ([],d.set s (f (r.read s)),none) := by rw [unary,Alu.unary_value]; rfl

def loadLane (d : Slot w e) (index : Slot w k) (a : Array e) : Instruction w :=
  .pureOp d.reg [index.reg] fun _ m vs =>
    resize d.fit.symm (match vs with
      | [v] => a.get m v.word.payload.toNat
      | _ => known 0)

theorem loaded (d : Slot w e) (index : Slot w k) (a : Array e)
    (s : Frame w) (sg : Nat → Bool) :
    execute false sg (loadLane d index a) s =
      ([],d.set s (known (a.lane s.world (index.read s).payload.toNat)),none) := by
  have raw {i j : Nat} (fit : i = j) (v : Word i) :
      (resize fit v).payload.toNat = v.payload.toNat := by cases fit;rfl
  simp only [loadLane,execute,operands,List.map_cons,List.map_nil,Slot.set,
    Slot.read,raw,Array.read_known]

#print axioms one
#print axioms loaded
end Optimizer.Sir.Execution.ArraySearch
