import MirMemory
import MirRewrite

/- Only one intermediate register may change. Every other value must be
   preserved, including phi snapshots across back edges. -/
namespace Optimizer.Mir.Flow
open MirDce Fusion Uses

variable {E : Type} {x : Reg} {r q a b : File} {s t : State E} {xs ys : List (Op E)}

def Except (x : Reg) (r q : File) := ∀ y, y ≠ x → r y = q y

structure Matches (x : Reg) (s t : State E) : Prop where
  world : s.1 = t.1
  regs : Except x s.2 t.2

def Sim (x : Reg) (xs ys : List (Op E)) :=
  ∀ {a b : File}, Except x a b → ∀ {s t : State E}, Matches x s t →
    Matches x (exec a xs s) (exec b ys t)

theorem Except.args {rs : List Reg} (h : Except x r q) (miss : x ∉ rs) :
    rs.map r = rs.map q :=
  List.map_congr_left fun y m => h y (fun eq => miss (eq ▸ m))

theorem Except.set (h : Except x r q) (d : Option Reg) (v : Word) :
    Except x (MirDce.write r d v) (MirDce.write q d v) := by
  intro y ne; simp only [MirDce.write, h y ne]

theorem Except.hidden (h : Except x r q) (v w : Word) :
    Except x (MirDce.write r (some x) v) (MirDce.write q (some x) w) := by
  intro y ne; simp [MirDce.write, h y ne, ne]

theorem Matches.next (h : Matches x s t) (snap : Except x a b)
    {i : Op E} (unread : x ∉ reads i) :
    Matches x (MirDce.step a i s) (MirDce.step b i t) := by
  obtain ⟨e,r⟩ := s
  obtain ⟨f,q⟩ := t
  obtain ⟨rfl : e = f, reg⟩ := h
  cases i with
  | defn d entry args eval =>
    have same : args.map (if entry then a else r) = args.map (if entry then b else q) := by
      cases entry
      · exact reg.args unread
      · exact snap.args unread
    simp only [MirDce.step, exec, same]
    exact ⟨rfl, reg.set _ _⟩
  | effect d args act =>
    have same : args.map r = args.map q := reg.args unread
    simp only [MirDce.step, exec, same]
    exact ⟨rfl, reg.set _ _⟩

theorem Sim.unchanged (unread : x ∉ uses xs) : Sim x xs xs := by
  intro a b snap s t h
  induction xs generalizing s t with
  | nil => exact h
  | cons i xs ih =>
    simp only [uses, List.flatMap_cons, List.mem_append, not_or] at unread
    rw [exec_cons, exec_cons b]
    exact ih unread.2 (h.next snap unread.1)

theorem Sim.append {l m : List (Op E)} (h : Sim x xs ys) (tail : Sim x l m) :
    Sim x (xs ++ l) (ys ++ m) := by
  intro a b snap s t start
  rw [exec_append, exec_append]
  exact tail snap (h snap start)

#print axioms Matches.next
#print axioms Sim.unchanged
#print axioms Sim.append
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Memory.Narrow
open MirDce Projected

inductive Consumer where
  | extract (lsb width : Nat)
  | mask (value : Word)
  | mask32 (value : BitVec 32)
  deriving DecidableEq

namespace Consumer

def lsb : Consumer → Nat
  | .extract b _ => b
  | _ => 0

def width : Consumer → Nat
  | .extract _ w => w
  | .mask k => 64 - k.clz.toNat
  | .mask32 k => 32 - k.clz.toNat

def adjust : Consumer → Consumer
  | .extract b w => .extract (armAdjust b) w
  | u => u

def value (x : Word) : Consumer → Word
  | .extract b w => cut x b w
  | .mask k => x &&& k
  | .mask32 k => x &&& k.setWidth 64

def shift (c : Consumer) (a : Area) (sz : Size) : Area :=
  ⟨a.start + (c.lsb / 8 : Nat), sz⟩

/-- Check the i32 addition on the encoded offset before adding any index. -/
def choose (c : Consumer) (a : Area) : Option Size := do
  let sz ← [Size.b, .h, .w, .x].find? (fun size => armFits c.lsb c.width size.bytes)
  let start := (c.shift a sz).start
  if armWithin c.lsb sz.bytes a.size.bytes && -2147483648 ≤ start && start ≤ 2147483647
    then some sz else none

structure Fits (c : Consumer) (a : Area) (sz : Size) : Prop where
  field : c.lsb % 8 + c.width ≤ sz.bytes * 8
  range : c.lsb / 8 + sz.bytes ≤ a.size.bytes

variable {c : Consumer} {a : Area} {sz : Size}

theorem chosen (h : c.choose a = some sz) :
    c.Fits a sz ∧ -2147483648 ≤ (c.shift a sz).start ∧ (c.shift a sz).start ≤ 2147483647 := by
  unfold choose at h
  cases found : [Size.b,.h,.w,.x].find? (fun size => armFits c.lsb c.width size.bytes) with
  | none => simp [found] at h
  | some s =>
    have ok := List.find?_some found
    simp only [found, arm_within, Bool.and_eq_true, decide_eq_true_eq] at h
    simp only [arm_fits, decide_eq_true_eq] at ok
    grind [Fits]

theorem Fits.index (h : c.Fits a sz) (v : Word) (scale : Nat) :
    c.Fits (indexed a v scale) sz := ⟨h.field, h.range⟩

theorem shift_index (c : Consumer) (a : Area) (sz : Size) (v : Word) (scale : Nat) :
    indexed (c.shift a sz) v scale = c.shift (indexed a v scale) sz := by
  simp only [indexed, shift, Area.mk.injEq]
  exact ⟨by omega,trivial⟩

theorem Fits.slice (h : c.Fits a sz) (m : Heap) {i : Nat} (lt : i < c.width) :
    ((c.shift a sz).load m).getLsbD (c.lsb % 8 + i) = (a.load m).getLsbD (c.lsb + i) := by
  have f := h.field
  have r := h.range
  rw [Area.get _ _ (by simp only [Area.width,shift]; omega),
      Area.get _ _ (by unfold Area.width; omega)]
  congr 1
  simp only [Area.lo, shift]
  omega

theorem Fits.covers (h : c.Fits a sz) : a.covers (c.shift a sz) := by
  have := h.range
  simp only [Area.covers, Area.stop, shift]
  omega

#print axioms chosen
#print axioms shift_index
#print axioms Fits.slice
#print axioms Fits.covers
end Consumer
end Optimizer.Mir.Memory.Narrow

namespace Optimizer.Mir.Memory.Narrow.Consumer
open MirDce Projected

variable {c : Consumer} {a : Area} {sz : Size}

private theorem masked {n : Nat} (k : BitVec n) (x y : Word)
    (same : ∀ i, i < n - k.clz.toNat → x.getLsbD i = y.getLsbD i) :
    x &&& k.setWidth 64 = y &&& k.setWidth 64 := by
  ext i hi
  rw [BitVec.getElem_and, BitVec.getElem_and]
  by_cases h : i < n - k.clz.toNat
  · rw [← BitVec.getLsbD_eq_getElem hi, same i h, BitVec.getLsbD_eq_getElem hi]
  · have upper : k.toNat < 2^i := Nat.lt_of_lt_of_le BitVec.toNat_lt_two_pow_sub_clz
      (Nat.pow_le_pow_right (by decide) (by omega))
    have low : k.getLsbD i = false := Nat.testBit_lt_two_pow upper
    simp [low]

theorem same (h : c.Fits a sz) (m : Heap) :
    c.adjust.value ((c.shift a sz).load m) = c.value (a.load m) := by
  cases c with
  | extract l w =>
    simp only [adjust, value, arm_adjust]
    ext i hi
    rw [cut_bit, cut_bit]
    by_cases lt : i < w
    · rw [show ((Consumer.extract l w).shift a sz |>.load m).getLsbD (l % 8 + i) =
        (a.load m).getLsbD (l+i) from h.slice m lt]
    · simp [lt]
  | mask k =>
    refine masked k _ _ ?_
    intro i hi
    simpa [lsb] using h.slice m (i := i) hi
  | mask32 k =>
    refine masked k _ _ ?_
    intro i hi
    simpa [lsb] using h.slice m (i := i) hi

#print axioms same
end Optimizer.Mir.Memory.Narrow.Consumer

namespace Optimizer.Mir.Flow
open MirDce Fusion Uses

variable {E : Type} {x : Reg} {xs ys us vs : List (Op E)}

structure Shape (xs ys : List (Op E)) : Prop where
  edits : Edits xs ys
  args : uses ys = uses xs
  valid : ∀ s, Defined s xs → Defined s ys

structure Change (x : Reg) (xs ys : List (Op E)) : Prop extends Shape xs ys where
  sim : Sim x xs ys

theorem Shape.cons {i j : Op E} (h : Shape xs ys) (edit : Edit i j)
    (same : reads j = reads i) (localArgs : ordinary j = ordinary i) :
    Shape (i :: xs) (j :: ys) := by
  refine ⟨.cons edit h.edits, ?_, ?_⟩
  · simp only [uses, List.flatMap_cons, same]; rw [show ys.flatMap reads = xs.flatMap reads from h.args]
  · intro s ok
    have eq : add s j = add s i := by funext y; simp only [add, edit.dst]
    rw [Defined, localArgs, eq]
    exact ⟨ok.1,h.valid _ ok.2⟩

theorem Shape.refl (xs : List (Op E)) : Shape xs xs := by
  induction xs with
  | nil => exact ⟨.nil,rfl,fun _ h => h⟩
  | cons i _ ih => exact ih.cons (.same i) rfl rfl

theorem Shape.pre (h : Shape xs ys) (before : List (Op E)) :
    Shape (before ++ xs) (before ++ ys) := by
  induction before with
  | nil => exact h
  | cons i _ ih => exact ih.cons (.same i) rfl rfl

theorem Defined.append_iff (l m : List (Op E)) (s : Scope) :
    Defined s (l ++ m) ↔ Defined s l ∧ Defined (after s l) m := by
  induction l generalizing s with
  | nil =>
    rw [show after s ([] : List (Op E)) = s by funext; simp [after, writes]]
    exact ⟨fun a => ⟨trivial, a⟩, And.right⟩
  | cons i l ih =>
    rw [List.cons_append, Defined, Defined, ih, after_cons, and_assoc]

theorem Shape.append (h : Shape xs ys) (tail : Shape us vs) :
    Shape (xs ++ us) (ys ++ vs) := by
  have join {l m : List (Op E)} (z : Edits l m) : Edits (l ++ us) (m ++ vs) := by
    induction z with
    | nil => exact tail.edits
    | cons now _ ih => exact .cons now ih
    | erase silent _ ih => exact .erase silent ih
  refine ⟨join h.edits, ?_, ?_⟩
  · simp only [uses, List.flatMap_append]
    change uses ys ++ uses vs = uses xs ++ uses us
    rw [h.args,tail.args]
  · intro s ok
    obtain ⟨left,right⟩ := (Defined.append_iff _ _ _).mp ok
    have eq : after s ys = after s xs := by funext y; simp only [after,h.edits.writes_eq]
    rw [Defined.append_iff, eq]
    exact ⟨h.valid _ left,tail.valid _ right⟩

theorem Change.skip (unread : x ∉ uses xs) : Change x xs xs :=
  ⟨.refl _,Sim.unchanged unread⟩

theorem Change.append (h : Change x xs ys) (tail : Change x us vs) :
    Change x (xs ++ us) (ys ++ vs) :=
  ⟨h.toShape.append tail.toShape,Sim.append h.sim tail.sim⟩

#print axioms Shape.cons
#print axioms Shape.pre
#print axioms Defined.append_iff
#print axioms Shape.append
#print axioms Change.append
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Fusion Uses
variable {E : Type} {x : Reg} {p q z : MirDce.Program E} {g : Graph} {c : Control E}

structure Preserves (p q : MirDce.Program E) : Prop where
  inputs : used q = used p
  outputs : definitions q = definitions p
  ssa : ∀ {g}, SSA g p → SSA g q
  routes : ∀ {g c}, Routes g p c → Routes g q c
  effects : TargetPass.ScalarEffects p → TargetPass.ScalarEffects q
  trace_eq : ∀ pc, trace pc q = trace pc p

theorem Preserves.refl (p : MirDce.Program E) : Preserves p p :=
  ⟨rfl,rfl,id,id,id,fun _ => rfl⟩

theorem Preserves.trans (a : Preserves p q) (b : Preserves q z) : Preserves p z :=
  ⟨b.inputs.trans a.inputs, b.outputs.trans a.outputs, fun h => b.ssa (a.ssa h),
    fun h => b.routes (a.routes h), fun h => b.effects (a.effects h),
    fun pc => (b.trace_eq pc).trans (a.trace_eq pc)⟩

inductive Parallel (x : Reg) : MirDce.Program E → MirDce.Program E → Prop where
  | nil : Parallel x [] []
  | cons {xs ys p q} (here : Change x xs ys) (tail : Parallel x p q) :
    Parallel x (xs :: p) (ys :: q)

namespace Parallel

theorem at_pc (h : Parallel x p q) (i : Nat) : Change x (block p i) (block q i) := by
  induction h generalizing i with
  | nil => exact Change.skip (by simp [block, uses])
  | cons head _ ih => cases i with
    | zero => exact head
    | succ i => exact ih i

theorem edits (h : Parallel x p q) : BlockEdits p q := by
  refine ⟨?_,fun i => (h.at_pc i).edits⟩
  induction h with
  | nil => rfl
  | cons _ _ ih => exact congrArg Nat.succ ih

theorem inputs (h : Parallel x p q) : used q = used p := by
  induction h with
  | nil => rfl
  | @cons xs ys p q head _ ih =>
    simp only [used, List.flatten_cons, List.flatMap_append]
    change uses ys ++ used q = uses xs ++ used p
    rw [head.args,ih]

theorem result (h : Parallel x p q) (pc : E → Nat) (n : Nat) {s t : State E}
    (rel : Matches x s t) : trace pc p n s = trace pc q n t := by
  induction n generalizing s t with
  | zero => rfl
  | succ n ih =>
    have after := (h.at_pc (pc s.1)).sim rel.regs rel
    unfold block at after
    rw [trace, trace, ← rel.world, ih after, after.world]

theorem preserves (h : Parallel x p q) : Preserves p q := by
  refine ⟨h.inputs, h.edits.definitions_eq, ?_, h.edits.routes, h.edits.effects, ?_⟩
  · intro g ok
    exact h.edits.ssa ok (fun i => (h.at_pc i).valid _ (ok.uses i))
  · intro pc
    funext n s
    exact (h.result pc n (s := s) (t := s) ⟨rfl, fun _ _ => rfl⟩).symm

theorem skip (miss : x ∉ used p) : Parallel x p p := by
  induction p with
  | nil => exact .nil
  | cons xs p ih =>
    simp only [used, List.flatten_cons, List.flatMap_append, List.mem_append, not_or] at miss
    exact .cons (Change.skip miss.1) (ih miss.2)

theorem pre (u : MirDce.Program E) (miss : x ∉ used u) (h : Parallel x p q) :
    Parallel x (u ++ p) (u ++ q) := by
  induction u with
  | nil => exact h
  | cons xs u ih =>
    simp only [used, List.flatten_cons, List.flatMap_append, List.mem_append, not_or] at miss
    exact .cons (Change.skip miss.1) (ih miss.2)

#print axioms at_pc
#print axioms edits
#print axioms result
#print axioms preserves
end Parallel
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Fusion Uses

variable {E : Type} {x : Reg} {l r : MirDce.Program E}
  {pre gap post : List (Op E)} {i j u v : Op E}

def pair (left : MirDce.Program E) (pre : List (Op E)) (i : Op E) (gap : List (Op E))
    (u : Op E) (post : List (Op E)) (right : MirDce.Program E) :=
  left ++ (pre ++ i :: (gap ++ u :: post)) :: right

theorem only_use (reads_once : reads u = [x])
    (once : (used (pair l pre i gap u post r)).count x = 1) :
    x ∉ used l ∧ x ∉ uses pre ∧ x ∉ reads i ∧ x ∉ uses gap ∧ x ∉ uses post ∧ x ∉ used r := by
  simp only [pair, used, List.flatten_append, List.flatten_cons, List.flatMap_append,
    List.flatMap_cons, List.count_append, reads_once, List.count_cons_self, List.count_nil] at once
  simp only [used, uses, ← List.count_eq_zero]
  omega

theorem no_write (dst : destination i = some x)
    (unique : (definitions (pair l pre i gap u post r)).Nodup) :
    x ∉ writes gap := by
  simp only [pair, definitions, writes, List.flatten_append, List.flatten_cons, List.filterMap_append,
    List.filterMap_cons, dst, List.nodup_append, List.nodup_cons, List.mem_append] at unique
  unfold writes
  grind

/-- A checked in-place producer and consumer edit. The intervening code
    may call out and mutate memory. It cannot observe the temporary. -/
theorem one_pair (reads_once : reads u = [x]) (dst : destination i = some x)
    (once : (used (pair l pre i gap u post r)).count x = 1)
    (unique : (definitions (pair l pre i gap u post r)).Nodup)
    (local_eq : x ∉ reads i → x ∉ uses gap → x ∉ writes gap →
      Change x (i :: (gap ++ [u])) (j :: (gap ++ [v]))) :
    Preserves (pair l pre i gap u post r) (pair l pre j gap v post r) := by
  obtain ⟨left, a, b, c, d, right⟩ := only_use reads_once once
  have mid := local_eq b c (no_write dst unique)
  have body := (Change.skip a).append (mid.append (Change.skip d))
  simp only [List.cons_append, List.append_assoc, List.nil_append] at body
  exact (Parallel.pre l left (.cons body (.skip right))).preserves

#print axioms only_use
#print axioms no_write
#print axioms one_pair
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Memory.Narrow
open MirDce Flow Uses

inductive Base where
  | fixed
  | indexed (index : Reg) (scale : Nat)
  deriving DecidableEq

variable {E : Type} {a : Area} {c : Consumer} {sz : Size}
  {x : Reg} {r q : File} {base : Base}

def Base.load (x : Reg) (a : Area) : Base → Inst E
  | .fixed => .load x a
  | .indexed i s => .indexed x a i s

def Base.addr (a : Area) (r : File) : Base → Area
  | .fixed => a
  | .indexed i s => Memory.indexed a (r i) s

def Consumer.use (d x : Reg) : Consumer → Inst E
  | .extract b w => .extract d x b w
  | .mask k => .calc d (.immediate .arm64 x (.andImm k))
  | .mask32 k => .calc d (.immediate .arm64 x (.andImm32 k))

theorem Base.set (base : Base) (x : Reg) (a : Area) (snap r : File) (e : World E) :
    MirDce.step snap (base.load x a).op (e,r) =
    (e, MirDce.write r (some x) ((base.addr a r).load e.1)) := by cases base <;> rfl

theorem Base.same (h : Except x r q) (miss : x ∉ reads (base.load (E := E) x a).op)
    (b : Area) : base.addr b r = base.addr b q := by
  cases base with
  | fixed => rfl
  | indexed i s =>
    simp only [addr]
    rw [h i (fun eq => miss (eq ▸ List.mem_cons_self))]

theorem Base.dst (base : Base) (x : Reg) (a : Area) :
    destination (base.load (E := E) x a).op = some x := by cases base <;> rfl

theorem Base.field (base : Base) (h : c.Fits a sz) (r : File) (m : Heap) :
    c.adjust.value ((base.addr (c.shift a sz) r).load m) = c.value ((base.addr a r).load m) := by
  cases base with
  | fixed => exact Consumer.same h _
  | indexed i s =>
    rw [addr, addr, Consumer.shift_index]
    exact Consumer.same (h.index _ _) _

theorem Consumer.set (c : Consumer) (d x : Reg) (snap r : File) (e : World E) :
    MirDce.step snap (c.use d x).op (e,r) =
    (e, MirDce.write r (some d) (c.value (r x))) := by cases c <;> rfl

theorem Consumer.reads_once (c : Consumer) (d x : Reg) :
    reads (c.use (E := E) d x).op = [x] := by cases c <;> rfl

theorem shape (base : Base) (a b : Area) (d x : Reg) (c : Consumer) (gap : List (Op (World E))) :
    Shape ((base.load x a).op :: (gap ++ [(c.use d x).op]))
      ((base.load x b).op :: (gap ++ [(c.adjust.use d x).op])) := by
  have use : Shape [(c.use (E := E) d x).op] [(c.adjust.use d x).op] := by
    cases c <;> exact Shape.cons (Shape.refl []) (.pure _ _ _ _ _) rfl rfl
  cases base <;> exact Shape.cons (use.pre gap) (.pure _ _ _ _ _) rfl rfl

#print axioms Base.set
#print axioms Base.field
#print axioms Consumer.set
#print axioms shape
end Optimizer.Mir.Memory.Narrow

namespace Optimizer.Mir.Memory.Narrow
open MirDce Fusion Flow Uses

variable {E : Type} {a : Area} {c : Consumer} {sz : Size}
  {x : Reg} {base : Base} {gap : List (Op (World E))}

theorem segment (d : Reg) (fits : c.Fits a sz)
    (miss : x ∉ reads (base.load (E := E) x a).op) (unused : x ∉ uses gap)
    (stable_x : x ∉ writes gap) :
    Change x ((base.load x a).op :: (gap ++ [(c.use d x).op]))
      ((base.load x (c.shift a sz)).op :: (gap ++ [(c.adjust.use d x).op])) := by
  refine ⟨shape _ _ _ _ _ _ _, ?_⟩
  rintro sa sb snapshots ⟨e,r⟩ ⟨f,q⟩ ⟨rfl : e = f, eq⟩
  rw [exec_cons, exec_cons sb, Base.set, Base.set, ← Base.same eq miss,
    exec_append, exec_append]
  let left := MirDce.write r (some x) ((base.addr a r).load e.1)
  let right := MirDce.write q (some x) ((base.addr (c.shift a sz) r).load e.1)
  have after : Matches x (exec sa gap (e,left)) (exec sb gap (e,right)) :=
    Sim.unchanged unused snapshots ⟨rfl, eq.hidden _ _⟩
  have set (u : Consumer) (snap : File) (t : State (World E)) :
      exec snap [(u.use d x).op] t =
        (t.1,MirDce.write t.2 (some d) (u.value (t.2 x))) :=
    Consumer.set _ _ _ _ _ _
  rw [set, set, stable _ _ _ _ stable_x, stable _ _ _ _ stable_x]
  refine ⟨after.world, ?_⟩
  have same := base.field fits r e.1
  simp only [MirDce.write, ↓reduceIte, same]
  exact after.regs.set _ _

#print axioms segment
end Optimizer.Mir.Memory.Narrow

/- The Rust lookup table records the most recent direct or indexed state
   load for each destination. Searching the current prefix backwards also
   recovers the gap and statements on either side of the selected entry. -/
namespace Optimizer.Mir.Memory.Narrow
open MirDce Flow Uses

variable {E : Type}

structure Site where
  dst : Reg
  src : Reg
  op : Consumer

structure Found (E : Type) where
  pre : Code E
  addr : Base
  area : Area
  gap : Code E

def user : Inst E → Option Site
  | .extract d x l w => some ⟨d,x,.extract l w⟩
  | .calc d (.immediate .arm64 x (.andImm k)) => some ⟨d,x,.mask k⟩
  | .calc d (.immediate .arm64 x (.andImm32 k)) => some ⟨d,x,.mask32 k⟩
  | _ => none

def load : Inst E → Option (Reg × Base × Area)
  | .load x a => some (x,.fixed,a)
  | .indexed x a i s => some (x,.indexed i s,a)
  | _ => none

def search (x : Reg) : Code E → Code E → Option (Found E)
  | [], _ => none
  | i :: rest, gap =>
    match load i with
    | some (d,base,area) =>
      if d = x then some ⟨rest.reverse,base,area,gap⟩ else search x rest (i :: gap)
    | none => search x rest (i :: gap)

def Found.rebuild (h : Found E) (x : Reg) (a : Area) :=
  h.pre ++ h.addr.load x a :: h.gap

theorem user_eq {i : Inst E} {u : Site} (eq : user i = some u) : i = u.op.use u.dst u.src := by
  unfold user at eq
  split at eq <;> cases eq <;> rfl

theorem load_eq {i : Inst E} {x : Reg} {base : Base} {a : Area}
    (eq : load i = some (x,base,a)) : i = base.load x a := by
  unfold load at eq
  split at eq <;> cases eq <;> rfl

theorem search_eq {x : Reg} {xs gap : Code E} {h : Found E} (eq : search x xs gap = some h) :
    xs.reverse ++ gap = h.rebuild x h.area := by
  induction xs generalizing gap with
  | nil => contradiction
  | cons i xs ih =>
    rw [List.reverse_cons, List.append_assoc, List.singleton_append]
    rw [search] at eq
    split at eq
    · rename_i d base a hit
      split at eq
      · subst d; cases eq; rw [load_eq hit]; rfl
      · exact ih eq
    · exact ih eq

theorem selected {x : Reg} {xs : Code E} {h : Found E}
    (eq : search x xs.reverse [] = some h) : xs = h.rebuild x h.area := by simpa using search_eq eq

#print axioms user_eq
#print axioms load_eq
#print axioms selected
end Optimizer.Mir.Memory.Narrow
