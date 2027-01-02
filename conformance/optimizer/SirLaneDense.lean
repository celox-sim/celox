import SirLaneFacts

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

/-- A lane boundary carries no SSA registers. Preserve exactly the
    memory part of the bit relation, plus a reachable flag assignment. -/
structure Snapshot (p : Range) (f : Facts) (m n : Memory) : Prop where
  outside : ∀ r j, ¬p.privateCell r j → m r j = n r j
  old : ∀ i, p.inside i → f i ≠ .pending → m p.dst i = n p.dst i
  staged : ∀ i, p.inside i → f i ≠ .uninitialized → m p.src i = n p.dst i

variable (g : Pair) (p : Range)

abbrev Decode := {w : Nat → Nat} → List (Instruction w) → List (Instruction w)

def decoded (f : Decode) (b : Block w) := {b with instructions := f b.instructions}

/-- Separate the two initial conditions for WORKING and sparse storage.
    Both simulations consume the same per-block and per-edge results. -/
structure Flow where
  decode : Decode
  erase : ∀ {w} (xs : List (Instruction w)),
    RoundTrip.target (script p (decode xs)) = RoundTrip.target (script p xs)
  entry : WorldRel
  seen : Nat → Facts → Prop
  start : ∀ m n, entry m n → ∃ f, seen (g.id false g.evaluation.code.entry) f ∧ Snapshot p f m n
  safe : ∀ {phase pc b f}, (g.unit phase).code.blocks pc = some b →
    seen (g.id phase pc) f → Checked g p phase pc (decoded decode b) f
  follow : ∀ {phase pc b f}, (g.unit phase).code.blocks pc = some b →
    seen (g.id phase pc) f → ∀ {dst}, dst ∈ g.next phase pc → seen dst (afterBlock p f (decoded decode b))

def cut (seen : Nat → Facts → Prop) (m n : Memory) :=
  ∃ f, seen (g.id true g.application.code.entry) f ∧ Snapshot p f m n

def pending := cut g p (reached g p)

abbrev visible := Visibility.Same p.publicCell

def affected (obj : Nat) := obj = g.layout.object p.src

theorem local_cut (seen : Nat → Facts → Prop) (same : g.layout.object p.dst = g.layout.object p.src) :
    Sequence.Local g.layout (affected g p) (cut g p seen) := by
  have contains (r j) (hit : p.privateCell r j) :
      Access.inside g.layout (affected g p) r j := by
    rcases hit.1 with eq|eq
    · subst r; rfl
    · subst r; exact same
  constructor
  · rintro m n ⟨f,_,atCut⟩ r j free
    exact atCut.outside r j fun hit => free (contains r j hit)
  · rintro x y ⟨f,seen,atCut⟩ m n ⟨sync,left,right⟩
    refine ⟨f,seen,?_,?_,?_⟩
    · intro r j free
      by_cases h : affected g p (g.layout.object r)
      · exact (left _ _ h).trans ((atCut.outside _ _ free).trans (right _ _ h).symm)
      · exact sync r j h
    · intro j hit old
      exact (left _ _ same).trans ((atCut.old j hit old).trans (right _ _ same).symm)
    · intro j hit defined
      exact (left _ _ rfl).trans ((atCut.staged j hit defined).trans (right _ _ same).symm)

theorem local_pending (same : g.layout.object p.dst = g.layout.object p.src) :
    Sequence.Local g.layout (affected g p) (pending g p) := local_cut g p _ same

variable (flow : Flow g p)

def incoming (phase : Bool) : WorldRel := if phase then cut g p flow.seen else flow.entry
def outgoing (phase : Bool) : WorldRel := if phase then visible p else cut g p flow.seen

def rel (phase : Bool) (pc : Nat) (s : Frame (g.unit phase).code.width)
    (pc' : Nat) (t : Frame (g.unit phase).code.width) :=
  pc = pc' ∧ ∃ b f, (g.unit phase).code.blocks pc = some b ∧
    flow.seen (g.id phase pc) f ∧ Agree p f s t

theorem start (phase : Bool) (m n : Memory) (h : incoming g p flow phase m n) (seed : Seed) :
    let u := (g.unit phase).code
    rel g p flow phase u.entry (preload u.width m seed) u.entry (preload u.width n seed) := by
  obtain ⟨b,hit⟩ := (g.unit phase).entry_block
  have ready : ∃ f, flow.seen (g.id phase (g.unit phase).code.entry) f ∧ Snapshot p f m n := by
    cases phase with
    | false => exact flow.start m n h
    | true => exact h
  obtain ⟨f,seen,state⟩ := ready
  exact ⟨rfl,b,f,hit,seen,⟨rfl,state.outside⟩,state.old,state.staged⟩
#print axioms local_cut
#print axioms local_pending
#print axioms start
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (g : Pair) (p : Range) (flow : Flow g p) {phase : Bool}
variable {b : Block (g.unit phase).code.width} {f : Facts}
variable {s t : Frame (g.unit phase).code.width}

theorem exit (hit : (g.unit phase).code.blocks pc = some b)
    (seen : flow.seen (g.id phase pc) f) (check : Checked g p phase pc (decoded flow.decode b) f)
    (same : Agree p (afterBlock p f (decoded flow.decode b)) s t)
    {status : Status} (stop : choose b.term s = .inr status) :
    Sequence.leaving (visible p) (outgoing g p flow phase) status s.world t.world := by
  cases term : b.term <;> rw [term] at stop <;> cases stop
  · cases phase with
    | false =>
      have edge : g.id true g.application.code.entry ∈ g.next false pc := by
        rw [g.resume hit term]
        exact List.mem_cons_self
      exact (show cut g p flow.seen s.world t.world from
        ⟨_,flow.follow hit seen edge,same.outside.memory,same.old,same.staged⟩)
    | true => exact (same.finish (check.done (g.done hit term))).world
  · exact (same.finish (check.done (g.failure hit term))).world

theorem finish_link (hit : (g.unit phase).code.blocks pc = some b)
    (seen : flow.seen (g.id phase pc) f) (check : Checked g p phase pc (decoded flow.decode b) f)
    (same : Agree p (afterBlock p f (decoded flow.decode b)) s t) :
    Sequence.Next (visible p) (outgoing g p flow phase) (rel g p flow phase)
      (finish (Visibility.rewrite (g.unit phase).code (fun _ => flow.decode)) b.term s)
      (finish (RoundTrip.rewrite p (g.unit phase)).code b.term t) := by
  have eq : choose b.term t = choose b.term s := by
    generalize b.term = k
    cases k <;> simp only [choose,same.outside.regs]
  simp only [finish,eq,RoundTrip.rewrite,Visibility.apply,Visibility.rewrite]
  cases selected : choose b.term s with
  | inr status => exact .exit status (exit g p flow hit seen check same selected)
  | inl e =>
    obtain ⟨dst,hb,fit⟩ := FiniteUnit.target_block hit (choose_mem selected)
    obtain ⟨x,y,left,right,next⟩ := RoundTrip.transfer_eq fit same same
    simp only [hb,Option.map_some,Option.bind_some,left,right]
    exact .go ⟨rfl,dst,_,hb,flow.follow hit seen (g.chosen hit selected),next⟩
#print axioms exit
#print axioms finish_link
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (g : Pair) (p : Range)

def source (f : Decode) (four : Bool) (phase : Bool) :=
  lower four (Visibility.rewrite (g.unit phase).code fun _ => f)

def target (four : Bool) (phase : Bool) := lower four (RoundTrip.rewrite p (g.unit phase)).code

theorem step (flow : Flow g p) (phase : Bool) :
    Sequence.Piece (visible p) (incoming g p flow phase) (outgoing g p flow phase)
      (source g flow.decode four phase) (target g p four phase) := by
  refine ⟨rel g p flow phase,?_,start g p flow phase,?_⟩
  · simp [source,target,lower,signature,RoundTrip.rewrite,Visibility.apply,Visibility.rewrite,
      Option.map_map,Function.comp_def]
  rintro pc s _ t ⟨rfl,b,f,hit,seen,same⟩
  have okBlock := flow.safe hit seen
  have action := RoundTrip.block four (g.unit phase).code.signed (script p (flow.decode b.instructions)) same
    okBlock.legal okBlock.ready
  rw [source_script,flow.erase] at action
  obtain ⟨events,left,right,agree⟩ := action
  simp only [source,target,lower,RoundTrip.rewrite,Visibility.apply,Visibility.rewrite,
    hit,Option.map_some,left,right]
  exact ⟨events,finish_link g p flow hit seen okBlock agree⟩

def dense (ok : accepts g p) : Flow g p where
  decode := fun xs => xs
  erase _ := rfl
  entry := visible p
  seen := reached g p
  start _ _ h := ⟨_,initial g p,
    fun a i outside => h a i (fun hit => outside ⟨.inl hit.1,hit.2⟩),
    fun _ _ _ => h _ _ (fun eq => p.distinct eq.1.symm),
    fun _ _ missing => False.elim (missing rfl)⟩
  safe hit seen := checked ok hit seen
  follow hit seen := fun {_} edge => follow g hit seen edge

theorem unmodified (four : Bool) (phase : Bool) :
    source g (fun xs => xs) four phase = lower four (g.unit phase).code := by
  let u := (g.unit phase).code
  have eq : (Visibility.rewrite u fun _ xs => xs) = u := by
    suffices (Visibility.rewrite u fun _ xs => xs).blocks = u.blocks from
      congrArg (fun blocks => {u with blocks}) this
    funext pc
    simp [Visibility.rewrite]
  exact congrArg (lower four) eq

theorem evaluate (ok : accepts g p) :
    Sequence.Piece (visible p) (visible p) (pending g p)
      (lower four g.evaluation.code) (lower four (RoundTrip.rewrite p g.evaluation).code) := by
  have h := unmodified g four false
  change source g (dense g p ok).decode four false = _ at h
  rw [show (g.unit false).code = g.evaluation.code from rfl] at h
  rw [← h]
  exact step g p (dense g p ok) false

theorem apply (ok : accepts g p) :
    Sequence.Piece (visible p) (pending g p) (visible p)
      (lower four g.application.code) (lower four (RoundTrip.rewrite p g.application).code) := by
  have h := unmodified g four true
  change source g (dense g p ok).decode four true = _ at h
  rw [show (g.unit true).code = g.application.code from rfl] at h
  rw [← h]
  exact step g p (dense g p ok) true
#print axioms step
#print axioms unmodified
#print axioms evaluate
#print axioms apply
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : Rewrite.Layout) (p : Range)

/-- Decode one absolute object. All other objects keep their regions. -/
def select (obj : Nat) := decide (obj = l.object p.src)

structure Regions : Prop where
  working : l.working p.src
  stable : l.stable p.dst
  same : l.object p.dst = l.object p.src

structure Locations : Prop where
  staged : EventGraph.staged l.toGraph p.src
  stable : l.stable p.dst
  same : l.object p.dst = l.object p.src

theorem locations (ok : Regions l p) : Locations l p :=
  ⟨by simp [EventGraph.staged,ok.working],ok.stable,ok.same⟩

theorem redirects (ok : Locations l p) :
    Rewrite.address l (select l p) p.src = p.dst ∧
    Rewrite.address l (select l p) p.dst = p.dst ∧
    Rewrite.keep l (select l p) p.dst p.src = false ∧
    Rewrite.keep l (select l p) p.src p.dst = false := by
  have yes : select l p (l.object p.src) := by simp [select]
  have staged := ok.staged
  have first := Rewrite.stable l (select l p) p.src
    ((Rewrite.chosen_iff ..).mpr ⟨staged,yes⟩)
  have other : Rewrite.address l (select l p) p.dst = p.dst := by
    unfold Rewrite.address
    split
    · exact l.already p.dst ok.stable
    · rfl
  refine ⟨first.trans ((congrArg l.canonical ok.same.symm).trans (l.already p.dst ok.stable)),
    other,(Rewrite.omitted ..).mpr ⟨ok.same.symm ▸ yes,ok.same,.inr staged⟩,
    (Rewrite.omitted ..).mpr ⟨yes,ok.same.symm,.inl staged⟩⟩

/-- The other operations of the bit analysis must not hide another
    access to staged storage on the same object. Check every instruction,
    including instructions in unreachable blocks. -/
def aligned : Action p w → Bool
  | .other ins => !(Access.direct ins).any (Rewrite.chosen l (select l p))
  | _ => true

theorem retained (ins : Instruction w)
    (clear : aligned l p (.other ins)) :
    Rewrite.instruction l (select l p) ins = some ins := by
  have off : ∀ x ∈ Access.direct ins, Rewrite.chosen l (select l p) x = false := by
    simpa [aligned] using clear
  have same x (hit : x ∈ Access.direct ins) : Rewrite.address l (select l p) x = x := by
    simp [Rewrite.address,off _ hit]
  cases ins with
  | commit a b =>
    have left := off a List.mem_cons_self
    have right := off b (List.mem_cons_of_mem _ List.mem_cons_self)
    simp [Rewrite.instruction,Rewrite.keep,Projected.Lanes.Edit.retain,left,right]
  | load | store | observedStore =>
    rw [Rewrite.instruction,same _ List.mem_cons_self]
    rfl
  | _ => rfl

theorem edit (ok : Locations l p) (a : Action p w) (accept : aligned l p a) :
    (Rewrite.instruction l (select l p) a.source).toList = a.target := by
  obtain ⟨src,dst,seed,publish⟩ := redirects l p ok
  cases a with
  | seed => rw [Action.source,Rewrite.instruction,seed]; rfl
  | publish => rw [Action.source,Rewrite.instruction,publish]; rfl
  | write | staged => rw [Action.source,Rewrite.instruction,src]; rfl
  | old => rw [Action.source,Rewrite.instruction,dst]; rfl
  | other ins => rw [Action.source,retained l p ins accept]; rfl
#print axioms locations
#print axioms redirects
#print axioms retained
#print axioms edit
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : Rewrite.Layout) (p : Range)

def compatible (u : FiniteUnit) := (script p (Access.code u)).all (aligned l p)

theorem block_eq (ok : Locations l p) (as' : List (Action p w)) (all : as'.all (aligned l p)) :
    (RoundTrip.source as').filterMap (Rewrite.instruction l (select l p)) =
      RoundTrip.target as' := by
  induction as' with
  | nil => rfl
  | cons a more ih =>
    obtain ⟨one,rest⟩ := Bool.and_eq_true_iff.mp all
    have rule := edit l p ok a one
    simp only [RoundTrip.source,RoundTrip.target] at ih ⊢
    rw [List.map_cons,List.filterMap_cons,List.flatMap_cons,← rule,ih rest]
    cases Rewrite.instruction l (select l p) a.source <;> rfl

theorem rewrite_eq (ok : Locations l p) (u : FiniteUnit) (all : compatible l p u) :
    Rewrite.unit l (select l p) u = RoundTrip.rewrite p u := by
  have perBlock (pc) (b : Block u.code.width) (hb : u.code.blocks pc = some b) :
      b.instructions.filterMap (Rewrite.instruction l (select l p)) =
        RoundTrip.target (script p b.instructions) := by
    have sub : script p b.instructions ⊆ script p (Access.code u) :=
      List.map_subset _ (fun _ h => Access.contains hb h)
    simpa only [source_script] using block_eq l p ok (script p b.instructions)
      (List.all_eq_true.mpr fun _ h => List.all_eq_true.mp all _ (sub h))
  have same : (Rewrite.unit l (select l p) u).code = (RoundTrip.rewrite p u).code := by
    suffices (Rewrite.unit l (select l p) u).code.blocks = (RoundTrip.rewrite p u).code.blocks by
      exact congrArg (fun blocks => {u.code with blocks}) this
    funext pc
    simp only [Rewrite.unit,RoundTrip.rewrite,Visibility.apply,Visibility.rewrite]
    cases hit : u.code.blocks pc with
    | none => rfl
    | some b => simp [perBlock pc b hit]
  have ext (a b : FiniteUnit) (v : a.code = b.code) (h : a.keys = b.keys) : a = b := by
    cases a; cases b
    cases v; cases h
    rfl
  exact ext _ _ same rfl

theorem unit_eq (ok : Regions l p) (u : FiniteUnit) (all : compatible l p u) :
    Rewrite.unit l (select l p) u = RoundTrip.rewrite p u :=
  rewrite_eq l p (locations l p ok) u all

theorem preserves (ok : Regions l p) (u : FiniteUnit) (all : compatible l p u)
    (valid : SSA.Valid u) : SSA.Valid (Rewrite.unit l (select l p) u) := by
  rw [unit_eq l p ok u all]
  exact RoundTrip.valid valid p
#print axioms block_eq
#print axioms rewrite_eq
#print axioms unit_eq
#print axioms preserves
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : Rewrite.Layout) (f : Access.Effects) (k : Kernel Annotated)
variable (p : Range) (ev ap : Lane Annotated)

def endpoints : Pair := ⟨l.toGraph,ev.unit.unit,ap.unit.unit⟩

def check :=
  compatible l p ev.unit.unit && compatible l p ap.unit.unit && accepts (endpoints l ev ap) p

/-- Split the accepted merged proof at the real lane boundary. The
    evaluation and application can have unrelated register widths. -/
theorem pair (regions : Regions l p)
    (pick : Access.Chosen l.toGraph f k i (fun o => select l p o))
    (summaries : ∀ a ∈ between k i, Access.Sound f a.unit)
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (accepted : check l p ev ap)
    (before : ∀ a ∈ k.evaluations.take i, RelatedOn (visible p)
      (Sequence.executeLane four a) (Sequence.executeLane four a))
    (later : ∀ a ∈ k.applications.drop (i+1), RelatedOn (visible p)
      (Sequence.executeLane four a) (Sequence.executeLane four a)) :
    Sequence.Chain (visible p) (visible p) (visible p) (Sequence.all four k)
      (Sequence.all four (Rewrite.pair l (select l p) k i)) := by
  simp only [check,Bool.and_eq_true] at accepted
  obtain ⟨⟨left,right⟩,ok⟩ := accepted
  have selected : (fun o => select l p o = true) = affected (endpoints l ev ap) p := by
    funext o
    exact propext (decide_eq_true_eq ..).to_iff
  have localState := local_pending (endpoints l ev ap) p regions.same
  rw [← selected] at localState
  refine Sequence.pair l f k i (select l p) pick summaries localState x y ?_ ?_ before later
  · simp only [Sequence.executeLane,run,Rewrite.lane,unit_eq l p regions _ left]
    exact evaluate (endpoints l ev ap) p ok
  · simp only [Sequence.executeLane,run,Rewrite.lane,unit_eq l p regions _ right]
    exact apply (endpoints l ev ap) p ok
#print axioms pair
end Optimizer.Sir.Execution.Parallel.Dense
