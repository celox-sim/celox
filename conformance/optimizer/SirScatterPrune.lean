import SirPack
import SirScatterPass

namespace Optimizer.Sir.Execution.Scatter.Prune
open SSA Dce
variable {u : FiniteUnit} {pc d : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {i : Instruction u.code.width}

/-- The local cleanup does not prune block parameters. Every transfer
    operand is a root, even on the branch not taken by a particular run. -/
def exits : Terminator → List Nat
  | .jump e => e.args
  | .branch c y n => c :: Projected.Scatter.Prune.arguments y.args n.args
  | .switch sel .. => [sel]
  | .ret | .error _ => []

theorem exits_eq (k : Terminator) : exits k = termUses k := by
  cases k with
  | switch _ cases _ =>
    simp [termUses,successors,Projected.controlUses,exits,List.flatMap_map]
  | _ => simp [termUses,successors,Projected.controlUses,exits,Projected.Scatter.Prune.arguments]

def roots (u : FiniteUnit) :=
  u.rows fun _ b => exits b.term ++ b.instructions.flatMap fun i =>
    if Projected.Scatter.Prune.seed (Projected.Scatter.Prune.pureRow (info i).effects) then (info i).uses else []

def reached (u : FiniteUnit) :=
  Worklist.mark .onPop (definitions u) (roots u)

def needed (u : FiniteUnit) : Live := (reached u).contains

def paramsOf (u : FiniteUnit) := u.rows fun _ b => b.params

/-- Track all preserved parameters too. Under SSA, a parameter cannot
    name a candidate instruction result. -/
def track (u : FiniteUnit) : Live := fun r => needed u r || (paramsOf u).contains r

theorem initial (hb : u.code.blocks pc = some b)
    (h : d ∈ termUses b.term) : track u d := by
  have mem : d ∈ roots u :=
    FiniteUnit.rows_subset hb _ (List.mem_append_left _ ((exits_eq _).symm ▸ h))
  simp only [track, Bool.or_eq_true]
  exact .inl (List.contains_iff_mem.mpr
    ((Worklist.mark_spec .onPop (definitions u) (roots u)).1 mem))

theorem lookup (h : Valid u) (d : Nat) :
    (Worklist.table (definitions u) d).getD [] = Worklist.inputs d (definitions u) := by
  have disjoint := h.unique
  rw [sites, ← definition_keys, List.nodup_append] at disjoint
  exact Worklist.lookup_eq _ disjoint.2.1 d

/-- Unfold the terminating generic traversal with the extracted skip
    condition and the per-definition table, including a missing definition. -/
theorem pop (h : Valid u) (done todo : List Nat) (r : Nat) :
    Worklist.run .onPop (definitions u) done (r :: todo) =
    if Projected.Scatter.Prune.skip (!(done.contains r)) then Worklist.run .onPop (definitions u) done todo else
      Worklist.run .onPop (definitions u) (r :: done)
        (Worklist.enqueue .onPop (r :: done) todo ((Worklist.table (definitions u) r).getD [])) := by
  rw [Worklist.run,lookup h]
  simp only [Projected.Scatter.Prune.skip,Bool.not_not,List.contains_iff_mem]

theorem tracked_result (h : Valid u) (mem : i ∈ instructions u)
    (dst : (info i).dst = some d) : track u d = needed u d := by
  have row : (d, (info i).uses) ∈ definitions u := List.mem_flatMap.mpr ⟨i,mem,by simp [dst]⟩
  have used : d ∈ (definitions u).map Prod.fst := List.mem_map.mpr ⟨_,row,rfl⟩
  have nd := h.unique
  rw [sites, ← definition_keys, List.nodup_append] at nd
  have absent : d ∉ paramsOf u := fun m => nd.2.2 _ m _ used rfl
  simp [track,absent]

theorem pure_dst {w : Nat → Nat} (i : Instruction w) (effect : ¬(info i).effects) :
    ∃ d, (info i).dst = some d := by
  cases i with
  | localOp op =>
    cases op with
    | other extra =>
      cases extra with
      | region => exact False.elim (effect rfl)
      | _ => exact ⟨_, rfl⟩
    | _ => exact ⟨_, rfl⟩
  | effect | store | observedStore | commit | runtimeEvent => exact False.elim (effect rfl)
  | _ => exact ⟨_, rfl⟩

theorem coverage (h : Valid u) (read : Copies.Explicit u) (hb : u.code.blocks pc = some b)
    (i : Instruction u.code.width) (m : i ∈ b.instructions) : Covered (track u) (info i) := by
  have mem : i ∈ instructions u := FiniteUnit.rows_subset hb (fun _ t => t.instructions) m
  refine ⟨?_,fun a => False.elim (by simp [read i mem] at a)⟩
  intro kept r arg
  simp only [track,Bool.or_eq_true]
  left
  apply List.contains_iff_mem.mpr
  by_cases effect : (info i).effects
  · apply (Worklist.mark_spec .onPop (definitions u) (roots u)).1
    apply FiniteUnit.rows_subset hb
    apply List.mem_append_right
    exact List.mem_flatMap.mpr ⟨i,m,by simpa [Projected.Scatter.Prune.seed,Projected.Scatter.Prune.pureRow,effect]⟩
  · obtain ⟨d,dst⟩ := pure_dst i effect
    have row : (d, (info i).uses) ∈ definitions u := List.mem_flatMap.mpr ⟨i,mem,by simp [dst]⟩
    have dep : track u d := by simpa [Info.keep,Projected.sirKeep_eq,dst,effect] using kept
    rw [tracked_result h mem dst] at dep
    exact (Worklist.mark_spec .onPop (definitions u) (roots u)).2.1.row row
      (List.contains_iff_mem.mp dep) arg
#print axioms exits_eq
#print axioms initial
#print axioms lookup
#print axioms pop
#print axioms tracked_result
#print axioms pure_dst
#print axioms coverage
end Optimizer.Sir.Execution.Scatter.Prune

namespace Optimizer.Sir.Execution.Scatter.Prune
open SSA Dce
variable {u : FiniteUnit} {pc d : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {i : Instruction u.code.width}

def remove (u : FiniteUnit) (i : Instruction u.code.width) :=
  Projected.Scatter.Prune.pureRow (info i).effects &&
    Projected.Scatter.Prune.dead ((info i).dst.map (needed u))

def erased (u : FiniteUnit) :=
  (instructions u).filterMap fun i =>
    if Projected.Scatter.Prune.erase (remove u i) then (info i).dst else none

def register (u : FiniteUnit) (key : Nat) :=
  Projected.Scatter.Prune.keepReg ((erased u).contains key)

theorem keep_eq (h : Valid u) (mem : i ∈ instructions u) :
    Projected.Scatter.Prune.retain (remove u i) = (info i).keep (track u) := by
  by_cases effect : (info i).effects
  · simp only [remove,Projected.Scatter.Prune.retain,Projected.Scatter.Prune.pureRow,
      Info.keep,Projected.sirKeep_eq,effect]
    cases (info i).dst <;> rfl
  · obtain ⟨d,dst⟩ := pure_dst i effect
    simp [remove,Projected.Scatter.Prune.retain,Projected.Scatter.Prune.pureRow,
      Projected.Scatter.Prune.dead,Info.keep,Projected.sirKeep_eq,effect,dst,tracked_result h mem dst]

theorem erased_iff (h : Valid u) :
    d ∈ erased u ↔ ∃ i ∈ instructions u, (info i).dst = some d ∧ ¬(info i).keep (track u) := by
  simp only [erased, List.mem_filterMap, Projected.Scatter.Prune.erase]
  constructor
  · rintro ⟨j,m,e⟩
    split at e
    · rename_i r
      exact ⟨j,m,e,by rw [← keep_eq h m]; simp [Projected.Scatter.Prune.retain,r]⟩
    · contradiction
  · rintro ⟨j,m,dst,drop⟩
    rw [← keep_eq h m] at drop
    simp [Projected.Scatter.Prune.retain] at drop
    exact ⟨j,m,by simp [drop,dst]⟩

theorem still_present (h : Valid u) (tracked : track u d) : register u d := by
  suffices d ∉ erased u by simp [register,Projected.Scatter.Prune.keepReg,this]
  intro m
  obtain ⟨j,_,dst,drop⟩ := (erased_iff h).mp m
  exact drop (by simp [Info.keep,Projected.sirKeep_eq,dst,tracked])

def block (u : FiniteUnit) (b : Block u.code.width) :=
  { b with instructions := b.instructions.filter fun i => Projected.Scatter.Prune.retain (remove u i) }

theorem body_eq (h : Valid u) (hb : u.code.blocks pc = some b) :
    (block u b).instructions = sweep (track u) b.instructions := by
  apply List.filter_congr
  intro j m
  exact keep_eq h (FiniteUnit.rows_subset hb (fun _ t => t.instructions) m)

def unit (u : FiniteUnit) : ExecutionUnit :=
  { u.code with blocks := fun i => (u.code.blocks i).map (block u) }

def optimize (u : FiniteUnit) : FiniteUnit where
  code := unit u
  keys := u.keys
  covers := by
    intro i _ hb
    obtain ⟨b,h,_⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers i b h
  valid := by
    have eq : layout (unit u) = layout u.code := by
      funext i; simp only [layout,unit,Option.map_map]; rfl
    unfold validCFG
    rw [eq]; exact u.valid

theorem changes (h : Valid u) (read : Copies.Explicit u) : Changes (track u) u (optimize u) := by
  refine ⟨rfl,rfl,?_,?_⟩
  · intro pc b hb
    refine ⟨block u b,by simp [optimize,unit,hb],?_,?_,fun _ m => ⟨m,initial hb m⟩,rfl⟩
    · change b.params = _
      symm
      apply List.filter_eq_self.mpr
      intro r m
      have seen : r ∈ paramsOf u := FiniteUnit.rows_subset hb (fun _ t => t.params) m
      simp [track,seen]
    · rw [body_eq h hb]
      exact sweep_edits _ (coverage h read hb)
  · intro pc miss; simp [optimize,unit,miss]

theorem preserves (h : Valid u) (read : Copies.Explicit u) : Valid (optimize u) :=
  (changes h read).preserves h

theorem explicit (read : Copies.Explicit u) : Copies.Explicit (optimize u) := by
  intro j m
  change Instruction u.code.width at j
  obtain ⟨k,_,mem⟩ := List.mem_flatMap.mp m
  change j ∈ (((u.code.blocks k).map (block u)).map Block.instructions).getD [] at mem
  cases hb : u.code.blocks k with
  | none => simp [hb] at mem
  | some b =>
    simp only [hb,Option.map_some,Option.getD_some,block] at mem
    exact read _ (FiniteUnit.rows_subset hb (fun _ t => t.instructions) (List.mem_filter.mp mem).1)
#print axioms keep_eq
#print axioms erased_iff
#print axioms still_present
#print axioms body_eq
#print axioms changes
#print axioms preserves
#print axioms explicit
end Optimizer.Sir.Execution.Scatter.Prune

namespace Optimizer.Sir.Execution.Scatter.Prune
open SSA Dce
variable {u : FiniteUnit} {pc d : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {i : Instruction u.code.width}

/-- The register map remains defined on every operand and destination of
    every retained row. This includes an unused result of an effectful call. -/
theorem retained (h : Valid u) (read : Copies.Explicit u) (hb : u.code.blocks pc = some b)
    (m : i ∈ (block u b).instructions) :
    (∀ r ∈ (info i).uses, register u r) ∧ (∀ r, (info i).dst = some r → register u r) := by
  rw [body_eq h hb] at m
  obtain ⟨inBlock,keep⟩ := List.mem_filter.mp m
  have seen : i ∈ instructions u := FiniteUnit.rows_subset hb (fun _ t => t.instructions) inBlock
  refine ⟨fun _ arg => still_present h ((coverage h read hb i inBlock).uses keep _ arg),?_⟩
  intro r dst
  suffices r ∉ erased u by simp [register,Projected.Scatter.Prune.keepReg,this]
  intro m
  obtain ⟨j,mem,hit,removed⟩ := (erased_iff h).mp m
  have nd : (written (instructions u)).Nodup := by
    rw [Copies.written_unit]
    exact (List.nodup_append.mp h.unique).2.1
  have same : i = j := unique_destination nd seen mem dst hit
  exact removed (same ▸ keep)

theorem boundary (h : Valid u) (hb : u.code.blocks pc = some b)
    (m : d ∈ b.params ++ termUses b.term) : register u d := by
  apply still_present h
  rcases List.mem_append.mp m with param | arg
  · have seen : d ∈ paramsOf u := FiniteUnit.rows_subset hb (fun _ t => t.params) param
    simp [track,seen]
  · exact initial hb arg

/-- The traversal is the least set closed under table lookups. Extra
    definitions in a cycle cannot make themselves live. -/
theorem minimal (h : Valid u) (xs : List Nat) (base : roots u ⊆ xs)
    (closed : ∀ r ∈ xs, (Worklist.table (definitions u) r).getD [] ⊆ xs) : reached u ⊆ xs := by
  apply (Worklist.mark_spec .onPop (definitions u) (roots u)).2.2 xs _ base
  intro r m
  rw [← lookup h]
  exact closed r m
#print axioms retained
#print axioms boundary
#print axioms minimal
end Optimizer.Sir.Execution.Scatter.Prune

namespace Optimizer.Sir.Execution.Scatter.Prune
open SSA Dce
variable {u : FiniteUnit} {pc d : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {i : Instruction u.code.width}

def rel (u : FiniteUnit) (pc : Nat) (s : Frame u.code.width) (pc' : Nat)
    (t : Frame u.code.width) := pc = pc' ∧ Agree (track u) s t

theorem finish_ok (hb : u.code.blocks pc = some b) (h : Agree (track u) s t) :
    ControlRel (rel u) (finish u.code b.term s) (finish (unit u) b.term t) := by
  have link : FrameLink (fun r => track u r) s t := ⟨h.world,h.regs⟩
  simp only [finish,unit,link.chosen (fun _ m => initial hb m)]
  cases pick : choose b.term s with
  | inr => exact .exit _ h.world
  | inl e =>
    have edge := choose_mem pick
    obtain ⟨dst,ht,_⟩ := FiniteUnit.target_block hb edge
    have args := fun r m => initial (d := r) hb
      (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,edge,m⟩))
    have both := link.edge_ok (ps := dst.params) args link
    simp only [ht,Option.bind_some,Option.map_some,block]
    generalize transfer s dst.params e.args s = left, transfer t dst.params e.args t = right at both ⊢
    cases both with
    | none => exact .exit _ h.world
    | some h => exact .go ⟨rfl,h.world,h.regs⟩

theorem sound (valid : Valid u) (read : Copies.Explicit u) (four : Bool) :
    Related (lower four u.code) (lower four (optimize u).code) := by
  refine ⟨rel u, by simp [lower,signature,optimize,unit,block,Option.map_map,Function.comp_def],
    by rintro _ _ rfl _; exact ⟨rfl,rfl,fun _ _ => rfl⟩,?_⟩
  rintro i s _ t ⟨rfl,h⟩
  simp only [lower,optimize,unit]
  cases hb : u.code.blocks i with
  | none => exact ⟨rfl,.exit _ h.world⟩
  | some b =>
    simp only [Option.map_some,body_eq valid hb]
    obtain ⟨events,post,stop⟩ := body_sound four u.code.signed b.instructions h (coverage valid read hb)
    refine ⟨events,?_⟩
    simp only [stop]
    cases (body four u.code.signed (sweep (track u) b.instructions) t).2.2 with
    | none => exact finish_ok hb post
    | some => exact .exit _ post.world

theorem backwards {x y : Executable} (h : Related x y) : Related y x := by
  obtain ⟨rel,sim⟩ := h
  refine ⟨fun j t i s => rel i s j t,sim.params.symm,?_,?_⟩
  · intro m n same seed
    exact sim.start n m same.symm seed
  · intro j t i s eq
    obtain ⟨ev,ctl⟩ := sim.block i s j t eq
    refine ⟨ev.symm,?_⟩
    generalize (x.runBlock i s).2 = a, (y.runBlock j t).2 = b at ctl ⊢
    cases ctl with
    | exit status h => exact .exit status h.symm
    | go h => exact .go h

theorem backwards_pack (valid : Valid u) (read : Copies.Explicit u) (four : Bool) :
    Packed (lower four (optimize u).code) (lower four u.code) :=
  (backwards (sound valid read four)).packed

theorem all_inputs {α : Type} (p : Roots α) (units : α → FiniteUnit)
    (valid : ∀ k, Valid (units k)) (read : ∀ k, Copies.Explicit (units k))
    (four : Bool) (view : Memory → View) :
    Equivalent four view (p.map fun k => (units k).code) (p.map fun k => (optimize (units k)).code) :=
  equivalent_of_units p _ _ four view fun k => sound (valid k) (read k) four
#print axioms finish_ok
#print axioms sound
#print axioms backwards
#print axioms backwards_pack
#print axioms all_inputs
end Optimizer.Sir.Execution.Scatter.Prune
