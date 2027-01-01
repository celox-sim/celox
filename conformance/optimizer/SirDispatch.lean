import SirFan
import SirGuardedTransfer
import SirIndexed

/- A case ladder computes from the innermost Mux outward. Switch
   priority runs the other way. A selector may be compared on either
   side, and the equality flag may be negated or copied repeatedly. -/
namespace Optimizer.Sir.Execution.Dispatch
open CaseSplit SV
variable {w : Nat → Nat} {n x : Nat}

private theorem definite (xs : List Alias) (t : Truth) (ok : t ≠ .ambiguous) :
    through xs t ≠ .ambiguous := by
  induction xs with
  | nil => exact ok
  | cons x xs ih =>
    change x.truth (through xs t) ≠ _
    generalize through xs t = r at ih ⊢
    cases x <;> cases r <;> simp_all [Alias.truth,Truth.invert]

theorem known (c : Decision w x) (s : Frame w) (clean : (s.regs x).mask = 0) :
    Predicate.Matches (c.test.taken (s.regs x)) ((c.run s).regs c.dst.reg) := by
  have ok : (c.test.base (s.regs x)).negative c.test.negative ≠ .ambiguous := by
    rw [c.test.exact _ clean]
    split <;> cases c.test.negative <;> decide
  have clear : (c.dst.get (c.run s)).mask = 0 := by
    rw [c.value,Decision.result,forward]
    have k := definite c.test.aliases _ ok
    generalize through c.test.aliases _ = z at k ⊢
    cases z <;> first | contradiction | rfl
  have eq {m n : Nat} (h : m = n) (v : Word m) :
      (resize h v).mask = 0 ↔ v.mask = 0 := by cases h; rfl
  refine ⟨(eq c.dst.one _).mp clear,?_⟩
  apply Bool.eq_iff_iff.mpr
  simp only [decide_eq_true_eq, ne_eq, c.dst.raw, c.value, Test.taken,
    Decision.result,bne_iff_ne]

structure Slot (w : Nat → Nat) (n : Nat) where
  reg : Nat
  fit : w reg = n

namespace Slot
variable (r : Slot w n)
def read (s : Frame w) := resize r.fit (s.regs r.reg)
def set (s : Frame w) (v : Word n) := write id s r.reg (resize r.fit.symm v)

theorem get (s : Frame w) (v : Word n) : r.read (r.set s v) = v := by
  simp only [read,set,write,↓reduceDIte,resize_back]

theorem save (s : Frame w) (v : Word n) {a : Nat} (sep : r.reg ≠ a) :
    (r.set s v).regs a = s.regs a := by simp [set,write,sep]

theorem send (t : Slot w n) (s : Frame w) :
    transfer s [r.reg] [t.reg] s = some (r.set s (t.read s)) := by
  have same {a b c : Nat} (ab : a = b) (cb : c = b) (v : Word a) :
      resize (ab.trans cb.symm) v = resize cb.symm (resize ab v) := by cases ab; cases cb; rfl
  rw [transfer,dif_pos (t.fit.trans r.fit.symm),transfer]
  exact congrArg (fun v => some (write id s r.reg v)) (same t.fit r.fit _)

end Slot

structure Row (w : Nat → Nat) (x n : Nat) where
  cond : Decision w x
  arm : Slot w n
  dst : Slot w n

namespace Row
variable (r : Row w x n)

def key := r.cond.test.value.toNat

def selectOp (d y z : Slot w n) (flag : Nat) : Instruction w :=
  .localOp (.mux d.reg flag y.reg z.reg (y.fit.trans d.fit.symm) (z.fit.trans d.fit.symm))

theorem selectOp_value (d y z : Slot w n) (flag : Nat) (s : Frame w) (sg : Nat → Bool)
    (yes : Bool) (known : Predicate.Matches yes (s.regs flag)) :
    execute false sg (selectOp d y z flag) s = ([],d.set s ((if yes then y else z).read s),none) := by
  have same {a b c : Nat} (ab : a = b) (cb : c = b) (v : Word a) :
      ((ab.trans cb.symm) ▸ v : Word c) = resize cb.symm (resize ab v) := by cases ab; cases cb; rfl
  simp only [selectOp,execute,Sir.step,known.select,Slot.set,Slot.read]
  cases yes
  · exact congrArg (fun v => ([],write id s d.reg v,none)) (same z.fit d.fit _)
  · exact congrArg (fun v => ([],write id s d.reg v,none)) (same y.fit d.fit _)

def op (carry : Slot w n) : Instruction w :=
  let pos := r.cond.test.equalEdge
  selectOp r.dst (if pos then r.arm else carry) (if pos then carry else r.arm) r.cond.dst.reg

theorem select (carry : Slot w n) (s : Frame w) (sg : Nat → Bool)
    (clean : (s.regs x).mask = 0) :
    execute false sg (r.op carry) (r.cond.run s) =
      ([],r.dst.set (r.cond.run s)
        ((if r.key = (s.regs x).payload.toNat then r.arm else carry).read (r.cond.run s)),none) := by
  rw [op,selectOp_value _ _ _ _ _ _ _ (known r.cond s clean),r.cond.test.outcome,
    r.cond.test.exact _ clean,key]
  have hit : (r.cond.test.value.toNat = (s.regs x).payload.toNat) ↔ (s.regs x).payload = r.cond.test.value :=
    BitVec.toNat_inj.trans eq_comm
  by_cases h : (s.regs x).payload = r.cond.test.value <;>
    cases r.cond.test.equalEdge <;> simp only [hit,h] <;> rfl

end Row

#print axioms known
#print axioms Slot.get
#print axioms Slot.save
#print axioms Slot.send
#print axioms Row.selectOp_value
#print axioms Row.select
end Optimizer.Sir.Execution.Dispatch

namespace Optimizer.Sir.Execution.Dispatch
variable {w : Nat → Nat} {n x : Nat}

def root (base : Slot w n) : List (Row w x n) → Slot w n
  | [] => base
  | a::_ => a.dst

def stage (a b : Slot w n) : Slot w n × Slot w n :=
  let r := Projected.Routes.stage (a.reg,b.reg)
  (⟨r.1,by simp only [r,Projected.Routes.case_stage,a.fit]⟩,
   ⟨r.2,by simp only [r,Projected.Routes.case_stage,b.fit]⟩)

theorem stage_eq (a b : Slot w n) : stage a b = (a,b) := by rfl

def pick (base : Slot w n) (k : Nat) : List (Row w x n) → Slot w n
  | [] => base
  | a::xs =>
    let arms := stage a.arm (pick base k xs)
    if a.key = k then arms.1 else arms.2

def inputs (base : Slot w n) (xs : List (Row w x n)) := base :: xs.map Row.arm

theorem picked (base : Slot w n) (k : Nat) (xs : List (Row w x n)) :
    pick base k xs ∈ inputs base xs := by
  induction xs with
  | nil => exact List.mem_cons_self
  | cons a xs ih =>
    simp only [pick,stage_eq]
    simp only [inputs,List.map_cons,List.mem_cons] at ih ⊢
    split <;> grind

def code (base : Slot w n) : List (Row w x n) → Code w
  | [] => []
  | a::xs => (code base xs ++ a.cond.code) ++ [a.op (root base xs)]

/-- These are checks on registers written by the comparison and Mux.
    No choice depends on a value overwritten while evaluating the chain. -/
structure Separated (base : Slot w n) (a : Row w x n) (xs : List (Row w x n)) : Prop where
  selector : x ∉ SSA.written a.cond.code
  output : x ≠ a.dst.reg
  carry : (root base xs).reg ∉ SSA.written a.cond.code
  values : ∀ v ∈ inputs base xs, v.reg ∉ SSA.written a.cond.code
  stable : ∀ v ∈ inputs base (a::xs), a.dst.reg ≠ v.reg

def Safe (base : Slot w n) : List (Row w x n) → Prop
  | [] => True
  | a::xs => Separated base a xs ∧ Safe base xs

variable {base : Slot w n} {a : Row w x n} {xs : List (Row w x n)}
  {sg : Nat → Bool} {s : Frame w}

def Evaluated (base : Slot w n) (xs : List (Row w x n)) (sg : Nat → Bool) (s : Frame w) :=
  ∃ t, body false sg (code base xs) s = ([],t,none) ∧
    t.regs x = s.regs x ∧
    (root base xs).read t = (pick base (s.regs x).payload.toNat xs).read t

theorem last (h : Separated base a xs) (clean : (s.regs x).mask = 0)
    (done : Evaluated base xs sg s) :
    ∃ v, body false sg (code base xs ++ a.cond.code) s = ([],v,none) ∧
      v.regs x = s.regs x ∧
      execute false sg (a.op (root base xs)) v =
        ([],a.dst.set v ((pick base (s.regs x).payload.toNat (a::xs)).read v),none) := by
  obtain ⟨t,run,key,res⟩ := done
  refine ⟨a.cond.run t,?_,(a.cond.untouched h.selector _).trans key,?_⟩
  · rw [body_append,run]
    simp only [CaseSplit.Decision.evaluate,List.nil_append]
  · rw [a.select _ _ _ (by rw [key];exact clean),key]
    simp only [pick,stage_eq]
    split
    · rfl
    · simp only [Slot.read,a.cond.untouched h.carry,
        a.cond.untouched (h.values _ (picked base _ xs))]
      exact congrArg (fun v => ([],a.dst.set (a.cond.run t) v,none)) res

theorem evaluate (ok : Safe base xs) (sg : Nat → Bool) (s : Frame w)
    (clean : (s.regs x).mask = 0) : Evaluated base xs sg s := by
  induction xs with
  | nil => exact ⟨s,rfl,rfl,rfl⟩
  | cons a xs ih =>
    obtain ⟨h,tail⟩ := ok
    obtain ⟨v,run,key,step⟩ := last h clean (ih tail)
    let chosen := pick base (s.regs x).payload.toNat (a::xs)
    refine ⟨a.dst.set v (chosen.read v),?_,(a.dst.save _ _ h.output.symm).trans key,?_⟩
    · rw [code,body_append,run]
      simp only [body,step,List.nil_append,chosen]
    · rw [root,Slot.get]
      unfold chosen
      simp only [Slot.read,Slot.save _ _ _ (h.stable _ (picked base _ _))]

#print axioms picked
#print axioms last
#print axioms evaluate
end Optimizer.Sir.Execution.Dispatch

namespace Optimizer.Sir.Execution.Dispatch
variable {w : Nat → Nat} {n x : Nat}

def target (merge r : Nat) := merge + 1 + r

open Projected.Routes

variable (base : Slot w n) (xs : List (Row w x n)) (merge : Nat)

/-- Enumerating an eight-bit domain in order gives the effective
    BTreeMap keys, with repeated and default-valued entries removed. -/
def keys :=
  (List.range (domainSize (w x))).filter fun i =>
    emitCase (pick base i xs).reg base.reg

theorem unique : (keys base xs).Nodup := List.nodup_range.filter _

theorem member (k : Nat) : k ∈ keys base xs ↔
    k < 2 ^ w x ∧ (pick base k xs).reg ≠ base.reg := by
  simp [keys,case_omit,case_domain,Nat.shiftLeft_eq]

theorem miss (k : Nat) (fits : k < 2 ^ w x) (absent : k ∉ keys base xs) :
    (pick base k xs).reg = base.reg := by
  exact Classical.byContradiction fun ne => absent ((member base xs k).mpr ⟨fits,ne⟩)

theorem partial_domain (k : Nat) (fits : k < 2 ^ w x) (absent : k ∉ keys base xs) :
    keepDefault (keys base xs).length (domainSize (w x)) := by
  rw [case_default,decide_eq_true_eq]
  let limit := domainSize (w x)
  have valid : k ∈ List.range limit := by
    simp [limit,case_domain,Nat.shiftLeft_eq,fits]
  have small : (keys base xs).length ≤ limit :=
    Nat.le_trans (List.length_filter_le _ _) (Nat.le_of_eq List.length_range)
  refine Nat.lt_of_le_of_ne small ?_
  intro full
  have all := List.length_filter_eq_length_iff.mp (show
      (keys base xs).length = (List.range limit).length by rw [List.length_range];exact full)
  exact absent (List.mem_filter.mpr ⟨valid,all k valid⟩)

def table := (keys base xs).map fun k => (k,target merge (pick base k xs).reg)

/-- A covering switch may reuse an existing target for the unreachable
    default. Otherwise keep the source ladder's final fallback. -/
def fallback :=
  if keepDefault (keys base xs).length (domainSize (w x))
  then base.reg else (pick base 0 xs).reg

def switch := Terminator.switch x (table base xs merge) (target merge (fallback base xs))

theorem ordered : (table base xs merge).map Prod.fst = keys base xs := by
  simp [table,Function.comp_def]

theorem routes_to {e : Edge} (h : e ∈ successors (switch base xs merge)) :
    ∃ r : Slot w n, e = ⟨target merge r.reg,[]⟩ := by
  rcases List.mem_cons.mp h with eq | rest
  · simp only [fallback] at eq
    split at eq
    · exact ⟨base,eq⟩
    · exact ⟨pick base 0 xs,eq⟩
  · simp only [table,List.mem_map] at rest
    obtain ⟨⟨k,i⟩,⟨j,_,eq⟩,rfl⟩ := rest
    cases eq
    exact ⟨_,rfl⟩

theorem dispatch (s : Frame w) :
    choose (switch base xs merge) s =
      .inl ⟨target merge (pick base (s.regs x).payload.toNat xs).reg,[]⟩ := by
  let k := (s.regs x).payload.toNat
  let hits := fun a : Nat × Nat => a.1 == k
  simp only [switch,choose]
  cases h : (table base xs merge).find? hits with
  | none =>
    have absent : k ∉ keys base xs := by
      intro m
      have no := List.find?_eq_none.mp h
      exact no _ (List.mem_map.mpr ⟨k,m,rfl⟩) (by simp [hits])
    have fit := (s.regs x).payload.isLt
    rw [miss base xs k fit absent,fallback,if_pos (partial_domain base xs k fit absent)]
    rfl
  | some a =>
    have found := List.mem_of_find?_eq_some h
    obtain ⟨j,_,rfl⟩ := List.mem_map.mp found
    have eq : j = k := by simpa [hits] using List.find?_some h
    subst j
    rfl

#print axioms unique
#print axioms member
#print axioms miss
#print axioms partial_domain
#print axioms ordered
#print axioms routes_to
#print axioms dispatch
end Optimizer.Sir.Execution.Dispatch

namespace Optimizer.Sir.Execution.Dispatch
open Process
variable {u : FiniteUnit}

/-- The direct-switch path. Each key fits by construction. Selector
    width is also checked by the Rust SIR verifier. -/
structure Plan (u : FiniteUnit) where
  pc : Nat
  params : List Nat
  pre : Code u.code.width
  tail : Code u.code.width
  term : Terminator
  x : Nat
  narrow : 0 < u.code.width x ∧ Projected.Routes.direct (u.code.width x)
  input : IndexedStore.Selector u.code.width x
  bits : Nat
  base : Slot u.code.width bits
  outer : Row u.code.width x bits
  inner : List (Row u.code.width x bits)
  safe : Safe base (outer :: inner)
  found : u.code.blocks pc = some
    ⟨params,pre ++ ((input.inst :: code base (outer :: inner)) ++ tail),term⟩
  merge : Nat
  free : ∀ i ∈ u.keys, i < merge

namespace Plan
variable (p : Plan u)

def rows := p.outer :: p.inner
def args (i : Nat) := [i - (p.merge + 1)]

theorem edge (r : Slot u.code.width p.bits) :
    p.args (target p.merge r.reg) = [r.reg] := by simp [args,target]

def fan : Fan u where
  pc := p.pc
  params := p.params
  pre := p.pre
  expression := p.input.inst :: code p.base p.rows
  tail := p.tail
  term := p.term
  found := p.found
  -- Keep the intermediate definitions until SSA liveness is checked.
  decision := p.input.inst :: (code p.base p.inner ++ p.outer.cond.code)
  route := switch p.base p.rows p.merge
  merge := p.merge
  fresh := p.free
  later := by
    intro e m
    obtain ⟨r,rfl⟩ := routes_to _ _ _ m
    exact ⟨by simp [target];omega,rfl⟩
  outputs := [p.outer.dst.reg]
  args := p.args
  fit := by
    intro e m
    obtain ⟨r,rfl⟩ := routes_to _ _ _ m
    rw [show (⟨target p.merge r.reg,[]⟩ : Edge).target = _ from rfl,edge]
    simp only [List.map_cons,List.map_nil,p.outer.dst.fit,r.fit]

theorem routes : p.fan.Routes false := by
  intro s
  obtain ⟨t,start,clean⟩ := p.input.ready s u.code.signed
  obtain ⟨sep,safe⟩ := p.safe
  obtain ⟨v,run,key,step⟩ := last sep clean (evaluate safe u.code.signed t clean)
  let r := pick p.base (t.regs p.x).payload.toNat p.rows
  refine ⟨v,p.outer.dst.set v (r.read v),⟨target p.merge r.reg,[]⟩,?_,?_,?_,?_⟩
  · simp only [fan,body,start,run,List.nil_append]
  · simp only [fan,dispatch,key]
    rfl
  · simp only [fan,edge]
    exact p.outer.dst.send r v
  · simp only [fan,body,start,rows,code,body_append,run,step,List.nil_append]
    rfl

def apply (legal : SSA.Valid u) : Expansion.Edit false ⟨u,legal⟩ :=
  Expansion.commit p.fan legal p.routes
end Plan

abbrev Policy (α : Type) := α → ∀ u, Option (Plan u)

def action {α : Type} {four : Bool} (policy : Policy α) : Expansion.Action α four := fun a u =>
  match four with
  | true => Expansion.keep u
  | false =>
    match policy a u.val with
    | some p => p.apply u.property
    | none => Expansion.keep u

#print axioms Plan.edge
#print axioms Plan.routes
#print axioms Plan.apply
#print axioms action
end Optimizer.Sir.Execution.Dispatch

namespace Optimizer.Sir.Execution.Dispatch.Examples
open CaseSplit

private def w (r : Nat) := if r < 5 then 2 else if r < 8 then 1 else 33
private def base : Slot w 33 := ⟨8,rfl⟩
private def input : IndexedStore.Selector w 1 := .convert 0 rfl
private def a : Row w 1 33 :=
  ⟨.compare .logical false false 3 2 rfl (by decide) ⟨5,rfl⟩,⟨9,rfl⟩,⟨14,rfl⟩⟩
private def b : Row w 1 33 :=
  ⟨.compare .logical true true 0 3 rfl (by decide) ⟨6,rfl⟩,⟨10,rfl⟩,⟨13,rfl⟩⟩
private def c : Row w 1 33 :=
  ⟨.compare .caseEq false false 3 4 rfl (by decide) ⟨7,rfl⟩,⟨11,rfl⟩,⟨12,rfl⟩⟩
private def tail : Code w := [.runtimeEvent 7 [14]]
private def unit := straightLine [0,8,9,10,11] (input.inst :: code base [a,b,c] ++ tail)

theorem first_wins : table base [a,b,c] 1 = [(0,12),(3,11)] := by decide +kernel

private theorem separate : Safe base [a,b,c] := by
  refine ⟨⟨?_,?_,?_,?_,?_⟩,⟨?_,?_,?_,?_,?_⟩,⟨?_,?_,?_,?_,?_⟩,True.intro⟩
  all_goals simp [inputs,root,a,b,c,base,Decision.code,SSA.written,Dce.info,Dce.pureDef,Alu.binary]

private def plan : Plan unit where
  pc := 0
  params := [0,8,9,10,11]
  pre := []
  tail := tail
  term := .ret
  x := 1
  narrow := by decide
  input := input
  bits := 33
  base := base
  outer := a
  inner := [b,c]
  safe := separate
  found := rfl
  merge := 1
  free := by simp [unit,straightLine]

private theorem legal : SSA.Valid unit := SSA.check_iff.mp (by decide +kernel)

theorem direct_switch : (plan.apply legal).result.val.keys.length = 5 := by decide +kernel
theorem values : plan.fan.Routes false := plan.routes

#print axioms first_wins
#print axioms direct_switch
#print axioms values
end Optimizer.Sir.Execution.Dispatch.Examples
