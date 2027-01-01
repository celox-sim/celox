import MirRewrite

/- A dataflow fact is established once by its unique defining instruction.
   Even during loops, it holds for every value in the current SSA scope. -/
namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow
variable {E : Type} {g : Graph} {c : Control E} {p : Program E} {s : Scope}
  {xs : List (Inst E)} {e : E} {r : File} {f : Rule} {facts : Facts}

def Have (facts : Facts) (s : Scope) (r : File) := ∀ d, s d → facts d (r d)

def Available (facts : Facts) (args : List Reg) (r : File) := ∀ d ∈ args, facts d (r d)

def Derives (facts : Facts) (i : Inst E) :=
  ∀ d, destination i.op = some d → ∀ e snap r, Available facts (ordinary i.op) r →
    facts d ((MirDce.step snap i.op (e,r)).2 d)

structure Invariant (g : Graph) (p : Program E) (facts : Facts) : Prop where
  inputs : ∀ d, g.inputs d → ∀ w, facts d w
  inst : ∀ i ∈ p.flatten, Derives facts i

structure Correct (facts : Facts) (f : Rule) : Prop where
  inputs : Shrinks f
  value : ∀ x r, Available facts x.inputs r → (f x).value r = x.value r

structure Rewrites (p : Program E) (facts : Facts) (f : Rule) : Prop where
  inputs : ∀ e : Expr, ∀ s : Scope, Ready p s → (∀ x ∈ e.inputs, s x) → ∀ x ∈ (f e).inputs, s x
  value : ∀ e : Expr, ∀ s r, (∀ x ∈ e.inputs, s x) → Have facts s r → Actual p s r →
    (f e).value r = e.value r

theorem Correct.rewrites (h : Correct facts f) (p : Program E) : Rewrites p facts f :=
  ⟨fun e _ _ args x m => args x (h.inputs e m), fun e _ r args now _ => h.value e r
    (fun x m => now x (args x m))⟩

theorem Rewrites.step (h : Rewrites p facts f) (i : Inst E) (e : E) (snap r : File)
    (args : ∀ x ∈ ordinary i.op, s x) (now : Have facts s r) (fresh : Actual p s r) :
    MirDce.step snap (applyRule f i).op (e,r) = MirDce.step snap i.op (e,r) := by
  cases i with
  | «calc» d x =>
    rw [calc_args] at args
    change MirDce.step snap (code d (f x)) (e,r) = MirDce.step snap (code d x) (e,r)
    rw [evaluates, evaluates, h.value x s r args now fresh]
  | _ => rfl

theorem advance {i : Inst E} (h : Derives facts i) (now : Have facts s r)
    (args : Available facts (ordinary i.op) r) (e : E) (snap : File) :
    Have facts (add s i.op) (MirDce.step snap i.op (e,r)).2 := by
  intro d m
  by_cases eq : destination i.op = some d
  · exact h d eq e snap r args
  · rw [unchanged eq]
    exact now d (m.resolve_right eq)

theorem block_facts (ssa : SSA g (source p)) (valid : Invariant g p facts)
    (correct : Rewrites p facts f) (deps : Ready p s)
    (nd : (writes (xs.map Inst.op)).Nodup) (fresh : ∀ d ∈ writes (xs.map Inst.op), ¬s d)
    (ok : Defined s (xs.map Inst.op)) (mem : xs ⊆ p.flatten)
    (start : Have facts s r) (actual : Actual p s r) (e : E) (snap : File) :
    let result := exec snap (xs.map Inst.op) (e,r)
    exec snap (edit f xs) (e,r) = result ∧
      Have facts (after s (xs.map Inst.op)) result.2 ∧ Actual p (after s (xs.map Inst.op)) result.2 := by
  induction xs generalizing s e r with
  | nil =>
    refine ⟨rfl, ?_⟩
    have eq : after s (([] : List (Inst E)).map Inst.op) = s := by funext; simp [after, writes]
    rw [eq]; exact ⟨start, actual⟩
  | cons i xs ih =>
    obtain ⟨new, unique, later⟩ := fresh_cons nd fresh
    have args : Available facts (ordinary i.op) r := fun d m => start d (ok.1 d m)
    have post := advance (valid.inst i (mem List.mem_cons_self)) start args e snap
    have sub : xs ⊆ p.flatten := fun _ m => mem (List.mem_cons_of_mem _ m)
    simp only [edit, List.map_cons, Function.comp_apply, after_cons, exec_cons,
      correct.step i e snap r ok.1 start actual]
    exact ih (deps.extend ssa (mem List.mem_cons_self) ok.1) unique later ok.2 sub post
      (actual.extend deps ssa (mem List.mem_cons_self) ok.1 new e snap) (MirDce.step snap i.op (e,r)).1

def Good (facts : Facts) (g : Graph) (p : Program E) (c : Control E) (z : State E) :=
  c.pc z.1 < (source p).length →
    c.legal g z.1 ∧ Have facts (incoming g (source p) (c.pc z.1)) z.2 ∧
      Actual p (incoming g (source p) (c.pc z.1)) z.2

theorem simulate (ssa : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (valid : Invariant g p facts) (correct : Rewrites p facts f)
    (init : Good facts g p c (e,r)) :
    let result := exec r (block (source p) (c.pc e)) (e,r)
    exec r (block (source (change f p)) (c.pc e)) (e,r) = result ∧ Good facts g p c result := by
  rw [block_edit, block_eq]
  by_cases lt : c.pc e < (source p).length
  · obtain ⟨ok, pre, actual⟩ := init lt
    have inputs := ssa.uses (c.pc e)
    have nd := ssa.distinct (c.pc e)
    rw [block_eq] at inputs nd
    have fresh (d) (m : d ∈ writes ((body p (c.pc e)).map Inst.op)) :
        ¬ incoming g (source p) (c.pc e) d := by
      rw [← block_eq] at m; exact ssa.fresh m
    obtain ⟨eq, post, live⟩ := block_facts ssa valid correct (ready ssa _)
      nd fresh inputs global pre actual e r
    refine ⟨eq, fun next => ?_⟩
    rw [← block_eq] at next ⊢
    obtain ⟨prev, edge⟩ := ctrl.jump e ok lt r next
    refine ⟨by simp only [Control.legal, prev, edge], ?_⟩
    rw [← block_eq] at post live
    exact ⟨fun d m => post d (flow edge m), fun d m => live d (flow edge m)⟩
  · have absent : body p (c.pc e) = [] := by
      rw [length] at lt
      simp [body, List.getElem?_eq_none (by omega : p.length ≤ c.pc e)]
    rw [absent]
    exact ⟨rfl, init⟩

theorem Rewrites.sound (ssa : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (valid : Invariant g p facts) (correct : Rewrites p facts f)
    (start : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (change f p)) n (e,r) = trace c.pc (source p) n (e,r) := by
  have init : Good facts g p c (e,r) := by
    intro _
    simp only [Control.legal, start.2, start.1]
    exact ⟨trivial, (fun d m => valid.inputs d (m _ .first) _),
      fun d m _ defn => False.elim (ssa.inputs _ (defined_in defn) (m _ .first))⟩
  clear start
  induction n generalizing e r with
  | zero => rfl
  | succ n ih =>
    obtain ⟨same, next⟩ := simulate ssa ctrl valid correct init
    unfold block at same
    simp only [trace, same]
    exact congrArg (List.cons _) (ih _ next)

theorem sound (ssa : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (valid : Invariant g p facts) (correct : Correct facts f)
    (start : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (change f p)) n (e,r) = trace c.pc (source p) n (e,r) :=
  Rewrites.sound ssa ctrl valid (correct.rewrites _) start r n

#print axioms Rewrites.step
#print axioms Rewrites.sound
#print axioms advance
#print axioms block_facts
#print axioms simulate
#print axioms sound
end Optimizer.Mir.Arithmetic

/- Static inference on finite, uniquely defined virtual registers.
   A scan may consult facts established earlier in the same traversal. -/
namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow

abbrev Info (α : Type) := Reg → α

structure Analysis (E α : Type) where
  top : α
  put : α → α → α
  holds : α → Word → Prop
  infer : Info α → Inst E → α
  free : ∀ v, holds top v
  weaker : ∀ x y v, holds (put x y) v → holds x v
  tighten : ∀ x y v, holds x v → holds y v → holds (put x y) v
  estimate : ∀ info i d, destination i.op = some d → ∀ e snap r,
    Available (fun x => holds (info x)) (ordinary i.op) r →
    holds (infer info i) ((MirDce.step snap i.op (e,r)).2 d)

variable {E α : Type} {g : Graph} {p : Program E} {i : Inst E} {u : Info α}

namespace Analysis
variable (a : Analysis E α)

def facts (u : Info α) : Facts := fun d => a.holds (u d)

def visit (u : Info α) (i : Inst E) : Info α :=
  fun d => if destination i.op = some d then a.put (u d) (a.infer u i) else u d

theorem weaker_visit (i : Inst E) (d : Reg) (v : Word) (h : a.facts (a.visit u i) d v) :
    a.facts u d v := by
  simp only [facts, visit] at h
  split at h
  · exact a.weaker _ _ _ h
  · exact h

theorem visit_ok (ssa : SSA g (source p)) (h : Invariant g p (a.facts u)) (hi : i ∈ p.flatten) :
    Invariant g p (a.facts (a.visit u i)) := by
  constructor
  · intro d input v
    have no : destination i.op ≠ some d := by
      intro eq
      apply ssa.inputs d _ input
      rw [definitions_eq]
      exact List.mem_filterMap.mpr ⟨_, hi, eq⟩
    simpa only [facts, visit, if_neg no] using h.inputs d input v
  · intro j hj d dj e snap r args
    have old : Available (a.facts u) (ordinary j.op) r :=
      fun x m => a.weaker_visit _ _ _ (args x m)
    have keep := h.inst j hj d dj e snap r old
    rw [facts, visit]
    split
    · rename_i di
      have unique := ssa.unique
      rw [definitions_eq] at unique
      rw [unique_op unique hi hj di dj]
      exact a.tighten _ _ _ keep (a.estimate _ _ _ dj _ _ _ old)
    · exact keep

theorem scan_ok (ssa : SSA g (source p)) (h : Invariant g p (a.facts u))
    {xs : List (Inst E)} (mem : xs ⊆ p.flatten) :
    Invariant g p (a.facts (xs.foldl a.visit u)) := by
  induction xs generalizing u with
  | nil => exact h
  | cons i xs ih =>
    exact ih (a.visit_ok ssa h (mem List.mem_cons_self)) (fun _ m => mem (List.mem_cons_of_mem _ m))

def analyze (p : Program E) : Nat → Info α
  | 0 => fun _ => a.top
  | n+1 => p.flatten.foldl a.visit (analyze p n)

theorem analyze_ok (ssa : SSA g (source p)) (n : Nat) :
    Invariant g p (a.facts (a.analyze p n)) := by
  induction n with
  | zero => exact ⟨fun _ _ _ => a.free _, fun _ _ _ _ _ _ _ _ => a.free _⟩
  | succ n ih => exact a.scan_ok ssa ih (List.Subset.refl _)

#print axioms visit_ok
#print axioms scan_ok
#print axioms analyze_ok
end Analysis
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow

abbrev Table := Info (Option Word)

def stores (entry : Option Word) (v : Word) := ∀ k, entry = some k → v = k
def facts (u : Table) : Facts := fun d => stores (u d)

def extend (u v : Table) := ∀ d k, u d = some k → v d = some k

theorem extend.refl (u : Table) : extend u u := fun _ _ h => h

theorem extend.trans {u v z : Table} (h : extend u v) (g : extend v z) : extend u z :=
  fun _ _ m => g _ _ (h _ _ m)

variable {u v : Table} {x : Expr} {r : File} {k : Word} {E : Type}

theorem arm_folded (a : Available (facts u) x.inputs r) :
    stores (Projected.foldConstant u x) (x.value r) := by
  intro k h
  cases x with
  | immediate t d e =>
    have arg := a d List.mem_cons_self
    cases e <;> simp only [Projected.foldConstant, Option.map_eq_some_iff] at h
    · exact arg _ h
    · obtain ⟨v, hv, rfl⟩ := h
      rw [Expr.value, arg _ hv]; rfl
    all_goals contradiction
  | unary inv d =>
    have arg := a d List.mem_cons_self
    cases inv <;> simp only [Projected.foldConstant, Option.map_eq_some_iff] at h
    all_goals obtain ⟨v, hv, rfl⟩ := h; rw [Expr.value, arg _ hv]; rfl
  | binary op x y =>
    simp only [Projected.foldConstant, Option.bind_eq_some_iff, Projected.fold_pair] at h
    obtain ⟨l, hx, b, hy, result⟩ := h
    split at result
    · contradiction
    · cases result
      rw [Expr.value, a x List.mem_cons_self _ hx,
        a y (List.mem_cons_of_mem _ List.mem_cons_self) _ hy]
  | cmp op x y =>
    simp only [Projected.foldConstant, Option.bind_eq_some_iff, Option.map_eq_some_iff] at h
    obtain ⟨l, hx, b, hy, rfl⟩ := h
    rw [Expr.value, a x List.mem_cons_self _ hx,
      a y (List.mem_cons_of_mem _ List.mem_cons_self) _ hy, Projected.compare_eq]
  | _ => contradiction

theorem arm_persistent (h : extend u v) (h0 : Projected.foldConstant u x = some k) : Projected.foldConstant v x = some k := by
  cases x with
  | immediate t d e =>
    cases e <;> simp only [Projected.foldConstant, Option.map_eq_some_iff] at h0 ⊢
    · exact h _ _ h0
    · obtain ⟨w, m, eq⟩ := h0
      exact ⟨_, h _ _ m, eq⟩
    all_goals contradiction
  | unary inv d =>
    cases inv <;> simp only [Projected.foldConstant, Option.map_eq_some_iff] at h0 ⊢
    all_goals obtain ⟨w, m, eq⟩ := h0; exact ⟨_, h _ _ m, eq⟩
  | binary | cmp =>
    simp only [Projected.foldConstant, Option.bind_eq_some_iff, Option.map_eq_some_iff] at h0 ⊢
    obtain ⟨a, m, b, n, eq⟩ := h0
    exact ⟨_, h _ _ m, _, h _ _ n, eq⟩
  | _ => exact h0

#print axioms arm_folded
#print axioms arm_persistent
end Optimizer.Mir.Arithmetic.Constants

namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable {u v : Table} {x : Expr} {r : File} {k : Word} {E : Type}

open Projected

theorem imm_value (v : Word) (e : Mir.Rhs) (hit : x86Imm v e = some k) :
    Mir.eval .x86 v e = k := by
  cases e <;> simp only [x86Imm] at hit <;> first | contradiction | split at hit | cases hit
  all_goals first | contradiction | rfl | skip
  case andImm32.refl a =>
    have h := narrow_and v (a.setWidth 64)
    simp only [binary,operate,BitVec.setWidth_setWidth_of_le _ (by decide : 32 ≤ 64),
      BitVec.setWidth_eq] at h
    exact h.symm
  all_goals
    cases hit
    simp only [Mir.eval,Mir.count,Nat.mod_eq_of_lt (by assumption)]

theorem query_value (v : Word) (op : BitQuery) (hit : x86Query v op = some k) :
    query op v = k ∧ (op ≠ .popcnt → v ≠ 0) := by
  cases op with
  | popcnt => exact ⟨Option.some.inj hit, fun ne => (ne rfl).elim⟩
  | bsf =>
    rw [x86_scan] at hit
    split at hit
    · exact ⟨Option.some.inj hit, fun _ => by assumption⟩
    · contradiction
  | bsr =>
    by_cases h : v = 0
    · simp [h,x86Query,checkedLog] at hit
    · rw [x86Query, log_index v h] at hit
      exact ⟨Option.some.inj hit, fun _ => h⟩

theorem x86_folded (a : Available (facts u) x.inputs r) :
    stores (x86Fold u x) (x.value r) := by
  intro k h
  cases x with
  | binary op x y | cmp op x y =>
    simp only [x86Fold, Option.bind_eq_some_iff, Option.map_eq_some_iff] at h
    obtain ⟨l,hx,b,hy,rfl⟩ := h
    rw [Expr.value, a x List.mem_cons_self _ hx, a y (List.mem_cons_of_mem _ List.mem_cons_self) _ hy]
    first | rw [x86_pair] | rw [x86_test]
  | immediate t x rhs =>
    cases t
    · contradiction
    obtain ⟨v,hx,eq⟩ := Option.bind_eq_some_iff.mp h
    rw [Expr.value, a x List.mem_cons_self _ hx]
    exact imm_value _ _ eq
  | query op x =>
    obtain ⟨v,hx,eq⟩ := Option.bind_eq_some_iff.mp h
    rw [Expr.value,a x List.mem_cons_self _ hx]
    exact (query_value _ _ eq).1
  | unary _ x | bsrOr x _ | mulImm _ x _ =>
    simp only [x86Fold, Option.map_eq_some_iff] at h
    obtain ⟨v,hx,rfl⟩ := h
    rw [Expr.value,a x List.mem_cons_self _ hx] <;> first | rfl | rw [fallback]
  | _ => contradiction

theorem x86_persistent (h : extend u v) (h0 : x86Fold u x = some k) : x86Fold v x = some k := by
  cases x with
  | immediate t x e =>
    cases t
    · contradiction
    obtain ⟨a, m, eq⟩ := Option.bind_eq_some_iff.mp h0
    exact Option.bind_eq_some_iff.mpr ⟨_,h _ _ m,eq⟩
  | unary | query | bsrOr | mulImm =>
    simp only [x86Fold,Option.map_eq_some_iff,Option.bind_eq_some_iff] at h0 ⊢
    obtain ⟨w,m,eq⟩ := h0
    exact ⟨_,h _ _ m,eq⟩
  | binary | cmp =>
    simp only [x86Fold,Option.bind_eq_some_iff,Option.map_eq_some_iff] at h0 ⊢
    obtain ⟨a,m,b,n,eq⟩ := h0
    exact ⟨_,h _ _ m,_,h _ _ n,eq⟩
  | _ => contradiction

#print axioms imm_value
#print axioms query_value
#print axioms x86_folded
#print axioms x86_persistent
end Optimizer.Mir.Arithmetic.Constants

namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable {u v : Table} {x : Expr} {r : File} {k : Word} {E : Type}

variable (mode : Target)

def foldWith : Table → Expr → Option Word :=
  match mode with
  | .x86 => Projected.x86Fold
  | .arm64 => Projected.foldConstant

@[simp] theorem skip (u : Table) (v : Word) : foldWith mode u (.literal v) = none := by
  cases mode <;> rfl

def operand (u : Table) : Expr → Option Word
  | .literal v => some v
  | e => foldWith mode u e

theorem folded (a : Available (facts u) x.inputs r) :
    stores (foldWith mode u x) (x.value r) := by
  cases mode
  · exact arm_folded a
  · exact x86_folded a

theorem transfer (a : Available (facts u) x.inputs r) : stores (operand mode u x) (x.value r) := by
  cases x with
  | literal => exact fun _ h => Option.some.inj h
  | _ => exact folded mode a

theorem persistent (h : extend u v) (h0 : operand mode u x = some k) :
    operand mode v x = some k := by
  have stable : ∀ e, foldWith mode u e = some k → foldWith mode v e = some k := by
    intro e hit
    cases mode
    · exact arm_persistent h hit
    · exact x86_persistent h hit
  cases x with
  | literal => exact h0
  | _ => exact stable _ h0

def analysis (E : Type) : Analysis E (Option Word) where
  top := none
  put := fun old val => old.or val
  holds := stores
  infer := fun known i => match i with
    | .calc _ e => operand mode known e
    | _ => none
  free := fun _ _ h => by contradiction
  weaker := by
    intro old val w h k m
    exact h k (by rw [m]; rfl)
  tighten := by
    intro old val w h g
    cases old with
    | none => exact g
    | some => exact h
  estimate := by
    intro info i d dst e snap r args
    cases i with
    | «calc» b x =>
      rw [calc_dst] at dst
      cases dst
      rw [calc_args] at args
      change stores (operand mode info x) ((MirDce.step snap (code d x) (e,r)).2 d)
      rw [evaluates]
      simpa [MirDce.write] using transfer mode args
    | _ => exact fun _ h => by contradiction

def rewrite (known : Table) (e : Expr) :=
  match foldWith mode known e with
  | some k => Expr.literal k
  | none => e

theorem correct (u : Table) : Correct (facts u) (rewrite mode u) := by
  constructor
  · intro x
    unfold rewrite
    split
    · exact List.nil_subset _
    · exact List.Subset.refl _
  · intro x r a
    unfold rewrite
    split
    · rename_i _ val
      exact (folded mode a _ val).symm
    · rfl

#print axioms skip
#print axioms folded
#print axioms transfer
#print axioms persistent
#print axioms correct
end Optimizer.Mir.Arithmetic.Constants

/- Scan until no additional destination can be made constant. Each
   changing round fills at least one hole in the finite definition table. -/
namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable (mode : Target) {E : Type} {p : Program E} {g : Graph} {u v : Table} {d : Reg}

abbrev visit (u : Table) (i : Inst E) := (analysis mode E).visit u i
def scan (xs : List (Inst E)) (u : Table) := xs.foldl (visit mode) u

def holes (p : Program E) (u : Table) :=
  (definitions (source p)).filter (fun d => (u d).isNone)

theorem visit_extend (u : Table) (i : Inst E) : extend u (visit mode u i) := by
  intro d k m
  simp only [visit, Analysis.visit, analysis, m]
  split <;> rfl

theorem scan_extend (xs : List (Inst E)) (u : Table) : extend u (scan mode xs u) := by
  induction xs generalizing u with
  | nil => exact .refl _
  | cons i xs ih => exact (visit_extend mode u i).trans (ih _)

theorem visit_at (u : Table) (i : Inst E) (h : destination i.op ≠ some d) :
    visit mode u i d = u d := by simp [visit, Analysis.visit, h]

theorem unchanged {xs : List (Inst E)}
    (out : d ∉ xs.filterMap (destination ∘ Inst.op)) (u : Table) : scan mode xs u d = u d := by
  induction xs generalizing u with
  | nil => rfl
  | cons i xs ih =>
    have miss : destination i.op ≠ some d :=
      fun h => out (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, h⟩)
    have outside : d ∉ xs.filterMap (destination ∘ Inst.op) := by
      intro m
      obtain ⟨j, mem, eq⟩ := List.mem_filterMap.mp m
      exact out (List.mem_filterMap.mpr ⟨_, List.mem_cons_of_mem _ mem, eq⟩)
    exact (ih outside _).trans (visit_at mode _ _ miss)

theorem fewer (p : Program E) (ext : extend u v) : (holes p v).Sublist (holes p u) := by
  unfold holes
  generalize definitions (source p) = ds
  induction ds with
  | nil => exact .slnil
  | cons d ds ih =>
    simp only [List.filter_cons]
    cases val : u d with
    | none =>
      simp only [Option.isNone_none, ↓reduceIte]; split
      · exact ih.cons_cons _
      · exact ih.cons _
    | some k => simp only [ext _ _ val, Option.isNone_some, Bool.false_eq_true, ↓reduceIte]; exact ih

theorem stable (p : Program E) (u : Table)
    (stopped : ¬(holes p (scan mode p.flatten u)).length < (holes p u).length) :
    scan mode p.flatten u = u := by
  have ext := scan_extend mode p.flatten u
  have sub := fewer p ext
  have same := sub.length_eq.mp (Nat.le_antisymm sub.length_le (Nat.le_of_not_gt stopped))
  funext d
  by_cases inside : d ∈ definitions (source p)
  · cases old : u d with
    | some k => exact ext d k old
    | none =>
      have hit : d ∈ holes p (scan mode p.flatten u) := by rw [same]; simp [holes, inside, old]
      exact Option.isNone_iff_eq_none.mp (List.mem_filter.mp hit).2
  · rw [definitions_eq] at inside
    exact unchanged mode inside _

def solve (p : Program E) (u : Table) : Table :=
  let next := scan mode p.flatten u
  if (holes p next).length < (holes p u).length then solve p next else u
termination_by (holes p u).length

theorem fixed (p : Program E) (u : Table) :
    scan mode p.flatten (solve mode p u) = solve mode p u := by
  induction u using solve.induct mode p with
  | case1 u v lt ih => rw [solve, if_pos lt]; exact ih
  | case2 u v done => rw [solve, if_neg done]; exact stable mode _ _ done

theorem solved (h : SSA g (source p)) (ok : Invariant g p (facts u)) :
    Invariant g p (facts (solve mode p u)) := by
  induction u using solve.induct mode p with
  | case1 u v lt ih =>
    rw [solve, if_pos lt]
    exact ih ((analysis mode E).scan_ok h ok (List.Subset.refl _))
  | case2 u v done => rw [solve, if_neg done]; exact ok

#print axioms scan_extend
#print axioms stable
#print axioms fixed
#print axioms solved
end Optimizer.Mir.Arithmetic.Constants
