import SirCount
import SirFan
import SirPack

namespace Optimizer.Sir.Execution
/-- Replace a computation with blocks including a fresh join for the
    suffix. Fresh temporary registers need not match after the join. -/
structure Subgraph (u : FiniteUnit) where
  original : Code u.code.width
  site : Segment u original
  join : Nat
  fresh : ∀ i ∈ u.keys, i < join
  outputs : List Nat
  start : Code u.code.width
  route : Terminator
  inside : List (Block u.code.width)

namespace Subgraph
variable {u : FiniteUnit} (p : Subgraph u) {b : Block u.code.width} {i : Nat}

def head : Block u.code.width := ⟨p.site.params,p.site.pre ++ p.start,p.route⟩
def last : Block u.code.width := ⟨p.outputs,p.site.tail,p.site.term⟩
def prior (i : Nat) (b : Block u.code.width) := if i = p.site.pc then p.head else b

def change : ExecutionUnit := { u.code with
  blocks := fun i =>
    if i < p.join then (u.code.blocks i).map (p.prior i)
    else (p.last :: p.inside)[i-p.join]? }

def keys := u.keys ++ (List.range (p.inside.length + 1)).map (p.join + ·)

theorem old (hb : u.code.blocks i = some b) :
    p.change.blocks i = some (p.prior i b) := by
  simp [change,p.fresh _ (u.covers _ _ hb),hb]

theorem first : p.change.blocks p.site.pc = some p.head := by
  simp [p.old p.site.found,prior]

theorem merge : p.change.blocks p.join = some p.last := by simp [change]

theorem at_offset (h : p.inside[i]? = some b) :
    p.change.blocks (p.join + (i + 1)) = some b := by
  simp [change,h,show ¬p.join + (i+1) < p.join by omega]

theorem params (hb : u.code.blocks i = some b) :
    (p.prior i b).params = b.params := by
  unfold prior
  split
  · next eq => subst i; rw [p.site.found,Option.some.injEq] at hb; subst b; rfl
  · rfl

theorem covers (hb : p.change.blocks i = some b) : i ∈ p.keys := by
  simp only [change] at hb
  split at hb
  · obtain ⟨t,ht,_⟩ := Option.map_eq_some_iff.mp hb
    exact List.mem_append_left _ (u.covers _ _ ht)
  · have lt := (List.getElem?_eq_some_iff.mp hb).choose
    simp only [List.length_cons] at lt
    exact List.mem_append_right _ (List.mem_map.mpr ⟨i-p.join,List.mem_range.mpr lt,by omega⟩)

def typed : Bool :=
  p.keys.all fun i => (p.change.blocks i).all fun b =>
    (successors b.term).all fun e =>
      (p.change.blocks e.target).any fun t =>
        t.params.map u.code.width == e.args.map u.code.width

def unit (h : p.typed) : FiniteUnit where
  code := p.change
  keys := p.keys
  covers := fun _ _ hb => p.covers hb
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨_,hb⟩ := u.entry_block
      exact ⟨_,p.old hb⟩
    intro i b hb e he
    have ok := List.all_eq_true.mp h i (p.covers hb)
    rw [hb] at ok
    have edge := List.all_eq_true.mp (show (successors b.term).all _ from ok) e he
    cases ht : p.change.blocks e.target with
    | none => simp [ht] at edge
    | some t => exact ⟨t,rfl,by simpa [ht] using edge⟩

theorem finish_old (hb : u.code.blocks i = some b) (s : Frame u.code.width) :
    finish p.change b.term s = finish u.code b.term s := by
  simp only [finish,change]
  cases h : choose b.term s with
  | inr => rfl
  | inl e =>
    obtain ⟨t,ht,_⟩ := FiniteUnit.target_block hb (choose_mem h)
    have eq := p.old ht
    simp only [change] at eq
    simp only [eq]
    simp only [ht,Option.bind_some,p.params ht]
    cases transfer s t.params e.args s <;> rfl

#print axioms first
#print axioms merge
#print axioms at_offset
#print axioms params
#print axioms covers
#print axioms unit
#print axioms finish_old
end Subgraph
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Subgraph
open Dce Unused
variable {u : FiniteUnit} (p : Subgraph u) {i : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {four : Bool} {live : Live}

/-- Registers visible outside the segment. A use in the region alone
    does not make a definition live after the merge. -/
structure Boundary (p : Subgraph u) (live : Live) : Prop where
  before : ∀ j ∈ p.site.pre, Covered live (info j)
  after : ∀ j ∈ p.site.tail, Covered live (info j)
  other : ∀ i b, u.code.blocks i = some b → i ≠ p.site.pc →
    ∀ j ∈ b.instructions, Covered live (info j)
  terms : ∀ i b, u.code.blocks i = some b → ∀ r ∈ SSA.termUses b.term, live r

theorem marked_boundary : p.Boundary (marked u) where
  before := fun j m => coverage p.site.found j (by simp [m])
  after := fun j m => coverage p.site.found j (by simp [m])
  other := fun _ _ hb _ => coverage hb
  terms := fun _ _ hb => arguments hb

def paired (u : FiniteUnit) (live : Live) (pc : Nat) (s : Frame u.code.width)
    (pc' : Nat) (t : Frame u.code.width) :=
  pc = pc' ∧ Agree live s t ∧ ∃ b, u.code.blocks pc = some b

theorem same_finish (hb : u.code.blocks i = some b)
    (uses : ∀ r ∈ SSA.termUses b.term, live r) (h : Agree live s t) :
    ControlRel (paired u live) (finish u.code b.term s) (finish u.code b.term t) := by
  have link : FrameLink (fun r => live r) s t := ⟨h.world,h.regs⟩
  simp only [finish,link.chosen uses]
  cases pick : choose b.term s with
  | inr => exact .exit _ h.world
  | inl e =>
    have edge := choose_mem pick
    obtain ⟨dst,ht,_⟩ := FiniteUnit.target_block hb edge
    have args := fun r m => uses r
      (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,edge,m⟩))
    have both := link.edge_ok (ps := dst.params) args link
    simp only [ht,Option.bind_some]
    generalize transfer s dst.params e.args s = left, transfer t dst.params e.args t = right at both ⊢
    cases both with
    | none => exact .exit _ h.world
    | some h => exact .go ⟨rfl,⟨h.world,h.regs⟩,dst,ht⟩

theorem identical {xs : Code u.code.width} (ok : ∀ j ∈ xs, Covered live (info j))
    (h : Agree live s t) (four : Bool) :
    Dce.Match live (body four u.code.signed xs s) (body four u.code.signed xs t) := by
  obtain ⟨es,left,stop⟩ := body_sound four u.code.signed xs h ok
  obtain ⟨fs,right,done⟩ := body_sound four u.code.signed xs
    (show Agree live t t from ⟨rfl,fun _ _ => rfl⟩) ok
  exact ⟨es.trans fs.symm,⟨left.world.trans right.world.symm,
    fun r m => (left.regs r m).trans (right.regs r m).symm⟩,stop.trans done.symm⟩

theorem same_eval {xs : Code u.code.width} (ok : ∀ j ∈ xs, Covered live (info j))
    (hb : u.code.blocks i = some b) (uses : ∀ r ∈ SSA.termUses b.term, live r)
    (h : Agree live s t) (four : Bool) :
    let l := Point.eval u four xs b.term s
    let r := Point.eval u four xs b.term t
    l.1 = r.1 ∧ ControlRel (paired u live) l.2 r.2 := by
  obtain ⟨es,next,stop⟩ := identical (u := u) ok h four
  simp only [Point.eval,stop]
  refine ⟨es,?_⟩
  cases (body four u.code.signed xs t).2.2 with
  | some => exact .exit _ next.world
  | none => exact same_finish hb uses next

theorem unchanged (hb : u.code.blocks i = some b) (hi : i ≠ p.site.pc) (four : Bool)
    (s : Frame u.code.width) :
    (lower four p.change).runBlock i s = Point.eval u four b.instructions b.term s := by
  have current : p.change.blocks i = some b := by simp [p.old hb,prior,hi]
  simp only [lower,current,Point.eval,p.finish_old hb]
  rfl

theorem suffix (four : Bool) (s : Frame u.code.width) :
    (lower four p.change).runBlock p.join s = Point.eval u four p.site.tail p.site.term s := by
  have eq : ∀ s, finish p.change p.site.term s = finish u.code p.site.term s :=
    p.finish_old p.site.found
  simp only [lower,p.merge,last,Point.eval,eq]
  rfl

#print axioms marked_boundary
#print axioms same_finish
#print axioms identical
#print axioms same_eval
#print axioms unchanged
#print axioms suffix
end Optimizer.Sir.Execution.Subgraph

namespace Optimizer.Sir.Execution.Subgraph
open Dce Unused
variable {u : FiniteUnit} (p : Subgraph u) {i : Nat} {b : Block u.code.width}
  {s t : Frame u.code.width} {four : Bool}

def Routes (four : Bool) :=
  ∀ s, ∃ src dst x i y,
    body four u.code.signed p.original s = ([],src,none) ∧
    body four u.code.signed p.start s = ([],x,none) ∧
    finish p.change p.route x = .go i y ∧
    RunBlocks (lower four p.change) i y [] (.go p.join dst) ∧
    Agree (marked u) dst src

/-- Internal SSA names can be erased or replaced by edge-local names.
    Start with agreement at the region boundary, including loop re-entry. -/
def Refines (live : Live) (four : Bool) :=
  ∀ s t, Agree live s t → ∃ src dst x i y,
    body four u.code.signed p.original t = ([],src,none) ∧
    body four u.code.signed p.start s = ([],x,none) ∧
    finish p.change p.route x = .go i y ∧
    RunBlocks (lower four p.change) i y [] (.go p.join dst) ∧
    Agree live dst src

variable {live : Live}

theorem refines (ok : p.Routes four) : p.Refines (marked u) four := by
  intro s t h
  obtain ⟨src,dst,x,i,y,left,init,route,path,corr⟩ := ok s
  have mid := identical (u := u) (xs := p.original)
    (fun j m => coverage p.site.found j (by simp [m])) h four
  obtain ⟨es,r,stop,right⟩ := show ∃ es r stop,
      body four u.code.signed p.original t = (es,r,stop) from ⟨_,_,_,rfl⟩
  rw [left,right] at mid
  obtain ⟨rfl,same,rfl⟩ := mid
  exact ⟨r,dst,x,i,y,right,init,route,path,corr.world.trans same.world,
    fun a m => (corr.regs a m).trans (same.regs a m)⟩

def Step (live : Live) (four : Bool) (i : Nat) (s t : Frame u.code.width) :=
  ∃ c, RunBlocks (lower four p.change) i s ((lower four u.code).runBlock i t).1 c ∧
    ControlRel (paired u live) c ((lower four u.code).runBlock i t).2

theorem region (edge : p.Boundary live) (ok : p.Refines live four) (same : Agree live s t) :
    p.Step live four p.site.pc s t := by
  unfold Step
  rw [Point.runs p.site.found]
  have head : (lower four p.change).runBlock p.site.pc s =
      let (fs,v,status) := body four u.code.signed (p.site.pre ++ p.start) s
      (fs,match status with
        | some code => .exit code v.world
        | none => finish p.change p.route v) := by
    simp only [lower,p.first,Subgraph.head]
    rfl
  have link := identical (u := u) edge.before same four
  obtain ⟨es,l,stop,left⟩ := show ∃ es l stop,
      body four u.code.signed p.site.pre s = (es,l,stop) from ⟨_,_,_,rfl⟩
  obtain ⟨fs,r,status,right⟩ := show ∃ fs r status,
      body four u.code.signed p.site.pre t = (fs,r,status) from ⟨_,_,_,rfl⟩
  rw [left,right] at link
  obtain ⟨rfl,next,rfl⟩ := link
  cases stop with
  | some code =>
    refine ⟨.exit code l.world,.last ?_,?_⟩
    · simp only [head,Point.eval,body_append,left,right]
    · simp only [Point.eval,body_append,right]
      exact .exit _ next.world
  | none =>
    obtain ⟨z,dst,x,i,y,mid,initial,route,run,post⟩ := ok l r next
    obtain ⟨events,last⟩ := same_eval edge.after p.site.found
      (edge.terms _ _ p.site.found) post four
    have step : (lower four p.change).runBlock p.site.pc s = (es,.go i y) := by
      simp only [head,body_append,left,initial,List.append_nil,route]
      rfl
    have final : (lower four p.change).runBlock p.join dst =
        ((Point.eval u four p.site.tail p.site.term z).1,
         (Point.eval u four p.site.tail p.site.term dst).2) :=
      (p.suffix four dst).trans (Prod.ext events rfl)
    have path := RunBlocks.cons step (run.append (.last final))
    simp only [Point.eval,body_append,right,mid,List.nil_append] at path last ⊢
    exact ⟨_,path,last⟩

theorem packed_at (edge : p.Boundary live) (ok : p.Refines live four) :
    Packed (lower four p.change) (lower four u.code) := by
  obtain ⟨entry,start⟩ := u.entry_block
  refine ⟨paired u live,?_,fun _ _ => ⟨rfl,⟨rfl,fun _ _ => rfl⟩,entry,start⟩,?_⟩
  · change signature p.change = signature u.code
    have base : p.change.entry = u.code.entry := rfl
    simp [signature,base,p.old start,start]
    exact p.params start
  rintro i s _ t ⟨rfl,same,b,hb⟩
  by_cases hi : i = p.site.pc
  · subst i; exact p.region edge ok same
  rw [Point.runs hb]
  obtain ⟨es,ctrl⟩ := same_eval (edge.other _ _ hb hi) hb (edge.terms _ _ hb) same four
  exact ⟨(Point.eval u four b.instructions b.term s).2,.last ((p.unchanged hb hi four s).trans (Prod.ext es rfl)),ctrl⟩

def replace (legal : SSA.Valid u) (edge : p.Boundary live) (ok : p.Refines live four) : Expansion.Edit four ⟨u,legal⟩ :=
  if fit : p.typed then
    if check : SSA.check (p.unit fit) then
      ⟨⟨p.unit fit,SSA.check_iff.mp check⟩,p.packed_at edge ok⟩
    else Expansion.keep _
  else Expansion.keep _

theorem packed (ok : p.Routes four) : Packed (lower four p.change) (lower four u.code) :=
  p.packed_at p.marked_boundary (p.refines ok)

def commit (legal : SSA.Valid u) (ok : p.Routes four) : Expansion.Edit four ⟨u,legal⟩ :=
  p.replace legal p.marked_boundary (p.refines ok)

#print axioms refines
#print axioms replace
#print axioms region
#print axioms packed_at
#print axioms packed
#print axioms commit
end Optimizer.Sir.Execution.Subgraph

namespace Optimizer.Sir.Execution.Subgraph
variable {u : FiniteUnit} (p : Subgraph u) {i dest : Nat} {b : Block u.code.width}
  {s t z : Frame u.code.width}

theorem arrive {term : Terminator} {dst : Block u.code.width}
    (pick : choose term s = .inl ⟨dest,[]⟩)
    (there : p.change.blocks dest = some dst) (empty : dst.params = []) :
    finish p.change term s = .go dest s := by
  unfold finish
  have h : @choose p.change.width term s = .inl ⟨dest,[]⟩ := pick
  rw [h]
  simp only [there]
  simp only [Subgraph.change,Option.bind_some,empty]
  rfl

theorem run {four : Bool} (atBlock : p.change.blocks i = some b)
    (body_ok : body four u.code.signed b.instructions s = ([],t,none))
    (end_ok : finish p.change b.term t = .go dest z) :
    (lower four p.change).runBlock i s = ([],.go dest z) := by
  simp only [lower,atBlock]
  simp only [Subgraph.change,body_ok]
  exact congrArg (fun c => (([] : List RuntimeEvent),c)) end_ok

theorem transfer_to {op : Terminator} {dst : Block u.code.width} {args : List Nat}
    (pick : choose op s = .inl ⟨dest,args⟩)
    (there : p.change.blocks dest = some dst)
    (sent : transfer s dst.params args s = some t) :
    finish p.change op s = .go dest t := by
  have picked : @choose p.change.width op s = .inl ⟨dest,args⟩ := pick
  simp only [finish,picked,there]
  simp only [change,Option.bind_some,sent]

#print axioms arrive
#print axioms run
#print axioms transfer_to
end Optimizer.Sir.Execution.Subgraph
