import SirCircularLoop
import SirCircularTarget
import SirGuardedTransfer

namespace Optimizer.Sir.Execution.Circular.Loop
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat} {p : Site u k} (q : Loop p)
  {j : Nat} {s t : Frame u.code.width}

structure Latch (s z : Frame u.code.width) (j : Nat) : Prop where
  carry : q.Ready s z j
  winner : q.next.pair.Has z (p.src.state s (j+1))

theorem forward (ok : q.Ready s t j) {a : Pair u.code.width k} {pc}
    (block : q.graph.change.blocks pc = some ⟨[],[],.jump ⟨p.join+5,a.ids⟩⟩)
    (ready : a.Has t (p.src.state s (j+1))) :
    ∃ z, RunBlocks (lower false q.graph.change) pc t [] (.go (p.join+5) z) ∧ q.Latch s z j := by
  have sent := q.graph.transfer_to (op := .jump _) rfl q.at_latch (q.next.pair.send ready t)
  let v := p.src.state s (j+1)
  have h := q.save ok (flag v.found) (r := q.next.pair.found) (by simp)
  have done := q.save h (known v.best) (r := q.next.pair.best) (by simp)
  exact ⟨_,.last (q.graph.run block rfl sent),⟨done,q.next.pair.has _ _⟩⟩

theorem paths (ok : q.Ready s t j) (lt : j < lanes k) :
    ∃ z, RunBlocks (lower false q.graph.change) (p.join+1) t [] (.go (p.join+5) z) ∧
      q.Latch s z j := by
  obtain ⟨v,header,prev⟩ := q.header_run ok lt
  have step : p.src.state s (j+1) = offer (p.src.state s j)
      ((p.src.predicate s).getLsbD j) (age (p.src.start s) j) := by rfl
  cases yes : (p.src.predicate s).getLsbD j with
  | false =>
    rw [yes] at header step
    obtain ⟨z,skip,saved⟩ := q.forward prev (a := q.current.pair) q.at_skip
      (by rw [step];exact prev.state.winner)
    exact ⟨z,.cons header skip,saved⟩
  | true =>
    rw [yes] at header step
    obtain ⟨y,bodyOk,next,proposal,ready⟩ := q.candidate_body prev
    have pick := branch_if ready (p.join+4) (p.join+3)
    cases better : prefer (p.src.state s j) (age (p.src.start s) j) with
    | true =>
      rw [better] at pick
      have enter := q.graph.arrive pick q.at_update rfl
      obtain ⟨z,update,saved⟩ := q.forward next (a := q.proposal) q.at_update
        (by rw [step,offer,better];exact proposal)
      exact ⟨z,.cons header (.cons (q.graph.run q.at_test bodyOk enter) update),saved⟩
    | false =>
      rw [better] at pick
      have enter := q.graph.arrive pick q.at_skip rfl
      obtain ⟨z,skip,saved⟩ := q.forward next (a := q.current.pair) q.at_skip
        (by rw [step,offer,better];exact next.state.winner)
      exact ⟨z,.cons header (.cons (q.graph.run q.at_test bodyOk enter) skip),saved⟩

#print axioms forward
#print axioms paths
end Optimizer.Sir.Execution.Circular.Loop

namespace Optimizer.Sir.Execution.Circular.Loop
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat} {p : Site u k} (q : Loop p)
  {j : Nat} {s t : Frame u.code.width}

theorem more (lt : j < lanes k) :
    Alu.logicNot 1 (compare (number (k+1) (lanes k - (j+1))) 0) =
      flag (decide (j+1 < lanes k)) := by
  have fit : lanes k - (j+1) < 2^(k+1) := by
    unfold lanes at lt ⊢; rw [Nat.pow_succ]; omega
  have eq := Count.eq (k := k+1) _ 0 fit (Nat.two_pow_pos _)
  change Alu.logicNot 1 (SV.eqWord .logical (number _ _) (number _ 0)).word = _
  rw [eq]
  by_cases last : j+1 = lanes k
  · rw [last]
    simp only [Nat.sub_self,beq_self_eq_true,Nat.lt_irrefl,decide_false]
    rfl
  · rw [beq_eq_false_iff_ne.mpr (show lanes k - (j+1) ≠ 0 by omega),
      decide_eq_true (show j+1 < lanes k by omega)]
    rfl

theorem latch_body (ok : q.Latch s t j) (lt : j < lanes k) :
    ∃ z, body false u.code.signed q.latch.instructions t = ([],z,none) ∧
      Agree (Unused.marked u) z s ∧
      q.next.Has z (j+1) (p.src.state s (j+1)) ∧
      q.again.read z = flag (decide (j+1 < lanes k)) := by
  let d := number (k+1) (lanes k - (j+1))
  let i := number k (j+1)
  let f := flag (decide (j+1 < lanes k))
  let c := q.next.count.set t d
  let z := q.next.index.set c i
  let y := q.again.set z f
  have hc : q.Ready s c j := q.save ok.carry _ (r := q.next.count) (by simp)
  have hz : Agree (Unused.marked u) z s :=
    touch (r := q.next.index) hc.keep (q.hidden _ (by simp [Data.ids]))
  have hy : Agree (Unused.marked u) y s :=
    touch (r := q.again) hz (q.hidden _ (by simp))
  have count : q.next.count.read z = d := by
    exact (read_keep _ _ _ _ (Ne.symm q.next.separate)).trans (q.next.count.get _ _)
  have state : q.next.Has z (j+1) (p.src.state s (j+1)) := by
    refine ⟨count,q.next.index.get _ _,?_,?_⟩
    · unfold z c
      rw [read_keep _ _ _ _ (Ne.symm q.next.flags.2),
        read_keep _ _ _ _ (Ne.symm q.next.flags.1)]
      exact ok.winner.1
    · unfold z c
      rw [read_keep _ _ _ _ (Ne.symm q.next.ages.2),
        read_keep _ _ _ _ (Ne.symm q.next.ages.1)]
      exact ok.winner.2
  refine ⟨y,?_,hy,q.next.intact state _ (a := q.again) q.preserve,q.again.get _ _⟩
  have dec : execute false u.code.signed
      (unary q.next.count q.current.count (fun m => SV.arithmeticWord .sub m (number (k+1) 1)))
      t = ([],c,none) := by
    rw [one,ok.carry.state.counter,down (by omega) (by omega),Nat.sub_sub]
  have inc : execute false u.code.signed
      (unary q.next.index q.current.index (fun m => SV.arithmeticWord .add m (number k 1)))
      c = ([],z,none) := by
    rw [one,hc.state.lane,up]
  simp only [latch,body,dec,inc,one,count,List.nil_append,d,more lt,y,f]

theorem taken {w : Nat → Nat} {s : Frame w} {a : Slot w 1} {b : Bool}
    (input : a.read s = flag b) (yes no : Edge) :
    choose (.branch a.reg yes no) s = .inl (if b then yes else no) := by
  have eq {t : Nat} (fit : t = 1) (x : Word t) :
      x.payload = 0 ↔ (CaseSplit.resize fit x).payload = 0 := by cases fit; rfl
  unfold Slot.read at input
  simp only [choose,eq a.fit,input]
  cases b <;> rfl

#print axioms more
#print axioms latch_body
#print axioms taken
end Optimizer.Sir.Execution.Circular.Loop

namespace Optimizer.Sir.Execution.Circular.Loop
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat} {p : Site u k} (q : Loop p) {s : Frame u.code.width}

theorem walk {t : Frame u.code.width} {j : Nat} (ok : q.Ready s t j) (lt : j < lanes k) :
    ∃ out, RunBlocks (lower false q.graph.change) (p.join+1) t [] (.go p.join out) ∧
      Agree (Unused.marked u) out (p.src.target s) := by
  obtain ⟨y,pre,ready⟩ := q.paths ok lt
  obtain ⟨z,ran,link,state,flagged⟩ := q.latch_body ready lt
  have pick := taken flagged q.back q.done
  by_cases again : j+1 < lanes k
  · simp only [again,decide_true,↓reduceIte] at pick
    have send := q.graph.transfer_to pick q.at_head (q.current.send state)
    have later : q.Ready s (q.current.set z (j+1) (p.src.state s (j+1))) (j+1) :=
      ⟨q.current.quiet link _ _ (fun _ m => q.hidden _ (by simp [m])),q.current.get _ _ _⟩
    obtain ⟨out,rest,post⟩ := walk later again
    exact ⟨out,pre.append (.cons (q.graph.run q.at_latch ran send) rest),post⟩
  · simp only [again,decide_false,Bool.false_eq_true,↓reduceIte] at pick
    have send := q.graph.transfer_to pick q.graph.merge (p.src.out.send state.winner z)
    refine ⟨_,pre.append (.last (q.graph.run q.at_latch ran send)),?_⟩
    rw [show j+1 = lanes k by omega]
    exact p.src.out.keep link _
termination_by lanes k - j
decreasing_by omega

theorem routes : q.graph.Routes false := by
  intro s
  obtain ⟨a,t,start,go,state⟩ := q.start s
  obtain ⟨out,run,endOk⟩ := q.walk state (Nat.two_pow_pos _)
  exact ⟨_,out,_,_,_,p.src.computes s _,start,go,run,endOk⟩

#print axioms walk
#print axioms routes
end Optimizer.Sir.Execution.Circular.Loop

namespace Optimizer.Sir.Execution

namespace Reconstruction
open Process

/-- The two graphs may use different numbers of steps and different
    local registers. Compare both with the same reference block. -/
structure Edit (four : Bool) (u : Checked) where
  result : Checked
  reference : ExecutionUnit
  before : Packed (lower four u.val.code) (lower four reference)
  after : Packed (lower four result.val.code) (lower four reference)

variable {four : Bool} {α : Type}

def keep (u : Checked) : Edit four u :=
  ⟨u,u.val.code,(Related.refl _).packed,(Related.refl _).packed⟩

abbrev Action (α : Type) (four : Bool) := α → ∀ u : Checked, Edit four u

def run (p : Family α) (f : Action α four) : Family α :=
  fun a => (f a (p a)).result

theorem signature_eq (p : Family α) (f : Action α four) (a : α) :
    signature (p a).val.code = signature (run p f a).val.code := by
  obtain ⟨_,left⟩ := (f a (p a)).before
  obtain ⟨_,right⟩ := (f a (p a)).after
  exact left.params.trans right.params.symm

theorem all_inputs {V : Type} (p : Family α) (f : Action α four) (r : Roots α)
    (view : Memory → V) :
    Equivalent four view (program r p) (program r (run p f)) := by
  let ref := fun a => (f a (p a)).reference
  have obs : Observes Eq view :=
    ⟨fun _ => rfl,fun i {_ _} => congrArg i.drive,fun {_ _} => congrArg view⟩
  intro m inputs
  have left := equivalent_aligned r _ ref four obs
    (fun a => (f a (p a)).before.aligned) m inputs
  have right := equivalent_aligned r _ ref four obs
    (fun a => (f a (p a)).after.aligned) m inputs
  exact left.trans right.symm

#print axioms signature_eq
#print axioms all_inputs
end Reconstruction

namespace Circular
open Reconstruction
structure Candidate (u : FiniteUnit) where
  k : Nat
  common : FiniteUnit
  site : Site common k
  old : Loop site
  optimized : Target site
  fit : old.graph.typed
  matchesLoop : u = old.graph.unit fit

namespace Candidate
variable {u : FiniteUnit} (p : Candidate u)

theorem before : Packed (lower false u.code) (lower false p.common.code) := by
  have eq : u.code = p.old.graph.change := congrArg FiniteUnit.code p.matchesLoop
  rw [eq];exact p.old.graph.packed p.old.routes

def apply (legal : SSA.Valid u) : Edit false ⟨u,legal⟩ :=
  if !Projected.Circular.allowed (lanes p.k) p.k (p.k+1) p.k then keep _
  else if fit : p.optimized.graph.typed then
    if valid : SSA.check (p.optimized.graph.unit fit) then
      ⟨⟨_,SSA.check_iff.mp valid⟩,p.common.code,p.before,
        p.optimized.graph.packed p.optimized.routes⟩
    else keep _
  else keep _

#print axioms before
#print axioms apply
end Candidate

abbrev Policy (α : Type) := α → ∀ u, Option (Candidate u)

def action {α : Type} {four : Bool} (policy : Policy α) : Action α four := fun a u =>
  match four with
  | true => keep u
  | false =>
    match policy a u.val with
    | some p => p.apply u.property
    | none => keep u

#print axioms action
end Circular
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Circular.Examples

private def w : Nat → Nat
  | 0 | 25 => 4
  | 1 | 3 | 5 | 7 | 9 | 11 | 13 | 15 | 17 | 19 | 29 | 31 => 2
  | 4 | 8 | 12 | 27 => 3
  | 23 | 24 => 8
  | _ => 1

private def src : Source w 2 where
  mask := ⟨0,rfl⟩
  head := ⟨1,rfl⟩
  out := ⟨⟨2,rfl⟩,⟨3,rfl⟩,by decide⟩
  maskFree := by decide
  headFree := by decide

private def unit := straightLine [0,1] (src.expression ++ [.runtimeEvent 17 [2,3]])

private def site : Site unit 2 where
  src := src
  site := ⟨0,[0,1],[],[.runtimeEvent 17 [2,3]],.ret,rfl⟩
  join := 1
  fresh := by simp [unit,straightLine]

private theorem private_ids (xs : List Nat) (ok : xs.all fun i => !Unused.marked unit i) :
    ∀ i ∈ xs, ¬Unused.marked unit i := by
  intro i h;simpa using List.all_eq_true.mp ok i h

private def old : Loop site where
  entry := ⟨⟨4,rfl⟩,⟨5,rfl⟩,⟨⟨6,rfl⟩,⟨7,rfl⟩,by decide⟩,by decide,by decide,by decide⟩
  current := ⟨⟨8,rfl⟩,⟨9,rfl⟩,⟨⟨10,rfl⟩,⟨11,rfl⟩,by decide⟩,by decide,by decide,by decide⟩
  next := ⟨⟨12,rfl⟩,⟨13,rfl⟩,⟨⟨14,rfl⟩,⟨15,rfl⟩,by decide⟩,by decide,by decide,by decide⟩
  flagBit := ⟨16,rfl⟩
  diff := ⟨17,rfl⟩
  proposal := ⟨⟨18,rfl⟩,⟨19,rfl⟩,by decide⟩
  smaller := ⟨20,rfl⟩
  take := ⟨21,rfl⟩
  again := ⟨22,rfl⟩
  carry := by simp [Data.ids,Pair.ids]
  safe := by decide
  preserve := by decide
  hidden := private_ids _ (by decide +kernel)

private def new : Target site where
  doubled := ⟨23,rfl⟩
  shifted := ⟨24,rfl⟩
  rotated := ⟨25,rfl⟩
  test := ⟨26,rfl⟩
  count := ⟨27,rfl⟩
  yes := ⟨⟨28,rfl⟩,⟨29,rfl⟩,by decide⟩
  no := ⟨⟨30,rfl⟩,⟨31,rfl⟩,by decide⟩
  retain := by decide
  hidden := private_ids _ (by decide +kernel)

private def input := old.graph.unit (by decide +kernel)
private def plan : Candidate input := ⟨2,unit,site,old,new,by decide +kernel,rfl⟩

set_option maxHeartbeats 2000000 in
private theorem legal : SSA.Valid input := SSA.check_iff.mp (by decide +kernel)

theorem replaced : input.keys.length = 7 ∧ (plan.apply legal).result.val.keys.length = 4 := by
  decide +kernel

theorem wraparound :
    (packed 0b0101#4 3#2).found ∧ (packed 0b0101#4 3#2).best = 1#2 ∧
    (packed 0#4 3#2).found = false ∧ (packed 0#4 3#2).best = 0#2 := by decide +kernel

#print axioms replaced
#print axioms wraparound
end Optimizer.Sir.Execution.Circular.Examples
