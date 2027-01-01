import SirDiamond
import SirLateTrace

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

theorem other (key : i ∈ p.unit.keys) (no : i ∉ p.chunk) :
    i ≠ p.pc ∧ owned p.unit i = owned u i := by
  have ne : i ≠ p.pc := fun e => no (List.mem_cons.mpr (.inl e))
  have m : i ∈ u.keys := by
    change i ∈ p.keys at key
    simp only [keys,List.mem_cons] at key
    simp [chunk,Plan.next,Projected.local_dest] at no
    grind
  refine ⟨ne,?_⟩
  rw [owned,owned,p.outside (p.room i m) ne]
  rfl

theorem distinct (h : Valid u) (keys : u.keys.Nodup) (fresh : p.Fresh) :
    (sites p.unit).Nodup := by
  have all := p.unique h fresh
  have apart {i j r} (here : i ∈ p.chunk) (key : j ∈ p.unit.keys)
      (no : j ∉ p.chunk) (a : r ∈ owned p.unit i) (b : r ∈ owned p.unit j) : False := by
    obtain ⟨ne,same⟩ := p.other key no
    rw [same] at b
    rcases p.from_chunk here a with tmp | old
    · exact fresh.2 _ tmp (Diamond.Site.owned_mem b)
    · exact ne (h.owner b old)
  refine distinct_sites (keys := p.fresh_keys keys) ?_ ?_
  · intro i m
    by_cases hit : i ∈ p.chunk
    · exact (List.pairwise_flatMap.mp all).1 _ hit
    · rw [(p.other m hit).2]; exact h.owned _
  intro i mi j mj r a b
  by_cases l : i ∈ p.chunk
  · by_cases r : j ∈ p.chunk
    · exact Classical.byContradiction fun ne => rows_unique all r l ne b a
    · exact (apart l mj r a b).elim
  by_cases right : j ∈ p.chunk
  · exact (apart right mi l b a).elim
  rw [(p.other mi l).2] at a
  rw [(p.other mj right).2] at b
  exact h.owner a b

#print axioms other
#print axioms distinct
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Split
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}
variable {p : Split}

theorem head_mem {r} :
    r ∈ written (p.head xs) ↔ r ∈ written xs ∧ p.arm r = none := by
  simp only [written,head,List.mem_filterMap,List.mem_filter,side,Option.isNone_iff_eq_none]
  constructor
  · rintro ⟨i,⟨m,e⟩,dst⟩
    rw [dst] at e
    exact ⟨⟨_,m,dst⟩,e⟩
  · rintro ⟨⟨i,m,dst⟩,e⟩
    exact ⟨_,⟨m,by rw [dst]; exact e⟩,dst⟩

theorem arm_mem {r} :
    r ∈ written (p.taken b xs) ↔ r ∈ written xs ∧ p.arm r = some b := by
  simp only [written,taken,List.mem_filterMap,List.mem_filter,side,beq_iff_eq]
  constructor
  · rintro ⟨i,⟨m,e⟩,dst⟩
    rw [dst] at e
    exact ⟨⟨_,m,dst⟩,e⟩
  · rintro ⟨⟨i,m,dst⟩,e⟩
    exact ⟨_,⟨m,by rw [dst]; exact e⟩,dst⟩

theorem Safe.row (h : p.Safe four sg xs) (m : i ∈ xs) :
    ∃ ys, p.Row four sg i ys := by
  induction xs with
  | nil => contradiction
  | cons j xs ih =>
    rcases List.mem_cons.mp m with rfl | d
    · exact ⟨_,h.1⟩
    · exact ih h.2 d

theorem head_use (ok : p.Safe four sg xs) (old : defined k xs a)
    {avail : SSA.Set} (haveInput : ∀ r, a r → p.visible r → avail r) :
    defined .ret (p.head xs) avail := by
  apply Motion.filter_defined p.visible _ old haveInput
  · intro j m
    obtain ⟨hit,stay⟩ := List.mem_filter.mp m
    obtain ⟨_,row⟩ := ok.row hit
    exact row.staying (Option.isNone_iff_eq_none.mp stay)
  · intro j _ r dst seen
    simp [side,dst,p.shared r seen]

#print axioms head_mem
#print axioms arm_mem
#print axioms Safe.row
#print axioms head_use
end Optimizer.Sir.Execution.Branchify.Split

namespace Optimizer.Sir.Execution.Branchify.Split
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}
variable {p : Split}

theorem arm_use (ok : p.Safe four sg xs) (old : defined k xs a)
    {avail : SSA.Set} (carry : ∀ r, after a xs r → p.visible r → avail r)
    (start : ∀ r, a r → p.arm r = some b → avail r) :
    defined .ret (p.taken b xs) avail := by
  induction xs generalizing a avail with
  | nil => intro r m; contradiction
  | cons i xs ih =>
    rw [after_cons] at carry
    have test : p.taken b (i::xs) =
        if p.side i = some b then i :: p.taken b xs else p.taken b xs := by
      simp [taken,List.filter_cons]
    rw [test]
    split
    · rename_i m
      refine ⟨?_,ih ok.2 old.2 (fun r h seen => .inl (carry _ h seen)) ?_⟩
      · intro r hr
        rcases (ok.1.delayed b m).2.2 r hr with seen | own
        · exact carry r (.inl (.inl (old.1 r hr))) seen
        · exact start r (old.1 r hr) own
      · intro r h own
        exact h.imp_left (fun d => start r d own)
    · rename_i ne
      refine ih ok.2 old.2 carry ?_
      intro r h own
      rcases h with prev | dst
      · exact start r prev own
      · exact (ne (by simp [side,dst,own])).elim

theorem used {avail : SSA.Set} (h : Exposed p.visible xs k) (ok : defined k xs a)
    (lift : ∀ r, a r → p.visible r → avail r) : defined k xs avail := by
  induction xs generalizing a avail with
  | nil => exact fun r m => lift _ (ok _ m) (h.2 r m)
  | cons i xs ih =>
    exact ⟨fun r m => lift _ (ok.1 r m) (h.1 _ List.mem_cons_self _ m),
      ih ⟨fun _ m => h.1 _ (List.mem_cons_of_mem i m),h.2⟩ ok.2
        (fun r m seen => m.imp_left (fun ready => lift _ ready seen))⟩

#print axioms arm_use
#print axioms used
end Optimizer.Sir.Execution.Branchify.Split

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

variable {r j : Nat}

theorem kept (seen : p.split.visible r) (m : r ∈ owned u p.pc) :
    r ∈ owned p.unit p.pc ∨ r ∈ owned p.unit p.join := by
  have head : owned p.unit p.pc = decls p.head := at_block p.at_head
  have last : owned p.unit p.join = decls p.last := at_block p.at_join
  simp only [head,last,decls,Plan.head,Plan.last,written_append,List.mem_append]
  rw [p.original_names] at m
  simp only [List.mem_append,List.mem_singleton] at m
  rcases m with a | d | eq | t
  · exact .inl (.inl a)
  · exact .inl (.inr (.inl (Split.head_mem.mpr ⟨d,p.split.shared _ seen⟩)))
  · subst r; exact .inr (.inl (p.allowed.1 seen))
  · exact .inr (.inr t)

theorem earlier (lo : i < p.start) (dom : dominates u j i) :
    dominates p.unit j i ∧ (j = p.pc → dominates p.unit p.join i) := by
  have both {xs} (path : Path p.unit.code.entry (edges p.unit) i xs) :
      j ∈ xs ∧ (j = p.pc → p.join ∈ xs) := by
    obtain ⟨_,ys,old,carry⟩ := (p.collapse path).resolve_right (fun h => Nat.not_lt.mpr (New.ge p h.1) lo)
    exact carry _ (dom ys old)
  exact ⟨fun _ path => (both path).1,fun eq _ path => (both path).2 eq⟩

theorem prev (lo : i < p.start) (seen : p.split.visible r) (old : prior u i r) :
    prior p.unit i r := by
  obtain ⟨j,ne,dom,m⟩ := prior_iff.mp old
  have before := p.earlier lo dom
  by_cases same : j = p.pc
  · subst j
    rcases p.kept seen m with head | tail
    · exact prior_iff.mpr ⟨_,ne,before.1,head⟩
    · exact prior_iff.mpr ⟨_,(Nat.ne_of_lt (Nat.lt_of_lt_of_le lo p.top)).symm,before.2 rfl,tail⟩
  refine prior_iff.mpr ⟨_,ne,before.1,?_⟩
  cases hb : u.code.blocks j with
  | none => simp [owned,hb] at m
  | some b =>
    rw [owned,p.outside (p.room j (u.covers _ _ hb)) same]
    exact m

theorem into (new : p.New i) (seen : p.split.visible r)
    (m : after (available u p.pc p.ps) p.pre r) : prior p.unit i r := by
  have dom : dominates p.unit p.pc i := fun _ path =>
    ((p.collapse path).resolve_left (fun h => Nat.not_lt.mpr (New.ge p new) h.1)).2.1
  have hi := New.ge p new
  have inHead (src : r ∈ p.ps ∨ r ∈ written (p.split.head p.pre)) : prior p.unit i r := by
    refine prior_iff.mpr ⟨_,Nat.ne_of_lt (Nat.lt_of_lt_of_le p.low hi),dom,?_⟩
    have head : owned p.unit p.pc = decls p.head := at_block p.at_head
    rw [head,decls,Plan.head,written_append]
    exact List.mem_append.mpr (src.imp_right (List.mem_append_left _))
  rcases m with (par | prev) | d
  · exact inHead (.inl par)
  · obtain ⟨j,ne,dominates,mem⟩ := prior_iff.mp prev
    obtain ⟨b,hb⟩ : ∃ b, u.code.blocks j = some b := by
      cases hb : u.code.blocks j with
      | none => simp [owned,hb] at mem
      | some => exact ⟨_,rfl⟩
    have lt := p.room j (u.covers _ _ hb)
    refine prior_iff.mpr ⟨_,Nat.ne_of_lt (Nat.lt_of_lt_of_le lt hi),(p.earlier p.low dominates).1.trans dom,?_⟩
    rw [owned,p.outside lt ne]
    exact mem
  · exact inHead (.inr (Split.head_mem.mpr ⟨d,p.split.shared r seen⟩))

#print axioms kept
#print axioms earlier
#print axioms prev
#print axioms into
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

open Diamond (Choice)
variable {q : Choice w} {c : Nat} {m : Target q}

theorem Test.input (test : Test w c) (ready : a c) (l r : Edge) (hl : l.args = [])
    (hr : r.args = []) : defined (.branch test.out l r) test.code a := by
  cases test <;> simp [code,out,Alu.unary,defined,required,info,pureDef,termUses,
    Projected.controlUses,successors,hl,hr,ready]

theorem Target.offset (old : defined k m.before (afterDef a (muxInst q c)))
    {x : Nat} (h : x ∈ m.extra) {seen : SSA.Set} (allowed : m.allowed seen) : a x := by
  cases m with
  | indexed args run =>
    have val := old.1 x (List.mem_cons_of_mem _ h)
    rcases val with ready | eq
    · exact ready
    · have same : q.out = x := Option.some.inj eq
      subst x
      exact (List.not_mem_nil (allowed.1 (allowed.2 _ h))).elim
  | _ => contradiction

theorem Target.use (ready : a (q.src b)) (extra : ∀ x ∈ m.extra, a x) (j : Nat) :
    defined (.jump ⟨j,m.args b⟩) (m.arm b) a := by
  cases m with
  | preserve =>
    intro r h
    simp [termUses,Projected.controlUses,successors,args_eq,params] at h
    exact h.symm ▸ ready
  | plain x y n | observed x y n =>
    cases n <;> simp [arm_eq,emit,defined,required,info,effect,termUses,
      Projected.controlUses,successors,args,params,ready]
  | indexed xs run =>
    refine ⟨?_,fun _ h => by simp [termUses,Projected.controlUses,successors,args_eq,params] at h⟩
    intro x h
    rcases List.mem_cons.mp h with eq | m
    · exact eq.symm ▸ ready
    · exact extra x m

#print axioms Test.input
#print axioms Target.offset
#print axioms Target.use
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

def ready := after (available u p.pc p.ps) p.pre

theorem mux_inputs (h : Valid u) : p.ready p.cond ∧ (∀ f, p.ready (p.q.src f)) ∧
    (∀ r ∈ p.send.extra, p.ready r) := by
  have old : defined .ret (muxInst p.q p.cond :: p.send.before) p.ready :=
    (p.scope h).2.parts.1.uses
  refine ⟨old.1 _ List.mem_cons_self,?_,fun _ m => Target.offset old.2 m p.allowed⟩
  intro f
  cases f
  · exact old.1 p.q.no (List.mem_cons_of_mem _ (List.mem_cons_of_mem _ List.mem_cons_self))
  · exact old.1 p.q.yes (List.mem_cons_of_mem _ List.mem_cons_self)

theorem head_defined (h : Valid u) :
    defined p.head.term p.head.instructions (available p.unit p.pc p.ps) := by
  have keep (r) (x : available u p.pc p.ps r) (seen : p.split.visible r) :
      available p.unit p.pc p.ps r := x.imp_right fun old => p.prev p.low seen old
  have ok := Split.head_use p.mobile (p.scope h).1.uses keep
  apply ok.append
  apply p.test.input _ _ _ rfl rfl
  rcases (p.mux_inputs h).1 with old | m
  · exact .inl (keep _ old p.publicCond)
  · exact .inr (Split.head_mem.mpr ⟨m,p.split.shared _ p.publicCond⟩)

theorem arm_defined (h : Valid u) (f : Bool) :
    defined (p.arm f).term (p.arm f).instructions (available p.unit (p.next f) []) := by
  have new : p.New (p.next f) := .inr ⟨_,rfl⟩
  have keep (r) (x : p.ready r) (seen : p.split.visible r) :
      available p.unit (p.next f) [] r := .inr (p.into new seen x)
  have localOnly (r) (m : available u p.pc p.ps r) (yes : p.split.arm r = some f) :
      available p.unit (p.next f) [] r :=
    ((p.scope h).1.fresh _ (p.moved _ ⟨f,yes⟩) m).elim
  have ok := Split.arm_use p.mobile (p.scope h).1.uses keep localOnly
  apply ok.append
  rw [Plan.arm,p.edge_eq]
  apply Target.use
  · rcases p.source f with visible | moved
    · exact .inl (keep _ ((p.mux_inputs h).2.1 _) visible)
    · exact .inr (Split.arm_mem.mpr ⟨p.moved _ ⟨_,moved⟩,moved⟩)
  · exact fun _ m => .inl (keep _ ((p.mux_inputs h).2.2 _ m) (p.allowed.2 _ m))

theorem last_defined (h : Valid u) :
    defined p.term p.tail (available p.unit p.join p.send.params) := by
  apply Split.used p.suffix (p.scope h).2.parts.2.uses
  rintro r (previous | m) seen
  · exact .inr (p.into (.inl rfl) seen previous)
  rw [p.middle] at m
  obtain rfl := List.mem_singleton.mp m
  exact .inl (p.allowed.1 seen)

#print axioms mux_inputs
#print axioms head_defined
#print axioms arm_defined
#print axioms last_defined
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

theorem preserves (h : Valid u) (keys : u.keys.Nodup) (fresh : p.Fresh) :
    Valid p.unit := by
  refine ⟨fun _ m => p.reachable h m,p.distinct h keys fresh,?_⟩
  intro i b hb
  rcases p.blocks hb with ⟨a,orig,rfl⟩ | ⟨f,rfl,rfl⟩ | ⟨rfl,rfl⟩
  · unfold atOld
    split
    · rename_i eq; subst i; exact p.head_defined h
    · rename_i ne
      have lift (r) (ready : available u i a.params r) (seen : p.split.visible r) :
          available p.unit i a.params r :=
        ready.imp_right (p.prev (p.room _ (u.covers _ _ orig)) seen)
      exact Split.used (p.external _ ne _ orig) (h.uses _ _ orig) lift
  · exact p.arm_defined h f
  · exact p.last_defined h

#print axioms preserves
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

def isMux : Instruction w → Bool
  | .localOp (.mux ..) => true
  | _ => false

theorem Test.count {c} (m : Test w c) : m.code.countP isMux = 0 := by cases m <;> rfl

theorem Target.count {q : Diamond.Choice w} (m : Target q) (b : Bool) :
    (m.arm b).countP isMux = 0 := by cases m <;> rfl

theorem Target.original {q : Diamond.Choice w} (m : Target q) :
    m.before.countP isMux = 0 := by cases m <;> rfl

theorem Plan.decrease (p : Plan w) :
    p.head.instructions.countP isMux +
    (p.arm true).instructions.countP isMux + (p.arm false).instructions.countP isMux +
    p.last.instructions.countP isMux + 1 = p.original.instructions.countP isMux := by
  have parts := (p.split.partition p.pre).countP_eq isMux
  simp only [List.countP_append] at parts
  have mid : p.mid.countP isMux = 1 := by
    rw [mid,List.countP_cons,p.send.original]
    rfl
  simp only [head,arm,last,original,List.countP_append,Target.count,Test.count,mid]
  omega

def inBlock (u : FiniteUnit) (i : Nat) :=
  ((u.code.blocks i).map fun b => b.instructions.countP isMux).getD 0

def muxes (u : FiniteUnit) := (u.keys.map (inBlock u)).sum

theorem atBlock {u : FiniteUnit} {i} {b : Block u.code.width}
    (hb : u.code.blocks i = some b) : inBlock u i = b.instructions.countP isMux := by
  rw [inBlock,hb]; rfl

#print axioms Test.count
#print axioms Target.count
#print axioms Target.original
#print axioms Plan.decrease
#print axioms atBlock
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

theorem elsewhere {ids : List Nat} (sub : ids ⊆ u.keys) (miss : p.pc ∉ ids) :
    ids.map (inBlock p.unit) = ids.map (inBlock u) := by
  apply List.map_congr_left
  intro i m
  have ne : i ≠ p.pc := fun eq => miss (eq ▸ m)
  rw [inBlock,inBlock,p.outside (p.room _ (sub m)) ne]
  rfl

theorem smaller (keys : u.keys.Nodup) : muxes p.unit + 1 = muxes u := by
  obtain ⟨xs,ys,eq⟩ := List.append_of_mem (u.covers _ _ p.found)
  rw [eq] at keys
  have a := p.elsewhere (ids := xs) (by rw [eq]; exact List.subset_append_left _ _)
    (fun m => (List.nodup_append.mp keys).2.2 _ m _ List.mem_cons_self rfl)
  have b := p.elsewhere (ids := ys) (by rw [eq]; intro i m; exact List.mem_append_right _ (List.mem_cons_of_mem _ m))
    (List.nodup_cons.mp (List.nodup_append.mp keys).2.1).1
  have names : p.unit.keys = p.next true :: p.next false :: p.join :: u.keys := rfl
  have head : inBlock p.unit p.pc = p.head.instructions.countP isMux := atBlock p.at_head
  have side (f) : inBlock p.unit (p.next f) = (p.arm f).instructions.countP isMux :=
    atBlock (p.at_side f)
  have last : inBlock p.unit p.join = p.last.instructions.countP isMux := atBlock p.at_join
  simp only [muxes,names,eq,List.map_cons,List.map_append,a,b,List.sum_append,List.sum_cons,
    atBlock p.found,head,side,last]
  have step := p.decrease
  omega

#print axioms elsewhere
#print axioms smaller
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

open Diamond (Source)

/-- The cost model can choose any eligible local mux in this block.
    A plan refers to the current unit, including its current uses. -/
structure Pick (s : Source) (four : Bool) (pc : Nat) where
  site : Site s.unit four
  here : site.pc = pc
  fresh : site.Fresh

abbrev Policy (four : Bool) := (s : Source) → (pc : Nat) → Option (Pick s four pc)

structure Work where
  source : Source
  todo : List Nat

namespace Work
variable (policy : Policy four)

def weight (x : Work) := 4 * muxes x.source.unit + x.todo.length

def next (s : Source) (i : Nat) (rest : List Nat) : Work :=
  match policy s i with
  | none => ⟨s,rest⟩
  | some plan =>
    let p := plan.site
    let now : Source := ⟨p.unit,p.preserves s.valid s.keys plan.fresh,p.fresh_keys s.keys⟩
    ⟨now,i :: (rest ++ [p.next true,p.next false,p.join])⟩

theorem progress (s : Source) (i : Nat) (rest : List Nat) :
    (next policy s i rest).weight < weight ⟨s,i::rest⟩ ∧
    Packed (lower four (next policy s i rest).source.unit.code) (lower four s.unit.code) := by
  unfold next
  cases policy s i with
  | none => exact ⟨by simp [weight],(Related.refl _).packed⟩
  | some plan =>
    refine ⟨?_,plan.site.sound s.valid⟩
    have smaller := plan.site.smaller s.keys
    simp only [weight,List.length_cons,List.length_append,List.length_nil]
    omega

def run : Nat → Work → Work
  | 0, x => x
  | _+1, ⟨s,[]⟩ => ⟨s,[]⟩
  | n+1, ⟨s,i::rest⟩ => run n (next policy s i rest)

theorem correct (n : Nat) (x : Work) (fuel : x.weight ≤ n) :
    (run policy n x).todo = [] ∧ Packed
      (lower four (run policy n x).source.unit.code) (lower four x.source.unit.code) := by
  induction n generalizing x with
  | zero =>
    refine ⟨?_,(Related.refl _).packed⟩
    simp only [weight] at fuel
    rw [run]; exact List.length_eq_zero_iff.mp (by omega)
  | succ n ih =>
    obtain ⟨s,_|⟨i,rest⟩⟩ := x
    · exact ⟨rfl,(Related.refl _).packed⟩
    obtain ⟨lt,step⟩ := progress policy s i rest
    obtain ⟨done,tail⟩ := ih (next policy s i rest) (by omega)
    exact ⟨done,tail.trans step⟩

end Work

#print axioms Work.progress
#print axioms Work.correct
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

open Diamond (Source)
variable (policy : Policy four)

def start (s : Source) : Work := ⟨s,s.unit.keys.mergeSort⟩

def optimize (s : Source) := (Work.run policy (start s).weight (start s)).source

theorem exhausted (s : Source) :
    (Work.run policy (start s).weight (start s)).todo = [] :=
  (Work.correct policy _ _ (Nat.le_refl _)).1

theorem sound (s : Source) :
    Packed (lower four (optimize policy s).unit.code) (lower four s.unit.code) :=
  (Work.correct policy _ (start s) (Nat.le_refl _)).2

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → Source)
    (scan : α → Policy four) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).unit.code)
      (roots.map fun a => (optimize (scan a) (units a)).unit.code) := by
  intro m inputs
  symm
  exact equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    (fun a => (sound (scan a) (units a)).aligned) m inputs

#print axioms exhausted
#print axioms sound
#print axioms all_inputs
end Optimizer.Sir.Execution.Branchify
