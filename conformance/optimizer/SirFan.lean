import SirContraction

/- Several recovery passes replace a value computation by a dispatch
   whose outgoing edges supply the parameters of a new join. Only the
   selected block executes. The suffix can contain arbitrary effects. -/
namespace Optimizer.Sir.Execution

structure Fan (u : FiniteUnit) where
  pc : Nat
  params : List Nat
  pre : Code u.code.width
  expression : Code u.code.width
  tail : Code u.code.width
  term : Terminator
  found : u.code.blocks pc = some ⟨params,pre ++ (expression ++ tail),term⟩
  decision : Code u.code.width
  route : Terminator
  merge : Nat
  fresh : ∀ i ∈ u.keys, i < merge
  later : ∀ e ∈ successors route, merge < e.target ∧ e.args = []
  outputs : List Nat
  args : Nat → List Nat
  fit : ∀ e ∈ successors route, outputs.map u.code.width = (args e.target).map u.code.width

namespace Fan
variable {u : FiniteUnit} (p : Fan u) {i : Nat} {b : Block u.code.width} {e : Edge}

def head : Block u.code.width := ⟨p.params,p.pre ++ p.decision,p.route⟩

def last : Block u.code.width := ⟨p.outputs,p.tail,p.term⟩

def arm (i : Nat) : Block u.code.width := ⟨[],[],.jump ⟨p.merge,p.args i⟩⟩

def targets := (successors p.route).map Edge.target

def existing (i : Nat) (b : Block u.code.width) := if i = p.pc then p.head else b

def change : ExecutionUnit :=
  {u.code with blocks := fun i =>
    if i = p.merge then some p.last
    else if i ∈ p.targets then some (p.arm i)
    else (u.code.blocks i).map (p.existing i)}

theorem later_target (h : i ∈ p.targets) : p.merge < i := by
  obtain ⟨x,m,rfl⟩ := List.mem_map.mp h
  exact (p.later _ m).1

theorem old (h : u.code.blocks i = some b) :
    p.change.blocks i = some (p.existing i b) := by
  have lt := p.fresh _ (u.covers i b h)
  have absent : i ∉ p.targets := fun m => Nat.lt_asymm lt (p.later_target m)
  simp [change,absent,Nat.ne_of_lt lt,h]

theorem first : p.change.blocks p.pc = some p.head := by
  simp [p.old p.found,existing]

theorem final_block : p.change.blocks p.merge = some p.last := by simp [change]

theorem side (h : i ∈ p.targets) : p.change.blocks i = some (p.arm i) := by
  simp [change,Nat.ne_of_gt (p.later_target h),h]

theorem parameters (h : u.code.blocks i = some b) :
    (p.existing i b).params = b.params := by
  unfold existing
  split
  · next same => subst i; rw [p.found,Option.some.injEq] at h; subst b; rfl
  · rfl

theorem classify (h : p.change.blocks i = some b) :
    i = p.merge ∧ b = p.last ∨ i ∈ p.targets ∧ b = p.arm i ∨
    ∃ t, u.code.blocks i = some t ∧ b = p.existing i t := by
  simp only [change] at h
  split at h
  · exact .inl ⟨by assumption,(Option.some.inj h).symm⟩
  split at h
  · exact .inr (.inl ⟨by assumption,(Option.some.inj h).symm⟩)
  obtain ⟨t,ht,rfl⟩ := Option.map_eq_some_iff.mp h
  exact .inr (.inr ⟨_,ht,rfl⟩)

def accepts (e : Edge) :=
  ∃ b, p.change.blocks e.target = some b ∧ b.params.map u.code.width = e.args.map u.code.width

theorem unchanged_edge (h : u.code.blocks i = some b) (m : e ∈ successors b.term) :
    p.accepts e := by
  obtain ⟨t,ht,fit⟩ := FiniteUnit.target_block h m
  exact ⟨_,p.old ht,by rw [p.parameters ht]; exact fit⟩

theorem accepts_route (h : e ∈ successors p.route) : p.accepts e := by
  exact ⟨_,p.side (List.mem_map_of_mem h),by rw [(p.later _ h).2]; rfl⟩

def unit : FiniteUnit where
  code := p.change
  keys := p.merge :: (p.targets.eraseDups ++ u.keys)
  covers := by
    intro i b h
    rcases p.classify h with ⟨rfl,_⟩ | ⟨m,_⟩ | ⟨t,ht,_⟩
    · exact List.mem_cons_self
    · simp [m]
    · simp [u.covers _ _ ht]
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨_,h⟩ := u.entry_block
      exact ⟨_,p.old h⟩
    intro i b hb e he
    rcases p.classify hb with ⟨_,rfl⟩ | ⟨m,rfl⟩ | ⟨t,ht,rfl⟩
    · exact p.unchanged_edge p.found he
    · simp only [arm,successors,List.mem_singleton] at he
      obtain ⟨edge,atEdge,eq⟩ := List.mem_map.mp m
      subst i e
      exact ⟨_,p.final_block,p.fit _ atEdge⟩
    · unfold existing at he
      split at he
      · exact p.accepts_route he
      · exact p.unchanged_edge ht he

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
    simp only [ht,Option.bind_some,p.parameters ht]
    cases transfer s t.params e.args s <;> rfl

#print axioms old
#print axioms side
#print axioms first
#print axioms final_block
#print axioms unit
#print axioms finish_old
end Fan
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Fan
variable {u : FiniteUnit} (p : Fan u) {four : Bool} {i : Nat}
  {b : Block u.code.width} {s t : Frame u.code.width} {e : Edge}

/-- Local obligation for a route. Evaluating the old value computation
    must give precisely the frame after parallel parameter transfer.
    The two concrete route constructors prove this for every frame. -/
def Routes (four : Bool) :=
  ∀ s, ∃ t v e, body four u.code.signed p.decision s = ([],t,none) ∧
    choose p.route t = .inl e ∧ transfer t p.outputs (p.args e.target) t = some v ∧
    body four u.code.signed p.expression s = ([],v,none)

theorem unchanged (hb : u.code.blocks i = some b) (hi : i ≠ p.pc) (s : Frame u.code.width) :
    (lower four p.change).runBlock i s = (lower four u.code).runBlock i s := by
  have current : p.change.blocks i = some b := by simp [p.old hb,existing,hi]
  simp only [lower,current,hb,p.finish_old hb]
  rfl

theorem suffix (s : Frame u.code.width) :
    (lower four p.change).runBlock p.merge s = Point.eval u four p.tail p.term s := by
  have eq : ∀ s, finish p.change p.term s = finish u.code p.term s := p.finish_old p.found
  simp only [lower,p.final_block,last,Point.eval,eq]
  rfl

theorem enter (choice : choose p.route s = .inl e) :
    finish p.change p.route s = .go e.target s := by
  have m := choose_mem choice
  have side := p.side (List.mem_map_of_mem m)
  have noArgs := (p.later _ m).2
  unfold finish
  have pick : @choose p.change.width p.route s = .inl e := choice
  rw [pick]
  simp only [side,arm,noArgs]
  rfl

theorem send (choice : choose p.route s = .inl e)
    (args : transfer s p.outputs (p.args e.target) s = some t) :
    (lower four p.change).runBlock e.target s = ([],.go p.merge t) := by
  have side := p.side (List.mem_map_of_mem (choose_mem choice))
  simp only [lower,side,arm,body,finish,choose,p.final_block,last]
  simp only [change,Option.bind_some,args]

theorem region (h : p.Routes four) (s : Frame u.code.width) :
    RunBlocks (lower four p.change) p.pc s ((lower four u.code).runBlock p.pc s).1
      ((lower four u.code).runBlock p.pc s).2 := by
  rw [Point.runs p.found]
  obtain ⟨es,y,stop,pre⟩ := show ∃ es y stop,
      body four u.code.signed p.pre s = (es,y,stop) from ⟨_,_,_,rfl⟩
  have head : (lower four p.change).runBlock p.pc s =
      let (fs,v,status) := body four u.code.signed (p.pre ++ p.decision) s
      (fs,match status with
        | some code => .exit code v.world
        | none => finish p.change p.route v) := by
    simp only [lower,p.first,Fan.head]
    rfl
  cases stop with
  | some code =>
    apply RunBlocks.last
    simp only [head,Point.eval,body_append,pre]
    rfl
  | none =>
    obtain ⟨t,v,e,plan,choice,args,plain⟩ := h y
    have step : (lower four p.change).runBlock p.pc s = (es,.go e.target t) := by
      simp only [head,body_append,pre,plan,List.append_nil,p.enter choice]
      rfl
    have last := p.suffix (four := four) v
    have path := RunBlocks.cons step (.cons (p.send choice args)
      (.last (Prod.ext (congrArg Prod.fst last) (congrArg Prod.snd last))))
    simp only [Point.eval,body_append,pre,plain,List.nil_append] at path ⊢
    exact path

#print axioms unchanged
#print axioms suffix
#print axioms enter
#print axioms send
#print axioms region
end Optimizer.Sir.Execution.Fan

namespace Optimizer.Sir.Execution

namespace Fan
variable {u : FiniteUnit} (p : Fan u) {four : Bool}

private def faithful (u : FiniteUnit) (i : Nat) (s : Frame u.code.width)
    (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ s = t ∧ ∃ b, u.code.blocks j = some b

private theorem returns {i b} (hb : u.code.blocks i = some b)
    (s : Frame u.code.width) (four : Bool) :
    ControlRel (faithful u) ((lower four u.code).runBlock i s).2
      ((lower four u.code).runBlock i s).2 := by
  rw [Point.runs hb]
  simp only [Point.eval]
  cases (body four u.code.signed b.instructions s).2.2 with
  | some => exact .exit _ rfl
  | none =>
    simp only [finish]
    cases h : choose b.term (body four u.code.signed b.instructions s).2.1 with
    | inr => exact .exit _ rfl
    | inl e =>
      obtain ⟨dst,existsDst,_⟩ := FiniteUnit.target_block hb (choose_mem h)
      simp only [existsDst,Option.bind_some]
      cases transfer _ dst.params e.args _
      · exact .exit _ rfl
      · exact .go ⟨rfl,rfl,dst,existsDst⟩

theorem packed (h : p.Routes four) :
    Packed (lower four p.unit.code) (lower four u.code) := by
  obtain ⟨entry,start⟩ := u.entry_block
  refine ⟨faithful u, ?_, fun _ _ => ⟨rfl,rfl,entry,start⟩,?_⟩
  · change signature p.change = signature u.code
    have first : p.change.entry = u.code.entry := rfl
    simp [signature,first,p.old start,start]
    exact p.parameters start
  rintro i s _ _ ⟨rfl,rfl,b,hb⟩
  refine ⟨_,?_,returns hb s four⟩
  by_cases hi : i = p.pc
  · subst i; exact p.region h _
  · exact .last (p.unchanged hb hi s)

#print axioms packed
end Fan

namespace Expansion
open Process
variable {four : Bool} {α : Type}

structure Edit (four : Bool) (u : Checked) where
  result : Checked
  proof : Packed (lower four result.val.code) (lower four u.val.code)

def keep (u : Checked) : Edit four u :=
  ⟨u,(Related.refl _).packed⟩

def commit {u : FiniteUnit} (p : Fan u) (legal : SSA.Valid u) (sound : p.Routes four) :
    Edit four ⟨u,legal⟩ :=
  if ok : SSA.check p.unit then ⟨⟨p.unit,SSA.check_iff.mp ok⟩,p.packed sound⟩
  else keep _

abbrev Action (α : Type) (four : Bool) := α → ∀ u : Checked, Edit four u

def run (p : Family α) (f : Action α four) : Family α :=
  fun a => (f a (p a)).result

theorem signature_eq (p : Family α) (f : Action α four) (a : α) :
    signature (p a).val.code = signature (run p f a).val.code := by
  obtain ⟨_,h⟩ := (f a (p a)).proof
  exact h.params.symm

theorem all_inputs {V : Type} (p : Family α) (f : Action α four) (r : Roots α)
    (view : Memory → V) :
    Equivalent four view (program r p) (program r (run p f)) := by
  intro m inputs
  symm
  exact equivalent_aligned (R := Eq) r _ _ four
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    (fun a => (f a (p a)).proof.aligned) m inputs

#print axioms commit
#print axioms signature_eq
#print axioms all_inputs
end Expansion
end Optimizer.Sir.Execution
