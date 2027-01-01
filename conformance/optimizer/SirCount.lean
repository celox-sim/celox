import SirDispatch
import SirGuardedTransfer
import SirIndexed

/- SystemVerilog has no CLZ/CTZ operator here. These are the target
   SIR unary operations. The source computes a priority by a chain
   of conditional assignments, including the no-match sentinel. -/
namespace Optimizer.Sir.Execution.Count
variable {n : Nat}

def first (x : BitVec n) := x.ctz.toNat

theorem bound (x : BitVec n) : first x ≤ n := by
  have h := BitVec.le_def.mp (BitVec.clz_le (x := x.reverse))
  simpa [first,BitVec.ctz,Nat.mod_eq_of_lt Nat.lt_two_pow_self] using h

theorem before (x : BitVec n) {i : Nat} (h : i < first x) : x.getLsbD i = false :=
  BitVec.getLsbD_false_of_lt_ctz h

theorem hit (x : BitVec n) (h : first x < n) : x.getLsbD (first x) = true := by
  apply BitVec.getLsbD_true_ctz_of_ne_zero
  apply BitVec.ctz_lt_iff_ne_zero.mp
  apply BitVec.lt_def.mpr
  simpa [Nat.mod_eq_of_lt Nat.lt_two_pow_self] using h

def priority (x : BitVec n) (guarded : Bool) : Nat → Nat
  | 0 => n
  | j+1 =>
    let last := priority x guarded j
    let i := if guarded then j else n - 1 - j
    if x.getLsbD i && (!guarded || last == n) then i else last

/-- A guarded assignment can update the answer only while it is
    still the no-match sentinel. -/
theorem forward (x : BitVec n) (j : Nat) (hj : j ≤ n) :
    priority x true j = if first x < j then first x else n := by
  induction j with
  | zero => simp [priority]
  | succ j ih =>
    rw [priority,ih (by omega)]
    rcases Nat.lt_trichotomy (first x) j with lt | eq | gt
    · have ne : first x ≠ n := by omega
      simp [lt,ne,show first x < j + 1 by omega]
    · subst j
      simp [hit x (by omega)]
    · simp [before x gt,show ¬ first x < j by omega,show ¬ first x < j+1 by omega]

/-- With unconditional replacement, the last matching assignment
    wins. Inputs at larger bit indices cannot change the winner. -/
theorem backward (x : BitVec n) (j : Nat) (hj : j ≤ n) (reach : n - j ≤ first x) :
    priority x false j = first x := by
  induction j with
  | zero =>
    have := bound x
    rw [priority]
    omega
  | succ j ih =>
    rw [priority]
    by_cases eq : n - 1 - j = first x
    · simp [eq,hit x (by omega)]
    · have lt : n - 1 - j < first x := by omega
      simp [before x lt,ih (by omega) (by omega)]

theorem scan (x : BitVec n) (g : Bool) : priority x g n = first x := by
  cases g
  · exact backward x _ (by omega) (by omega)
  · rw [forward x n (Nat.le_refl _)]
    have := bound x
    split <;> omega

inductive Mode where
  | population
  | zeros (leading guarded : Bool)

namespace Mode
def start : Mode → Nat → Nat
  | .population, _ => 0
  | .zeros .., n => n

def index : Mode → Nat → Nat → Nat
  | .population, _, j => j
  | .zeros _ guarded, n, j => if guarded then j else n-1-j

def bit : Mode → Nat → Nat → Nat
  | .population, _, j => j
  | .zeros high guard, n, j => if high == guard then n-1-j else j

def test : Mode → Nat → Nat → Bool
  | .zeros _ true, n, z => z == n
  | _, _, _ => true

def value : Mode → Nat → Nat → Nat → Nat
  | .population, _, _, z => z+1
  | m, n, j, _ => m.index n j

def fold (m : Mode) (x : BitVec n) : Nat → Nat
  | 0 => m.start n
  | j+1 =>
    let z := fold m x j
    if x.getLsbD (m.bit n j) && m.test n z then m.value n j z else z

def count (x : BitVec n) : Mode → Nat
  | .population => x.cpopNatRec n 0
  | .zeros true _ => x.clz.toNat
  | .zeros false _ => x.ctz.toNat

theorem pop (x : BitVec n) (j : Nat) :
    fold .population x j = x.cpopNatRec j 0 := by
  induction j with
  | zero => rfl
  | succ j ih =>
    rw [fold,ih,BitVec.cpopNatRec_succ,BitVec.cpopNatRec_eq (0 + _)]
    cases h : x.getLsbD j <;> simp [bit,test,h,value]

theorem zero_run (x : BitVec n) (j : Nat) (hj : j ≤ n) (high guard : Bool) :
    fold (.zeros high guard) x j = priority (if high then x.reverse else x) guard j := by
  induction j with
  | zero => rfl
  | succ j ih =>
    rw [fold,priority,ih (by omega)]
    have small : n - 1 - j < n := by omega
    have rev : n - 1 - (n - 1 - j) = j := by omega
    have flip (i : Nat) (lt : i < n) : x.reverse.getLsbD i = x.getLsbD (n-1-i) := by
      rw [BitVec.getLsbD_reverse,BitVec.getMsbD_eq_getLsbD,decide_eq_true lt,Bool.true_and]
    have atJ := flip j (by omega)
    have last := flip _ small
    rw [rev] at last
    cases high <;> cases guard <;>
      simp only [bit,test,value,index,atJ,last,↓reduceIte,Bool.false_eq_true] <;> simp

theorem complete (m : Mode) (x : BitVec n) : m.fold x n = m.count x := by
  cases m with
  | population => exact pop _ _
  | zeros high g =>
    rw [zero_run x n (Nat.le_refl _),scan]
    cases high <;> simp only [count,first,BitVec.clz_eq_reverse_ctz] <;> rfl

end Mode

#print axioms bound
#print axioms before
#print axioms hit
#print axioms forward
#print axioms backward
#print axioms scan
#print axioms Mode.pop
#print axioms Mode.zero_run
#print axioms Mode.complete
end Optimizer.Sir.Execution.Count

namespace Optimizer.Sir.Execution.Count
open Projected.Counts
abbrev Pattern := Bool × Bool × Bool × Bool

def ordinal (rev : Bool) (n j : Nat) := if rev then n-1-j else j

def accepts (g : Bool) (n : Nat) (pairs : List (Nat × Nat)) (row : Pattern) :=
  g == row.1 && pairs.length == n && pairs.zipIdx.all (fun (item,j) =>
    item == (ordinal row.2.1 n j, ordinal row.2.2.1 n j))

def detect (g : Bool) (n : Nat) (pairs : List (Nat × Nat)) :=
  (rows.find? (accepts g n pairs)).map fun row => row.2.2.2

/-- The recognizer walks definitions backwards, while the original
    block runs from the sentinel out to the last mux. -/
def Mode.entries (m : Mode) (n : Nat) :=
  (List.range n).map fun j => (m.index n (n-1-j), m.bit n (n-1-j))

theorem detected {g high : Bool} {n : Nat} {pairs : List (Nat × Nat)}
    (h : detect g n pairs = some high) :
    pairs = (Mode.zeros high g).entries n := by
  obtain ⟨⟨guarded,v,b,lead⟩,hit,rfl⟩ := Option.map_eq_some_iff.mp h
  have mem := List.mem_of_find?_eq_some hit
  have ok := List.find?_some hit
  simp only [accepts,Bool.and_eq_true,beq_iff_eq,List.all_eq_true] at ok
  obtain ⟨⟨rfl,len⟩,each⟩ := ok
  apply List.ext_getElem
  · simp [Mode.entries,len]
  intro j hj hj'
  have lt : j < n := by omega
  have hjz : j < pairs.zipIdx.length := by simpa using hj
  have valid := each (pairs.zipIdx[j]) (List.getElem_mem hjz)
  simp only [List.getElem_zipIdx,Nat.zero_add] at valid
  rw [valid]
  simp only [Mode.entries,List.getElem_map,List.getElem_range]
  have inv : n - 1 - (n - 1 - j) = j := by omega
  simp [count_rows] at mem
  rcases mem with h|h|h|h <;>
    obtain ⟨rfl,rfl,rfl,rfl⟩ := h <;> simp [Mode.index,Mode.bit,ordinal,inv]

theorem capacity {k n : Nat} (machine : n < 2^64)
    (ok : fits k n) : n < 2^k := by
  simp only [count_width,Bool.or_eq_true,decide_eq_true_eq,Nat.shiftLeft_eq,
    Nat.one_mul] at ok
  exact ok.elim (fun ge => Nat.lt_of_lt_of_le machine (Nat.pow_le_pow_right (by decide) ge)) id

def Mode.select (n : Nat) : Mode → Option Mode
  | .population => some .population
  | .zeros high g => (detect g n ((Mode.zeros high g).entries n)).map fun top => .zeros top g

theorem Mode.selected {n : Nat} (long : enough n) {m result : Mode}
    (hit : m.select n = some result) : result = m := by
  cases m with
  | population => exact (Option.some.inj hit).symm
  | zeros high g =>
    obtain ⟨top,hd,rfl⟩ := Option.map_eq_some_iff.mp hit
    have ge : n ≥ 4 := by simpa [count_minimum] using long
    have zero : 0 < n := by omega
    have eq := congrArg (fun xs => xs[0]?) (detected hd)
    simp only [entries,List.getElem?_map,List.getElem?_range,zero,
      Option.map_some,Option.some.injEq,Prod.mk.injEq] at eq
    cases high <;> cases top <;> cases g <;> simp [bit] at eq ⊢ <;> omega

#print axioms Mode.selected
#print axioms detected
#print axioms capacity
end Optimizer.Sir.Execution.Count

namespace Optimizer.Sir.Execution.Count
open SV
open CaseSplit (resize)
open Dispatch (Slot)
variable {n k x : Nat} {w : Nat → Nat}

def number (k z : Nat) : Word k := ⟨BitVec.ofNat k z,0⟩
def flag (b : Bool) : Word 1 := ⟨BitVec.ofBool b,0⟩

def constant (d : Slot w k) (v : Nat) : Instruction w := .imm d.reg (number _ v)

theorem imm (sg : Nat → Bool) (s : Frame w) (d : Slot w k) (v : Nat) :
    execute false sg (constant d v) s = ([],d.set s (number _ v),none) := by
  have resizeNumber {i j : Nat} (fit : i = j) : resize fit (number i v) = number j v :=
    by cases fit; rfl
  simp only [constant,Slot.set,resizeNumber]
  rfl

def pair {j l : Nat} (d : Slot w k) (a : Slot w j) (b : Slot w l)
    (f : Word j → Word l → Word k) : Instruction w :=
  Alu.binary w d.reg a.reg b.reg fun y z =>
    resize d.fit.symm (f (resize a.fit y) (resize b.fit z))

theorem binary {j l : Nat} (d : Slot w k) (a : Slot w j) (b : Slot w l)
    (f : Word j → Word l → Word k) (sg : Nat → Bool) (s : Frame w) :
    execute false sg (pair d a b f) s =
      ([],d.set s (f (a.read s) (b.read s)),none) := by
  rw [pair,Alu.binary_value]
  rfl

theorem read_keep {j : Nat} (r : Slot w k) (a : Slot w j) (s : Frame w) (v : Word j)
    (h : a.reg ≠ r.reg) : r.read (a.set s v) = r.read s := by
  simp only [Slot.read,a.save _ _ h]

theorem slice (sg : Nat → Bool) (s : Frame w) (bit : Slot w 1) (x i : Nat)
    (clean : (s.regs x).mask = 0) :
    execute false sg (Partial.slice bit.reg x i) s =
      ([],bit.set s (flag ((s.regs x).payload.getLsbD i)),none) := by
  have bitValue {m : Nat} (h : 1 = m) :
      (⟨((s.regs x).payload >>> i).setWidth m,((s.regs x).mask >>> i).setWidth m⟩ : Word m) =
        resize h (flag ((s.regs x).payload.getLsbD i)) := by
    cases h
    simp [flag,CaseSplit.resize,clean,BitVec.setWidth_one]
  exact congrArg (fun v => ([],write id s bit.reg v,none)) (bitValue bit.fit.symm)

theorem taken (r : Slot w 1) (s : Frame w) {b : Bool} (eq : r.read s = flag b) :
    Predicate.Matches b (s.regs r.reg) := by
  have aux {m : Nat} (h : m = 1) (v : Word m) (ok : resize h v = flag b) :
      Predicate.Matches b v := by
    subst m
    change v = flag b at ok
    subst v
    cases b <;> exact ⟨rfl,rfl⟩
  exact aux r.fit _ eq

theorem plus (positive : 0 < k) (z : Nat) (b signed : Bool) :
    Alu.eval (.arith .add) signed k (number k z) (flag b) =
      number k (if b then z+1 else z) := by
  have size : Alu.size k 1 k = k := by unfold Alu.size;omega
  unfold Alu.eval
  rw [size]
  simp only [Alu.cast_same,Alu.same]
  cases b <;> simp [Alu.Numeric.word,arithmeticWord,number,Alu.trim,flag,BitVec.ofNat_add]
  exact BitVec.setWidth_ofNat_one_eq_ofNat_one_of_lt (by decide)

theorem eq (z y : Nat) (h : z < 2^k) (g : y < 2^k) :
    (eqWord .logical (number k z) (number k y)).word = flag (z == y) := by
  have same : (BitVec.ofNat k z = BitVec.ofNat k y) ↔ z = y := by
    rw [← BitVec.toNat_inj]
    simp [Nat.mod_eq_of_lt h,Nat.mod_eq_of_lt g]
  have test := (CaseSplit.Test.exact ⟨.logical,false,false,BitVec.ofNat k y,[]⟩ (number k z) rfl)
  change eqWord .logical (number k z) (number k y) =
    (if BitVec.ofNat k z = BitVec.ofNat k y then .yes else .no) at test
  simp only [test,same]
  by_cases e : z = y
  · subst y; simp; rfl
  · rw [if_neg e,beq_eq_false_iff_ne.mpr e]; rfl

theorem band (b c : Bool) :
    andWord (flag b) (flag c) = flag (b && c) := by
  cases b <;> cases c <;> rfl

#print axioms imm
#print axioms binary
#print axioms read_keep
#print axioms slice
#print axioms taken
#print axioms plus
#print axioms eq
#print axioms band
end Optimizer.Sir.Execution.Count

namespace Optimizer.Sir.Execution.Count
open Dispatch (Slot)
variable {k : Nat} {w : Nat → Nat} {x : Nat}

structure Stage (w : Nat → Nat) (k : Nat) where
  bit : Slot w 1
  tag : Slot w k
  check : Slot w 1
  gate : Slot w 1
  dst : Slot w k

namespace Stage
variable (a : Stage w k) (z p : Slot w k)

def temp (r : Nat) :=
  a.bit.reg ≠ r ∧ a.tag.reg ≠ r ∧ a.check.reg ≠ r ∧ a.gate.reg ≠ r

structure Free (x : Nat) : Prop where
  input : a.temp x
  base : a.temp z.reg
  prev : a.temp p.reg
  preserve : a.dst.reg ≠ x ∧ a.dst.reg ≠ z.reg
  tag : a.tag.reg ≠ a.bit.reg ∧ a.check.reg ≠ a.bit.reg
  gate : a.tag.reg ≠ a.gate.reg

def checkDefault (x y : Word k) := (SV.eqWord .logical x y).word

def prepare (x : Nat) (m : Mode) (j : Nat) : Code w :=
  Partial.slice a.bit.reg x (m.bit (w x) j) ::
    match m with
    | .population => []
    | .zeros _ false => [constant a.tag (m.index (w x) j)]
    | .zeros _ true =>
      [pair a.check p z checkDefault,pair a.gate a.bit a.check SV.andWord,
       constant a.tag (m.index (w x) j)]

def last (m : Mode) (sg : Nat → Bool) : Instruction w :=
  match m with
  | .population => pair a.dst p a.bit (Alu.eval (.arith .add) (sg p.reg) k)
  | .zeros _ guarded =>
    Dispatch.Row.selectOp a.dst a.tag p (if guarded then a.gate.reg else a.bit.reg)

def run (m : Mode) (x : Nat) (j : Nat) (sg : Nat → Bool) :=
  a.prepare z p x m j ++ [a.last p m sg]

theorem ready (m : Mode) (j : Nat) (sg : Nat → Bool) (s : Frame w)
    (free : a.Free z p x) (clean : (s.regs x).mask = 0)
    (init : z.read s = number k (m.start (w x)))
    (prev : p.read s = number k (m.fold (s.regs x).payload j))
    (hj : j < w x) (fit : w x < 2^k) (pos : 0 < k) :
    ∃ t, body false sg (a.prepare z p x m j) s = ([],t,none) ∧
      t.regs x = s.regs x ∧ z.read t = z.read s ∧
      execute false sg (a.last p m sg) t =
        ([],a.dst.set t (number k (m.fold (s.regs x).payload (j+1))),none) := by
  obtain ⟨xb,xt,xc,xg⟩ := free.input
  obtain ⟨zb,zt,zc,zg⟩ := free.base
  obtain ⟨pb,pt,pc,pg⟩ := free.prev
  have initial := slice sg s a.bit x (m.bit (w x) j) clean
  let src := (s.regs x).payload
  let v := src.getLsbD (m.bit (w x) j)
  let b := a.bit.set s (flag v)
  have sliced : execute false sg (Partial.slice a.bit.reg x (m.bit (w x) j)) s = ([],b,none) := initial
  have bs : b.regs x = s.regs x := a.bit.save _ _ xb
  have bz : z.read b = z.read s := read_keep _ _ _ _ zb
  have bp : p.read b = number k (m.fold src j) := (read_keep _ _ _ _ pb).trans prev
  have bit : a.bit.read b = flag v := a.bit.get _ _
  cases m with
  | population =>
    refine ⟨b,?_,bs,bz,?_⟩
    · simp only [prepare,body,sliced,List.nil_append]
    · rw [last,binary,bp,bit,plus pos,Mode.fold]
      simp only [v,src,Mode.test,Bool.and_true,Mode.value]
  | zeros high guarded =>
    let tag := (Mode.zeros high guarded).index (w x) j
    let guard := (Mode.zeros high guarded).test (w x) ((Mode.zeros high guarded).fold src j)
    have result (t : Frame w) (q : Slot w 1) (signal : q.read t = flag (v && guard))
        (data : a.tag.read t = number k tag)
        (old : p.read t = number k ((Mode.zeros high guarded).fold src j)) :
        execute false sg (Dispatch.Row.selectOp a.dst a.tag p q.reg) t =
          ([],a.dst.set t (number k ((Mode.zeros high guarded).fold src (j+1))),none) := by
      rw [Dispatch.Row.selectOp_value _ _ _ _ _ _ _ (taken q t signal),Mode.fold]
      change ([],a.dst.set t ((if v && guard then a.tag else p).read t),none) =
        ([],a.dst.set t (number k (if v && guard then tag else _)),none)
      split <;> simp only [data,old]
    cases guarded
    · let t := a.tag.set b (number k tag)
      refine ⟨t,?_,(a.tag.save _ _ xt).trans bs,(read_keep _ _ _ _ zt).trans bz,?_⟩
      · simp only [prepare,body,sliced,imm,List.nil_append,t,tag]
      · apply result t a.bit
        · simp only [t,read_keep _ _ _ _ free.tag.1,bit,guard,Mode.test,Bool.and_true]
        · exact a.tag.get _ _
        · exact (read_keep _ _ _ _ pt).trans bp
    · let count := (Mode.zeros high true).fold src j
      have small : count < 2^k := by
        suffices count ≤ w x from Nat.lt_of_le_of_lt this fit
        unfold count
        rw [Mode.zero_run src j (Nat.le_of_lt hj),forward _ j (Nat.le_of_lt hj)]
        generalize (if high then src.reverse else src) = u
        split
        · exact bound _
        · exact Nat.le_refl _
      let c := a.check.set b (flag guard)
      let g := a.gate.set c (flag (v && guard))
      let t := a.tag.set g (number k tag)
      have check : execute false sg (pair a.check p z checkDefault) b = ([],c,none) := by
        rw [binary,bp,bz,init,checkDefault,Mode.start,eq _ _ small fit]
        rfl
      have gated : execute false sg (pair a.gate a.bit a.check SV.andWord) c = ([],g,none) := by
        simp only [binary,c,read_keep _ _ _ _ free.tag.2,Slot.get,bit,band,g]
      refine ⟨t,?_,?_,?_,?_⟩
      · simp only [prepare,body,sliced,check,gated,imm,List.nil_append,t,tag]
      · simp only [t,g,c,Slot.save _ _ _ xt,Slot.save _ _ _ xg,Slot.save _ _ _ xc,bs]
      · simp only [t,g,c,read_keep _ _ _ _ zt,read_keep _ _ _ _ zg,read_keep _ _ _ _ zc,bz]
      · apply result t a.gate
        · simp only [t,g,read_keep _ _ _ _ free.gate,Slot.get]
        · exact a.tag.get _ _
        · simp only [t,g,c,read_keep _ _ _ _ pt,read_keep _ _ _ _ pg,read_keep _ _ _ _ pc,bp]

end Stage

#print axioms Stage.ready
end Optimizer.Sir.Execution.Count

namespace Optimizer.Sir.Execution.Count
open Dispatch (Slot)
variable {k x : Nat} {w : Nat → Nat}

def unary (m : Mode) (k : Nat) {n : Nat} (v : Word n) :=
  if v.mask = 0 then number k (m.count v.payload) else SV.unknown k

structure Chain (w : Nat → Nat) (x k : Nat) where
  mode : Mode
  start : Slot w k
  stage : Nat → Stage w k
  input : IndexedStore.Selector w x
  separate : start.reg ≠ x
  positive : 0 < w x
  machine : w x < 2^64
  allowed : Projected.Counts.fits k (w x)

namespace Chain
variable (a : Chain w x k)

theorem fit (a : Chain w x k) : w x < 2^k := capacity a.machine a.allowed

def output : Nat → Slot w k
  | 0 => a.start
  | j+1 => (a.stage j).dst

def Fresh := ∀ j < w x, (a.stage j).Free a.start (a.output j) x

def prefixCode (sg : Nat → Bool) : Nat → Code w
  | 0 => [a.input.inst,constant a.start (a.mode.start (w x))]
  | j+1 => prefixCode sg j ++ (a.stage j).run a.start (a.output j) a.mode x j sg

def prefixLast (sg : Nat → Bool) (j : Nat) :=
  a.prefixCode sg j ++ (a.stage j).prepare a.start (a.output j) x a.mode j

def target (sg : Nat → Bool) (result : Mode) :=
  let j := w x - 1
  a.prefixLast sg j ++ [Alu.unary w (a.stage j).dst.reg x (fun v =>
    CaseSplit.resize (a.stage j).dst.fit.symm (unary result k v))]

structure Correct (j : Nat) (s : Frame w) : Prop where
  clean : (s.regs x).mask = 0
  initial : a.start.read s = number k (a.mode.start (w x))
  result : (a.output j).read s = number k (a.mode.fold (s.regs x).payload j)

theorem begin_at (s : Frame w) (sg : Nat → Bool) :
    ∃ t, body false sg (a.prefixCode sg 0) s = ([],t,none) ∧ a.Correct 0 t := by
  obtain ⟨t,run,clean⟩ := a.input.ready s sg
  let init := number k (a.mode.start (w x))
  refine ⟨a.start.set t init,?_,⟨?_,a.start.get _ _,a.start.get _ _⟩⟩
  · simp only [prefixCode,body,run,imm,init,List.nil_append]
  · rw [a.start.save _ _ a.separate];exact clean

theorem step (ok : a.Fresh) (s : Frame w) (sg : Nat → Bool) {j : Nat} (h : j < w x)
    (ready : a.Correct j s) :
    ∃ t, body false sg ((a.stage j).prepare a.start (a.output j) x a.mode j) s = ([],t,none) ∧
      (t.regs x).mask = 0 ∧ a.start.read t = number k (a.mode.start (w x)) ∧
      execute false sg ((a.stage j).last (a.output j) a.mode sg) t =
        ([],(a.stage j).dst.set t (number k (a.mode.fold (t.regs x).payload (j+1))),none) := by
  have pos : 0 < k := by
    have h1 := a.fit
    by_cases eq : k = 0
    · rw [eq] at h1
      have := a.positive
      simp at h1;omega
    · omega
  obtain ⟨t,run,same,keep,last⟩ :=
    (a.stage j).ready a.start (a.output j) a.mode j sg s (ok j h) ready.clean ready.initial ready.result h a.fit pos
  refine ⟨t,run,by rw [same];exact ready.clean,keep.trans ready.initial,?_⟩
  rw [same]
  exact last

theorem run (ok : a.Fresh) (s : Frame w) (sg : Nat → Bool) (j : Nat) (hj : j ≤ w x) :
    ∃ t, body false sg (a.prefixCode sg j) s = ([],t,none) ∧ a.Correct j t := by
  induction j with
  | zero => exact a.begin_at _ _
  | succ j ih =>
    obtain ⟨v,done,start⟩ := ih (by omega)
    obtain ⟨t,setup,clean,init,last⟩ := a.step ok v sg hj start
    let result := number k (a.mode.fold (t.regs x).payload (j+1))
    have save := (ok j hj).preserve
    have keep := (a.stage j).dst.save t result save.1
    refine ⟨(a.stage j).dst.set t result,?_,⟨?_,?_,?_⟩⟩
    · rw [prefixCode,body_append,done]
      simp only [Stage.run,body_append,setup,body,last,List.nil_append,result]
    · rw [keep];exact clean
    · rw [read_keep _ _ _ _ save.2];exact init
    · rw [keep,output,Slot.get]

/-- Replace only the final accumulator definition. DCE can then erase
    private intermediate definitions. Any additional uses remain valid. -/
theorem replace (ok : a.Fresh) (s : Frame w) (sg : Nat → Bool) :
    body false sg (a.prefixCode sg (w x)) s = body false sg (a.target sg a.mode) s := by
  let j := w x - 1
  have pos := a.positive
  have reach : w x = j+1 := by unfold j;omega
  obtain ⟨v,done,start⟩ := a.run ok s sg j (by omega)
  obtain ⟨t,setup,clean,_,last⟩ := a.step ok v sg (j := j) (by omega) start
  rw [congrArg (a.prefixCode sg) reach,prefixCode]
  change body false sg (a.prefixCode sg j ++ (_ ++ [_])) s =
    body false sg ((a.prefixCode sg j ++ _) ++ [_]) s
  rw [List.append_assoc,body_append,body_append,done]
  unfold j at *
  simp only [body_append,setup,body,last,Alu.unary_value,List.nil_append,unary,clean,↓reduceIte]
  rw [← reach,Mode.complete]
  rfl

end Chain
#print axioms Chain.begin_at
#print axioms Chain.step
#print axioms Chain.fit
#print axioms Chain.run
#print axioms Chain.replace
end Optimizer.Sir.Execution.Count

namespace Optimizer.Sir.Execution
/-- A contiguous rewrite in one block. The surrounding code can
    publish memory, emit events, branch, abort, or return. -/
structure Segment (u : FiniteUnit) (xs : Code u.code.width) where
  pc : Nat
  params : List Nat
  pre : Code u.code.width
  tail : Code u.code.width
  term : Terminator
  found : u.code.blocks pc = some ⟨params,pre ++ (xs ++ tail),term⟩

namespace Segment
variable {u : FiniteUnit} {xs : Code u.code.width} (s : Segment u xs) (ys : Code u.code.width)

def point : Point u where
  pc := s.pc
  code := s.pre ++ (ys ++ s.tail)
  term := s.term
  typed := fun _ m => FiniteUnit.target_block s.found m

theorem collapse {four : Bool}
    (same : ∀ v, body four u.code.signed xs v = body four u.code.signed ys v) :
    (s.point ys).Collapses four := by
  intro v
  apply RunBlocks.last
  simp only [point,Point.runs s.found]
  change Point.eval u four (s.pre ++ (xs ++ s.tail)) s.term v =
    Point.eval u four (s.pre ++ (ys ++ s.tail)) s.term v
  simp only [Point.eval,body_append,same]

end Segment

namespace Count
open Process
structure Plan (u : FiniteUnit) where
  x : Nat
  k : Nat
  chain : Chain u.code.width x k
  long : Projected.Counts.enough (u.code.width x)
  fresh : chain.Fresh
  site : Segment u (chain.prefixCode u.code.signed (u.code.width x))

namespace Plan
variable {u : FiniteUnit} (p : Plan u)

def change (result : Mode) := p.site.point (p.chain.target u.code.signed result)

theorem all_inputs {result : Mode}
    (hit : p.chain.mode.select (u.code.width p.x) = some result) :
    (p.change result).Collapses false := by
  rw [Mode.selected p.long hit]
  exact p.site.collapse _ (fun v => p.chain.replace p.fresh v u.code.signed)

def apply (legal : SSA.Valid u) : Edit false ⟨u,legal⟩ :=
  match hit : p.chain.mode.select (u.code.width p.x) with
  | some m => (p.change m).commit legal (p.all_inputs hit)
  | none => Process.keep _

end Plan
abbrev Policy (α : Type) := α → ∀ u, Option (Plan u)
def action {α : Type} {four : Bool} (policy : Policy α) : Action α four := fun a u =>
  match four with
  | true => Process.keep u
  | false =>
    match policy a u.val with
    | some p => p.apply u.property
    | none => Process.keep u

#print axioms Segment.collapse
#print axioms Plan.all_inputs
#print axioms Plan.apply
#print axioms action
end Count
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Count.Examples

private def w (i : Nat) := if i ≤ 1 then 4 else if i < 12 then 3 else 1

private def stage (j : Nat) : Stage w 3 where
  bit := ⟨12+j,by unfold w;repeat first | omega | split⟩
  tag := ⟨7+j%4,by unfold w;repeat first | omega | split⟩
  check := ⟨16+j,by unfold w;repeat first | omega | split⟩
  gate := ⟨20+j,by unfold w;repeat first | omega | split⟩
  dst := ⟨3+j%4,by unfold w;repeat first | omega | split⟩

private def chain (m : Mode) : Chain w 1 3 where
  mode := m
  start := ⟨2,rfl⟩
  stage := stage
  input := .convert 0 rfl
  separate := by decide
  positive := by decide
  machine := by decide
  allowed := by decide

private theorem fresh (m : Mode) : (chain m).Fresh := by
  intro i bound
  change i < 4 at bound
  have cases : i = 0 ∨ i = 1 ∨ i = 2 ∨ i = 3 := by omega
  rcases cases with rfl | rfl | rfl | rfl <;>
    constructor <;> simp [chain,stage,Chain.output,Stage.temp]

private def unit (m : Mode) :=
  straightLine [0] ((chain m).prefixCode (fun _ => false) 4 ++ [.runtimeEvent 9 [6]])

private def plan (m : Mode) : Plan (unit m) where
  x := 1
  k := 3
  chain := chain m
  long := rfl
  fresh := fresh m
  site := ⟨0,[0],[],[.runtimeEvent 9 [6]],.ret,rfl⟩

private def size (m : Mode) :=
  if ok : SSA.check (unit m) then
    (((plan m).apply (SSA.check_iff.mp ok)).result.val.code.blocks 0).map
      (fun b => b.instructions.length)
  else none

/- Only input normalization, one unary count and the event remain. -/
set_option maxHeartbeats 1200000 in
theorem fires : [Mode.population,.zeros true true,.zeros false false,
    .zeros true false,.zeros false true].map size =
    [some 3,some 3,some 3,some 3,some 3] := by decide +kernel

#print axioms fires
end Optimizer.Sir.Execution.Count.Examples
