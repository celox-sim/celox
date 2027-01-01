import SirArraySearch
import SirSubgraph

namespace Optimizer.Sir.Execution.ArraySearch
open Count
open Dispatch (Slot)
variable {w : Nat → Nat} {n e k : Nat}

abbrev Test (w : Nat → Nat) (e : Nat) := BitVec e × Slot w 1

structure Scratch (w : Nat → Nat) (n e k : Nat) where
  activeFlags : Slot w n
  fast : Slot w 1
  mask : Slot w n
  remaining : Slot w n
  more : Slot w 1
  index : Slot w k
  value : Slot w e
  single : Slot w n
  dec : Slot w n
  cleared : Slot w n
  yes : Slot w 1
  no : Slot w 1
  head : Test w e
  tail : List (Test w e)
  capacity : n ≤ 2^k
  testFree : more.reg ≠ remaining.reg
  idxFree : index.reg ≠ remaining.reg
  valueFree : value.reg ≠ remaining.reg
  singleFree : single.reg ≠ remaining.reg
  decFree : dec.reg ≠ remaining.reg
  independent : ∀ a ∈ head :: tail, a.2.reg ≠ value.reg ∧ a.2.reg ≠ remaining.reg

def edge (i : Nat) : Edge := ⟨i,[]⟩

def branch (r : Slot w 1) (yes no : Nat) : Terminator :=
  .branch r.reg (edge yes) (edge no)

namespace Scratch
variable (r : Scratch w n e k) (a : Source w n e) (join : Nat)

def tests := r.head :: r.tail
def keys := r.tests.map Prod.fst

def start := match a.flags with
  | none => []
  | some f => [pair r.activeFlags a.outer f active,unary r.fast r.activeFlags reduce]

def route := match a.flags with
  | none => Terminator.jump (edge (join+3))
  | some _ => branch r.fast (join+1) (join+3)

def stop (b : Bool) : Block w :=
  let d := if b then r.yes else r.no
  ⟨[],[constant d (Projected.ArraySearch.answer b)],.jump ⟨join,[d.reg]⟩⟩

def setup : Block w :=
  ⟨[],[pair r.mask a.outer a.gate active],.jump ⟨join+4,[r.mask.reg]⟩⟩

def loop : Block w :=
  ⟨[r.remaining.reg],[unary r.more r.remaining reduce],branch r.more (join+6) (join+2)⟩

def advance : Block w :=
  ⟨[],[constant r.single Projected.ArraySearch.maskOne,pair r.dec r.remaining r.single (SV.arithmeticWord .sub),
    pair r.cleared r.remaining r.dec SV.andWord],.jump ⟨join+4,[r.cleared.reg]⟩⟩

def probe := [unary r.index r.remaining (fun x => number k (Projected.ArraySearch.scan x.payload)),
  loadLane r.value r.index a.array]

def check (i : Nat) (pre : Code w) (v : Test w e) (last : Bool) : Block w :=
  ⟨[],pre ++ [unary v.2 r.value (fun x => compare x v.1)],
    branch v.2 (join+1) (Projected.ArraySearch.next i join last)⟩

def checks (i : Nat) (pre : Code w) : List (Test w e) → List (Block w)
  | [] => []
  | v :: vs => r.check join i pre v vs.isEmpty :: checks (i+1) [] vs

def blocks :=
  [r.stop join true,r.stop join false,r.setup a join,r.loop join,r.advance join] ++
  r.checks join (join+6) (r.probe a) r.tests

end Scratch

structure Plan (u : FiniteUnit) (n e k : Nat) where
  src : Source u.code.width n e
  tmp : Scratch u.code.width n e k
  site : Segment u [src.expr tmp.keys]
  join : Nat
  fresh : ∀ i ∈ u.keys, i < join
  hidden : ∀ i ∈ [tmp.activeFlags.reg,tmp.fast.reg,tmp.mask.reg,tmp.remaining.reg,
    tmp.more.reg,tmp.index.reg,tmp.value.reg,tmp.single.reg,tmp.dec.reg,tmp.cleared.reg,
    tmp.yes.reg,tmp.no.reg] ++ tmp.tests.map (fun v => v.2.reg), ¬Unused.marked u i

namespace Plan
variable {u : FiniteUnit} (p : Plan u n e k)

def graph : Subgraph u where
  original := [p.src.expr p.tmp.keys]
  site := p.site
  join := p.join
  fresh := p.fresh
  outputs := [p.src.dst.reg]
  start := p.tmp.start p.src
  route := p.tmp.route p.src p.join
  inside := p.tmp.blocks p.src p.join

theorem stop (b : Bool) :
    p.graph.change.blocks (p.join + if b then 1 else 2) = some (p.tmp.stop p.join b) := by
  cases b
  · exact p.graph.at_offset (i := 1) rfl
  · exact p.graph.at_offset (i := 0) rfl

theorem setup : p.graph.change.blocks (p.join+3) = some (p.tmp.setup p.src p.join) :=
  p.graph.at_offset (i := 2) rfl

theorem loop : p.graph.change.blocks (p.join+4) = some (p.tmp.loop p.join) :=
  p.graph.at_offset (i := 3) rfl

theorem advance : p.graph.change.blocks (p.join+5) = some (p.tmp.advance p.join) :=
  p.graph.at_offset (i := 4) rfl

theorem checks {i : Nat} {b : Block u.code.width}
    (h : (p.tmp.checks p.join (p.join+6) (p.tmp.probe p.src) p.tmp.tests)[i]? = some b) :
    p.graph.change.blocks (p.join+6+i) = some b := by
  rw [show p.join+6+i = p.graph.join + (5+i+1) from by simp [graph]; omega]
  apply p.graph.at_offset (i := 5+i)
  simpa [graph,Scratch.blocks,List.getElem?_cons_succ,Nat.add_comm 5] using h

#print axioms stop
#print axioms setup
#print axioms loop
#print axioms advance
#print axioms checks
end Plan
end Optimizer.Sir.Execution.ArraySearch

namespace Optimizer.Sir.Execution.ArraySearch
open Count Dce
open Dispatch (Slot)

variable {w : Nat → Nat} {n e k : Nat}

theorem branch_if {s : Frame w} {r : Slot w 1} {b : Bool}
    (ready : r.read s = flag b) (yes no : Nat) :
    choose (branch r yes no) s = .inl (edge (if b then yes else no)) := by
  have eq {a t : Nat} (fit : a = t) (x : Word a) :
      x.payload = 0 ↔ (CaseSplit.resize fit x).payload = 0 := by cases fit; rfl
  unfold Slot.read at ready
  simp only [branch,choose,eq r.fit,ready]
  cases b <;> rfl

theorem touch {s t : Frame w} {live : Live} (h : Agree live s t)
    {r : Slot w n} (fresh : ¬live r.reg) {v : Word n} :
    Agree live (r.set s v) t := h.dead _ _ fresh

namespace Plan
variable {u : FiniteUnit} (p : Plan u n e k) {dest : Nat}

theorem send {j : Nat} {r d : Slot u.code.width j} {dst : Block u.code.width}
    (there : p.graph.change.blocks dest = some dst) (params : dst.params = [d.reg])
    (s : Frame u.code.width) :
    finish p.graph.change (.jump ⟨dest,[r.reg]⟩) s = .go dest (d.set s (r.read s)) := by
  simp only [finish,choose,there]
  simp only [Subgraph.change,Option.bind_some,params,Slot.send]

def result (s : Frame u.code.width) (b : Bool) :=
  p.src.dst.set s (flag b)

theorem stop_run (s : Frame u.code.width) {t : Frame u.code.width}
    (h : Agree (Unused.marked u) t s) (b : Bool) :
    ∃ z, RunBlocks (lower false p.graph.change) (p.join + if b then 1 else 2) t []
      (.go p.join z) ∧ Agree (Unused.marked u) z (p.result s b) := by
  let dst := if b then p.tmp.yes else p.tmp.no
  have hidden : ¬Unused.marked u dst.reg := by
    cases b <;> apply p.hidden <;> simp [dst]
  let v := dst.set t (number 1 b.toNat)
  have atJoin : p.graph.last.params = [p.src.dst.reg] := rfl
  have ready : dst.read v = flag b := by
    unfold v; rw [dst.get]
    cases b <;> rfl
  refine ⟨p.src.dst.set v (flag b),.last (p.graph.run (p.stop b) (t := v) ?_ ?_),?_⟩
  · change body false u.code.signed [constant dst (Projected.ArraySearch.answer b)] t = _
    rw [Projected.ArraySearch.array_answer]
    simp only [body,imm,List.nil_append,v]
  · exact (p.send (r := dst) (d := p.src.dst) p.graph.merge atJoin v).trans
      (by rw [ready];rfl)
  · exact (touch (r := dst) (v := number 1 b.toNat) h hidden).write _ _

#print axioms send
#print axioms stop_run
end Plan
#print axioms branch_if
#print axioms touch
end Optimizer.Sir.Execution.ArraySearch
