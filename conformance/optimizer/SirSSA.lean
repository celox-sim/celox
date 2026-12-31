import SirDce
import Worklist

/- Structural SSA obligations used by the optimizer. A path records the
   preceding blocks in reverse order. Local uses can see parameters and
   earlier instructions, never a later definition in the same block. -/
namespace Optimizer.Sir.Execution.SSA
open Dce
open Projected (controlUses)

abbrev Set := Nat → Prop
variable {w v : Nat → Nat}

def written (code : List (Instruction w)) := code.filterMap (fun i => (info i).dst)

def sites (u : FiniteUnit) :=
  (u.rows fun _ b => b.params) ++ (u.rows fun _ b => written b.instructions)

def edges (u : FiniteUnit) (pc : Nat) :=
  ((u.code.blocks pc).map (fun b => (successors b.term).map Edge.target)).getD []

inductive Path (entry : Nat) (next : Nat → List Nat) : Nat → List Nat → Prop where
  | start : Path entry next entry []
  | step {pc path dst} (p : Path entry next pc path) (h : dst ∈ next pc) :
      Path entry next dst (pc :: path)

def dominates (u : FiniteUnit) (src pc : Nat) :=
  ∀ path, Path u.code.entry (edges u) pc path → src ∈ path

def available (u : FiniteUnit) (pc : Nat) (ps : List Nat) : Set := fun r =>
  r ∈ ps ∨ ∃ src b, u.code.blocks src = some b ∧ src ≠ pc ∧ dominates u src pc ∧
    (r ∈ b.params ∨ r ∈ written b.instructions)

def termUses (t : Terminator) := controlUses t ++ (successors t).flatMap Edge.args

-- Match verify.rs. A zero-width store has no required source.
def required (i : Instruction w) :=
  match i with
  | .store _ _ 0 .. | .observedStore _ _ 0 .. => []
  | i => (info i).uses

def defined (t : Terminator) : List (Instruction w) → Set → Prop
  | [], a => ∀ r ∈ termUses t, a r
  | i :: xs, a =>
    (∀ r ∈ required i, a r) ∧ defined t xs (fun r => a r ∨ (info i).dst = some r)

structure Valid (u : FiniteUnit) : Prop where
  reachable : ∀ pc ∈ u.keys, ∃ path, Path u.code.entry (edges u) pc path
  unique : (sites u).Nodup
  uses : ∀ pc b, u.code.blocks pc = some b →
    defined b.term b.instructions (available u pc b.params)

theorem definition_keys (u : FiniteUnit) :
    (definitions u).map Prod.fst = u.rows (fun _ b => written b.instructions) := by
  have keys (xs : List (Instruction u.code.width)) :
      (xs.flatMap (fun i => match (info i).dst with
        | some d => [(d, (info i).uses)]
        | none => [])).map Prod.fst = written xs := by
    induction xs with
    | nil => rfl
    | cons i xs ih =>
      simp only [written] at *
      cases h : (info i).dst <;> simp [h, ih]
  refine Eq.trans (keys (instructions u)) ?_
  simp only [instructions, FiniteUnit.rows, written, List.filterMap_flatMap]
  apply congrArg (fun f => u.keys.flatMap f)
  funext pc
  cases u.code.blocks pc <;> rfl

/-- The concrete definition lookup has priority over parameter inputs.
    SSA gives both uniqueness and disjointness, so no row is shadowed. -/
theorem definition_lookup {u : FiniteUnit} (h : Valid u) (reg : Nat) :
    let incomingRows := u.rows fun _ b => (successors b.term).flatMap (incoming u)
    (Worklist.table (definitions u) reg).getD (Worklist.inputs reg incomingRows) =
      Worklist.inputs reg (graph u) := by
  have unique := h.unique
  rw [sites, ← definition_keys, List.nodup_append] at unique
  apply Worklist.lookup_or_inputs _ _ unique.2.1
  intro k hk member
  obtain ⟨⟨p, args⟩, hrow, rfl⟩ := List.mem_map.mp member
  obtain ⟨pc, _, row⟩ := List.mem_flatMap.mp hrow
  cases hb : u.code.blocks pc with
  | none => simp [hb] at row
  | some b =>
    simp only [hb, Option.map_some, Option.getD_some] at row
    obtain ⟨e, he, hm⟩ := List.mem_flatMap.mp row
    obtain ⟨⟨x, a⟩, hpair, eq⟩ := List.mem_map.mp hm
    cases eq
    obtain ⟨target, ht, _⟩ := FiniteUnit.target_block hb he
    have hp := (List.of_mem_zip hpair).1
    simp only [params, ht, Option.map_some, Option.getD_some] at hp
    exact unique.2.2 _ (FiniteUnit.rows_subset ht (fun _ t => t.params) hp) _ hk rfl

/-- The change to each instruction may drop inputs, but keeps its output
    name. A deleted instruction cannot define a tracked register. -/
inductive Edit (live : Live) : List (Instruction w) → List (Instruction v) → Prop where
  | nil : Edit live [] []
  | keep {i j xs ys} (dst : (info i).dst = (info j).dst)
      (reads : ∀ r ∈ required j, r ∈ required i ∧ live r) (tail : Edit live xs ys) :
      Edit live (i :: xs) (j :: ys)
  | drop {i xs ys} (dead : ∀ r, (info i).dst = some r → ¬live r) (tail : Edit live xs ys) :
      Edit live (i :: xs) ys
  | insert {j xs ys} (dst : (info j).dst = none) (reads : required j = [])
      (tail : Edit live xs ys) : Edit live xs (j :: ys)
  | reuse {xs ys j} (tail : Edit live xs ys) (dst : (info j).dst = none)
      (prior : ∀ r ∈ required j, ∃ i ∈ ys, r ∈ required i) : Edit live xs (ys ++ [j])

variable {live : Live} {xs : List (Instruction w)} {ys : List (Instruction v)}

theorem Edit.sublist (h : Edit live xs ys) : (written ys).Sublist (written xs) := by
  induction h with
  | nil => exact .slnil
  | reuse _ dst _ ih =>
    simpa only [written, List.filterMap_append, List.filterMap_cons, dst,
      List.filterMap_nil, List.append_nil] using ih
  | insert dst _ _ ih =>
    simpa only [written, List.filterMap_cons, dst] using ih
  | @drop i xs ys _ _ ih =>
    simp only [written, List.filterMap_cons] at *
    split
    · exact ih
    · exact .cons _ ih
  | @keep i j xs ys same _ _ ih =>
    simp only [written, List.filterMap_cons, same] at *
    split
    · exact ih
    · exact .cons_cons _ ih

theorem Edit.preserves (h : Edit live xs ys) (r : Nat) (hr : live r) (mem : r ∈ written xs) :
    r ∈ written ys := by
  induction h with
  | nil => contradiction
  | reuse _ _ _ ih =>
    simp only [written, List.filterMap_append]
    exact List.mem_append_left _ (ih mem)
  | insert dst _ _ ih =>
    simpa only [written, List.filterMap_cons, dst] using ih mem
  | drop dead _ ih =>
    obtain ⟨i, hi, hd⟩ := List.mem_filterMap.mp mem
    rcases List.mem_cons.mp hi with rfl | tail
    · exact False.elim (dead _ hd hr)
    · exact ih (List.mem_filterMap.mpr ⟨_, tail, hd⟩)
  | keep same _ _ ih =>
    obtain ⟨i, hi, hd⟩ := List.mem_filterMap.mp mem
    apply List.mem_filterMap.mpr
    rcases List.mem_cons.mp hi with rfl | tail
    · exact ⟨_, List.mem_cons_self, same.symm.trans hd⟩
    · obtain ⟨j, hj, dst⟩ := List.mem_filterMap.mp (ih (List.mem_filterMap.mpr ⟨_, tail, hd⟩))
      exact ⟨_, List.mem_cons_of_mem _ hj, dst⟩

private theorem reuse_last {k : Terminator} {a : Set} {j : Instruction v}
    (h : defined k ys a) (known : ∀ r ∈ required j, a r ∨ ∃ i ∈ ys, r ∈ required i) :
    defined k (ys ++ [j]) a := by
  induction ys generalizing a with
  | nil =>
    refine ⟨?_, fun r hr => .inl (h _ hr)⟩
    intro r hr
    simpa using known r hr
  | cons i ys ih =>
    refine ⟨h.1, ih h.2 ?_⟩
    intro r hr
    rcases known r hr with available | ⟨x, hx, rx⟩
    · exact .inl (.inl available)
    rcases List.mem_cons.mp hx with rfl | rest
    · exact .inl (.inl (h.1 _ rx))
    · exact .inr ⟨_, rest, rx⟩

theorem Edit.defined {s t : Terminator} (h : Edit live xs ys)
    (edges : ∀ r ∈ termUses t, r ∈ termUses s ∧ live r)
    {a b : Set} (ha : SSA.defined s xs a) (incl : ∀ r, live r → a r → b r) :
    SSA.defined t ys b := by
  induction h generalizing a b with
  | nil => exact fun r hr => incl r (edges r hr).2 (ha _ (edges r hr).1)
  | reuse _ _ prior ih =>
    exact reuse_last (ih ha incl) (fun r hr => .inr (prior r hr))
  | insert _ reads _ ih =>
    exact ⟨by simp [reads], ih ha (fun r hr h => .inl (incl r hr h))⟩
  | drop dead _ ih =>
    refine ih ha.2 ?_
    intro r hr h
    exact h.elim (incl r hr) (fun d => False.elim (dead r d hr))
  | keep dst reads _ ih =>
    exact ⟨fun r hr => incl _ (reads r hr).2 (ha.1 _ (reads r hr).1),
      ih ha.2 fun r hr h => h.imp (incl r hr) (fun e => dst.symm.trans e)⟩

#print axioms definition_lookup
#print axioms Edit.defined
end Optimizer.Sir.Execution.SSA
