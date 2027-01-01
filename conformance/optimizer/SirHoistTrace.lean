import SirHoistSite

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

def beginAt (p : Site) (i : Nat) (four : Bool) {w} (s : Frame w) :=
  let d := p.out i
  if p.arm i then write id s d (p.toKey.value four s.world (w d)) else s

def endAt (p : Site) (i : Nat) (four : Bool) {w} (s : Frame w) :=
  if p.fresh && i == p.pred then
    write id s p.reg (p.toKey.value four s.world (w p.reg))
  else s

include g in
theorem peel (hb : u.code.blocks i = some b) :
    body four u.code.signed b.instructions s =
      body four u.code.signed (p.rest i b.instructions) (beginAt p i four s) := by
  unfold rest beginAt
  by_cases hit : p.arm i
  · obtain ⟨xs,eq⟩ := g.from_arm hb hit
    rw [eq]
    simp only [hit,↓reduceIte,List.tail_cons,body,execute,Key.value,List.nil_append]
  · simp [hit]

theorem end_world (p : Site) (i : Nat) (four : Bool) {w} (s : Frame w) :
    (endAt p i four s).world = s.world := by
  unfold endAt
  split <;> rfl

theorem added (p : Site) (i : Nat) (four : Bool) {w} (sg : Nat → Bool) (xs : Code w)
    (s : Frame w) :
    body four sg (xs ++ p.extra i) s =
      let (es,t,status) := body four sg xs s
      (es, if status.isNone then endAt p i four t else t, status) := by
  rw [body_append]
  generalize body four sg xs s = out
  obtain ⟨es,t,status⟩ := out
  cases status with
  | some => rfl
  | none =>
    by_cases hit : p.fresh ∧ i = p.pred <;> simp [extra,endAt,hit,body,execute,Key.value]

include h in
theorem absorb (hb : u.code.blocks i = some b) (link : g.rename.Match (available u i b.params) s t)
    (cache : p.arm i → p.toKey.Holds four t) :
    g.rename.Match (start u p i b.params) (beginAt p i four s) t := by
  by_cases hit : p.arm i
  · obtain ⟨xs,code⟩ := g.from_arm hb hit
    have first : p.out i ∈ written b.instructions := by simp [code,written,info,pureDef]
    refine ⟨by simp [beginAt,hit,write,link.world],?_⟩
    rintro r (old | ⟨_,rfl⟩)
    · have ne : p.out i ≠ r := by rintro rfl; exact (h.scope hb).fresh _ first old
      simpa [beginAt,hit,val,write,ne] using link.regs r old
    · have ren : g.rename.name (p.out i) = p.reg := by simp [rename,name,p.marked]
      rw [ren,cache hit]
      have castVal : (fun n => Value.mk n (p.toKey.value four t.world n)) (u.code.width (p.out i)) =
          ⟨u.code.width p.reg, p.toKey.value four t.world (u.code.width p.reg)⟩ :=
        congrArg (fun n => Value.mk n (p.toKey.value four t.world n)) (g.types _ (p.marked i)).1.symm
      simpa only [beginAt,hit,↓reduceIte,val,write,id_eq,↓reduceDIte,link.world] using castVal
  · simp only [beginAt,hit]
    exact ⟨link.world,fun r m => link.regs r (m.resolve_right (fun a => hit a.1))⟩

include g in
theorem no_fresh_use (fresh : p.fresh) (hb : u.code.blocks i = some b)
    (live : after (available u i b.params) b.instructions x) : x ≠ p.reg := by
  rcases live with (param | prior) | dst
  · exact g.target_free fresh (by rw [at_block hb]; exact List.mem_append_left _ param)
  · obtain ⟨_,_,_,m⟩ := prior_iff.mp prior
    exact g.target_free fresh m
  · exact g.target_free fresh (by rw [at_block hb]; exact List.mem_append_right _ dst)

include h in
theorem append_match (hb : u.code.blocks i = some b)
    (link : g.rename.Match (after (available u i b.params) b.instructions) s t) :
    g.rename.Match (after (available u i b.params) b.instructions) s (endAt p i four t) := by
  refine ⟨by rw [end_world,link.world],?_⟩
  intro x live
  rw [link.regs x live]
  unfold endAt
  split
  · next yes =>
    obtain ⟨fresh,rfl⟩ := (show p.fresh ∧ i = p.pred by simpa using yes)
    have same : g.rename.name x = x := by simp [rename,name,g.not_before h hb live]
    simp [val,write,same,Ne.symm (g.no_fresh_use fresh hb live)]
  · rfl

include h in
theorem produces (hb : u.code.blocks p.pred = some b)
    (link : g.rename.Match (after (available u p.pred b.params) b.instructions)
      (body four u.code.signed b.instructions s).2.1 t)
    (done : (body four u.code.signed b.instructions s).2.2 = none) :
    p.toKey.Holds four (endAt p p.pred four t) := by
  obtain ⟨c,hc,src⟩ := g.source
  rw [hb] at hc
  cases hc
  split at src
  · next fresh => simp [Key.Holds,val,endAt,fresh,write]
  · next reuse =>
    have m := p.toKey.cached_reg src
    have same := link.regs p.reg (.inr m)
    have hit := p.toKey.run (present := false) four u.code.signed (by simp) src done
    have eq : g.rename.name p.reg = p.reg := by simp [rename,name,g.reg_retained h]
    rw [eq] at same
    simp only [endAt,reuse,Bool.false_and,Bool.false_eq_true,↓reduceIte,Key.Holds]
    rw [← same,hit,link.world]

#print axioms peel
#print axioms added
#print axioms absorb
#print axioms append_match
#print axioms produces
end Optimizer.Sir.Execution.Hoist.Site.Ready

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

def Link (four : Bool) (i : Nat) (ps : List Nat) (s t : Frame u.code.width) :=
  g.rename.Match (available u i ps) s t ∧ (p.arm i → p.toKey.Holds four t)

def Output (four : Bool) (i : Nat) (b : Block u.code.width) (s t : Frame u.code.width) :=
  g.rename.Match (after (available u i b.params) b.instructions) s t ∧
  (i = p.pred → p.toKey.Holds four t)

include h in
theorem run (hb : u.code.blocks i = some b) (read : Copies.Explicit u)
    (link : g.Link four i b.params s t) :
    let l := body four u.code.signed b.instructions s
    let r := body four u.code.signed (g.block i b).instructions t
    l.1 = r.1 ∧ l.2.2 = r.2.2 ∧ l.2.1.world = r.2.1.world ∧
      (l.2.2 = none → g.Output four i b l.2.1 r.2.1) := by
  have clear : ∀ x ∈ p.rest i b.instructions, (info x).readsAll = false := by
    intro x m
    have sub : (p.rest i b.instructions).Sublist b.instructions := by
      unfold rest
      split
      · exact List.tail_sublist _
      · exact .refl _
    exact read x (FiniteUnit.rows_subset hb (fun _ c => c.instructions) (sub.subset m))
  have ok := (g.absorb h hb link.1 link.2).body_at p.idempotent
    (g.input_ok h hb) clear (g.stable h hb) four
  dsimp only at ok ⊢
  rw [g.tail_scope hb, ← g.peel hb] at ok
  simp only [block, added]
  obtain ⟨es,stop,world,afterBody⟩ := ok
  refine ⟨es, stop, ?_, ?_⟩
  · split
    · rw [end_world,world]
    · exact world
  · intro done
    rw [← stop,done]
    refine ⟨g.append_match h hb (afterBody done),?_⟩
    rintro rfl
    exact g.produces h hb (afterBody done) done

#print axioms run
end Optimizer.Sir.Execution.Hoist.Site.Ready

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

include g h

theorem outside (hb : u.code.blocks i = some b) : p.reg ∉ b.params := by
  intro param
  obtain ⟨c,hc,src⟩ := g.source
  split at src
  · exact src (List.mem_append_left _ (FiniteUnit.rows_subset hb (fun _ d => d.params) param))
  · obtain ⟨v,hv,dst⟩ := List.mem_filterMap.mp (p.toKey.cached_reg src)
    exact h.parameters hb param (FiniteUnit.rows_subset hc (fun _ d => d.instructions) hv) dst

theorem pass {c : Block u.code.width} (hb : u.code.blocks i = some b)
    (ht : u.code.blocks e.target = some c) (edge : e ∈ successors b.term)
    (fit : c.params.map u.code.width = e.args.map u.code.width) (post : g.Output four i b s t) :
    ∃ left right, transfer s c.params e.args s = some left ∧
      transfer t c.params (e.args.map g.rename.name) t = some right ∧
      g.Link four e.target c.params left right := by
  have toNext : e.target ∈ edges u i := by
    simp only [edges,hb,Option.map_some,Option.getD_some]
    exact List.mem_map_of_mem edge
  have args : e.args.map (val s) = (e.args.map g.rename.name).map (val t) := by
    rw [List.map_map]
    exact List.map_congr_left fun x m => post.1.regs x ((h.uses _ _ hb).terminal x
      (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,edge,m⟩)))
  have worlds : FrameLink (fun _ => False) s t := ⟨post.1.world, by simp⟩
  obtain ⟨a,z,first,second,params⟩ := worlds.transfer fit args
  refine ⟨a,z,first,second,⟨params.world,?_⟩,?_⟩
  · rintro x (param | old)
    · have fixed : g.rename.name x = x := by simp [rename,name,g.fixed_param h ht param]
      rw [fixed]
      simp only [val,params.regs x (Or.inl param)]
    · have away := h.fresh_params ht old
      have image : g.rename.name x ∉ c.params := by
        change p.name x ∉ _
        unfold name
        split
        · exact g.outside h ht
        · exact away
      rw [Subst.transfer_keeps away first,Subst.transfer_keeps image second]
      exact post.1.regs _ (across hb toNext old)
  · intro arm
    unfold Key.Holds
    rw [Subst.transfer_keeps (g.outside h ht) second,Bypass.Plan.transfer_world second]
    exact post.2 (g.origin _ _ toNext arm)

#print axioms pass
end Optimizer.Sir.Execution.Hoist.Site.Ready

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

def rel (four : Bool) (i : Nat) (s : Frame u.code.width) (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ ∃ b, u.code.blocks i = some b ∧ g.Link four i b.params s t

include h in
theorem finish (hb : u.code.blocks i = some b) (post : g.Output four i b s t) :
    ControlRel (g.rel four) (Execution.finish u.code b.term s)
      (Execution.finish g.transform (g.rename.term b.term) t) := by
  have chosen := post.1.chosen p.idempotent (h.uses _ _ hb).terminal
  simp only [Execution.finish,transform,chosen]
  cases took : choose b.term s with
  | inr => exact .exit _ post.1.world
  | inl e =>
    have he := choose_mem took
    obtain ⟨c,hc,fit⟩ := FiniteUnit.target_block hb he
    obtain ⟨l,r,first,second,next⟩ := g.pass h hb hc he fit post
    simp only [Sum.map_inl,Subst.edge,hc,Option.map_some,Option.bind_some,block,first,second]
    exact .go ⟨rfl,c,hc,next⟩

include h in
theorem sound (read : Copies.Explicit u) (four : Bool) :
    Related (lower four u.code) (lower four g.unit.code) := by
  refine ⟨g.rel four, by simp [lower,signature,unit,transform,block,Option.map_map,Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl seed
    obtain ⟨b,hb⟩ := u.entry_block
    refine ⟨rfl,b,hb,⟨rfl,?_⟩,fun hit => False.elim (Bool.eq_false_iff.mp g.entry hit)⟩
    rintro x (arg | old)
    · have same : g.rename.name x = x := by simp [rename,name,g.fixed_param h hb arg]
      rw [same]; rfl
    · exact (entry_prior _ _ old).elim
  rintro i s _ t ⟨rfl,b,hb,link⟩
  obtain ⟨events,stop,world,progress⟩ := g.run h hb read link
  simp only [lower,unit,transform,hb,Option.map_some]
  refine ⟨events,?_⟩
  rw [← stop]
  cases status : (body four u.code.signed b.instructions s).2.2 with
  | some => exact .exit _ world
  | none => exact g.finish h hb (progress status)

#print axioms finish
#print axioms sound
end Optimizer.Sir.Execution.Hoist.Site.Ready

namespace Optimizer.Sir.Execution.Hoist.Site.Ready
open SSA Dce
variable {u : FiniteUnit} {p : Site} {i j x : Nat} {b : Block u.code.width}
  {e : Edge} {s t : Frame u.code.width} {four : Bool} (g : Ready u p) (h : Valid u)

def row (u : FiniteUnit) (i : Nat) : Code u.code.width :=
  ((u.code.blocks i).map Block.instructions).getD []

def bonus (p : Site) (xs : List Nat) := if p.fresh then xs.count p.pred else 0

theorem changed (i : Nat) :
    (row g.unit i).length + (if i = p.yes then 1 else 0) + (if i = p.no then 1 else 0) =
      (row u i).length + (if p.fresh ∧ i = p.pred then 1 else 0) := by
  by_cases arm : p.arm i
  · obtain ⟨b,tail,hb,code⟩ := g.head i arm
    simp only [row,unit,transform,hb,Option.map_some,Option.getD_some,block,rest,arm,
      ↓reduceIte,code,List.tail_cons,List.length_append,List.length_map,List.length_cons,extra]
    have sep := g.separate
    simp [Site.arm] at arm
    simp only [Bool.and_eq_true,beq_iff_eq]
    split <;> simp only [List.length_nil,List.length_cons] <;> grind only <;> simp only [List.length_nil,List.length_cons] <;> omega
  · have no : i ≠ p.yes ∧ i ≠ p.no := by simpa [Site.arm] using arm
    cases hb : u.code.blocks i with
    | none =>
      have ne : i ≠ p.pred := by
        obtain ⟨b,src,_⟩ := g.source
        rintro rfl
        simp [hb] at src
      simp [row,unit,transform,hb,ne,no]
    | some b =>
      simp [row,unit,transform,hb,block,rest,arm,no,extra]
      split <;> simp_all

theorem total (xs : List Nat) :
    (xs.flatMap (row g.unit)).length + xs.count p.yes + xs.count p.no =
      (xs.flatMap (row u)).length + bonus p xs := by
  induction xs with
  | nil => simp [bonus]
  | cons i xs ih =>
    have one := g.changed i
    simp only [List.flatMap_cons,List.length_append,List.count_cons,beq_iff_eq,bonus] at *
    by_cases new : p.fresh
    · simp only [new,↓reduceIte,true_and] at *
      omega
    · simp only [new,Bool.false_eq_true,↓reduceIte,false_and] at *
      omega

/-- Each successful edit removes two definitions and adds at most one.
    A finite supply of fuel can therefore cover every successful step. -/
theorem decreases : (instructions g.unit).length < (instructions u).length := by
  have count {i : Nat} (hit : p.arm i) : u.keys.count i = 1 := by
    obtain ⟨b,_,hb,_⟩ := g.head i hit
    have pos := List.count_pos_iff.mpr (u.covers _ _ hb)
    have le := List.nodup_iff_count.mp g.keys i
    omega
  have a := count (i := p.yes) (by simp [arm])
  have b := count (i := p.no) (by simp [arm])
  have c := List.nodup_iff_count.mp g.keys p.pred
  have eq := g.total u.keys
  rw [a,b,bonus] at eq
  change (u.keys.flatMap (row g.unit)).length < (u.keys.flatMap (row u)).length
  split at eq <;> omega

#print axioms total
#print axioms decreases
end Optimizer.Sir.Execution.Hoist.Site.Ready

namespace Optimizer.Sir.Execution.Hoist
open SSA Dce

/-- Static loads carry the destination type through the unit's register
    table. A candidate freshly allocated by a caller must have that type. -/
def leading {w : Nat → Nat} (b : Block w) : Option (Nat × Nat × Nat) :=
  match b.instructions with
  | .load d a o :: _ => some (d,a,o)
  | _ => none

theorem leading_some {w : Nat → Nat} {b : Block w} {d a o : Nat}
    (h : leading b = some (d,a,o)) :
    ∃ xs, b.instructions = .load d a o :: xs := by
  unfold leading at h
  split at h
  · next e => cases h; exact ⟨_,e⟩
  · contradiction

namespace Site
variable (p : Site) (u : FiniteUnit)

def other :=
  u.keys.any fun j => j != p.pred && (edges u j).any p.arm

def exclusive :=
  Projected.hoistTargets (p.yes == p.no) (p.yes == p.pred) (p.no == p.pred)
    (Projected.hoistShared (p.arm u.code.entry) (p.other u))

def start (i : Nat) :=
  (u.code.blocks i).bind leading == some (p.out i,p.addr,p.offset)

def fits (u : FiniteUnit) (r d : Nat) :=
  u.code.width r == u.code.width d && u.code.signed r == u.code.signed d

def found :=
  (u.code.blocks p.pred).any fun b =>
    if p.fresh then decide (p.reg ∉ sites u) else p.toKey.cached b.instructions

/-- Recheck the two leading instructions in the current graph, even if
    candidate discovery ran before another move. -/
def check :=
  decide u.keys.Nodup && p.exclusive u && p.found u &&
    p.start u p.yes && p.start u p.no && fits u p.reg p.left && fits u p.reg p.right

theorem only_pred (h : p.other u = false) {j i : Nat} (he : i ∈ edges u j)
    (a : p.arm i) : j = p.pred := by
  apply Classical.byContradiction
  intro ne
  have some : j ∈ u.keys := by
    cases hb : u.code.blocks j with
    | none => simp [edges,hb] at he
    | some => exact u.covers _ _ hb
  have hit : p.other u := List.any_eq_true.mpr ⟨j,some,
    Bool.and_eq_true_iff.mpr ⟨bne_iff_ne.mpr ne,List.any_eq_true.mpr ⟨i,he,a⟩⟩⟩
  simp [h] at hit

theorem at_start {i : Nat} (ok : p.start u i) :
    ∃ b xs, u.code.blocks i = some b ∧ b.instructions = .load (p.out i) p.addr p.offset :: xs := by
  obtain ⟨b,hb,hl⟩ := Option.bind_eq_some_iff.mp (beq_iff_eq.mp ok)
  obtain ⟨xs,hs⟩ := leading_some hl
  exact ⟨_,_,hb,hs⟩

theorem ready (h : p.check u) : Ready u p := by
  simp only [check,Bool.and_eq_true,decide_eq_true_eq] at h
  obtain ⟨⟨⟨⟨⟨⟨keys,targets⟩,src⟩,yes⟩,no⟩,left⟩,right⟩ := h
  simp [exclusive,Projected.hoist_targets,Projected.hoist_shared] at targets
  obtain ⟨⟨⟨distinct,notYes⟩,notNo⟩,entry,origin⟩ := targets
  refine ⟨keys,distinct,entry,by simp [arm,Ne.symm notYes,Ne.symm notNo],
    fun _ _ he hi => p.only_pred u origin he hi,?_,?_,?_⟩
  · cases hb : u.code.blocks p.pred with
    | none => simp [found,hb] at src
    | some b =>
      refine ⟨b,rfl,?_⟩
      cases flag : p.fresh <;> simpa [found,hb,flag] using src
  · intro i a
    simp only [arm,Bool.or_eq_true,beq_iff_eq] at a
    rcases a with rfl|rfl
    · exact p.at_start u yes
    · exact p.at_start u no
  · intro d drop
    simp only [replaced,Bool.or_eq_true,beq_iff_eq] at drop
    rcases drop with rfl|rfl
    · simpa [fits] using left
    · simpa [fits] using right

#print axioms only_pred
#print axioms ready
end Site
end Optimizer.Sir.Execution.Hoist
