import SirJoinPredicate
import SirScatterBlocks
import SirSelection

namespace Optimizer.Sir.Execution.Scatter.Replace
open SSA Dce Recognize ControlFlow
open Projected.Scatter.Apply
variable {u : FiniteUnit} {l : Typed.Layout u false} {s t : Frame u.code.width}
  {pc i limit : Nat} {b : Block u.code.width} {p : Plan} {tables : Tables}

open Projected.Scatter.Plan

theorem at_store (hit : recover limit pc i l tables b.instructions = some p) :
    sinks limit tables.shape tables.uses b.instructions i = some p.stores := by
  unfold recover at hit
  obtain ⟨g,group,rest⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨⟨block,index⟩,_,check⟩ := Option.bind_eq_some_iff.mp rest
  simp only at check
  split at check <;> try contradiction
  obtain ⟨e,_,out⟩ := Option.bind_eq_some_iff.mp check
  cases e <;> try contradiction
  case concat =>
    obtain ⟨q,_,res⟩ := Option.bind_eq_some_iff.mp out
    split at res <;> try contradiction
    obtain ⟨r,_,eq⟩ := Option.bind_eq_some_iff.mp res
    injection eq with h; subst p
    exact group

theorem required_store {w : Nat → Nat} {row : Instruction w} {q : Sink}
    (first : store? row = some q) (positive : q.width ≠ 0) :
    q.packed ∈ required row := by
  cases row <;> simp [store?] at first
  · subst q
    rename_i n src _
    cases n
    · exact False.elim (positive rfl)
    · exact List.mem_cons_self
  · subst q
    rename_i n src _ _ _
    cases n
    · exact False.elim (positive rfl)
    · exact List.mem_cons_self

theorem read_packed (valid : Valid u) (found : u.code.blocks pc = some b)
    (hit : recover limit pc i l tables b.instructions = some p) :
    after (available u pc b.params) (b.instructions.take i) p.stores.region.packed := by
  have sites := at_store hit
  unfold sinks at sites
  obtain ⟨row,atSite,tail⟩ := Option.bind_eq_some_iff.mp sites
  obtain ⟨q,first,test⟩ := Option.bind_eq_some_iff.mp tail
  split at test <;> try contradiction
  next silent =>
    dsimp only at test
    split at test <;> try contradiction
    obtain ⟨ts,_,placed⟩ := Option.bind_eq_some_iff.mp test
    have key := congrArg (Option.map (fun w : Writes => w.region.packed)) placed
    change some q.packed = some p.stores.region.packed at key
    rw [← Option.some.inj key]
    simp [notify,capture,empty] at silent
    have scope := valid.scope found
    have split := List.take_append_drop i b.instructions
    obtain ⟨lt,eq⟩ := List.getElem?_eq_some_iff.mp atSite
    rw [List.drop_eq_getElem_cons lt,eq] at split
    rw [← split] at scope
    exact scope.parts.2.uses.1 _ (required_store first silent.2)
#print axioms at_store
#print axioms required_store
#print axioms read_packed
end Optimizer.Sir.Execution.Scatter.Replace

namespace Optimizer.Sir.Execution.Scatter.Replace
open SSA Dce Recognize ControlFlow
open Projected.Scatter.Apply
variable {u : FiniteUnit} {l : Typed.Layout u false} {s t : Frame u.code.width}
  {pc i limit : Nat} {b : Block u.code.width} {p : Plan} {tables : Tables}

/-- One application after candidate selection. Benefits, tie breaking
    and dead-instruction estimates cannot affect the proof. The old
    definitions are left in the unit until a separate DCE sweep. -/
structure Edit (u : FiniteUnit) where
  layout : Typed.Layout u false
  tables : Tables
  cert : Plane.Certificate u false
  planes : mark tables.facts = cert.mark
  pc : Nat
  index : Nat
  limit : Nat
  top : Nat
  original : Block u.code.width
  plan : Plan
  found : u.code.blocks pc = some original
  matched : recover limit pc index layout tables original.instructions = some plan
  bounded : limit < 2^64
  maximum : ∀ j ∈ u.keys, j ≤ top
  space : conditional plan u.code.width = true → room top plan.partition.peeled.length

namespace Edit
variable (e : Edit u)

def pre := e.original.instructions.take e.index

def stores := (e.original.instructions.drop e.index).take e.plan.stores.targets.length

def post := e.original.instructions.drop (endOf e.index e.plan.stores.targets.length)

theorem split : e.original.instructions = e.pre ++ (e.stores ++ e.post) := by
  unfold pre stores post endOf
  rw [← List.drop_drop,List.take_append_drop,List.take_append_drop]

def finishHere := Point.eval u false e.post e.original.term

def chain : Chain u.code.width := make e.plan e.top e.finishHere

def head (s : Frame u.code.width) : Output u.code.width :=
  let (es,t,status) := body false u.code.signed e.pre s
  match status with
  | some err => (es,.exit err t.world)
  | none =>
    let first := base e.plan t
    if conditional e.plan u.code.width then
      (es,.go (e.chain.start (Index.enabled (guard e.plan t))) first)
    else
      let out := e.finishHere (e.chain.update first)
      (es ++ out.1,out.2)

/-- Original targets still use their original parameter transfer, as
    only the instructions and terminator at the site are replaced.
    New targets have no parameters. -/
def compiled : Executable where
  width := u.code.width
  entry := u.code.entry
  params := signature u.code
  runBlock j s :=
    if j = e.pc then e.head s
    else if j ≤ e.top then (lower false u.code).runBlock j s
    else if conditional e.plan u.code.width then e.chain.run (decode e.top j) s
    else ([],.exit .invalid s.world)

theorem installed (branch : conditional e.plan u.code.width = true) :
    Chain.Installed e.compiled e.chain := by
  intro label _ state
  have seen := e.maximum _ (u.covers _ _ e.found)
  have new := fresh e.top label
  change e.compiled.runBlock (number e.top label) state = _
  simp only [compiled,if_neg (show number e.top label ≠ e.pc by omega),
    if_neg (Nat.not_le.mpr new),branch,↓reduceIte,identifies]

theorem outside (h : u.code.blocks pc = some b) (other : pc ≠ e.pc) (s : Frame u.code.width) :
    e.compiled.runBlock pc s = (lower false u.code).runBlock pc s := by
  simp [compiled,other,e.maximum _ (u.covers _ _ h)]

theorem at_prefix (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u false e.pc s)
    (done : (body false u.code.signed e.pre s).2.2 = none) :
    let t := (body false u.code.signed e.pre s).2.1
    body false u.code.signed e.stores t = ([],{t with world := e.plan.effect t},none) := by
  have pre : e.pre <+: e.original.instructions := ⟨_,e.split.symm⟩
  have snapshot := e.layout.snapshot e.cert h read visit e.found pre done
  exact Recognize.all_inputs snapshot.facts (by rw [e.planes]; exact snapshot.planes)
    (read_packed h e.found e.matched) e.bounded e.matched

end Edit
open Edit
#print axioms split
#print axioms installed
#print axioms outside
#print axioms at_prefix
end Optimizer.Sir.Execution.Scatter.Replace

namespace Optimizer.Sir.Execution.Scatter.Replace
open SSA Dce Recognize ControlFlow
open Projected.Scatter.Apply
variable {u : FiniteUnit} {l : Typed.Layout u false} {s t : Frame u.code.width}
  {pc i limit : Nat} {b : Block u.code.width} {p : Plan} {tables : Tables}

namespace Edit
variable (e : Edit u)

theorem region (h : Valid u) (read : Copies.Explicit u) (visit : Entered u false e.pc s) :
    Chain.Runs e.compiled e.pc s ((lower false u.code).runBlock e.pc s) := by
  rw [Point.runs e.found,e.split]
  obtain ⟨es,y,stop,pre⟩ : ∃ es y stop,
      body false u.code.signed e.pre s = (es,y,stop) := ⟨_,_,_,rfl⟩
  have step : e.compiled.runBlock e.pc s = e.head s := by simp [compiled]
  cases stop with
  | some err =>
    apply RunBlocks.last
    simp only [step,head,Point.eval,body_append,pre]
    rfl
  | none =>
    have store := e.at_prefix h read visit (by simp only [pre])
    simp only [pre] at store
    let result := {y with world := e.plan.effect y}
    have original :
        Point.eval u false (e.pre ++ (e.stores ++ e.post)) e.original.term s =
          (es ++ (e.finishHere result).1,(e.finishHere result).2) := by
      simp only [Point.eval,body_append,pre,store,List.nil_append,finishHere,result]
    rw [original]
    cases branch : conditional e.plan u.code.width with
    | false =>
      apply RunBlocks.last
      simp only [step,head,pre,branch,Bool.false_eq_true,↓reduceIte,chain,
        ControlFlow.inline e.plan y branch, result]
      rfl
    | true =>
      have first : e.compiled.runBlock e.pc s =
          (es,.go (e.chain.start (Index.enabled (guard e.plan y))) (base e.plan y)) := by
        simp only [step,head,pre,branch,↓reduceIte]
        rfl
      have steps := execute_chain (e := e.compiled) (finish := e.finishHere)
        (top := e.top) e.plan y (e.installed branch) branch
      exact RunBlocks.cons first steps

def Same (u : FiniteUnit) (i : Nat) (s : Frame u.code.width) (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ s = t ∧ Entered u false j t

theorem returns (visit : Entered u false pc s) :
    ControlRel (Same u)
      ((lower false u.code).runBlock pc s).2 ((lower false u.code).runBlock pc s).2 := by
  simp only [lower]
  cases hit : u.code.blocks pc with
  | none => exact .exit _ rfl
  | some b =>
    simp only
    cases done : (body false u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ rfl
    | none =>
      simp only [finish]
      cases edge : choose b.term (body false u.code.signed b.instructions s).2.1 with
      | inr => exact .exit _ rfl
      | inl d =>
        obtain ⟨dst,found,_⟩ := FiniteUnit.target_block hit (choose_mem edge)
        simp only [found,Option.bind_some]
        cases move : transfer _ dst.params d.args _ with
        | none => exact .exit _ rfl
        | some t => exact .go ⟨rfl,rfl,visit.step ⟨b,dst,hit,found,done,edge,move⟩⟩

theorem packs (h : Valid u) (read : Copies.Explicit u) :
    Packed e.compiled (lower false u.code) := by
  refine ⟨Same u,rfl,fun _ _ => ⟨rfl,rfl,.start _ _⟩,?_⟩
  rintro i state _ _ ⟨rfl,rfl,visit⟩
  refine ⟨_,?_,returns visit⟩
  by_cases same : i = e.pc
  · subst i; exact e.region h read visit
  · have existsBlock : ∃ b, u.code.blocks i = some b := by
      cases visit with
      | start => exact u.entry_block
      | step _ step => exact ⟨_,step.target⟩
    obtain ⟨_,hit⟩ := existsBlock
    exact .last (e.outside hit same state)

end Edit
open Edit
#print axioms region
#print axioms returns
#print axioms packs
end Optimizer.Sir.Execution.Scatter.Replace

namespace Optimizer.Sir.Execution.Scatter.Replace
open SSA Dce Recognize ControlFlow
open Projected.Scatter.Apply
variable {u : FiniteUnit} {l : Typed.Layout u false} {s t : Frame u.code.width}
  {pc i limit : Nat} {b : Block u.code.width} {p : Plan} {tables : Tables}

def largest (u : FiniteUnit) := u.keys.max?.getD 0

theorem covers (i : Nat) (mem : i ∈ u.keys) : i ≤ largest u := by
  unfold largest
  cases h : u.keys.max? with
  | none => exact False.elim (List.ne_nil_of_mem mem (List.max?_eq_none_iff.mp h))
  | some m => exact (List.max?_eq_some_iff.mp h).2 _ mem

structure Search (u : FiniteUnit) where
  layout : Typed.Layout u false
  tables : Tables
  cert : Plane.Certificate u false
  planes : mark tables.facts = cert.mark
  limit : Nat
  bounded : limit < 2^64

def candidateAt (x : Search u) (pc index : Nat) : Option (Edit u) :=
  match found : u.code.blocks pc with
  | none => none
  | some b =>
    match hit : recover x.limit pc index x.layout x.tables b.instructions with
    | none => none
    | some p =>
      if ok : conditional p u.code.width = true → room (largest u) p.partition.peeled.length = true then
        if aligned (conditional p u.code.width) (allocation p u.code.width (largest u))
            p.partition.peeled.length then
          some ⟨x.layout,x.tables,x.cert,x.planes,pc,index,x.limit,largest u,b,p,found,hit,x.bounded,covers,ok⟩
        else none
      else none

/-- Any candidate returned by the profitability search is sufficient.
    Invalid units and four-state execution take the bypass. -/
def install (four : Bool) (u : FiniteUnit) (candidate : Option (Edit u)) : Executable :=
  if four || !SSA.check u then lower four u.code else
  match candidate with
  | none => lower false u.code
  | some edit => edit.compiled

theorem install_ok (read : Copies.Explicit u) (four : Bool) (candidate : Option (Edit u)) :
    Packed (install four u candidate) (lower four u.code) := by
  unfold install
  split
  · exact (Related.refl _).packed
  next accepted =>
    simp at accepted
    obtain ⟨rfl,h⟩ := accepted
    cases candidate with
    | none => exact (Related.refl _).packed
    | some edit => exact edit.packs (SSA.check_iff.mp h) read

/-- No bound on entry calls, backedges or the lengths of silent runs.
    The external trace includes memory observations, event payloads and
    exit statuses, including termination inside the old prefix. -/
theorem all_inputs {α : Type} (roots : Roots α) (units : α → FiniteUnit)
    (read : ∀ k, Copies.Explicit (units k)) (four : Bool)
    (candidate : ∀ k, Option (Edit (units k))) (view : Memory → View)
    (memory : Memory) (requests : List Input) :
    Trace.observe (machine view (roots.map fun k => install four (units k) (candidate k)))
      (.ready memory requests) =
    observe four view (roots.map fun k => (units k).code) memory requests := by
  have result := executable_traces (R := Eq) roots (fun k => install four (units k) (candidate k))
    (fun k => lower four (units k).code) (view := view)
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
    (fun k => (install_ok (read k) four (candidate k)).aligned) memory requests
  simpa only [observe,Roots.map,List.map_map,Option.map_map,Function.comp_def] using result
#print axioms covers
#print axioms install_ok
#print axioms all_inputs
end Optimizer.Sir.Execution.Scatter.Replace
