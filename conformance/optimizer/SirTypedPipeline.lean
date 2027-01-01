import SirCaseThread
import SirDiamond
import SirGvn
import SirHoist
import SirInPlace
import SirJoinPredicate
import SirLatePass
import SirMotion
import SirOutcomeSSA
import SirPack
import SirSSACheck
import SirSSAPipeline

/- A stage with extra instruction syntax refers to the current program.
   Its layout cannot accidentally describe a preceding version. -/
namespace Optimizer.Sir.Execution.Optimization
variable {α V : Type}

inductive Stage (four : Bool) (p : Program α) where
  | mergeConcat (keys : ∀ a, (p.units a).keys.Nodup) (scan : α → Packing.Policy four)
  | foldConcat (l : ∀ a, Typed.Layout (p.units a) four) (act : Packing.Action)
  | joins (l : ∀ a, Typed.Layout (p.units a) four) (queue : VectorQueue.Policy)
      (want : α → Nat → Nat → Bool)
  | inlineJumps (tags : α → Bypass.Types)
  | hoist (policies : α → Hoist.Policy)
  | compressPhi (edits : ∀ a, Option (OutcomePhi.Step (p.units a) four))
  | branchifyLocal (keys : ∀ a, (p.units a).keys.Nodup) (scan : α → Branchify.Policy four)
  | diamonds (keys : ∀ a, (p.units a).keys.Nodup) (scan : α → Diamond.Policy four)
  | passes (xs : List Pass)
  | threadCases (selector : α → Nat)
      (l : ∀ a, CaseSplit.Layout (p.units a) four (selector a))
  | gvn (l : ∀ a, Typed.Layout (p.units a) four) (mark : α → Nat → Bool)
  | sccp (l : ∀ a, Sccp.Layout (p.units a)) (mode : ∀ a, (l a).four = four)
      (queue : VectorQueue.Policy)
  | dominatedMux (l : ∀ a, Predicate.Layout (p.units a) four)

namespace Context
variable (c : Context α) {four : Bool} {p q : Program α}

def applyStage (p : Program α) : Stage four p → Program α
  | .mergeConcat keys scan =>
    let unit := fun a => (⟨p.units a,p.valid a,keys a⟩ : Packing.Input)
    ⟨fun a => Packing.optimize (scan a) (unit a),
      fun a => (Packing.result_ok (scan a) (unit a)).1⟩
  | .foldConcat l act =>
    ⟨fun a => (Packing.rewrite (l a) act).run (p.valid a),
      fun a => (Packing.sound (l a) act (p.valid a)).2⟩
  | .joins l queue want =>
    ⟨fun a => Motion.optimize (l a) queue (want a) (p.valid a),
      fun a => (Motion.result (l a) queue (want a) (p.valid a)).1⟩
  | .inlineJumps tags =>
    ⟨fun a => Bypass.optimize (tags a) (p.units a), fun a => (Bypass.preserves (tags a) (p.valid a)).1⟩
  | .hoist policies =>
    ⟨fun a => Hoist.Batch.optimize (policies a) (p.units a),
      fun a => (Hoist.Batch.result (policies a) _ (p.valid a) four).1⟩
  | .compressPhi edits =>
    ⟨fun a => OutcomePhi.optimize (p.units a) (edits a),fun a => OutcomePhi.valid (p.valid a) (edits a)⟩
  | .branchifyLocal keys scan =>
    let run := fun a => Branchify.optimize (scan a) ⟨p.units a,p.valid a,keys a⟩
    ⟨fun a => (run a).unit, fun a => (run a).valid⟩
  | .diamonds keys scan =>
    let run := fun a => Diamond.Source.optimize (scan a) ⟨p.units a,p.valid a,keys a⟩
    ⟨fun a => (run a).unit, fun a => (run a).valid⟩
  | .passes xs => c.optimize four xs p
  | .threadCases _ l => ⟨fun a => (l a).optimize, fun a => (l a).preserves (p.valid a)⟩
  | .gvn l mark =>
    ⟨fun a => (l a).gvn (mark a) (p.valid a), fun a => (l a).preserves (mark a) (p.valid a)⟩
  | .sccp l _ queue =>
    ⟨fun a => (l a).optimize queue, fun a => (l a).preserves queue (p.valid a)⟩
  | .dominatedMux l => ⟨fun a => (l a).optimize, fun a => (l a).preserves (p.valid a)⟩

theorem stage_sound (stage : Stage four p) (readout : List (Nat → Cell) → V) :
    Equivalent four (c.view readout) (c.program p.units)
      (c.program (c.applyStage p stage).units) := by
  cases stage with
  | mergeConcat keys scan =>
    exact Packing.all_inputs c.roots (fun a => ⟨p.units a,p.valid a,keys a⟩) scan _
  | foldConcat l act =>
    exact equivalent_of_units c.roots _ _ _ _ fun a => (Packing.sound (l a) act (p.valid a)).1
  | joins l queue want =>
    exact equivalent_of_units c.roots _ _ _ _ fun a => (Motion.result (l a) queue (want a) (p.valid a)).2
  | inlineJumps tags => exact Bypass.all_inputs c.roots p.units p.valid tags _ _
  | hoist policies => exact Hoist.Batch.all_inputs c.roots p.units p.valid policies four _
  | compressPhi edits => exact OutcomePhi.all_inputs c.roots p.units edits _
  | branchifyLocal keys scan =>
    exact Branchify.all_inputs c.roots (fun a => ⟨p.units a,p.valid a,keys a⟩) scan _
  | diamonds keys scan =>
    exact Diamond.Source.all_inputs c.roots (fun a => ⟨p.units a,p.valid a,keys a⟩) scan _
  | passes xs => exact c.all_inputs four _ xs p
  | threadCases selector l =>
    exact Shortcut.all_inputs c.roots p.units p.valid
      (fun a => (l a).plan (p.units a).keys.length) _
  | gvn l mark =>
    exact equivalent_of_units c.roots _ _ _ _ fun a => (l a).sound (mark a) (p.valid a)
  | sccp l mode queue =>
    apply equivalent_of_units c.roots
    intro a
    change Related _ (lower _ ((l a).optimize queue).code)
    rw [← mode a]
    exact (l a).sound queue (p.valid a)
  | dominatedMux l =>
    exact equivalent_of_units c.roots _ _ _ _ fun a => (l a).sound (p.valid a)

inductive Schedule (c : Context α) (four : Bool) : Program α → Program α → Type where
  | done (p : Program α) : Schedule c four p p
  | next {p q : Program α} (op : Stage four p) (rest : Schedule c four (c.applyStage p op) q) :
      Schedule c four p q

theorem schedule_sound (readout : List (Nat → Cell) → V) (xs : Schedule c four p q) :
    Equivalent four (c.view readout) (c.program p.units) (c.program q.units) := by
  intro m inputs
  induction xs with
  | done => rfl
  | next op _ ih => exact (c.stage_sound op readout m inputs).trans ih

#print axioms stage_sound
#print axioms schedule_sound
end Context
end Optimizer.Sir.Execution.Optimization

namespace Optimizer.Sir.Execution

theorem RelatedOn.signature {u v : Executable} {r : WorldRel} (h : RelatedOn r u v) :
    u.params = v.params := by
  obtain ⟨_,sim⟩ := h
  exact sim.params

theorem Aligned.signature {u v : Executable} {r : WorldRel} (h : Aligned r u v) :
    u.params = v.params := by
  obtain ⟨_,sim⟩ := h
  exact sim.params

theorem Packed.signature {u v : Executable} (h : Packed u v) :
    u.params = v.params := h.aligned.signature

namespace Optimization.Context
variable {α : Type} (c : Context α) (four : Bool)

theorem step_signature (u : Code α) (phase : Phase) (a : α) :
    signature (u a).code = signature (c.step four u phase a).code := by
  cases phase with
  | unit stage => exact RelatedOn.signature (Pipeline.unit_sound four stage (u a))
  | deadStores =>
    exact RelatedOn.signature
      ((c.image u).unit_sound four (c.comb a) (u a) (List.mem_map_of_mem (c.complete a)))
  | workingStores config =>
    simp only [step,working]
    split
    · rename_i ok
      exact RelatedOn.signature
        (Working.unit_sound four (List.all_eq_true.mp (Bool.and_eq_true_iff.mp ok).2 a (c.complete a)))
    · rfl
  | roundTrip slot =>
    simp only [step, guarded]
    split
    · rename_i ok
      exact RelatedOn.signature
        (RoundTrip.unit_sound four (List.all_eq_true.mp ok.2 a (c.complete a)))
    · rfl
  | forward slot choose =>
    simp only [step, guarded]
    split
    · rename_i ok
      exact RelatedOn.signature
        (Publication.Inline.unit_sound four slot choose (u a)
          (List.all_eq_true.mp ok.2 a (c.complete a)))
    · rfl

theorem pass_signature (p : Program α) (stage : Pass) (a : α) :
    signature (p.units a).code = signature ((c.pass four p stage).units a).code := by
  cases stage with
  | phase phase => exact c.step_signature four _ phase a
  | propagateCopies => exact RelatedOn.signature (Copies.sound (p.valid a) four)
  | sccp bit =>
    exact RelatedOn.signature
      ((Sccp.Layout.basic (p.units a) four bit).sound Sccp.fifo (p.valid a))
  | dominatedMux => exact RelatedOn.signature ((Predicate.Layout.basic (p.units a) four).sound (p.valid a))

theorem optimize_signature (p : Program α) (passes : List Pass) (a : α) :
    signature (p.units a).code = signature ((c.optimize four passes p).units a).code := by
  induction passes generalizing p with
  | nil => rfl
  | cons x xs ih => exact (c.pass_signature four p x a).trans (ih _)

variable {four} {p q : Program α}

theorem stage_signature (stage : Stage four p) (a : α) :
    signature (p.units a).code = signature ((c.applyStage p stage).units a).code := by
  cases stage with
  | mergeConcat keys scan =>
    exact (Packing.result_ok (scan a) ⟨p.units a,p.valid a,keys a⟩).2.signature
  | foldConcat l act => exact RelatedOn.signature (Packing.sound (l a) act (p.valid a)).1
  | joins l queue want => exact RelatedOn.signature (Motion.result (l a) queue (want a) (p.valid a)).2
  | inlineJumps tags => exact (Bypass.sound (tags a) (p.valid a) four).signature
  | hoist policies =>
    exact RelatedOn.signature (Hoist.Batch.result (policies a) _ (p.valid a) four).2.1
  | compressPhi edits => exact RelatedOn.signature (OutcomePhi.sound (edits a))
  | branchifyLocal keys scan =>
    exact (Branchify.sound (scan a) ⟨p.units a,p.valid a,keys a⟩).signature.symm
  | diamonds keys scan =>
    let s : Diamond.Source := ⟨p.units a,p.valid a,keys a⟩
    exact (Diamond.Source.correct (scan a) s.size s).1.signature
  | passes xs => exact c.optimize_signature four p xs a
  | threadCases _ l => exact ((l a).sound (p.valid a)).signature
  | gvn l mark => exact RelatedOn.signature ((l a).sound (mark a) (p.valid a))
  | sccp l _ queue => exact RelatedOn.signature ((l a).sound queue (p.valid a))
  | dominatedMux l => exact RelatedOn.signature ((l a).sound (p.valid a))

/-- This also checks every unit outside the selected schedule roots.
    Even unused caller parameters retain their positions and names. -/
theorem schedule_signature (xs : Schedule c four p q) (a : α) :
    signature (p.units a).code = signature (q.units a).code := by
  induction xs with
  | done => rfl
  | next op _ ih => exact (c.stage_signature op a).trans ih

theorem correct {V : Type} (view : List (Nat → Cell) → V) (xs : Schedule c four p q) :
    (∀ a, signature (p.units a).code = signature (q.units a).code ∧ SSA.Valid (q.units a)) ∧
    Equivalent four (c.view view) (c.program p.units) (c.program q.units) :=
  ⟨fun a => ⟨c.schedule_signature xs a, q.valid a⟩, c.schedule_sound view xs⟩

end Optimization.Context

#print axioms Optimization.Context.schedule_signature
#print axioms Optimization.Context.correct
end Optimizer.Sir.Execution

/- Process activations share memory. A continuation can start from
   any caller-supplied frame on a subsequent invocation. The process
   builder only selects control simplification and dead definitions. -/
namespace Optimizer.Sir.Execution.Process
open Projected Optimization
variable {α V : Type} {four : Bool}

abbrev Checked := {u : FiniteUnit // SSA.Valid u}

structure Edit (four : Bool) (u : Checked) where
  result : Checked
  trace : Aligned Eq (lower four u.val.code) (lower four result.val.code)

def keep (u : Checked) : Edit four u :=
  ⟨u, RelatedOn.aligned (Related.refl _)⟩

def clean (u : Checked) : Edit four u :=
  ⟨⟨Dce.apply u.val, SSA.dce u.property⟩, (Dce.unit_sound _ _).aligned⟩

/-- The effects of every control round use the current unit, including any
    preceding round or stage. A report describes the control decisions of
    that round. We prove safety even if any change flag was inaccurate. -/
structure Report where
  propagated : Bool
  dominated : Bool
  threaded : Bool

structure Round (α : Type) (four : Bool) where
  arithmetic : α → ∀ u, Typed.Layout u four
  queue : VectorQueue.Policy
  predicates : α → ∀ u, Predicate.Layout u four
  cases : α → ∀ u, Option ((selector : Nat) × CaseSplit.Layout u four selector)
  report : α → Report

abbrev Action (α : Type) (four : Bool) := α → ∀ u : Checked, Edit four u

namespace Round
open Dce
variable (r : Round α four)

/-- Layout without an expression matcher, still admitting every finite SSA unit. -/
def basic (report : α → Report) (bit : α → Nat → Bool) : Round α four where
  arithmetic := fun a u => Typed.Layout.basic u four (bit a)
  queue := Sccp.fifo
  predicates := fun _ u => Predicate.Layout.basic u four
  cases := fun _ _ => none
  report

/-- Keep definitions until the end of the loop. Graph edits are viewed
    through their reachable blocks, as required by the SSA invariant. -/
def sccp (a : α) (u : Checked) : Edit four u := by
  by_cases reads : (instructions u.val).any (fun i => (info i).readsAll) = true
  · exact keep u
  · have explicit : Copies.Explicit u.val := by simpa [Copies.Explicit] using reads
    let l := (r.arithmetic a u.val).sccp
    let t := l.unit (l.solve r.queue).values
    exact ⟨⟨Reachable.apply t, l.valid _ u.property⟩,
      ((l.trace r.queue u.property explicit).trans (Reachable.unit_sound t four)).aligned⟩

def dominated (a : α) (u : Checked) : Edit four u := by
  by_cases reads : (instructions u.val).any (fun i => (info i).readsAll) = true
  · exact keep u
  · have explicit : Copies.Explicit u.val := by simpa [Copies.Explicit] using reads
    let l := r.predicates a u.val
    exact ⟨⟨l.plan.apply, l.plan.preserves u.property⟩, (l.trace u.property explicit).aligned⟩

def thread (a : α) (u : Checked) : Edit four u := by
  by_cases reads : (instructions u.val).any (fun i => (info i).readsAll) = true
  · exact keep u
  · have explicit : Copies.Explicit u.val := by simpa [Copies.Explicit] using reads
    match r.cases a u.val with
    | none => exact keep u
    | some ⟨_,l⟩ =>
      let p := l.plan u.val.keys.length
      exact ⟨⟨Reachable.apply (Shortcut.unit p), Shortcut.valid p u.property⟩,
        (Shortcut.trace p u.property explicit).then_related (Reachable.unit_sound _ four)⟩

def action : CfgAction → Action α four
  | .propagate => r.sccp
  | .dominated => r.dominated
  | .thread => r.thread

def again (post : Bool) (a : α) : Bool :=
  let log := r.report a
  cfgAgain post log.propagated log.dominated log.threaded

theorem post_gvn (a : α) :
    r.again true a = ((r.report a).dominated || (r.report a).threaded) := by
  simp [again, cfg_again]

end Round

def enabled (condition : α → Bool) (stage : Action α four) : Action α four :=
  fun a u => if condition a then stage a u else keep u

/-- A unit stops on its first unchanged round. Only units that advanced
    beyond their first round need the final dead-definition sweep. The
    list can describe any finite execution or a prefix of a longer one. -/
def control (post : Bool) : List (Round α four) → (α → Bool) → Bool → List (Action α four)
  | [], _, _ => []
  | r :: rs, active, changed =>
    let done := fun a => active a && !r.again post a && cfgFinish changed
    let more := fun a => active a && r.again post a
    (cfgOrder post).map (fun step => enabled active (r.action step)) ++
      enabled done (fun _ => clean) :: control post rs more true

def expand (rounds : List (Round α four)) : ProcessPass → List (Action α four)
  | .control => control false rounds (fun _ => true) false
  | .dead => [fun _ => clean]

def stages (simplify gvn : Bool) (rounds : List (Round α four)) :=
  (processPasses simplify gvn).flatMap (expand rounds)

theorem cleanup_only (rounds : List (Round α four)) :
    stages false true rounds = [fun _ => clean] := by
  rw [stages, process_order]
  rfl

abbrev Family (α : Type) := α → Checked

def program (roots : Roots α) (p : Family α) : SirProgram := roots.map fun a => (p a).val.code

def apply (stage : Action α four) (p : Family α) : Family α :=
  fun a => (stage a (p a)).result

def execute : List (Action α four) → Family α → Family α
  | [], p => p
  | stage :: rest, p => execute rest (apply stage p)

theorem append (xs ys : List (Action α four)) (p : Family α) :
    execute (xs ++ ys) p = execute ys (execute xs p) := by
  induction xs generalizing p with
  | nil => rfl
  | cons step rest ih => exact ih _

private theorem inactive (post : Bool) (rs : List (Round α four)) (active : α → Bool)
    (changed : Bool) (p : Family α) (a : α) (off : active a = false) :
    execute (control post rs active changed) p a = p a := by
  induction rs generalizing active changed p with
  | nil => rfl
  | cons r rs ih =>
    rw [control, append, execute, ih _ _ _ (by simp [off])]
    cases post <;> simp [cfg_order, execute, apply, enabled, off, keep]

theorem first_stop (post : Bool) (before after : List (Round α four)) (r : Round α four)
    (active : α → Bool) (changed : Bool) (p : Family α) (a : α) (stop : r.again post a = false) :
    execute (control post (before ++ r :: after) active changed) p a =
    execute (control post (before ++ [r]) active changed) p a := by
  induction before generalizing active changed p with
  | nil =>
    simp only [List.nil_append, control, append, execute]
    exact inactive _ _ _ _ _ _ (by simp [stop])
  | cons t ts ih =>
    rw [List.cons_append, List.cons_append, control, control, append, append, execute, execute]
    exact ih _ _ _

def Converged (post : Bool) (rs : List (Round α four)) :=
  ∀ a, ∃ r ∈ rs, r.again post a = false

/-- The units can converge at different times. Once each one has
    reported a fixed point, appending arbitrary rounds changes nothing. -/
theorem stable {post : Bool} {rs : List (Round α four)} (done : Converged post rs)
    (more : List (Round α four)) (p : Family α) :
    execute (control post (rs ++ more) (fun _ => true) false) p =
    execute (control post rs (fun _ => true) false) p := by
  funext a
  obtain ⟨r,mem,stop⟩ := done a
  obtain ⟨l,t,rfl⟩ := List.append_of_mem mem
  rw [List.append_assoc, List.cons_append, first_stop _ _ _ _ _ _ _ _ stop,
    first_stop post l t r _ _ _ _ stop]

theorem step (stage : Action α four) (p : Family α) (roots : Roots α) (view : Memory → V) :
    Equivalent four view (program roots p) (program roots (apply stage p)) := by
  apply equivalent_aligned (R := Eq)
  · exact ⟨fun _ => rfl, fun i {_ _} => congrArg i.drive, fun {_ _} => congrArg view⟩
  · exact fun a => (stage a (p a)).trace

theorem preserves (xs : List (Action α four)) (p : Family α) (roots : Roots α) (view : Memory → V) :
    (∀ a, signature (p a).val.code = signature (execute xs p a).val.code) ∧
    Equivalent four view (program roots p) (program roots (execute xs p)) := by
  induction xs generalizing p with
  | nil => exact ⟨fun _ => rfl, fun _ _ => rfl⟩
  | cons i is ih =>
    obtain ⟨args,obs⟩ := ih (apply i p)
    exact ⟨fun a => (i a (p a)).trace.signature.trans (args a),
      fun m req => (step i p roots view m req).trans (obs m req)⟩

def optimize (simplify gvn : Bool) (rounds : List (Round α four)) (p : Optimization.Program α) :=
  execute (stages simplify gvn rounds) (fun a => ⟨p.units a,p.valid a⟩)

/-- Any finite number of optimizer rounds. There is no bound on
    execution, no restriction to private objects, and no premise about
    which resume slot or which branch may be reached. -/
theorem all_inputs (simplify gvn : Bool) (rounds : List (Round α four))
    (p : Optimization.Program α) (roots : Roots α) (view : Memory → V) :
    let q := optimize simplify gvn rounds p
    (∀ a, signature (p.units a).code = signature (q a).val.code ∧ SSA.Valid (q a).val) ∧
    Equivalent four view (roots.map fun a => (p.units a).code) (program roots q) := by
  obtain ⟨args,obs⟩ := preserves (stages simplify gvn rounds)
    (fun a => ⟨p.units a,p.valid a⟩) roots view
  exact ⟨fun a => ⟨args a,(optimize simplify gvn rounds p a).property⟩,obs⟩

/-- The post-GVN pass also preserves all initial states. It runs the
    predicate stages without sparse constant propagation. -/
theorem control_all_inputs (post : Bool) (rounds : List (Round α four))
    (p : Family α) (roots : Roots α) (view : Memory → V) :
    let q := execute (control post rounds (fun _ => true) false) p
    (∀ a, signature (p a).val.code = signature (q a).val.code) ∧
    Equivalent four view (program roots p) (program roots q) :=
  preserves _ p roots view

theorem optimize_stable {rs : List (Round α four)} (done : Converged false rs)
    (more : List (Round α four)) (simplify gvn : Bool) (p : Optimization.Program α) :
    optimize simplify gvn (rs ++ more) p = optimize simplify gvn rs p := by
  cases simplify <;> cases gvn <;>
    simp [optimize, stages, process_order, expand, append, stable done]

#print axioms Round.post_gvn
#print axioms first_stop
#print axioms stable
#print axioms cleanup_only
#print axioms control_all_inputs
#print axioms optimize_stable
#print axioms step
#print axioms preserves
#print axioms all_inputs
end Optimizer.Sir.Execution.Process

namespace Optimizer.Sir.Execution.Typed.Examples
open SSA Sccp

private def widths (x : Nat) := if x < 2 then 4 else 8
private def add : IntegerOp := ⟨.Add,by decide⟩
private def sub : IntegerOp := ⟨.Sub,by decide⟩

/-- Reverse block layout. The second add in block 0 is equivalent to
    the dominating definition in block 1. The first one need not be. -/
private def program (sg : Bool) : Source where
  width := widths
  sign := fun x => sg && x == 0
  bit := fun _ => true
  entry := 1
  nodes := fun i => match i with
    | 1 => some ⟨[], [
        .expr 0 (.imm 15 0) trivial, .expr 2 (.imm 9 0) trivial,
        .expr 3 (.binary add 0 2) trivial], .jump ⟨0,[]⟩⟩
    | 0 => some ⟨[], [
        .expr 4 (.binary add 2 0) trivial, .expr 5 (.binary add 0 2) trivial,
        .expr 6 (.binary sub 0 0) trivial,
        .other (.runtimeEvent 0 [3,4,5,6])], .ret⟩
    | _ => none
  keys := [0,1]
  complete := by intro i b h; split at h <;> simp_all
  cfg := by
    refine ⟨⟨_, _,rfl⟩,?_⟩
    intro pc ps k h e m
    simp only [layout] at h
    split at h <;> simp at h
    · rcases h with ⟨rfl,rfl⟩
      simp [Node.block,successors] at m
      subst e
      exact ⟨_,_,rfl,rfl⟩
    · rcases h with ⟨rfl,rfl⟩
      contradiction

theorem legal (sg four : Bool) : Valid ((program sg).unit four) := by
  apply check_iff.mp
  cases sg <;> cases four <;> decide +kernel

private def result (sg : Bool) := ((program sg).indexed true).sccp.solve fifo

theorem signed_order :
    (result true).values 3 = .constant ⟨8,0⟩ ∧
    (result true).values 4 = .constant ⟨24,0⟩ ∧
    (result true).values 5 = .constant ⟨8,0⟩ ∧
    (result true).values 6 = .constant ⟨240,0⟩ := by
  unfold result
  rw [Sccp.Layout.solve_eq_run]
  decide +kernel

private def retained (sg : Bool) :=
  let v := (program sg).common true (legal sg true)
  ((v.code.blocks 0).map (fun b => written b.instructions)).getD []

theorem signed_separate : retained true = [4,6] := by decide +kernel
theorem unsigned_share : retained false = [6] := by decide +kernel

theorem unknown_zero :
    let v : Word 65 := ⟨0,1⟩
    let z : Word 1 := ⟨0,0⟩
    Alu.eval .band true 65 v z = ⟨0,0⟩ ∧
    Alu.eval (.arith .mul) true 65 v z = SV.unknown 65 ∧
    Alu.eval .bor true 65 v v ≠ v := by decide +kernel

theorem minus_one :
    let v : Word 1 := ⟨1,0⟩
    let a : Word 8 := ⟨3,0⟩
    Alu.eval (.arith .mul) true 8 v a = ⟨253,0⟩ ∧
    Alu.eval (.arith .mul) true 8 a v = a := by decide +kernel

#print axioms legal
#print axioms signed_order
#print axioms signed_separate
#print axioms unsigned_share
#print axioms unknown_zero
#print axioms minus_one
end Optimizer.Sir.Execution.Typed.Examples
