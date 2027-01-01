import SirJumps
import SirSSACheck

namespace Optimizer.Sir.Execution.Bypass.Plan
open SSA Dce
variable {u : FiniteUnit} {i : Nat} {b : Block u.code.width}
  {s t l v : Frame u.code.width} {es : List RuntimeEvent} {four : Bool} (p : Plan u)

theorem last (hb : u.code.blocks i = some b) (visible : ¬p.hide i)
    (link : FrameLink p.stable l v)
    (step : (lower four u.code).runBlock i s = (es, finish u.code b.term l)) :
    ∃ c, RunBlocks (lower four u.code) i s es c ∧
      ControlRel p.rel c (finish u.code (p.rewrite b.term) v) := by
  have uses (r) (m : r ∈ termUses b.term) :=
    p.local_read hb (List.mem_append_right _ m) visible
  generalize eq : p.rewrite b.term = k
  have view := p.view hb
  rw [eq] at view
  generalize orig : b.term = old at view
  cases view with
  | skip clear =>
    rw [← orig] at clear ⊢
    refine ⟨_, .last step, p.follows hb clear link id ?_ ?_⟩
    · simp [link.chosen uses]
    · intro e he
      exact ⟨rfl, List.map_congr_left (fun _ m => congrArg (Value.mk _)
        (link.regs _ (uses _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨_,he,m⟩)))))⟩
  | @hop e a gone ha fit =>
    have ready : ∀ x ∈ e.args, p.stable x := by
      intro x m
      apply uses
      rw [orig]
      exact List.mem_append_right _ (List.mem_flatMap.mpr ⟨_,List.mem_cons_self,m⟩)
    obtain ⟨after,tr,ctrl⟩ := p.through gone ha fit link ready
    simp only [orig, finish, choose, ha, Option.bind_some, tr] at step
    refine ⟨_, ?_,ctrl⟩
    have next : (lower four u.code).runBlock e.target after = ([],finish u.code a.term after) := by
      rw [Point.runs ha, p.empty e.target gone a ha]
      rfl
    simpa only [List.append_nil] using RunBlocks.cons step (.last next)

theorem batch (h : Valid u) (read : Copies.Explicit u) (four : Bool) :
    Packed (lower four u.code) (lower four p.unit.code) := by
  refine ⟨p.rel, by simp [lower, signature, unit, change, block, Option.map_map, Function.comp_def], fun _ _ => ⟨rfl,p.keep,.refl ..⟩, ?_⟩
  rintro i s _ t ⟨rfl,visible,link⟩
  cases hb : u.code.blocks i with
  | none =>
    refine ⟨.exit .invalid s.world, .last ?_, ?_⟩
    · simp [lower,unit,change,hb]
    · simp only [lower,unit,change,hb,Option.map_none]; exact .exit _ link.world
  | some b =>
    have uses : defined b.term b.instructions p.stable :=
      (h.scope hb).restrict fun _ m _ _ => p.local_read hb m visible
    obtain ⟨same,status,world,post⟩ := link.same_body uses
      (fun i m => read i (FiniteUnit.rows_subset hb (fun _ b => b.instructions) m))
      four u.code.signed
    rw [Point.runs (u := p.unit) (b := p.block b) (by simp [unit,change,hb])]
    simp only [Point.eval, block,unit,change, ← status]
    generalize left : body four u.code.signed b.instructions s = a at *
    generalize right : body four u.code.signed b.instructions t = z at *
    rcases a with ⟨es,l,err⟩; rcases z with ⟨fs,v,stop⟩
    simp only at same status world post
    subst fs stop
    cases err with
    | some code =>
      refine ⟨.exit code l.world,.last ?_,.exit code world⟩
      rw [Point.runs hb]; simp only [Point.eval,left]; rfl
    | none =>
      have finish' := p.finish_eq (p.rewrite b.term) v
      simp only [change] at finish'
      rw [finish']
      exact p.last hb visible ((post rfl).sub fun _ m => .inl m) (by
        rw [Point.runs hb]; simp only [Point.eval,left])

theorem sound (h : Valid u) (read : Copies.Explicit u) (four : Bool) :
    Packed (lower four u.code) (lower four (Reachable.apply p.unit).code) :=
  (p.batch h read four).trans (Reachable.unit_sound _ _).packed

#print axioms last
#print axioms batch
#print axioms sound
end Optimizer.Sir.Execution.Bypass.Plan

namespace Optimizer.Sir.Execution.Bypass
open SSA Projected

/-- Numeric tags identify register types including signedness and the
    two-state or four-state representation. Only equality is used. -/
abbrev Types := Nat → Nat
abbrev Pred := Terminator × Edge

def incoming (u : FiniteUnit) (j : Nat) :=
  u.rows fun _ b =>
    ((successors b.term).filter (fun e => e.target == j)).map (fun e => (b.term,e))

def jump (a : Pred) := match a.1 with | .jump _ => true | _ => false

def typeOK {w} (types : Types) (b : Block w) (e : Edge) :=
  match b.term with
  | .branch r .. => bypassType (types (lookup b.params e.args r)) (types r)
  | _ => true

def outgoing (j : Nat) : Terminator → Bool
  | .jump e => !bypassCycle j e.target
  | .branch .. | .switch .. => true
  | _ => false

def outside (u : FiniteUnit) (j : Nat) (ps : List Nat) :=
  (u.rows fun k b => [bypassOutside j k && ps.any (reads b.term b.instructions).contains]).any id

def eligible (types : Types) (u : FiniteUnit) (j : Nat) :=
  match u.code.blocks j with
  | none => false
  | some b =>
    let preds := incoming u j
    let jumps := preds.filter jump
    bypassEntry j u.code.entry && b.instructions.isEmpty && !b.params.isEmpty &&
      !(outside u j b.params) && outgoing j b.term &&
      bypassIncoming jumps.length preds.length && jumps.all (fun a => typeOK types b a.2)

variable {u : FiniteUnit} {i j r : Nat} {types : Types}
  {b t : Block u.code.width} {e : Edge}

theorem incoming_mem (hb : u.code.blocks i = some b) (he : e ∈ successors b.term) :
    (b.term,e) ∈ incoming u e.target := by
  apply FiniteUnit.mem_rows.mpr
  exact ⟨_,_,hb,List.mem_map.mpr ⟨e,List.mem_filter.mpr ⟨he,beq_self_eq_true _⟩,rfl⟩⟩

theorem filter_spec (ok : eligible types u j) (ht : u.code.blocks j = some t) :
    j ≠ u.code.entry ∧ t.instructions = [] ∧ outside u j t.params = false ∧ outgoing j t.term ∧
    (∀ a ∈ incoming u j, jump a ∧ typeOK types t a.2) := by
  simp only [eligible, ht, bypass_entry, bypass_incoming, Bool.and_eq_true,
    bne_iff_ne, beq_iff_eq, List.isEmpty_iff, Bool.not_eq_true', List.all_eq_true] at ok
  obtain ⟨⟨⟨⟨⟨⟨ne,empty⟩,_⟩,priv⟩,edge⟩,_,len⟩,ty⟩ := ok
  have all := List.length_filter_eq_length_iff.mp len.symm
  exact ⟨ne,empty,priv,edge,fun a m => ⟨all _ m,ty a (List.mem_filter.mpr ⟨m,all _ m⟩)⟩⟩

theorem privacy (ok : eligible types u j) (ht : u.code.blocks j = some t) (arg : r ∈ t.params)
    (hb : u.code.blocks i = some b) (m : r ∈ reads b.term b.instructions) : i = j := by
  have clear := (filter_spec ok ht).2.2.1
  apply Classical.byContradiction
  intro ne
  have hit : outside u j t.params = true := by
    refine List.any_eq_true.mpr ⟨true, FiniteUnit.mem_rows.mpr ⟨i,b,hb,?_⟩,rfl⟩
    simp only [List.mem_singleton, eq_comm (a := true), Bool.and_eq_true, bypass_outside, bne_iff_ne]
    exact ⟨ne, List.any_eq_true.mpr ⟨r,arg,List.contains_iff_mem.mpr m⟩⟩
  exact Bool.false_ne_true (clear.symm.trans hit)

theorem only_jump (ok : eligible types u e.target) (hb : u.code.blocks i = some b)
    (he : e ∈ successors b.term) : b.term = .jump e ∧ i ≠ e.target := by
  obtain ⟨t,ht,_⟩ := FiniteUnit.target_block hb he
  have yes := ((filter_spec ok ht).2.2.2.2 _ (incoming_mem hb he)).1
  have eq : b.term = .jump e := by
    generalize b.term = k at he yes ⊢
    cases k <;> simp_all [jump, successors]
  refine ⟨eq, ?_⟩
  intro self
  rw [← self] at ok
  have out := (filter_spec ok hb).2.2.2.1
  simp [eq, outgoing, bypass_cycle, self] at out

theorem branch_type (ok : eligible types u e.target) (hb : u.code.blocks i = some b)
    (he : e ∈ successors b.term) (ht : u.code.blocks e.target = some t)
    {yes no : Edge} (br : t.term = .branch r yes no) :
    types (lookup t.params e.args r) = types r := by
  have ty := ((filter_spec ok ht).2.2.2.2 _ (incoming_mem hb he)).2
  simpa [typeOK,br,bypass_type] using ty

#print axioms incoming_mem
#print axioms filter_spec
#print axioms privacy
#print axioms only_jump
#print axioms branch_type
end Optimizer.Sir.Execution.Bypass

namespace Optimizer.Sir.Execution.Bypass
open SSA Projected

def adjacent (u : FiniteUnit) (i j : Nat) := decide (i ∈ edges u j ∨ j ∈ edges u i)

def consider (u : FiniteUnit) (ys : List Nat) (i : Nat) :=
  if bypassTake (ys.any (adjacent u i)) then i :: ys else ys

def Independent (u : FiniteUnit) (ys : List Nat) :=
  ∀ i ∈ ys, ∀ j ∈ ys, i ≠ j → j ∉ edges u i

def candidates (types : Types) (u : FiniteUnit) :=
  (u.keys.filter (eligible types u)).mergeSort (fun i j => i ≤ j)

def chosen (types : Types) (u : FiniteUnit) :=
  (candidates types u).foldl (consider u) []

variable {u : FiniteUnit} {types : Types} {i j : Nat} {ys : List Nat}

theorem one (ok : Independent u ys) (i : Nat) :
    Independent u (consider u ys i) ∧ ys ⊆ consider u ys i ∧ consider u ys i ⊆ i :: ys := by
  rw [consider,bypass_take]
  split
  next clear =>
    simp only [Bool.not_eq_true', List.any_eq_false, adjacent, decide_eq_true_eq,
      not_or] at clear
    refine ⟨?_,List.subset_cons_of_subset i (.refl _),.refl _⟩
    intro x mx y my ne
    rcases List.mem_cons.mp mx with rfl | m <;> rcases List.mem_cons.mp my with rfl | n
    · contradiction
    · exact (clear _ n).2
    · exact (clear _ m).1
    · exact ok _ m _ n ne
  next => exact ⟨ok,.refl _,List.subset_cons_of_subset i (.refl _)⟩

theorem scan (ok : Independent u ys) (xs : List Nat) :
    let out := xs.foldl (consider u) ys
    Independent u out ∧ ys ⊆ out ∧ out ⊆ xs ++ ys := by
  induction xs generalizing ys with
  | nil => exact ⟨ok,.refl _,.refl _⟩
  | cons i xs ih =>
    obtain ⟨pre,keep,subseq⟩ := one ok i
    obtain ⟨valid,kept,sub⟩ := ih pre
    refine ⟨valid,keep.trans kept,?_⟩
    intro x m
    rcases List.mem_append.mp (sub m) with h | new
    · exact List.mem_append_left _ (List.mem_cons_of_mem _ h)
    · rcases List.mem_cons.mp (subseq new) with rfl | m
      · exact List.mem_cons_self
      · exact List.mem_append_right _ m

theorem selected (types : Types) (u : FiniteUnit) :
    Independent u (chosen types u) ∧
    (∀ i ∈ chosen types u, i ∈ u.keys ∧ eligible types u i) := by
  obtain ⟨ok,_,sub⟩ := scan (u := u) (ys := []) (by simp [Independent]) (candidates types u)
  exact ⟨ok, fun _ m => by simpa [candidates] using sub m⟩

theorem empty_iff (types : Types) (u : FiniteUnit) :
    chosen types u = [] ↔ candidates types u = [] := by
  unfold chosen
  cases candidates types u with
  | nil => simp
  | cons i xs =>
    have keep := (scan (u := u) (ys := [i]) (by simp [Independent]) xs).2.1
    have hi := keep (a := i) List.mem_cons_self
    rw [List.foldl_cons, show consider u [] i = [i] by rfl]
    exact iff_of_false (fun eq => by simp [eq] at hi) (by simp)

def plan (types : Types) (u : FiniteUnit) : Plan u where
  hide := fun i => (chosen types u).contains i
  keep := by
    intro bad
    have ok := ((selected types u).2 _ (List.contains_iff_mem.mp bad)).2
    obtain ⟨b,hb⟩ := u.entry_block
    exact (filter_spec ok hb).1 rfl
  empty := fun i m _ hb =>
    (filter_spec ((selected types u).2 _ (List.contains_iff_mem.mp m)).2 hb).2.1
  localUse := fun i m _ ht _ arg _ _ hb use =>
    privacy ((selected types u).2 _ (List.contains_iff_mem.mp m)).2 ht arg hb use
  jumps := by
    intro i a hb e he gone
    have hit := List.contains_iff_mem.mp gone
    obtain ⟨jump,ne⟩ := only_jump ((selected types u).2 _ hit).2 hb he
    exact ⟨jump,fun bad => (selected types u).1 _ (List.contains_iff_mem.mp bad)
      _ hit ne (edge_in hb he)⟩

#print axioms one
#print axioms scan
#print axioms selected
#print axioms empty_iff
#print axioms plan
end Optimizer.Sir.Execution.Bypass

/- The new reachable set is exactly the original block list minus
   the selected IDs. No extra pruning is needed by the implementation. -/
namespace Optimizer.Sir.Execution.Bypass.Plan
open SSA Reachable
variable {u : FiniteUnit} {i j : Nat} {xs : List Nat} (p : Plan u)

theorem kept (m : i ∈ reachable p.unit) : ¬p.hide i := by
  obtain ⟨_, path⟩ := reachable_path m
  cases path with
  | start => exact p.keep
  | @step pc prev _ h e =>
    cases hb : u.code.blocks pc with
    | none => simp [edges,unit,change,hb] at e
    | some b =>
      simp only [edges,unit,change,hb,Option.map_some,Option.getD_some,block] at e
      obtain ⟨a,ha,rfl⟩ := List.mem_map.mp e
      exact (p.path hb ha).1

theorem forward (m : j ∈ edges u i) (live : i ∈ reachable p.unit) :
    (¬p.hide j ∧ j ∈ reachable p.unit) ∨
    (p.hide j ∧ ∀ k ∈ edges u j, k ∈ reachable p.unit) := by
  obtain ⟨b,hb⟩ := (located m).1
  have new : p.unit.code.blocks i = some (p.block b) := by simp [unit,change,hb]
  have succ (e : Edge) (he : e ∈ successors (p.rewrite b.term)) := successor live new (e := e) he
  simp only [edges,hb,Option.map_some,Option.getD_some] at m
  obtain ⟨e,he,rfl⟩ := List.mem_map.mp m
  have v := p.view hb
  generalize p.rewrite b.term = k at succ v
  generalize b.term = t at he v
  cases v with
  | skip ok => exact .inl ⟨ok _ he,succ e he⟩
  | @hop a c gone ht fit =>
    obtain rfl := List.mem_singleton.mp he
    refine .inr ⟨gone,?_⟩
    simp only [edges,ht,Option.map_some,Option.getD_some]
    intro k hk
    obtain ⟨d,hd,rfl⟩ := List.mem_map.mp hk
    apply succ ((subst fit).edge d)
    rw [Subst.successors_term]; exact List.mem_map_of_mem hd

theorem reachable_old (path : Path u.code.entry (edges u) i xs) :
    (¬p.hide i ∧ i ∈ reachable p.unit) ∨
    (p.hide i ∧ ∀ k ∈ edges u i, k ∈ reachable p.unit) := by
  induction path with
  | start => exact .inl ⟨p.keep,entry p.unit⟩
  | step _ edge ih =>
    rcases ih with ⟨_,live⟩ | ⟨_,next⟩
    · exact p.forward edge live
    · have m := next _ edge
      exact .inl ⟨p.kept m,m⟩

theorem survivors (h : Valid u) :
    (Reachable.apply p.unit).keys = u.keys.filter (fun i => !p.hide i) := by
  apply List.filter_congr
  intro i m
  obtain ⟨_,path⟩ := h.reachable _ m
  apply Bool.eq_iff_iff.mpr
  rw [retain_iff, Bool.not_eq_true', ← Bool.not_eq_true]
  exact ⟨p.kept, fun n => ((p.reachable_old path).resolve_right (fun v => n v.1)).2⟩

#print axioms kept
#print axioms forward
#print axioms reachable_old
#print axioms survivors
end Optimizer.Sir.Execution.Bypass.Plan

namespace Optimizer.Sir.Execution.Bypass
open SSA Reachable
variable {u : FiniteUnit} {types : Types} {bit : Nat}

def Branches (types : Types) (bit : Nat) (u : FiniteUnit) :=
  ∀ i b, u.code.blocks i = some b → ∀ c y n, b.term = .branch c y n → types c = bit

def batch (types : Types) (u : FiniteUnit) := Reachable.apply (plan types u).unit

theorem typed (safe : Branches types bit u) : Branches types bit (batch types u) := by
  intro i c hc r y n br
  simp only [batch,Reachable.apply,prune,retain_iff] at hc
  split at hc
  · obtain ⟨b,hb,rfl⟩ := Option.map_eq_some_iff.mp hc
    let p := plan types u
    change p.rewrite b.term = .branch r y n at br
    have v := p.view hb
    generalize p.rewrite b.term = k at br v
    generalize orig : b.term = t at v
    cases v with
    | skip => exact safe _ _ hb _ _ _ (orig.trans br)
    | @hop e a gone ha fit =>
      have he : e ∈ successors b.term := by rw [orig]; exact List.mem_cons_self
      have ok := ((selected types u).2 _ (List.contains_iff_mem.mp gone)).2
      cases term : a.term <;> simp only [term, Subst.term] at br <;> cases br
      exact (branch_type ok hb he ha term).trans (safe _ _ ha _ _ _ term)
  · contradiction

theorem explicit (types : Types) (h : Copies.Explicit u) : Copies.Explicit (batch types u) := by
  intro i hi
  obtain ⟨pc,b,hb,m⟩ := FiniteUnit.mem_rows.mp hi
  simp only [batch,Reachable.apply,prune] at hb
  split at hb
  · obtain ⟨a,ha,rfl⟩ := Option.map_eq_some_iff.mp hb
    exact h i (FiniteUnit.rows_subset ha (fun _ t => t.instructions) m)
  · contradiction

theorem smaller (types : Types) (u : FiniteUnit) (more : candidates types u ≠ []) :
    (batch types u).keys.length < u.keys.length := by
  have present := mt (empty_iff types u).mp more
  obtain ⟨i, m⟩ := List.exists_mem_of_ne_nil _ present
  have key := ((selected types u).2 _ m).1
  have sub : (batch types u).keys.Sublist u.keys := List.filter_sublist
  apply Nat.lt_of_not_le
  intro le
  rw [← sub.eq_of_length_le le] at key
  exact (plan types u).kept ((retain_iff _ _).mp (List.mem_filter.mp key).2)
    (List.contains_iff_mem.mpr m)

#print axioms typed
#print axioms explicit
#print axioms smaller
end Optimizer.Sir.Execution.Bypass

namespace Optimizer.Sir.Execution.Bypass
open SSA Dce
variable {u : FiniteUnit} {types : Types} {bit : Nat}

def loop (types : Types) (u : FiniteUnit) : FiniteUnit :=
  if _done : candidates types u = [] then u else loop types (batch types u)
termination_by u.keys.length
decreasing_by exact smaller _ _ _done

theorem loop_spec (types : Types) (h : Valid u) (read : Copies.Explicit u) (four : Bool) :
    let v := loop types u
    Valid v ∧ Packed (lower four u.code) (lower four v.code) ∧
      candidates types v = [] ∧ v.keys.Sublist u.keys ∧
      ∀ tag, Branches types tag u → Branches types tag v := by
  induction u using loop.induct types with
  | case1 u final =>
    rw [loop, dif_pos final]
    exact ⟨h,(Related.refl _).packed,final,.refl _,fun _ => id⟩
  | case2 u more ih =>
    rw [loop, dif_neg more]
    obtain ⟨valid,same,done,sub,typed'⟩ := ih ((plan types u).valid h) (explicit types read)
    exact ⟨valid, ((plan types u).sound h read four).trans same, done, sub.trans List.filter_sublist,
      fun tag ok => typed' tag (typed ok)⟩

def optimize (types : Types) (u : FiniteUnit) :=
  if (instructions u).any (fun i => (info i).readsAll) then u else loop types u

theorem preserves (types : Types) (h : Valid u) :
    Valid (optimize types u) ∧ (optimize types u).keys.Sublist u.keys ∧
      ∀ tag, Branches types tag u → Branches types tag (optimize types u) := by
  unfold optimize
  split
  · exact ⟨h,.refl _,fun _ => id⟩
  next clean =>
    have read : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    have result := loop_spec types h read true
    exact ⟨result.1,result.2.2.2⟩

theorem sound (types : Types) (h : Valid u) (four : Bool) :
    Packed (lower four u.code) (lower four (optimize types u).code) := by
  unfold optimize
  split
  · exact (Related.refl _).packed
  next clean =>
    have read : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    exact (loop_spec types h read four).2.1

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → FiniteUnit)
    (valid : ∀ a, Valid (units a)) (tags : α → Types) (four : Bool) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).code)
      (roots.map fun a => (optimize (tags a) (units a)).code) :=
  equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl, fun i {_ _} => congrArg i.drive, fun {_ _} => congrArg view⟩
    fun a => (sound (tags a) (valid a) four).aligned

#print axioms loop_spec
#print axioms preserves
#print axioms sound
#print axioms all_inputs
end Optimizer.Sir.Execution.Bypass

namespace Optimizer.Sir.Execution.Bypass.Examples
private def w (_ : Nat) := 1

private def input : FiniteUnit where
  code := ⟨w, fun _ => false, 0, fun pc => match pc with
    | 0 => some ⟨[], [.load 0 0 0, .load 1 0 1], .jump ⟨1,[0,1]⟩⟩
    | 1 => some ⟨[2,3], [], .branch 2 ⟨2,[3,2]⟩ ⟨3,[2,3]⟩⟩
    | 2 => some ⟨[4,5], [.runtimeEvent 2 [4,5]], .ret⟩
    | 3 => some ⟨[6,7], [.runtimeEvent 3 [6,7]], .ret⟩
    | _ => none⟩
  keys := [0,1,2,3]
  covers := by
    intro pc b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    refine ⟨⟨_, _,rfl⟩,?_⟩
    intro i ps t hb e he
    simp only [layout] at hb
    split at hb <;> simp at hb
    all_goals
      rcases hb with ⟨rfl,rfl⟩
      simp [successors] at he
    all_goals first
      | contradiction
      | subst e; exact ⟨_,_,rfl,rfl⟩
      | rcases he with rfl | rfl <;> exact ⟨_,_,rfl,rfl⟩

private def same : Types := fun _ => 0
private def other : Types := fun i => if i = 0 then 1 else 0

theorem valid : SSA.Valid input := SSA.check_iff.mp (by decide +kernel)

theorem choose_one : chosen same input = [1] := by
  have eq : input.keys.filter (eligible same input) = [1] := by decide +kernel
  rw [chosen,candidates,eq,List.mergeSort_singleton]
  rfl

theorem cross_type : chosen other input = [] := by
  have eq : input.keys.filter (eligible other input) = [] := by decide +kernel
  rw [chosen,candidates,eq,List.mergeSort_nil]
  rfl

theorem copied : (batch same input).keys = [0,2,3] ∧
    ((batch same input).code.blocks 0).map (fun b => SSA.termUses b.term) = some [0,1,0,0,1] := by
  constructor
  · rw [batch,Plan.survivors _ valid]
    simp only [plan,choose_one]
    decide +kernel
  · have live := Reachable.entry (plan same input).unit
    simp only [batch, Reachable.apply, Reachable.prune, Reachable.retain_iff,
      show 0 ∈ Reachable.reachable (plan same input).unit from live, ↓reduceIte]
    simp only [Plan.unit,Plan.change,plan,choose_one]
    decide +kernel

#print axioms valid
#print axioms choose_one
#print axioms cross_type
#print axioms copied
end Optimizer.Sir.Execution.Bypass.Examples
