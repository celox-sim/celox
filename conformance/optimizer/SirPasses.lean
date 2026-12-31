import SirAliases
import SirCoalesce
import SirEquivalence
import SirPartial
import SirSSA
import SirSink
import SirStoreForward

namespace Optimizer.Sir.Execution.Pipeline

/-- Closed list of proved transformations. Unit- and site-dependent choices
    in a local stage can be made on the current intermediate program. -/
inductive Phase where
  | localRule (stage : Stage)
  | removeUnreachable
  | eliminateDead
  | storeForward (limit : Nat) (permit : Forwarding.Allow)
  | partialForward (limit : Nat)
  | reschedule (maxInflightLoads : Nat)
  | coalesceStores (plan : Coalesce.Plan)
  | splitWideCommits (plan : SplitCommit.Plan)
  | sinkCommit (join index : Nat)

def localRule (four : Bool) (stage : Stage) (u : FiniteUnit) : FiniteUnit where
  code := rewriteUnit four stage u.code
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨t, ht, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers pc t ht
  valid := (valid_rewrite four stage u.code).mpr u.valid

def transform (four : Bool) : Phase → FiniteUnit → FiniteUnit
  | .localRule stage => localRule four stage
  | .removeUnreachable => Reachable.apply
  | .eliminateDead => Dce.apply
  | .storeForward limit permit => (Forwarding.rule limit permit four).apply
  | .partialForward limit => (Partial.rule limit four).apply
  | .reschedule limit => (Schedule.rule limit four).apply
  | .coalesceStores plan => (Coalesce.rule plan four).apply
  | .splitWideCommits plan => SplitCommit.apply plan
  | .sinkCommit join index => fun u => ((Sink.plan join index u).map Sink.Plan.apply).getD u

theorem unit_sound (four : Bool) (phase : Phase) (u : FiniteUnit) :
    Related (lower four u.code) (lower four (transform four phase u).code) := by
  cases phase with
  | localRule stage =>
    change Related _ (lower four (rewriteUnit four stage u.code))
    rw [lower_rewrite]
    exact .refl _
  | removeUnreachable => exact Reachable.unit_sound u four
  | eliminateDead => exact Dce.unit_sound u four
  | storeForward limit permit =>
    simp only [transform, Forwarding.sound]
    exact .refl _
  | partialForward limit =>
    simp only [transform, Partial.sound]
    exact .refl _
  | reschedule limit =>
    simp only [transform, Schedule.sound]
    exact .refl _
  | coalesceStores plan =>
    simp only [transform, Coalesce.sound]
    exact .refl _
  | sinkCommit join index => exact Sink.sound join index u four
  | splitWideCommits plan =>
    change Related _ (lower four (SplitCommit.rewrite plan u.code))
    rw [SplitCommit.lower_eq]
    exact .refl _

def run (four : Bool) (phases : List Phase) (u : FiniteUnit) :=
  phases.foldl (fun v phase => transform four phase v) u

def optimize (four : Bool) (phases : List Phase) (p : Roots FiniteUnit) : SirProgram :=
  p.map fun u => (run four phases u).code

theorem valid (four : Bool) (phases : List Phase) (p : Roots FiniteUnit) :
    ValidRoots (optimize four phases p) := by
  constructor
  · intro u hu
    obtain ⟨x, _, rfl⟩ := List.mem_map.mp hu
    exact (run four phases x).valid
  · intro event entry units root u hu
    obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp root
    obtain ⟨x, _, rfl⟩ := List.mem_map.mp hu
    exact (run four phases x).valid

/-- No fuel limit, correctness hypothesis on a pass, or restriction on
    the order or repetition of passes. Intermediate frames may differ. -/
theorem sound {View : Type} (four : Bool) (view : Memory → View)
    (phases : List Phase) (p : Roots FiniteUnit) :
    Equivalent four view (p.map FiniteUnit.code) (optimize four phases p) := by
  intro m inputs
  have chain (f : FiniteUnit → FiniteUnit) :
      observe four view (p.map fun u => (f u).code) m inputs =
      observe four view (p.map fun u => (run four phases (f u)).code) m inputs := by
    induction phases generalizing f with
    | nil => rfl
    | cons phase phases ih =>
      refine Eq.trans ?_ (ih (transform four phase ∘ f))
      exact equivalent_of_units p _ _ four view (fun u => unit_sound four phase (f u)) m inputs
  exact chain id

#print axioms valid
#print axioms sound
end Optimizer.Sir.Execution.Pipeline

/- Prove preservation of the structural verifier obligations in addition
   to equality of all external observations. -/
namespace Optimizer.Sir.Execution.SSA
open Dce
open Projected (controlUses)

structure BlockEdit {w v : Nat → Nat} (track : Live) (b : Block w) (b' : Block v) : Prop where
  params : b'.params = b.params.filter track
  code : Edit track b.instructions b'.instructions
  exits : ∀ r ∈ termUses b'.term, r ∈ termUses b.term ∧ track r
  targets : (successors b'.term).map Edge.target = (successors b.term).map Edge.target

structure Changes (track : Live) (u v : FiniteUnit) : Prop where
  entry : v.code.entry = u.code.entry
  keys : v.keys = u.keys
  atBlock : ∀ pc b, u.code.blocks pc = some b →
    ∃ b', v.code.blocks pc = some b' ∧ BlockEdit track b b'
  absent : ∀ pc, u.code.blocks pc = none → v.code.blocks pc = none

variable {u v : FiniteUnit} {track : Live}

theorem Changes.edges_eq (c : Changes track u v) : edges v = edges u := by
  funext pc
  unfold edges
  cases hb : u.code.blocks pc with
  | none => rw [c.absent _ hb]; rfl
  | some b =>
    obtain ⟨b', hb', edit⟩ := c.atBlock _ _ hb
    simpa only [hb', Option.map_some, Option.getD_some] using edit.targets

private theorem row_sublist (c : Changes track u v)
    (f : Block u.code.width → List Nat) (g : Block v.code.width → List Nat)
    (sub : ∀ b b', BlockEdit track b b' → (g b').Sublist (f b)) :
    (v.rows fun _ => g).Sublist (u.rows fun _ => f) := by
  unfold FiniteUnit.rows
  rw [c.keys]
  induction u.keys with
  | nil => exact .slnil
  | cons pc _ ih =>
    refine List.Sublist.append ?_ ih
    dsimp only
    cases hb : u.code.blocks pc with
    | none => rw [c.absent _ hb]; exact .refl _
    | some b =>
      obtain ⟨b', hb', edit⟩ := c.atBlock _ _ hb
      rw [hb']
      exact sub _ _ edit

theorem Changes.preserves (c : Changes track u v) (h : Valid u) : Valid v := by
  constructor
  · rw [c.keys, c.entry, c.edges_eq]
    exact h.reachable
  · have sub : (sites v).Sublist (sites u) :=
      List.Sublist.append
        (row_sublist c Block.params Block.params fun _ _ edit => by
          rw [edit.params]; exact List.filter_sublist)
        (row_sublist c (fun b => written b.instructions) (fun b => written b.instructions)
          fun _ _ edit => edit.code.sublist)
    exact sub.nodup h.unique
  · intro pc b' hb'
    cases hb : u.code.blocks pc with
    | none => rw [c.absent _ hb] at hb'; contradiction
    | some b =>
      obtain ⟨y, hy, edit⟩ := c.atBlock _ _ hb
      rw [hb'] at hy
      cases hy
      apply edit.code.defined edit.exits (h.uses _ _ hb)
      intro r hr atUse
      rcases atUse with param | ⟨src, srcBlock, hs, ne, dom, defn⟩
      · exact .inl (by rw [edit.params]; exact List.mem_filter.mpr ⟨param, hr⟩)
      · obtain ⟨new, hn, change⟩ := c.atBlock _ _ hs
        refine .inr ⟨src, new, hn, ne, ?_, ?_⟩
        · unfold dominates; rw [c.entry, c.edges_eq]; exact dom
        · rw [change.params]
          exact defn.imp (fun p => List.mem_filter.mpr ⟨p, hr⟩)
            (change.code.preserves r hr)

private theorem retained_arg {ps args : List Nat} (links : Linked track ps args)
    (r : Nat) (h : r ∈ filterArgs track ps args) : r ∈ args ∧ track r := by
  induction ps generalizing args with
  | nil => contradiction
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons a args =>
      have next := ih (args := args) (fun i j h => links i j (List.mem_cons_of_mem _ h))
      have rest := fun h => And.intro (List.mem_cons_of_mem a (next h).1) (next h).2
      simp only [filterArgs] at h
      split at h
      · rename_i hp
        rcases List.mem_cons.mp h with rfl | tail
        · exact ⟨List.mem_cons_self, links p _ List.mem_cons_self hp⟩
        · exact rest tail
      · exact rest h

private theorem retained_uses {pc b} (hb : u.code.blocks pc = some b) :
    ∀ r ∈ termUses (term u b.term), r ∈ termUses b.term ∧ live u r := by
  have same : controlUses (term u b.term) = controlUses b.term := by cases b.term <;> rfl
  intro r hr
  rw [termUses, same, successors_term] at hr
  rcases List.mem_append.mp hr with c | arg
  · exact ⟨List.mem_append_left _ c, controller hb r c⟩
  obtain ⟨e, he, mem⟩ := List.mem_flatMap.mp arg
  obtain ⟨src, hs, rfl⟩ := List.mem_map.mp he
  obtain ⟨target, ht, fit⟩ := FiniteUnit.target_block hb hs
  have len : target.params.length = src.args.length := by simpa using congrArg List.length fit
  simp only [edge, params, ht, Option.map_some, Option.getD_some, remove_args _ _ _ len] at mem
  obtain ⟨orig, used⟩ := retained_arg (linked hb hs ht) r mem
  exact ⟨List.mem_append_right _ (List.mem_flatMap.mpr ⟨src, hs, orig⟩), used⟩

private theorem required_uses {w : Nat → Nat} (i : Instruction w) : required i ⊆ (info i).uses := by
  cases i with
  | store _ _ bits | observedStore _ _ bits => cases bits <;> simp [required]
  | _ => exact List.Subset.refl _

theorem sweep_edits {w : Nat → Nat} (xs : List (Instruction w))
    (cov : ∀ i ∈ xs, Covered track (info i)) : Edit track xs (sweep track xs) := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    have tail := ih (fun j h => cov j (List.mem_cons_of_mem _ h))
    rw [sweep, List.filter_cons]
    split
    · rename_i keep
      exact .keep rfl (fun r h => ⟨h, (cov i List.mem_cons_self).uses keep r (required_uses i h)⟩)
        tail
    · rename_i removed
      apply Edit.drop _ tail
      intro r dst hr
      exact removed (by simp [Info.keep, dst, Projected.sirKeep_eq, hr])

theorem dce (h : Valid u) : Valid (Dce.apply u) := by
  refine Changes.preserves (u := u) (track := live u) ⟨rfl, rfl, ?_, ?_⟩ h
  · intro pc b hb
    refine ⟨block u b, by simp [Dce.apply, prune, hb], remove_params _ _,
      sweep_edits _ (covered hb), retained_uses hb, ?_⟩
    simp [block, successors_term, List.map_map, Function.comp_def, edge]
  · intro pc absent
    simp [Dce.apply, prune, absent]

private theorem rewrite_info {w : Nat → Nat} (four : Bool) (rule : Pass) (i : Instruction w) :
    (info i).dst = (info (rewrite four rule i)).dst ∧
    required (rewrite four rule i) ⊆ required i := by
  cases i with
  | localOp op =>
    cases op with
    | mux =>
      cases rule with
      | mux =>
        simp only [rewrite, projected, mux_eq, foldMux]
        split
        · exact ⟨rfl, List.cons_subset.mpr ⟨by simp [required, info, pureDef], List.nil_subset _⟩⟩
        · exact ⟨rfl, List.Subset.refl _⟩
      | _ => exact ⟨rfl, List.Subset.refl _⟩
    | ident => cases rule <;> exact ⟨rfl, List.Subset.refl _⟩
    | other extra =>
      cases extra with
      | chain =>
        cases rule with
        | parity =>
          simp only [rewrite, projected]
          split <;> exact ⟨rfl, List.Subset.refl _⟩
        | _ => exact ⟨rfl, List.Subset.refl _⟩
      | masked => cases rule <;> exact ⟨rfl, List.Subset.refl _⟩
      | region region =>
        cases region <;> cases rule <;> exact ⟨rfl, List.Subset.refl _⟩
  | _ => exact ⟨rfl, List.Subset.refl _⟩

theorem local_rule (h : Valid u) (four : Bool) (stage : Stage) :
    Valid (Pipeline.localRule four stage u) := by
  refine Changes.preserves (u := u) (track := fun _ => true) ⟨rfl, rfl, ?_, ?_⟩ h
  · intro pc b hb
    let f := fun i => if stage.select u.code pc i then rewrite four stage.rule i else i
    refine ⟨{b with instructions := b.instructions.map f}, ?_, ?_, ?_,
      fun _ h => ⟨h, rfl⟩, rfl⟩
    · simp only [Pipeline.localRule, rewriteUnit, hb]; rfl
    · exact (List.filter_eq_self.mpr (fun _ _ => rfl)).symm
    · change Edit _ b.instructions (b.instructions.map f)
      induction b.instructions with
      | nil => exact .nil
      | cons i xs ih =>
        have eq : (info i).dst = (info (f i)).dst ∧ required (f i) ⊆ required i := by
          unfold f
          split
          · exact rewrite_info _ _ _
          · exact ⟨rfl, List.Subset.refl _⟩
        exact .keep eq.1 (fun _ h => ⟨eq.2 h, rfl⟩) ih
  · intro pc absent
    simp [Pipeline.localRule, rewriteUnit, absent]

private theorem split_edits {w : Nat → Nat} (limit : Nat) (pick : SplitCommit.Choose)
    (xs : List (Instruction w)) : Edit (fun _ => true) xs (xs.flatMap (SplitCommit.expand limit pick)) := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    rw [List.flatMap_cons]
    have unchanged : Edit (fun _ => true) (i :: xs) (i :: xs.flatMap (SplitCommit.expand limit pick)) :=
      .keep rfl (fun _ h => ⟨h, rfl⟩) ih
    cases i with
    | commit src dst off bits triggers =>
      cases hp : pick src dst off bits with
      | none => simpa [SplitCommit.expand, SplitCommit.replacement, hp] using unchanged
      | some c =>
        simp only [SplitCommit.expand, SplitCommit.replacement, hp, Option.bind_eq_bind,
          Option.bind_some]
        split
        · apply Edit.drop (by intro r h; contradiction)
          induction c.ranges with
          | nil => exact ih
          | cons _ _ rest => exact Edit.insert rfl rfl rest
        · exact unchanged
    | _ => exact unchanged

theorem split_commits (h : Valid u) (plan : SplitCommit.Plan) :
    Valid (SplitCommit.apply plan u) := by
  refine Changes.preserves (u := u) (track := fun _ => true) ⟨rfl, rfl, ?_, ?_⟩ h
  · intro pc b hb
    refine ⟨{b with instructions := b.instructions.flatMap (SplitCommit.expand plan.limit (plan.choose u.code pc))}, ?_, ?_, split_edits ..,
      fun _ hr => ⟨hr, rfl⟩, rfl⟩
    · simp only [SplitCommit.apply, SplitCommit.rewrite, hb]; rfl
    · exact (List.filter_eq_self.mpr (fun _ _ => rfl)).symm
  · intro pc absent
    simp [SplitCommit.apply, SplitCommit.rewrite, absent]

private theorem unchanged {w : Nat → Nat} (xs : List (Instruction w)) :
    Edit (fun _ => true) xs xs := by
  induction xs with
  | nil => exact .nil
  | cons _ _ ih => exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih

private theorem remove_commit {w : Nat → Nat} (pre post : List (Instruction w))
    (p : Publication.Range) :
    Edit (fun _ => true) (pre ++ Publication.publish p :: post) (pre ++ post) := by
  induction pre with
  | nil => exact .drop (by intro _ h; contradiction) (unchanged post)
  | cons _ _ ih => exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih

theorem sink (h : Valid u) (q : Sink.Plan u) : Valid q.apply := by
  refine Changes.preserves (u := u) (track := fun _ => true) ⟨rfl, rfl, ?_, ?_⟩ h
  · intro pc b hb
    refine ⟨q.edit pc b, ?_, ?_, ?_, fun _ hr => ⟨hr, rfl⟩, rfl⟩
    · simp only [Sink.Plan.apply, Sink.Plan.rewrite, hb]; rfl
    · exact (List.filter_eq_self.mpr (fun _ _ => rfl)).symm
    · simp only [Sink.Plan.edit]
      split
      · rename_i eq
        subst pc
        have := Option.some.inj (hb.symm.trans q.existsJoin)
        subst b
        rw [q.code]
        exact remove_commit _ _ _
      · cases src : q.sources pc with
        | none => exact unchanged _
        | some r =>
          obtain ⟨pre, post, eq, _⟩ := (q.pred _ _ hb r src).1
          rw [eq]
          refine Edit.reuse (unchanged _) rfl ?_
          intro x hx
          refine ⟨r.store q.range.src, List.mem_append_right _ List.mem_cons_self, ?_⟩
          have same (n) (fit : n ≤ u.code.width r.reg) :
              required (w := u.code.width) (.store q.range.src q.range.off n r.reg fit) =
              required (w := u.code.width) (.store q.range.dst q.range.off n r.reg fit) := by
            cases n <;> rfl
          exact (same _ r.fit).symm ▸ (show x ∈ required (r.store q.range.dst) from hx)
  · intro pc absent
    simp [Sink.Plan.apply, Sink.Plan.rewrite, absent]

theorem path_reachable {pc path} (p : Path u.code.entry (edges u) pc path) :
    pc ∈ Reachable.reachable u := by
  induction p with
  | start => exact Reachable.entry u
  | @step src _ dst _ h ih =>
    unfold edges at h
    cases hb : u.code.blocks src with
    | none => simp [hb] at h
    | some b =>
      simp only [hb, Option.map_some, Option.getD_some] at h
      obtain ⟨e, he, rfl⟩ := List.mem_map.mp h
      exact Reachable.successor ih hb he

/-- The Rust verifier also rejects unreachable blocks. Reachability
    cleanup is therefore the identity on fully verified input. The
    separate equivalence theorem allows unreachable input as well. -/
theorem all_reachable (h : Valid u) : Reachable.apply u = u := by
  have keep : ∀ pc ∈ u.keys, Reachable.retain u pc := by
    intro pc hp
    obtain ⟨_, path⟩ := h.reachable pc hp
    exact (Reachable.retain_iff _ _).mpr (path_reachable path)
  have same : Reachable.prune u = u.code := by
    have eq : (fun pc => if Reachable.retain u pc then u.code.blocks pc else none) =
        u.code.blocks := by
      funext pc
      cases hb : u.code.blocks pc with
      | none => simp
      | some b => rw [if_pos (keep pc (u.covers _ _ hb))]
    simp only [Reachable.prune, eq]
  cases u
  simp only [Reachable.apply, same, List.filter_eq_self.mpr keep]

theorem pipeline (h : Valid u) (four : Bool) (phases : List Pipeline.Phase) :
    Valid (Pipeline.run four phases u) := by
  induction phases generalizing u with
  | nil => exact h
  | cons phase phases ih =>
    apply ih
    cases phase with
    | localRule stage => exact local_rule h four stage
    | removeUnreachable => simpa only [Pipeline.transform, all_reachable h]
    | eliminateDead => exact dce h
    | storeForward limit permit => exact Forwarding.preserves limit permit four h
    | partialForward limit => exact Partial.preserves limit four h
    | reschedule limit => exact (Schedule.rule limit four).valid h
    | coalesceStores plan => exact (Coalesce.rule plan four).valid h
    | splitWideCommits plan => exact split_commits h plan
    | sinkCommit join index =>
      simp only [Pipeline.transform]
      cases Sink.plan join index u with
      | none => exact h
      | some q => exact sink h q

#print axioms dce
#print axioms sink
#print axioms pipeline
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution

theorem Related.trans {x y z : Executable} (xy : Related x y) (yz : Related y z) :
    Related x z := by
  obtain ⟨r, h⟩ := xy
  obtain ⟨s, g⟩ := yz
  refine ⟨fun i a k c => ∃ j b, r i a j b ∧ s j b k c, h.params.trans g.params, ?_, ?_⟩
  · rintro m _ rfl seed
    exact ⟨_, _, h.start _ _ rfl seed, g.start _ _ rfl seed⟩
  rintro i a k c ⟨j, b, pre, post⟩
  obtain ⟨left, p⟩ := h.block _ _ _ _ pre
  obtain ⟨right, q⟩ := g.block _ _ _ _ post
  refine ⟨left.trans right, ?_⟩
  generalize (x.runBlock i a).2 = l, (y.runBlock j b).2 = m, (z.runBlock k c).2 = n at *
  cases p with
  | exit _ same =>
    cases q with | exit _ eq => exact .exit _ (same.trans eq)
  | go st =>
    cases q with | go next => exact .go ⟨_, _, st, next⟩

namespace SSA
variable {w : Nat → Nat}
theorem defined.terminal {k : Terminator} {xs : Code w} {a : Set} (h : defined k xs a) :
    ∀ r ∈ termUses k, after a xs r := by
  induction xs generalizing a with
  | nil => rw [after_nil]; exact h
  | cons i xs ih => rw [after_cons]; exact ih h.2
end SSA

namespace Copies
open SSA Dce
variable {u : FiniteUnit} {h : Valid u} {pc : Nat} {b : Block u.code.width}

def rel (h : Valid u) (pc : Nat) (s : Frame u.code.width) (pc' : Nat) (t : Frame u.code.width) :=
  pc = pc' ∧ s = t ∧ (subst h).Same (prior u pc) s

theorem finish_sound (hb : u.code.blocks pc = some b) {s : Frame u.code.width}
    (eq : (subst h).Same (after (available u pc b.params) b.instructions) s) :
    ControlRel (rel h) (finish u.code b.term s)
      (finish (transform h) ((subst h).term b.term) s) := by
  have use := (h.uses _ _ hb).terminal
  simp only [finish, transform, eq.choose b.term use]
  cases picked : choose b.term s with
  | inr => exact .exit _ rfl
  | inl e =>
    have he := choose_mem picked
    obtain ⟨target, ht, _⟩ := FiniteUnit.target_block hb he
    have args : ∀ r ∈ e.args, after (available u pc b.params) b.instructions r :=
      fun r m => use _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e, he, m⟩))
    simp only [Sum.map_inl, Subst.edge, ht, Option.map_some, Option.bind_some, Subst.block,
      eq.transfer target.params e.args s args]
    cases run : transfer s target.params e.args s with
    | none => exact .exit _ rfl
    | some out => exact .go ⟨rfl, rfl, incoming hb ht he eq run⟩

theorem trace (h : Valid u) (read : Explicit u) (four : Bool) :
    Related (lower four u.code) (lower four (apply h).code) := by
  refine ⟨rel h, by simp [lower, signature, apply, transform, Subst.block, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl seed
    exact ⟨rfl, rfl, fun r a => False.elim (entry_prior u r a)⟩
  rintro pc s _ _ ⟨rfl, rfl, eq⟩
  simp only [lower, apply, transform]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl, .exit _ rfl⟩
  | some b =>
    obtain ⟨same, carry⟩ := same_body read (h.scope hb) ((prior_ready h hb).enter h hb)
      (enter hb eq) (FiniteUnit.rows_subset hb (fun _ b => b.instructions)) four
    simp only [Option.map_some, Subst.block, same]
    refine ⟨trivial, ?_⟩
    cases stop : (body four u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ rfl
    | none => exact finish_sound hb (carry stop)

/-- Whole-frame callbacks are private to the synthetic bit-extraction
    model and can redefine any register. No copy is forwarded past one. -/
def optimize (h : Valid u) : FiniteUnit :=
  if (instructions u).any (fun i => (info i).readsAll) then u else Dce.apply (apply h)

theorem sound (h : Valid u) (four : Bool) :
    Related (lower four u.code) (lower four (optimize h).code) := by
  unfold optimize
  split
  · exact .refl _
  · rename_i clean
    have read : Explicit u := by simpa [Explicit] using clean
    exact (trace h read four).trans (Dce.unit_sound _ _)

theorem preserves (h : Valid u) : Valid (optimize h) := by
  unfold optimize
  split
  · exact h
  · exact SSA.dce (valid h)

#print axioms Related.trans
#print axioms finish_sound
#print axioms trace
#print axioms sound
#print axioms preserves
end Copies
end Optimizer.Sir.Execution
