import MirArithmeticSSA
import MirConstantStore
import MirSink

namespace Optimizer.Mir.Arithmetic
open MirDce Flow Uses
variable {E : Type} {p q : Program E} {g : Graph} {c : Control E} {s : Scope}
  {xs ys : List (Inst E)} {facts : Facts} {i j : Inst E} {e : E} {r : File}

/-- In-place rewrites may change the operands and actions of stores.
    Their values must agree when executed in the original scope. -/
structure Line (p : Program E) (facts : Facts) (i j : Inst E) : Prop where
  dst : destination j.op = destination i.op
  uses : ∀ s : Scope, Ready p s → (∀ x ∈ ordinary i.op, s x) → ∀ x ∈ ordinary j.op, s x
  same : ∀ s e snap r, Ready p s → (∀ x ∈ ordinary i.op, s x) → Have facts s r → Actual p s r →
    Have facts (add s i.op) (MirDce.step snap i.op (e,r)).2 →
    MirDce.step snap j.op (e,r) = MirDce.step snap i.op (e,r)

theorem Line.refl (p : Program E) (facts : Facts) (i : Inst E) : Line p facts i i :=
  ⟨rfl,fun _ _ h => h,fun _ _ _ _ _ _ _ _ _ => rfl⟩

theorem Line.scalar {f : Rule} (good : Rewrites p facts f) (i : Inst E) :
    Line p facts i (applyRule f i) := by
  refine ⟨changed_dst ..,?_, fun _ a snap r _ u now act _ => good.step i a snap r u now act⟩
  intro s ready args
  cases i with
  | «calc» d x =>
    simp only [applyRule, calc_args] at args ⊢
    exact good.inputs _ _ ready args
  | _ => exact args

inductive Lines (p : Program E) (facts : Facts) : List (Inst E) → List (Inst E) → Prop where
  | nil : Lines p facts [] []
  | cons {i j : Inst E} {xs ys : List (Inst E)} (pair : Line p facts i j) (tail : Lines p facts xs ys) :
    Lines p facts (i::xs) (j::ys)

theorem Lines.written (m : Lines p facts xs ys) :
    writes (ys.map Inst.op) = writes (xs.map Inst.op) := by
  induction m with
  | nil => rfl
  | cons pair _ ih =>
    simp only [writes,List.map_cons,List.filterMap_cons,pair.dst]
    unfold writes at ih
    rw [ih]

theorem Lines.defined (m : Lines p facts xs ys) (h : SSA g (source p))
    (deps : Ready p s) (mem : xs ⊆ p.flatten) (ok : Defined s (xs.map Inst.op)) :
    Defined s (ys.map Inst.op) := by
  induction m generalizing s with
  | nil => trivial
  | @cons i j xs ys pair _ ih =>
    have tail := ih (deps.extend h (mem List.mem_cons_self) ok.1)
      (fun _ m => mem (List.mem_cons_of_mem _ m)) ok.2
    have eq : add s j.op = add s i.op := by funext; simp only [add, pair.dst]
    exact ⟨pair.uses s deps ok.1, eq.symm ▸ tail⟩

theorem Lines.execute (m : Lines p facts xs ys) (h : SSA g (source p))
    (inv : Invariant g p facts) (deps : Ready p s)
    (nd : (writes (xs.map Inst.op)).Nodup) (fresh : ∀ d ∈ writes (xs.map Inst.op), ¬s d)
    (mem : xs ⊆ p.flatten) (ok : Defined s (xs.map Inst.op))
    (haveFacts : Have facts s r) (actual : Actual p s r) (a : E) (snap : File) :
    exec snap (ys.map Inst.op) (a,r) = exec snap (xs.map Inst.op) (a,r) := by
  induction m generalizing s r a with
  | nil => rfl
  | @cons i j xs ys pair _ ih =>
    obtain ⟨new,unique,later⟩ := fresh_cons nd fresh
    have used : Available facts (ordinary i.op) r := fun d m => haveFacts d (ok.1 d m)
    have post := advance (inv.inst i (mem List.mem_cons_self)) haveFacts used a snap
    simp only [List.map_cons, exec_cons,pair.same s a snap r deps ok.1 haveFacts actual post]
    exact ih (deps.extend h (mem List.mem_cons_self) ok.1) unique later
      (fun _ m => mem (List.mem_cons_of_mem _ m)) ok.2 post
      (actual.extend deps h (mem List.mem_cons_self) ok.1 new a snap) _

#print axioms Line.refl
#print axioms Line.scalar
#print axioms Lines.written
#print axioms Lines.defined
#print axioms Lines.execute
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Arithmetic
open MirDce Flow Uses
variable {E : Type} {p q : Program E} {g : Graph} {c : Control E} {s : Scope}
  {xs ys : List (Inst E)} {facts : Facts} {i j : Inst E} {e : E} {r : File}

structure Changes (p q : Program E) (facts : Facts) : Prop where
  size : q.length = p.length
  rows : ∀ b, Lines p facts (body p b) (body q b)

namespace Changes

theorem same (a : Changes p q facts) : SameWrites (source p) (source q) := by
  refine ⟨by simp [a.size],?_⟩
  intro b
  rw [block_eq,block_eq]
  exact (a.rows b).written

theorem ssa (a : Changes p q facts) (h : SSA g (source p)) : SSA g (source q) := by
  apply a.same.ssa h
  intro b
  rw [block_eq]
  exact (a.rows b).defined h (ready h b) global (by rw [← block_eq]; exact h.uses _)

theorem step (a : Changes p q facts) (h : SSA g (source p))
    (ctrl : Realizes g (source p) c) (ok : Invariant g p facts) (init : Good facts g p c (e,r)) :
    let z := exec r (block (source p) (c.pc e)) (e,r)
    exec r (block (source q) (c.pc e)) (e,r) = z ∧ Good facts g p c z := by
  have noop : Correct facts id := ⟨fun _ => List.Subset.refl _,fun _ _ _ => rfl⟩
  refine ⟨?_,(simulate h ctrl ok (noop.rewrites _) init).2⟩
  by_cases lt : c.pc e < (source p).length
  · rw [block_eq,block_eq]
    refine (a.rows _).execute h ok (ready h _) ?_ ?_ global ?_ (init lt).2.1 (init lt).2.2 _ _
    · rw [← block_eq]; exact h.distinct _
    · rw [← block_eq]; exact fun _ m => h.fresh m
    · rw [← block_eq]; exact h.uses _
  · rw [block,block,List.getElem?_eq_none (Nat.le_of_not_gt lt),
      List.getElem?_eq_none (show (source q).length ≤ c.pc e by rw [a.same.size]; omega)]

theorem trace_eq (a : Changes p q facts) (h : SSA g (source p))
    (ctrl : Realizes g (source p) c) (ok : Invariant g p facts)
    (entry : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  have init : Good facts g p c (e,r) := by
    intro _
    simp only [Control.legal, entry.2, entry.1]
    exact ⟨trivial, fun d m => ok.inputs d (m _ .first) _,
      fun d m _ defn => False.elim (h.inputs _ (defined_in defn) (m _ .first))⟩
  clear entry
  induction n generalizing e r with
  | zero => rfl
  | succ n ih =>
    obtain ⟨eq, next⟩ := a.step h ctrl ok init
    unfold block at eq
    simp only [trace, eq]
    exact congrArg (List.cons _) (ih _ next)

end Changes

#print axioms Changes.same
#print axioms Changes.ssa
#print axioms Changes.step
#print axioms Changes.trace_eq
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Named
open MirDce Sir.Trace
open Flow (Scope SSA SameWrites)
variable {E : Type} {p q : Graph E} {ins : Scope} {i d : Nat} {b : Block E}

/-- Body, use and dead definition edits can preserve this structure even
    if a phi is pruned or uses different virtual registers. -/
structure Shape (p q : Graph E) : Prop where
  names : labels q = labels p
  block : ∀ {i b}, lookup q i = some b → ∃ a, lookup p i = some a ∧
    b.exit.edges = a.exit.edges ∧ ∀ z ∈ b.phis,
      ∃ y ∈ a.phis, z.sources.map Prod.fst = y.sources.map Prod.fst

namespace Shape
variable (s : Shape p q)
include s

theorem edge : Edge q i d ↔ Edge p i d := by
  constructor
  · rintro ⟨b,hb,m⟩
    obtain ⟨a,ha,eq,_⟩ := s.block hb
    exact ⟨a,ha,eq ▸ m⟩
  · rintro ⟨a,ha,m⟩
    obtain ⟨b,hb⟩ := (exists_iff q i).mp (by rw [s.names]; exact (exists_iff _ _).mpr ⟨_,ha⟩)
    obtain ⟨x,hx,eq,_⟩ := s.block hb
    cases hx.symm.trans ha
    exact ⟨b,hb,eq.symm ▸ m⟩

theorem first : entry q = entry p := by simp only [entry,s.names]

theorem reach (v : Reach p i) : Reach q i := by
  induction v with
  | start m => exact .start (s.first.trans m)
  | step _ m ih => exact .step ih (s.edge.mpr m)

theorem valid (h : Valid p) : Valid q where
  unique := s.names.symm ▸ h.unique
  init := by
    intro i e
    obtain ⟨none,nil⟩ := h.init i (s.first.symm.trans e)
    refine ⟨fun j m => none j (s.edge.mp m), ?_⟩
    intro b hb
    obtain ⟨a,ha,_,sub⟩ := s.block hb
    apply List.eq_nil_iff_forall_not_mem.mpr
    intro z m
    obtain ⟨_,mem,_⟩ := sub _ m
    rw [nil _ ha] at mem
    contradiction
  reachable := fun i m => s.reach (h.reachable i (s.names ▸ m))
  closed := fun m => s.names.symm ▸ h.closed (s.edge.mp m)
  sources := by
    intro d b hb z m
    obtain ⟨a,ha,_,sub⟩ := s.block hb
    obtain ⟨y,my,eq⟩ := sub z m
    simp only [eq,s.edge]
    exact h.sources ha _ my

theorem cfg_eq (ins : Scope) : cfg q ins = cfg p ins := by
  simp only [cfg,index,s.names,s.edge]

theorem all_inputs (same : ∀ e r n,
    trace (pc (labels p)) (program q) n (start p e r) =
    trace (pc (labels p)) (program p) n (start p e r)) (e : E) (r : File) :
    observe (run q) (start q e r) = observe (run p) (start p e r) := by
  have startEq : start q e r = start p e r := by simp [start,s.first]
  rw [startEq,run,run,s.names]
  exact lift_trace_from rfl (same e r)
end Shape

#print axioms Shape.edge
#print axioms Shape.valid
#print axioms Shape.cfg_eq
#print axioms Shape.all_inputs
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce Sir.Trace
open Flow (Scope SSA SameWrites)
variable {E : Type} {p q : Graph E} {ins : Scope} {i d : Nat} {b : Block E}

def Ordinary : Op E → Prop
  | .defn _ entry .. => entry = false
  | .effect d .. => d = none

structure Bodies (p q : Graph E) : Prop where
  names : labels q = labels p
  rows : ∀ {i b}, lookup q i = some b → ∃ a, lookup p i = some a ∧
    b.exit.edges = a.exit.edges ∧ b.phis = a.phis
  ordinary : Body p → Body q

namespace Bodies
variable (m : Bodies p q)
include m

theorem shape : Shape p q := by
  refine ⟨m.names,?_⟩
  intro i b hb
  obtain ⟨a,ha,x,y⟩ := m.rows hb
  exact ⟨a,ha,x,fun z mem => ⟨z, y ▸ mem,rfl⟩⟩

theorem legal (ok : Legal p ins) (same : SameWrites (program p) (program q))
    (ssa : SSA (cfg p ins) (program q)) : Legal q ins := by
  have eq := m.shape.cfg_eq ins
  refine ⟨m.shape.valid ok.toValid, eq.symm ▸ ssa, ?_,m.ordinary ok.ordinary⟩
  intro d b hb z mz i r mem
  obtain ⟨a,ha,_,samePhis⟩ := m.rows hb
  have use := ok.phi ha z (samePhis ▸ mz) i r mem
  simp only [afterAt, Flow.outgoing, eq, index, m.names,same.incoming_eq,same.exit_eq]
  exact use
end Bodies

namespace Typed

structure Rewrite (p q : Input E) (facts : Flow.Facts) : Prop where
  bodies : Bodies (graph p) (graph q)
  lines : Arithmetic.Changes (lower p) (lower q) facts

variable {p q : Input E} {facts : Flow.Facts}

def Equivalent (p q : Input E) := ∀ e r,
  observe (run (graph q)) (start (graph q) e r) = observe (run (graph p)) (start (graph p) e r)

theorem Rewrite.sound (a : Rewrite p q facts) (h : Legal (graph p) ins)
    (inv : Arithmetic.Invariant (cfg (graph p) ins) (lower p) facts) :
    Legal (graph q) ins ∧ Equivalent p q := by
  have ready := valid h
  constructor
  · apply a.bodies.legal h
    · rw [← lower_eq,← lower_eq]; exact a.lines.same
    · rw [← lower_eq]; exact a.lines.ssa ready.ssa
  · apply a.bodies.shape.all_inputs
    intro e r n
    rw [← lower_eq,← lower_eq]
    exact a.lines.trace_eq ready.ssa ready.ctrl.realizes inv (start_entry _ _ e r) r n

end Typed

#print axioms Bodies.shape
#print axioms Bodies.legal
#print axioms Typed.Rewrite.sound
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named.Typed
open MirDce Sir.Trace
open Flow (Scope Facts)
variable {E A : Type} {p q : Input E} {ins : Scope} {facts : Facts}

def OrdinaryBody (b : TypedBlock E) := ∀ i ∈ b.body, Ordinary i.op

theorem ordinary_iff : Body (graph p) ↔ ∀ b ∈ p, OrdinaryBody b := by
  constructor
  · intro ok b m i hi
    have use := ok (erase b) (List.mem_map.mpr ⟨b,m,rfl⟩) i.op (List.mem_map.mpr ⟨i,hi,rfl⟩)
    generalize i.op = op at use ⊢
    cases op <;> exact use
  · intro good b m i hi
    obtain ⟨v,mv,rfl⟩ := List.mem_map.mp m
    obtain ⟨a,ma,rfl⟩ := List.mem_map.mp hi
    have use := good v mv a ma
    generalize a.op = op at use ⊢
    cases op <;> exact use

structure Rows (p : Input E) (facts : Facts) (a b : TypedBlock E) : Prop where
  id : b.id = a.id
  exit : b.exit.edges = a.exit.edges
  phis : b.phis = a.phis
  ordinary : OrdinaryBody a → OrdinaryBody b
  lines : Arithmetic.Lines (lower p) facts (code a) (code b)

theorem mapped (xs : List A) (a b : A → TypedBlock E)
    (ok : ∀ x ∈ xs, Rows (xs.map a) facts (a x) (b x)) :
    Rewrite (xs.map a) (xs.map b) facts := by
  have ids : (xs.map b).map TypedBlock.id = (xs.map a).map TypedBlock.id := by
    rw [List.map_map,List.map_map]
    exact List.map_congr_left fun x m => (ok x m).id
  have names : labels (graph (xs.map b)) = labels (graph (xs.map a)) := by
    simpa [labels,graph,erase,List.map_map,Function.comp_def] using ids
  refine ⟨⟨names,?_,?_⟩,by simp [lower],?_⟩
  · intro i y hy
    rw [← slot,names] at hy
    rw [graph,List.getElem?_map,List.getElem?_map] at hy
    obtain ⟨z,hz,rfl⟩ := Option.map_eq_some_iff.mp hy
    obtain ⟨x,hx,rfl⟩ := Option.map_eq_some_iff.mp hz
    have info := ok x (List.mem_of_getElem? hx)
    refine ⟨erase (a x),?_,info.exit,info.phis⟩
    unfold graph at hx
    rw [← slot,graph,List.getElem?_map,List.getElem?_map,hx]
    rfl
  · rw [ordinary_iff,ordinary_iff]
    intro h y m
    obtain ⟨x,hx,rfl⟩ := List.mem_map.mp m
    exact (ok x hx).ordinary (h _ (List.mem_map.mpr ⟨x,hx,rfl⟩))
  · intro i
    simp only [Arithmetic.body,lower,List.getElem?_map]
    cases h : xs[i]? with
    | none => exact .nil
    | some x => exact (ok x (List.mem_of_getElem? h)).lines

#print axioms ordinary_iff
#print axioms mapped
end Optimizer.Mir.Named.Typed

namespace Optimizer.Mir.Named.Typed
open MirDce Sir.Trace
open Flow (Scope Facts)
variable {E A : Type} {p q : Input E} {ins : Scope} {facts : Facts}

variable {I : Type}

theorem around (p : Input E) (f : Facts) (phis : List Phi)
    (t : Exit E) (i : Nat) {xs ys : List (Arithmetic.Inst E)}
    (ok : Arithmetic.Lines (lower p) f (xs.map raise) (ys.map raise)) :
    Arithmetic.Lines (lower p) f (code ⟨i,phis,xs,t⟩) (code ⟨i,phis,ys,t⟩) := by
  unfold code
  induction phis with
  | nil =>
    simp only [List.map_nil,List.nil_append]
    generalize xs.map raise = left, ys.map raise = right at ok ⊢
    induction ok with
    | nil => exact .cons (.refl ..) .nil
    | cons pair _ ih => exact .cons pair ih
  | cons _ _ ih => exact .cons (.refl ..) ih

structure Local (p : Input E) (f : Facts) (i j : Arithmetic.Inst E) : Prop where
  valid : Ordinary i.op → Ordinary j.op
  line : Arithmetic.Line (lower p) f (raise i) (raise j)

theorem Local.refl (p : Input E) (f : Facts) (i : Arithmetic.Inst E) : Local p f i i :=
  ⟨id, .refl ..⟩

theorem rows (i : Nat) (phis : List Phi) (t : Exit E) (xs : List I) (before after : I → Arithmetic.Inst E)
    (ok : ∀ x ∈ xs, Local p facts (before x) (after x)) :
    Rows p facts ⟨i,phis,xs.map before,t⟩ ⟨i,phis,xs.map after,t⟩ := by
  refine ⟨rfl,rfl,rfl,?_,around _ _ _ _ _ ?_⟩
  · intro earlier inst mem
    obtain ⟨x,hx,rfl⟩ := List.mem_map.mp mem
    exact (ok x hx).valid (earlier _ (List.mem_map.mpr ⟨x,hx,rfl⟩))
  · induction xs with
    | nil => exact .nil
    | cons x xs ih =>
      exact .cons (ok x List.mem_cons_self).line (ih fun _ m => ok _ (List.mem_cons_of_mem _ m))

theorem scalar (rule : Arithmetic.Rule) (h : Arithmetic.Rewrites (lower p) facts rule)
    (i : Arithmetic.Inst E) : Local p facts i (Arithmetic.applyRule rule i) := by
  cases i with
  | «calc» d x =>
    have good (y : Arithmetic.Expr) : Ordinary (Arithmetic.Inst.op (E := E) (.calc d y)) := by
      cases y <;> rfl
    exact ⟨fun _ => good _, Arithmetic.Line.scalar h (.calc d x)⟩
  | _ => exact .refl ..

#print axioms around
#print axioms Local.refl
#print axioms rows
#print axioms scalar
end Optimizer.Mir.Named.Typed

namespace Optimizer.Mir.Named.Typed
open MirDce Sir.Trace
open Flow (Scope Facts)
variable {E A : Type} {p q : Input E} {ins : Scope} {facts : Facts}

def editBlock (f : Arithmetic.Rule) (b : TypedBlock E) :=
  { b with body := b.body.map (Arithmetic.applyRule f) }

def edit (f : Arithmetic.Rule) (p : Input E) := p.map (editBlock f)

theorem edit_rewrite {f : Arithmetic.Rule} (h : Arithmetic.Rewrites (lower p) facts f) :
    Rewrite p (edit f p) facts := by
  have m := mapped (facts := facts) p id (editBlock f)
  rw [List.map_id] at m
  apply m
  intro b _
  have r := rows b.id b.phis b.exit b.body id (Arithmetic.applyRule f)
    (fun x _ => scalar f h x)
  rw [List.map_id] at r
  exact r

def phase (p : Input E) (pass : Arithmetic.Scalar .x86) :=
  edit (Arithmetic.rule (lower p) pass) p

theorem phase_ok (ok : Legal (graph p) ins) (pass : Arithmetic.Scalar .x86) :
    Legal (graph (phase p pass)) ins ∧ Equivalent p (phase p pass) := by
  obtain ⟨_,facts,change⟩ := Arithmetic.justified (valid ok).ssa pass
  exact (edit_rewrite change).sound ok facts

theorem Equivalent.refl (p : Input E) : Equivalent p p := fun _ _ => rfl

theorem Equivalent.trans {z : Input E} (a : Equivalent p q) (b : Equivalent q z) :
    Equivalent p z := fun e r => (b e r).trans (a e r)

theorem phases (ok : Legal (graph p) ins) (steps : List (Arithmetic.Scalar .x86)) :
    let q := steps.foldl phase p
    Legal (graph q) ins ∧ Equivalent p q := by
  induction steps generalizing p with
  | nil => exact ⟨ok,.refl _⟩
  | cons step steps ih =>
    obtain ⟨ready,first⟩ := phase_ok ok step
    obtain ⟨legal,later⟩ := ih ready
    exact ⟨legal,first.trans later⟩

#print axioms edit_rewrite
#print axioms phase_ok
#print axioms Equivalent.trans
#print axioms phases
end Optimizer.Mir.Named.Typed

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

/-- Only LoadIndexed has a scale field. The base of a non-pointer
    instruction is included in the read or write action. The function
    window can redirect state accesses, never a pointer access. -/
structure Address where
  ptr : Option Reg
  offset : Int
  index : Option Reg
  scale : Nat
  frame : X86.Placement
  deriving DecidableEq

namespace Address
variable {a b : Address} {kind : IndexedOp}

def multiplier (a : Address) (k : IndexedOp) := if k = .loadIndexed then a.scale else 1

def args (a : Address) := a.ptr.toList ++ a.index.toList

def placement (a : Address) : X86.Placement := if a.ptr.isSome then none else a.frame

def raw (a : Address) (k : IndexedOp) (r : File) : Word :=
  (a.ptr.map r).getD 0 + BitVec.ofInt 64 a.offset +
    (a.index.map r).getD 0 * BitVec.ofNat 64 (a.multiplier k)

def value (a : Address) (k : IndexedOp) (r : File) : Word :=
  X86.Placement.resolve a.placement a.offset (a.raw k r)

def unpack (a : Address) (k : IndexedOp) (xs : List Word) : Word × List Word :=
  let (base,ys) := if a.ptr.isSome then (xs.headD 0, xs.tail) else (0,xs)
  let (index,zs) := if a.index.isSome then (ys.headD 0, ys.tail) else (0,ys)
  let sum := base + BitVec.ofInt 64 a.offset + index * BitVec.ofNat 64 (a.multiplier k)
  (X86.Placement.resolve a.placement a.offset sum, zs)

theorem unpacked (a : Address) (k : IndexedOp) (r : File) (xs : List Reg) :
    a.unpack k ((a.args ++ xs).map r) = (a.value k r, xs.map r) := by
  obtain ⟨ptr,off,index,sz,frame⟩ := a
  cases ptr <;> cases index <;> rfl

def direct (a : Address) (off : Int) := { a with offset := off, index := none }

theorem adjusted (idx : a.index = some x) (hit : xOffset kind a.offset a.scale (f x) = some off)
    (keep : X86.Placement.keep a.placement a.offset off) :
    signedOffset off ∧ (a.direct off).value kind f = a.value kind f := by
  obtain ⟨k,fit,valid⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨guard,rfl⟩ := Option.ite_none_right_eq_some.mp valid |>.imp_right Option.some.inj
  ·
    refine ⟨guard.2,?_⟩
    have eq : (if kind = .loadIndexed then (a.scale : Int) else 1) = (a.multiplier kind : Int) := by
      simp [multiplier]; split <;> rfl
    refine (congrFun (X86.Placement.stable _ _ _ keep) ((a.direct _).raw kind f)).trans ?_
    apply congrArg (X86.Placement.resolve a.placement a.offset)
    rw [x_adjusted,eq]
    simp only [direct,raw,idx,Option.map_none,Option.map_some,Option.getD_none,Option.getD_some,
      BitVec.ofInt_add,BitVec.ofInt_mul,BitVec.ofInt_natCast,
      BitVec.add_assoc]
    rw [← Arithmetic.XImmediate.short fit]
    simp [BitVec.signExtend]


end Address

#print axioms Address.unpacked
#print axioms Address.adjusted
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Address
variable {a b : Address} {k : IndexedOp}

def attempt (u : Table) (a : Address) (k : IndexedOp) (d : Reg) :=
  if a.index = some d then
    (u d).bind fun v => (xOffset k a.offset a.scale v).bind fun off =>
      if X86.Placement.keep a.placement a.offset off then some (a.direct off) else none
  else none

def choose (u : Table) (a : Address) (k : IndexedOp) : List Reg → Address
  | [] => a
  | d::ds => (attempt u a k d).getD (choose u a k ds)

theorem picked (u : Table) (a : Address) (k : IndexedOp) (xs : List Reg) :
    a.choose u k xs = a ∨ ∃ x, a.index = some x ∧ ∃ v, u x = some v ∧
      ∃ off, xOffset k a.offset a.scale v = some off ∧ X86.Placement.keep a.placement a.offset off ∧
        a.choose u k xs = a.direct off := by
  induction xs with
  | nil => exact .inl rfl
  | cons d xs ih =>
    rw [choose]
    cases h : attempt u a k d with
    | none => exact ih
    | some z =>
      simp only [attempt,Option.ite_none_right_eq_some,Option.bind_eq_some_iff,
        Option.some.injEq] at h
      obtain ⟨idx,v,hv,off,hoff,keep,rfl⟩ := h
      exact .inr ⟨d,idx,v,hv,off,hoff,keep,rfl⟩

theorem fewer (u : Table) (a : Address) (k : IndexedOp) (xs : List Reg) :
    (a.choose u k xs).args ⊆ a.args := by
  rcases picked u a k xs with eq | ⟨_,_,_,_,_,_,_,eq⟩
  · rw [eq]; exact List.Subset.refl _
  · simp [args,eq,direct]

theorem equal (u : Table) (a : Address) (k : IndexedOp) (xs : List Reg)
    (haveFacts : Arithmetic.Available (facts u) a.args f) :
    (a.choose u k xs).value k f = a.value k f := by
  rcases picked u a k xs with eq | ⟨x,idx,v,hv,off,ok,keep,eq⟩
  · rw [eq]
  · have hit := haveFacts x (by simp [args,idx]) v hv
    subst v
    rw [eq]
    exact (adjusted idx ok keep).2
end Address

#print axioms Address.picked
#print axioms Address.fewer
#print axioms Address.equal
end Optimizer.Mir.Native
