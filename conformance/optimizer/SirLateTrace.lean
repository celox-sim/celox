import SirLateSplit
import SirReadDiamond
import SirSelection

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

def typedEdge (e : Edge) := ∃ t, p.change.blocks e.target = some t ∧
  t.params.map u.code.width = e.args.map u.code.width

theorem existing (hb : u.code.blocks i = some b) {e : Edge} (h : e ∈ successors b.term) :
    p.typedEdge e := by
  obtain ⟨t,ht,fit⟩ := FiniteUnit.target_block hb h
  exact ⟨_,p.old ht,by rw [p.same_params ht,fit]⟩

theorem typed (hb : p.change.blocks i = some b) (e : Edge) (he : e ∈ successors b.term) :
    p.typedEdge e := by
  rcases p.blocks hb with ⟨a,orig,rfl⟩ | ⟨f,_,rfl⟩ | ⟨_,rfl⟩
  · unfold atOld at he
    split at he
    · rcases List.mem_cons.mp he with rfl | h
      · exact ⟨_,p.side true,rfl⟩
      · obtain rfl := List.mem_singleton.mp h
        exact ⟨_,p.side false,rfl⟩
    · exact p.existing orig he
  · obtain rfl := List.mem_singleton.mp he
    rw [p.edge_eq]
    exact ⟨_,p.merge,p.send.fit f⟩
  · exact p.existing p.found he

def unit : FiniteUnit where
  code := p.change
  keys := p.keys
  covers := fun _ _ => p.covers
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨a,ha⟩ := u.entry_block
      exact ⟨_,p.old ha⟩
    exact fun _ _ hb => p.typed hb

theorem finish_old (hb : u.code.blocks i = some b) (s : Frame u.code.width) :
    finish p.change b.term s = finish u.code b.term s := by
  simp only [finish,change]
  cases pick : choose b.term s with
  | inr => rfl
  | inl e =>
    obtain ⟨dst,ht,_⟩ := FiniteUnit.target_block hb (choose_mem pick)
    have left := p.old ht
    simp only [change] at left
    simp only [left]
    rw [ht]
    simp only [Option.bind_some,p.same_params ht]
    cases transfer s dst.params e.args s <;> rfl

theorem head_go {f : Bool} (test : Predicate.Matches f (s.regs p.test.out)) :
    finish p.change p.head.term s = .go (p.next f) s := by
  have selected : choose p.head.term s = .inl (p.branch f) := by
    rw [← test.2]
    simp only [Plan.head,choose]
    split
    · rename_i eq; simp [eq]
    · rename_i ne; rw [decide_eq_true ne]
  have side' := p.side f
  simp only [change] at side'
  simp only [finish,change,selected,Plan.branch,side',Option.bind_some]
  rfl

theorem jump_go {f : Bool}
    (pass : transfer s p.send.params (p.send.args f) s = some t) :
    finish p.change (p.arm f).term s = .go p.join t := by
  have first : p.join ≠ p.start := by simp [Plan.join]
  have second : p.join ≠ p.start+1 := by simp [Plan.join]
  simp only [finish,change,Plan.arm,choose,Plan.edge,Projected.local_merge,first,second,↓reduceIte,Plan.last,
    Option.bind_some,pass]

#print axioms existing
#print axioms typed
#print axioms finish_old
#print axioms head_go
#print axioms jump_go
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

def rel (i : Nat) (s : Frame u.code.width) (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ Entered u four j t ∧ FrameLink p.split.visible t s

theorem terminal (visit : Entered u four i s) (hb : u.code.blocks i = some b)
    (uses : ∀ r ∈ termUses b.term, p.split.visible r)
    (done : (body four u.code.signed b.instructions s).2.2 = none)
    (link : FrameLink p.split.visible (body four u.code.signed b.instructions s).2.1 v) :
    ControlRel p.rel (finish u.code b.term v)
      (finish u.code b.term (body four u.code.signed b.instructions s).2.1) := by
  let x := (body four u.code.signed b.instructions s).2.1
  change ControlRel _ _ (finish u.code b.term x)
  simp only [finish,link.chosen uses]
  cases picked : choose b.term x with
  | inr => exact .exit _ link.world.symm
  | inl e =>
    have he := choose_mem picked
    obtain ⟨dst,ht,fit⟩ := FiniteUnit.target_block hb he
    have args : e.args.map (val x) = e.args.map (val v) := by
      exact List.map_congr_left fun r m => congrArg (Value.mk _) (link.regs r
        (uses _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,he,m⟩))))
    obtain ⟨a,z,l,r,post⟩ := link.transfer fit args
    have run : Took u four i s e a := ⟨b,dst,hb,ht,done,picked,l⟩
    change transfer x dst.params e.args x = some a at l
    simp only [ht, Option.bind_some, l, r]
    exact .go ⟨rfl,.step visit run,post.sub fun _ m => .inr m⟩

theorem final (visit : Entered u four i s) (hb : u.code.blocks i = some b)
    (uses : ∀ r ∈ termUses b.term, p.split.visible r)
    {xs : Code u.code.width} (v : Frame u.code.width)
    (status : (body four u.code.signed b.instructions s).2.2 =
        (body four u.code.signed xs v).2.2)
    (link : FrameLink p.split.visible (body four u.code.signed b.instructions s).2.1
      (body four u.code.signed xs v).2.1) :
    ControlRel p.rel (Point.eval u four xs b.term v).2
      (Point.eval u four b.instructions b.term s).2 := by
  simp only [Point.eval,← status]
  cases done : (body four u.code.signed b.instructions s).2.2 with
  | none => exact p.terminal visit hb uses done link
  | some => exact .exit _ link.world.symm

theorem runs {j : Nat} (hb : u.code.blocks i = some b) {xs : Code u.code.width}
    {ps : List Nat} (hit : p.change.blocks j = some ⟨ps,xs,b.term⟩) (t : Frame u.code.width) :
    (lower four p.change).runBlock j t = Point.eval u four xs b.term t := by
  refine (Point.runs (u := p.unit) (b := ⟨ps,xs,b.term⟩) hit four t).trans ?_
  simp only [Point.eval,unit,p.finish_old hb]
  rfl

#print axioms terminal
#print axioms final
#print axioms runs
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

variable {es : List RuntimeEvent}

theorem scope (h : Valid u) :
    Scoped .ret p.pre (available u p.pc p.ps) ∧
    Scoped p.term (p.mid ++ p.tail) (after (available u p.pc p.ps) p.pre) := by
  have both := h.scope p.found
  exact Scoped.parts (xs := p.pre) (ys := p.mid ++ p.tail) both

theorem clear (h : Valid u) (visit : Entered u four p.pc s)
    (step : body four u.code.signed p.pre s = (es,v,none)) :
    Plane.Clear (v.regs p.cond) := by
  have known := visit.safe h p.explicit p.marks
  simp only [params,p.found,Option.map_some,Option.getD_some] at known
  have read : p.pre ⊆ instructions u := fun _ m =>
    FiniteUnit.rows_subset p.found (fun _ b => b.instructions)
      (List.mem_append_left (p.mid ++ p.tail) m)
  have done : (body four u.code.signed p.pre s).2.2 = none := by rw [step]
  have safe := p.marks.body p.explicit (p.scope h).1 read known done
  rw [step] at safe
  exact safe _ ((p.scope h).2.uses.1 _ List.mem_cons_self) p.known

theorem run_head {f : Bool} (eval : body four u.code.signed p.head.instructions t = (es,v,none))
    (test : Predicate.Matches f (v.regs p.test.out)) :
    (lower four p.change).runBlock p.pc t = (es,.go (p.next f) v) := by
  refine (Point.runs (u := p.unit) p.first four t).trans ?_
  simp only [Point.eval,unit]
  have res : @body p.change.width four p.change.signed p.head.instructions t = (es,v,none) := eval
  simp only [res]
  exact congrArg (Prod.mk es) (p.head_go test)

theorem run_arm {f : Bool} (eval : body four u.code.signed (p.arm f).instructions t = (es,v,none))
    (pass : transfer v p.send.params (p.send.args f) v = some s) :
    (lower four p.change).runBlock (p.next f) t = (es,.go p.join s) := by
  refine (Point.runs (u := p.unit) (p.side f) four t).trans ?_
  have res : @body p.change.width four p.change.signed (p.arm f).instructions t = (es,v,none) := eval
  simp only [Point.eval,unit,res]
  exact congrArg (Prod.mk es) (p.jump_go pass)

#print axioms scope
#print axioms clear
#print axioms run_head
#print axioms run_arm
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

theorem path (h : Valid u) (visit : Entered u four p.pc s)
    (link : FrameLink p.split.visible s t) {es : List RuntimeEvent}
    (step : body four u.code.signed p.pre s = (es,v,none)) :
    ∃ fs l r, body four u.code.signed p.mid v = (fs,l,none) ∧
      RunBlocks (lower four p.change) p.pc t (es ++ fs) (.go p.join r) ∧
      FrameLink p.split.visible l r := by
  let f := decide ((v.regs p.cond).payload ≠ 0)
  have test : Predicate.Matches f (v.regs p.cond) := ⟨p.clear h visit step,rfl⟩
  obtain ⟨events,status,post⟩ := Split.retained p.mobile link
  rw [step] at events status post
  obtain ⟨z,norm,same,ok⟩ := Test.runs post p.publicCond test p.hidden four u.code.signed
  have head : body four u.code.signed p.head.instructions t = (es,z,none) := by
    simp only [Plan.head,body_append,← events,← status,norm,List.append_nil]
  have ready : FrameLink p.split.visible (body four u.code.signed p.pre s).2.1 z := by
    rw [step]; exact same
  obtain ⟨a,side,joined⟩ := Split.deliver p.mobile (p.scope h).1 f (fun r m => p.moved r ⟨f,m⟩)
    (by rw [step]) ready
  rw [step] at joined
  obtain ⟨fs,l,m,r,left,right,pass,endLink⟩ := Target.send p.allowed test
    (joined.sub (fun _ m => .inl m)) (joined.regs _ (p.source f)) four u.code.signed
  have arm : body four u.code.signed (p.arm f).instructions z = (fs,m,none) := by
    simp only [Plan.arm,body_append,side,right,List.nil_append]
  exact ⟨_,_,_,left,.cons (p.run_head head ok) (.last (p.run_arm arm pass)),endLink⟩

def Match (i : Nat) (t : Frame u.code.width)
    (result : List RuntimeEvent × Control u.code.width) :=
  ∃ c, RunBlocks (lower four p.change) i t result.1 c ∧ ControlRel p.rel c result.2

theorem stopped (link : FrameLink p.split.visible s t) {es : List RuntimeEvent} {err : Status}
    (step : body four u.code.signed p.pre s = (es,v,some err)) :
    p.Match p.pc t (Point.eval u four p.original.instructions p.term s) := by
  obtain ⟨events,status,post⟩ := Split.retained p.mobile link
  rw [step] at events status post
  let z := (body four u.code.signed (p.split.head p.pre) t).2.1
  have head : @body p.change.width four p.change.signed p.head.instructions t = (es,z,some err) := by
    change body four u.code.signed p.head.instructions t = _
    simp only [Plan.head,body_append,← events,← status]
    rfl
  simp only [Match,Point.eval,Plan.original,body_append,step]
  refine ⟨.exit err z.world,.last ?_,.exit err post.world.symm⟩
  refine (Point.runs (u := p.unit) p.first four t).trans ?_
  simp only [Point.eval,unit,head]
  rfl

#print axioms path
#print axioms stopped
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

theorem changed (h : Valid u) (visit : Entered u four p.pc s)
    (link : FrameLink p.split.visible s t) :
    p.Match p.pc t (Point.eval u four p.original.instructions p.original.term s) := by
  obtain ⟨es,v,stop,step⟩ := (show ∃ es v stop,
      body four u.code.signed p.pre s = (es,v,stop) from ⟨_,_,_,rfl⟩)
  cases stop with
  | some => exact p.stopped link step
  | none =>
    obtain ⟨fs,l,r,mid,both,arrive⟩ := p.path h visit link step
    have read : ∀ i ∈ p.tail, (info i).readsAll = false := fun i m =>
      p.explicit _ (FiniteUnit.rows_subset p.found (fun _ b => b.instructions)
        (List.mem_append_right p.pre (List.mem_append_right p.mid m)))
    obtain ⟨events,status,post⟩ := p.suffix.exec read arrive four u.code.signed
    have run : (lower four p.change).runBlock p.join r = Point.eval u four p.tail p.term r :=
      p.runs p.found p.merge r
    refine ⟨_,?_,p.final visit p.found p.suffix.2 (xs := p.tail) r ?_ ?_⟩
    · have last := both.append (.last (Prod.ext (congrArg Prod.fst run) (congrArg Prod.snd run)))
      simp only [Point.eval,Plan.original,body_append,step,mid,events,List.append_assoc] at last ⊢
      exact last
    · simpa only [Plan.original,body_append,step,mid] using status
    · simpa only [Plan.original,body_append,step,mid] using post

theorem unchanged (visit : Entered u four i s) (hb : u.code.blocks i = some b) (diff : i ≠ p.pc)
    (link : FrameLink p.split.visible s t) :
    p.Match i t (Point.eval u four b.instructions b.term s) := by
  have hit := p.old hb
  simp only [atOld,diff,↓reduceIte] at hit
  have read := p.external i diff b hb
  obtain ⟨events,status,post⟩ := read.exec
    (fun _ m => p.explicit _ (FiniteUnit.rows_subset hb (fun _ b => b.instructions) m))
    link four u.code.signed
  refine ⟨_,.last ?_,p.final visit hb read.2 t status post⟩
  exact (p.runs hb hit t).trans (Prod.ext events.symm rfl)

theorem sound (h : Valid u) : Packed (lower four p.change) (lower four u.code) := by
  refine ⟨p.rel,?_,fun _ _ => ⟨rfl,.start _ _,.refl ..⟩,?_⟩
  · obtain ⟨b,hb⟩ := u.entry_block
    change ((p.change.blocks u.code.entry).map Block.params).getD [] = signature u.code
    rw [p.old hb, signature, hb]
    exact p.same_params hb
  rintro i t _ s ⟨rfl,visit,link⟩
  by_cases same : i = p.pc
  · subst i
    rw [Point.runs p.found]
    exact p.changed h visit link
  · have found : ∃ b, u.code.blocks i = some b := by
      cases visit with
      | start => obtain ⟨b,hb⟩ := u.entry_block; exact ⟨_,hb⟩
      | step _ took => exact ⟨_,took.target⟩
    obtain ⟨b,hb⟩ := found
    rw [Point.runs hb]
    exact p.unchanged visit hb same link

#print axioms changed
#print axioms unchanged
#print axioms sound
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

variable {j : Nat}

theorem at_side (f : Bool) : p.unit.code.blocks (p.next f) = some (p.arm f) := p.side f
theorem at_join : p.unit.code.blocks p.join = some p.last := p.merge
theorem at_head : p.unit.code.blocks p.pc = some p.head := p.first

theorem low : p.pc < p.start := p.room _ (u.covers _ _ p.found)
theorem high (f : Bool) : p.start ≤ p.next f := by cases f <;> simp [Plan.next,Projected.local_dest]
theorem top : p.start ≤ p.join := Nat.le_add_right _ _

theorem head_edges : edges p.unit p.pc = [p.next true,p.next false] := by
  rw [edges,p.at_head]; rfl

theorem arm_edges (f : Bool) : edges p.unit (p.next f) = [p.join] := by
  rw [edges,p.at_side]
  change [(p.edge f).target] = _
  rw [p.edge_eq]

theorem last_edges : edges p.unit p.join = edges u p.pc := by
  rw [edges,edges,p.at_join,p.found]; rfl

theorem outside (lt : i < p.start) (neq : i ≠ p.pc) :
    p.unit.code.blocks i = u.code.blocks i := by
  cases hb : u.code.blocks i with
  | some b =>
    have hit := p.old hb
    simp only [atOld,neq,↓reduceIte] at hit
    exact hit
  | none =>
    simp only [unit,change,Plan.join,hb,Option.map_none]
    repeat' first | rfl | omega | split

theorem outside_edges (lt : i < p.start) (neq : i ≠ p.pc) : edges p.unit i = edges u i := by
  rw [edges,edges,p.outside lt neq]
  rfl

theorem ends (u : FiniteUnit) (step : j ∈ edges u i) : i ∈ u.keys ∧ j ∈ u.keys := by
  cases hb : u.code.blocks i with
  | none => simp [edges,hb] at step
  | some b =>
    simp only [edges,hb,Option.map_some,Option.getD_some] at step
    obtain ⟨e,m,rfl⟩ := List.mem_map.mp step
    obtain ⟨_,ht,_⟩ := FiniteUnit.target_block hb m
    exact ⟨u.covers _ _ hb,u.covers _ _ ht⟩

theorem lift {xs} (path : Path u.code.entry (edges u) i xs) :
    ∃ ys, Path p.unit.code.entry (edges p.unit) i ys := by
  induction path with
  | start => exact ⟨_,.start⟩
  | @step src xs dst pre e ih =>
    obtain ⟨ys,visit⟩ := ih
    by_cases same : src = p.pc
    · subst src
      have head : p.next true ∈ edges p.unit p.pc := p.head_edges.symm ▸ List.mem_cons_self
      have arm : p.join ∈ edges p.unit (p.next true) := by rw [p.arm_edges]; simp
      exact ⟨_,.step (.step (.step visit head) arm) (p.last_edges.symm ▸ e)⟩
    · rw [← p.outside_edges (p.room src (ends u e).1) same] at e
      exact ⟨_,.step visit e⟩

#print axioms head_edges
#print axioms arm_edges
#print axioms last_edges
#print axioms outside
#print axioms outside_edges
#print axioms ends
#print axioms lift
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

variable {j : Nat} {xs ys : List Nat}

theorem reachable (h : Valid u) (mem : i ∈ p.unit.keys) : ∃ ys,
    Path p.unit.code.entry (edges p.unit) i ys := by
  have old {j} (m : j ∈ u.keys) := p.lift (h.reachable j m).choose_spec
  obtain ⟨ys,visit⟩ := old (u.covers _ _ p.found)
  have via (f : Bool) : Path p.unit.code.entry (edges p.unit) (p.next f) (p.pc::ys) :=
    .step visit (by rw [p.head_edges]; cases f <;> simp)
  change i ∈ p.keys at mem
  simp only [keys,List.mem_cons] at mem
  rcases mem with rfl | rfl | rfl | m
  · exact ⟨_,via true⟩
  · exact ⟨_,via false⟩
  · exact ⟨_,.step (via true) (by rw [p.arm_edges]; simp)⟩
  · exact old m

def Follows (i : Nat) (ys : List Nat) :=
  ∃ xs, Path u.code.entry (edges u) i xs ∧ ∀ x ∈ xs, x ∈ ys ∧ (x = p.pc → p.join ∈ ys)

def New (i : Nat) := i = p.join ∨ ∃ f, i = p.next f

theorem New.ge (h : p.New i) : p.start ≤ i := by
  rcases h with rfl | ⟨f,rfl⟩
  · exact p.top
  · exact p.high _

theorem Follows.more (visit : p.Follows i xs) (j : Nat) : p.Follows i (j::xs) := by
  obtain ⟨ys,path,both⟩ := visit
  exact ⟨_,path,fun x m => ⟨List.mem_cons_of_mem _ (both x m).1,
    fun eq => List.mem_cons_of_mem _ ((both x m).2 eq)⟩⟩

/-- Project every path in the split CFG back to an original path.
    Each completed visit to the old block includes its merge block. -/
theorem collapse (path : Path p.unit.code.entry (edges p.unit) i xs) :
    (i < p.start ∧ p.Follows i xs) ∨ (p.New i ∧ p.pc ∈ xs ∧ p.Follows p.pc xs) := by
  induction path with
  | start =>
    obtain ⟨a,ha⟩ := u.entry_block
    exact .inl ⟨p.room _ (u.covers _ _ ha),[],.start,by simp⟩
  | @step src prev dst pre e ih =>
    rcases ih with ⟨lt,seen⟩ | ⟨new,pc,seen⟩
    · by_cases atHead : src = p.pc
      · subst src
        rw [p.head_edges] at e
        refine .inr ⟨.inr ?_,List.mem_cons_self,Follows.more p seen _⟩
        rcases List.mem_cons.mp e with rfl | rest
        · exact ⟨true,rfl⟩
        · exact ⟨false,List.mem_singleton.mp rest⟩
      · rw [p.outside_edges lt atHead] at e
        obtain ⟨ys,path,keep⟩ := seen
        refine .inl ⟨p.room _ (ends u e).2,_,.step path e,?_⟩
        intro x m
        rcases List.mem_cons.mp m with rfl | d
        · exact ⟨List.mem_cons_self,fun eq => (atHead eq).elim⟩
        exact ⟨List.mem_cons_of_mem _ (keep x d).1,fun eq =>
          List.mem_cons_of_mem _ ((keep x d).2 eq)⟩
    · rcases new with rfl | ⟨f,rfl⟩
      · rw [p.last_edges] at e
        obtain ⟨ys,path,keep⟩ := seen
        refine .inl ⟨p.room _ (ends u e).2,_,.step path e,?_⟩
        intro x m
        rcases List.mem_cons.mp m with rfl | d
        · exact ⟨List.mem_cons_of_mem _ pc,fun _ => List.mem_cons_self⟩
        exact ⟨List.mem_cons_of_mem _ (keep x d).1,fun eq =>
          List.mem_cons_of_mem _ ((keep x d).2 eq)⟩
      · rw [p.arm_edges] at e
        exact .inr ⟨.inl (List.mem_singleton.mp e),List.mem_cons_of_mem _ pc,
          Follows.more p seen _⟩

#print axioms reachable
#print axioms New.ge
#print axioms Follows.more
#print axioms collapse
end Optimizer.Sir.Execution.Branchify.Site

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

theorem Split.partition (p : Split) (xs : Code w) :
    (p.head xs ++ (p.taken true xs ++ p.taken false xs)).Perm xs := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    cases select : p.side i with
    | none =>
      simp only [head,taken,List.filter_cons,select] at ih ⊢
      simpa using ih.cons i
    | some f =>
      cases f
      · have order := (List.perm_middle (a := i) (l₁ := p.taken true xs)
          (l₂ := p.taken false xs)).append_left (p.head xs)
        have ok := order.trans (List.perm_middle.trans (ih.cons i))
        simpa [head,taken,select] using ok
      · simpa [head,taken,select] using List.perm_middle.trans (ih.cons i)

theorem Split.names (p : Split) (xs : Code w) :
    (written (p.head xs) ++ (written (p.taken true xs) ++ written (p.taken false xs))).Perm
      (written xs) := by
  simpa only [written,List.filterMap_append] using
    (p.partition xs).filterMap (fun i => (info i).dst)

theorem Target.no_dst {q : Diamond.Choice w} (m : Target q) (b : Bool) :
    written (m.arm b) = [] := by cases m <;> rfl

theorem Target.no_out {q : Diamond.Choice w} (m : Target q) :
    written m.before = [] := by cases m <;> rfl

theorem Plan.middle (p : Plan w) : written p.mid = [p.q.out] := by
  change p.q.out :: written p.send.before = _
  rw [Target.no_out]

theorem Target.sub {q : Diamond.Choice w} (m : Target q) : m.params.Sublist [q.out] := by
  cases m <;> simp [params,Projected.local_param]

#print axioms Split.partition
#print axioms Split.names
#print axioms Target.no_dst
#print axioms Target.no_out
#print axioms Plan.middle
#print axioms Target.sub
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

variable {r : Nat}

def Fresh := (written p.test.code).Nodup ∧ ∀ r ∈ written p.test.code, r ∉ sites u

def chunk := [p.pc,p.next true,p.next false,p.join]
def localSites := p.chunk.flatMap (owned p.unit)
def restored := p.ps ++ written p.pre ++ p.send.params ++ written p.tail

theorem names : p.localSites.Perm (written p.test.code ++ p.restored) := by
  have swap {x y suffix : List Nat} :
      (x ++ (y ++ suffix)).Perm (y ++ (x ++ suffix)) := by
    simpa only [List.append_assoc] using
      (List.perm_append_comm (l₁ := x) (l₂ := y)).append_right suffix
  have head : owned p.unit p.pc = decls p.head := at_block p.at_head
  have arms (f) : owned p.unit (p.next f) = decls (p.arm f) := at_block (p.at_side f)
  have last : owned p.unit p.join = decls p.last := at_block p.at_join
  simp only [localSites,chunk,List.flatMap_cons,List.flatMap_nil,List.append_nil,
    head,arms,last,decls,
    Plan.head,Plan.arm,Plan.last,restored,written_append,Target.no_dst,List.nil_append,
    List.append_assoc]
  refine (swap (x := written (p.split.head p.pre)) (y := written p.test.code)
    |>.append_left p.ps).trans (swap.trans ?_)
  apply List.Perm.append_left
  apply List.Perm.append_left
  simpa only [List.append_assoc] using (p.split.names p.pre).append_right
    (p.send.params ++ written p.tail)

theorem original_names : owned u p.pc =
    p.ps ++ (written p.pre ++ ([p.q.out] ++ written p.tail)) := by
  rw [at_block p.found,decls,Plan.original,written_append,written_append,p.middle]

theorem sub : p.restored.Sublist (owned u p.pc) := by
  rw [p.original_names]
  simp only [restored,List.append_assoc]
  exact ((p.send.sub.append_right _).append_left _).append_left _

theorem from_chunk (m : i ∈ p.chunk) (d : r ∈ owned p.unit i) :
    r ∈ written p.test.code ∨ r ∈ owned u p.pc := by
  have hit : r ∈ p.localSites := List.mem_flatMap.mpr ⟨_,m,d⟩
  exact (List.mem_append.mp (p.names.mem_iff.mp hit)).imp_right (fun m => p.sub.subset m)

theorem unique (h : Valid u) (fresh : p.Fresh) : p.localSites.Nodup := by
  apply p.names.nodup_iff.mpr
  refine List.nodup_append.mpr ⟨fresh.1,p.sub.nodup (h.owned _),?_⟩
  rintro x m _ d rfl
  exact fresh.2 _ m (Diamond.Site.owned_mem (p.sub.subset d))

#print axioms names
#print axioms original_names
#print axioms sub
#print axioms from_chunk
#print axioms unique
end Optimizer.Sir.Execution.Branchify.Site
