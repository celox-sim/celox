import SirLatePass
import SirScatterMeasure
import SirSccp

namespace Optimizer.Sir.Execution.Scatter.Emit.Build
open SSA Dce Recognize ControlFlow Materialize Dependencies
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} (z : Build u) {i j r : Nat} {b : Block u.code.width}
  {xs ys : List Nat} {l : Label}

def node (label : Label) := number z.e.top label

theorem node_high (label : Label) : z.e.top < z.node label := ControlFlow.fresh _ _

theorem head_low : z.e.pc ≤ z.e.top := z.e.maximum _ (u.covers _ _ z.e.found)

theorem head_hit : z.unit.code.blocks z.e.pc = some z.head := by
  have found := z.installed_old z.e.found
  rw [old,if_pos rfl] at found
  exact found

theorem new_hit (yes : z.branch) (fit : fits z.count l) :
    z.unit.code.blocks (z.node l) = some (z.inserted l) := z.install yes fit

theorem old_hit (lo : i ≤ z.e.top) (ne : i ≠ z.e.pc) :
    z.unit.code.blocks i = u.code.blocks i := by
  have absent : i ∉ z.extra := by
    intro mem
    obtain ⟨_,l,_,rfl⟩ := z.extra_iff.mp mem
    exact Nat.not_lt.mpr lo (z.node_high l)
  simp only [unit,code,if_neg absent]
  cases u.code.blocks i <;> simp [old,ne]

theorem old_edges (lo : i ≤ z.e.top) (ne : i ≠ z.e.pc) :
    edges z.unit i = edges u i := by rw [edges,edges,z.old_hit lo ne]; rfl

theorem plain_edges (no : z.branch = false) : edges z.unit z.e.pc = edges u z.e.pc := by
  rw [edges,edges,z.head_hit,z.e.found]
  simp only [head,no,Bool.false_eq_true,↓reduceIte]; rfl

theorem branch_edges (yes : z.branch) :
    edges z.unit z.e.pc = [z.node .dynamic,z.tail 0] := by
  rw [edges,z.head_hit]
  simp only [head,yes,↓reduceIte,initial_eq]
  rfl

theorem dynamic_edges (yes : z.branch) :
    edges z.unit (z.node .dynamic) = [z.node .suffix] := by
  rw [edges,z.new_hit (l := .dynamic) yes trivial]; rfl

theorem suffix_edges (yes : z.branch) :
    edges z.unit (z.node .suffix) = edges u z.e.pc := by
  rw [edges,edges,z.new_hit (l := .suffix) yes trivial,z.e.found]; rfl

theorem test_edges (yes : z.branch) (lt : i < z.count) :
    edges z.unit (z.node (.test i)) = [z.node (.write i),z.tail (i+1)] := by
  rw [edges,z.new_hit (l := .test i) yes lt]
  simp only [inserted,next_eq]
  rfl

theorem write_edges (yes : z.branch) (lt : i < z.count) :
    edges z.unit (z.node (.write i)) = [z.node .suffix] := by
  rw [edges,z.new_hit (l := .write i) yes lt]; rfl

def Reaches (i : Nat) := ∃ ys, Path z.unit.code.entry (edges z.unit) i ys

theorem onward (path : z.Reaches i) (edge : j ∈ edges z.unit i) : z.Reaches j := by
  obtain ⟨_,visit⟩ := path
  exact ⟨_,.step visit edge⟩

theorem lift_path (path : Path u.code.entry (edges u) i xs) : z.Reaches i := by
  induction path with
  | start => exact ⟨_,.start⟩
  | @step src _ dst pre edge ih =>
    by_cases same : src = z.e.pc
    · subst src
      cases yes : z.branch with
      | false => exact z.onward ih (by rwa [z.plain_edges yes])
      | true =>
        have dyn : z.Reaches (z.node .dynamic) := z.onward ih (by rw [z.branch_edges yes]; simp)
        have last : z.Reaches (z.node .suffix) := z.onward dyn (by rw [z.dynamic_edges yes]; simp)
        exact z.onward last (by rwa [z.suffix_edges yes])
    · have lo := z.e.maximum _ (Branchify.Site.ends u edge).1
      exact z.onward ih (by rwa [z.old_edges lo same])
#print axioms node_high
#print axioms head_low
#print axioms head_hit
#print axioms new_hit
#print axioms old_hit
#print axioms old_edges
#print axioms plain_edges
#print axioms branch_edges
#print axioms dynamic_edges
#print axioms suffix_edges
#print axioms test_edges
#print axioms write_edges
#print axioms onward
#print axioms lift_path
end Optimizer.Sir.Execution.Scatter.Emit.Build

namespace Optimizer.Sir.Execution.Scatter.Emit.Build
open SSA Dce Recognize ControlFlow Materialize Dependencies
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} (z : Build u) {i j r : Nat} {b : Block u.code.width}
  {xs ys : List Nat} {l : Label}

theorem decision_path (yes : z.branch) (seen : z.Reaches z.e.pc) (lt : i < z.count) :
    z.Reaches (z.node (.test i)) := by
  induction i with
  | zero =>
    have ok : z.Reaches (z.tail 0) := z.onward seen (by rw [z.branch_edges yes]; simp)
    simpa [tail,tailEntry,lt,node] using ok
  | succ i ih =>
    have prev := ih (by omega)
    have ok : z.Reaches (z.tail (i+1)) :=
      z.onward prev (by rw [z.test_edges yes (by omega)]; simp)
    simpa [tail,tailEntry,lt,node] using ok

theorem reaches (h : Valid u) (key : i ∈ z.unit.keys) : z.Reaches i := by
  have before {j} (m : j ∈ u.keys) := z.lift_path (h.reachable j m).choose_spec
  rcases List.mem_append.mp key with new | old
  · obtain ⟨yes,l,fit,rfl⟩ := z.extra_iff.mp new
    have start := before (u.covers _ _ z.e.found)
    have dyn : z.Reaches (z.node .dynamic) := z.onward start (by rw [z.branch_edges yes]; simp)
    cases l with
    | dynamic => exact dyn
    | suffix => exact z.onward dyn (by rw [z.dynamic_edges yes]; simp [node])
    | test j => exact z.decision_path yes start fit
    | write j =>
      exact z.onward (z.decision_path yes start (i := j) fit)
        (by rw [z.test_edges yes fit]; exact List.mem_cons_self)
  · exact before old

def PriorPath (i : Nat) (ys : List Nat) :=
  ∃ xs, Path u.code.entry (edges u) i xs ∧
    ∀ x ∈ xs, x ∈ ys ∧ (z.branch → x = z.e.pc → z.node .suffix ∈ ys)

def Partial (i : Nat) (ys : List Nat) :=
  i ∈ z.extra ∧ z.e.pc ∈ ys ∧ z.PriorPath z.e.pc ys

theorem extend_path (p : z.PriorPath i xs) (j : Nat) : z.PriorPath i (j :: xs) := by
  obtain ⟨ys,path,pass⟩ := p
  exact ⟨ys,path,fun r m => ⟨List.mem_cons_of_mem _ (pass r m).1,
    fun b eq => List.mem_cons_of_mem _ ((pass r m).2 b eq)⟩⟩

theorem next_old (prev : z.PriorPath i xs) (edge : j ∈ edges u i)
    (visit : i ∈ r :: xs) (join : z.branch → i = z.e.pc → z.node .suffix ∈ r :: xs) :
    j ≤ z.e.top ∧ z.PriorPath j (r :: xs) := by
  obtain ⟨ys,path,pass⟩ := z.extend_path prev r
  refine ⟨z.e.maximum _ (Branchify.Site.ends u edge).2,_,.step path edge,?_⟩
  intro x m
  rcases List.mem_cons.mp m with rfl | m
  · exact ⟨visit,join⟩
  · exact pass x m

theorem tail_member (yes : z.branch) (i : Nat) : z.tail i ∈ z.extra := by
  unfold tail tailEntry
  split
  · exact z.extra_iff.mpr ⟨yes,.test i,by assumption,rfl⟩
  · exact z.extra_iff.mpr ⟨yes,.suffix,trivial,rfl⟩

theorem project_path (path : Path z.unit.code.entry (edges z.unit) i xs) :
    (i ≤ z.e.top ∧ z.PriorPath i xs) ∨ z.Partial i xs := by
  induction path with
  | start =>
    obtain ⟨a,ha⟩ := u.entry_block
    exact .inl ⟨z.e.maximum _ (u.covers _ _ ha),[],.start,by simp⟩
  | @step src prev dst visit edge ih =>
    rcases ih with ⟨lo,seen⟩ | ⟨extra,pc,seen⟩
    · by_cases same : src = z.e.pc
      · subst src
        cases yes : z.branch with
        | false =>
          rw [z.plain_edges yes] at edge
          exact .inl (z.next_old seen edge List.mem_cons_self (by simp [yes]))
        | true =>
          rw [z.branch_edges yes] at edge
          refine .inr ⟨?_,List.mem_cons_self,z.extend_path seen _⟩
          rcases List.mem_cons.mp edge with rfl | other
          · exact z.extra_iff.mpr ⟨yes,.dynamic,trivial,rfl⟩
          · obtain rfl := List.mem_singleton.mp other
            exact z.tail_member yes 0
      · rw [z.old_edges lo same] at edge
        exact .inl (z.next_old seen edge List.mem_cons_self (fun _ eq => (same eq).elim))
    · obtain ⟨yes,label,fit,rfl⟩ := z.extra_iff.mp extra
      change dst ∈ edges z.unit (z.node label) at edge
      have inside (mem : dst ∈ z.extra) : z.Partial dst (z.node label :: prev) :=
        ⟨mem,List.mem_cons_of_mem _ pc,z.extend_path seen _⟩
      cases label with
      | suffix =>
        rw [z.suffix_edges yes] at edge
        exact .inl (z.next_old seen edge (List.mem_cons_of_mem _ pc)
          (fun _ _ => List.mem_cons_self))
      | dynamic =>
        rw [z.dynamic_edges yes] at edge
        obtain rfl := List.mem_singleton.mp edge
        exact .inr (inside (z.extra_iff.mpr ⟨yes,.suffix,trivial,rfl⟩))
      | write j =>
        rw [z.write_edges yes fit] at edge
        obtain rfl := List.mem_singleton.mp edge
        exact .inr (inside (z.extra_iff.mpr ⟨yes,.suffix,trivial,rfl⟩))
      | test j =>
        rw [z.test_edges yes fit] at edge
        rcases List.mem_cons.mp edge with rfl | other
        · exact .inr (inside (z.extra_iff.mpr ⟨yes,.write j,fit,rfl⟩))
        · obtain rfl := List.mem_singleton.mp other
          exact .inr (inside (z.tail_member yes _))
#print axioms decision_path
#print axioms reaches
#print axioms extend_path
#print axioms next_old
#print axioms tail_member
#print axioms project_path
end Optimizer.Sir.Execution.Scatter.Emit.Build

namespace Optimizer.Sir.Execution.Scatter.Emit.Build
open SSA Dce Recognize ControlFlow Materialize Dependencies
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} (z : Build u) {i j r : Nat} {b : Block u.code.width}
  {xs ys : List Nat} {l : Label}

theorem disjoint_ids (n : Nat) : (labelsFor n).Nodup := by
  have pairs : ((List.range n).flatMap fun i => [Label.test i,Label.write i]).Nodup := by
    refine List.pairwise_flatMap.mpr ⟨fun _ _ => by simp, List.Pairwise.imp_of_mem ?_ List.nodup_range⟩
    intro i j _ _ neq a ma b mb
    simp only [List.mem_cons,List.not_mem_nil,or_false] at ma mb
    rcases ma with rfl | rfl <;> rcases mb with rfl | rfl <;> simp [neq]
  simp [labelsFor,pairs]

theorem extra_high (m : i ∈ z.extra) : z.e.top < i := by
  obtain ⟨_,l,_,rfl⟩ := z.extra_iff.mp m
  exact z.node_high l

theorem keys_valid (keys : u.keys.Nodup) : z.unit.keys.Nodup := by
  have extraIds : z.extra.Nodup := by
    unfold extra
    split
    · simp only [List.Nodup,List.pairwise_map]
      exact List.Pairwise.imp (fun ne eq => ne (ControlFlow.distinct _ eq)) (disjoint_ids _)
    · simp
  exact List.nodup_append.mpr ⟨extraIds,keys,fun i m j n h =>
    Nat.not_lt.mpr (z.e.maximum _ n) (h ▸ z.extra_high m)⟩

def region := z.e.pc :: z.extra
def locals := z.region.flatMap (owned z.unit)
def flags := written (headOps u.code.width z.e.plan z.first)
def front := z.e.original.params ++ written z.e.pre

theorem old_names : owned u z.e.pc = z.front ++ written z.e.post := by
  rw [at_block z.e.found,decls,z.e.split,written_append,written_append,(Measure.group_count z.e).2.1,
    List.nil_append,front,List.append_assoc]

theorem head_names :
    owned z.unit z.e.pc = z.front ++ z.flags ++ (if z.branch then [] else written z.e.post) := by
  have eq : owned z.unit z.e.pc = decls z.head := at_block z.head_hit
  rw [eq,decls]
  cases b : z.branch <;> simp [head,b,written_append,front,flags]

theorem inserted_names (yes : z.branch) (fit : fits z.count l) :
    owned z.unit (z.node l) = if l = .suffix then written z.e.post else [] := by
  have eq : owned z.unit (z.node l) = decls (z.inserted l) := at_block (z.new_hit yes fit)
  rw [eq]
  cases l with
  | suffix | test => rfl
  | dynamic => exact (write_uses u.code.width z.e.plan none).2
  | write j => exact (write_uses u.code.width z.e.plan (some (z.e.plan.partition.peeled[j]?.getD 0))).2

theorem more_names (yes : z.branch) :
    z.extra.flatMap (owned z.unit) = written z.e.post := by
  let f := fun l => owned z.unit (z.node l)
  have pairs : ((List.range z.count).flatMap fun i => [Label.test i,Label.write i]).flatMap f = [] := by
    rw [List.flatMap_eq_nil_iff]
    intro label m
    obtain ⟨i,lt,mem⟩ := List.mem_flatMap.mp m
    have small := List.mem_range.mp lt
    rcases List.mem_cons.mp mem with rfl | other
    · exact z.inserted_names (l := .test i) yes small
    · obtain rfl := List.mem_singleton.mp other
      exact z.inserted_names (l := .write i) yes small
  rw [extra,if_pos yes,List.flatMap_map]
  change (labelsFor z.count).flatMap f = _
  rw [labelsFor,List.flatMap_cons,List.flatMap_cons,pairs]
  have dyn : f .dynamic = [] := z.inserted_names (l := .dynamic) yes trivial
  have post : f .suffix = written z.e.post := z.inserted_names (l := .suffix) yes trivial
  rw [dyn,post,List.nil_append,List.append_nil]

theorem local_names : z.locals.Perm (z.flags ++ owned u z.e.pc) := by
  rw [locals,region,List.flatMap_cons,z.head_names,z.old_names]
  have equal : z.extra.flatMap (owned z.unit) = if z.branch then written z.e.post else [] := by
    cases yes : z.branch
    · simp [extra,yes]
    · exact z.more_names yes
  rw [equal]
  have swap := (List.perm_append_comm (l₁ := z.front) (l₂ := z.flags)).append_right (written z.e.post)
  cases z.branch <;> simpa only [Bool.false_eq_true,↓reduceIte,List.append_nil,List.append_assoc] using swap
#print axioms disjoint_ids
#print axioms extra_high
#print axioms keys_valid
#print axioms old_names
#print axioms head_names
#print axioms inserted_names
#print axioms more_names
#print axioms local_names
end Optimizer.Sir.Execution.Scatter.Emit.Build

namespace Optimizer.Sir.Execution.Scatter.Emit.Build
open SSA Dce Recognize ControlFlow Materialize Dependencies
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} (z : Build u) {i j r : Nat} {b : Block u.code.width}
  {xs ys : List Nat} {l : Label}

theorem flags_fresh (m : r ∈ z.flags) : r ∉ sites u := by
  have high : z.first ≤ r := by
    unfold flags at m
    rw [(header_uses _ _ _).2] at m
    split at m <;> try contradiction
    obtain ⟨_,_,eq⟩ := List.mem_range'.mp m
    omega
  exact fun used => Nat.not_lt.mpr high (z.fresh r (List.mem_append_left _ used))

theorem flags_unique : z.flags.Nodup := by
  unfold flags
  rw [(header_uses _ _ _).2]
  split
  · exact List.nodup_range'
  · simp

theorem unaffected (m : i ∈ z.unit.keys) (old : i ∉ z.region) :
    i ≠ z.e.pc ∧ owned z.unit i = owned u i := by
  have ne : i ≠ z.e.pc := fun eq => old (List.mem_cons.mpr (.inl eq))
  have key : i ∈ u.keys := (List.mem_append.mp m).resolve_left
    (fun hit => old (List.mem_cons_of_mem _ hit))
  refine ⟨ne,?_⟩
  rw [owned,owned,z.old_hit (z.e.maximum _ key) ne]
  rfl

theorem unique_sites (h : Valid u) (keys : u.keys.Nodup) :
    (sites z.unit).Nodup := by
  have all : z.locals.Nodup := z.local_names.nodup_iff.mpr
    (List.nodup_append.mpr ⟨z.flags_unique,h.owned _,fun d m r hr eq =>
      z.flags_fresh m (eq.symm ▸ Diamond.Site.owned_mem hr)⟩)
  have apart {i j r} (here : i ∈ z.region) (key : j ∈ z.unit.keys)
      (no : j ∉ z.region) (a : r ∈ owned z.unit i) (b : r ∈ owned z.unit j) : False := by
    obtain ⟨ne,same⟩ := z.unaffected key no
    rw [same] at b
    have mem : r ∈ z.locals := List.mem_flatMap.mpr ⟨i,here,a⟩
    rcases List.mem_append.mp (z.local_names.mem_iff.mp mem) with new | old
    · exact z.flags_fresh new (Diamond.Site.owned_mem b)
    · exact ne (h.owner b old)
  refine distinct_sites (keys := z.keys_valid keys) ?_ ?_
  · intro i m
    by_cases hit : i ∈ z.region
    · exact (List.pairwise_flatMap.mp all).1 _ hit
    · rw [(z.unaffected m hit).2]; exact h.owned _
  intro i mi j mj r a b
  by_cases left : i ∈ z.region
  · by_cases right : j ∈ z.region
    · exact Classical.byContradiction fun ne => Schedule.rows_unique all right left ne b a
    · exact (apart left mj right a b).elim
  by_cases right : j ∈ z.region
  · exact (apart right mi left b a).elim
  rw [(z.unaffected mi left).2] at a
  rw [(z.unaffected mj right).2] at b
  exact h.owner a b
#print axioms flags_fresh
#print axioms flags_unique
#print axioms unaffected
#print axioms unique_sites
end Optimizer.Sir.Execution.Scatter.Emit.Build

namespace Optimizer.Sir.Execution.Scatter.Emit.Build
open SSA Dce Recognize ControlFlow Materialize Dependencies
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} (z : Build u) {i j r : Nat} {b : Block u.code.width}
  {xs ys : List Nat} {l : Label}

theorem earlier_old (lo : i ≤ z.e.top) (dom : dominates u j i) :
    dominates z.unit j i ∧ (z.branch → j = z.e.pc → dominates z.unit (z.node .suffix) i) := by
  have both {xs} (path : Path z.unit.code.entry (edges z.unit) i xs) :
      j ∈ xs ∧ (z.branch → j = z.e.pc → z.node .suffix ∈ xs) := by
    obtain ⟨_,ys,old,carry⟩ := (z.project_path path).resolve_right
      (fun p => Nat.not_lt.mpr lo (z.extra_high p.1))
    exact carry _ (dom ys old)
  exact ⟨fun _ path => (both path).1,fun cond eq _ path => (both path).2 cond eq⟩

theorem old_prior (lo : i ≤ z.e.top) (m : prior u i r) : prior z.unit i r := by
  obtain ⟨j,ne,dom,mem⟩ := prior_iff.mp m
  obtain ⟨old,post⟩ := z.earlier_old lo dom
  by_cases site : j = z.e.pc
  · subst j
    rw [z.old_names] at mem
    rcases List.mem_append.mp mem with here | later
    · exact prior_iff.mpr ⟨_,ne,old,by rw [z.head_names]; simp [here]⟩
    cases yes : z.branch with
    | false => exact prior_iff.mpr ⟨_,ne,old,by rw [z.head_names]; simp [yes,later]⟩
    | true =>
      have diff : z.node .suffix ≠ i := Nat.ne_of_gt (Nat.lt_of_le_of_lt lo (z.node_high _))
      refine prior_iff.mpr ⟨_,diff,post yes rfl,?_⟩
      rw [z.inserted_names (l := .suffix) yes trivial,if_pos rfl]; exact later
  · refine prior_iff.mpr ⟨_,ne,old,?_⟩
    cases hb : u.code.blocks j with
    | none => simp [owned,hb] at mem
    | some b =>
      rw [owned,z.old_hit (z.e.maximum _ (u.covers _ _ hb)) site]
      exact mem

theorem in_front (extra : i ∈ z.extra) (mem : r ∈ z.front ++ z.flags) :
    prior z.unit i r := by
  have dom : dominates z.unit z.e.pc i := fun _ visit =>
    ((z.project_path visit).resolve_left (fun p => Nat.not_lt.mpr p.1 (z.extra_high extra))).2.1
  exact prior_iff.mpr ⟨_,Nat.ne_of_lt (Nat.lt_of_le_of_lt z.head_low (z.extra_high extra)),dom,
    by rw [z.head_names]; exact List.mem_append_left _ mem⟩

theorem entry_prior (extra : i ∈ z.extra) (mem : point z.e r) : prior z.unit i r := by
  have front (m : r ∈ z.front) := z.in_front extra (List.mem_append_left z.flags m)
  rcases mem with (par | prev) | defn
  · exact front (List.mem_append_left _ par)
  · obtain ⟨j,ne,dom,mem⟩ := prior_iff.mp prev
    obtain ⟨b,hb⟩ : ∃ b, u.code.blocks j = some b := by
      cases hit : u.code.blocks j with
      | none => simp [owned,hit] at mem
      | some => exact ⟨_,rfl⟩
    have lo := z.e.maximum _ (u.covers _ _ hb)
    have via : dominates z.unit z.e.pc i := fun _ visit =>
      ((z.project_path visit).resolve_left (fun p => Nat.not_lt.mpr p.1 (z.extra_high extra))).2.1
    refine prior_iff.mpr ⟨_,Nat.ne_of_lt (Nat.lt_of_le_of_lt lo (z.extra_high extra)),
      (z.earlier_old z.head_low dom).1.trans via,?_⟩
    rw [owned,z.old_hit lo ne]
    exact mem
  · exact front (List.mem_append_right _ defn)

theorem flag_mem (yes : z.branch) (lt : i ≤ z.count) : z.first+i ∈ z.flags := by
  unfold branch at yes
  rw [flags,(header_uses _ _ _).2,if_pos yes]
  exact List.mem_range'.mpr ⟨i,by simpa [Materialize.slots,count] using (Nat.lt_succ_of_le lt),by simp⟩
#print axioms earlier_old
#print axioms old_prior
#print axioms in_front
#print axioms entry_prior
#print axioms flag_mem
end Optimizer.Sir.Execution.Scatter.Emit.Build

namespace Optimizer.Sir.Execution.Scatter.Emit.Build
open SSA Dce Recognize ControlFlow Materialize Dependencies
open Projected.Scatter.Apply Projected.Scatter.Plan
variable {u : FiniteUnit} (z : Build u) {i j r : Nat} {b : Block u.code.width}
  {xs ys : List Nat} {l : Label}

theorem before_after (h : Valid u) :
    defined .ret z.e.pre (available u z.e.pc z.e.original.params) ∧
    defined z.e.original.term z.e.post (point z.e) := by
  have all := h.scope z.e.found
  rw [z.e.split] at all
  refine ⟨all.parts.1.uses,all.parts.2.parts.2.uses.extend ?_⟩
  rintro r (old | written)
  · exact old
  · rw [(Measure.group_count z.e).2.1] at written; contradiction

theorem generated {w : Nat → Nat} {p : Plan} {code : List (Instruction w)} {a : SSA.Set}
    (h : Uses p code) (inputs : ∀ r ∈ Materialize.arguments p, a r) : defined .ret code a := by
  induction code generalizing a with
  | nil => intro r mem; contradiction
  | cons op rest ih =>
    refine ⟨?_,ih ⟨fun _ m => h.explicit _ (List.mem_cons_of_mem _ m),
      fun _ m => h.names _ (List.mem_cons_of_mem _ m)⟩ (fun r m => .inl (inputs r m))⟩
    intro r m
    apply inputs
    apply h.names op List.mem_cons_self
    cases op with
    | store _ _ bits | observedStore _ _ bits => cases bits <;> simp [required] at m <;> exact m
    | _ => exact m

theorem head_valid (h : Valid u) :
    defined z.head.term z.head.instructions (available z.unit z.e.pc z.e.original.params) := by
  have orig := (z.before_after h).1
  have use := generated (header_uses u.code.width z.e.plan z.first).1 (ready h z.e)
  have all := orig.append use
  have lift (r) (m : available u z.e.pc z.e.original.params r) :
      available z.unit z.e.pc z.e.original.params r := m.imp_right (z.old_prior z.head_low)
  apply defined.extend _ lift
  unfold head
  dsimp only
  split
  · rename_i yes
    apply all.finish
    intro r m
    simp [termUses,successors,Projected.controlUses] at m
    subst r
    rw [after_append]
    exact .inr (z.flag_mem yes (Nat.zero_le _))
  · apply all.append
    rw [after_append]
    exact (z.before_after h).2.extend (fun _ m => .inl m)

theorem generated_valid (h : Valid u) (yes : z.branch) (fit : fits z.count l) :
    defined (z.inserted l).term (z.inserted l).instructions
      (available z.unit (z.node l) (z.inserted l).params) := by
  have new : z.node l ∈ z.extra := z.extra_iff.mpr ⟨yes,l,fit,rfl⟩
  have inputs (r : Nat) (m : r ∈ Materialize.arguments z.e.plan) :
      available z.unit (z.node l) [] r := .inr (z.entry_prior new (ready h z.e r m))
  cases l with
  | suffix =>
    exact (z.before_after h).2.extend (fun _ m => .inr (z.entry_prior new m))
  | dynamic =>
    apply (generated (write_uses u.code.width z.e.plan none).1 inputs).finish
    simp [inserted,termUses,successors,Projected.controlUses]
  | write i =>
    apply (generated (write_uses u.code.width z.e.plan
      (some (z.e.plan.partition.peeled[i]?.getD 0))).1 inputs).finish
    simp [inserted,termUses,successors,Projected.controlUses]
  | test i =>
    intro r m
    simp [inserted,termUses,successors,Projected.controlUses] at m
    subst r
    exact .inr (z.in_front new (List.mem_append_right _ (z.flag_mem yes fit)))

theorem valid_result (h : Valid u) (keys : u.keys.Nodup) : Valid z.unit := by
  refine ⟨fun _ m => z.reaches h m,z.unique_sites h keys,?_⟩
  intro i b hb
  rcases z.cases_block hb with ⟨a,orig,rfl⟩ | ⟨yes,l,fit,rfl,rfl⟩
  · rw [z.original orig]
    unfold old
    split
    · rename_i site; subst i
      have eq := Option.some.inj (orig.symm.trans z.e.found)
      subst a
      exact z.head_valid h
    · have lo := z.e.maximum _ (u.covers _ _ orig)
      exact (h.uses i a orig).extend fun _ m => m.imp_right (z.old_prior lo)
  · exact z.generated_valid h yes fit
#print axioms before_after
#print axioms generated
#print axioms head_valid
#print axioms generated_valid
#print axioms valid_result
end Optimizer.Sir.Execution.Scatter.Emit.Build
