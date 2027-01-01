import SirPlane
import SirSSACheck
import SirSccpQueue

namespace Optimizer.Sir.Execution.SSA
open Projected
variable {u : FiniteUnit} {i j d src pc r : Nat}

def predecessors (u : FiniteUnit) (d : Nat) := u.keys.filter fun i => decide (d ∈ edges u i)

@[simp] theorem mem_predecessors : i ∈ predecessors u d ↔ d ∈ edges u i := by
  simp only [predecessors, List.mem_filter, decide_eq_true_eq]
  refine ⟨And.right, fun m => ⟨?_, m⟩⟩
  obtain ⟨b, hb⟩ := (located m).1
  exact u.covers _ _ hb

/-- The first edge into the dominated region starts at src and ends at d.
    Other incoming edges are backedges inside the same region. -/
structure Gate (u : FiniteUnit) (src d : Nat) : Prop where
  outside : ¬inside u d src
  enters : ∀ i, d ∈ edges u i → i = src ∨ inside u d i

def guard (u : FiniteUnit) (src d pc : Nat) :=
  edgeDominates (src == d) (inside u d src) (inside u d pc)
    ((predecessors u d).map fun p => (p == src, inside u d p))

theorem guarded : guard u src d pc ↔ Gate u src d ∧ inside u d pc := by
  simp only [guard, edge_dominates, Bool.and_eq_true, Bool.not_eq_true',
    List.all_eq_true, List.mem_map, forall_exists_index, and_imp, forall_apply_eq_imp_iff₂,
    mem_predecessors, Bool.or_eq_true, beq_iff_eq, beq_eq_false_iff_ne]
  constructor
  · rintro ⟨⟨⟨_, no⟩, hit⟩, pred⟩
    exact ⟨⟨Bool.eq_false_iff.mp no, pred⟩, hit⟩
  · rintro ⟨g, hit⟩
    refine ⟨⟨⟨?_, Bool.eq_false_iff.mpr g.outside⟩, hit⟩, g.enters⟩
    rintro rfl
    exact g.outside (inside_iff.mpr (.inl rfl))

theorem Gate.not_entry (g : Gate u src d) : ¬inside u d u.code.entry := by
  intro mem
  rcases inside_iff.mp mem with rfl | dom
  · apply g.outside
    apply inside_iff.mpr
    by_cases eq : u.code.entry = src
    · exact .inl eq
    · right
      intro path p
      clear g
      induction p with
      | start => contradiction
      | @step k _ _ _ _ ih =>
        by_cases first : u.code.entry = k
        · exact List.mem_cons.mpr (.inl first)
        · exact List.mem_cons_of_mem _ (ih first)
  · exact List.not_mem_nil (dom _ .start)

theorem Gate.previous (g : Gate u src d) (insideJ : inside u d j) (edge : j ∈ edges u i) :
    (i = src ∧ j = d) ∨ inside u d i := by
  by_cases eq : d = j
  · subst j
    exact (g.enters _ edge).imp_left fun h => ⟨h, rfl⟩
  · exact .inr (inside_prev insideJ eq edge)

theorem Gate.dominates (g : Gate u src d) (member : inside u d i) : dominates u src i := by
  intro path p
  induction p with
  | start => exact (g.not_entry member).elim
  | step _ edge ih =>
    rcases g.previous member edge with ⟨rfl, _⟩ | old
    · exact List.mem_cons_self
    · exact List.mem_cons_of_mem _ (ih old)

#print axioms guarded
#print axioms Gate.not_entry
#print axioms Gate.previous
#print axioms Gate.dominates
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution

namespace Predicate
open SSA Plane
open BooleanFlow (Bits)

def Matches (truth : Bool) {n : Nat} (x : Word n) :=
  Clear x ∧ decide (x.payload ≠ 0) = truth

def dest (flag : Bool) (yes no : Edge) := if flag then yes.target else no.target

def claims (k : Terminator) (r : Nat) (truth : Bool) (d : Nat) :=
  match k with
  | .branch x yes no => x == r && yes.target != no.target && dest truth yes no == d
  | _ => false

variable {u : FiniteUnit} {r src d pc : Nat} {k : Terminator} {truth : Bool}
  {b t : Block u.code.width} {e : Edge} {s v : Frame u.code.width} {four : Bool}

theorem control (h : claims k r truth d) : r ∈ termUses k := by
  cases k with
  | branch =>
    simp [claims] at h
    exact List.mem_append_left _ (List.mem_singleton.mpr h.1.1.symm)
  | _ => contradiction

theorem taken (h : claims k r truth e.target) (picked : choose k s = .inl e)
    (ok : Clear (s.regs r)) : Matches truth (s.regs r) := by
  refine ⟨ok, ?_⟩
  cases k with
  | branch x yes no =>
    simp [claims] at h
    obtain ⟨⟨rfl, ne⟩, eq⟩ := h
    simp only [choose, Sum.inl.injEq] at picked
    subst e
    cases truth <;> simp only [dest, Bool.false_eq_true, ↓reduceIte] at eq <;>
      split at eq <;> simp_all
  | _ => contradiction

def proofAt (u : FiniteUnit) (pc r : Nat) (truth : Bool) (src : Nat) (k : Terminator) :=
  (successors k).any fun e => claims k r truth e.target && guard u src e.target pc

def known (u : FiniteUnit) (mark : Bits) (pc r : Nat) (truth : Bool) :=
  mark r && (u.rows fun src b => [proofAt u pc r truth src b.term]).any id

theorem known_iff {mark : Bits} :
    known u mark pc r truth ↔ mark r ∧
      ∃ i b, u.code.blocks i = some b ∧ ∃ e ∈ successors b.term,
        claims b.term r truth e.target ∧ Gate u i e.target ∧ inside u e.target pc := by
  simp only [known, Bool.and_eq_true, List.any_eq_true, id_eq, exists_eq_right]
  simp only [FiniteUnit.mem_rows, List.mem_singleton, eq_comm (a := true),
    proofAt, List.any_eq_true, Bool.and_eq_true, guarded]

theorem earlier (h : Valid u) (hb : u.code.blocks pc = some b) {mark : Bits}
    (ok : known u mark pc r truth) : prior u pc r := by
  obtain ⟨_, _, _, hs, _, _, test, gate, zone⟩ := known_iff.mp ok
  exact h.earlier hs hb (gate.dominates zone) ((h.uses _ _ hs).terminal r (control test))

def Holds (u : FiniteUnit) (mark : Bits) (pc : Nat) (s : Frame u.code.width) :=
  ∀ r flag, known u mark pc r flag → Matches flag (s.regs r)

theorem initial (u : FiniteUnit) (mark : Bits) (s : Frame u.code.width) :
    Holds u mark u.code.entry s := by
  intro r flag fact
  obtain ⟨_, _, _, _, _, _, _, gate, mem⟩ := known_iff.mp fact
  exact False.elim (gate.not_entry mem)

theorem incoming (h : Valid u) (m : Certificate u four) (hb : u.code.blocks pc = some b)
    (picked : choose b.term s = .inl e) (ht : u.code.blocks e.target = some t)
    (pre : Safe m.mark s (after (available u pc b.params) b.instructions))
    (facts : Holds u m.mark pc s) (tr : transfer s t.params e.args s = some v) :
    Holds u m.mark e.target v := by
  intro r f atTarget
  rw [Subst.value_congr (Matches f) (Subst.transfer_keeps (h.fresh_params ht
    (earlier h ht atTarget)) tr)]
  obtain ⟨marked, src, c, hc, target, mem, test, gate, inZone⟩ := known_iff.mp atTarget
  rcases gate.previous inZone (edge_in hb (choose_mem picked)) with ⟨rfl, eq⟩ | already
  · rw [hb] at hc; cases hc
    rw [← eq] at test
    exact taken test picked (pre _ ((h.uses _ _ hb).terminal _ (control test)) marked)
  · exact facts _ _ (known_iff.mpr ⟨marked, _, _, hc, _, mem, test, gate, already⟩)

#print axioms taken
#print axioms known_iff
#print axioms earlier
#print axioms initial
#print axioms incoming
end Predicate
end Optimizer.Sir.Execution

/- Values that cross block boundaries. A shortcut may skip pure
   instructions whose results have no users outside their own block. -/
namespace Optimizer.Sir.Execution
open SSA Dce
variable {w : Nat → Nat} {a b : SSA.Set} {xs : Code w} {k : Terminator}
  {u : FiniteUnit} {pc : Nat} {block : Block u.code.width}

def nonlocalUses (u : FiniteUnit) := u.rows fun _ b => Sccp.external b

def visible (u : FiniteUnit) : SSA.Set := fun r => r ∈ nonlocalUses u

def Hidden (u : FiniteUnit) (b : Block u.code.width) :=
  ∀ r ∈ written b.instructions, ¬ visible u r

def reads (k : Terminator) (xs : Code w) :=
  xs.flatMap required ++ termUses k

theorem SSA.Scoped.restrict (scope : Scoped k xs a)
    (keep : ∀ r ∈ reads k xs, r ∉ written xs → a r → b r) : defined k xs b := by
  induction xs generalizing a b with
  | nil =>
    exact fun r m => keep r (by simpa [reads] using m) (by simp [written]) (scope.uses r m)
  | cons i xs ih =>
    refine ⟨?_, ih scope.tail ?_⟩
    · intro r m
      apply keep r (List.mem_append_left _ (List.mem_append_left _ m)) _ (scope.uses.1 _ m)
      exact fun mem => scope.fresh _ mem (scope.uses.1 _ m)
    · intro r m absent ready
      by_cases dst : (info i).dst = some r
      · exact .inr dst
      · apply Or.inl
        apply keep _ _ _ (ready.resolve_right dst)
        · simp only [reads, List.flatMap_cons, List.append_assoc]
          exact List.mem_append_right _ m
        · simp [written, List.mem_filterMap, dst] at absent ⊢
          grind

theorem external_only (h : Valid u) (hb : u.code.blocks pc = some block) :
    defined block.term block.instructions (visible u) := by
  apply (h.scope hb).restrict
  intro r m absent _
  exact FiniteUnit.rows_subset hb (fun _ b => Sccp.external b)
    (List.mem_filter.mpr ⟨m, decide_eq_true absent⟩)

#print axioms SSA.Scoped.restrict
#print axioms external_only
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution
open Dce SSA
variable {w : Nat → Nat} {a b : SSA.Set} {s t : Frame w} {i : Instruction w}

structure FrameLink (a : SSA.Set) (s t : Frame w) : Prop where
  world : s.world = t.world
  regs : ∀ r, a r → s.regs r = t.regs r

def ResultLink (a : SSA.Set) (x y : Outcome w) :=
  x.1 = y.1 ∧ x.2.2 = y.2.2 ∧ FrameLink a x.2.1 y.2.1

namespace FrameLink
theorem refl (a : SSA.Set) (s : Frame w) : FrameLink a s s :=
  ⟨rfl, fun _ _ => rfl⟩

theorem sub (h : FrameLink a s t) (le : ∀ r, b r → a r) : FrameLink b s t :=
  ⟨h.world, fun _ m => h.regs _ (le _ m)⟩

theorem assign (h : FrameLink a s t) (d : Nat) (x : Word (w d)) :
    FrameLink (fun r => a r ∨ some d = some r) (write id s d x) (write id t d x) := by
  refine ⟨h.world, ?_⟩
  rintro r (old | hit)
  · simp [write, h.regs _ old]
  · obtain rfl := Option.some.inj hit
    simp [write]

theorem setMemory (h : FrameLink a s t) (m : Memory) :
    FrameLink (fun r => a r ∨ none = some r) {s with world := m} {t with world := m} :=
  ⟨rfl, by rintro r (old | bad); exact h.regs _ old; contradiction⟩

theorem operands_eq (h : FrameLink a s t) {args : List Nat} (ready : ∀ r ∈ args, a r) :
    operands s args = operands t args :=
  List.map_congr_left fun r hr => by simp [h.regs _ (ready r hr)]

theorem response (h : FrameLink a s t) {dst : Option Nat} (out : Response w dst) :
    ResultLink (fun r => a r ∨ dst = some r) (respond s out) (respond t out) := by
  cases dst with
  | none => exact ⟨rfl,rfl,h.setMemory _⟩
  | some d =>
    have updated : FrameLink a {s with world := out.world} {t with world := out.world} := ⟨rfl,h.regs⟩
    exact ⟨rfl, rfl, updated.assign d _⟩

private theorem zero (m : Memory) (x o : Nat) (v : Nat → Cell) : store m x o 0 v = m := by
  funext addr bit
  simp [store]
  omega

theorem step (h : FrameLink a s t) (ready : ∀ r ∈ required i, a r)
    (read : (info i).readsAll = false) (four : Bool) (sg : Nat → Bool) :
    ResultLink (afterDef a i) (execute four sg i s) (execute four sg i t) := by
  have inputs := fun r m => h.regs r (ready r m)
  cases i with
  | runtimeEvent _ args =>
    simp only [execute, h.operands_eq (args := args) ready]
    exact ⟨rfl, rfl, h.sub (by rintro r (m | bad); exact m; contradiction)⟩
  | effect _ args =>
    simp only [execute, h.world, h.operands_eq (args := args) ready]
    exact h.response _
  | pureOp _ args =>
    simp only [execute, h.world, h.operands_eq (args := args) ready]
    exact ⟨rfl, rfl, h.assign _ _⟩
  | store _ _ n src | observedStore _ _ n src =>
    cases n with
    | zero => simp only [execute, h.world, zero]; exact ⟨rfl, rfl, h.setMemory _⟩
    | succ =>
      simp only [execute, h.world, inputs src List.mem_cons_self]
      exact ⟨rfl, rfl, h.setMemory _⟩
  | commit => simp only [execute, h.world]; exact ⟨rfl, rfl, h.setMemory _⟩
  | imm => exact ⟨rfl, rfl, h.assign _ _⟩
  | load => simp only [execute, h.world]; exact ⟨rfl, rfl, h.assign _ _⟩
  | normalizeConditional d c x =>
    simp only [execute, inputs x List.mem_cons_self, inputs c (by simp [required, info, pureDef])]
    exact ⟨rfl, rfl, h.assign _ _⟩
  | localOp op =>
    cases op with
    | mux d c y n =>
      simp only [execute, Sir.step, inputs c List.mem_cons_self,
        inputs y (by simp [required, info, pureDef]), inputs n (by simp [required, info, pureDef])]
      exact ⟨rfl, rfl, h.assign _ _⟩
    | ident d x =>
      simp only [execute, Sir.step, inputs x List.mem_cons_self]
      exact ⟨rfl, rfl, h.assign _ _⟩
    | other extra =>
      cases extra with
      | chain d x | masked d x =>
        simp only [execute, Sir.step, extraStep, inputs x List.mem_cons_self]
        exact ⟨rfl, rfl, h.assign _ _⟩
      | region => contradiction

#print axioms assign
#print axioms response
#print axioms step
end FrameLink
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.FrameLink
open Dce SSA
variable {w : Nat → Nat} {a b : SSA.Set} {s t : Frame w} {xs : Code w} {k : Terminator}

theorem same_body (h : FrameLink a s t) (ok : defined k xs a)
    (read : ∀ i ∈ xs, (info i).readsAll = false) (four : Bool) (sg : Nat → Bool) :
    let p := body four sg xs s
    let q := body four sg xs t
    p.1 = q.1 ∧ p.2.2 = q.2.2 ∧ p.2.1.world = q.2.1.world ∧
      (p.2.2 = none → FrameLink (after a xs) p.2.1 q.2.1) := by
  induction xs generalizing s t a with
  | nil => rw [after_nil]; exact ⟨rfl, rfl, h.world, fun _ => h⟩
  | cons i xs ih =>
    obtain ⟨events, stop, state⟩ := h.step ok.1 (read i List.mem_cons_self) four sg
    have rest := ih state ok.2 (fun _ m => read _ (List.mem_cons_of_mem _ m))
    rw [after_cons, body, body]
    generalize execute four sg i s = l, execute four sg i t = r at *
    obtain ⟨es, p, status⟩ := l
    obtain ⟨fs, q, mode⟩ := r
    simp only at events stop
    subst fs mode
    cases status with
    | some => exact ⟨rfl, rfl, state.world, by simp⟩
    | none =>
      simp only at rest ⊢
      exact ⟨congrArg (es ++ ·) rest.1, rest.2⟩

theorem chosen (h : FrameLink a s t) (uses : ∀ r ∈ termUses k, a r) :
    choose k t = choose k s := by
  cases k with
  | branch r =>
    simp only [choose, h.regs r (uses r (List.mem_append_left _ List.mem_cons_self))]
  | switch r =>
    simp only [choose, h.regs r (uses r (List.mem_append_left _ List.mem_cons_self))]
  | _ => rfl

theorem edge_ok {args ps : List Nat} {l r : Frame w} (h : FrameLink a s t)
    (ok : ∀ x ∈ args, a x) (acc : FrameLink b l r) :
    Option.Rel (FrameLink b) (transfer s ps args l) (transfer t ps args r) := by
  induction ps generalizing args l r with
  | nil =>
    cases args
    · exact .some acc
    · exact .none
  | cons p ps ih =>
    cases args with
    | nil => exact .none
    | cons x xs =>
      simp only [transfer, h.regs x (ok _ List.mem_cons_self)]
      split
      · exact ih (fun _ m => ok _ (List.mem_cons_of_mem _ m))
          ((acc.assign _ _).sub (fun _ m => .inl m))
      · exact .none

#print axioms same_body
#print axioms chosen
#print axioms edge_ok
end Optimizer.Sir.Execution.FrameLink

namespace Optimizer.Sir.Execution
open SSA Dce Plane
variable {u : FiniteUnit} {four : Bool} {pc : Nat} {e : Edge}
  {s t : Frame u.code.width} {b : Block u.code.width}

structure Took (u : FiniteUnit) (four : Bool) (pc : Nat) (s : Frame u.code.width)
    (e : Edge) (t : Frame u.code.width) where
  src : Block u.code.width
  dst : Block u.code.width
  found : u.code.blocks pc = some src
  target : u.code.blocks e.target = some dst
  done : (body four u.code.signed src.instructions s).2.2 = none
  choice : choose src.term (body four u.code.signed src.instructions s).2.1 = .inl e
  move : transfer (body four u.code.signed src.instructions s).2.1 dst.params e.args
    (body four u.code.signed src.instructions s).2.1 = some t

inductive Entered (u : FiniteUnit) (four : Bool) : Nat → Frame u.code.width → Prop where
  | start (m : Memory) (seed : Seed) : Entered u four u.code.entry (preload u.code.width m seed)
  | step {i s e t} (before : Entered u four i s) (run : Took u four i s e t) :
      Entered u four e.target t

theorem Took.edge (p : Took u four pc s e t) : e.target ∈ edges u pc :=
  edge_in p.found (choose_mem p.choice)

theorem Took.run (p : Took u four pc s e t) :
    (lower four u.code).runBlock pc s =
      ((body four u.code.signed p.src.instructions s).1, .go e.target t) := by
  simp only [lower, p.found, p.done, finish, p.choice, p.target, Option.bind_some, p.move]

theorem Plane.Certificate.body {xs : Code u.code.width} {k : Terminator} {a : SSA.Set}
    (m : Certificate u four) (read : Copies.Explicit u) (scope : Scoped k xs a)
    (sub : xs ⊆ instructions u) (pre : Safe m.mark s a)
    (ok : (body four u.code.signed xs s).2.2 = none) :
    Safe m.mark (body four u.code.signed xs s).2.1 (after a xs) := by
  induction xs generalizing s a with
  | nil => rw [after_nil]; exact pre
  | cons i xs ih =>
    have mid := m.next read scope pre (sub List.mem_cons_self)
    rw [Execution.body, after_cons]
    rw [Execution.body] at ok
    generalize execute four u.code.signed i s = step at *
    obtain ⟨es, v, code⟩ := step
    cases code with
    | some => contradiction
    | none => exact ih scope.tail (fun _ hit => sub (List.mem_cons_of_mem _ hit)) mid ok

theorem Entered.safe (visit : Entered u four pc s) (h : Valid u) (read : Copies.Explicit u)
    (m : Certificate u four) : Safe m.mark s (available u pc (params u pc)) := by
  induction visit with
  | start => exact m.start _
  | step _ run ih =>
    simp only [params, run.found, Option.map_some, Option.getD_some] at ih
    simp only [params, run.target, Option.map_some, Option.getD_some]
    have post := m.body read (h.scope run.found)
      (FiniteUnit.rows_subset run.found (fun _ b => b.instructions)) ih run.done
    exact m.enter h run.found (choose_mem run.choice) run.target post run.move

#print axioms Took.run
#print axioms Plane.Certificate.body
#print axioms Entered.safe
end Optimizer.Sir.Execution

/- A branch predicate can also be available under a fresh parameter
   name. Check every incoming edge and exclude the caller's entry. -/
namespace Optimizer.Sir.Execution.Predicate
open SSA Plane
open Dce (params)
open BooleanFlow (Bits)

variable {u : FiniteUnit} {pc p : Nat} {flag : Bool} {mark : Bits} {four : Bool}
  {b t : Block u.code.width} {e : Edge} {s v : Frame u.code.width}

def inspect (ps : List Nat) (pc p : Nat) (flag : Bool) (mark : Bits) (k : Terminator) :=
  (successors k).all fun e =>
    e.target != pc || (ps.zip e.args).all fun pair =>
      pair.1 != p || (mark pair.2 && claims k pair.2 flag pc)

def argument (u : FiniteUnit) (mark : Bits) (pc p : Nat) (flag : Bool) :=
  pc != u.code.entry && decide (p ∈ params u pc) &&
    (u.rows fun _ b => [inspect (params u pc) pc p flag mark b.term]).all id

theorem parameter (hb : u.code.blocks pc = some b)
    (mem : argument u mark pc p flag) : p ∈ b.params := by
  have h := (Bool.and_eq_true_iff.mp (Bool.and_eq_true_iff.mp mem).1).2
  simpa only [params, hb, Option.map_some, Option.getD_some, decide_eq_true_eq] using h

theorem argument_value (h : Valid u) (m : Certificate u four)
    (hb : u.code.blocks pc = some b) (picked : choose b.term s = .inl e)
    (ht : u.code.blocks e.target = some t)
    (pre : Safe m.mark s (after (available u pc b.params) b.instructions))
    (tr : transfer s t.params e.args s = some v) (fact : argument u m.mark e.target p flag) :
    Matches flag (v.regs p) := by
  obtain ⟨x, pair, eq⟩ := transfer_param tr (parameter ht fact)
  rw [Subst.value_congr (Matches flag) eq]
  have all := (Bool.and_eq_true_iff.mp fact).2
  have atSrc : inspect (params u e.target) e.target p flag m.mark b.term :=
    List.all_eq_true.mp all _ (FiniteUnit.rows_subset hb _ List.mem_cons_self)
  simp only [params, ht, Option.map_some, Option.getD_some, inspect, List.all_eq_true,
    Prod.forall, Bool.or_eq_true, Bool.and_eq_true, bne_iff_ne] at atSrc
  have ok := ((atSrc _ (choose_mem picked)).resolve_left (fun ne => ne rfl) p x
    pair).resolve_left (fun ne => ne rfl)
  exact taken ok.2 picked (pre _ ((h.uses _ _ hb).terminal x (control ok.2)) ok.1)

def proven (u : FiniteUnit) (mark : Bits) (pc r : Nat) (flag : Bool) :=
  argument u mark pc r flag || known u mark pc r flag

def Ready (u : FiniteUnit) (mark : Bits) (pc : Nat) (s : Frame u.code.width) :=
  ∀ r flag, proven u mark pc r flag → Matches flag (s.regs r)

theorem ready (u : FiniteUnit) (mark : Bits) (s : Frame u.code.width) : Ready u mark u.code.entry s := by
  intro r f fact
  exact initial u mark s _ _ ((Bool.or_eq_true_iff.mp fact).resolve_left (by simp [argument]))

theorem start (h : Valid u) (m : Certificate u four) (hb : u.code.blocks pc = some b)
    (picked : choose b.term s = .inl e) (ht : u.code.blocks e.target = some t)
    (pre : Safe m.mark s (after (available u pc b.params) b.instructions))
    (facts : Holds u m.mark pc s) (tr : transfer s t.params e.args s = some v) :
    Ready u m.mark e.target v := by
  intro r f atTarget
  rcases Bool.or_eq_true_iff.mp atTarget with param | old
  · exact argument_value h m hb picked ht pre tr param
  · exact incoming h m hb picked ht pre facts tr r f old

theorem accessible (h : Valid u) (hb : u.code.blocks pc = some b) (mem : proven u mark pc p flag) :
    available u pc b.params p :=
  (Bool.or_eq_true_iff.mp mem).imp (parameter hb) (earlier h hb)

#print axioms argument_value
#print axioms ready
#print axioms start
#print axioms accessible
end Optimizer.Sir.Execution.Predicate
