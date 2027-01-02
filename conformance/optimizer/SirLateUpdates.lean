import SirPassCalls

namespace Optimizer.Sir.Execution.Postprocess.Serial
open Projected.Late.Sequential
variable {α : Type} {four : Bool}

def switches : Switches :=
  ⟨loopKey,scatterKey,indexedKey,sinkKey,dispatchKey,branchKey,gvnKey,simplifyKey⟩

theorem same_switches : switches = lanes := rfl

theorem mode (four elements : Bool) : aliasMode four elements = four := rfl

theorem alias_trigger (enabled : Enabled) (empty : Bool) :
    (enabled identityKey && registerMap empty) = (enabled .identity && !empty) := rfl

theorem same_branch (h calls : Bool) : branchAllowed h calls = allowed .branch h calls := rfl

theorem same_repair (h calls : Bool) : repairAllowed h calls = allowed .repair h calls := rfl

def marks (p : Optimization.Program α) (a : α) :=
  (p.units a).keys.max?.getD watermark

theorem same_watermark (p : Optimization.Program α) : marks p = snapshot p := rfl

/-- Branchification, repair and compression run together for one
    observer before the next. The other stages each visit every unit. -/
def groups : List (List Step) :=
  [[.loop],[.scatter],[.indexed],[.sink],[.dispatch],[.branch,.repair,.compress],[.gvn],[.simplify]]

theorem stages : groups.flatten = order := rfl

def selected (enabled : Enabled) (group : List Step) :=
  group.filter fun x => enabled (key switches x)

theorem combined (enabled : Enabled) :
    groups.flatMap (selected enabled) = choose lanes enabled := by
  change groups.flatMap (List.filter _) = _
  rw [List.flatMap_def,← List.filter_flatten,stages]
  rfl

def passes (enabled : Enabled) (owners : List α) :=
  groups.flatMap fun group =>
    owners.flatMap fun a => (selected enabled group).map (Visit.mk a)
#print axioms same_switches
#print axioms mode
#print axioms alias_trigger
#print axioms same_branch
#print axioms same_repair
#print axioms same_watermark
#print axioms stages
#print axioms combined
end Optimizer.Sir.Execution.Postprocess.Serial

namespace Optimizer.Sir.Execution.Postprocess.Serial
open Projected.Late.Sequential
variable {α : Type} {four : Bool}

variable [DecidableEq α]

def atUnit (a : α) (xs : List (Visit α)) :=
  xs.filterMap fun v => if v.owner = a then some v.step else none

theorem segment (xs : List Step) (a b : α) :
    atUnit a (xs.map (Visit.mk b)) = if b = a then xs else [] := by
  induction xs with
  | nil => simp [atUnit]
  | cons x xs ih =>
    by_cases same : b = a <;> simp [atUnit,same] at ih ⊢ <;> exact ih

theorem concat {β : Type} (a : α) (xs : List β) (f : β → List (Visit α)) :
    atUnit a (xs.flatMap f) = xs.flatMap (fun b => atUnit a (f b)) := by
  rw [atUnit,List.filterMap_flatMap]
  rfl

theorem block (a : α) (owners : List α) (once : owners.Nodup) (xs : List Step) :
    atUnit a (owners.flatMap fun b => xs.map (Visit.mk b)) =
      if a ∈ owners then xs else [] := by
  rw [concat]
  induction owners with
  | nil => simp
  | cons b bs ih =>
    obtain ⟨fresh,rest⟩ := List.nodup_cons.mp once
    rw [List.flatMap_cons,segment,ih rest]
    by_cases h : b = a
    · subst b; simp [fresh]
    · simp [h,Ne.symm h]

theorem sequential (enabled : Enabled) (owners : List α) (once : owners.Nodup) (a : α) :
    atUnit a (passes enabled owners) = if a ∈ owners then choose lanes enabled else [] := by
  rw [passes,concat]
  by_cases h : a ∈ owners
  · simp only [block a owners once,h,↓reduceIte]
    exact combined enabled
  · simp [block a owners once,h]

theorem concurrent (enabled : Enabled) (owners : List α) (once : owners.Nodup) (a : α) :
    atUnit a (parallel enabled (some owners)) = if a ∈ owners then choose lanes enabled else [] := by
  rw [parallel_eq]
  exact block _ owners once _

theorem same_passes (enabled : Enabled) (owners : List α) (once : owners.Nodup) (a : α) :
    atUnit a (passes enabled owners) = atUnit a (parallel enabled (some owners)) :=
  (sequential enabled owners once a).trans (concurrent enabled owners once a).symm
#print axioms segment
#print axioms concat
#print axioms block
#print axioms sequential
#print axioms concurrent
#print axioms same_passes
end Optimizer.Sir.Execution.Postprocess.Serial

namespace Optimizer.Sir.Execution.Postprocess.Serial
open Projected.Late.Sequential
variable {α : Type} {four : Bool}

open Optimization
variable [DecidableEq α] (c : Context α) (enabled : Enabled)

/-- The alias phase can change the program and object layout. Keep its
    output and the earlier watermark source distinct. -/
def sequentialRun (o : Controller α four) (original afterAliases : Optimization.Program α)
    (owners : List α) :=
  execute c o (marks original) afterAliases (passes enabled owners)

theorem all_inputs (o : Controller α four) (original p : Optimization.Program α)
    (owners : List α) :
    Builder.Preserves c four p (sequentialRun c enabled o original p owners) :=
  sequence _ _ _ _ _

theorem local_owners (o : Controller α four) (original p : Optimization.Program α)
    (owners : List α) {a : α} (off : a ∉ owners) :
    (sequentialRun c enabled o original p owners).units a = p.units a := by
  apply untouched
  intro v m
  obtain ⟨group,_,seen⟩ := List.mem_flatMap.mp m
  obtain ⟨b,h,scheduled⟩ := List.mem_flatMap.mp seen
  obtain ⟨_,_,rfl⟩ := List.mem_map.mp scheduled
  exact fun eq => off (eq.symm ▸ h)

/-- The two schedules may choose different local rewrites or observe
    different watermarks. They agree on all requests when started with
    the same post-alias program and visibility context. -/
theorem compare {V : Type} (left right : Controller α four)
    (original p : Optimization.Program α) (owners : List α) (once : owners.Nodup)
    (read : List (Nat → Cell) → V) :
    Equivalent four (c.view read) (c.program (sequentialRun c enabled left original p owners).units)
      (c.program (perLane c right enabled p owners).units) := by
  intro mem requests
  have l := (all_inputs c enabled left original p owners).2 read mem requests
  have r := (observers c right enabled p owners once).2 read mem requests
  exact l.symm.trans r
#print axioms all_inputs
#print axioms local_owners
#print axioms compare
end Optimizer.Sir.Execution.Postprocess.Serial
