import SirBypass
import SirExpressions
import SirGvn
import SirSSAPipeline

namespace Optimizer.Sir.Execution.Typed
open SV Plane Alu Sccp
variable {u v w : Nat} {x : Word u} {y : Word v}

theorem trim_clear (n : Nat) (h : Clear x) : Clear (trim n x) := by
  unfold Clear at *
  simp [trim, h]

theorem Unary.clear (op : Unary) (n : Nat) (sg : Bool) (h : Clear x) :
    Clear (op.apply n sg x) := by
  unfold Clear at h
  cases op with
  | ident => exact Plane.cast h sg
  | twoState => rfl
  | logicNot =>
    simp [Unary.apply, Clear, Alu.logicNot, h]
    split <;> rfl
  | minus => exact trim_clear _ (by simp [Clear,negateWord,h])
  | bitNot => exact trim_clear _ h
  | redAnd =>
    apply trim_clear
    simp [Clear, andReduction, h]
    split <;> rfl
  | redOr =>
    apply trim_clear
    simp [Clear, Logic.reduction, h]
    split <;> rfl
  | redXor => exact trim_clear _ (by simp [Clear, xorReduction,h])

theorem shift_clear (op : Shift) (sg : Bool) (hx : Clear x) (hy : Clear y) :
    Clear (shifted op sg w x y) := by
  unfold Clear at hx hy
  apply trim_clear
  simp [Clear, shiftWord, hy]
  cases op <;> simp [byCount, trim,hx,BitVec.signExtend,BitVec.sshiftRight]
  split <;> simp

theorem logical_clear (isOr : Bool) (hx : Clear x) (hy : Clear y) :
    Clear (Sir.Logic.eval isOr x y) := by
  unfold Clear at *
  rw [Sir.Logic.interp]
  cases isOr <;> simp [logical, hx,hy] <;> split <;> first | rfl | (split <;> first | rfl | grind)

theorem comparison_clear (op : Equality) (neg : Bool) (x : Word u) (y : Word v)
    (h : op = .caseEq ∨ Clear x ∧ (op = .wildcard ∨ Clear y)) :
    Clear (equality op neg x y) := by
  have zero : SV.ambiguous op (trim (max u v) x) (trim (max u v) y) = 0 := by
    rcases h with rfl | ⟨hx,rfl | hy⟩
    · rfl
    · unfold Clear at hx; simp [ambiguous, trim, hx]
    · unfold Clear at hx hy; cases op <;> simp [ambiguous, trim, hx,hy]
  simp only [Clear, equality, eqWord, zero, ne_eq, not_true_eq_false, ↓reduceIte]
  split <;> cases neg <;> rfl

theorem div_clear (four sg rem : Bool) (hx : Clear x) (hy : Clear y)
    (nz : four → y.payload ≠ 0) : Clear (divWord four sg rem w x y) := by
  unfold Clear at *
  rw [divWord, if_pos ⟨hx,hy⟩]
  cases four with
  | true => rw [if_neg (nz rfl)]
  | false => split <;> rfl

theorem concat_clear (a : Value) (xs : List Value) (h : Clear a.word)
    (rest : ∀ x ∈ xs, Clear x.word) : Clear (xs.foldl Coalesce.cat a).word := by
  induction xs generalizing a with
  | nil => exact h
  | cons v xs ih =>
    have g := rest v List.mem_cons_self
    apply ih _ _ (fun x m => rest _ (List.mem_cons_of_mem _ m))
    unfold Clear at *
    simp [Coalesce.cat,h,g]

#print axioms trim_clear
#print axioms Unary.clear
#print axioms shift_clear
#print axioms logical_clear
#print axioms comparison_clear
#print axioms div_clear
#print axioms concat_clear
end Optimizer.Sir.Execution.Typed

namespace Optimizer.Sir.Execution.Typed
open Plane Projected Sccp Alu

theorem clear_numeric {u v n : Nat} {x : Word u} {y : Word v} (op : Numeric) (sg : Bool)
    (hx : Clear x) (hy : Clear y) : Clear (eval op sg n x y) := by
  rw [narrow op sg n hx hy]; rfl

def allClear {w : Nat → Nat} (s : Frame w) : Plane.Need → Prop
  | none => False
  | some rs => ∀ r ∈ rs, Clear (s.regs r)

theorem clear_binary {w : Nat → Nat} {d x y : Nat} (m : Mode) (op : IntegerOp) (s : Frame w)
    (nonzero : Nat → Bool) (guarded : Bool)
    (nz : nonzero y || guarded → m.four → (s.regs y).payload ≠ 0)
    (args : allClear s (planeNeed op.val x y nonzero guarded)) :
    Clear ((binaryRule w m d x y op.val op.property).apply (s.regs x) (s.regs y)) := by
  rw [plane_need] at args
  obtain ⟨op,valid⟩ := op
  cases op with
  | Float => contradiction
  | EqCase | NeCase =>
    simp only [binaryRule, Sccp.compare]
    exact trim_clear _ (comparison_clear _ _ _ _ (.inl rfl))
  | EqWildcard | NeWildcard =>
    simp only [binaryRule, Sccp.compare]
    exact trim_clear _ (comparison_clear _ _ _ _ (.inr ⟨args x List.mem_cons_self,.inl rfl⟩))
  | DivU | DivS | RemU | RemS =>
    change allClear s (if nonzero y || guarded then some [x,y] else none) at args
    split at args
    · rename_i ok
      simp only [binaryRule, ordinary]
      exact div_clear _ _ _ (args x (by simp)) (args y (by simp)) (nz ok)
    · contradiction
  | _ =>
    change ∀ r ∈ [x,y], Clear (s.regs r) at args
    have hx := args x (by simp)
    have hy := args y (by simp)
    simp only [binaryRule, numeric, Sccp.compare, shift, Sccp.logic, ordinary]
    first
    | exact clear_numeric _ _ hx hy
    | exact shift_clear _ _ hx hy
    | exact trim_clear _ (comparison_clear _ _ _ _ (.inr ⟨hx,.inr hy⟩))
    | exact trim_clear _ (logical_clear _ hx hy)
    | exact trim_clear _ (SV.clear_relation _ _ _ _ hx hy)

#print axioms clear_numeric
#print axioms clear_binary
end Optimizer.Sir.Execution.Typed

namespace Optimizer.Sir.Execution.Typed
open Plane Dce SSA Sccp Projected
variable {w : Nat → Nat} {m : Mode} {d : Nat} {s : Frame w}

/-- A layout with no assumptions about object storage, guard analyses
    or nonzero literals. In four-state mode, division needs separate
    evidence that the divisor cannot be zero. -/
def Expr.need (four : Bool) (w : Nat → Nat) (d : Nat) : Expr → Need
  | .imm p k => if !four || planeSeed (Expr.word (w d) p k) then some [] else none
  | .unary .twoState _ => some []
  | .binary op x y => planeNeed op.val x y (fun _ => false) (!four && twoStateDivision)
  | e => some e.uses

theorem Expr.clear (e : Expr) (ok : allClear s (need m.four w d e)) :
    Clear (e.eval m d s) := by
  cases e with
  | imm p k =>
    rw [need, plane_seed] at ok
    split at ok
    · rename_i h
      cases state : m.four with
      | false => simp [eval, effective, Clear, state]
      | true =>
        simp [state] at h
        simp [eval, effective, Clear, state, h]
    · contradiction
  | unary op x =>
    cases op with
    | twoState => rfl
    | _ => exact Unary.clear _ _ _ (ok x List.mem_cons_self)
  | binary op x y =>
    rw [need, two_state_division, Bool.and_true] at ok
    exact clear_binary m op s (fun _ => false) (!m.four) (by cases m.four <;> simp) ok
  | mux c x y =>
    change ∀ v ∈ [c,x,y], Clear (s.regs v) at ok
    exact mux_clear (ok _ (by simp)) (trim_clear _ (ok x (by simp))) (trim_clear _ (ok y (by simp)))
  | concat xs =>
    apply trim_clear (x := (Coalesce.concat (operands s xs)).word)
    apply concat_clear _ _ (by rfl)
    intro x mem
    obtain ⟨r,hr,rfl⟩ := List.mem_map.mp mem
    exact ok r hr
  | slice x k =>
    have h := ok x List.mem_cons_self
    unfold Clear at h
    simp [eval, Clear, cut,h]

def Line.need (m : Mode) : Line w → Need
  | .expr d e _ => e.need m.four w d
  | .other (.load r ..) =>
    if !m.four && twoStateLoad (w r) false then some [] else none
  | .other i => needs m.four i

theorem Line.other_need (m : Mode) (i : Instruction w) :
    Line.need m (.other i) = needs m.four i := by
  cases i <;> simp [Line.need, needs, two_state_load]

theorem Expr.need_uses {four : Bool} (e : Expr) {xs : List Nat} (h : e.need four w d = some xs) :
    xs ⊆ e.uses := by
  cases e with
  | imm =>
    rw [need] at h
    split at h
    · cases h; exact List.nil_subset _
    · contradiction
  | unary op x => cases op <;> simp [need,uses] at h <;> subst xs <;> simp [uses]
  | binary op x y =>
    rw [need, two_state_division, Bool.and_true, plane_need] at h
    obtain ⟨op,v⟩ := op
    cases four <;> cases op <;> simp at h <;> subst xs <;> simp [uses]
  | _ => simp [need] at h; exact h ▸ List.Subset.refl _

theorem Line.feeds (i : Line w) (dst : i.dst m = some d) :
    Plane.feeds m.signed m.four (i.inst m) d (i.need m) := by
  cases i with
  | other inst =>
    simp only [Line.dst, other_inst] at dst
    rw [other_inst, other_need]
    exact basic _ _ dst
  | expr x e fit =>
    rw [expr_dst] at dst
    have eq := Option.some.inj dst
    subst d
    intro mark s args good
    change supported mark (e.need m.four w x) at good
    have ok : allClear s (e.need m.four w x) := by
      cases h : e.need m.four w x with
      | none => rw [h] at good; contradiction
      | some xs =>
        rw [h] at good
        intro r mem
        exact args r (by
          change r ∈ required (e.row _ m x fit).src
          rw [e.operands_eq]
          exact Expr.need_uses e h mem)
          (List.all_eq_true.mp good r mem)
    change Clear ((execute _ _ (e.row _ m x fit).src s).2.1.regs x)
    rw [e.execute_eq]
    simp only [write, ↓reduceDIte]
    exact e.clear ok

namespace Layout
variable {u : FiniteUnit} {four : Bool} (l : Layout u four)

def encoding : Encoding u four where
  rules := l.all.filterMap fun line => (line.dst l.config).map fun d => (d, line.need l.config)
  cover := by
    intro i m d dst
    rw [← l.erase] at m
    obtain ⟨line,mem,rfl⟩ := List.mem_map.mp m
    change line.dst l.config = some d at dst
    exact ⟨_, List.mem_filterMap.mpr ⟨_,mem,by simp [dst]⟩, line.feeds dst⟩

/-- The two-state shortcut may mark every definition only when the
    caller supplies no values and every instruction with a result has
    a mask rule that accepts clear inputs. In particular a wide load
    or an opaque call cannot justify this shortcut. -/
def eligible : Line u.code.width → Bool
  | .other (.load r ..) => !wideLoad (u.code.width r)
  | line => (line.dst l.config).isNone || supported (fun _ => true) (line.need l.config)

def fast : Bool :=
  skipMaskAnalysis four (params u u.code.entry).isEmpty (!(l.all.all l.eligible))

theorem conditions (ok : l.fast) :
    four = false ∧ params u u.code.entry = [] ∧ ∀ i ∈ l.all, l.eligible i := by
  simpa [fast, skip_mask_analysis, and_assoc] using ok

theorem allowed (ok : l.fast) {i} (hit : i ∈ l.all) {r} (dst : i.dst l.config = some r) :
    supported (fun _ => true) (i.need l.config) := by
  have accept := (l.conditions ok).2.2 i hit
  have state : l.config.four = false := (l.conditions ok).1
  unfold eligible at accept
  split at accept
  · simp [wide_load] at accept
    simp [Line.need, two_state_load, state, supported, accept]
  · simpa [dst] using accept

theorem fast_empty (ok : l.fast) : params u u.code.entry = [] := by
  exact (l.conditions ok).2.1

def allMarked (ok : l.fast) : Certificate u four where
  mark := fun _ => true
  caller := by simp [l.fast_empty ok]
  row := by
    intro i m d dst _ s args
    rw [← l.erase] at m
    obtain ⟨line,mem,rfl⟩ := List.mem_map.mp m
    change line.dst l.config = some d at dst
    apply line.feeds dst (fun _ => true) s args
    exact l.allowed ok mem dst
  arg := by intros; rfl

def maskFacts : Certificate u four :=
  if ok : l.fast then l.allMarked ok else Plane.infer l.encoding

theorem entry_unmarked (r : Nat) (input : r ∈ params u u.code.entry) :
    l.maskFacts.mark r = false := Bool.eq_false_iff.mpr (l.maskFacts.caller r input)

theorem wide_refuses {d : Nat} {a} {k} (hit : Line.other (.load d a k) ∈ l.all)
    (wide : 64 < u.code.width d) : l.fast = false := by
  apply Bool.eq_false_iff.mpr
  intro ok
  have rule := (l.conditions ok).2.2 _ hit
  simp [eligible, wide_load, wide] at rule

def sccp := l.specialize l.maskFacts

#print axioms Line.other_need
#print axioms conditions
#print axioms allowed
#print axioms fast_empty
#print axioms allMarked
#print axioms maskFacts
#print axioms entry_unmarked
#print axioms wide_refuses

#print axioms Expr.clear
#print axioms Line.feeds
#print axioms encoding
#print axioms sccp
end Layout
end Optimizer.Sir.Execution.Typed

/- A compiler client supplies syntax, register types, and a finite CFG.
   The layouts and two-state analysis are computed once from this input. -/
namespace Optimizer.Sir.Execution.Typed

structure Node (w : Nat → Nat) where
  params : List Nat
  lines : List (Line w)
  term : Terminator

def Node.block {w : Nat → Nat} (m : Sccp.Mode) (b : Node w) : Block w :=
  ⟨b.params, b.lines.map (Line.inst m), b.term⟩

structure Source where
  width : Nat → Nat
  sign : Nat → Bool
  bit : Nat → Bool
  entry : Nat
  nodes : Nat → Option (Node width)
  keys : List Nat
  complete : ∀ pc b, nodes pc = some b → pc ∈ keys
  cfg : validCFG ⟨width, sign, entry,
    fun pc => (nodes pc).map (Node.block ⟨false,sign,bit,fun _ => false⟩)⟩

namespace Source
variable (p : Source)

def unit (four : Bool) : FiniteUnit where
  code := ⟨p.width,p.sign,p.entry, fun pc =>
    (p.nodes pc).map (Node.block ⟨four,p.sign,p.bit,fun _ => false⟩)⟩
  keys := p.keys
  covers := by
    intro i b hb
    obtain ⟨_, ho, _⟩ := Option.map_eq_some_iff.mp hb
    exact p.complete _ _ ho
  valid := by
    have same : layout ⟨p.width,p.sign,p.entry, fun pc =>
        (p.nodes pc).map (Node.block ⟨four,p.sign,p.bit,fun _ => false⟩)⟩ =
        layout ⟨p.width,p.sign,p.entry, fun pc =>
        (p.nodes pc).map (Node.block ⟨false,p.sign,p.bit,fun _ => false⟩)⟩ := by
      funext pc
      simp only [layout, Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact p.cfg

def indexed (four : Bool) : Layout (p.unit four) four where
  bit := p.bit
  lines := fun pc => ((p.nodes pc).map Node.lines).getD []
  source := by
    intro pc b hb
    obtain ⟨node,found,rfl⟩ := Option.map_eq_some_iff.mp hb
    rw [found]
    rfl

def constants (four : Bool) := (p.indexed four).sccp.optimize Sccp.fifo

def common (four : Bool) (h : SSA.Valid (p.unit four)) :=
  (p.indexed four).gvn (p.indexed four).sccp.cert.mark h

theorem const_sound (four : Bool) (h : SSA.Valid (p.unit four)) :
    Related (lower four (p.unit four).code) (lower four (p.constants four).code) :=
  (p.indexed four).sccp.sound _ h

theorem gvn_sound (four : Bool) (h : SSA.Valid (p.unit four)) :
    Related (lower four (p.unit four).code) (lower four (p.common four h).code) :=
  (p.indexed four).sound _ h

variable {α V : Type} (four : Bool) (view : Memory → V) (roots : Roots α)
    (units : α → Source) (valid : ∀ i, SSA.Valid ((units i).unit four))

include valid in
theorem constants_all_inputs :
    Equivalent four view (roots.map fun i => ((units i).unit four).code)
      (roots.map fun i => ((units i).constants four).code) :=
  equivalent_of_units roots _ _ _ _ fun i => (units i).const_sound four (valid i)

theorem gvn_all_inputs :
    Equivalent four view (roots.map fun i => ((units i).unit four).code)
      (roots.map fun i => ((units i).common four (valid i)).code) :=
  equivalent_of_units roots _ _ _ _ fun i => (units i).gvn_sound four (valid i)

#print axioms indexed
#print axioms const_sound
#print axioms gvn_sound
#print axioms constants_all_inputs
#print axioms gvn_all_inputs
end Source
end Optimizer.Sir.Execution.Typed

namespace Optimizer.Sir.Execution.SSA
open Dce
variable {w : Nat → Nat} {a : SSA.Set} {xs ys : Code w} {k : Terminator}

theorem Scoped.parts (h : Scoped k (xs ++ ys) a) :
    Scoped .ret xs a ∧ Scoped k ys (after a xs) := by
  constructor
  · have before : defined .ret xs a := by
      induction xs generalizing a with
      | nil => intro r m; contradiction
      | cons i xs ih => exact ⟨h.uses.1,ih h.tail⟩
    refine ⟨before,?_,?_⟩
    · exact (List.nodup_append.mp
        (written_append xs ys ▸ h.unique : (written xs ++ written ys).Nodup)).1
    · intro r m
      exact h.fresh _ (by rw [written_append]; exact List.mem_append_left _ m)
  · induction xs generalizing a with
    | nil => rw [after_nil]; exact h
    | cons i xs ih =>
      rw [after_cons]
      exact ih h.tail

#print axioms Scoped.parts
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {pc : Nat} {b : Block u.code.width}
    {s : Frame u.code.width} {a : SSA.Set} {xs : Code u.code.width} (l : Layout u four)

theorem known_after (h : Valid u) (read : Copies.Explicit u)
    (hb : u.code.blocks pc = some b) (pre : xs <+: b.instructions)
    (facts : l.Available (prior u pc) s) (done : (body four u.code.signed xs s).2.2 = none) :
    l.Available (after (available u pc b.params) xs) (body four u.code.signed xs s).2.1 := by
  obtain ⟨ys,eq⟩ := pre
  obtain ⟨front,_,split,shape,_⟩ := List.map_eq_append_iff.mp ((l.source pc b hb).trans eq.symm)
  have scope := h.scope hb
  rw [← eq] at scope
  have sub : front ⊆ l.all := by
    apply List.Subset.trans _ (show l.lines pc ⊆ l.all from FiniteUnit.rows_subset hb (fun i _ => l.lines i))
    rw [split]
    exact fun _ m => List.mem_append_left _ m
  subst xs
  exact ((l.valueNumbering fun _ => false).sweep_body (seen := fun _ => false)
    h read (by simp) scope.parts.1 sub (facts.enter h hb)).2 done

theorem known_before (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four pc s) :
    l.Available (prior u pc) s := by
  induction visit with
  | start => exact fun r m => (entry_prior u r m).elim
  | step _ step ih =>
    exact (l.known_after h read step.found (⟨[],List.append_nil _⟩ : step.src.instructions <+: _) ih step.done).incoming h
      step.found (choose_mem step.choice) step.target step.move

structure Snapshot (l : Layout u four) (m : Plane.Certificate u four)
    (a : SSA.Set) (s : Frame u.code.width) : Prop where
  facts : l.Available a s
  planes : Plane.Safe m.mark s a

theorem snapshot (m : Plane.Certificate u four) (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four pc s) (hb : u.code.blocks pc = some b) (pre : xs <+: b.instructions)
    (done : (body four u.code.signed xs s).2.2 = none) :
    l.Snapshot m (after (available u pc b.params) xs) (body four u.code.signed xs s).2.1 := by
  refine ⟨l.known_after h read hb pre (l.known_before h read visit) done,?_⟩
  have planes := visit.safe h read m
  simp only [params,hb,Option.map_some,Option.getD_some] at planes
  have sub := pre.subset.trans (FiniteUnit.rows_subset hb (fun _ b => b.instructions))
  obtain ⟨ys,eq⟩ := pre
  have scope := h.scope hb
  rw [← eq] at scope
  exact m.body read scope.parts.1 sub planes done

#print axioms known_after
#print axioms known_before
#print axioms snapshot
end Optimizer.Sir.Execution.Typed.Layout

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

def lookup (l : Typed.Layout u four) (d : Nat) : Option Expr :=
  l.all.findSome? fun
    | .expr j e _ => if j == d then some e else none
    | .other _ => none

theorem available_expr {e : Expr} (snap : l.Available a s) (ready : a r) (h : lookup l r = some e) :
    e.Fits u.code.width r ∧ (∀ x ∈ e.uses, a x) ∧ s.regs r = e.eval l.config r s := by
  obtain ⟨i,mem,found⟩ := Typed.Layout.found_some h
  cases i with
  | other => contradiction
  | expr j g fit =>
    simp at found
    obtain ⟨rfl,rfl⟩ := found
    exact ⟨fit,snap _ ready _ fit mem⟩

theorem evaluated {e : Expr} (snap : l.Snapshot m a s) (ready : a r) (h : lookup l r = some e) :
    e.Fits u.code.width r ∧ (∀ x ∈ e.uses, a x) ∧ s.regs r = e.eval l.config r s :=
  available_expr snap.facts ready h

def copy (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) : Option Nat :=
  match lookup l r with
  | some (.unary .ident x) => if u.code.width r == u.code.width x then some x else none
  | some (.unary .twoState x) => if m.mark x then some x else none
  | _ => none

theorem same_value {i j : Nat} (v : Word i) (sign : Bool) (fit : i = j) :
    Value.mk j (castWord j sign v) = Value.mk i v := by
  subst j
  rw [Alu.cast_same]

theorem clear_value {i j : Nat} (v : Word i) (clear : Clear v) (fit : i = j) :
    Value.mk j (Alu.toTwoState j v) = Value.mk i v := by
  subst j
  simp [Alu.toTwoState, show v.mask = 0 from clear]
  exact congrArg (Word.mk v.payload) (Eq.symm clear)

theorem copied (snap : l.Snapshot m a s) (ready : a r) (hit : copy l m r = some x) :
    a x ∧ val s r = val s x := by
  unfold copy at hit
  split at hit
  · rename_i y h
    simp at hit
    obtain ⟨width,rfl⟩ := hit
    obtain ⟨_,use,value⟩ := evaluated snap ready h
    refine ⟨use y (List.mem_singleton_self _), ?_⟩
    rw [val, value]
    exact same_value _ _ width.symm
  · rename_i y h
    simp at hit
    obtain ⟨clear,rfl⟩ := hit
    obtain ⟨fit,use,value⟩ := evaluated snap ready h
    have read := use y (List.mem_singleton_self _)
    refine ⟨read, ?_⟩
    rw [val, value]
    exact clear_value _ (snap.planes _ read clear) fit
  · contradiction

/-- The fuel bounds only how many aliases we exploit. Even a premature
    stop yields a correct fact about the last register reached. -/
def canonical (l : Typed.Layout u four) (m : Certificate u four) : Nat → Nat → Nat
  | 0, r => r
  | n+1, r =>
    match copy l m r with
    | some x => canonical l m n x
    | none => r

theorem canonical_value (snap : l.Snapshot m a s) (ready : a r) (fuel : Nat) :
    a (canonical l m fuel r) ∧ val s r = val s (canonical l m fuel r) := by
  induction fuel generalizing r with
  | zero => exact ⟨ready,rfl⟩
  | succ n ih =>
    rw [canonical]
    split
    · rename_i x h
      obtain ⟨hx,eq⟩ := copied snap ready h
      exact ⟨(ih hx).1,eq.trans (ih hx).2⟩
    · exact ⟨ready,rfl⟩

#print axioms evaluated
#print axioms copied
#print axioms canonical_value
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

def invert (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) : Option Nat :=
  match lookup l r with
  | some (.unary .logicNot x) => if m.mark x then some x else none
  | _ => none

theorem unique_flag {i : Nat} {v : Word i} {p q : Bool} (h : Matches p v) (k : Matches q v) :
    p = q := h.2.symm.trans k.2

theorem inverted (snap : l.Snapshot m a s) (ready : a r) (hit : invert l m r = some x) :
    a x ∧ (Matches f (s.regs r) ↔ Matches (!f) (s.regs x)) := by
  unfold invert at hit
  split at hit
  · rename_i y h
    simp at hit
    obtain ⟨clear,rfl⟩ := hit
    obtain ⟨fit,use,value⟩ := evaluated snap ready h
    have read := use y (List.mem_singleton_self _)
    refine ⟨read,?_,fun ok => value.symm ▸ ok.invert fit⟩
    intro ok
    let g := decide ((s.regs y).payload ≠ 0)
    have raw : Matches g (s.regs y) := ⟨snap.planes _ read clear,rfl⟩
    have inv : Matches (!g) (s.regs r) := by
      rw [value]
      exact (show Matches (!!g) _ from by simpa using raw).invert fit
    rw [unique_flag ok inv, Bool.not_not]
    exact raw
  · contradiction

def resolve (l : Typed.Layout u four) (m : Certificate u four) : Nat → Nat → Bool → Nat × Bool
  | 0, r, b => (r,b)
  | n+1, r, b =>
    match copy l m r with
    | some x => resolve l m n x b
    | none =>
      match invert l m r with
      | some x => resolve l m n x (!b)
      | none => (r,b)

theorem polarity (snap : l.Snapshot m a s) (ready : a r) (fuel : Nat) (b : Bool) :
    let result := resolve l m fuel r b
    a result.1 ∧ (Matches (f ^^ b) (s.regs r) ↔ Matches (f ^^ result.2) (s.regs result.1)) := by
  induction fuel generalizing r b with
  | zero => exact ⟨ready,Iff.rfl⟩
  | succ n ih =>
    rw [resolve]
    split
    · rename_i x h
      obtain ⟨hx,eq⟩ := copied snap ready h
      exact ⟨(ih hx b).1, (iff_of_eq (Subst.value_congr (Matches _) eq)).trans (ih hx b).2⟩
    split
    · rename_i x h
      obtain ⟨hx,flip⟩ := inverted (f := f ^^ b) snap ready h
      rw [show (!(f ^^ b)) = (f ^^ !b) by cases b <;> cases f <;> rfl] at flip
      exact ⟨(ih hx (!b)).1, flip.trans (ih hx (!b)).2⟩
    · exact ⟨ready,Iff.rfl⟩

def root (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) :=
  resolve l m l.all.length r pathSeed

theorem resolved (snap : l.Snapshot m a s) (ready : a r) :
    a (root l m r).1 ∧
      (Matches f (s.regs r) ↔ Matches (f ^^ (root l m r).2) (s.regs (root l m r).1)) := by
  simpa only [root, path_seed, Bool.xor_false] using
    polarity (f := f) snap ready l.all.length pathSeed

#print axioms inverted
#print axioms polarity
#print axioms resolved
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

open SV

def bits {k : Nat} (v : Word k) := v.payload.toNat

def test (neg : Bool) (x y : Nat) := (x == y) ^^ neg

theorem exact_compare {i j k : Nat} (p : Equality) (neg : Bool) (v : Word i) (z : Word j)
    (width : i = j) (one : k = 1) (hv : Clear v) (hz : Clear z) :
    Matches (test neg (bits v) (bits z)) (Alu.trim k (Sccp.equality p neg v z)) := by
  subst j k
  rw [Alu.same, Sccp.equality, Nat.max_self]
  simp only [Alu.same]
  have eq : eqWord p v z = if bits v = bits z then .yes else .no := by
    have same : bits v = bits z ↔ v.payload = z.payload :=
      ⟨BitVec.eq_of_toNat_eq, fun h => congrArg BitVec.toNat h⟩
    cases p <;> simp [eqWord, mismatches, ambiguous, show v.mask = 0 from hv,
      show z.mask = 0 from hz, same] <;> grind
  rw [eq]
  by_cases h : bits v = bits z <;> cases neg <;>
    simp [test, h, Matches, Clear, Truth.word, Truth.negative, Truth.invert]

theorem comparison {op : IntegerOp} (snap : l.Snapshot m a s) (ready : a r)
    (h : lookup l r = some (.binary op x y)) (kind : pathKind op.val = some inv)
    (width : u.code.width x = u.code.width y) (one : u.code.width r = 1)
    (mx : m.mark x) (my : m.mark y) :
    a x ∧ a y ∧ Matches (test inv (bits (s.regs x)) (bits (s.regs y))) (s.regs r) := by
  obtain ⟨_,use,value⟩ := evaluated snap ready h
  have hx := use x (by simp [Expr.uses])
  have hy := use y (by simp [Expr.uses])
  refine ⟨hx,hy,?_⟩
  rw [value]
  rw [path_kind] at kind
  rcases op with ⟨op,valid⟩
  cases op <;> try contradiction
  all_goals
    cases kind
    simp only [Expr.eval, Sccp.binaryRule, Sccp.compare]
    exact exact_compare _ _ _ _ width one (snap.planes x hx mx) (snap.planes y hy my)

#print axioms exact_compare
#print axioms comparison
end Optimizer.Sir.Execution.Join
