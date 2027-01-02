import SirLaneSequence

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

structure Pair where
  layout : EventGraph.Layout
  evaluation : FiniteUnit
  application : FiniteUnit

variable (g : Pair)

def Pair.graph := EventGraph.splice (EventGraph.unit g.layout g.evaluation)
  (EventGraph.unit g.layout g.application)

def Pair.unit : Bool → FiniteUnit
  | false => g.evaluation
  | true => g.application

def Pair.before : Bool → List FiniteUnit
  | false => []
  | true => [g.evaluation]

def Pair.after : Bool → List FiniteUnit
  | false => [g.application]
  | true => []

def Pair.id (phase : Bool) (pc : Nat) := pc + EventGraph.offset g.layout (g.before phase)

def Pair.next (phase : Bool) (pc : Nat) := (g.graph.next (g.id phase pc)).getD []

theorem Pair.joined (phase : Bool) :
    EventGraph.remaining g.layout (g.before phase ++ g.unit phase :: g.after phase) = some g.graph := by
  cases phase <;> rfl

theorem Pair.first : g.id false g.evaluation.code.entry = g.graph.entry := rfl

variable {phase : Bool} {b : Block (g.unit phase).code.width}

theorem Pair.chosen (hit : (g.unit phase).code.blocks pc = some b)
    {s : Frame (g.unit phase).code.width} {e : Edge} (h : choose b.term s = .inl e) :
    g.id phase e.target ∈ g.next phase pc :=
  EventGraph.lifted g.layout _ _ _ hit (g.joined phase) h

theorem Pair.failure (hit : (g.unit phase).code.blocks pc = some b) {e}
    (h : b.term = .error e) : g.next phase pc = [] := by
  unfold Pair.next Pair.id
  rw [EventGraph.error_stop g.layout _ _ _ hit h (g.joined phase)]
  rfl

theorem Pair.resume {b : Block g.evaluation.code.width} (hit : g.evaluation.code.blocks pc = some b)
    (h : b.term = .ret) : g.next false pc = [g.id true g.application.code.entry] := by
  unfold Pair.next Pair.id
  rw [Pair.before,EventGraph.link_return g.layout _ [] [] hit h g.application (g.joined false)]
  rfl

theorem Pair.done {b : Block g.application.code.width} (hit : g.application.code.blocks pc = some b)
    (h : b.term = .ret) : g.next true pc = [] := by
  unfold Pair.next Pair.id
  rw [Pair.before,EventGraph.last_return g.layout _ [g.evaluation] hit h (g.joined true)]
  rfl
#print axioms Pair.joined
#print axioms Pair.first
#print axioms Pair.chosen
#print axioms Pair.failure
#print axioms Pair.resume
#print axioms Pair.done
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

/-- Use the endpoints of both units. An interval spanning an evaluation
    can still be split by a partial application, and vice versa. -/
def Pair.cuts (g : Pair) (p : Range) :=
  boundaries g.evaluation p ++ boundaries g.application p

def Pair.index (g : Pair) (p : Range) (i : Nat) := anchor p.off i (g.cuts p)

variable (g : Pair)

theorem included (phase : Bool) {b : Block (g.unit phase).code.width}
    (hit : (g.unit phase).code.blocks pc = some b) :
    cuts (ops (script p b.instructions)) ⊆ g.cuts p := by
  have sub := FiniteUnit.rows_subset hit
    (fun _ b => cuts (ops (script p b.instructions)))
  intro x h
  cases phase
  · exact List.mem_append_left _ (sub h)
  · exact List.mem_append_right _ (sub h)

theorem representative (h : p.inside i) :
    g.index p i ∈ p.off :: g.cuts p ∧ p.inside (g.index p i) := by
  obtain ⟨mem,lo,hi,_⟩ := anchor_ok h.1 (g.cuts p)
  exact ⟨mem,lo,Nat.lt_of_le_of_lt hi h.2⟩

theorem uniform (h : p.inside i) {xs : List RoundTrip.Op} (sub : cuts xs ⊆ g.cuts p) (x : Flag) :
    walk (g.index p i) xs x = walk i xs x ∧ ready (g.index p i) xs x = ready i xs x := by
  induction xs generalizing x with
  | nil => exact ⟨rfl,rfl⟩
  | cons a xs ih =>
    have rows : a.off :: (a.off + a.bits) :: cuts xs ⊆ g.cuts p := sub
    have hit : a.hit (g.index p i) = a.hit i := by
      obtain ⟨_,_,hi,largest⟩ := anchor_ok h.1 (g.cuts p)
      have left := largest a.off (rows (by simp))
      have right := largest (a.off+a.bits) (rows (by simp))
      unfold RoundTrip.Op.hit Pair.index
      apply decide_eq_decide.mpr
      omega
    have next : a.next (g.index p i) x = a.next i x := by simp only [RoundTrip.Op.next,hit]
    have test : a.ready (g.index p i) x = a.ready i x := by simp only [RoundTrip.Op.ready,hit]
    obtain ⟨out,ok⟩ := ih (fun _ m =>
      rows (List.mem_cons_of_mem _ (List.mem_cons_of_mem _ m))) (a.next i x)
    simp only [walk,ready,next,test,out,ok,and_self]
#print axioms included
#print axioms representative
#print axioms uniform
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

abbrev Node := Nat × Flag

variable (g : Pair) (p : Range)

def row (phase : Bool) (bit pc : Nat) (b : Block (g.unit phase).code.width) : Graph Node :=
  flags.map fun state =>
    let result := walk bit (ops (script p b.instructions)) state
    ((g.id phase pc,state),(g.next phase pc).map fun dst => (dst,result))

def dependencies (bit : Nat) :=
  g.evaluation.rows (row g p false bit) ++ g.application.rows (row g p true bit)

def live (bit : Nat) :=
  mark .onPush (dependencies g p bit) [(g.graph.entry,Flag.uninitialized)]

theorem recorded (phase : Bool) (bit : Nat) :
    (g.unit phase).rows (row g p phase bit) ⊆ dependencies g p bit := by
  cases phase
  · exact fun _ m => List.mem_append_left _ m
  · exact fun _ m => List.mem_append_right _ m

def reached (key : Nat) (facts : Facts) :=
  ∀ i, p.inside i → (key,facts i) ∈ live g p (g.index p i)

theorem initial : reached g p (g.id false g.evaluation.code.entry) (fun _ => .uninitialized) := by
  rw [Pair.first]
  exact fun _ _ => (mark_spec ..).1 List.mem_cons_self

def afterBlock (p : Range) (facts : Facts) (b : Block w) : Facts :=
  fun i => walk i (ops (script p b.instructions)) (facts i)

variable {p} {phase : Bool} {facts : Facts} {b : Block (g.unit phase).code.width}

theorem follow (hit : (g.unit phase).code.blocks pc = some b)
    (seen : reached g p (g.id phase pc) facts) {dest} (edge : dest ∈ g.next phase pc) :
    reached g p dest (afterBlock p facts b) := by
  intro i hi
  have markRow := recorded g p phase (g.index p i)
    (FiniteUnit.rows_subset hit (row g p phase (g.index p i))
      (List.mem_map_of_mem (enumerated (facts i))))
  have close := (mark_spec .onPush _ _).2.1.row markRow (seen i hi)
  unfold afterBlock
  rw [← (uniform g hi (included g phase hit) (facts i)).1]
  exact close (List.mem_map_of_mem edge)
#print axioms recorded
#print axioms initial
#print axioms follow
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (g : Pair) (p : Range)

def atPoint (phase : Bool) (pc : Nat) (b : Block (g.unit phase).code.width) (i : Nat) :=
  let operations := ops (script p b.instructions)
  flags.all fun state =>
    if (g.id phase pc,state) ∈ live g p i then
      ready i operations state &&
        (!(g.next phase pc).isEmpty || decide (walk i operations state ≠ .pending))
    else true

def rowOK (phase : Bool) (pc : Nat) (b : Block (g.unit phase).code.width) :=
  (script p b.instructions).all RoundTrip.Action.legal &&
    (p.off :: g.cuts p).all (atPoint g p phase pc b)

def phaseOK (phase : Bool) :=
  ((g.unit phase).rows fun pc b => [rowOK g p phase pc b]).all id

def accepts := phaseOK g p false && phaseOK g p true

structure Checked (phase : Bool) (pc : Nat)
    (b : Block (g.unit phase).code.width) (f : Facts) : Prop where
  legal : (script p b.instructions).all RoundTrip.Action.legal
  ready : ∀ i, p.inside i → RoundTrip.ready i (ops (script p b.instructions)) (f i)
  done : g.next phase pc = [] → ∀ i, p.inside i → afterBlock p f b i ≠ .pending

variable {g p} {phase : Bool} {f : Facts} {b : Block (g.unit phase).code.width}

theorem checked (ok : accepts g p) (hit : (g.unit phase).code.blocks pc = some b)
    (seen : reached g p (g.id phase pc) f) : Checked g p phase pc b f := by
  have good : phaseOK g p phase := by
    obtain ⟨ev,ap⟩ := Bool.and_eq_true_iff.mp ok
    cases phase <;> assumption
  have pass : rowOK g p phase pc b := List.all_eq_true.mp good _
    (FiniteUnit.rows_subset hit (fun pc b => [rowOK g p phase pc b]) List.mem_cons_self)
  obtain ⟨legal,all⟩ := Bool.and_eq_true_iff.mp pass
  have point (i : Nat) (hi : p.inside i) :
      ready i (ops (script p b.instructions)) (f i) ∧
      (g.next phase pc = [] → afterBlock p f b i ≠ .pending) := by
    have test := List.all_eq_true.mp all _ (representative g hi).1
    have per := List.all_eq_true.mp test _ (enumerated (f i))
    obtain ⟨walkEq,readyEq⟩ := uniform g hi (included g phase hit) (f i)
    simp only [if_pos (seen _ hi),walkEq,readyEq,Bool.and_eq_true] at per
    exact ⟨per.1,fun done => by simpa [done,afterBlock] using per.2⟩
  exact ⟨legal,fun i hi => (point i hi).1,fun done i hi => (point i hi).2 done⟩
#print axioms checked
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

/-- Reuse identical local block numbers. Only a normal return from the
    evaluator is wired to the application. -/
private def width (_ : Nat) := 8
private def single (xs : List (Instruction width)) (error : Bool) : FiniteUnit where
  code := ⟨width,fun _ => false,17,fun pc =>
    if pc = 17 then some ⟨[],xs,if error then .error 17 else .ret⟩ else none⟩
  keys := [17]
  covers := by
    intro pc b hit
    simp only at hit
    split at hit <;> simp_all
  valid := by
    apply FiniteUnit.valid_of_blocks
    · exact ⟨⟨[],xs,if error then .error 17 else .ret⟩,by simp⟩
    intro pc b hit e m
    simp only at hit
    split at hit
    · cases hit
      cases error <;> contradiction
    · contradiction

private def regions : EventGraph.Layout where
  working x := x == 2
  stable x := x == 1
  sparse x := x == 3
  object _ := 8
  limit := 255
  distinct := by intro x; simp_all
  separate := by intro x; simp_all

private def low : Instruction width := .store 2 0 4 0 (by decide)
private def high : Instruction width := .store 2 4 4 0 (by decide)
private def seed : Instruction width := .commit 1 2 0 8 []
private def old : Instruction width := .load 0 1 0
private def publish : Instruction width := .commit 2 1 0 8 []

private def test (ev ap : List (Instruction width)) (firstError lastError : Bool := false) :=
  accepts ⟨regions,single ev firstError,single ap lastError⟩ ⟨2,1,0,8,by decide⟩

#guard test [low,high] [publish]
#guard test [seed,low] [publish,old]
#guard !(test [low] [publish])
#guard !(test [seed,high] [old,publish])
#guard !(test [seed,high] [publish] true false)
#guard !(test [seed,low] [] false true)
#guard test [seed,low] [publish] false true
#guard !(test [seed,low] [.commit 2 1 2 6 []])
end Optimizer.Sir.Execution.Parallel.Dense
