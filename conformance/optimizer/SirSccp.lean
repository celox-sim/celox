import SirPasses
import SirSccpQueue
import SirSubstitution

/- Removing edges can leave a previously valid program with unreachable
   definitions. The reachability pass removes exactly those blocks.
   Every surviving use still has its dominating definition. -/
namespace Optimizer.Sir.Execution.SSA
open Worklist Reachable
variable {u v : FiniteUnit} {pc : Nat} {xs : List Nat}

theorem defined.extend {w : Nat → Nat} {k : Terminator} {code : Code w} {a b : Set}
    (ok : defined k code a) (more : ∀ r, a r → b r) : defined k code b := by
  induction code generalizing a b with
  | nil => exact fun _ m => more _ (ok _ m)
  | cons i tail ih =>
    exact ⟨fun _ m => more _ (ok.1 _ m), ih ok.2 (fun _ m => m.imp_left (more _))⟩

theorem Path.embed {e f : Nat → List Nat} {entry : Nat}
    (p : Path entry e pc xs) (sub : ∀ i, e i ⊆ f i) : Path entry f pc xs := by
  induction p with
  | start => exact .start
  | step _ m ih => exact .step ih (sub _ m)

theorem reachable_path (m : pc ∈ reachable u) : ∃ ys, Path u.code.entry (edges u) pc ys := by
  classical
  let visited := u.keys.filter fun i => decide (∃ ys, Path u.code.entry (edges u) i ys)
  have entry : [u.code.entry] ⊆ visited := by
    obtain ⟨b, hb⟩ := u.entry_block
    intro i mem
    obtain rfl := List.mem_singleton.mp mem
    exact List.mem_filter.mpr ⟨u.covers _ _ hb, decide_eq_true ⟨[], .start⟩⟩
  have closed : Closed (graph u) visited := by
    intro i mem q via
    obtain ⟨xs, path⟩ := of_decide_eq_true (List.mem_filter.mp mem).2
    obtain ⟨next, row, hit⟩ := mem_inputs.mp via
    obtain ⟨j, _, atBlock⟩ := List.mem_flatMap.mp row
    cases hb : u.code.blocks j with
    | none => simp [hb] at atBlock
    | some b =>
      simp [hb] at atBlock
      obtain ⟨rfl, rfl⟩ := atBlock
      obtain ⟨e, he, rfl⟩ := (targets_mem _ _).mp hit
      obtain ⟨t, ht, _⟩ := FiniteUnit.target_block hb he
      refine List.mem_filter.mpr ⟨u.covers _ _ ht, decide_eq_true ⟨_, .step path ?_⟩⟩
      simp only [edges, hb, Option.map_some, Option.getD_some]
      exact List.mem_map_of_mem he
  have hit := (mark_spec .onPop (graph u) [u.code.entry]).2.2 visited closed entry m
  exact of_decide_eq_true (List.mem_filter.mp hit).2

theorem prune_path :
    Path (apply u).code.entry (edges (apply u)) pc xs ↔ Path u.code.entry (edges u) pc xs := by
  constructor
  · intro p
    apply p.embed
    intro i
    simp only [edges, apply, prune, retain_iff]
    split
    · exact List.Subset.refl _
    · simp
  · intro p
    induction p with
    | start => exact .start
    | step pre hit ih =>
      apply Path.step ih
      simp only [edges, apply, prune, retain_iff, if_pos (path_reachable pre)]
      exact hit

theorem prune_rows (u : FiniteUnit) (f : Block u.code.width → List Nat) :
    ((apply u).rows fun _ b => f b).Sublist (u.rows fun _ b => f b) := by
  simp only [FiniteUnit.rows, apply, prune]
  induction u.keys with
  | nil => exact .refl _
  | cons i ks ih =>
    simp only [List.filter_cons, List.flatMap_cons]
    split
    · rename_i hit
      simp only [List.flatMap_cons, if_pos hit]
      exact List.Sublist.append (.refl _) ih
    · exact ih.trans (List.sublist_append_right _ _)

theorem prune_valid (unique : (sites u).Nodup)
    (uses : ∀ i b, u.code.blocks i = some b →
      defined b.term b.instructions (available u i b.params)) : Valid (apply u) := by
  constructor
  · intro i hit
    obtain ⟨ys, p⟩ := reachable_path ((retain_iff u i).mp (List.mem_filter.mp hit).2)
    exact ⟨ys, prune_path.mpr p⟩
  · exact (List.Sublist.append (prune_rows u Block.params)
      (prune_rows u fun b => written b.instructions)).nodup unique
  · intro i b hb
    simp only [apply, prune, retain_iff] at hb
    split at hb
    · rename_i live
      obtain ⟨xs, p⟩ := reachable_path live
      apply (uses _ _ hb).extend
      rintro r (arg | ⟨src, t, ht, ne, dom, defn⟩)
      · exact .inl arg
      · obtain ⟨_, path, _⟩ := p.prefixPath (dom xs p)
        refine .inr ⟨src, t, ?_, ne, fun ys visit => dom ys (prune_path.mp visit), defn⟩
        simp [apply, prune, path_reachable path, ht]
    · contradiction

#print axioms prune_valid
#print axioms defined.extend
#print axioms Path.embed
#print axioms reachable_path
#print axioms prune_path
#print axioms prune_rows
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Sccp.Layout
open SSA
open VectorQueue (Policy)
variable {u : FiniteUnit} (l : Layout u) (a : Table u.code.width)

theorem fewer (i : Nat) : edges (l.unit a) i ⊆ edges u i := by
  simp only [edges, unit, transform]
  cases h : u.code.blocks i with
  | none => exact List.Subset.refl _
  | some b =>
    intro dst mem
    obtain ⟨e, he, rfl⟩ := List.mem_map.mp mem
    exact List.mem_map_of_mem (edges_subset a b.term he)

theorem same_sites : sites (l.unit a) = sites u := by
  simp only [sites, FiniteUnit.rows, unit, transform]
  congr 1 <;> apply congrArg (fun f => u.keys.flatMap f) <;> funext i <;>
    (cases hb : u.code.blocks i <;> first | rfl | simp [replace, Sccp.written_eq, l.source _ _ hb])

theorem available_more (i : Nat) (ps : List Nat) (r : Nat) (mem : available u i ps r) :
    available (l.unit a) i ps r := by
  rcases mem with arg | ⟨src, b, hb, ne, dom, use⟩
  · exact .inl arg
  refine .inr ⟨src, l.replace a src b, by simp [unit, transform, hb], ne, ?_, ?_⟩
  · exact fun path visit => dom path (visit.embed (l.fewer a))
  · change r ∈ b.params ∨ r ∈ written (edited a (l.rows src))
    rw [Sccp.written_eq, l.source _ _ hb]; exact use

theorem valid (h : Valid u) : Valid (Reachable.apply (l.unit a)) := by
  apply prune_valid
  · rw [l.same_sites]; exact h.unique
  intro i b hb
  simp only [unit, transform, Option.map_eq_some_iff] at hb
  obtain ⟨orig, ho, rfl⟩ := hb
  have uses := h.uses _ _ ho
  rw [← l.source _ _ ho] at uses
  exact (defined_edit uses a).extend (l.available_more a i orig.params)

/-- Even if the executable set is conservative, all the surviving
    targets are in the set before the final reachability sweep. -/
theorem reachable_active (p : Policy) (h : Valid u) {i : Nat}
    (live : i ∈ Reachable.reachable (l.unit (l.solve p).values)) :
    (l.solve p).executable i := by
  obtain ⟨_, path⟩ := reachable_path live
  clear live
  induction path with
  | start => exact (l.fixed p h).1
  | @step src _ target _ hit ih =>
    simp only [edges, unit, transform] at hit
    cases hb : u.code.blocks src with
    | none => simp [hb] at hit
    | some b =>
      simp only [hb, Option.map_some, Option.getD_some, replace] at hit
      obtain ⟨e, he, rfl⟩ := List.mem_map.mp hit
      exact (((l.fixed p h).2 src ih b hb).2 _ he).1

#print axioms fewer
#print axioms same_sites
#print axioms available_more
#print axioms valid
#print axioms reachable_active
end Optimizer.Sir.Execution.Sccp.Layout

namespace Optimizer.Sir.Execution.Sccp.Layout
open SSA Dce
open VectorQueue (Policy)
variable {u : FiniteUnit} (l : Layout u) (p : Policy)

/-- Pruning inactive blocks during SCCP and then marking reachable
    blocks selects exactly the same keys as the final sweep alone. -/
theorem active_filter (h : Valid u) :
    (u.keys.filter (l.solve p).executable).filter
      (Reachable.retain (l.unit (l.solve p).values)) =
    (Reachable.apply (l.unit (l.solve p).values)).keys := by
  let r := Reachable.retain (l.unit (l.solve p).values)
  change (u.keys.filter _).filter r = u.keys.filter r
  rw [List.filter_filter]
  apply List.filter_congr
  intro i _
  cases hr : r i
  · rfl
  · rw [l.reachable_active p h ((Reachable.retain_iff _ _).mp hr)]; rfl

/-- One pass of sparse conditional constant propagation, with the
    control-flow and definition cleanup used by the SIR pipeline. -/
def optimize : FiniteUnit :=
  if (instructions u).any (fun i => (info i).readsAll) then u
  else Dce.apply (Reachable.apply (l.unit (l.solve p).values))

theorem sound (h : Valid u) :
    Related (lower l.four u.code) (lower l.four (l.optimize p).code) := by
  unfold optimize
  split
  · exact .refl _
  · rename_i clean
    have read : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    exact (l.trace p h read).trans ((Reachable.unit_sound _ _).trans
      (Dce.unit_sound (Reachable.apply _) _))

theorem preserves (h : Valid u) : Valid (l.optimize p) := by
  unfold optimize
  split
  · exact h
  · exact SSA.dce (l.valid _ h)

#print axioms active_filter
#print axioms sound
#print axioms preserves
end Optimizer.Sir.Execution.Sccp.Layout
