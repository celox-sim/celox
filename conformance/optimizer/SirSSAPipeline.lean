import SirAlgebraic
import SirCaseChain
import SirGvn
import SirOptimization
import SirRedirect
import SirSccp

namespace Optimizer.Sir.Execution
open SSA Dce
variable {w : Nat → Nat} {x : Nat} {four : Bool} {sg : Nat → Bool}
  {s : Frame w} {xs : Code w}

theorem SSA.defined.used {k : Terminator} {a : SSA.Set}
    (ok : defined k xs a) (m : x ∈ xs.flatMap required) : after a xs x := by
  induction xs generalizing a with
  | nil => contradiction
  | cons i xs ih =>
    rw [after_cons]
    rcases List.mem_append.mp m with head | tail
    · exact .inl (.inl (ok.1 _ head))
    · exact ih ok.2 tail

theorem preserves_reg (explicit : ∀ i ∈ xs, (info i).readsAll = false)
    (absent : x ∉ written xs) :
    (body four sg xs s).2.1.regs x = s.regs x := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    have sep : (info i).dst ≠ some x := fun dst => absent
      (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, dst⟩)
    have same := keeps four sg s i (explicit _ List.mem_cons_self) sep
    have reg : (execute four sg i s).2.1.regs x = s.regs x := by
      simpa [val] using same
    have disjoint : x ∉ written xs := by
      intro mem
      obtain ⟨j, hj, eq⟩ := List.mem_filterMap.mp mem
      exact absent (List.mem_filterMap.mpr ⟨_, List.mem_cons_of_mem _ hj, eq⟩)
    rw [body]
    generalize execute four sg i s = result at *
    obtain ⟨events, out, stop⟩ := result
    cases stop with
    | some => exact reg
    | none =>
      exact (ih (s := out) (fun _ m => explicit _ (List.mem_cons_of_mem _ m)) disjoint).trans reg

namespace CaseSplit.Decision

theorem used (c : Decision w x) : x ∈ c.code.flatMap required := by
  induction c with
  | compare op neg right =>
    cases right <;> simp [code, required, Alu.binary, info, pureDef]
  | unary a d c ih => rw [code, List.flatMap_append]; exact List.mem_append_left _ ih

theorem explicit (c : Decision w x) : ∀ i ∈ c.code, (info i).readsAll = false := by
  induction c with
  | compare op neg right =>
    cases right <;> simp [code, Alu.binary, info, pureDef]
  | unary a d c ih =>
    intro i m
    rcases List.mem_append.mp m with prev | last
    · exact ih i prev
    · cases List.mem_singleton.mp last; rfl

theorem untouched (c : Decision w x) {r : Nat} (ok : r ∉ written c.code) (s : Frame w) :
    (c.run s).regs r = s.regs r := by
  have keep := preserves_reg (four := true) (sg := fun _ => false) (s := s) c.explicit ok
  rwa [evaluate] at keep

theorem picked (c : Decision w x) (s : Frame w) (yes no : Edge) :
    choose (.branch c.dst.reg yes no) (c.run s) =
      .inl (if c.test.taken (s.regs x) then yes else no) := by
  simp only [choose, c.dst.raw, c.value, result, Test.taken, bne_iff_ne, ite_not]

#print axioms SSA.defined.used
#print axioms preserves_reg
#print axioms used
#print axioms explicit
#print axioms untouched
#print axioms picked
end CaseSplit.Decision
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Predicate
open SSA Dce Plane Projected Alu
variable {w : Nat → Nat} {sign : Nat → Bool} {four : Bool} {n k : Nat}
  {v : Word n} {f : Bool}

theorem Matches.convert (h : Matches f v) (e : n = k) :
    Matches f (toTwoState k v) := by
  subst k
  simp [Matches, Clear, toTwoState, show v.mask = 0 from h.1, ← h.2]

theorem Matches.invert (h : Matches (!f) v) (e : k = 1) : Matches f (logicNot k v) := by
  subst k
  obtain ⟨clear, val⟩ := h
  simp only [Clear] at clear
  cases f <;> simp [Matches, Clear, logicNot, clear] at val ⊢ <;> simp [val]

namespace Row

def conversion (d x : Nat) : Row w sign four where
  src := unary w d x (toTwoState (w d))
  next := fun t => copies w t d x
  edit := fun _ => unary w d x (toTwoState (w d))
  dst := fun _ => rfl
  uses := fun _ => List.Subset.refl _
  same := fun _ _ _ => rfl
  predicts := by
    intro t s ok r dst f hit
    obtain rfl := Option.some.inj dst
    simp only [copies, same_width, Bool.and_eq_true, beq_iff_eq] at hit
    simp only [unary_value, write, ↓reduceDIte]
    exact (ok _ _ hit.2).convert hit.1.symm

def negate (d x : Nat) (known : Bool) (fit : w d = 1) : Row w sign four where
  src := unary w d x (logicNot (w d))
  next := fun t f => known && t x (!f)
  edit := fun _ => unary w d x (logicNot (w d))
  dst := fun _ => rfl
  uses := fun _ => List.Subset.refl _
  same := fun _ _ _ => rfl
  predicts := by
    intro t s ok r dst f hit
    obtain rfl := Option.some.inj dst
    simp only [unary_value, write, ↓reduceDIte]
    exact (ok _ _ (Bool.and_eq_true_iff.mp hit).2).invert fit

#print axioms Matches.convert
#print axioms Matches.invert
#print axioms conversion
#print axioms negate
end Row
end Optimizer.Sir.Execution.Predicate

namespace Optimizer.Sir.Execution.Predicate
open SSA Dce Plane
variable {w : Nat → Nat} {sign : Nat → Bool} {four : Bool}
  {k : Terminator} {a : SSA.Set} {t : Env} {u : FiniteUnit}

def original (rows : List (Row w sign four)) := rows.map Row.src

def run : List (Row w sign four) → Env → Code w
  | [], _ => []
  | row :: rows, t => row.edit t :: run rows (row.advance t)

theorem defs (rows : List (Row w sign four)) (t : Env) :
    written (run rows t) = written (original rows) := by
  induction rows generalizing t with
  | nil => rfl
  | cons row xs ih =>
    simp only [run, original, List.map_cons, written, List.filterMap_cons, row.dst]
    unfold written original at ih
    rw [ih]

theorem uses {rows : List (Row w sign four)} (h : defined k (original rows) a) (t : Env) :
    defined k (run rows t) a := by
  induction rows generalizing a t with
  | nil => exact h
  | cons row xs ih =>
    simp only [run, defined, row.dst]
    exact ⟨fun _ m => h.1 _ (row.uses t m), ih h.2 _⟩

theorem body_ok {rows : List (Row u.code.width u.code.signed four)}
    {s : Frame u.code.width} (m : Certificate u four)
    (read : Copies.Explicit u) (scope : Scoped k (original rows) a)
    (sub : original rows ⊆ instructions u)
    (live : ScopedEnv t a) (ok : Correct t s) (safe : Safe m.mark s a) :
    body four u.code.signed (run rows t) s = body four u.code.signed (original rows) s ∧
    (let out := body four u.code.signed (original rows) s
     out.2.2 = none → Safe m.mark out.2.1 (after a (original rows)) ∧ Correct t out.2.1) := by
  induction rows generalizing a t s with
  | nil =>
    rw [show original ([] : List (Row u.code.width u.code.signed four)) = [] from rfl, after_nil]
    exact ⟨rfl, fun _ => ⟨safe, ok⟩⟩
  | cons row xs ih =>
    have hit : row.src ∈ instructions u := sub List.mem_cons_self
    have eq : original (row :: xs) = row.src :: original xs := rfl
    rw [eq] at scope ⊢
    obtain ⟨correct, inScope⟩ := row.step scope (read _ hit) ok live
    obtain ⟨same, final⟩ := ih scope.tail (fun _ m => sub (List.mem_cons_of_mem _ m))
      inScope correct (m.next read scope safe hit)
    simp only [run, body, row.same _ _ ok, after_cons]
    generalize he : execute four u.code.signed row.src s = step at *
    obtain ⟨events, v, status⟩ := step
    cases status with
    | some => exact ⟨rfl, by simp⟩
    | none =>
      simp only at same final ⊢
      rw [same]
      refine ⟨rfl, fun stop => ⟨(final stop).1, ?_⟩⟩
      exact fun _ _ mem => (final stop).2 _ _ (Bool.or_eq_true_iff.mpr (.inl mem))

#print axioms defs
#print axioms uses
#print axioms body_ok
end Optimizer.Sir.Execution.Predicate

namespace Optimizer.Sir.Execution.Predicate
open SSA Plane Dce

structure Layout (u : FiniteUnit) (four : Bool) where
  cert : Certificate u four
  rows : Nat → List (Row u.code.width u.code.signed four)
  source : ∀ pc b, u.code.blocks pc = some b → original (rows pc) = b.instructions

namespace Layout

def basic (u : FiniteUnit) (four : Bool) : Layout u four where
  cert := analyze u four
  rows := fun pc => ((u.code.blocks pc).map
    fun b => b.instructions.map (Row.basic u.code.signed four)).getD []
  source := by
    intro pc b hb
    simp [original, hb, List.map_map, Function.comp_def]

variable {u : FiniteUnit} {four : Bool} {pc : Nat} {b : Block u.code.width}
    {s : Frame u.code.width} (l : Layout u four)

def plan : BlockMap u where
  code := fun i => run (l.rows i) (proven u l.cert.mark i)
  defs := by intro i t ht; rw [Predicate.defs, l.source _ _ ht]
  valid := by
    intro i t ht h
    rw [← l.source _ _ ht] at h
    exact uses h _

def rel (i : Nat) (s : Frame u.code.width) (j : Nat) (v : Frame u.code.width) :=
  i = j ∧ s = v ∧ Ready u l.cert.mark i s ∧ Safe l.cert.mark s (available u i (params u i))

theorem finish_ok (h : Valid u) (hb : u.code.blocks pc = some b)
    (pre : Safe l.cert.mark s (after (available u pc b.params) b.instructions))
    (facts : Ready u l.cert.mark pc s) :
    ControlRel l.rel (finish u.code b.term s) (finish u.code b.term s) := by
  have holds : Holds u l.cert.mark pc s := fun r f m => facts r f (Bool.or_eq_true_iff.mpr (.inr m))
  simp only [finish]
  cases picked : choose b.term s with
  | inr => exact .exit _ rfl
  | inl e =>
    obtain ⟨t, ht, _⟩ := FiniteUnit.target_block hb (choose_mem picked)
    simp only [ht, Option.bind_some]
    cases tr : transfer s t.params e.args s with
    | none => exact .exit _ rfl
    | some next =>
      refine .go ⟨rfl, rfl, start h l.cert hb picked ht pre holds tr, ?_⟩
      simp only [params, ht, Option.map_some, Option.getD_some]
      exact l.cert.enter h hb (choose_mem picked) ht pre tr

theorem trace (h : Valid u) (read : Copies.Explicit u) :
    Related (lower four u.code) (lower four l.plan.apply.code) := by
  refine ⟨l.rel, by simp [lower, signature, BlockMap.apply, BlockMap.unit, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl _
    exact ⟨rfl, rfl, ready u _ _, l.cert.start _⟩
  rintro pc s _ _ ⟨rfl, rfl, facts, pre⟩
  simp only [lower, BlockMap.apply, l.plan.finish_eq]
  simp only [BlockMap.unit]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl, .exit _ rfl⟩
  | some b =>
    have scope := h.scope hb
    have sub := FiniteUnit.rows_subset hb (fun _ b => b.instructions)
    change b.instructions ⊆ instructions u at sub
    rw [← l.source _ _ hb] at scope sub
    simp only [params, hb, Option.map_some, Option.getD_some] at pre
    have live : ScopedEnv (proven u l.cert.mark pc) (available u pc b.params) :=
      fun _ _ mem => accessible h hb mem
    obtain ⟨same, carry⟩ := body_ok l.cert read scope sub live facts pre
    rw [l.source _ _ hb] at same carry
    simp only [Option.map_some, plan, same]
    refine ⟨trivial, ?_⟩
    cases stop : (body four u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ rfl
    | none => exact l.finish_ok h hb (carry stop).1 (carry stop).2

def optimize : FiniteUnit :=
  if (instructions u).any (fun i => (info i).readsAll) then u else Dce.apply l.plan.apply

theorem sound (h : Valid u) :
    Related (lower four u.code) (lower four l.optimize.code) := by
  unfold optimize
  split
  · exact .refl _
  · rename_i clean
    have read : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    exact (l.trace h read).trans (Dce.unit_sound _ _)

theorem preserves (h : Valid u) : Valid l.optimize := by
  unfold optimize
  split
  · exact h
  · exact SSA.dce (l.plan.preserves h)

#print axioms plan
#print axioms finish_ok
#print axioms trace
#print axioms sound
#print axioms preserves
end Layout
end Optimizer.Sir.Execution.Predicate

/- Passes that use SSA dominance can be freely interleaved with passes
   whose behavioral proofs also cover programs without SSA. -/
namespace Optimizer.Sir.Execution.Optimization
open Context

inductive Pass where
  | phase (p : Phase)
  | propagateCopies
  | sccp (bit : Nat → Bool)
  | dominatedMux

def storeLoadForwarding (limit : Nat) (permit : Forwarding.Allow) : List Pass :=
  [.phase (.unit (.storeForward limit permit)), .propagateCopies]

structure Program (α : Type) where
  units : Context.Code α
  valid : ∀ a, SSA.Valid (units a)

namespace Context
variable {α V : Type} (c : Context α)

def pass (four : Bool) (p : Program α) : Pass → Program α
  | .phase stage => ⟨c.step four p.units stage, c.valid four [stage] p.valid⟩
  | .propagateCopies =>
    ⟨fun a => Copies.optimize (p.valid a), fun a => Copies.preserves (p.valid a)⟩
  | .sccp bit =>
    ⟨fun a => (Sccp.Layout.basic (p.units a) four bit).optimize Sccp.fifo,
     fun a => (Sccp.Layout.basic (p.units a) four bit).preserves Sccp.fifo (p.valid a)⟩
  | .dominatedMux =>
    ⟨fun a => (Predicate.Layout.basic (p.units a) four).optimize,
     fun a => (Predicate.Layout.basic (p.units a) four).preserves (p.valid a)⟩

def optimize (four : Bool) (passes : List Pass) (p : Program α) :=
  passes.foldl (c.pass four) p

theorem pass_sound (four : Bool) (readout : List (Nat → Cell) → V)
    (p : Program α) (stage : Pass) :
    Equivalent four (c.view readout) (c.program p.units)
      (c.program (c.pass four p stage).units) := by
  cases stage with
  | phase phase => exact c.step_sound four readout _ phase
  | propagateCopies =>
    exact equivalent_of_units c.roots _ _ four _ fun a => Copies.sound (p.valid a) four
  | sccp bit =>
    exact equivalent_of_units c.roots _ _ four _ fun a =>
      (Sccp.Layout.basic (p.units a) four bit).sound Sccp.fifo (p.valid a)
  | dominatedMux =>
    exact equivalent_of_units c.roots _ _ four _ fun a =>
      (Predicate.Layout.basic (p.units a) four).sound (p.valid a)

theorem all_inputs (four : Bool) (readout : List (Nat → Cell) → V)
    (passes : List Pass) (p : Program α) :
    Equivalent four (c.view readout) (c.program p.units)
      (c.program (c.optimize four passes p).units) := by
  intro m inputs
  induction passes generalizing p with
  | nil => rfl
  | cons stage rest ih =>
    exact (c.pass_sound four readout p stage m inputs).trans (ih (c.pass four p stage))

theorem forwarding (four : Bool) (readout : List (Nat → Cell) → V)
    (limit : Nat) (permit : Forwarding.Allow) (p : Program α) :
    Equivalent four (c.view readout) (c.program p.units)
      (c.program (c.optimize four (storeLoadForwarding limit permit) p).units) :=
  c.all_inputs four readout _ p

#print axioms pass_sound
#print axioms all_inputs
#print axioms forwarding
end Context
end Optimizer.Sir.Execution.Optimization
