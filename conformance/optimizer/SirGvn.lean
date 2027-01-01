import SirExpressions
import SirSccp

/- A value defined in a strict dominator depends only on other values
   defined in strict dominators. This remains true on a back edge. -/
namespace Optimizer.Sir.Execution.SSA
open Dce
variable {u : FiniteUnit} {pc r x : Nat} {b : Block u.code.width}
    {i : Instruction u.code.width}

theorem defined.input {w : Nat → Nat} {xs : Code w} {i : Instruction w}
    {k : Terminator} {a : SSA.Set} (h : defined k xs a) (m : i ∈ xs) (use : x ∈ required i) :
    after a xs x := by
  induction xs generalizing a with
  | nil => contradiction
  | cons j xs ih =>
    rw [after_cons]
    rcases List.mem_cons.mp m with rfl | m
    · exact .inl (.inl (h.1 _ use))
    · exact ih h.2 m

theorem Valid.parameters (h : Valid u) (hb : u.code.blocks pc = some b)
    (arg : r ∈ b.params) (m : i ∈ instructions u) (dst : (info i).dst = some r) : False := by
  have mem : r ∈ written (instructions u) := List.mem_filterMap.mpr ⟨i,m,dst⟩
  rw [Copies.written_unit] at mem
  exact (List.nodup_append.mp h.unique).2.2 _
    (FiniteUnit.rows_subset hb (fun _ b => b.params) arg) _ mem rfl

theorem Valid.closed (h : Valid u) (hb : u.code.blocks pc = some b)
    (mem : prior u pc r) (m : i ∈ instructions u) (dst : (info i).dst = some r)
    (use : x ∈ required i) : prior u pc x := by
  obtain ⟨src,block,hs,_,dom,arg | defn⟩ := mem
  · exact (h.parameters hs arg m dst).elim
  obtain ⟨j,mem,hit⟩ := List.mem_filterMap.mp defn
  have nd : (written (instructions u)).Nodup := by
    rw [Copies.written_unit]
    exact (List.nodup_append.mp h.unique).2.1
  have other : j ∈ instructions u := FiniteUnit.rows_subset hs (fun _ b => b.instructions) mem
  have eq := (Copies.definition_lookup nd m dst).symm.trans (Copies.definition_lookup nd other hit)
  cases Option.some.inj eq
  exact h.earlier hs hb dom ((h.uses _ _ hs).input mem use)

theorem unique_destination {α : Type} {dst : α → Option Nat} {xs : List α}
    (nd : (xs.filterMap dst).Nodup) {i j : α} (a : i ∈ xs) (b : j ∈ xs)
    (l : dst i = some r) (k : dst j = some r) : i = j := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    rcases List.mem_cons.mp a with rfl | ma <;> rcases List.mem_cons.mp b with rfl | mb
    · rfl
    · simp only [List.filterMap_cons, l, List.nodup_cons] at nd
      exact (nd.1 (List.mem_filterMap.mpr ⟨_,mb,k⟩)).elim
    · simp only [List.filterMap_cons, k, List.nodup_cons] at nd
      exact (nd.1 (List.mem_filterMap.mpr ⟨_,ma,l⟩)).elim
    · exact ih (nd.sublist ((List.Sublist.cons _ (.refl _)).filterMap _)) ma mb

#print axioms defined.input
#print axioms Valid.parameters
#print axioms Valid.closed
#print axioms unique_destination
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {l : Layout u four} {d x pc : Nat} {b : Block u.code.width}
    {s t : Frame u.code.width} {a : SSA.Set} {i : Line u.code.width} {e : Expr}

theorem member (m : i ∈ l.all) : i.inst l.config ∈ instructions u := by
  rw [← l.erase]
  exact List.mem_map_of_mem m

theorem unique (h : Valid u) (l : Layout u four) :
    (l.all.filterMap (Line.dst l.config)).Nodup := by
  have nd : (written (instructions u)).Nodup := by
    rw [Copies.written_unit]; exact (List.nodup_append.mp h.unique).2.1
  rw [← l.erase, written,List.filterMap_map] at nd
  exact nd

def Available (l : Layout u four) (a : SSA.Set) (s : Frame u.code.width) : Prop :=
  ∀ d, a d → ∀ e h, Line.expr d e h ∈ l.all →
    (∀ r ∈ e.uses, a r) ∧ s.regs d = e.eval l.config d s

theorem same_reg {w : Nat → Nat} {s t : Frame w} (h : val s x = val t x) :
    s.regs x = t.regs x := Subst.cast_congr rfl rfl h

namespace Available

theorem enter (h : Valid u) (hb : u.code.blocks pc = some b)
    (f : l.Available (prior u pc) s) : l.Available (available u pc b.params) s := by
  rintro d (arg | prev) e fit m
  · exact (h.parameters hb arg (member m) (Line.expr_dst ..)).elim
  · obtain ⟨use,eq⟩ := f d prev e fit m
    exact ⟨fun r hr => .inr (use _ hr),eq⟩

theorem next (h : Valid u) (read : Copies.Explicit u) {xs : Code u.code.width} {k : Terminator}
    (scope : Scoped k (i.inst l.config::xs) a) (m : i ∈ l.all)
    (f : l.Available a s) :
    l.Available (afterDef a (i.inst l.config))
      (execute four u.code.signed (i.inst l.config) s).2.1 := by
  have prev (r : Nat) (hr : a r) :=
    same_reg (keeps four u.code.signed s _ (read _ (member m)) (scope.fresh_head hr))
  rintro r (old | dst) e fit hit
  · obtain ⟨use,eq⟩ := f r old e fit hit
    exact ⟨fun t ht => .inl (use _ ht), (prev r old).trans
      (eq.trans (e.eval_same _ _ _ _ fun t ht => (prev _ (use _ ht)).symm))⟩
  have ident := unique_destination (unique h l) m hit dst (Line.expr_dst ..)
  subst i
  have use : ∀ t ∈ e.uses, a t := by
    rw [← e.operands_eq (m := l.config) fit]; exact scope.uses.1
  refine ⟨fun t ht => .inl (use _ ht), ?_⟩
  rw [e.eval_same _ _ _ s (fun t ht => prev t (use _ ht))]
  change (execute l.config.four l.config.signed (e.row _ l.config r fit).src s).2.1.regs r = _
  rw [e.execute_eq]
  simp [write]

theorem incoming (h : Valid u) (hb : u.code.blocks pc = some b) {edge : Edge}
    (he : edge ∈ successors b.term) {toBlock : Block u.code.width}
    (ht : u.code.blocks edge.target = some toBlock)
    (f : l.Available (after (available u pc b.params) b.instructions) s)
    (tr : transfer s toBlock.params edge.args s = some t) :
    l.Available (prior u edge.target) t := by
  intro d ready e fit m
  have use (r) (hr : r ∈ e.uses) : prior u edge.target r :=
    h.closed ht ready (member m) (Line.expr_dst ..) (by
      change r ∈ required (e.row _ l.config d fit).src
      rwa [e.operands_eq])
  have prev (r) (hr : prior u edge.target r) :=
    same_reg (Subst.transfer_keeps (h.fresh_params ht hr) tr)
  have old := across hb (edge_in hb he) ready
  exact ⟨use, (prev d ready).trans ((f d old e fit m).2.trans
    (e.eval_same _ _ _ _ fun r hr => (prev r (use r hr)).symm))⟩

end Available

#print axioms unique
#print axioms Available.enter
#print axioms Available.next
#print axioms Available.incoming
end Optimizer.Sir.Execution.Typed.Layout

namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {d r : Nat}
    {l : Layout u four} {e : Expr} {a : SSA.Set} {seen : Nat → Bool}

def sameType (l : Layout u four) (d r : Nat) :=
  Copies.compatible u.code.width u.code.signed d r && l.bit d == l.bit r

theorem same_width (h : l.sameType d r) : u.code.width d = u.code.width r := by
  simp [sameType, Copies.compatible] at h
  exact h.1.1

/-- Ident with equal widths preserves every bit of both planes, so the
    extra two-state restriction on the second Concat lookup can only
    reduce the set of opportunities. -/
def alternate (w : Nat → Nat) (mark : Nat → Bool) (d r : Nat) : Expr → Bool
  | .concat args => args.all mark && w d == w r
  | _ => false

def matchKey (l : Layout u four) (seen mark : Nat → Bool) (d : Nat) (e : Expr) :
    Line u.code.width → Option Nat
  | .other _ => none
  | .expr r f _ =>
    if seen r && (l.sameType d r || alternate u.code.width mark d r e) &&
       e.key u.code.width l.config d == f.key u.code.width l.config r then some r else none

def common (l : Layout u four) (seen mark : Nat → Bool) (d : Nat) (e : Expr) :=
  l.all.findSome? (l.matchKey seen mark d e)

theorem found_some {α β : Type} {xs : List α} {f : α → Option β} {z : β}
    (h : xs.findSome? f = some z) : ∃ i ∈ xs, f i = some z := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    simp only [List.findSome?_cons] at h
    cases hit : f x with
    | none =>
      rw [hit] at h
      obtain ⟨i,m,e⟩ := ih h
      exact ⟨_, List.mem_cons_of_mem _ m, e⟩
    | some v =>
      rw [hit] at h
      exact ⟨_, List.mem_cons_self, hit.trans h⟩

theorem common_found {mark : Nat → Bool} (hit : l.common seen mark d e = some r) :
    seen r ∧ u.code.width d = u.code.width r ∧
    ∃ f h, Line.expr r f h ∈ l.all ∧
      e.key u.code.width l.config d = f.key u.code.width l.config r := by
  obtain ⟨i,mem,h⟩ := found_some hit
  cases i with
  | other => contradiction
  | expr x f fit =>
    simp [matchKey] at h
    obtain ⟨⟨⟨ready,ty⟩,match_keys⟩,rfl⟩ := h
    refine ⟨ready, ?_, f,fit,mem,match_keys⟩
    rcases ty with same | concat
    · exact same_width same
    · cases e <;> try contradiction
      simp [alternate] at concat
      exact concat.2

def Correct (s : Frame u.code.width) (l : Layout u four) (d : Nat) (e : Expr) (r : Nat) :=
  Value.mk (u.code.width d) (e.eval l.config d s) = val s r

theorem common_value {mark : Nat → Bool} (hit : l.common seen mark d e = some r)
    (ready : ∀ v, seen v → a v) (facts : l.Available a s) : Correct s l d e r := by
  obtain ⟨hr,fit,f,h,m,key⟩ := common_found hit
  unfold Correct val
  rw [(facts r (ready _ hr) f h m).2]
  exact Expr.collision s fit key

#print axioms same_width
#print axioms common_found
#print axioms common_value
end Optimizer.Sir.Execution.Typed.Layout

namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce Alu
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {c d r : Nat}
    {l : Layout u four} {e : Expr} {a : SSA.Set} {seen mark : Nat → Bool}

def literal (w : Nat → Nat) (c : Nat) : Line w → Option Bool
  | .expr x (.imm p k) _ =>
    if c == x && k == 0 && p < 2^64 && p < 2^(w c) then some (decide (p ≠ 0)) else none
  | _ => none

theorem constant {flag : Bool} (ready : a c) (facts : l.Available a s)
    (hit : l.all.findSome? (literal u.code.width c) = some flag) :
    (s.regs c).mask = 0 ∧ decide ((s.regs c).payload ≠ 0) = flag := by
  obtain ⟨i,mem,h⟩ := found_some hit
  match i with
  | .expr x (.imm p k) fit =>
    simp [literal] at h
    obtain ⟨⟨⟨⟨rfl,rfl⟩,_⟩,small⟩,result⟩ := h
    rw [(facts _ ready _ _ mem).2]
    have nz : (BitVec.ofNat (u.code.width c) p ≠ 0) ↔ p ≠ 0 := by
      rw [Ne, ← BitVec.toNat_inj]
      simp [Nat.mod_eq_of_lt small]
    simp only [Expr.eval, Sccp.effective, Expr.word]
    split <;> simp only [nz] <;> simp [result]
  | .expr _ (.unary ..) _ | .expr _ (.binary ..) _ | .expr _ (.mux ..) _
  | .expr _ (.concat ..) _ | .expr _ (.slice ..) _ | .other _ => contradiction

def selected (l : Layout u four) (seen : Nat → Bool) (d : Nat) : Expr → Option Nat
  | .mux c x y =>
    (l.all.findSome? (literal u.code.width c)).bind fun flag =>
    let r := if flag then x else y
    if seen c && seen r && l.sameType d r then some r else none
  | _ => none

theorem selection (hit : l.selected seen d e = some r) :
    seen r ∧ l.sameType d r ∧ ∀ s : Frame u.code.width,
    (∀ v, seen v → a v) → l.Available a s → Correct s l d e r := by
  cases e with
  | mux c x y =>
    simp only [selected, Option.bind_eq_some_iff] at hit
    obtain ⟨flag,test,hit⟩ := hit
    simp at hit
    obtain ⟨⟨⟨hc,hr⟩,ty⟩,rfl⟩ := hit
    refine ⟨hr,ty,?_⟩
    intro s ready facts
    have val := constant (ready c hc) facts test
    have width := same_width ty
    unfold Correct Execution.val
    rw [Expr.eval]
    have eq : ∀ z : Nat, u.code.width d = u.code.width z →
        Value.mk (u.code.width d) (trim (u.code.width d) (s.regs z)) = Execution.val s z := by
      intro z same
      rw [same, Alu.same]
      rfl
    cases flag <;> simp at val width
    · simp only [mux, val.1, val.2]
      simpa [Execution.val] using eq y width
    · simp [mux,val.1,val.2]
      simpa [Execution.val] using eq x width
  | _ => contradiction

def replaceWith (l : Layout u four) (seen mark : Nat → Bool) (d : Nat) (e : Expr) :=
  l.selected seen d e <|> l.common seen mark d e

theorem previous (hit : l.replaceWith seen mark d e = some r) :
    seen r ∧ ∀ s : Frame u.code.width,
    (∀ v, seen v → a v) → l.Available a s → Correct s l d e r := by
  cases sel : l.selected seen d e with
  | some x =>
    simp [replaceWith,sel] at hit
    subst x
    exact ⟨(selection (a := a) sel).1,(selection sel).2.2⟩
  | none =>
    simp [replaceWith,sel] at hit
    exact ⟨(common_found hit).1,fun _ => common_value hit⟩

#print axioms constant
#print axioms selection
#print axioms previous
end Optimizer.Sir.Execution.Typed.Layout

/- Read one snapshot of the expression table. Newly exposed expressions
   can be reused in a subsequent round after copy propagation. -/
namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {l : Layout u four} {i : Line u.code.width}
    {s : Frame u.code.width} {seen mark : Nat → Bool} {a : SSA.Set}
    {xs : List (Line u.code.width)} {k : Terminator}

def edit (l : Layout u four) (seen mark : Nat → Bool) : Line u.code.width → Instruction u.code.width
  | .other i => i
  | .expr d e fit =>
    match l.replaceWith seen mark d e with
    | some r => .localOp (.ident d r)
    | none => (e.row _ l.config d fit).src

theorem edit_dst (l : Layout u four) (seen mark : Nat → Bool) (i : Line u.code.width) :
    (info (l.edit seen mark i)).dst = i.dst l.config := by
  cases i with
  | other => simp [Line.dst, edit]
  | expr d e h =>
    rw [Line.expr_dst, edit]
    split
    · rfl
    · exact e.dst h

theorem edit_use (ready : ∀ v, seen v → a v)
    (uses : ∀ v ∈ required (i.inst l.config), a v) :
    ∀ v ∈ required (l.edit seen mark i), a v := by
  cases i with
  | other => simpa [edit] using uses
  | expr d e fit =>
    rw [edit]
    split
    · rename_i r hit
      intro v mem
      change v ∈ [r] at mem
      have eq := List.mem_singleton.mp mem
      subst v
      exact ready _ (previous (a := a) hit).1
    · exact uses

private theorem equal_cast {u v : Nat} {x : Word u} {y : Word v}
    (sg : Bool) (eq : Value.mk u x = Value.mk v y) : castWord u sg y = x := by
  cases eq; exact Alu.cast_same ..

theorem edit_eq (ready : ∀ v, seen v → a v) (facts : l.Available a s) :
    execute four u.code.signed (l.edit seen mark i) s =
    execute four u.code.signed (i.inst l.config) s := by
  cases i with
  | other => simp [edit]
  | expr d e fit =>
    rw [edit]
    change _ = execute l.config.four l.config.signed (e.row _ l.config d fit).src s
    split
    · rename_i r hit
      have eq := (previous hit).2 s ready facts
      rw [e.execute_eq]
      simp only [execute, step, equal_cast _ eq, Option.getD_none]
    · rfl

def add (seen : Nat → Bool) (dst : Option Nat) (r : Nat) :=
  seen r || dst == some r


/-- A simultaneous rewrite may consult any expression in scope in the
    original SSA graph. Scope checks and semantic obligations are separate. -/
structure Rewrite (l : Layout u four) where
  line : (Nat → Bool) → Line u.code.width → Instruction u.code.width
  dst : ∀ seen i, (info (line seen i)).dst = i.dst l.config
  inputs : ∀ {seen : Nat → Bool} {a : SSA.Set} {i : Line u.code.width}, (∀ v, seen v = true → a v) →
    (∀ v ∈ required (i.inst l.config), a v) → ∀ v ∈ required (line seen i), a v
  step : ∀ {seen : Nat → Bool} {a : SSA.Set} {i : Line u.code.width} {s}, (∀ v, seen v = true → a v) →
    (∀ v ∈ required (i.inst l.config), a v) → l.Available a s →
    execute four u.code.signed (line seen i) s = execute four u.code.signed (i.inst l.config) s

def valueNumbering (l : Layout u four) (mark : Nat → Bool) : Rewrite l where
  line := fun seen => l.edit seen mark
  dst := fun seen => edit_dst l seen mark
  inputs := fun ready uses => edit_use ready uses
  step := fun ready _ facts => edit_eq ready facts

#print axioms edit_eq
namespace Rewrite
variable (edit : Rewrite l)

def sweep :
    List (Line u.code.width) → (Nat → Bool) → Code u.code.width
  | [], _ => []
  | i::xs, seen =>
    edit.line seen i :: sweep xs (add seen (i.dst l.config))

theorem sweep_defs (seen : Nat → Bool) (xs : List (Line u.code.width)) :
    written (edit.sweep xs seen) = written (xs.map (Line.inst l.config)) := by
  induction xs generalizing seen with
  | nil => rfl
  | cons i xs ih =>
    simp only [sweep, List.map_cons, written, List.filterMap_cons, edit.dst, Line.dst]
    cases h : (info (i.inst l.config)).dst <;> simp only <;> rw [← written, ih] <;> rfl

theorem sweep_uses (ready : ∀ v, seen v → a v)
    (uses : defined k (xs.map (Line.inst l.config)) a) :
    defined k (edit.sweep xs seen) a := by
  induction xs generalizing a seen with
  | nil => exact uses
  | cons i xs ih =>
    rw [sweep, defined, edit.dst]
    refine ⟨edit.inputs ready uses.1, ih ?_ uses.2⟩
    intro v hv
    simp only [add, Bool.or_eq_true, beq_iff_eq] at hv
    exact hv.imp_left (ready v)

theorem sweep_body (h : Valid u) (read : Copies.Explicit u) (ready : ∀ v, seen v → a v)
    (scope : Scoped k (xs.map (Line.inst l.config)) a) (sub : xs ⊆ l.all)
    (f : l.Available a s) :
    body four u.code.signed (edit.sweep xs seen) s =
      body four u.code.signed (xs.map (Line.inst l.config)) s ∧
    (let out := body four u.code.signed (xs.map (Line.inst l.config)) s
     out.2.2 = none → l.Available (after a (xs.map (Line.inst l.config))) out.2.1) := by
  induction xs generalizing s a seen with
  | nil => rw [List.map_nil, after_nil]; exact ⟨rfl,fun _ => f⟩
  | cons i xs ih =>
    have grow : ∀ v, add seen (i.dst l.config) v → afterDef a (i.inst l.config) v := by
      intro v hv
      simp only [add, Bool.or_eq_true, beq_iff_eq] at hv
      exact hv.imp_left (ready v)
    simp only [List.map_cons] at scope
    obtain ⟨same, rest⟩ := ih grow scope.tail (fun _ mem => sub (List.mem_cons_of_mem _ mem))
      (f.next h read scope (sub List.mem_cons_self))
    simp only [List.map_cons, sweep, body, edit.step ready scope.uses.1 f, after_cons]
    generalize execute four u.code.signed (i.inst l.config) s = step at *
    obtain ⟨events, t, status⟩ := step
    cases status with
    | some => exact ⟨rfl, by simp⟩
    | none =>
      simp only at same rest ⊢
      rw [same]
      exact ⟨rfl,rest⟩

#print axioms sweep_defs
#print axioms sweep_uses
#print axioms sweep_body
end Rewrite
end Optimizer.Sir.Execution.Typed.Layout

/- A block-local edit can use facts established on incoming edges.
   This structural part is independent of the dataflow analysis. -/
namespace Optimizer.Sir.Execution
open SSA
structure BlockMap (u : FiniteUnit) where
  code : Nat → Code u.code.width
  defs : ∀ pc b, u.code.blocks pc = some b → written (code pc) = written b.instructions
  valid : ∀ pc b, u.code.blocks pc = some b →
    defined b.term b.instructions (available u pc b.params) →
    defined b.term (code pc) (available u pc b.params)

namespace BlockMap
variable {u : FiniteUnit} (p : BlockMap u)

def unit : ExecutionUnit := { u.code with
  blocks := fun pc => (u.code.blocks pc).map fun b => { b with instructions := p.code pc } }

def apply : FiniteUnit where
  code := p.unit
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨_, h, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ h
  valid := by
    have same : layout p.unit = layout u.code := by
      funext pc
      simp only [layout, unit, Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact u.valid

theorem edges_eq : edges p.apply = edges u := by
  funext pc
  simp [edges, apply, unit, Option.map_map, Function.comp_def]

theorem sites_eq : sites p.apply = sites u := by
  simp only [sites, FiniteUnit.rows, apply, unit]
  congr 1 <;> apply congrArg (fun f => u.keys.flatMap f) <;> funext i <;>
    (cases hb : u.code.blocks i <;> first | rfl | simp [p.defs _ _ hb])

theorem preserves (h : Valid u) : Valid p.apply := by
  constructor
  · rw [p.edges_eq]; exact h.reachable
  · rw [p.sites_eq]; exact h.unique
  · intro pc b hb
    simp only [apply, unit, Option.map_eq_some_iff] at hb
    obtain ⟨src, hs, rfl⟩ := hb
    apply (p.valid pc src hs (h.uses pc _ hs)).extend
    rintro r (arg | ⟨i, t, ht, ne, dom, defn⟩)
    · exact .inl arg
    · refine .inr ⟨i, {t with instructions := p.code i}, by simp [apply, unit, ht], ne, ?_, ?_⟩
      · unfold dominates; rw [p.edges_eq]; exact dom
      · change r ∈ t.params ∨ r ∈ written (p.code i)
        rw [p.defs _ _ ht]
        exact defn

theorem finish_eq (k : Terminator) (s : Frame u.code.width) :
    finish p.unit k s = finish u.code k s := by
  simp only [finish, unit]
  cases choose k s with
  | inr => rfl
  | inl e =>
    simp only
    cases u.code.blocks e.target with
    | none => rfl
    | some b =>
      simp only [Option.map_some, Option.bind_some]
      cases transfer s b.params e.args s <;> rfl

#print axioms edges_eq
#print axioms sites_eq
#print axioms preserves
#print axioms finish_eq
end BlockMap
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce

variable {u : FiniteUnit} {four : Bool} {pc : Nat} {b : Block u.code.width}
    {s : Frame u.code.width} (l : Layout u four) (mark : Nat → Bool)

namespace Rewrite
variable {l : Layout u four} (f : Rewrite l)

def plan : BlockMap u where
  code := fun i => f.sweep (l.lines i) (ready u i (params u i))
  defs := by
    intro i t ht
    rw [sweep_defs, l.source i t ht]
  valid := by
    intro i t ht h
    simp only [params, ht, Option.map_some, Option.getD_some]
    rw [← l.source i t ht] at h
    exact f.sweep_uses (fun _ => ready_iff.mp) h

end Rewrite

def rel (pc : Nat) (s : Frame u.code.width) (q : Nat) (t : Frame u.code.width) :=
  pc = q ∧ s = t ∧ l.Available (prior u pc) s

theorem finish_ok (h : Valid u) (hb : u.code.blocks pc = some b)
    (post : l.Available (after (available u pc b.params) b.instructions) s) :
    ControlRel l.rel (finish u.code b.term s) (finish u.code b.term s) := by
  simp only [finish]
  cases pick : choose b.term s with
  | inr => exact .exit _ rfl
  | inl e =>
    obtain ⟨t,ht,_⟩ := FiniteUnit.target_block hb (choose_mem pick)
    simp only [ht, Option.bind_some]
    cases tr : transfer s t.params e.args s with
    | none => exact .exit _ rfl
    | some next => exact .go ⟨rfl,rfl,post.incoming h hb (choose_mem pick) ht tr⟩

namespace Rewrite
variable {l : Layout u four} (f : Rewrite l)

theorem trace (h : Valid u) (read : Copies.Explicit u) :
    Related (lower four u.code) (lower four (f.plan).apply.code) := by
  refine ⟨l.rel, by simp [lower, signature, BlockMap.apply, BlockMap.unit, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl _
    exact ⟨rfl, rfl, fun r hr => (entry_prior _ r hr).elim⟩
  rintro pc s _ _ ⟨rfl,rfl,prev⟩
  simp only [lower, BlockMap.apply, (f.plan).finish_eq]
  simp only [BlockMap.unit]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl, .exit _ rfl⟩
  | some b =>
    have scope := h.scope hb
    rw [← l.source _ _ hb] at scope
    have sub : l.lines pc ⊆ l.all := FiniteUnit.rows_subset hb (fun q _ => l.lines q)
    obtain ⟨same,carry⟩ := f.sweep_body (seen := ready u pc b.params)
      h read (fun _ => ready_iff.mp) scope sub (prev.enter h hb)
    rw [l.source _ _ hb] at same carry
    simp only [Option.map_some, plan, params, hb, Option.getD_some, same]
    refine ⟨trivial, ?_⟩
    cases stop : (body four u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ rfl
    | none => exact l.finish_ok h hb (carry stop)

/-- A simultaneous pure-expression round followed by verified copy
    propagation and liveness cleanup. An opaque effect can observe all
    registers only in a synthetic region, which then stays intact. -/
def run (h : Valid u) : FiniteUnit :=
  if (instructions u).any (fun i => (info i).readsAll) then u
  else Copies.optimize ((f.plan).preserves h)

theorem sound (h : Valid u) :
    Related (lower four u.code) (lower four (f.run h).code) := by
  unfold run
  split
  · exact .refl _
  · rename_i clean
    have read : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    exact (f.trace h read).trans (Copies.sound _ _)

theorem preserves (h : Valid u) : Valid (f.run h) := by
  unfold run
  split
  · exact h
  · exact Copies.preserves _

end Rewrite

def gvn (h : Valid u) := (l.valueNumbering mark).run h

theorem sound (h : Valid u) :
    Related (lower four u.code) (lower four (l.gvn mark h).code) :=
  (l.valueNumbering mark).sound h

theorem preserves (h : Valid u) : Valid (l.gvn mark h) := (l.valueNumbering mark).preserves h

#print axioms Rewrite.plan
#print axioms finish_ok
#print axioms Rewrite.trace
#print axioms sound
#print axioms preserves
end Optimizer.Sir.Execution.Typed.Layout
