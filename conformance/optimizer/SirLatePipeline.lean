import SirGuardedTransfer
import SirLateUpdates
import SirScatterDriver

namespace Optimizer.Sir.Execution.Postprocess.Integrated
open Optimization Scatter.Driver
variable {α : Type} {four : Bool}

def representable (u : FiniteUnit) :=
  decide u.keys.Nodup && (Dce.instructions u).all fun i => !(Dce.info i).readsAll

theorem representable_iff (u : FiniteUnit) :
    representable u ↔ u.keys.Nodup ∧ Copies.Explicit u := by
  simp [representable,Copies.Explicit]

theorem after (u : Process.Checked) (policy : Scatter.Driver.Policy)
    (l : Typed.Layout u.val four) (ok : representable u.val) :
    SSA.Valid (Scatter.Driver.run policy four u.val l) := by
  cases four with
  | true =>
    rw [bypass _ _ _ (.inl rfl)]
    exact u.property
  | false =>
    obtain ⟨keys,read⟩ := (representable_iff _).mp ok
    unfold Scatter.Driver.run
    split
    · exact u.property
    · exact (fixed policy (start l) ⟨u.property,read,keys⟩).2.1.1

/-- Use the original as the common reference graph. An abstract
    whole-frame region has no explicit use list and is left alone. -/
def rewrite (policy : Scatter.Driver.Policy) (u : Process.Checked)
    (l : Typed.Layout u.val four) : Reconstruction.Edit four u :=
  if ok : representable u.val then
    let h := (representable_iff _).mp ok
    ⟨⟨_,after u policy l ok⟩,u.val.code,(Related.refl _).packed,
      Scatter.Driver.sound policy four l h.2 h.1⟩
  else Reconstruction.keep u

theorem emitted (policy : Scatter.Driver.Policy) (u : Process.Checked) (l : Typed.Layout u.val four)
    (keys : u.val.keys.Nodup) (read : Copies.Explicit u.val) :
    (rewrite policy u l).result.val = Scatter.Driver.run policy four u.val l := by
  rw [rewrite,dif_pos ((representable_iff _).mpr ⟨keys,read⟩)]

theorem four_bypass (policy : Scatter.Driver.Policy) (u : Process.Checked)
    (l : Typed.Layout u.val true) : (rewrite policy u l).result.val = u.val := by
  unfold rewrite
  split
  · exact bypass policy true l (.inl rfl)
  · rfl

theorem consumes (policy : Scatter.Driver.Policy) (u : Process.Checked) (l : Typed.Layout u.val false)
    (keys : u.val.keys.Nodup) (read : Copies.Explicit u.val) :
    (rewrite policy u l).result.val = (Scatter.Driver.finish policy (start l)).unit ∧
    stopped policy (Scatter.Driver.finish policy (start l)) := by
  refine ⟨?_,(fixed policy (start l) ⟨u.property,read,keys⟩).2.2.1⟩
  rw [emitted _ _ _ keys read]
  have checked := SSA.check_iff.mpr u.property
  simp [Scatter.Driver.run,Projected.Scatter.Driver.rejectMode,Projected.Scatter.Driver.rejectUnit,checked]
#print axioms representable_iff
#print axioms after
#print axioms emitted
#print axioms four_bypass
#print axioms consumes
end Optimizer.Sir.Execution.Postprocess.Integrated

namespace Optimizer.Sir.Execution.Postprocess.Integrated
open Optimization Scatter.Driver
variable {α : Type} {four : Bool}

open Projected.Late.Join

def want (watermark : Nat) (use : Nat → Nat → Bool) (pc dst : Nat) :=
  enabled recover && !skip (earlier pc (some watermark)) && use pc dst

theorem want_iff {watermark pc dst : Nat} {use : Nat → Nat → Bool} :
    want watermark use pc dst ↔ watermark < pc ∧ use pc dst := by
  simp [want,enabled,recover,skip,earlier,older]

theorem accepted {u : FiniteUnit} (g : Join.Scan u four) {pc : Nat} {q : Join.Pick u.code.width}
    (m : q ∈ g.plans pc) : g.want pc q.dst = true := by
  obtain ⟨edit,h,hit⟩ := List.mem_filterMap.mp m
  obtain ⟨row,_,rfl⟩ := List.mem_map.mp h
  have ok : g.eligible pc q := by
    split at hit
    · contradiction
    rename_i p he
    cases hit
    unfold Join.Scan.edit at he
    split at he
    · dsimp only at he
      split at he
      · cases he; assumption
      · contradiction
    · contradiction
  simp only [Join.Scan.eligible,Bool.and_eq_true] at ok
  exact ok.1.1.1.1

/-- The cutoff applies to the controlled join, not the predecessor
    from which an available arm may be moved. -/
theorem fresh_join {old u : FiniteUnit} (l : Typed.Layout u four) (policy : VectorQueue.Policy)
    (use : Nat → Nat → Bool) (valid : SSA.Valid u) (read : Copies.Explicit u)
    {pc : Nat} {q : Join.Pick u.code.width}
    (m : q ∈ (Motion.candidates l policy (want (startId old) use) valid read).plans pc) :
    old.code.blocks pc = none ∧ use pc q.dst := by
  obtain ⟨lt,ok⟩ := want_iff.mp (accepted _ m)
  refine ⟨?_,ok⟩
  cases h : old.code.blocks pc with
  | none => rfl
  | some b => exact False.elim (Nat.not_lt_of_le (at_start h) lt)
#print axioms want_iff
#print axioms accepted
#print axioms fresh_join
end Optimizer.Sir.Execution.Postprocess.Integrated

namespace Optimizer.Sir.Execution.Postprocess.Integrated
open Optimization Scatter.Driver
variable {α : Type} {four : Bool}

/-- A structural family of edits available to late branch and placement
    decisions. No case takes an arbitrary output or a simulation. -/
inductive Placement (α : Type) (four : Bool) where
  | joins (queue : VectorQueue.Policy) (take : α → Nat → Nat → Bool)
  | predicates (l : α → ∀ u, Predicate.Layout u four)
  | select (policy : GuardedRegion.Policy α)
  | sink (policy : Cofactor.Policy α four)
  | cleanup

def placement (o : Builder.Options α four) : Placement α four → Builder.Op α four
  | .joins queue take => .typed fun p => .joins (fun a => o.layout a (p.units a)) queue take
  | .predicates l => .typed fun p => .dominatedMux (fun a => l a (p.units a))
  | .select f => .expandRegion (GuardedRegion.action f)
  | .sink f => .expandRegion (Cofactor.action f)
  | .cleanup => .localSteps [fun _ => Process.clean]

structure Options (α : Type) (four : Bool) where
  common : Builder.Options α four
  packed : α → Scatter.Driver.Policy
  queue : VectorQueue.Policy
  joins : α → Nat → Nat → Bool
  whole : α → Nat → List (Placement α four)
  repair : α → List (Placement α four)
  compress : α → ∀ u, Option (OutcomePhi.Step u four)
  calls : FiniteUnit → Bool

def lateBranch (c : Context α) (o : Options α four) (owner : α) (m : Nat) :=
  let initial := placement o.common (.joins o.queue (fun a => want m (o.joins a)))
  let globalSteps := if Projected.Late.Join.wholeFn then
    (o.whole owner m).map (placement o.common) else []
  [initial] ++ globalSteps ++ Builder.expand c o.common .branchify

def scatter (o : Options α four) : Reconstruction.Action α four :=
  fun a u => rewrite (o.packed a) u (o.common.layout a u.val)

def expand (c : Context α) (o : Options α four) (x : Step) (a : α) (m : Nat) :
    List (Builder.Op α four) :=
  match x with
  | .loop => Builder.expand c o.common .loopIdiom
  | .scatter => [.reconstruct (scatter o)]
  | .indexed => Builder.expand c o.common .indexed
  | .sink => Builder.expand c o.common .sinkRegion
  | .dispatch => Builder.expand c o.common .dispatch
  | .branch => lateBranch c o a m
  | .repair => (o.repair a).map (placement o.common)
  | .compress => [.typed fun p => .compressPhi (fun b => o.compress b (p.units b))]
  | .gvn => Builder.expand c o.common .gvn
  | .simplify => Builder.expand c o.common .control

def controller (c : Context α) (o : Options α four) := Calls.control o.calls (expand c o)

theorem every_stage (c : Context α) (o : Options α four)
    (v : Visit α) (p : Optimization.Program α) :
    admits (controller c o) v p = true := Calls.admitted ..
#print axioms every_stage
end Optimizer.Sir.Execution.Postprocess.Integrated

namespace Optimizer.Sir.Execution.Postprocess.Integrated
open Optimization Scatter.Driver
variable {α : Type} {four : Bool}

variable [DecidableEq α] (c : Context α) (o : Options α four)

theorem chosen (p : Optimization.Program α) (marks : α → Nat) (a : α)
    (keys : (p.units a).keys.Nodup) (read : Copies.Explicit (p.units a)) :
    (visit c (controller c o) marks p ⟨a,.scatter⟩).units a =
      Scatter.Driver.run (o.packed a) four (p.units a) (o.common.layout a (p.units a)) := by
  rw [controller,Calls.dispatch]
  have eq := emitted (o.packed a) (Builder.family p a) (o.common.layout a (p.units a)) keys read
  simp only [expand,Focus.run,List.foldl_cons,List.foldl_nil,Focus.step,Builder.step,Builder.wrap,
    Reconstruction.run,decide_true,↓reduceIte,scatter]
  exact eq

def sequential (enabled : Enabled) (owners : List α)
    (original p : Optimization.Program α) :=
  Serial.sequentialRun c enabled (controller c o) original p owners

def concurrent (enabled : Enabled) (owners : List α) (p : Optimization.Program α) :=
  perLane c (controller c o) enabled p owners

theorem preserves (enabled : Enabled) (owners : List α) (nd : owners.Nodup)
    (original p : Optimization.Program α) :
    Builder.Preserves c four p (sequential c o enabled owners original p) ∧
    Builder.Preserves c four p (concurrent c o enabled owners p) :=
  ⟨Serial.all_inputs _ _ _ _ _ _,observers _ _ _ _ _ nd⟩

/-- A sequence of builder invocations may precede the post-alias work
    and a different sequence can follow it. The proof composes at the
    actual intermediate program, so no SSA or simulation premise for
    that program is required from the caller. -/
theorem all_inputs (enabled : Enabled) (owners : List α) (nd : owners.Nodup)
    (before after : List (Builder.Invocation α four)) (p : Optimization.Program α)
    (original : Optimization.Program α) (lanesOnly : Bool) :
    let q := Builder.pipeline c before p
    let r := if lanesOnly then concurrent c o enabled owners q
             else sequential c o enabled owners original q
    Builder.Preserves c four p (Builder.pipeline c after r) := by
  have prev := Builder.arbitrary c before p
  obtain ⟨serial,lanes⟩ := preserves c o enabled owners nd original (Builder.pipeline c before p)
  dsimp only
  split
  · exact (prev.trans lanes).trans (Builder.arbitrary _ _ _)
  · exact (prev.trans serial).trans (Builder.arbitrary _ _ _)
#print axioms chosen
#print axioms preserves
#print axioms all_inputs
end Optimizer.Sir.Execution.Postprocess.Integrated
