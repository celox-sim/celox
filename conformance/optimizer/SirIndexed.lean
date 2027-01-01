import SirAlgebraic
import SirCaseThread
import SirContraction

/- A full equality ladder for one array store. Each decision evaluates
   the actual comparison and its one-bit aliases. The selector and the
   stored word are invariant across all arms. -/
namespace Optimizer.Sir.Execution.IndexedStore
open CaseSplit Projected.Indexed

variable {w : Nat → Nat}

structure Access (w : Nat → Nat) where
  index : Nat
  src : Nat
  addr : Nat

structure Lane (a : Access w) where
  cond : Decision w a.index
  keepIndex : a.index ∉ SSA.written cond.code
  keepSource : a.src ∉ SSA.written cond.code
  matched : Nat
  empty : Nat
  next : Nat

variable {a : Access w}

namespace Access
variable (a : Access w)

def offset (s : Frame w) := element (s.regs a.index).payload.toNat (w a.src)

def written (s : Frame w) : Frame w :=
  { s with world := store s.world a.addr (a.offset s) (w a.src) (unpack (s.regs a.src)) }

/-- Element offset and data read from the operands in the emitted order.
    The two empty vectors in the Store mean there are no notifications. -/
def dynamic : Instruction w :=
  .effect none [a.index,a.src] fun _ m args =>
    let after := match args with
      | [i,v] => store m a.addr (element i.word.payload.toNat (w a.src))
          (w a.src) (unpack v.word)
      | _ => m
    ⟨[],after,none,fun _ h => nomatch h⟩

theorem direct (s : Frame w) (sg : Nat → Bool) :
    execute false sg a.dynamic s = ([],a.written s,none) := by rfl

end Access

namespace Lane
variable (l : Lane a)

def key := l.cond.test.value.toNat

def test (yes : Bool) : Edge :=
  ⟨if yes = l.cond.test.equalEdge then l.matched else l.empty,[]⟩

def branch := Terminator.branch l.cond.dst.reg (l.test true) (l.test false)

def fixed : Instruction w := .store a.addr (lane l.key (w a.src)) (w a.src) a.src (Nat.le_refl _)

def go (s : Frame w) :=
  if (s.regs a.index).payload = l.cond.test.value then a.written (l.cond.run s)
  else l.cond.run s

theorem chosen (s : Frame w) (clear : (s.regs a.index).mask = 0) :
    choose l.branch (l.cond.run s) = .inl
      ⟨if (s.regs a.index).payload = l.cond.test.value then l.matched else l.empty,[]⟩ := by
  rw [branch,l.cond.picked,l.cond.test.outcome,l.cond.test.exact _ clear]
  by_cases hit : (s.regs a.index).payload = l.cond.test.value <;>
    cases h : l.cond.test.equalEdge <;> simp [test,h,hit]

theorem store_hit (s : Frame w)
    (hit : (s.regs a.index).payload = l.cond.test.value) (sg : Nat → Bool) :
    execute false sg l.fixed (l.cond.run s) = ([],l.go s,none) := by
  rw [go,if_pos hit]
  simp only [fixed,execute,Access.written,Access.offset, key,
    l.cond.untouched l.keepIndex,hit,indexed_lane,indexed_element]

theorem kept (s : Frame w) : (l.go s).regs a.index = s.regs a.index := by
  unfold go
  split <;> exact l.cond.untouched l.keepIndex s

end Lane

def guards : List (Lane a) → Code w
  | [] => []
  | l :: ls => l.cond.code ++ guards ls

def compareAll : List (Lane a) → Frame w → Frame w
  | [], s => s
  | l :: ls, s => compareAll ls (l.cond.run s)

def scan : List (Lane a) → Frame w → Frame w
  | [], s => s
  | l :: ls, s => scan ls (l.go s)

theorem compares (ls : List (Lane a)) (sg : Nat → Bool) (s : Frame w) :
    body false sg (guards ls) s = ([],compareAll ls s,none) := by
  induction ls generalizing s with
  | nil => rfl
  | cons l ls ih =>
    simp only [guards,body_append,Decision.evaluate,ih,compareAll,List.nil_append]

#print axioms Access.direct
#print axioms Lane.chosen
#print axioms Lane.store_hit
#print axioms Lane.kept
#print axioms compares
end Optimizer.Sir.Execution.IndexedStore

namespace Optimizer.Sir.Execution.IndexedStore
open CaseSplit Projected.Indexed
variable {w : Nat → Nat} {a : Access w}

theorem unaffected {x : Nat} (c : Decision w x) (s : Frame w) (m : Memory) :
    c.run {s with world := m} = {c.run s with world := m} := by
  induction c with
  | compare => rfl
  | unary op dst inner ih =>
    rw [Decision.run,ih,Decision.run]
    rfl

theorem written_twice (s : Frame w) : a.written (a.written s) = a.written s := by
  simp only [Access.written,Access.offset]
  congr 1
  funext addr i
  simp only [store]
  split <;> rfl

theorem independent (l : Lane a) (s : Frame w) :
    l.cond.run (a.written s) = a.written (l.cond.run s) := by
  simp only [Access.written,Access.offset,unaffected,l.cond.untouched l.keepIndex,
    l.cond.untouched l.keepSource,Decision.world]

theorem postpone (ls : List (Lane a)) (s : Frame w) :
    compareAll ls (a.written s) = a.written (compareAll ls s) := by
  induction ls generalizing s with
  | nil => rfl
  | cons l ls ih => rw [compareAll,independent,ih,compareAll]

/-- Compare against every key, in the order in the input graph. A hit
    writes both planes. Missing keys leave the whole word alone. -/
theorem result (ls : List (Lane a)) (s : Frame w) :
    scan ls s =
      if (s.regs a.index).payload.toNat ∈ ls.map Lane.key then a.written (compareAll ls s)
      else compareAll ls s := by
  induction ls generalizing s with
  | nil => simp [scan,compareAll]
  | cons l ls ih =>
    rw [scan,ih,l.kept,List.map_cons,compareAll]
    simp only [List.mem_cons,Lane.key,BitVec.toNat_inj]
    by_cases hit : (s.regs a.index).payload = l.cond.test.value
    · simp [Lane.go,hit,postpone,written_twice]
    · simp [Lane.go,hit]

def complete (count : Nat) (ls : List (Lane a)) :=
  domain (w a.index) count && ls.length == count &&
    ls.all (fun l => within l.key count) && decide (ls.map Lane.key).Nodup &&
    (List.range count).all fun k => (ls.map Lane.key).contains k

theorem covers {ls : List (Lane a)} {count : Nat} (ok : complete count ls)
    (x : BitVec (w a.index)) : x.toNat ∈ ls.map Lane.key := by
  simp only [complete,indexed_domain,Bool.and_eq_true,beq_iff_eq,List.all_eq_true,
    List.contains_iff_mem,Nat.shiftLeft_eq,Nat.one_mul] at ok
  obtain ⟨⟨⟨⟨⟨_,rfl⟩,_⟩,_⟩,_⟩,all⟩ := ok
  exact all _ (List.mem_range.mpr x.isLt)

theorem collapsed {ls : List (Lane a)} {count : Nat} (ok : complete count ls)
    (sg : Nat → Bool) (s : Frame w) :
    body false sg (guards ls ++ [a.dynamic]) s = ([],scan ls s,none) := by
  rw [body_append,compares]
  simp only [body,Access.direct,result,if_pos (covers ok (s.regs a.index).payload),
    List.nil_append]

#print axioms unaffected
#print axioms written_twice
#print axioms independent
#print axioms postpone
#print axioms result
#print axioms covers
#print axioms collapsed
end Optimizer.Sir.Execution.IndexedStore

namespace Optimizer.Sir.Execution.IndexedStore
open CaseSplit
variable {u : FiniteUnit} {a : Access u.code.width}
  {pc exit : Nat} {ps : List Nat} {xs : Code u.code.width}
  {l : Lane a} {ls : List (Lane a)}
  {s t : Frame u.code.width} {es : List RuntimeEvent}

def Bare (u : FiniteUnit) (i : Nat) :=
  ∃ xs k, u.code.blocks i = some ⟨[],xs,k⟩

def jump (i : Nat) := Terminator.jump ⟨i,[]⟩

/-- Matching a lane inspects just the three input blocks. Both arms
    must rejoin without arguments. The first test may have a prefix. -/
structure Row (u : FiniteUnit) {a : Access u.code.width} (pc : Nat) (ps : List Nat)
    (xs : Code u.code.width) (l : Lane a) : Prop where
  head : u.code.blocks pc = some ⟨ps,xs ++ l.cond.code,l.branch⟩
  yes : u.code.blocks l.matched = some ⟨[],[l.fixed],jump l.next⟩
  no : u.code.blocks l.empty = some ⟨[],[],jump l.next⟩

inductive Ladder (u : FiniteUnit) (a : Access u.code.width) (exit : Nat) :
    Nat → List Nat → Code u.code.width → List (Lane a) → Prop where
  | done (target : Bare u exit) : Ladder u a exit exit [] [] []
  | step {pc : Nat} {ps : List Nat} {xs : Code u.code.width} {l : Lane a} {ls : List (Lane a)} (row : Row u pc ps xs l)
      (rest : Ladder u a exit l.next [] [] ls) : Ladder u a exit pc ps xs (l :: ls)

theorem Ladder.head (path : Ladder u a exit pc ps xs (l :: ls)) :
    u.code.blocks pc = some ⟨ps,xs ++ l.cond.code,l.branch⟩ := by
  cases path with
  | step row _ => exact row.head

theorem Ladder.bare (path : Ladder u a exit pc [] xs ls) : Bare u pc := by
  cases path with
  | done h => exact h
  | step row _ => exact ⟨_,_,row.head⟩

theorem Ladder.exit_bare (path : Ladder u a exit pc ps xs ls) : Bare u exit := by
  induction path with
  | done h => exact h
  | step _ _ ih => exact ih

theorem arrival (h : Bare u pc) (s : Frame u.code.width) :
    finish u.code (jump pc) s = .go pc s := by
  obtain ⟨xs,k,hb⟩ := h
  simp [finish,jump,choose,hb,transfer]

theorem Row.run (r : Row u pc ps xs l) (join : Bare u l.next)
    (pre : body false u.code.signed xs s = (es,t,none))
    (clear : (t.regs a.index).mask = 0) :
    RunBlocks (lower false u.code) pc s es (.go l.next (l.go t)) := by
  have enter := Point.runs r.head false s
  simp only [Point.eval,body_append,pre,Decision.evaluate,List.append_nil,finish,l.chosen t clear] at enter
  by_cases hit : (t.regs a.index).payload = l.cond.test.value
  · simp only [if_pos hit,r.yes,Option.bind_some,transfer] at enter
    have arm : (lower false u.code).runBlock l.matched (l.cond.run t) =
        ([],.go l.next (l.go t)) := by
      rw [Point.runs r.yes]
      change Point.eval u false [l.fixed] (jump l.next) (l.cond.run t) = _
      simp only [Point.eval,body,l.store_hit t hit u.code.signed,List.nil_append,arrival join]
      rfl
    simpa only [List.append_nil] using RunBlocks.cons enter (RunBlocks.last arm)
  · simp only [if_neg hit,r.no,Option.bind_some,transfer] at enter
    have arm : (lower false u.code).runBlock l.empty (l.cond.run t) =
        ([],.go l.next (l.go t)) := by
      rw [Point.runs r.no]
      simp only [Point.eval,body,arrival join,Lane.go,if_neg hit]
      rfl
    simpa only [List.append_nil] using RunBlocks.cons enter (RunBlocks.last arm)

/-- No step limit. The induction covers every length and order of the
    branch ladder and carries the exact frames between its decisions. -/
theorem Ladder.run (path : Ladder u a exit pc ps xs ls) (pos : ls ≠ [])
    (pre : body false u.code.signed xs s = (es,t,none))
    (clear : (t.regs a.index).mask = 0) :
    RunBlocks (lower false u.code) pc s es (.go exit (scan ls t)) := by
  induction path generalizing s es t with
  | done => contradiction
  | @step i args prelude l ls row tail ih =>
    have first := row.run tail.bare pre clear
    cases ls with
    | nil => cases tail; exact first
    | cons b bs =>
      have kept : ((l.go t).regs a.index).mask = 0 := by rw [l.kept,clear]
      have rest := ih (s := l.go t) (t := l.go t) (es := []) (by simp) rfl kept
      simpa only [List.append_nil] using first.append rest

#print axioms Ladder.bare
#print axioms Ladder.exit_bare
#print axioms arrival
#print axioms Row.run
#print axioms Ladder.run
end Optimizer.Sir.Execution.IndexedStore

namespace Optimizer.Sir.Execution.IndexedStore
open Projected.Indexed

variable {w : Nat → Nat} {x : Nat}

/-- Syntactic witnesses for known selector bits. An arbitrary caller
    argument with a Bit declaration is deliberately insufficient. -/
inductive Selector (w : Nat → Nat) (x : Nat) where
  | convert (raw : Nat) (fits : w raw = w x)
  | small (addr offset : Nat) (fits : w x ≤ 64)
  | const (value : BitVec (w x))

namespace Selector

def inst : Selector w x → Instruction w
  | .convert r _ => Alu.unary w x r (Alu.toTwoState (w x))
  | .small addr offset _ => .load x addr offset
  | .const v => .imm x ⟨v,0⟩

/-- A small load may read X/Z in four-state mode. -/
def allowed (four : Bool) : Selector w x → Bool
  | .small .. => !four
  | _ => true

theorem ready_in (q : Selector w x) (four : Bool) (ok : q.allowed four) (s : Frame w) (sg : Nat → Bool) :
    ∃ t, execute four sg q.inst s = ([],t,none) ∧ (t.regs x).mask = 0 := by
  cases q with
  | convert =>
    simp only [inst,Alu.unary_value]
    exact ⟨_,rfl,by simp [write,Alu.toTwoState]⟩
  | small addr off fit =>
    simp only [allowed,Bool.not_eq_true'] at ok
    subst four
    simp [inst,execute,fit,write]
  | const => simp [inst,execute,write]

theorem ready (q : Selector w x) (s : Frame w) (sg : Nat → Bool) :
    ∃ t, execute false sg q.inst s = ([],t,none) ∧ (t.regs x).mask = 0 :=
  q.ready_in false (by cases q <;> rfl) s sg

end Selector

structure Plan (u : FiniteUnit) where
  access : Access u.code.width
  head : Nat
  exit : Nat
  params : List Nat
  pre : Code u.code.width
  selector : Selector u.code.width access.index
  first : Lane access
  more : List (Lane access)
  path : Ladder u access exit head params (pre ++ [selector.inst]) (first :: more)
  count : Nat

namespace Plan
variable {u : FiniteUnit} (p : Plan u)

def lanes := p.first :: p.more

def resume := continuation ((p.lanes.dropLast.map Lane.next).getLast?.getD p.head,p.exit)

theorem resume_eq : p.resume = p.exit := indexed_exit _ _

/-- Preserve comparison definitions until the dead-code sweep. They
    depend only on the stable selector and do not observe memory. -/
def point : Point u where
  pc := p.head
  code := (p.pre ++ [p.selector.inst]) ++ (guards p.lanes ++ [p.access.dynamic])
  term := jump p.resume
  typed := by
    intro e he
    simp only [jump,successors,List.mem_singleton,p.resume_eq] at he
    obtain ⟨xs,k,h⟩ := p.path.exit_bare
    subst e
    exact ⟨_,h,rfl⟩

theorem all_inputs (ok : complete p.count p.lanes) : p.point.Collapses false := by
  intro s
  change RunBlocks (lower false u.code) p.head s
    (Point.eval u false ((p.pre ++ [p.selector.inst]) ++ (guards p.lanes ++ [p.access.dynamic]))
      (jump p.resume) s).1
    (Point.eval u false ((p.pre ++ [p.selector.inst]) ++ (guards p.lanes ++ [p.access.dynamic]))
      (jump p.resume) s).2
  obtain ⟨es,t,stop,pre⟩ := show ∃ es t stop,
      body false u.code.signed p.pre s = (es,t,stop) from
    ⟨_,_,_,rfl⟩
  cases stop with
  | some status =>
    have head : u.code.blocks p.head = some
        ⟨p.params,(p.pre ++ [p.selector.inst]) ++ p.first.cond.code,p.first.branch⟩ := p.path.head
    apply RunBlocks.last
    rw [Point.runs head]
    simp only [Point.eval,body_append,pre]
    rfl
  | none =>
    obtain ⟨v,hv,clear⟩ := p.selector.ready t u.code.signed
    have start : body false u.code.signed (p.pre ++ [p.selector.inst]) s = (es,v,none) := by
      rw [body_append,pre]
      simp only [body,hv,List.append_nil]
    simp only [Point.eval,body_append,pre,body,hv,List.append_nil,
      p.resume_eq,arrival p.path.exit_bare,collapsed ok]
    exact p.path.run (by simp) start clear

def apply (legal : SSA.Valid u) : Process.Edit false ⟨u,legal⟩ :=
  if ok : complete p.count p.lanes then p.point.commit legal (p.all_inputs ok)
  else Process.keep _

end Plan

abbrev Policy (α : Type) := α → ∀ u, Option (Plan u)

def action {α : Type} (policy : Policy α) : Process.Action α four := fun a u =>
  match four with
  | true => Process.keep u
  | false =>
    match policy a u.val with
    | some p => p.apply u.property
    | none => Process.keep u

#print axioms Selector.ready_in
#print axioms Selector.ready
#print axioms Plan.resume_eq
#print axioms Plan.all_inputs
#print axioms Plan.apply
#print axioms action
end Optimizer.Sir.Execution.IndexedStore

namespace Optimizer.Sir.Execution.IndexedStore.Examples
open CaseSplit

private def w (i : Nat) := if i < 11 then 3 else 1
private def access : Access w := ⟨2,1,7⟩
private def input : Selector w access.index := .convert 0 rfl

/-- A permutation of eight keys. The caller may supply any masks. -/
private def decision (i : Fin 8) : Decision w access.index :=
  .compare .logical false false (BitVec.ofNat 3 (3 * i.val + 1)) (3 + i.val)
    (by simp [access,w]; omega) (by simp [access]; omega)
    ⟨11 + i.val,by simp [w]⟩

private def lane (i : Fin 8) : Lane access where
  cond := decision i
  keepIndex := by
    simp [decision,Decision.code,access,SSA.written,Dce.info,Dce.pureDef,Alu.binary]
    omega
  keepSource := by
    simp [decision,Decision.code,access,SSA.written,Dce.info,Dce.pureDef,Alu.binary]
    omega
  matched := 3 * i.val + 1
  empty := 3 * i.val + 2
  next := 3 * i.val + 3

private def lanes := [lane 0,lane 1,lane 2,lane 3,lane 4,lane 5,lane 6,lane 7]

private def blocks : List (Block w) :=
  lanes.flatMap (fun l =>
    [⟨if l.matched = 1 then [0,1] else [],
      (if l.matched = 1 then [input.inst] else []) ++ l.cond.code,l.branch⟩,
     ⟨[],[l.fixed],jump l.next⟩,⟨[],[],jump l.next⟩]) ++ [⟨[],[],.ret⟩]

private def graph : ExecutionUnit := ⟨w,fun _ => false,0,fun i => blocks[i]?⟩

private theorem edges : ∀ b ∈ blocks, ∀ e ∈ successors b.term,
    (blocks[e.target]?.map Block.params) = some [] ∧ e.args = [] := by
  have ok : blocks.all (fun b => (successors b.term).all fun e =>
      decide (blocks[e.target]?.map Block.params = some []) && e.args.isEmpty) := by decide
  simpa [List.all_eq_true] using ok

private def unit : FiniteUnit where
  code := graph
  keys := List.range blocks.length
  covers := by
    intro i b hb
    exact List.mem_range.mpr (List.getElem?_eq_some_iff.mp hb).choose
  valid := by
    apply FiniteUnit.valid_of_blocks
    · exact ⟨_,rfl⟩
    intro pc b hb e he
    obtain ⟨h,r⟩ := edges _ (List.mem_of_getElem? hb) e he
    obtain ⟨t,ht,ps⟩ := Option.map_eq_some_iff.mp h
    exact ⟨t,ht,by rw [ps,r]⟩

private def plan : Plan unit where
  access := access
  head := 0
  exit := 24
  params := [0,1]
  pre := []
  selector := input
  first := lane 0
  more := lanes.tail
  count := 8
  path := by
    change Ladder unit access 24 0 [0,1] [input.inst]
      [lane 0,lane 1,lane 2,lane 3,lane 4,lane 5,lane 6,lane 7]
    iterate 8 refine .step ⟨rfl,rfl,rfl⟩ ?_
    exact .done ⟨[],.ret,rfl⟩

theorem complete_domain : complete plan.count plan.lanes := by decide

theorem repeated_lane : complete 8 (lane 0 :: lane 0 :: lanes.drop 2) = false := by decide

theorem path : plan.point.Collapses false := plan.all_inputs complete_domain

set_option maxHeartbeats 1200000 in
private theorem legal : SSA.Valid unit := SSA.check_iff.mp (by decide +kernel)

set_option maxHeartbeats 1200000 in
theorem replaced : (plan.apply legal).result.val.keys.length = 2 := by decide +kernel

#print axioms complete_domain
#print axioms repeated_lane
#print axioms path
#print axioms replaced
end Optimizer.Sir.Execution.IndexedStore.Examples
