import MirCse
import MirRewrite
import Projected

/- AArch64 SimState. Offsets count bytes relative to a base and may
   be negative. Bits of neighboring bytes are in little-endian order.
   Fixed scalar accesses are total on the backing allocation. -/
namespace Optimizer.Mir.Memory
open MirDce

abbrev Heap := Int → Bool
abbrev World (E : Type) := Heap × E

inductive Size where
  | b | h | w | x
  deriving DecidableEq

def Size.bytes : Size → Nat
  | .b => 1
  | .h => 2
  | .w => 4
  | .x => 8

structure Area where
  start : Int
  size : Size
  deriving DecidableEq

def cut (v : Word) (lsb width : Nat) : Word := (v.extractLsb' lsb width).setWidth 64

theorem cut_bit (v : Word) (lsb width : Nat) {i : Nat} (h : i < 64) :
    (cut v lsb width)[i] = (decide (i < width) && v.getLsbD (lsb + i)) := by
  simp [cut, BitVec.getLsbD_extractLsb']

namespace Area
def stop (a : Area) := a.start + a.size.bytes
def width (a : Area) := a.size.bytes * 8
def lo (a : Area) := a.start * 8
def hi (a : Area) := a.stop * 8
abbrev contains (a : Area) (i : Int) := a.lo ≤ i ∧ i < a.hi
def covers (a b : Area) := a.start ≤ b.start ∧ b.stop ≤ a.stop
def apart (a b : Area) := a.stop ≤ b.start ∨ b.stop ≤ a.start

def bits (a : Area) (m : Heap) : BitVec a.width :=
  (BitVec.ofBoolListLE (List.ofFn (fun i : Fin a.width => m (a.lo + i.val)))).setWidth a.width

def load (a : Area) (m : Heap) := (a.bits m).setWidth 64

def store (a : Area) (m : Heap) (v : Word) : Heap :=
  fun i => if a.contains i then v.getLsbD (i - a.lo).toNat else m i

theorem small (a : Area) : 0 < a.width ∧ a.width ≤ 64 := by
  unfold width; cases a.size <;> decide

theorem span (a : Area) : a.hi = a.lo + a.width := by
  unfold lo hi stop width; omega

theorem at_bit (a : Area) (m : Heap) {i : Nat} (h : i < 64) :
    (a.load m)[i] = (decide (i < a.width) && m (a.lo + i)) := by
  rw [load, BitVec.getElem_setWidth, bits, BitVec.getLsbD_setWidth, BitVec.getLsbD_ofBoolListLE]
  by_cases lt : i < a.width <;> simp [lt, List.getD]

theorem get (a : Area) (m : Heap) {i : Nat} (h : i < a.width) :
    (a.load m).getLsbD i = m (a.lo + i) := by
  rw [BitVec.getLsbD_eq_getElem (Nat.lt_of_lt_of_le h a.small.2), at_bit]
  simp [h]

theorem inside (a : Area) {i : Nat} (h : i < a.width) : a.contains (a.lo + i) := by
  unfold contains; rw [span]; omega

theorem store_get (a : Area) (m : Heap) (v : Word) {i : Nat} (h : i < a.width) :
    a.store m v (a.lo+i) = v.getLsbD i := by
  rw [store, if_pos (a.inside h), show (a.lo + i - a.lo).toNat = i by omega]

theorem restore (a : Area) (m : Heap) : a.store m (a.load m) = m := by
  funext i
  rw [store]; split
  · rename_i hit; unfold contains at hit
    have := a.span
    rw [get _ _ (by omega), show a.lo + ((i - a.lo).toNat : Int) = i by omega]
  · rfl

variable {a b : Area} {i : Int}
theorem within (h : a.covers b) (hit : b.contains i) : a.contains i := by
  unfold covers at h
  unfold contains lo hi at *
  omega

theorem separate (h : a.apart b) (hit : a.contains i) : ¬b.contains i := by
  unfold apart at h
  unfold contains lo hi at *
  omega

theorem load_eq {m n : Heap} (same : ∀ i, a.contains i → m i = n i) : a.load m = a.load n := by
  ext i hi
  rw [at_bit, at_bit]
  by_cases h : i < a.width
  · rw [same _ (a.inside h)]
  · simp [h]

theorem disjoint (h : a.apart b) (m : Heap) (v : Word) :
    a.load (b.store m v) = a.load m := by
  apply load_eq
  intro i hit
  rw [store, if_neg (separate h hit)]

#print axioms at_bit
#print axioms restore
#print axioms disjoint
end Area
end Optimizer.Mir.Memory

namespace Optimizer.Mir.Memory
open MirDce Projected

/-- A cached store guarantees only its low bits. A cached load guarantees
    the full zero-extended word. The deadline belongs to the original item. -/
structure Slot where
  region : Area
  src : Reg
  pos : Nat
  zero : Bool
  deriving DecidableEq

namespace Slot

def Valid (k : Slot) (m : Heap) (v : Word) :=
  (∀ i, i < k.region.width → v.getLsbD i = m (k.region.lo + i)) ∧
  (k.zero = true → v = k.region.load m)

def hit (a : Area) (k : Slot) := armFind k.region.start k.region.stop a.start a.stop
def keep (a : Area) (k : Slot) := armClear k.region.start k.region.stop a.start a.stop
def move (a : Area) (k : Slot) :=
  armMove a.start a.stop k.region.start k.region.stop a.width k.zero
def field (a : Area) (k : Slot) := armField a.start k.region.start a.size.bytes

variable {a : Area} {k : Slot} {m : Heap} {v : Word}

theorem from_load (a : Area) (d : Reg) (pos : Nat) (m : Heap) :
    Valid ⟨a,d,pos,armLoaded⟩ m (a.load m) :=
  ⟨fun _ h => a.get m h, fun _ => rfl⟩

theorem from_store (a : Area) (x : Reg) (pos : Nat) (m : Heap) (v : Word) :
    Valid ⟨a,x,pos,armStored⟩ (a.store m v) v :=
  ⟨fun _ h => (a.store_get m v h).symm, by simp [armStored]⟩

theorem Valid.preserve (h : k.Valid m v) (safe : k.keep a) (w : Word) :
    k.Valid (a.store m w) v := by
  have apart : k.region.apart a := by simpa [keep, arm_clear, Area.apart] using safe
  refine ⟨fun i lt => ?_, fun z => ?_⟩
  · rw [h.1 _ lt, Area.store, if_neg (Area.separate apart (k.region.inside lt))]
  · rw [Area.disjoint apart]; exact h.2 z

theorem covers (found : k.hit a) : k.region.covers a := by
  simpa [hit, arm_find, Area.covers] using found

theorem bounds (found : k.hit a) :
    k.region.lo ≤ a.lo ∧ a.hi ≤ k.region.hi := by
  have h := covers found
  unfold Area.covers at h
  unfold Area.lo Area.hi
  omega

theorem fields (found : k.hit a) :
    k.field a = ((a.lo - k.region.lo).toNat, a.width) ∧
    (a.lo - k.region.lo).toNat + a.width ≤ 64 := by
  obtain ⟨low, high⟩ := bounds found
  rw [Area.span, Area.span] at high
  have small := k.region.small.2
  have fit : (a.lo - k.region.lo).toNat + a.width ≤ 64 := by omega
  refine ⟨?_, fit⟩
  rw [field, arm_field, Int.sub_mul]
  change ((a.lo - k.region.lo).toNat % 256, a.width % 256) = _
  rw [Nat.mod_eq_of_lt (by omega : (a.lo - k.region.lo).toNat < 256),
    Nat.mod_eq_of_lt (by omega : a.width < 256)]

theorem Valid.copy (h : k.Valid m v) (found : k.hit a) (ok : k.move a) : v = a.load m := by
  simp only [move, arm_move, decide_eq_true_eq] at ok
  have eq : a.lo = k.region.lo := by unfold Area.lo; rw [ok.1]
  obtain ⟨_, high⟩ := bounds found
  rw [Area.span, Area.span] at high
  rcases ok.2 with full | ⟨z, endEq⟩
  · ext i lt
    rw [← BitVec.getLsbD_eq_getElem lt, h.1 _ (by omega), Area.at_bit, eq]
    simp [full,lt]
  · have he : a.hi = k.region.hi := by unfold Area.hi; rw [endEq]
    rw [Area.span, Area.span] at he
    rw [h.2 z]
    ext i lt
    rw [Area.at_bit, Area.at_bit, eq, show a.width = k.region.width by omega]

theorem Valid.extract (h : k.Valid m v) (found : k.hit a) :
    cut v (k.field a).1 (k.field a).2 = a.load m := by
  rw [(fields found).1]
  obtain ⟨low, high⟩ := bounds found
  rw [Area.span, Area.span] at high
  ext i lt
  rw [cut_bit, Area.at_bit]
  by_cases read : i < a.width
  · simp only [read, decide_true, Bool.true_and]
    rw [h.1 _ (by omega)]
    congr 1
    omega
  · simp [read]

#print axioms from_load
#print axioms from_store
#print axioms Valid.preserve
#print axioms fields
#print axioms Valid.copy
#print axioms Valid.extract
end Slot
end Optimizer.Mir.Memory

namespace Optimizer.Mir.Memory
open MirDce Flow Uses

def indexed (a : Area) (index : Word) (scale : Nat) : Area :=
  { a with start := a.start + index.toNat * (scale : Int) }

/-- Loads that may alias SimState invalidate pending stores but cannot
    clobber the forwarding table. Calls and terminators are barriers.
    Phi definitions can also be passed through as barriers at entry. -/
inductive Inst (E : Type) where
  | load (dst : Reg) (a : Area)
  | store (a : Area) (src : Reg)
  | indexed (dst : Reg) (a : Area) (index : Reg) (scale : Nat)
  | extract (dst src : Reg) (lsb width : Nat)
  | calc (dst : Reg) (expr : Arithmetic.Expr)
  | compute (dst : Reg) (src : List Reg) (f : List Word → Word)
  | peek (dst : Reg) (src : List Reg) (f : World E → List Word → Word)
  | keep (src : Reg)
  | barrier (inst : Arithmetic.Inst (World E))

variable {E : Type}

def put (a : Area) (e : World E) (args : List Word) : World E × Word :=
  ((a.store e.1 (args.headD 0),e.2), 0)

def Inst.lower : Inst E → Arithmetic.Inst (World E)
  | .load d a => .load d a.width fun e => a.bits e.1
  | .store a x => .other (.other (.effect none [x] (put a)))
  | .indexed d a i s => .other (.other (.defn d false [i] fun e vs =>
    (Memory.indexed a (vs.headD 0) s).load e.1))
  | .extract d x l w => .other (.other (.defn d false [x] fun _ vs => cut (vs.headD 0) l w))
  | .calc d e => .calc d e
  | .compute d src f => .other (.other (.defn d false src fun _ vs => f vs))
  | .peek d src f => .other (.other (.defn d false src f))
  | .keep x => .other (.other (.effect none [x] fun e _ => (e,0)))
  | .barrier inst => inst

abbrev Inst.op (i : Inst E) := i.lower.op
abbrev Code (E : Type) := List (Inst E)
abbrev Program (E : Type) := List (Code E)
def lower (p : Program E) := p.map (List.map Inst.lower)
abbrev source (p : Program E) : MirDce.Program (World E) := Arithmetic.source (lower p)
def ops (xs : Code E) := xs.map Inst.op
def atBlock (p : Program E) (b : Nat) := p[b]?.getD []

theorem source_eq (p : Program E) : source p = p.map ops := by
  simp only [source, Arithmetic.source_eq, lower, List.map_map, Function.comp_def]
  rfl

theorem block_eq (p : Program E) (b : Nat) :
    block (source p) b = ops (atBlock p b) := by
  rw [source_eq, block, List.getElem?_map, atBlock]
  cases p[b]? <;> rfl

theorem store_step (snap r : File) (m : Heap) (e : E) (a : Area) (x : Reg) :
    MirDce.step snap ((Inst.store a x).op) ((m,e),r) = ((a.store m (r x),e), r) := by
  change (_,MirDce.write r none 0) = _
  have same : MirDce.write r none 0 = r := by funext i; rfl
  rw [same]
  rfl

theorem store_silent (a : Area) (x : Reg) (e : World E) :
    ∃ r : File, (put a e ([x].map r)).1 = e := by
  refine ⟨fun _ => a.load e.1, ?_⟩
  exact Prod.ext (a.restore _) rfl

#print axioms source_eq
#print axioms block_eq
#print axioms store_step
#print axioms store_silent
end Optimizer.Mir.Memory

namespace Optimizer.Mir.Memory
open MirDce Flow Uses

variable {E : Type} {g : Graph} {p : Program E} {c : Control (World E)}
  {s : Scope} {xs : Code E} {i : Inst E}

abbrev Scoped (s : Scope) (xs : Code E) := Arithmetic.Cse.Scoped s (xs.map Inst.lower)

theorem ops_eq (xs : Code E) : (xs.map Inst.lower).map Arithmetic.Inst.op = ops xs := by
  rw [List.map_map]; rfl

theorem scope (h : SSA g (source p)) (b : Nat) : Scoped (incoming g (source p) b) (atBlock p b) := by
  constructor <;> rw [ops_eq, ← block_eq]
  · exact h.uses b
  · exact h.distinct b
  · exact fun _ m => h.fresh m

theorem split_head (h : Scoped s (i :: xs)) :
    (∀ x ∈ ordinary i.op, s x) ∧ (∀ d, destination i.op = some d → ¬s d) ∧
    Scoped (add s i.op) xs :=
  Arithmetic.Cse.Scoped.split (i := i.lower) h

structure Correct (p : Program E) (f : Code E → Code E) : Prop where
  empty : f [] = []
  edits : ∀ xs, Edits (ops xs) (ops (f xs))
  uses : ∀ b s, Scoped s (atBlock p b) → Defined s (ops (f (atBlock p b)))
  run : ∀ b s, Scoped s (atBlock p b) → ∀ e snap r,
    exec snap (ops (f (atBlock p b))) (e,r) = exec snap (ops (atBlock p b)) (e,r)

namespace Correct
variable {f : Code E → Code E}

theorem block_pass (h : Correct p f) (b : Nat) :
    block (source (p.map f)) b = ops (f (atBlock p b)) := by
  rw [block_eq, atBlock, List.getElem?_map, atBlock]
  cases p[b]? <;> simp [h.empty]

theorem preserves (h : Correct p f) : BlockEdits (source p) (source (p.map f)) := by
  refine ⟨by simp [source_eq], fun b => ?_⟩
  rw [block_eq, h.block_pass]
  exact h.edits _

theorem ssa (h : Correct p f) (pre : SSA g (source p)) : SSA g (source (p.map f)) := by
  apply h.preserves.ssa pre
  intro b
  rw [h.block_pass]
  exact h.uses _ _ (scope pre b)

theorem all_inputs (h : Correct p f) (pre : SSA g (source p)) (pc : World E → Nat) :
    trace pc (source (p.map f)) = trace pc (source p) := by
  funext n t
  induction n generalizing t with
  | zero => rfl
  | succ n ih =>
    obtain ⟨e,r⟩ := t
    have same := h.run (pc e) _ (scope pre (pc e)) e r r
    rw [← h.block_pass, ← block_eq] at same
    unfold block at same
    simp only [trace, same, ih]

theorem legal (h : Correct p f) {t : Target} (pre : Arithmetic.Legal t (lower p) g c) :
    Arithmetic.Legal t (lower (p.map f)) g c :=
  ⟨h.ssa pre.ssa, h.preserves.routes pre.ctrl, fun eq => h.preserves.effects (pre.effects eq)⟩

#print axioms preserves
#print axioms ssa
#print axioms all_inputs
#print axioms legal
end Correct
end Optimizer.Mir.Memory

namespace Optimizer.Mir.Memory.Forward
open MirDce Flow Uses Projected

abbrev Cache := List Slot

def age (pos : Nat) (c : Cache) := c.filter fun k => armReuse pos k.pos
def find (a : Area) (c : Cache) := c.find? (Slot.hit a)

def use {E : Type} (d : Reg) (a : Area) (k : Slot) : Inst E :=
  if k.move a then .calc d (.immediate .arm64 k.src .mov)
  else .extract d k.src (k.field a).1 (k.field a).2

variable {E : Type}

def replace (c : Cache) : Inst E → Inst E
  | .load d a => match find a c with
    | some k => use d a k
    | none => .load d a
  | i => i

/-- Entries are newest first. A hit does not extend a deadline. -/
def update (pos : Nat) (c : Cache) : Inst E → Cache
  | .load d a =>
    if (find a c).isSome then c else ⟨a,d,pos,armLoaded⟩ :: c
  | .store a x => ⟨a,x,pos,armStored⟩ :: c.filter (Slot.keep a)
  | .barrier .. => []
  | _ => c

def Ready (s : Scope) (c : Cache) := ∀ k ∈ c, s k.src
def Accurate (m : Heap) (r : File) (c : Cache) := ∀ k ∈ c, k.Valid m (r k.src)

variable {c : Cache} {s : Scope} {r : File} {m : Heap} {a : Area} {k : Slot} {i : Inst E}

theorem found (h : find a c = some k) : k ∈ c ∧ k.hit a = true :=
  ⟨List.mem_of_find?_eq_some h, List.find?_some h⟩

theorem edit (c : Cache) (i : Inst E) : Edit i.op (replace c i).op := by
  cases i <;> try exact .same _
  case load d a =>
    rw [replace]
    split
    · unfold use; split <;> exact .pure _ _ _ _ _
    · exact .same _

theorem ready (ok : Ready s c) (args : ∀ x ∈ ordinary i.op, s x) :
    ∀ x ∈ ordinary (replace c i).op, s x := by
  cases i <;> try exact args
  case load d a =>
    rw [replace]
    split
    · rename_i k h
      have src := ok _ (found h).1
      unfold use
      split <;> change ∀ x ∈ [k.src], s x <;> simpa
    · exact args

theorem next (ok : Ready s c) (args : ∀ x ∈ ordinary i.op, s x) (pos : Nat) :
    Ready (add s i.op) (update pos c i) := by
  have old : Ready (add s i.op) c := fun k m => .inl (ok k m)
  cases i <;> try exact old
  case load d a =>
    rw [update]
    split
    · exact old
    · intro k hk
      rcases List.mem_cons.mp hk with rfl | h
      · exact .inr rfl
      · exact old _ h
  case store a x =>
    intro k hk
    rcases List.mem_cons.mp hk with rfl | h
    · exact .inl (args x List.mem_cons_self)
    · exact old _ (List.mem_filter.mp h).1
  case barrier => exact fun _ m => False.elim (List.not_mem_nil m)

theorem same (accurate : Accurate m r c) (i : Inst E) (e : E) (snap : File) :
    MirDce.step snap (replace c i).op ((m,e),r) = MirDce.step snap i.op ((m,e),r) := by
  cases i <;> try rfl
  case load d a =>
    rw [replace]
    split
    · rename_i k h
      obtain ⟨mem, hit⟩ := found h
      have valid := accurate _ mem
      unfold use
      split
      · rename_i full
        change (_,MirDce.write r (some d) (r k.src)) = _
        rw [valid.copy hit full]
        rfl
      · change (_,MirDce.write r (some d) (cut (r k.src) (k.field a).1 (k.field a).2)) = _
        rw [valid.extract hit]
        rfl
    · rfl

#print axioms edit
#print axioms ready
#print axioms next
#print axioms same
end Optimizer.Mir.Memory.Forward

namespace Optimizer.Mir.Memory.Forward
open MirDce Flow Uses

variable {E : Type} {c : Cache} {s : Scope} {r : File} {m : Heap} {i : Inst E}

theorem Ready.age_ok (h : Ready s c) (pos : Nat) : Ready s (age pos c) :=
  fun k mem => h k (List.mem_filter.mp mem).1

theorem Accurate.age_ok (h : Accurate m r c) (pos : Nat) : Accurate m r (age pos c) :=
  fun k mem => h k (List.mem_filter.mp mem).1

theorem advance (ok : Ready s c) (accurate : Accurate m r c)
    (fresh : ∀ d, destination i.op = some d → ¬s d) (pos : Nat) (e : E) (snap : File) :
    let t := MirDce.step snap i.op ((m,e),r)
    Accurate t.1.1 t.2 (update pos c i) := by
  have old : Accurate m (MirDce.step snap i.op ((m,e),r)).2 c := by
    intro k hk
    rw [unchanged (fun eq => fresh _ eq (ok _ hk))]
    exact accurate k hk
  dsimp only
  cases i <;> try exact old
  case load d a =>
    rw [update]
    split
    · exact old
    · intro k mem
      rcases List.mem_cons.mp mem with rfl | h
      · change Slot.Valid _ m (MirDce.write r (some d) (a.load m) d)
        simp only [MirDce.write, ↓reduceIte]
        exact Slot.from_load _ _ _ _
      · exact old _ h
  case store a x =>
    rw [store_step]
    intro k mem
    rcases List.mem_cons.mp mem with rfl | h
    · exact Slot.from_store _ _ _ _ _
    · obtain ⟨has, apart⟩ := List.mem_filter.mp h
      exact (accurate k has).preserve apart _
  case «calc» d expr =>
    change Accurate (MirDce.step snap (Arithmetic.code d expr) ((m,e),r)).1.1 _ c
    rw [Arithmetic.evaluates]
    exact old
  case barrier => exact fun _ h => False.elim (List.not_mem_nil h)

#print axioms advance
end Optimizer.Mir.Memory.Forward

namespace Optimizer.Mir.Memory.Forward
open MirDce Flow Uses

variable {E : Type} {xs : Code E} {c : Cache} {s : Scope} {r : File} {m : Heap}

def scan (pos : Nat) (c : Cache) : Code E → Code E
  | [] => []
  | i :: rest =>
    let t := age pos c
    replace t i :: scan (pos+1) (update pos t i) rest

theorem edits (xs : Code E) (pos : Nat) (c : Cache) : Edits (ops xs) (ops (scan pos c xs)) := by
  induction xs generalizing pos c with
  | nil => exact .nil
  | cons i xs ih => exact .cons (edit _ _) (ih _ _)

theorem defined (h : Scoped s xs) (ok : Ready s c) (pos : Nat) :
    Defined s (ops (scan pos c xs)) := by
  induction xs generalizing s pos c with
  | nil => trivial
  | cons i xs ih =>
    obtain ⟨args, _, scope⟩ := split_head h
    have ready_now := ok.age_ok pos
    have eq : add s (replace (age pos c) i).op = add s i.op := by
      funext x; simp only [add, (edit _ i).dst]
    rw [scan, ops, List.map_cons, Defined, eq]
    exact ⟨ready ready_now args, ih scope (next ready_now args _) _⟩

theorem execute (h : Scoped s xs) (ok : Ready s c) (accurate : Accurate m r c)
    (pos : Nat) (snap : File) (e : E) :
    exec snap (ops (scan pos c xs)) ((m,e),r) = exec snap (ops xs) ((m,e),r) := by
  induction xs generalizing s r m pos c e with
  | nil => rfl
  | cons i xs ih =>
    obtain ⟨args, fresh, scope⟩ := split_head h
    have ok' := ok.age_ok pos
    have now := accurate.age_ok pos
    rw [scan, ops, List.map_cons, ops, List.map_cons, exec_cons, exec_cons snap i.op, same now]
    exact ih scope (next ok' args _) (advance ok' now fresh _ _ _) _ _

theorem correct (p : Program E) : Correct p (scan 0 []) := by
  refine ⟨rfl, fun xs => edits xs _ _, fun b s h => defined h ?_ _, ?_⟩
  · simp [Ready]
  · intro b s h e snap r
    exact execute h (by simp [Ready]) (by simp [Accurate]) _ _ _

theorem all_inputs {g : Graph} {p : Program E} (pre : SSA g (source p)) (pc : World E → Nat) :
    trace pc (source (p.map (scan 0 []))) = trace pc (source p) :=
  (correct p).all_inputs pre pc

#print axioms edits
#print axioms defined
#print axioms execute
#print axioms correct
#print axioms all_inputs
end Optimizer.Mir.Memory.Forward
