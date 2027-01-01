import SirSelection

namespace Optimizer.Sir.Execution.Diamond
open Dce SSA
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool}

theorem Sources.widths {head xs : Code w} {c flag args inputs}
    (h : Sources head c xs flag args inputs) :
    args.map w = inputs.map w := by
  cases h with
  | same => rfl
  | @guarded _ _ _ _ hy => simp [hy]

/-- A successful match is specified entirely by the source CFG, the
    mask analysis, and the names chosen for new temporaries. -/
structure Site (u : FiniteUnit) (four : Bool) where
  pc : Nat
  join : Nat
  head : Block u.code.width
  tail : Block u.code.width
  plan : Body u.code.width
  edge : Bool → Edge
  inputs : Bool → List Nat
  merge : Bool
  found : u.code.blocks pc = some head
  joined : u.code.blocks join = some tail
  branch : head.term = .branch plan.cond (edge true) (edge false)
  arms : ∀ f, Arm u join (edge f) (plan.arm f) (inputs f)
  mapping : ∀ f, Sources head.instructions plan.cond (plan.arm f) f (inputs f) (srcs f plan.args)
  ready : plan.Ready (scope u pc head)
  merged : merge → outs plan.args = tail.params
  marks : Plane.Certificate u four
  known : marks.mark plan.cond

namespace Site
variable (p : Site u four)

theorem successor (flag : Bool) : p.edge flag ∈ successors p.head.term := by
  rw [p.branch]
  cases flag <;> simp [successors]

theorem fits : p.tail.params.map u.code.width = (outs p.plan.args).map u.code.width := by
  rw [(p.arms true).target p.found (p.successor true) p.joined, (p.mapping true).widths]
  simp only [outs, srcs, List.map_map, Function.comp_def]
  exact List.map_congr_left fun _ _ => Choice.fit _ _

def rest := if p.merge then p.tail.instructions else []
def term := if p.merge then p.tail.term else .jump ⟨p.join, outs p.plan.args⟩

def edit : Point u where
  pc := p.pc
  code := p.head.instructions ++ (p.plan.emit ++ p.rest)
  term := p.term
  typed := by
    intro e m
    unfold term at m
    split at m
    · exact FiniteUnit.target_block p.joined m
    · obtain rfl := List.mem_singleton.mp m
      exact ⟨p.tail, p.joined, p.fits⟩

theorem arm_scope (h : Valid u) (flag : Bool) :
    Scoped (.jump ⟨p.join, p.inputs flag⟩) (p.plan.arm flag) (scope u p.pc p.head) := by
  refine ⟨(p.arms flag).uses p.found (p.successor flag) h, ?_, ?_⟩
  · have unique : ∀ {e xs args}, Arm u p.join e xs args → (written xs).Nodup := by
      intro _ _ _ arm
      cases arm with
      | direct => exact .nil
      | via _ hit => exact (h.scope hit).unique
    exact unique (p.arms flag)
  · cases flag
    · exact p.ready.arms.freshRight
    · exact p.ready.arms.freshLeft

theorem explicit (read : Copies.Explicit u) (flag : Bool) :
    ∀ i ∈ p.plan.arm flag, (info i).readsAll = false := by
  have sub : ∀ {e xs args}, Arm u p.join e xs args → xs ⊆ instructions u := by
    intro _ _ _ arm
    cases arm with
    | direct => exact List.nil_subset _
    | via _ hit => exact FiniteUnit.rows_subset hit (fun _ b => b.instructions)
  exact fun i m => read _ (sub (p.arms flag) m)

#print axioms fits
#print axioms edit
#print axioms arm_scope
#print axioms explicit
end Site
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond.Site
open Dce SSA Predicate
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {s t v : Frame u.code.width} {es : List RuntimeEvent}

theorem enter (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four p.pc s)
    (head : body four u.code.signed p.head.instructions s = (es,v,none))
    (link : FrameLink (scope u p.pc p.head) v t) :
    ∃ a r z, Entered u four p.join a ∧
      RunBlocks (lower four u.code) p.pc s es (.go p.join a) ∧
      body four u.code.signed p.plan.emit t = ([],r,none) ∧
      transfer r p.tail.params (outs p.plan.args) r = some z ∧
      FrameLink (available u p.join p.tail.params) a z := by
  let flag := decide ((v.regs p.plan.cond).payload ≠ 0)
  have picked : choose p.head.term v = .inl (p.edge flag) := by
    simp only [p.branch, choose, flag]
    split
    · rename_i test; simp [test]
    · rename_i test; rw [decide_eq_true test]
  have known := visit.safe h read p.marks
  simp only [params, p.found, Option.map_some, Option.getD_some] at known
  have done : (body four u.code.signed p.head.instructions s).2.2 = none := by simp [head]
  have rows := FiniteUnit.rows_subset p.found (fun _ b => b.instructions)
  have safe := p.marks.body read (h.scope p.found) rows known done
  rw [head] at safe
  have test : Matches flag (v.regs p.plan.cond) :=
    ⟨safe _ p.ready.control p.known, rfl⟩
  have ok := p.arm_scope h flag
  have args := (p.mapping flag).defined ok.uses (by
    intro x m
    exact ok.uses.terminal x (by simpa [termUses, successors, Projected.controlUses] using m))
  obtain ⟨l,r,left,right,mid,out⟩ :=
    p.ready.sound link test ok.uses
      (fun x m => args _ (List.mem_map_of_mem m)) ((p.arms flag).order h) four u.code.signed
  have same := (p.mapping flag).same_values
    (s := s) (sg := u.code.signed) (four := four) (by rw [head]; exact test)
    (h.scope p.found) (fun _ mem => read _ (rows mem)) done ok (p.explicit read flag)
    p.ready.control (t := l) (by rw [head]; exact left)
  have priorLink := mid.sub (b := prior u p.join)
    (fun _ m => (p.arms flag).prior_at_join p.found (p.successor flag) m)
  obtain ⟨a,z,tr,post,endLink⟩ := priorLink.transfer
    ((p.arms flag).target p.found (p.successor flag) p.joined) (out.trans same).symm
  obtain ⟨entered,steps⟩ := (p.arms flag).travel p.found (p.successor flag)
    visit head picked left p.joined tr
  exact ⟨a,r,z,entered,steps,right,post,endLink⟩

#print axioms enter
end Optimizer.Sir.Execution.Diamond.Site

namespace Optimizer.Sir.Execution

namespace Diamond.Site
open SSA Dce
variable {u : FiniteUnit} {four : Bool} (p : Site u four)

theorem at_head (h : Valid u) (read : Copies.Explicit u) : p.edit.Local four := by
  intro b hb s t visit link
  rw [show b = p.head from Option.some.inj (hb.symm.trans p.found)] at link
  change Point.Match u four p.pc s
    (Point.eval u four (p.head.instructions ++ (p.plan.emit ++ p.rest)) p.term t)
  obtain ⟨events, status, world, carry⟩ := link.same_body (h.uses _ _ p.found)
    (fun _ m => read _ (FiniteUnit.rows_subset p.found (fun _ b => b.instructions) m))
    four u.code.signed
  generalize left : body four u.code.signed p.head.instructions s = l at events status world carry
  generalize right : body four u.code.signed p.head.instructions t = r at events status world carry
  obtain ⟨es,v,stop⟩ := l
  obtain ⟨fs,z,mode⟩ := r
  simp only at events status
  subst fs mode
  cases stop with
  | some code =>
    refine ⟨.exit code v.world, .last ?_, ?_⟩
    · rw [Point.runs p.found]
      simp [Point.eval, body_append, left, right]
      rfl
    · simp only [Point.eval, body_append, right]
      exact .exit _ world
  | none =>
    obtain ⟨a,y,w,entered,steps,emit,move,post⟩ := p.enter h read visit left (carry rfl)
    have eq : Point.eval u four (p.head.instructions ++ (p.plan.emit ++ p.rest)) p.term t =
        (es ++ (Point.eval u four p.rest p.term y).1, (Point.eval u four p.rest p.term y).2) := by
      simp only [Point.eval, body_append, right, emit, List.nil_append]
    rw [eq]
    unfold rest term
    cases merge : p.merge with
    | true =>
      rw [p.merged merge, transfer_self] at move
      cases move
      obtain ⟨ctrl,tail,final⟩ := Point.ordinary h read entered p.joined post
      exact ⟨ctrl, steps.append tail, final⟩
    | false =>
      refine ⟨.go p.join a, ?_, ?_⟩
      · simpa [Point.eval,body] using steps
      · simp only [Bool.false_eq_true, ↓reduceIte, Point.eval, body, finish, choose,
          p.joined, Option.bind_some, move]
        apply ControlLink.go
        exact ⟨rfl,entered,by simpa only [params,p.joined,Option.map_some,Option.getD_some] using post⟩

def optimize := Reachable.apply p.edit.unit

theorem sound (h : Valid u) (read : Copies.Explicit u) :
    Packed (lower four u.code) (lower four p.optimize.code) :=
  (Point.sound h read (p.at_head h read)).trans (Reachable.unit_sound p.edit.unit four).packed

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → FiniteUnit)
    (valid : ∀ a, Valid (units a)) (read : ∀ a, Copies.Explicit (units a))
    (sites : ∀ a, Site (units a) four) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).code)
      (roots.map fun a => (sites a).optimize.code) :=
  equivalent_aligned (R := Eq) roots _ _ four
    ⟨fun _ => rfl, fun i {_ _} => congrArg i.drive, fun {_ _} => congrArg view⟩
    fun a => ((sites a).sound (valid a) (read a)).aligned

#print axioms at_head
#print axioms sound
#print axioms all_inputs
end Diamond.Site
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Point
open SSA Reachable
variable {u : FiniteUnit} {p : Point u} {i j r : Nat} {ys : List Nat}

inductive Through (u : FiniteUnit) (hide : Nat → Bool) : Nat → Nat → Prop where
  | last {i j : Nat} (edge : j ∈ edges u i) : Through u hide i j
  | step {i k j : Nat} (edge : k ∈ edges u i) (hidden : hide k)
      (rest : Through u hide k j) : Through u hide i j

/-- Every path entering the folded blocks passes through the edited
    block. New edges summarize nonempty paths in this region. -/
structure Region (p : Point u) where
  hide : Nat → Bool
  here : ¬hide p.pc
  entry : ¬hide u.code.entry
  inside : ∀ {x y}, y ∈ edges u x → hide y → x = p.pc ∨ hide x
  exits : ∀ j ∈ edges p.unit p.pc, ¬hide j ∧ Through u hide p.pc j

theorem same_edges (ne : i ≠ p.pc) : edges p.unit i = edges u i := by
  simp [edges,unit,change,block,ne,Function.comp_def]

namespace Region
variable (g : Region p)

def owner (x : Nat) := if g.hide x then p.pc else x

theorem single_entry (hit : g.hide j) : dominates u p.pc j := by
  intro xs path
  induction path with
  | start => exact (g.entry hit).elim
  | step _ e ih =>
    rcases g.inside e hit with rfl | prev
    · exact List.mem_cons_self
    · exact List.mem_cons_of_mem _ (ih prev)

theorem stays (path : Path p.unit.code.entry (edges p.unit) j ys) : ¬g.hide j := by
  induction path with
  | start => exact g.entry
  | @step i _ j _ step ih =>
    by_cases eq : i = p.pc
    · subst i; exact (g.exits _ step).1
    rw [same_edges eq] at step
    exact fun h => ih ((g.inside step h).resolve_left eq)

theorem live (m : j ∈ reachable p.unit) : ¬g.hide j := by
  obtain ⟨_, path⟩ := reachable_path m
  exact g.stays path

theorem extend (h : Through u g.hide i j) (path : Path u.code.entry (edges u) i ys)
    {zs : List Nat} (prev : ∀ x ∈ ys, g.owner x ∈ zs) (incl : g.owner i ∈ zs)
    (head : p.pc ∈ zs) :
    ∃ xs, Path u.code.entry (edges u) j xs ∧ ∀ x ∈ xs, g.owner x ∈ zs := by
  induction h generalizing ys with
  | last e =>
    exact ⟨_, .step path e, List.forall_mem_cons.mpr ⟨incl,prev⟩⟩
  | step e hidden _ ih =>
    exact ih (.step path e) (List.forall_mem_cons.mpr ⟨incl,prev⟩)
      (by simp only [owner,hidden,↓reduceIte,head])

theorem expand (path : Path p.unit.code.entry (edges p.unit) j ys) :
    ∃ xs, Path u.code.entry (edges u) j xs ∧ ∀ x ∈ xs, g.owner x ∈ ys := by
  induction path with
  | start => exact ⟨_, .start, by simp⟩
  | @step i prev j path e ih =>
    obtain ⟨xs,hx,sub⟩ := ih
    have incl : g.owner i ∈ i::prev := by simp [owner,g.stays path]
    by_cases eq : i = p.pc
    · subst i
      exact g.extend (g.exits _ e).2 hx (fun _ m => List.mem_cons_of_mem _ (sub _ m))
        incl List.mem_cons_self
    rw [same_edges eq] at e
    exact ⟨_, .step hx e, List.forall_mem_cons.mpr
      ⟨incl,fun _ m => List.mem_cons_of_mem _ (sub _ m)⟩⟩

theorem dominance (old : dominates u i j) : dominates (apply p.unit) (g.owner i) j := by
  intro xs path
  obtain ⟨ys,orig,sub⟩ := g.expand (prune_path.mp path)
  exact sub _ (old ys orig)

#print axioms single_entry
#print axioms live
#print axioms expand
#print axioms dominance
end Region
end Optimizer.Sir.Execution.Point

namespace Optimizer.Sir.Execution.Point.Region
open SSA Reachable
variable {u : FiniteUnit} {p : Point u} {g : Region p} {i j r : Nat}

theorem same_owned (ne : i ≠ p.pc) : owned p.unit i = owned u i := by
  simp [owned,unit,change,block,ne,Function.comp_def]

theorem kept (m : i ∈ reachable p.unit) : owned (apply p.unit) i = owned p.unit i := by
  simp [owned,apply,prune,m]

/-- Local obligations for folding a region. The new row may introduce
    fresh names but must retain every live-in definition it absorbs. -/
structure Layout (g : Region p) : Prop where
  unique : (owned p.unit p.pc).Nodup
  keeps : ∀ x, g.owner x = p.pc → owned u x ⊆ owned p.unit p.pc
  origin : ∀ x r, r ∈ owned p.unit p.pc → r ∈ owned u x → g.owner x = p.pc
  uses : ∀ b, u.code.blocks p.pc = some b → defined p.term p.code (available u p.pc b.params)

namespace Layout
variable (d : Layout g)

include d in
theorem old (m : r ∈ owned u i) : r ∈ owned p.unit (g.owner i) := by
  by_cases eq : g.owner i = p.pc
  · rw [eq]; exact d.keeps _ eq m
  have stay : g.owner i = i := by
    unfold owner at *
    split at eq
    · exact (eq rfl).elim
    · split <;> first | contradiction | rfl
  rw [same_owned eq,stay]
  exact m

include d in
theorem prior_at (h : Valid u) (m : prior u j r) (live : j ∈ reachable p.unit) :
    prior (apply p.unit) j r := by
  obtain ⟨x,ne,dom,mem⟩ := prior_iff.mp m
  have moved := g.dominance dom
  obtain ⟨xs,orig⟩ := reachable_path live
  have path := prune_path.mpr orig
  obtain ⟨_,earlier,_⟩ := path.prefixPath (moved xs path)
  refine prior_iff.mpr ⟨g.owner x, ?_, moved, ?_⟩
  · intro eq
    unfold owner at eq
    split at eq
    · rename_i hidden
      subst j
      obtain ⟨b,hb⟩ : ∃ b, u.code.blocks x = some b := by
        cases hx : u.code.blocks x with
        | none => simp [owned,hx] at mem
        | some => exact ⟨_,rfl⟩
      exact h.strict hb (dom.trans (g.single_entry hidden))
    · exact ne eq
  · rw [kept (path_reachable (prune_path.mp earlier))]
    exact d.old mem

include d in
theorem distinct (h : Valid u) (keys : u.keys.Nodup) : (sites (apply p.unit)).Nodup := by
  have live {i} (m : i ∈ (apply p.unit).keys) :=
    (retain_iff _ _).mp (List.mem_filter.mp m).2
  apply distinct_sites (keys := keys.sublist (List.filter_sublist))
  · intro i mi
    rw [kept (live mi)]
    by_cases eq : i = p.pc
    · subst i; exact d.unique
    · rw [same_owned eq]; exact h.owned _
  intro i mi j mj r a b
  rw [kept (live mi)] at a
  rw [kept (live mj)] at b
  have unchanged {x} (m : x ∈ (apply p.unit).keys) : g.owner x = x := by
    simp [owner,g.live (live m)]
  by_cases hi : i = p.pc
  · subst i
    by_cases hj : j = p.pc
    · exact hj.symm
    rw [same_owned hj] at b
    exact (d.origin _ _ a b).symm.trans (unchanged mj)
  rw [same_owned hi] at a
  by_cases hj : j = p.pc
  · subst j
    exact (unchanged mi).symm.trans (d.origin _ _ b a)
  rw [same_owned hj] at b
  exact h.owner a b

include d in
theorem valid (h : Valid u) (keys : u.keys.Nodup) : Valid (apply p.unit) := by
  refine ⟨?_,d.distinct h keys,?_⟩
  · intro i mi
    obtain ⟨_,path⟩ := reachable_path ((retain_iff _ _).mp (List.mem_filter.mp mi).2)
    exact ⟨_,prune_path.mpr path⟩
  intro i b hb
  simp only [apply,prune,retain_iff] at hb
  split at hb
  · rename_i live
    obtain ⟨old,found,rfl⟩ := Option.map_eq_some_iff.mp hb
    have sub : ∀ r, available u i old.params r → available (apply p.unit) i old.params r :=
      fun _ m => m.imp_right fun old => d.prior_at h old live
    by_cases eq : i = p.pc
    · subst i
      simp only [block, ↓reduceIte]
      exact (d.uses old found).extend sub
    · simp only [block,eq,↓reduceIte]
      exact (h.uses _ _ found).extend sub
  · contradiction

#print axioms old
#print axioms prior_at
#print axioms distinct
#print axioms valid
end Layout
end Optimizer.Sir.Execution.Point.Region

namespace Optimizer.Sir.Execution.Diamond.Site
open Point SSA
variable {u : FiniteUnit} {four : Bool} (p : Site u four) {i j : Nat}

def inner (i : Nat) := i ≠ p.join ∧ ∃ f, (p.edge f).target = i

def hide (i : Nat) :=
  (i != p.join && (i == (p.edge true).target || i == (p.edge false).target)) ||
  (p.merge && i == p.join)

theorem hide_iff : p.hide i ↔ p.inner i ∨ (p.merge ∧ i = p.join) := by
  simp only [hide,inner,Bool.or_eq_true,Bool.and_eq_true,bne_iff_ne,beq_iff_eq,
    Bool.exists_bool]
  grind

/-- The edge counts need only rule out other predecessors. Overcounting
    can leave a join unmerged without changing its behavior. -/
structure Exclusive : Prop where
  head : p.pc ≠ p.join
  entry : u.code.entry ≠ p.join
  distinct : (p.edge true).target ≠ (p.edge false).target
  away : ∀ f, (p.edge f).target ≠ p.pc ∧ (p.edge f).target ≠ u.code.entry
  incoming : ∀ i j, p.inner j → j ∈ edges u i → i = p.pc
  joinOnly : p.merge → ∀ i, p.join ∈ edges u i → i = p.pc ∨ p.inner i

theorem via (f : Bool) (ne : (p.edge f).target ≠ p.join) :
    u.code.blocks (p.edge f).target = some
      ⟨[], p.plan.arm f, .jump ⟨p.join,p.inputs f⟩⟩ := by
  have indirect : ∀ {e xs args}, Arm u p.join e xs args → e.target ≠ p.join →
      u.code.blocks e.target = some ⟨[],xs,.jump ⟨p.join,args⟩⟩ := by
    rintro _ _ _ h m
    cases h with
    | direct => exact (m rfl).elim
    | via _ hit => exact hit
  exact indirect (p.arms f) ne

theorem straight (f : Bool) (eq : (p.edge f).target = p.join) : p.plan.arm f = [] := by
  have direct : ∀ {e xs args}, Arm u p.join e xs args → e.target = p.join → xs = [] := by
    rintro _ _ _ h m
    cases h with
    | direct => rfl
    | via ne _ => exact (ne m).elim
  exact direct (p.arms f) eq

theorem route : Through u p.hide p.pc p.join := by
  have e := edge_in p.found (p.successor true)
  by_cases eq : (p.edge true).target = p.join
  · rw [eq] at e; exact .last e
  · exact .step e (p.hide_iff.mpr (.inl ⟨eq,true,rfl⟩))
      (.last (edge_in (p.via true eq) (e := ⟨p.join,p.inputs true⟩) List.mem_cons_self))

theorem through_end (path : Through u p.hide i p.join) (merge : p.merge) (e : j ∈ edges u p.join) :
    Through u p.hide i j := by
  generalize eq : p.join = q at path
  induction path with
  | last edge =>
    rw [← eq] at edge
    exact .step edge (p.hide_iff.mpr (.inr ⟨merge,rfl⟩)) (.last e)
  | step edge hit _ ih => exact .step edge hit (ih eq)

namespace Exclusive
variable {p} (h : p.Exclusive)

def region : Region p.edit where
  hide := p.hide
  here := by
    intro hit
    rcases p.hide_iff.mp hit with ⟨_,f,eq⟩ | ⟨_,eq⟩
    · exact (h.away f).1 eq
    · exact h.head eq
  entry := by
    intro hit
    rcases p.hide_iff.mp hit with ⟨_,f,eq⟩ | ⟨_,eq⟩
    · exact (h.away f).2 eq
    · exact h.entry eq
  inside := by
    intro x y e hit
    rcases p.hide_iff.mp hit with inner | ⟨merge,rfl⟩
    · exact .inl (h.incoming _ _ inner e)
    · exact (h.joinOnly merge _ e).imp_right fun m => p.hide_iff.mpr (.inl m)
  exits := by
    intro j hit
    change j ∈ edges p.edit.unit p.pc at hit
    have dest : j ∈ (successors p.term).map Edge.target := by
      simpa [edges,unit,change,block,edit,p.found] using hit
    unfold term at dest
    split at dest
    · rename_i merge
      have edge : j ∈ edges u p.join := by simpa [edges,p.joined] using dest
      refine ⟨?_, p.through_end p.route merge edge⟩
      intro gone
      rcases p.hide_iff.mp gone with inner | ⟨_,rfl⟩
      · exact h.head (h.incoming _ _ inner edge).symm
      · rcases h.joinOnly merge _ edge with eq | bad
        · exact h.head eq.symm
        · exact bad.1 rfl
    · rename_i keep
      simp only [successors,List.map_singleton,List.mem_singleton] at dest
      subst j
      exact ⟨fun eq => (p.hide_iff.mp eq).elim (fun x => x.1 rfl) (fun x => keep x.1),p.route⟩

#print axioms region
end Exclusive
#print axioms via
#print axioms route
end Optimizer.Sir.Execution.Diamond.Site
