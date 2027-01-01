import MirAlgebra
import MirCopy
import MirNarrow

namespace Optimizer.Mir.Flow.Augment
open MirDce Uses
variable {E : Type} {p q : MirDce.Program E} {g : Graph}
  {d h x y : Reg} {r z : File} {s t : Scope} {xs ys : List (Op E)}

structure Supply where
  first : Nat
  requested : List Reg
  deriving DecidableEq

namespace Supply
variable {a : Supply}

def old (a : Supply) (d : Reg) := d.toNat < a.first

/-- Rank in the requested definition list models the order of successful
    try_alloc calls. No virtual register with ID u32::MAX can be allocated. -/
def reserve (a : Supply) (d : Reg) : Option Reg :=
  let k := a.first + a.requested.idxOf d
  if d ∈ a.requested ∧ k < 4294967295 then some (BitVec.ofNat 32 k) else none

/-- A multi-operation replacement requests its destination once for each
    helper. Only the consecutive part of this run belongs to it. -/
def slot (a : Supply) (d : Reg) (i : Nat) : Option Reg :=
  let j := a.requested.idxOf d + i
  if a.requested[j]? = some d ∧ a.first + j < 4294967295 then
    some (BitVec.ofNat 32 (a.first + j))
  else none

/-- At most three temporaries are used by the current emitters. -/
def extend (a : Supply) (d : Reg) := [0,1,2].filterMap (a.slot d) ++ [d]

theorem index (rs : List Reg) (m : d ∈ rs) : rs[rs.idxOf d]? = some d := by
  induction rs with
  | nil => contradiction
  | cons x xs ih =>
    by_cases eq : x = d
    · simp [eq]
    · simp [List.idxOf_cons,beq_eq_false_iff_ne.mpr eq,ih ((List.mem_cons.mp m).resolve_left (Ne.symm eq))]

theorem allocated (yes : a.reserve d = some h) :
    d ∈ a.requested ∧ h.toNat = a.first + a.requested.idxOf d ∧ h.toNat < 4294967295 := by
  obtain ⟨⟨m,lt⟩,rfl⟩ := (Option.ite_none_right_eq_some.mp yes).imp_right Option.some.inj
  rw [BitVec.toNat_ofNat,Nat.mod_eq_of_lt (by omega : a.first + a.requested.idxOf d < 2^32)]
  exact ⟨m,rfl,lt⟩

theorem fresh (yes : a.reserve d = some h) : ¬a.old h := by
  unfold old; rw [(allocated yes).2.1]; omega

theorem injective (x1 : a.reserve x = some h) (y1 : a.reserve y = some h) : x = y := by
  obtain ⟨mx,hx,_⟩ := allocated x1
  obtain ⟨my,hy,_⟩ := allocated y1
  have same : a.requested.idxOf x = a.requested.idxOf y := by omega
  have atX := index _ mx
  rw [same,index _ my] at atX
  exact Option.some.inj atX.symm

theorem first_slot (a : Supply) (d : Reg) : a.slot d 0 = a.reserve d := by
  by_cases m : d ∈ a.requested
  · simp [slot,reserve,index _ m,m]
  · have miss : a.requested[a.requested.idxOf d]? ≠ some d :=
      fun h => m (List.mem_of_getElem? h)
    simp [slot,reserve,m,miss]

theorem slot_spec {i : Nat} (yes : a.slot d i = some h) :
    a.requested[a.requested.idxOf d + i]? = some d ∧
    h.toNat = a.first + (a.requested.idxOf d + i) ∧ h.toNat < 4294967295 := by
  obtain ⟨⟨m,lt⟩,rfl⟩ := (Option.ite_none_right_eq_some.mp yes).imp_right Option.some.inj
  rw [BitVec.toNat_ofNat,Nat.mod_eq_of_lt (by omega : a.first + (a.requested.idxOf d + i) < 2^32)]
  exact ⟨m,rfl,lt⟩

theorem freshSlot {i : Nat} (yes : a.slot d i = some h) : ¬a.old h := by
  unfold old; rw [(slot_spec yes).2.1]; omega

theorem owner {i j : Nat} (one : a.slot x i = some h) (two : a.slot y j = some h) :
    x = y ∧ i = j := by
  obtain ⟨mx,hx,_⟩ := slot_spec one
  obtain ⟨my,hy,_⟩ := slot_spec two
  have same : a.requested.idxOf x + i = a.requested.idxOf y + j := by omega
  rw [same,my] at mx
  cases mx
  exact ⟨rfl,by omega⟩

theorem inside : h ∈ a.extend d ↔ (∃ i ∈ [0,1,2], a.slot d i = some h) ∨ h = d := by
  rw [extend,List.mem_append,List.mem_filterMap,List.mem_singleton]

theorem pair_limit (hit : a.reserve d = some h) : [h,d].Sublist (a.extend d) := by
  rw [extend,List.filterMap_cons_some (first_slot a d |>.trans hit)]
  exact .cons_cons _ (List.sublist_append_right ..)

theorem double_limit (hit : a.slot d 0 = some x) (next : a.slot d 1 = some y) :
    [x,y,d].Sublist (a.extend d) := by
  rw [extend,List.filterMap_cons_some hit,List.filterMap_cons_some next]
  exact .cons_cons _ (.cons_cons _ (List.sublist_append_right ..))

theorem triple_limit (hit : a.slot d 0 = some x) (next : a.slot d 1 = some y)
    (last : a.slot d 2 = some h) : [x,y,h,d].Sublist (a.extend d) := by
  rw [extend,List.filterMap_cons_some hit,List.filterMap_cons_some next,List.filterMap_cons_some last]
  exact .refl _

theorem distinct {l : List Reg} (u : l.Nodup) (bound : ∀ v ∈ l, a.old v) :
    (l.flatMap a.extend).Nodup := by
  induction l with
  | nil => exact .nil
  | cons b l ih =>
    obtain ⟨miss,tail⟩ := List.nodup_cons.mp u
    have oldB := bound b List.mem_cons_self
    have oldTail := fun v m => bound v (List.mem_cons_of_mem b m)
    rw [List.flatMap_cons,List.nodup_append]
    refine ⟨?_,ih tail oldTail,?_⟩
    · rw [extend,List.nodup_append]
      refine ⟨?_,by simp,?_⟩
      · exact List.Pairwise.filterMap _ (fun _ _ ne _ h _ k eq => ne (owner h (eq.symm ▸ k)).2)
          (by decide : [0,1,2].Nodup)
      · intro x mx y my eq
        obtain ⟨_,_,hit⟩ := List.mem_filterMap.mp mx
        cases List.mem_singleton.mp my
        exact freshSlot hit (eq.symm ▸ oldB)
    · intro x mx y my eq
      subst y
      obtain ⟨v,mv,m⟩ := List.mem_flatMap.mp my
      rcases inside.mp mx with ⟨_,_,first⟩ | rfl <;> rcases inside.mp m with ⟨_,_,more⟩ | rfl
      · exact miss ((owner first more).1 ▸ mv)
      · exact freshSlot first (oldTail _ mv)
      · exact freshSlot more oldB
      · exact miss mv

end Supply

#print axioms Supply.index
#print axioms Supply.allocated
#print axioms Supply.fresh
#print axioms Supply.injective
#print axioms Supply.first_slot
#print axioms Supply.slot_spec
#print axioms Supply.freshSlot
#print axioms Supply.owner
#print axioms Supply.inside
#print axioms Supply.pair_limit
#print axioms Supply.double_limit
#print axioms Supply.triple_limit
#print axioms Supply.distinct
end Optimizer.Mir.Flow.Augment

namespace Optimizer.Mir.Flow.Augment
open MirDce Uses
variable {E : Type} {p q : MirDce.Program E} {g : Graph}
  {d h x y : Reg} {r z : File} {s t : Scope} {xs ys : List (Op E)}

variable {a : Supply} {i : Op E} {b c : File}

def Agree (a : Supply) (r z : File) := ∀ d, a.old d → r d = z d

theorem Agree.args (h : Agree a r z) {xs : List Reg} (used : ∀ d ∈ xs, a.old d) :
    xs.map r = xs.map z := List.map_congr_left fun _ m => h _ (used _ m)

theorem Agree.update (h : Agree a r z) (d : Option Reg) (w : Word) :
    Agree a (MirDce.write r d w) (MirDce.write z d w) := by
  intro x old
  simp only [MirDce.write,h _ old]

theorem Agree.extra (h : Agree a r z) (fresh : ¬a.old x) (v : Word) :
    Agree a r (MirDce.write z (some x) v) := by
  intro d old
  have ne : d ≠ x := fun e => fresh (e ▸ old)
  simp [MirDce.write,h _ old,ne]

structure Segment (a : Supply) (xs ys : List (Op E)) : Prop where
  outputs : writes xs ⊆ writes ys
  limit : (writes ys).Sublist ((writes xs).flatMap a.extend)
  valid : ∀ s, Defined s xs → Defined s ys
  exec_eq : ∀ {b c}, Agree a b c → ∀ e : E, ∀ {r z}, Agree a r z →
    let l := exec b xs (e,r)
    let t := exec c ys (e,z)
    l.1 = t.1 ∧ Agree a l.2 t.2

namespace Segment

theorem nil (a : Supply) : Segment (E := E) a [] [] :=
  ⟨List.Subset.refl _,.refl _,fun _ _ => trivial,fun _ _ _ _ h => ⟨rfl,h⟩⟩

theorem unchanged (used : ∀ x ∈ reads i, a.old x) : Segment a [i] [i] := by
  refine ⟨List.Subset.refl _,?_,fun _ => id,?_⟩
  · rw [writes,List.filterMap_cons]
    cases h : destination i with
    | none => exact .refl _
    | some d =>
      change [d].Sublist (a.extend d ++ [])
      rw [Supply.extend,List.append_nil]
      exact List.sublist_append_right _ _
  · intro b c snap e r z prev
    cases i with
    | defn d prior args f =>
      have eq : args.map (if prior then b else r) = args.map (if prior then c else z) := by
        cases prior
        · exact prev.args used
        · exact snap.args used
      simp only [exec,eq]
      exact ⟨trivial,prev.update _ _⟩
    | effect d args f =>
      have eq : args.map r = args.map z := prev.args used
      simp only [exec,eq]
      exact ⟨trivial,prev.update _ _⟩

end Segment

#print axioms Agree.args
#print axioms Agree.update
#print axioms Agree.extra
#print axioms Segment.nil
#print axioms Segment.unchanged
end Optimizer.Mir.Flow.Augment

namespace Optimizer.Mir.Flow.Augment
open MirDce Uses
variable {E : Type} {p q : MirDce.Program E} {g : Graph}
  {d h x y : Reg} {r z : File} {s t : Scope} {xs ys : List (Op E)}

variable {a : Supply} {l k : List (Op E)}

theorem Segment.append (h : Segment a xs ys) (tail : Segment a l k) :
    Segment a (xs ++ l) (ys ++ k) := by
  constructor
  · simp only [writes,List.filterMap_append]
    exact fun _ m => List.mem_append.mpr (Or.imp (fun x => h.outputs x) (fun y => tail.outputs y) (List.mem_append.mp m))
  · simp only [writes,List.filterMap_append,List.flatMap_append]
    exact h.limit.append tail.limit
  · intro s ok
    obtain ⟨left,right⟩ := (Defined.append_iff _ _ _).mp ok
    rw [Defined.append_iff]
    exact ⟨h.valid _ left,tail.valid _ (right.mono fun _ => Or.imp_right (fun m => h.outputs m))⟩
  · intro b c snap e r z prev
    obtain ⟨eq,after⟩ := h.exec_eq snap e prev
    rw [exec_append,exec_append,← Prod.eta (exec b xs _),← Prod.eta (exec c ys _),←eq]
    exact tail.exec_eq snap _ after

theorem rest (ok : ∀ i ∈ xs, ∀ x ∈ reads i, a.old x) : Segment a xs xs := by
  induction xs with
  | nil => exact .nil _
  | cons i xs ih =>
    exact (Segment.unchanged (ok i List.mem_cons_self)).append
      (ih fun j m => ok j (List.mem_cons_of_mem _ m))

theorem mapped {A : Type} (items : List A) (f : A → Op E) (g : A → List (Op E))
    (each : ∀ i ∈ items, Segment a [f i] (g i)) :
    Segment a (items.map f) (items.flatMap g) := by
  induction items with
  | nil => exact .nil _
  | cons i items ih =>
    exact (each i List.mem_cons_self).append (ih fun j m => each j (List.mem_cons_of_mem _ m))

#print axioms Segment.append
#print axioms rest
#print axioms mapped
end Optimizer.Mir.Flow.Augment

namespace Optimizer.Mir.Flow.Augment
open MirDce Uses
variable {E : Type} {p q : MirDce.Program E} {g : Graph}
  {d h x y : Reg} {r z : File} {s t : Scope} {xs ys : List (Op E)}

variable {a : Supply} {b : Nat}

structure Changes (a : Supply) (p q : MirDce.Program E) : Prop where
  size : q.length = p.length
  edits : ∀ b, Segment a (block p b) (block q b)

namespace Changes

theorem limit (h : Changes a p q) :
    (definitions q).Sublist ((definitions p).flatMap a.extend) := by
  induction p generalizing q with
  | nil =>
    have none := List.eq_nil_of_length_eq_zero h.size
    rw [none]; exact .refl _
  | cons i p ih =>
    cases q with
    | nil => cases h.size
    | cons j q =>
      have tail : Changes a p q := ⟨Nat.succ.inj h.size,fun b => h.edits (b+1)⟩
      simp only [definitions,List.flatten_cons,writes,List.filterMap_append,List.flatMap_append]
      exact (h.edits 0).limit.append (ih tail)

theorem visit (h : Changes a p q) (v : Visit g q b t) :
    ∃ s, Visit g p b s ∧ ∀ x, s x → t x := by
  induction v with
  | first => exact ⟨_, .first,fun _ m => m⟩
  | @step i _ _ _ edge ih =>
    obtain ⟨_,old,sub⟩ := ih
    refine ⟨_,.step old edge,fun _ => Or.imp (sub _) (fun m => (h.edits i).outputs m)⟩

theorem before (h : Changes a p q) (m : incoming g p b d) : incoming g q b d := by
  intro s v
  obtain ⟨_,old,sub⟩ := h.visit v
  exact sub _ (m _ old)

theorem after (h : Changes a p q) (m : outgoing g p b d) : outgoing g q b d :=
  Or.imp h.before (fun x => (h.edits b).outputs x) m

theorem ssa (h : Changes a p q) (pre : SSA g p) (old : ∀ d ∈ definitions p, a.old d)
    (inputs : ∀ d, g.inputs d → a.old d) : SSA g q := by
  constructor
  · intro d m i
    obtain ⟨v,mv,inc⟩ := List.mem_flatMap.mp (h.limit.subset m)
    rcases Supply.inside.mp inc with ⟨_,_,fresh⟩ | rfl
    · exact Supply.freshSlot fresh (inputs _ i)
    · exact pre.inputs _ mv i
  · exact (Supply.distinct pre.unique old).sublist h.limit
  · intro b hb
    rw [h.size] at hb
    obtain ⟨_,v⟩ := pre.reachable b hb
    exact v.change
  · intro b
    exact ((h.edits b).valid _ (pre.uses b)).mono (fun _ => h.before)

theorem trace_eq (h : Changes a p q) (pc : E → Nat) (e : E) (n : Nat) (eq : Agree a r z) :
    trace pc q n (e,z) = trace pc p n (e,r) := by
  induction n generalizing e r z with
  | zero => rfl
  | succ n ih =>
    obtain ⟨world,same⟩ := (h.edits (pc e)).exec_eq eq e eq
    rw [trace,trace]
    unfold block at world same
    rw [← Prod.eta (exec z _ (e,z)), ← world]
    exact congrArg (List.cons _) (ih _ same)
end Changes

#print axioms Changes.limit
#print axioms Changes.visit
#print axioms Changes.before
#print axioms Changes.after
#print axioms Changes.ssa
#print axioms Changes.trace_eq
end Optimizer.Mir.Flow.Augment

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

abbrev full := BitVec.allOnes 64
abbrev low := (BitVec.allOnes 32).setWidth 64

inductive Node where
  | both (narrow : Bool) (x y : Reg)
  | mask (x : Reg) (k : AndMask)
  deriving DecidableEq

namespace Node
variable {n : Node}

def expr : Node → Expr
  | .both false x y => .binary (.wide .and) x y
  | .both true x y => .binary (.narrow .and) x y
  | .mask x (.wide k) => .immediate .x86 x (.andImm k)
  | .mask x (.small k) => .immediate .x86 x (.andImm32 k)

def op (n : Node) (d : Reg) : Inst E := .calc d n.expr

def bits : Node → Word
  | .both true .. => low
  | .both false .. => full
  | .mask _ k => k.value

def isMask : Node → Bool
  | .both .. => false
  | .mask .. => true

def raw (r : File) : Node → Word
  | .both _ x y => r x &&& r y
  | .mask x _ => r x

theorem form (n : Node) (r : File) : n.expr.value r = n.raw r &&& n.bits := by
  cases n with
  | both small x y =>
    cases small with
    | false => exact BitVec.and_allOnes.symm
    | true =>
      change ((r x).setWidth 32 &&& (r y).setWidth 32).setWidth 64 = r x &&& r y &&& low
      rw [← BitVec.setWidth_and]; exact Algebra.trunc _
  | mask _ k => cases k <;> rfl

theorem through (mem : x ∈ n.expr.inputs) (r : File) :
    n.expr.value r &&& r x = n.expr.value r := by
  rw [n.form]
  have id : n.raw r &&& r x = n.raw r := by
    cases n with
    | both small a b =>
      cases small <;> simp [expr,Expr.inputs] at mem
      all_goals rcases mem with rfl | rfl <;> ext <;> simp [raw] <;> grind
    | mask a k =>
      cases k <;> simp [expr,Expr.inputs] at mem <;> simp [raw,mem]
  rw [BitVec.and_assoc,BitVec.and_comm _ (r x),← BitVec.and_assoc,id]

theorem reads_op (n : Node) (d : Reg) :
    reads (n.op (E := E) d).op = n.expr.inputs := by
  change reads (code (E := E) d n.expr) = _
  obtain ⟨f,h⟩ := shape (E := E) d n.expr
  rw [h]; rfl

end Node

def decode : Expr → Option Node
  | .binary (.wide .and) x y => some (.both false x y)
  | .binary (.narrow .and) x y => some (.both true x y)
  | .immediate .x86 x (.andImm k) => some (.mask x (.wide k))
  | .immediate .x86 x (.andImm32 k) => some (.mask x (.small k))
  | _ => none

def node : Inst E → Option (Reg × Node)
  | .calc d e => (decode e).map (fun n => (d,n))
  | _ => none

theorem decoded {e : Expr} {n : Node} (h : decode e = some n) : e = n.expr := by
  unfold decode at h
  split at h <;> cases h <;> rfl

theorem found {n : Node} (h : node i = some (d,n)) : i = n.op d := by
  cases i with
  | «calc» u e =>
    obtain ⟨k,hk,eq⟩ := Option.map_eq_some_iff.mp h
    cases eq
    rw [decoded hk]; rfl
  | _ => contradiction

theorem node_op (n : Node) (d : Reg) : node (n.op (E := E) d) = some (d,n) := by
  cases n with
  | both small => cases small <;> rfl
  | mask _ k => cases k <;> rfl

#print axioms Node.form
#print axioms Node.through
#print axioms Node.reads_op
#print axioms decoded
#print axioms found
#print axioms node_op
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def phiInput : Op E → Bool
  | .defn _ prior .. => prior
  | .effect .. => false

/-- One row per operand, including every phi input. A repeated input in a
    single AND still has two uses. -/
def users (p : Program E) (x : Reg) :=
  p.flatten.flatMap fun i => ((reads i.op).filter (· == x)).flatMap
    (fun _ => List.replicate (componentCount (phiInput i.op)) i)

theorem counts (p : Program E) (x : Reg) : users p x =
    p.flatten.flatMap fun i => ((reads i.op).filter (· == x)).map (fun _ => i) := by
  have one (ys : List Reg) (i : Inst E) :
      ys.flatMap (fun _ => [i]) = ys.map (fun _ => i) := by
    induction ys <;> simp_all
  simp [users,component_count,one]

theorem user : i ∈ users p x ↔ i ∈ p.flatten ∧ x ∈ reads i.op := by
  rw [counts]
  constructor
  · intro h
    obtain ⟨j,m,h⟩ := List.mem_flatMap.mp h
    obtain ⟨v,mv,rfl⟩ := List.mem_map.mp h
    obtain ⟨use,eq⟩ := List.mem_filter.mp mv
    exact ⟨m,beq_iff_eq.mp eq ▸ use⟩
  · rintro ⟨mem,use⟩
    exact List.mem_flatMap.mpr ⟨i,mem,List.mem_map.mpr ⟨x,List.mem_filter.mpr ⟨use,beq_self_eq_true _⟩,rfl⟩⟩

def inRow (row : List (Inst E)) (x : Reg) :=
  row.any (fun i => (node i).any fun v => v.1 == x)

theorem local_def {row : List (Inst E)} (h : inRow row x) : ∃ k : Node, k.op x ∈ row := by
  obtain ⟨i,m,hit⟩ := List.any_eq_true.mp h
  cases eq : node i with
  | none => rw [eq] at hit; contradiction
  | some v =>
    obtain ⟨r,n⟩ := v
    rw [eq] at hit
    have same : r = x := beq_iff_eq.mp hit
    rw [found eq,same] at m
    exact ⟨_,m⟩

def sameBlock (p : Program E) (x y : Reg) :=
  p.any fun row => inRow row x && inRow row y

def parent (p : Program E) (x : Reg) :=
  let n := (users p x).length
  if componentParent n && !componentSkip n then
    (users p x).head?.bind fun i =>
      (node i).bind fun (d,_) => if sameBlock p x d then some d else none
  else none

theorem unique_parent (p : Program E) (x : Reg) : parent p x =
    match users p x with
    | [i] => (node i).bind fun (d,_) => if sameBlock p x d then some d else none
    | _ => none := by
  unfold parent
  cases users p x with
  | nil => rfl
  | cons i is =>
    cases is with
    | nil => rfl
    | cons => simp [component_parent]

theorem parent_def (h : parent p x = some d) :
    (∃ k : Node, k.op x ∈ p.flatten) ∧ ∃ n : Node,
      users p x = [n.op d] ∧ n.op d ∈ p.flatten ∧ x ∈ n.expr.inputs := by
  rw [unique_parent] at h
  split at h
  next i use =>
    obtain ⟨⟨v,n⟩,hi,yes⟩ := Option.bind_eq_some_iff.mp h
    obtain ⟨same,eq⟩ := Option.ite_none_right_eq_some.mp yes
    cases Option.some.inj eq
    rw [found hi] at use
    obtain ⟨row,m,hit⟩ := List.any_eq_true.mp same
    obtain ⟨k,prior⟩ := local_def (Bool.and_eq_true_iff.mp hit).1
    have mem := user.mp (show n.op d ∈ users p x by rw [use]; exact List.mem_cons_self)
    exact ⟨⟨_,List.mem_flatten.mpr ⟨_,m,prior⟩⟩,n,use,mem.1,by rw [← Node.reads_op (E := E) n d]; exact mem.2⟩
  next => contradiction

theorem consumed (h : parent p x = some d) (mem : i ∈ p.flatten) (readsHere : x ∈ reads i.op) :
    ∃ n : Node, i = n.op d := by
  obtain ⟨_,n,only,_⟩ := parent_def h
  have m := user.mpr ⟨mem,readsHere⟩
  rw [only] at m
  exact ⟨n,List.mem_singleton.mp m⟩

theorem covers (p : Program E) : Covers (definitions (source p)) (parent p) := by
  intro x h
  obtain ⟨d,edge⟩ := Option.ne_none_iff_exists.mp h
  obtain ⟨n,m⟩ := (parent_def edge.symm).1
  exact defined_in m

#print axioms counts
#print axioms unique_parent
#print axioms user
#print axioms local_def
#print axioms parent_def
#print axioms consumed
#print axioms covers
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def climb (a : Aliases.Table) : Nat → Reg → Option Reg
  | 0, x => if (a x).isNone then some x else none
  | n+1, x => match a x with
    | none => some x
    | some y => climb a n y

theorem path {a : Aliases.Table} {n : Nat} :
    climb a n x = some d ↔ ∃ xs, Route a x xs d ∧ xs.length ≤ n := by
  induction n generalizing x with
  | zero =>
    constructor
    · intro h
      obtain ⟨stop,rfl⟩ := (Option.ite_none_right_eq_some.mp h).imp_right Option.some.inj
      exact ⟨_,.stop (Option.isNone_iff_eq_none.mp stop),Nat.le_refl _⟩
    · rintro ⟨_,route,le⟩
      cases route with
      | stop e => simp [climb,e]
      | step => simp at le
  | succ n ih =>
    constructor
    · intro h
      rw [climb] at h
      split at h
      next none =>
        cases h
        exact ⟨_,.stop none,Nat.zero_le _⟩
      next edge =>
        obtain ⟨_,tail,le⟩ := ih.mp h
        exact ⟨_,.step edge tail,Nat.succ_le_succ le⟩
    · rintro ⟨_,route,le⟩
      cases route with
      | stop e => simp [climb,e]
      | step e tail =>
        rw [climb,e]
        exact ih.mpr ⟨_,tail,Nat.le_of_succ_le_succ le⟩

/-- One block-local AND component per maximal consumer. A vertex
    in a cycle would be skipped, making the walk total even off SSA. -/
def root (p : Program E) := climb (parent p) (definitions (source p)).length

theorem path_iff : root p x = some d ↔ ∃ xs, Route (parent p) x xs d := by
  rw [root,path]
  exact ⟨fun ⟨_,h,_⟩ => ⟨_,h⟩,fun ⟨_,h⟩ => ⟨_,h,route_fits (covers p) h⟩⟩

theorem terminal (h : parent p d = none) : root p d = some d :=
  path_iff.mpr ⟨_,.stop h⟩

theorem follows (h : parent p x = some d) : root p x = root p d := by
  have iff (z : Reg) : root p x = some z ↔ root p d = some z := by
    rw [path_iff,path_iff]
    constructor
    · rintro ⟨_,r⟩
      cases r with
      | stop none => rw [none] at h; contradiction
      | step e tail => cases h.symm.trans e; exact ⟨_,tail⟩
    · rintro ⟨_,r⟩; exact ⟨_,.step h r⟩
  cases e : root p x with
  | some z => exact ((iff _).mp e).symm
  | none =>
    cases u : root p d with
    | none => rfl
    | some z => rw [(iff _).mpr u] at e; contradiction

#print axioms path
#print axioms path_iff
#print axioms terminal
#print axioms follows
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def members (p : Program E) (d : Reg) :=
  (p.flatten.filterMap node).filter (fun v => root p v.1 == some d)

variable {n : Node}

theorem member : (x,n) ∈ members p d ↔ n.op x ∈ p.flatten ∧ root p x = some d := by
  rw [members,List.mem_filter,List.mem_filterMap,beq_iff_eq]
  exact ⟨fun ⟨⟨i,m,h⟩,eq⟩ => ⟨found h ▸ m,eq⟩,
    fun ⟨m,eq⟩ => ⟨⟨_,m,node_op n x⟩,eq⟩⟩

def Node.narrow : Node → Bool
  | .mask _ (.small _) => true
  | .mask _ (.wide _) => false
  | .both small .. => small

def combine (xs : List (Reg × Node)) :=
  xs.foldl (fun k t => componentMeet k t.2.bits t.2.isMask t.2.narrow) full

theorem combine_eq (xs : List (Reg × Node)) :
    combine xs = xs.foldl (fun k t => k &&& t.2.bits) full := by
  simp only [combine,component_meet]

theorem meet (xs : List (Reg × Node)) (a : Word) :
    xs.foldl (fun k t => k &&& t.2.bits) a = a &&& combine xs := by
  induction xs generalizing a with
  | nil => exact BitVec.and_allOnes.symm
  | cons v xs ih =>
    simp only [combine_eq]
    rw [List.foldl_cons,List.foldl_cons,ih,ih (full &&& v.2.bits),BitVec.and_comm full,BitVec.and_allOnes,
      BitVec.and_assoc]

theorem below (h : (x,n) ∈ members p d) :
    combine (members p d) &&& n.bits = combine (members p d) := by
  generalize members p d = xs at h ⊢
  induction xs with
  | nil => contradiction
  | cons v xs ih =>
    have eq : combine (v::xs) = v.2.bits &&& combine xs := by
      rw [combine_eq,List.foldl_cons,BitVec.and_comm full,BitVec.and_allOnes,meet]
    rw [eq]
    rcases List.mem_cons.mp h with rfl | rest
    · ext; simp; grind
    · rw [BitVec.and_assoc,ih rest]

theorem absorb {a b c : Word} (h : a &&& b = a) (k : b &&& c = b) : a &&& c = a := by
  conv => lhs; lhs; rw [← h]
  rw [BitVec.and_assoc,k,h]

theorem through {xs : List Reg} (edges : Route (parent p) x xs d)
    (deps : Ready p s) (act : Actual p s r) (m : s d) : s x ∧ r d &&& r x = r d := by
  induction edges with
  | stop => exact ⟨m,BitVec.and_self⟩
  | step edge _ ih =>
    obtain ⟨prior,old⟩ := ih m
    obtain ⟨_,k,_,mem,use⟩ := parent_def edge
    refine ⟨deps _ prior _ mem _ use,absorb old ?_⟩
    rw [act _ prior _ mem]
    exact k.through use r

theorem masked (deps : Ready p s) (act : Actual p s r) (m : s d) :
    r d &&& combine (members p d) = r d := by
  have single (v : Reg × Node) (h : v ∈ members p d) : r d &&& v.2.bits = r d := by
    obtain ⟨x,n⟩ := v
    obtain ⟨mem,claim⟩ := member.mp h
    obtain ⟨_,route⟩ := path_iff.mp claim
    obtain ⟨prev,hit⟩ := through route deps act m
    refine absorb hit ?_
    rw [act _ prev _ mem,n.form,BitVec.and_assoc,BitVec.and_self]
  generalize members p d = xs at single ⊢
  induction xs with
  | nil => exact BitVec.and_allOnes
  | cons v xs ih =>
    rw [combine_eq,List.foldl_cons,BitVec.and_comm full,BitVec.and_allOnes,meet,← BitVec.and_assoc,
      single _ List.mem_cons_self, ih (fun _ m => single _ (List.mem_cons_of_mem _ m))]

#print axioms member
#print axioms combine_eq
#print axioms meet
#print axioms below
#print axioms absorb
#print axioms through
#print axioms masked
end Optimizer.Mir.Arithmetic.Component
