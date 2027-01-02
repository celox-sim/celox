import SirEventInput

/- A unit that was not scheduled can still run in a world changed by a
   previous unit. Relating this run to itself requires a simulation for
   two possibly different memories. -/
namespace Optimizer.Sir.Execution.Focus
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}

variable {u v : Executable} {live : Visibility.Live}

def compare (r : FrameRel u v) : FrameRel u u :=
  fun i s j t => ∃ k a, r i s k a ∧ r j t k a

theorem controls {r : FrameRel u v} {x y : Control u.width} {z : Control v.width}
    (left : ControlLink (Visibility.Same live) r x z)
    (right : ControlLink (Visibility.Same live) r y z) :
    ControlLink (Visibility.Same live) (compare (u := u) (v := v) r) x y := by
  cases left with
  | exit _ h =>
    cases right with
    | exit _ e => exact .exit _ (fun a i vis => (h a i vis).trans (e a i vis).symm)
  | go h =>
    cases right with
    | go e => exact .go ⟨_,_,h,e⟩

/-- Both executions can be matched against the very same transformed
    run. The relation is derived even for differing hidden cells. -/
theorem unchanged (h : RelatedOn (Visibility.Same live) u v) :
    RelatedOn (Visibility.Same live) u u := by
  obtain ⟨r,s⟩ := h
  refine ⟨compare (u := u) (v := v) r,rfl,?_,?_⟩
  · intro m n vis seed
    exact ⟨_,_,s.start m n vis seed,s.start n n (fun _ _ _ => rfl) seed⟩
  · rintro i x j y ⟨k,z,a,b⟩
    have left := s.block _ _ _ _ a
    have right := s.block _ _ _ _ b
    exact ⟨left.1.trans right.1.symm,controls (u := u) (v := v) left.2 right.2⟩

def chooseUnits (take : α → Bool) (old new : Context.Code α) : Context.Code α :=
  fun a => if take a then new a else old a

def select (take : α → Bool) (p q : Optimization.Program α) : Optimization.Program α :=
  ⟨chooseUnits take p.units q.units,by
    intro a
    unfold chooseUnits
    split
    · exact q.valid a
    · exact p.valid a⟩

theorem all (p q : Optimization.Program α) : select (fun _ => true) p q = q := rfl

theorem skip (take : α → Bool) (a : α) (off : take a = false) (p q : Optimization.Program α) :
    (select take p q).units a = p.units a := by
  simp [select, chooseUnits, off]

variable (c : Context α) (take : α → Bool)

theorem storage (f g : Context.Code α) (view : Memory → V)
    (obs : Observes (Visibility.Same live) view)
    (same : ∀ a, RelatedOn (Visibility.Same live) (lower four (f a).code) (lower four (g a).code)) :
    Equivalent four view (c.program f) (c.program (chooseUnits take f g)) := by
  apply equivalent_on c.roots _ _ _ obs
  intro a
  unfold chooseUnits
  split
  · exact same a
  · exact unchanged (same a)

theorem active (f g : Context.Code α) (view : Memory → V)
    (same : ∀ a, Aligned Eq (lower four (f a).code) (lower four (g a).code)) :
    Equivalent four view (c.program f) (c.program (chooseUnits take f g)) := by
  apply equivalent_aligned (R := Eq) c.roots
  · exact ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
  intro a
  unfold chooseUnits
  split
  · exact same a
  · exact (Related.refl _).aligned

theorem reverse (f g : Context.Code α) (view : Memory → V)
    (same : ∀ a, Aligned Eq (lower four (g a).code) (lower four (f a).code)) :
    Equivalent four view (c.program f) (c.program (chooseUnits take f g)) := by
  have eq : Equivalent four view (c.program (chooseUnits take f g)) (c.program f) := by
    apply equivalent_aligned (R := Eq) c.roots
    · exact ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    intro a
    unfold chooseUnits
    split
    · exact same a
    · exact (Related.refl _).aligned
  exact fun m inputs => (eq m inputs).symm
#print axioms controls
#print axioms unchanged
#print axioms all
#print axioms skip
#print axioms storage
#print axioms active
#print axioms reverse
end Optimizer.Sir.Execution.Focus

namespace Optimizer.Sir.Execution.Focus
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}
variable (c : Context α) (take : α → Bool)

open Publication (Range)

theorem self (f : Context.Code α) : chooseUnits take f f = f := by
  funext a
  simp [chooseUnits]

theorem guarded_sound (four : Bool) (readout : List (Nat → Cell) → V) (u : Context.Code α) (r : Range)
    (test : FiniteUnit → Bool) (apply : FiniteUnit → FiniteUnit)
    (ok : ∀ v, test v → RelatedOn (Visibility.Same r.publicCell)
      (lower four v.code) (lower four (apply v).code)) :
    Equivalent four (c.view readout) (c.program u) (c.program (chooseUnits take u (c.guarded r test apply u))) := by
  unfold Context.guarded
  split
  · rename_i accepted
    have obs : Observes (Visibility.Same r.publicCell) (c.view readout) := by
      apply Visibility.observes
      intro m n h
      apply congrArg readout
      apply List.map_congr_left
      intro a ha
      exact funext fun i => h a i (fun eq => accepted.1 (eq.1 ▸ ha))
    exact storage c take _ _ _ obs (fun a =>
      ok _ (List.all_eq_true.mp accepted.2 _ (c.complete a)))
  · rw [self]
    exact fun _ _ => rfl

theorem step_sound (four : Bool) (readout : List (Nat → Cell) → V) (u : Context.Code α) (phase : Phase) :
    Equivalent four (c.view readout) (c.program u) (c.program (chooseUnits take u (c.step four u phase))) := by
  cases phase with
  | unit phase =>
    exact active c take _ _ _ fun a => (Pipeline.unit_sound four phase (u a)).aligned
  | workingStores config =>
    simp only [Context.step, Context.working]
    split
    · rename_i ok
      obtain ⟨exposed, checked⟩ := Bool.and_eq_true_iff.mp ok
      have obs : Observes (Visibility.Same (Working.Universe.publicCell config)) (c.view readout) := by
        apply Visibility.observes
        intro m n h
        apply congrArg readout
        apply List.map_congr_left
        intro a ha
        refine funext fun j => h a j ?_
        rcases Bool.or_eq_true_iff.mp exposed with ext | privateOnly
        · exact .inl ext
        · right
          intro wk
          have hit : c.exposed.any config.working := List.any_eq_true.mpr ⟨a, ha, wk⟩
          simp [hit] at privateOnly
      exact storage c take _ _ _ obs (fun a =>
        Working.unit_sound four (List.all_eq_true.mp checked _ (c.complete a)))
    · rw [self]
      exact fun _ _ => rfl
  | deadStores =>
    have obs : Observes (Visibility.Same (c.image u).live) (c.view readout) :=
      Visibility.observes _ (fun _ _ h => congrArg readout ((c.image u).agrees h))
    exact storage c take _ _ _ obs (fun a =>
      (c.image u).unit_sound four (c.comb a) (u a) (List.mem_map_of_mem (c.complete a)))
  | roundTrip slot =>
    exact guarded_sound c take four readout u slot (fun v => RoundTrip.accepts v slot)
      (RoundTrip.rewrite slot) (fun _ h => RoundTrip.unit_sound four h)
  | forward slot select =>
    exact guarded_sound c take four readout u slot (Publication.Inline.check slot select)
      (Publication.Inline.transform slot select) (Publication.Inline.unit_sound four slot select)
#print axioms self
#print axioms guarded_sound
#print axioms step_sound
end Optimizer.Sir.Execution.Focus

namespace Optimizer.Sir.Execution.Focus
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}
variable (c : Context α) (take : α → Bool)

theorem selected (ok : ∀ a, signature (p.units a).code = signature (q.units a).code)
    (sound : ∀ {U : Type} (view : List (Nat → Cell) → U),
      Equivalent four (c.view view) (c.program p.units)
        (c.program (chooseUnits take p.units q.units))) :
    Builder.Preserves c four p (select take p q) := by
  refine ⟨fun a => ⟨?_,(select take p q).valid a⟩,sound⟩
  change _ = signature (chooseUnits take p.units q.units a).code
  unfold chooseUnits
  split
  · exact ok a
  · rfl

def pass (four : Bool) (p : Optimization.Program α) (s : Optimization.Pass) :=
  select take p (c.pass four p s)

theorem pass_sound (four : Bool) (p : Optimization.Program α) (s : Optimization.Pass) :
    Builder.Preserves c four p (pass c take four p s) := by
  apply selected c take (c.pass_signature four p s)
  intro _ view
  cases s with
  | phase f => exact step_sound c take four view _ f
  | propagateCopies =>
    exact active c take _ _ _ fun a => (Copies.sound (p.valid a) four).aligned
  | sccp bit =>
    exact active c take _ _ _ fun a =>
      ((Sccp.Layout.basic (p.units a) four bit).sound Sccp.fifo (p.valid a)).aligned
  | dominatedMux =>
    exact active c take _ _ _ fun a =>
      ((Predicate.Layout.basic (p.units a) four).sound (p.valid a)).aligned

def passes (four : Bool) (xs : List Optimization.Pass) (p : Optimization.Program α) :=
  xs.foldl (pass c take four) p

theorem passes_sound (four : Bool) (xs : List Optimization.Pass) (p : Optimization.Program α) :
    Builder.Preserves c four p (passes c take four xs p) := by
  induction xs generalizing p with
  | nil => exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩
  | cons s xs ih => exact (pass_sound c take four p s).trans (ih _)

theorem passes_off (a : α) (off : take a = false)
    (four : Bool) (xs : List Optimization.Pass) (p : Optimization.Program α) :
    (passes c take four xs p).units a = p.units a := by
  induction xs generalizing p with
  | nil => rfl
  | cons s xs ih => exact (ih _).trans (skip take a off p (c.pass four p s))
#print axioms selected
#print axioms pass_sound
#print axioms passes_sound
#print axioms passes_off
end Optimizer.Sir.Execution.Focus

namespace Optimizer.Sir.Execution.Focus
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}
variable (c : Context α) (take : α → Bool)

/-- Refresh the program-wide information between primitive passes. -/
def stage (p : Optimization.Program α) (s : Optimization.Stage four p) : Optimization.Program α :=
  match s with
  | .passes xs => passes c take four xs p
  | _ => select take p (c.applyStage p s)

theorem stage_sound (s : Optimization.Stage four p) :
    Builder.Preserves c four p (stage c take p s) := by
  cases s with
  | passes xs => exact passes_sound c take four xs p
  | mergeConcat keys scan =>
    apply selected c take (c.stage_signature (p := p) (.mergeConcat keys scan))
    exact fun {_} _ => active c take _ _ _ fun a =>
      (Packing.result_ok (scan a) ⟨p.units a,p.valid a,keys a⟩).2.aligned
  | foldConcat l act =>
    apply selected c take (c.stage_signature (p := p) (.foldConcat l act))
    exact fun {_} _ => active c take _ _ _ fun a => (Packing.sound (l a) act (p.valid a)).1.aligned
  | joins l queue want =>
    apply selected c take (c.stage_signature (p := p) (.joins l queue want))
    exact fun {_} _ => active c take _ _ _ fun a =>
      (Motion.result (l a) queue (want a) (p.valid a)).2.aligned
  | inlineJumps tags =>
    apply selected c take (c.stage_signature (p := p) (four := four) (.inlineJumps tags))
    exact fun {_} _ => active c take _ _ _ fun a => (Bypass.sound (tags a) (p.valid a) four).aligned
  | hoist policies =>
    apply selected c take (c.stage_signature (p := p) (four := four) (.hoist policies))
    exact fun {_} _ => active c take _ _ _ fun a =>
      (Hoist.Batch.result (policies a) _ (p.valid a) four).2.1.aligned
  | compressPhi edits =>
    apply selected c take (c.stage_signature (p := p) (.compressPhi edits))
    exact fun {_} _ => active c take _ _ _ fun a => (OutcomePhi.sound (edits a)).aligned
  | branchifyLocal keys scan =>
    apply selected c take (c.stage_signature (p := p) (.branchifyLocal keys scan))
    exact fun {_} _ => reverse c take _ _ _ fun a =>
      (Branchify.sound (scan a) ⟨p.units a,p.valid a,keys a⟩).aligned
  | diamonds keys scan =>
    apply selected c take (c.stage_signature (p := p) (.diamonds keys scan))
    exact fun {_} _ => active c take _ _ _ fun a =>
      let u : Diamond.Source := ⟨p.units a,p.valid a,keys a⟩
      (Diamond.Source.correct (scan a) u.size u).1.aligned
  | threadCases selector l =>
    apply selected c take (c.stage_signature (p := p) (.threadCases selector l))
    exact fun {_} _ => active c take _ _ _ fun a => (l a).sound (p.valid a)
  | gvn l mark =>
    apply selected c take (c.stage_signature (p := p) (.gvn l mark))
    exact fun {_} _ => active c take _ _ _ fun a => ((l a).sound (mark a) (p.valid a)).aligned
  | sccp l mode queue =>
    apply selected c take (c.stage_signature (p := p) (.sccp l mode queue))
    intro _ view
    apply active
    intro a
    change Aligned Eq _ (lower four ((l a).optimize queue).code)
    rw [← mode a]
    exact ((l a).sound queue (p.valid a)).aligned
  | dominatedMux l =>
    apply selected c take (c.stage_signature (p := p) (.dominatedMux l))
    exact fun {_} _ => active c take _ _ _ fun a => ((l a).sound (p.valid a)).aligned

theorem stage_off (a : α) (off : take a = false) (s : Optimization.Stage four p) :
    (stage c take p s).units a = p.units a := by
  cases s with
  | passes xs => exact passes_off c take a off four xs p
  | _ => exact skip take a off p _

theorem stage_all (s : Optimization.Stage four p) :
    stage c (fun _ => true) p s = c.applyStage p s := by
  cases s <;> rfl
#print axioms stage_sound
#print axioms stage_off
#print axioms stage_all
end Optimizer.Sir.Execution.Focus

namespace Optimizer.Sir.Execution.Focus
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}
variable (c : Context α) (take : α → Bool)

def step (p : Optimization.Program α) : Builder.Op α four → Optimization.Program α
  | .typed make => stage c take p (make p)
  | .localSteps xs => Builder.step c p (.localSteps (xs.map (Process.enabled take)))
  | .expandRegion edit => Builder.step c p (.expandRegion (four := four)
      fun a u => if take a then edit a u else Expansion.keep u)
  | .reconstruct edit => Builder.step c p (.reconstruct (four := four)
      fun a u => if take a then edit a u else Reconstruction.keep u)

theorem preserves (op : Builder.Op α four) :
    Builder.Preserves c four p (step c take p op) := by
  cases op with
  | typed make => exact stage_sound c take (make p)
  | localSteps xs => exact Builder.step_correct c p (.localSteps (xs.map (Process.enabled take)))
  | expandRegion edit => exact Builder.step_correct c p (.expandRegion
      fun a u => if take a then edit a u else Expansion.keep u)
  | reconstruct edit => exact Builder.step_correct c p (.reconstruct
      fun a u => if take a then edit a u else Reconstruction.keep u)

theorem local_off (a : α) (off : take a = false) (xs : List (Process.Action α four))
    (f : Process.Family α) :
    Process.execute (xs.map (Process.enabled take)) f a = f a := by
  induction xs generalizing f with
  | nil => rfl
  | cons x xs ih =>
    rw [List.map_cons,Process.execute,ih]
    simp [Process.apply, Process.enabled, off, Process.keep]

theorem step_off (a : α) (off : take a = false) (op : Builder.Op α four) :
    (step c take p op).units a = p.units a := by
  cases op with
  | typed make => exact stage_off c take a off (make p)
  | localSteps xs => exact congrArg Subtype.val (local_off take a off xs (Builder.family p))
  | expandRegion edit =>
    simp [step,Builder.step,Builder.wrap,Expansion.run,off,Expansion.keep,Builder.family]
  | reconstruct edit =>
    simp [step,Builder.step,Builder.wrap,Reconstruction.run,off,Reconstruction.keep,Builder.family]

theorem step_all (op : Builder.Op α four) :
    step c (fun _ => true) p op = Builder.step c p op := by
  cases op with
  | typed make => exact stage_all c (make p)
  | localSteps xs =>
    have eq : Process.enabled (fun _ : α => true) (four := four) = id := rfl
    simp [step,eq]
  | _ => rfl
#print axioms preserves
#print axioms local_off
#print axioms step_off
#print axioms step_all
end Optimizer.Sir.Execution.Focus

namespace Optimizer.Sir.Execution.Focus
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}
variable (c : Context α) (take : α → Bool)

def run (xs : List (Builder.Op α four)) (p : Optimization.Program α) :=
  xs.foldl (step c take) p

theorem run_sound (xs : List (Builder.Op α four)) (p : Optimization.Program α) :
    Builder.Preserves c four p (run c take xs p) := by
  induction xs generalizing p with
  | nil => exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩
  | cons op xs ih => exact (preserves c take op).trans (ih _)

theorem run_off (a : α) (off : take a = false)
    (xs : List (Builder.Op α four)) (p : Optimization.Program α) :
    (run c take xs p).units a = p.units a := by
  induction xs generalizing p with
  | nil => rfl
  | cons op xs ih => exact (ih _).trans (step_off c take a off op)

theorem run_all (xs : List (Builder.Op α four)) (p : Optimization.Program α) :
    run c (fun _ => true) xs p = Builder.run c xs p := by
  have eq : (step c (fun _ => true) (four := four)) = Builder.step c :=
    funext fun _ => funext fun _ => step_all c _
  rw [run,eq]
  rfl

abbrev Call (α : Type) (four : Bool) := (α → Bool) × Builder.Invocation α four

def ops (call : Builder.Invocation α four) :=
  (Builder.tasks call.2.1 call.2.2).flatMap (Builder.expand c call.1)

def pipeline : List (Call α four) → Optimization.Program α → Optimization.Program α
  | [], p => p
  | (filter,call) :: rest, p => pipeline rest (run c filter (ops c call) p)

/-- Each call can select a different subset of units, even when units
    share memory and the results of earlier passes affect later ones. -/
theorem arbitrary (calls : List (Call α four)) (p : Optimization.Program α) :
    Builder.Preserves c four p (pipeline c calls p) := by
  induction calls generalizing p with
  | nil => exact ⟨fun a => ⟨rfl,p.valid a⟩,fun {_} _ _ _ => rfl⟩
  | cons call rest ih => exact (run_sound c call.1 (ops c call.2) p).trans (ih _)

theorem unselected (calls : List (Call α four)) (p : Optimization.Program α)
    (a : α) (off : ∀ call ∈ calls, call.1 a = false) :
    (pipeline c calls p).units a = p.units a := by
  induction calls generalizing p with
  | nil => rfl
  | cons call rest ih =>
    have no := off call List.mem_cons_self
    exact (ih _ (fun t ht => off t (List.mem_cons_of_mem _ ht))).trans
      (run_off c call.1 a no (ops c call.2) p)

theorem everyone (calls : List (Builder.Invocation α four)) (p : Optimization.Program α) :
    pipeline c (calls.map fun x => (fun _ => true,x)) p = Builder.pipeline c calls p := by
  induction calls generalizing p with
  | nil => rfl
  | cons call rest ih =>
    rw [List.map_cons,pipeline,run_all,ih]
    rfl
#print axioms run_sound
#print axioms run_off
#print axioms run_all
#print axioms arbitrary
#print axioms unselected
#print axioms everyone
end Optimizer.Sir.Execution.Focus
