import SirLogic
import SirSSACheck
import SirSSAPipeline

namespace Optimizer.Sir.Execution.CaseSplit
open SSA Dce
variable {w : Nat → Nat} {x : Nat}

/-- The code before the test may include loads, stores and calls.
    Such code can supply a fact but cannot itself be skipped. -/
structure Site (w : Nat → Nat) (x : Nat) where
  params : List Nat
  before : Code w
  cond : Decision w x
  yes : Edge
  no : Edge

namespace Site
variable (d : Site w x)

def block : Block w :=
  ⟨d.params, d.before ++ d.cond.code, .branch d.cond.dst.reg d.yes d.no⟩

def hit := if d.cond.test.equalEdge then d.yes else d.no

def miss := if d.cond.test.equalEdge then d.no else d.yes

theorem miss_mem : d.miss ∈ successors d.block.term := by
  unfold miss
  split <;> simp [block, successors]

def gives (known : Bool) (k : BitVec (w x)) (j : Nat) :=
  d.cond.test.allow known && d.cond.test.value == k && d.yes.target != d.no.target &&
    j == d.hit.target && decide (x ∉ written d.cond.code)

theorem selector {a : SSA.Set} (ok : defined d.block.term d.block.instructions a) :
    after a d.block.instructions x :=
  ok.used (by rw [block, List.flatMap_append]; exact List.mem_append_right _ d.cond.used)

theorem identifies {known : Bool} {k : BitVec (w x)} {e : Edge}
    (h : d.gives known k e.target) (v : Frame w)
    (picked : choose d.block.term (d.cond.run v) = .inl e)
    (safe : known → ((d.cond.run v).regs x).mask = 0) :
    (d.cond.run v).regs x = ⟨k,0⟩ := by
  simp only [gives, Bool.and_eq_true, beq_iff_eq, bne_iff_ne, decide_eq_true_eq] at h
  obtain ⟨⟨⟨⟨allowed, rfl⟩, ne⟩, eq⟩, keep⟩ := h
  rw [d.cond.untouched keep v] at safe ⊢
  change choose (.branch _ _ _) _ = _ at picked
  rw [Decision.picked, Sum.inl.injEq] at picked
  subst e
  apply (d.cond.test.establishes _ safe allowed).mp
  unfold hit at eq
  cases hx : d.cond.test.taken (v.regs x) <;> cases hy : d.cond.test.equalEdge <;>
    simp [hx, hy, ne, Ne.symm ne] at eq ⊢

theorem after_body {four : Bool} {sg : Nat → Bool} {s : Frame w}
    (ok : (body four sg d.block.instructions s).2.2 = none) :
    (body four sg d.block.instructions s).2.1 =
      d.cond.run (body four sg d.before s).2.1 := by
  simp only [block, body_append] at *
  generalize body four sg d.before s = out at *
  obtain ⟨events, v, stop⟩ := out
  cases stop with
  | some => contradiction
  | none => simp [Decision.evaluate]

variable {u : FiniteUnit} {four : Bool} {i : Nat} {e : Edge}
  {s t : Frame u.code.width} {a : Site u.code.width x}

theorem establishes (found : u.code.blocks i = some a.block) (valid : Valid u)
    (read : Copies.Explicit u) (m : Plane.Certificate u four)
    (visit : Entered u four i s) (run : Took u four i s e t)
    {k : BitVec (u.code.width x)} (g : a.gives (m.mark x) k e.target) :
    (body four u.code.signed run.src.instructions s).2.1.regs x = ⟨k,0⟩ := by
  have eq := Option.some.inj (run.found.symm.trans found)
  have input := visit.safe valid read m
  simp only [Dce.params, run.found, Option.map_some, Option.getD_some] at input
  have post := m.body read (valid.scope run.found)
    (FiniteUnit.rows_subset run.found (fun _ b => b.instructions)) input run.done
  have avail := a.selector (valid.uses _ _ found)
  have safe := post x (by rw [eq]; exact avail)
  have picked := run.choice
  have done := run.done
  rw [eq] at done
  rw [eq, a.after_body done] at picked safe ⊢
  exact a.identifies g _ picked safe

#print axioms miss_mem
#print axioms selector
#print axioms identifies
#print axioms after_body
#print axioms establishes
end Site
end Optimizer.Sir.Execution.CaseSplit

/- Track one possible selector/constant pair at a time. Intersection
   at joins is universal over incoming edges. A visit to the entry
   never inherits facts from its back edges. -/
namespace Optimizer.Sir.Execution.CaseSplit
open SSA Dce
open BooleanFlow (Bits)

structure Layout (u : FiniteUnit) (four : Bool) (x : Nat) where
  m : Plane.Certificate u four
  tests : Nat → Option (Site u.code.width x)
  shape : ∀ pc d, tests pc = some d → u.code.blocks pc = some d.block

namespace Layout
variable {u : FiniteUnit} {four : Bool} {x : Nat} (l : Layout u four x)
    (k : BitVec (u.code.width x)) {i j : Nat}

def outgoing (a : Bits) (i j : Nat) :=
  decide (x ∉ params u j) &&
    ((l.tests i).any (fun d => d.gives (l.m.mark x) k j) ||
      (a i && (u.code.blocks i).any (fun b => decide (x ∉ written b.instructions))))

def update (a : Bits) (j : Nat) :=
  j != u.code.entry && u.keys.all (fun i =>
    decide (j ∉ edges u i) || l.outgoing k a i j)

theorem mono : BooleanFlow.Monotone (l.update k) := by
  intro a b inc j
  simp only [update, Bool.and_eq_true, List.all_eq_true, Bool.or_eq_true]
  rintro ⟨ne, pred⟩
  refine ⟨ne, fun i m => (pred i m).imp_right ?_⟩
  simp only [outgoing, Bool.and_eq_true, Bool.or_eq_true]
  exact fun h => ⟨h.1, h.2.imp_right (fun pair => ⟨inc i pair.1, pair.2⟩)⟩

def atEntry := BooleanFlow.solve u.keys true (l.update k)

def along := l.outgoing k (l.atEntry k)

theorem fixed (m : j ∈ u.keys) (hit : l.atEntry k j) :
    j ≠ u.code.entry ∧ ∀ i ∈ u.keys, j ∈ edges u i → l.along k i j := by
  have eq := congrFun (BooleanFlow.fixed (l.mono k) u.keys true) j
  change BooleanFlow.step _ _ _ (l.atEntry k) j = l.atEntry k j at eq
  rw [BooleanFlow.step, if_pos m, hit] at eq
  simp only [update, Bool.and_eq_true, bne_iff_ne, List.all_eq_true, Bool.or_eq_true,
    decide_eq_true_eq] at eq
  exact ⟨eq.1, fun i mem edge => (eq.2 i mem).resolve_left (fun no => no edge)⟩

variable {s t : Frame u.code.width} {e : Edge}

theorem next (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four i s)
    (run : Took u four i s e t) (prior : l.atEntry k i → s.regs x = ⟨k,0⟩)
    (hit : l.along k i e.target) : t.regs x = ⟨k,0⟩ := by
  simp only [along, outgoing, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq,
    params, run.target, Option.map_some, Option.getD_some, run.found] at hit
  have eq : t.regs x = (body four u.code.signed run.src.instructions s).2.1.regs x := by
    simpa [val] using Subst.transfer_keeps hit.1 run.move
  rw [eq]
  rcases hit.2 with proves | ⟨before, keeps⟩
  · cases found : l.tests i with
    | none => simp [found] at proves
    | some d =>
      simp only [found, Option.any_some] at proves
      exact Site.establishes (l.shape _ _ found) h read l.m visit run proves
  · have free : x ∉ written run.src.instructions := by simpa using keeps
    rw [preserves_reg (fun _ m => read _
      (FiniteUnit.rows_subset run.found (fun _ b => b.instructions) m)) free]
    exact prior before

theorem entry_value (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four i s)
    (hit : l.atEntry k i) : s.regs x = ⟨k,0⟩ := by
  induction visit with
  | start =>
    obtain ⟨b, hb⟩ := u.entry_block
    exact ((l.fixed k (u.covers _ _ hb) hit).1 rfl).elim
  | step pre run ih =>
    exact l.next k h read pre run ih ((l.fixed k (u.covers _ _ run.target) hit).2
      _ (u.covers _ _ run.found) run.edge)

theorem edge_value (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four i s)
    (run : Took u four i s e t) (hit : l.along k i e.target) : t.regs x = ⟨k,0⟩ :=
  l.next k h read visit run (l.entry_value k h read visit) hit

#print axioms mono
#print axioms fixed
#print axioms next
#print axioms entry_value
#print axioms edge_value
end Layout
end Optimizer.Sir.Execution.CaseSplit

namespace Optimizer.Sir.Execution.CaseSplit
open SSA Dce Shortcut

structure Walk (u : FiniteUnit) (x i : Nat) where
  dest : Nat
  tests : List (Test (u.code.width x))
  path : Trail u i dest
  follows : ∀ (four : Bool) (s : Frame u.code.width) (k : BitVec (u.code.width x)),
    s.regs x = ⟨k,0⟩ → (∀ c ∈ tests, c.value ≠ k) → ∃ v, Delay u four i s dest v

namespace Walk
variable {u : FiniteUnit} {x i j : Nat} {b : Block u.code.width} {e : Edge}

def stay (u : FiniteUnit) (x i : Nat) : Walk u x i :=
  ⟨i, [], .refl i, fun _ _ _ _ _ => ⟨_, .refl ..⟩⟩

theorem step {four : Bool} {s t : Frame u.code.width}
    (found : u.code.blocks i = some b) (args : e.args = [])
    (run : body four u.code.signed b.instructions s = ([], t, none))
    (choice : choose b.term t = .inl e) (link : FrameLink (visible u) s t)
    {v : Frame u.code.width} (later : Delay u four e.target t j v) :
    Delay u four i s j v := by
  obtain ⟨dst, ht, eq⟩ := FiniteUnit.target_block found (choose_mem choice)
  have empty : dst.params = [] := by simpa [args] using eq
  let took : Took u four i s e t :=
    ⟨b, dst, found, ht, by rw [run], by rw [run]; exact choice,
      by rw [run, empty, args]; rfl⟩
  exact .step took (by change (body _ _ b.instructions s).1 = []; rw [run]) link later

def jump (found : u.code.blocks i = some ⟨[], [], .jump ⟨j,[]⟩⟩)
    (rest : Walk u x j) : Walk u x i where
  dest := rest.dest
  tests := rest.tests
  path := .step found rfl (by intro r m; contradiction)
    (e := ⟨j,[]⟩) List.mem_cons_self rfl rest.path
  follows := by
    intro four s k known no
    obtain ⟨v, tail⟩ := rest.follows four s k known no
    exact ⟨_, step (e := ⟨j,[]⟩) found rfl rfl rfl (.refl _ _) tail⟩

variable {d : Site u.code.width x}

theorem chooses (s : Frame u.code.width) {k : BitVec (u.code.width x)}
    (known : s.regs x = ⟨k,0⟩) (ne : d.cond.test.value ≠ k) :
    choose d.block.term (d.cond.run s) = .inl d.miss := by
  change choose (.branch _ _ _) _ = _
  rw [d.cond.picked, known, d.cond.test.outcome, d.cond.test.exact _ rfl, if_neg (Ne.symm ne)]
  cases h : d.cond.test.equalEdge <;> simp [Site.miss, h]

def test (found : u.code.blocks i = some d.block) (empty : d.params = [])
    (pure : d.before = []) (args : d.miss.args = []) (hidden : Hidden u d.block)
    (keep : x ∉ written d.cond.code) (rest : Walk u x d.miss.target) : Walk u x i where
  dest := rest.dest
  tests := d.cond.test :: rest.tests
  path := .step found empty hidden d.miss_mem args rest.path
  follows := by
    intro four s k known no
    have same := d.cond.untouched keep s
    obtain ⟨v, tail⟩ := rest.follows four (d.cond.run s) k (same.trans known)
      (fun _ m => no _ (List.mem_cons_of_mem _ m))
    refine ⟨_, step found args ?_ (chooses s known (no _ List.mem_cons_self)) ?_ tail⟩
    · simp [Site.block, pure, Decision.evaluate]
    · refine ⟨(d.cond.world s).symm, fun r m => (d.cond.untouched ?_ s).symm⟩
      exact fun mem => hidden _ (by simpa [Site.block, pure] using mem) m

#print axioms step
#print axioms jump
#print axioms chooses
#print axioms test
end Walk
end Optimizer.Sir.Execution.CaseSplit

namespace Optimizer.Sir.Execution.CaseSplit
open SSA Shortcut Projected
variable {u : FiniteUnit} {four : Bool} {x : Nat}

def isolated (u : FiniteUnit) (b : Block u.code.width) :=
  (written b.instructions).all fun r => decide (r ∉ nonlocalUses u)

theorem isolated_iff (b : Block u.code.width) : isolated u b ↔ Hidden u b := by
  simp [isolated, Hidden, visible]

namespace Layout
variable (l : Layout u four x)

def skippable (d : Site u.code.width x) :=
  d.cond.test.allow (l.m.mark x) && d.params.isEmpty && d.before.isEmpty &&
    d.yes.args.isEmpty && d.no.args.isEmpty && isolated u d.block &&
    decide (x ∉ written d.cond.code)

theorem parts {d : Site u.code.width x} (ok : l.skippable d) :
    d.params = [] ∧ d.before = [] ∧ d.miss.args = [] ∧ Hidden u d.block ∧
    x ∉ written d.cond.code := by
  simp only [skippable, Bool.and_eq_true, List.isEmpty_iff, isolated_iff, decide_eq_true_eq] at ok
  obtain ⟨⟨⟨⟨⟨⟨_, empty⟩, pure⟩, yes⟩, no⟩, hidden⟩, keep⟩ := ok
  exact ⟨empty, pure, by unfold Site.miss; split <;> assumption, hidden, keep⟩

/-- The search limit is an optimizer cost bound. A cut at any intermediate
    point of a chain is still a correct transformation, even in a cycle. -/
def walk : Nat → (i : Nat) → Walk u x i
  | 0, _ => Walk.stay ..
  | budget+1, i =>
    match found : l.tests i with
    | some d =>
      if ok : l.skippable d then
        have facts := l.parts ok
        Walk.test (l.shape _ _ found) facts.1 facts.2.1 facts.2.2.1 facts.2.2.2.1 facts.2.2.2.2
          (walk budget d.miss.target)
      else Walk.stay ..
    | none =>
      match h : u.code.blocks i with
      | some ⟨[], [], .jump ⟨j,[]⟩⟩ => Walk.jump h (walk budget j)
      | _ => Walk.stay ..

def candidates := u.keys.filterMap (fun i => (l.tests i).map (fun d => d.cond.test.value))

def route (i : Nat) (e : Edge) (steps : Walk u x e.target) (prior : List (Test (u.code.width x))) :
    Route u four i e :=
  let known := l.candidates.find? fun k => l.along k i e.target
  match found : known with
  | none => keep ..
  | some k =>
    if present : casePresent (positions k 0 (prior ++ steps.tests)) prior.length then keep ..
    else
      { dest := steps.dest
        staticPath := steps.path
        follows := by
          intro h read s t visit run
          have hit : l.along k i e.target := List.find?_some (p := fun k => l.along k i e.target) found
          apply steps.follows four t k (l.edge_value k h read visit run hit)
          have ne := (no_later k (prior ++ steps.tests) prior.length).mp
            (Bool.eq_false_iff.mpr present)
          simpa using ne }

def plan (budget : Nat) : Plan u four := fun i e =>
  let steps := l.walk budget e.target
  if e.args.isEmpty && !steps.tests.isEmpty && steps.dest != e.target then
    l.route i e steps []
  else keep ..

def optimize := Shortcut.optimize (l.plan u.keys.length)

theorem sound (h : SSA.Valid u) :
    Aligned Eq (lower four u.code) (lower four l.optimize.code) :=
  Shortcut.sound _ h

theorem preserves (h : SSA.Valid u) : SSA.Valid l.optimize :=
  Shortcut.preserves _ h

#print axioms isolated_iff
#print axioms walk
#print axioms route
#print axioms sound
#print axioms preserves
end Layout
end Optimizer.Sir.Execution.CaseSplit

/- Typed case blocks and ordinary blocks can be freely interleaved.
   Lowering produces both SIR and the structural index of its decisions.
   No input-specific facts have to be supplied with a unit. -/
namespace Optimizer.Sir.Execution.CaseSplit
open SSA
abbrev Node (w : Nat → Nat) (x : Nat) := Block w ⊕ Site w x

def code {w : Nat → Nat} {x : Nat} (sg : Nat → Bool) (entry : Nat)
    (nodes : Nat → Option (Node w x)) : ExecutionUnit :=
  ⟨w, sg, entry, fun pc => (nodes pc).map (Sum.elim id Site.block)⟩

structure Source where
  width : Nat → Nat
  selector : Nat
  sign : Nat → Bool
  entry : Nat
  nodes : Nat → Option (Node width selector)
  keys : List Nat
  complete : ∀ i v, nodes i = some v → i ∈ keys
  cfg : validCFG (code sign entry nodes)

namespace Source
variable (p : Source)

def unit : FiniteUnit where
  code := CaseSplit.code p.sign p.entry p.nodes
  keys := p.keys
  covers := by
    intro i b hb
    obtain ⟨_, ho, _⟩ := Option.map_eq_some_iff.mp hb
    exact p.complete _ _ ho
  valid := p.cfg

def layout (four : Bool) : Layout p.unit four p.selector where
  m := Plane.analyze p.unit four
  tests := fun i => (p.nodes i).bind Sum.getRight?
  shape := by
    intro i d found
    simp only [unit, code]
    cases h : p.nodes i with
    | none => simp [h] at found
    | some n =>
      cases n with
      | inl => simp [h, Sum.getRight?] at found
      | inr c =>
        simp [h, Sum.getRight?] at found
        cases found; rfl

def optimize (four : Bool) := (p.layout four).optimize

theorem all_inputs {α V : Type} (four : Bool) (view : Memory → V) (roots : Roots α)
    (units : α → Source) (h : ∀ i, SSA.Valid (units i).unit) :
    Equivalent four view (roots.map fun i => (units i).unit.code)
      (roots.map fun i => ((units i).optimize four).code) :=
  Shortcut.all_inputs roots _ h
    (fun i => ((units i).layout four).plan (units i).keys.length) view

#print axioms layout
#print axioms all_inputs
end Source
end Optimizer.Sir.Execution.CaseSplit

namespace Optimizer.Sir.Execution.CaseSplit.Examples
open SSA
private def widths (r : Nat) := if r ≤ 1 ∨ r = 4 then 2 else 1

private def source (convert : Bool) : Site widths 0 :=
  let c := Decision.compare (w := widths) (x := 0) .logical false false 1 1 rfl
    (by decide) ⟨2,rfl⟩
  ⟨[], [.load 0 0 0], if convert then .unary .convert ⟨3,rfl⟩ c else c, ⟨1,[]⟩, ⟨3,[]⟩⟩

private def other (value : BitVec 2) : Site widths 0 :=
  ⟨[], [], .compare .caseEq false true value 4 rfl (by decide) ⟨5,rfl⟩, ⟨4,[]⟩, ⟨5,[]⟩⟩

/-- Block 1 logs a match then rejoins the next test via an empty jump.
    On the false edge from entry the next decision is still required. -/
private def graph (convert live : Bool) (value : BitVec 2) : Source where
  width := widths
  selector := 0
  sign := fun _ => false
  entry := 0
  nodes := fun i => match i with
    | 0 => some (.inr (source convert))
    | 1 => some (.inl ⟨[], [.runtimeEvent 1 [0]], .jump ⟨2,[]⟩⟩)
    | 2 => some (.inl ⟨[], [], .jump ⟨3,[]⟩⟩)
    | 3 => some (.inr (other value))
    | 4 => some (.inl ⟨[], [.runtimeEvent 2 [0]], .ret⟩)
    | 5 => some (.inl ⟨[], [.runtimeEvent 3 (if live then [5] else [0])], .ret⟩)
    | _ => none
  keys := [0,1,2,3,4,5]
  complete := by intro i v h; split at h <;> simp_all
  cfg := by
    refine ⟨⟨_, _, rfl⟩, ?_⟩
    intro i ps t hb e he
    simp only [Execution.layout, code] at hb
    split at hb <;> simp at hb
    all_goals
      rcases hb with ⟨rfl, rfl⟩
      simp only [source, other, Site.block, successors,
        List.mem_cons, List.not_mem_nil, or_false] at he
    all_goals
      first
      | contradiction
      | subst e; exact ⟨_, _, rfl, rfl⟩
      | rcases he with rfl | rfl <;> exact ⟨_, _, rfl, rfl⟩

private def destination (p : Source) (four : Bool) :=
  ((p.layout four).plan p.keys.length 1 ⟨2,[]⟩).dest

theorem matched : destination (graph true false 2) true = 5 := by decide +kernel
theorem masked : destination (graph false false 2) true = 2 := by decide +kernel
theorem clear : destination (graph false false 2) false = 5 := by decide +kernel
theorem needed : destination (graph true true 2) true = 2 := by decide +kernel
theorem duplicate : destination (graph true false 1) true = 2 := by decide +kernel

theorem legal : SSA.Valid (graph true false 2).unit := check_iff.mp (by decide +kernel)

theorem pruned : ((graph true false 2).optimize true).keys = [0,1,3,4,5] := by decide +kernel

theorem visible_event :
    (((graph true false 2).optimize true).code.blocks 1).map
      (fun b => (b.instructions.map (fun i => (Dce.info i).uses), successors b.term |>.map Edge.target))
       = some ([[0]], [5]) := by decide +kernel

#print axioms legal
#print axioms pruned
#print axioms visible_event
#print axioms matched
#print axioms masked
#print axioms clear
#print axioms needed
#print axioms duplicate
end Optimizer.Sir.Execution.CaseSplit.Examples

namespace Optimizer.Sir.Execution.Predicate.Examples
private def w (_ : Nat) := 1
private def off (_ : Nat) := false

/-- Block 1 is reachable only from the true edge. Block 2 joins
    the two arms. The same condition appears under a parameter and
    under its original name. -/
private def graph : FiniteUnit where
  code := ⟨w, off, 0, fun pc => match pc with
    | 0 => some ⟨[], [.load 0 0 0, .imm 1 ⟨1,0⟩, .imm 2 ⟨0,0⟩],
        .branch 0 ⟨1,[0]⟩ ⟨2,[]⟩⟩
    | 1 => some ⟨[3], [.localOp (.mux 4 3 1 2 rfl rfl), .localOp (.mux 5 0 1 2 rfl rfl),
        .runtimeEvent 0 [4,5]], .jump ⟨2,[]⟩⟩
    | 2 => some ⟨[], [.localOp (.mux 6 0 1 2 rfl rfl), .runtimeEvent 1 [6]], .ret⟩
    | _ => none⟩
  keys := [0,1,2]
  covers := by
    intro pc b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_, _, rfl⟩, ?_⟩
    intro pc ps t hit e he
    simp only [layout] at hit
    split at hit <;> simp at hit
    · rcases hit with ⟨rfl, rfl⟩
      simp [successors] at he
      rcases he with rfl | rfl <;> exact ⟨_, _, rfl, rfl⟩
    · rcases hit with ⟨rfl, rfl⟩
      simp [successors] at he
      subst e; exact ⟨_, _, rfl, rfl⟩
    · rcases hit with ⟨rfl, rfl⟩
      contradiction

private def copies (four : Bool) (pc : Nat) : List Nat :=
  ((Layout.basic graph four).plan.code pc).filterMap (fun
    | .localOp (.ident _ x) => some x
    | _ => none)

theorem dynamic : copies true 1 = [] ∧ copies true 2 = [] := by decide +kernel
theorem arms : copies false 1 = [1,1] ∧ copies false 2 = [] := by decide +kernel

#print axioms dynamic
#print axioms arms
end Optimizer.Sir.Execution.Predicate.Examples

namespace Optimizer.Sir.Execution.Forwarding.Examples
open Dce

private def max64 := 2^64 - 1
private def w (_ : Nat) := 8
private def off (_ : Nat) := false
private def permit (_ _ : Nat) := true
private def zero : Memory := fun _ _ => ⟨false, false⟩

theorem edges :
    let t := put max64 (put max64 [] 0 8 0) 8 8 1
    find max64 t 0 8 = some ⟨0,8,0⟩ ∧
    find max64 t 11 4 = some ⟨8,8,1⟩ ∧
    find max64 (put max64 t 6 4 2) 2 2 = none ∧
    find max64 (put max64 t 6 4 2) 12 2 = none ∧
    find max64 (put max64 t max64 1 1) 0 1 = none ∧
    find max64 [⟨max64-1,2,4⟩] (max64-1) 2 = none := by decide

private def forward (four : Bool) (limit : Nat) (xs : Code w) :=
  let f := scan four limit permit w off
  f.run f.empty xs

private def sequence : Code w :=
  [.imm 8 ⟨0,1⟩, .observedStore 7 10 8 8 (by decide) [] [3],
    .load 5 7 10, .localOp (.ident 4 5), .runtimeEvent 4 [4]]

private def events (four : Bool) (xs : Code w) :=
  (body four off xs (initial w zero)).1

theorem mask_only :
    events true (forward true 255 sequence) = [.capture [3], .site 4 [⟨8,0,1⟩]] ∧
    events false (forward false 255 sequence) = [.site 4 [⟨8,0,0⟩]] :=
  ⟨rfl, rfl⟩

private def isCopy (xs : Code w) :=
  match xs[2]? with
  | some (.localOp (.ident 5 8)) => true
  | _ => false

theorem active :
    isCopy (forward true 255 sequence) = true ∧
    isCopy (forward false 255 sequence) = true ∧
    isCopy (forward true 17 sequence) = false :=
  ⟨rfl, rfl, rfl⟩

/-- A lower-numbered consumer comes before the definition in layout.
    The alias must reach the use and the block argument through both links. -/
private def test : FiniteUnit where
  code := ⟨w, off, 2, fun pc => match pc with
    | 2 => some ⟨[], sequence, .jump ⟨0,[4]⟩⟩
    | 0 => some ⟨[2], [.runtimeEvent 6 [4,2]], .ret⟩
    | _ => none⟩
  keys := [0,2]
  covers := by
    intro pc b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_, _, rfl⟩, ?_⟩
    intro pc ps t hit e he
    simp only [layout] at hit
    split at hit <;> simp at hit
    · rcases hit with ⟨rfl, rfl⟩
      simp [successors] at he
      subst e
      exact ⟨_, _, rfl, rfl⟩
    · rcases hit with ⟨rfl, rfl⟩
      contradiction

private def unit := (rule 255 permit true).apply test

theorem reversed :
    Copies.root unit 4 = 8 ∧
    Copies.root unit 5 = 8 ∧
    Copies.root unit 2 = 2 :=
  ⟨rfl, rfl, rfl⟩

private theorem ssa : SSA.Valid test := by
  constructor
  · intro pc h
    rcases (show pc = 0 ∨ pc = 2 by simpa [test] using h) with rfl | rfl
    · exact ⟨_, .step .start (by decide)⟩
    · exact ⟨_, .start⟩
  · change List.Nodup [2,8,5,4]
    decide
  · intro pc b hb
    have dominated : SSA.dominates test 2 0 := by
      intro path visit
      cases visit with
      | @step src path _ _ edge =>
        have p : src = 2 := by
          simp only [SSA.edges, test] at edge
          split at edge <;> simp_all [successors]
        simp [p]
    have old : SSA.available test 0 [2] 4 :=
      .inr ⟨2, ⟨[], sequence, .jump ⟨0,[4]⟩⟩, rfl, by decide, dominated,
        .inr (by change 4 ∈ [8,5,4]; decide)⟩
    simp only [test] at hb
    split at hb
    · cases hb
      simp [sequence, SSA.defined, SSA.required, info, effect, pureDef,
        SSA.termUses, Projected.controlUses, successors]
    · cases hb
      have arg : SSA.available test 0 [2] 2 := .inl List.mem_cons_self
      simp [SSA.defined, SSA.required, info, effect, old, arg,
        SSA.termUses, Projected.controlUses, successors]
    · contradiction

private def optimized := Copies.optimize (preserves 255 permit true ssa)

theorem reaches_consumer :
    ((optimized.code.blocks 0).map fun b => b.instructions.map (fun i => (info i).uses)) =
      some [[8,2]] ∧
    ((optimized.code.blocks 2).map fun b => SSA.termUses b.term) = some [8] ∧
    ((optimized.code.blocks 2).map fun b => SSA.written b.instructions) = some [8] :=
  by decide +kernel

#print axioms reaches_consumer
#print axioms edges
#print axioms mask_only
#print axioms active
#print axioms reversed
end Optimizer.Sir.Execution.Forwarding.Examples
