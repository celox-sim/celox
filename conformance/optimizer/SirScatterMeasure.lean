import SirScatterInputs

namespace Optimizer.Sir.Execution.Scatter.Measure
open SSA Dce Recognize Materialize Emit Dependencies
variable {w : Nat → Nat} {u : FiniteUnit} {i r : Nat} {b : Block u.code.width}
  {e : Replace.Edit u} {z : Build u}

def refs (xs : List (Instruction w)) := xs.flatMap fun i => (info i).uses
def uses (b : Block w) := refs b.instructions ++ termUses b.term
def census (u : FiniteUnit) := u.rows fun _ b => uses b

/-- A fold over instruction operands followed by each block terminator.
    Both lists contain repetitions. The count is used before deduplication. -/
def counts (u : FiniteUnit) (r : Nat) := (census u).count r

def Counted (e : Replace.Edit u) := e.tables.uses = counts u

theorem refs_append (xs ys : List (Instruction w)) :
    refs (xs ++ ys) = refs xs ++ refs ys := List.flatMap_append

theorem counted (hb : u.code.blocks i = some b) (mem : r ∈ uses b) :
    r ∈ census u := FiniteUnit.rows_subset hb (fun _ b => uses b) mem

theorem each_store {xs : List (Instruction w)} {span : Span} {targets : List Group.Destination}
    {shape : Element} (hit : collect shape span xs = some targets) :
    (refs xs).count span.packed = targets.length ∧ written xs = [] := by
  induction xs generalizing targets with
  | nil =>
    simp [collect] at hit
    subst targets; simp [written,refs]
  | cons row xs ih =>
    obtain ⟨t,site,ts,tail,rfl⟩ :
        ∃ t, candidate shape span row = some t ∧ ∃ ts, collect shape span xs = some ts ∧ t::ts = targets := by
      simpa [collect,Option.bind_eq_some_iff] using hit
    have one : (info row).uses = [span.packed] ∧ (info row).dst = none := by
      cases row <;>
        simp [candidate,store?,Projected.Scatter.Plan.differentStart,Projected.Scatter.Plan.differentWidth,
          Projected.Scatter.Plan.differentPacked,Projected.Scatter.Plan.notifyNext,
          Projected.Scatter.Plan.captureNext] at site
      · obtain ⟨⟨⟨rfl,rfl⟩,rfl⟩,rfl⟩ := site; exact ⟨rfl,rfl⟩
      · obtain ⟨⟨⟨⟨⟨rfl,rfl⟩,rfl⟩,rfl⟩,rfl⟩,rfl⟩ := site; exact ⟨rfl,rfl⟩
    obtain ⟨n,d⟩ := ih tail
    unfold refs at n
    unfold written at d
    simp [refs,written,one,n,d]

theorem group_count (e : Replace.Edit u) :
    (refs e.stores).count e.plan.stores.region.packed = e.plan.stores.targets.length ∧
    written e.stores = [] ∧ e.plan.stores.region.packed ∈ census u := by
  have hit := Replace.at_store e.matched
  have count := (sinks_ok hit).2.1
  have part : collect e.tables.shape e.plan.stores.region e.stores = some e.plan.stores.targets ∧
      ∃ row ∈ e.original.instructions, e.plan.stores.region.packed ∈ (info row).uses := by
    unfold Replace.Edit.stores
    rw [count]
    unfold sinks at hit
    obtain ⟨row,atSite,tail⟩ := Option.bind_eq_some_iff.mp hit
    obtain ⟨q,first,test⟩ := Option.bind_eq_some_iff.mp tail
    split at test <;> try contradiction
    dsimp only at test
    split at test <;> try contradiction
    obtain ⟨ts,rows,eq⟩ := Option.bind_eq_some_iff.mp test
    rw [← Option.some.inj eq]
    refine ⟨rows,row,List.mem_of_getElem? atSite,?_⟩
    cases row <;> simp [store?] at first <;> subst q <;> exact List.mem_cons_self
  obtain ⟨num,none⟩ := each_store part.1
  obtain ⟨row,inBlock,arg⟩ := part.2
  exact ⟨num,none,counted e.found (List.mem_append_left _ (List.mem_flatMap.mpr ⟨row,inBlock,arg⟩))⟩
#print axioms refs_append
#print axioms counted
#print axioms each_store
#print axioms group_count
end Optimizer.Sir.Execution.Scatter.Measure

namespace Optimizer.Sir.Execution.Scatter.Measure
open SSA Dce Recognize Materialize Emit Dependencies
variable {w : Nat → Nat} {u : FiniteUnit} {i r : Nat} {b : Block u.code.width}
  {e : Replace.Edit u} {z : Build u}

structure Exclusive (e : Replace.Edit u) : Prop where
  pre : e.plan.stores.region.packed ∉ refs e.pre
  post : e.plan.stores.region.packed ∉ refs e.post
  term : e.plan.stores.region.packed ∉ termUses e.original.term
  other : ∀ i b, u.code.blocks i = some b → i ≠ e.pc → e.plan.stores.region.packed ∉ uses b

/-- Saturating the use count at this one contiguous store group excludes
    every occurrence outside it. The key order is arbitrary. -/
theorem exclusive (h : Counted e) : Exclusive e := by
  let src := e.plan.stores.region.packed
  let atKey := fun i => ((u.code.blocks i).map uses).getD []
  obtain ⟨xs,ys,split⟩ := List.append_of_mem (u.covers _ _ e.found)
  have all : (census u).count src = (refs e.stores).count src := by
    rw [(group_count e).1,(sinks_ok (Replace.at_store e.matched)).2.1,h]; rfl
  have occ : census u = xs.flatMap atKey ++ (uses e.original ++ ys.flatMap atKey) := by
    unfold census FiniteUnit.rows
    rw [split,List.flatMap_append,List.flatMap_cons,e.found]; rfl
  have here : uses e.original =
      (refs e.pre ++ (refs e.stores ++ refs e.post)) ++ termUses e.original.term := by
    rw [uses,e.split,refs_append,refs_append]
  rw [occ,here] at all
  simp only [List.count_append] at all
  refine ⟨List.count_eq_zero.mp (by change (refs e.pre).count src = 0; omega),
    List.count_eq_zero.mp (by change (refs e.post).count src = 0; omega),
    List.count_eq_zero.mp (by change (termUses e.original.term).count src = 0; omega),?_⟩
  intro i b hb ne mem
  have inKeys := u.covers _ _ hb
  rw [split] at inKeys
  have hit : src ∈ atKey i := by simpa [atKey,hb] using mem
  rcases List.mem_append.mp inKeys with left | right
  · have pos := List.count_pos_iff.mpr (show src ∈ xs.flatMap atKey from
      List.mem_flatMap.mpr ⟨i,left,hit⟩)
    omega
  · have pos := List.count_pos_iff.mpr (show src ∈ ys.flatMap atKey from
      List.mem_flatMap.mpr ⟨i,(List.mem_cons.mp right).resolve_left ne,hit⟩)
    omega

theorem no_results (m : r ∈ Materialize.arguments e.plan) (h : Counted e) :
    r ∈ census u ∧ r ≠ e.plan.stores.region.packed := by
  obtain ⟨op,seen,dst,input⟩ := (uses_internal e).2 r m
  have arg : r ∈ (info op).uses := by
    cases op with
    | store _ _ bits | observedStore _ _ bits => cases bits <;> simp [required] at input <;> exact input
    | _ => exact input
  obtain ⟨pc,_,localRow⟩ := List.mem_flatMap.mp seen
  cases hb : u.code.blocks pc with
  | none => simp [hb] at localRow
  | some b =>
    simp only [hb,Option.map_some,Option.getD_some] at localRow
    have use : r ∈ uses b := List.mem_append_left _ (List.mem_flatMap.mpr ⟨op,localRow,arg⟩)
    refine ⟨counted hb use,?_⟩
    intro eq
    subst r
    have ex := exclusive h
    by_cases here : pc = e.pc
    · subst pc
      obtain rfl := Option.some.inj (hb.symm.trans e.found)
      rw [e.split] at localRow
      simp only [List.mem_append] at localRow
      rcases localRow with pre | stores | post
      · exact ex.pre (List.mem_flatMap.mpr ⟨op,pre,arg⟩)
      · obtain ⟨d,defn⟩ := Option.isSome_iff_exists.mp dst
        have defd : d ∈ written e.stores := List.mem_filterMap.mpr ⟨op,stores,defn⟩
        rw [(group_count e).2.1] at defd
        contradiction
      · exact ex.post (List.mem_flatMap.mpr ⟨op,post,arg⟩)
    · exact ex.other pc b hb here use
#print axioms exclusive
#print axioms no_results
end Optimizer.Sir.Execution.Scatter.Measure

namespace Optimizer.Sir.Execution.Scatter.Measure
open SSA Dce Recognize Materialize Emit Dependencies
variable {w : Nat → Nat} {u : FiniteUnit} {i r : Nat} {b : Block u.code.width}
  {e : Replace.Edit u} {z : Build u}

def Supply (u : FiniteUnit) (xs : List Nat) :=
  ∀ r ∈ census u, 2 ≤ u.code.width r → r ∈ xs

def reserve (e : Replace.Edit u) (xs : List Nat) := Match.remove xs e.plan.stores.region.packed

/-- The private arithmetic of a write is inside its explicit-operand
    operation. The extra operands in the emitted control graph are flags. -/
theorem after_edit {xs : List Nat} (count : Counted z.e) (pool : Supply u xs) :
    Supply z.unit (reserve z.e xs) := by
  intro r m wide
  change 2 ≤ u.code.width r at wide
  have used (rOld : r ∈ census u) (avoid : r ≠ z.e.plan.stores.region.packed) :
      r ∈ reserve z.e xs := List.mem_filter.mpr ⟨pool _ rOld wide,by simp [avoid]⟩
  have ex := exclusive count
  have generated {ys : List (Instruction u.code.width)} (h : Uses z.e.plan ys)
      (mem : r ∈ refs ys) : r ∈ reserve z.e xs := by
    obtain ⟨op,atOp,arg⟩ := List.mem_flatMap.mp mem
    obtain ⟨old,ne⟩ := no_results (h.names op atOp arg) count
    exact used old ne
  have prev : ∀ r ∈ uses z.e.original, r ∈ census u := fun _ => counted z.e.found
  have pre (h : r ∈ refs z.e.pre) : r ∈ reserve z.e xs := by
    apply used _ (fun eq => ex.pre (eq ▸ h))
    apply prev
    rw [uses,z.e.split,refs_append]
    exact List.mem_append_left _ (List.mem_append_left _ h)
  have post (h : r ∈ refs z.e.post) : r ∈ reserve z.e xs := by
    apply used _ (fun eq => ex.post (eq ▸ h))
    apply prev
    rw [uses,z.e.split,refs_append,refs_append]
    exact List.mem_append_left _ (List.mem_append_right _ (List.mem_append_right _ h))
  have exit (h : r ∈ termUses z.e.original.term) : r ∈ reserve z.e xs :=
    used (prev r (List.mem_append_right _ h)) (fun eq => ex.term (eq ▸ h))
  have tests (yes : z.branch) (k : Nat) (le : k ≤ z.count) (hit : r = z.first+k) : False := by
    have one := z.temps.widths yes k le
    rw [hit,one] at wide
    omega
  obtain ⟨pc,_,row⟩ := List.mem_flatMap.mp m
  change r ∈ ((z.code.blocks pc).map uses).getD [] at row
  cases hb : z.code.blocks pc with
  | none => simp [hb] at row
  | some b =>
    rw [hb] at row
    change r ∈ @uses u.code.width b at row
    rcases z.cases_block hb with ⟨a,ha,rfl⟩ | ⟨yes,l,fit,_,rfl⟩
    · unfold Build.old at row
      split at row
      · have body := @generated _ (header_uses u.code.width z.e.plan z.first).1
        cases yes : z.branch with
        | true =>
          simp [uses,Build.head,yes,termUses,successors,Projected.controlUses] at row
          simp only [refs_append,List.mem_append] at row
          rcases row with (before | new) | eq
          · exact pre before
          · exact body new
          · exact (tests yes 0 (Nat.zero_le _) eq).elim
        | false =>
          simp [uses,Build.head,yes] at row
          simp only [refs_append,List.mem_append] at row
          rcases row with (before | new | tail) | term
          · exact pre before
          · exact body new
          · exact post tail
          · exact exit term
      · rename_i other
        exact used (counted ha row) (fun eq => ex.other pc a ha other (eq ▸ row))
    · cases l with
      | suffix => exact (List.mem_append.mp row).elim post exit
      | test j =>
        simp [uses,Build.inserted,refs,termUses,successors,Projected.controlUses] at row
        exact (tests yes (j+1) fit row).elim
      | dynamic =>
        simp [uses,Build.inserted,termUses,successors,Projected.controlUses] at row
        exact generated (write_uses _ _ none).1 row
      | write j =>
        simp [uses,Build.inserted,termUses,successors,Projected.controlUses] at row
        exact generated (write_uses _ _ (some (z.e.plan.partition.peeled[j]?.getD 0))).1 row

theorem shrinks {xs : List Nat} (pool : Supply u xs) (e : Replace.Edit u) :
    (reserve e xs).length < xs.length :=
  Match.shorter (pool _ (group_count e).2.2 (uses_internal e).1)

theorem after_prune {xs : List Nat} (pool : Supply u xs) : Supply (Prune.optimize u) xs := by
  intro r m wide
  apply pool _ _ wide
  obtain ⟨pc,_,row⟩ := List.mem_flatMap.mp m
  change r ∈ (((u.code.blocks pc).map (Prune.block u)).map uses).getD [] at row
  cases hb : u.code.blocks pc with
  | none => simp [hb] at row
  | some b =>
    rw [hb] at row
    change r ∈ uses (Prune.block u b) at row
    apply counted hb
    rcases List.mem_append.mp row with arg | term
    · obtain ⟨op,seen,read⟩ := List.mem_flatMap.mp arg
      exact List.mem_append_left _ (List.mem_flatMap.mpr ⟨op,(List.mem_filter.mp seen).1,read⟩)
    · exact List.mem_append_right _ term
#print axioms after_edit
#print axioms shrinks
#print axioms after_prune
end Optimizer.Sir.Execution.Scatter.Measure
