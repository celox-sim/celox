import SirRegisterShift

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

/-- A single description of each call is used for both the selection
    window and the trial. Missing effects on a call mean unknown state. -/
abbrev Info := (a : Annotated) → Instruction a.unit.code.width → Option Targets.Call

variable (l : Rewrite.Layout) (info : Info)

def effects : Access.Effects := fun a ins =>
  match Targets.project (info a) ins with
  | .effect opt => opt.map fun call => call.reads ++ call.writes
  | _ => some []

variable (ev ap : Annotated)

def pair : Pair := ⟨l.toGraph, ev.unit, ap.unit⟩

def analysis : Targets.Analysis :=
  let g := pair l ev ap
  ⟨g.graph.program.model.hazards, Undefined.hazards (Undefined.Sites.program l g)⟩

def code := Targets.code ev.unit (info ev) ++ Targets.code ap.unit (info ap)

def remove (xs : List Targets.Site) :=
  Targets.survives l (Targets.selected l Projected.Working.partialEvent xs (analysis l ev ap)) xs

def trial : Rewrite.Trial := fun a b => remove l a b (code info a b)

/-- Carry out the register shifts before taking the publication view.
    The block offset and the number and sparsity of registers are arbitrary. -/
def shifted (regs : List Nat) :=
  let left := Relocation.rows ev.unit (info ev) 0 0
  let right := Relocation.rows ap.unit (info ap) (Projected.Merge.bound regs)
    (Projected.Merge.bound ev.unit.keys)
  (left ++ right).map Relocation.site

theorem on_pair (regs : List Nat) :
    shifted info ev ap regs = code info ev ap := by
  simp [shifted,code,Relocation.recovered]

theorem from_renamed (regs : List Nat) :
    remove l ev ap (shifted info ev ap regs) = trial l info ev ap := by
  rw [on_pair]; rfl

theorem in_application {ins} (m : ins ∈ Access.code ap.unit) :
    Targets.project (info ap) ins ∈ code info ev ap :=
  List.mem_append_right _ (List.mem_map_of_mem m)

#print axioms on_pair
#print axioms from_renamed
#print axioms in_application
end Optimizer.Sir.Execution.Parallel.Trial

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Info) (k : Kernel Annotated)

def chosen := decides l (effects info) k (trial l info)

def publish := Dense.publish l (effects info) (trial l info)

theorem candidate (hit : chosen l info k i obj) :
    Access.candidate l.toGraph (effects info) obj k i :=
  Rewrite.decisions _ _ _ _ _ _ hit

variable {ev ap : Lane Annotated}

theorem choice (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    chosen l info k i obj ↔ Access.candidate l.toGraph (effects info) obj k i ∧
      trial l info ev.unit ap.unit obj = false := by
  simp [chosen,decides,Rewrite.decision,Rewrite.choose,Projected.Lanes.Window.left,
    Projected.Lanes.Window.right,Access.part,x,y]

theorem entries (hit : chosen l info k i obj) :
    ∃ ev ap, k.evaluations[i]? = some ev ∧ k.applications[i]? = some ap ∧
      Access.publishes l.toGraph obj ap ∧ trial l info ev.unit ap.unit obj = false := by
  obtain ⟨⟨ev,x,_⟩,⟨ap,y,mem⟩,_⟩ := Access.sides _ _ _ _ _ (candidate l info k hit)
  exact ⟨ev,ap,x,y,mem,((choice l info k x y).mp hit).2⟩

theorem identity (none : ∀ j obj, chosen l info k j obj = false) :
    Rewrite.publish l (effects info) k (trial l info) = k :=
  no_edit _ _ _ _ none

theorem unique (a : chosen l info k i obj) (b : chosen l info k j obj) : i = j :=
  Rewrite.unique_writer _ _ _ _ a b

#print axioms candidate
#print axioms choice
#print axioms entries
#print axioms identity
#print axioms unique
end Optimizer.Sir.Execution.Parallel.Trial

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

open RoundTrip Projected.Lanes.Window

variable (l : Rewrite.Layout) (p : Range)

theorem identifies {u : FiniteUnit} (stable : l.stable p.dst) (compatibleUnit : compatible l p u)
    {a b off n : Nat} (here : .commit a b off n [] ∈ Access.code u)
    (staged : EventGraph.staged l.toGraph a) (object : l.object a = l.object p.src) :
    a = p.src ∧ b = p.dst := by
  have keep : aligned l p (Action.decode p (Instruction.commit (width := u.code.width) a b off n [])) :=
    List.all_eq_true.mp compatibleUnit _ (List.mem_map_of_mem here)
  have chosenA : Rewrite.chosen l (Dense.select l p) a :=
    (Rewrite.chosen_iff l _ _).mpr ⟨staged,decide_eq_true object⟩
  have diff : a ≠ p.dst := fun h =>
    Bool.false_ne_true ((EventGraph.exclusive_region l.toGraph stable).symm.trans (h ▸ staged))
  by_cases notPair : a = p.src ∧ b = p.dst
  · exact notPair
  simp only [Action.decode,if_neg notPair] at keep
  simp [diff,aligned,Access.direct,chosenA] at keep

/-- Locate an actual publication in the application. A commit on
    another staged address of the same object cannot hide in Other. -/
theorem original {ap : Lane Annotated} (stable : l.stable p.dst) (agrees : compatible l p ap.unit.unit)
    (pub : Access.publishes l.toGraph (l.object p.src) ap) :
    ∃ n, .commit p.src p.dst 0 n [] ∈ Access.code ap.unit.unit := by
  obtain ⟨ins,m,yes⟩ := List.any_eq_true.mp pub
  cases ins <;> try contradiction
  case commit a b k n tr =>
    simp only [Access.publication,staticOffset,Bool.and_eq_true,beq_iff_eq,
      List.isEmpty_iff,and_assoc] at yes
    obtain ⟨rfl,staged,_,_,rfl,obj⟩ := yes
    obtain ⟨rfl,rfl⟩ := identifies l p stable agrees m staged obj
    exact ⟨_,m⟩

#print axioms identifies
#print axioms original
end Optimizer.Sir.Execution.Parallel.Trial

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Info) (p : Range)
variable (ev ap : Lane Annotated)

def eligible :=
  Targets.dense (Targets.inventory l Projected.Working.partialEvent
    (code info ev.unit ap.unit)) (l.object p.src)

/-- The selection bit is computed from exact source instructions,
    including the publication witnessed by the application map. -/
theorem absent (ok : Regions l p) (agrees : compatible l p ap.unit.unit)
    (pub : Access.publishes l.toGraph (l.object p.src) ap) :
    trial l info ev.unit ap.unit (l.object p.src) = false ↔
      eligible l info p ev ap ∧ Checks.keep l (endpoints l ev ap) p := by
  obtain ⟨n,m⟩ := original l p ok.stable agrees pub
  have mem : Targets.Site.commit p.src p.dst (.exact 0) n false ∈ code info ev.unit ap.unit :=
    in_application info ev.unit ap.unit m
  unfold trial remove
  rw [Targets.dense_iff_absent l ok.working ok.stable mem]
  simp only [Checks.keep,Projected.can_redirect,Bool.and_eq_true,Bool.not_eq_true']
  rfl

variable (k : Kernel Annotated)

theorem verdict (ok : Regions l p) (x : k.evaluations[i]? = some ev)
    (y : k.applications[i]? = some ap) (agrees : compatible l p ap.unit.unit) :
    chosen l info k i (l.object p.src) ↔
      Access.candidate l.toGraph (effects info) (l.object p.src) k i ∧
      eligible l info p ev ap ∧ Checks.keep l (endpoints l ev ap) p := by
  rw [choice l info k x y]
  apply and_congr_right
  intro c
  obtain ⟨_,⟨a,h,pub⟩,_⟩ := Access.sides _ _ _ _ _ c
  cases Option.some.inj (h.symm.trans y)
  exact absent l info p ev _ ok agrees pub

#print axioms absent
#print axioms verdict
end Optimizer.Sir.Execution.Parallel.Trial

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Info) (p : Range)
variable (k : Kernel Annotated) {ev ap : Lane Annotated}

theorem accepts (ok : Regions l p) (fits : p.off+p.bits ≤ l.limit)
    (hit : chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (left : Checks.wellFormed l p ev.unit.unit)
    (right : Checks.wellFormed l p ap.unit.unit) :
    Checks.Accepted l (endpoints l ev ap) p := by
  have agree := (Bool.and_eq_true_iff.mp right).2
  have reports := ((verdict l info p ev ap k ok x y agree).mp hit).2.2
  exact ⟨rfl,ok,fits,fun phase => by cases phase; exact left; exact right,reports⟩

theorem run (ok : Regions l p) (fits : p.off+p.bits ≤ l.limit)
    (summaries : ∀ a ∈ k.units, Access.Sound (effects info) a.unit)
    (scope : ∀ j o, chosen l info k j o → o = l.object p.src)
    (hit : chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (left : Checks.wellFormed l p ev.unit.unit)
    (right : Checks.wellFormed l p ap.unit.unit) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (Sequence.all four k) (Sequence.all four (Rewrite.publish l (effects info) k (trial l info))) :=
  Checks.compare l (effects info) p (trial l info) k scope hit x y summaries
    (accepts l info p k ok fits hit x y left right)

#print axioms accepts
#print axioms run
end Optimizer.Sir.Execution.Parallel.Trial

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

open RoundTrip

variable (l : Rewrite.Layout) (info : Info) (p : Range)

/-- A single private slot can recur in different kernels. In a
    kernel where the pass does nothing it must be private throughout.
    For each edit check the scope and local instruction discipline.
    Neither packed report is supplied by the caller. -/
structure Domain (k : Kernel Annotated) : Prop where
  summaries : ∀ a ∈ k.units, Access.Sound (effects info) a.unit
  scope : ∀ j o, chosen l info k j o → o = l.object p.src
  idle : (∀ j o, chosen l info k j o = false) → ∀ a ∈ k.units, clear (effects info) p a
  lanes : ∀ j ev ap, chosen l info k j (l.object p.src) →
    k.evaluations[j]? = some ev → k.applications[j]? = some ap →
    Checks.wellFormed l p ev.unit.unit ∧
      Checks.wellFormed l p ap.unit.unit

theorem certified (ok : Regions l p) (fits : p.off+p.bits ≤ l.limit)
    (k : Kernel Annotated) (h : Domain l info p k) :
    Certified l (effects info) p (trial l info) k := by
  by_cases none : ∀ j o, chosen l info k j o = false
  · exact .untouched none fun a m => ⟨h.summaries a m,h.idle none a m⟩
  obtain ⟨j,other,yes⟩ : ∃ j o, chosen l info k j o := by
    apply Classical.byContradiction
    intro reject
    exact none fun j o => Bool.eq_false_iff.mpr fun yes => reject ⟨j,o,yes⟩
  have hit : chosen l info k j (l.object p.src) := h.scope _ _ yes ▸ yes
  obtain ⟨ev,ap,x,y,_,_⟩ := entries l info k hit
  obtain ⟨left,right⟩ := h.lanes j ev ap hit x y
  exact .publish h.scope hit x y h.summaries
    (Checks.check_pair (accepts l info p k ok fits hit x y left right))

theorem all_inputs {V : Type} (view : Memory → V)
    (observes : ∀ m n, Dense.visible p m n → view m = view n)
    (ok : Regions l p) (fits : p.off+p.bits ≤ l.limit)
    (src : Program Annotated) (obs : inactive (effects info) p src.observe)
    (events : ∀ e k, src.events e = some k → Domain l info p k)
    (m : Memory) (inputs : List Input) (valid : Sequence.valid four src inputs) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m inputs =
      Execution.observe four view ((publish l info src).roots.map fun a => a.unit.code) m inputs :=
  Dense.all_inputs l (effects info) p (trial l info) view (Visibility.observes view observes)
    ok src obs (fun e k hit => certified l info p ok fits k (events e k hit)) m inputs valid

#print axioms certified
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Trial

namespace Optimizer.Sir.Execution.Parallel.Trial
open Optimization Dense
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {i j obj : Nat} {four : Bool}

/- Exercise the actual trial, including both fixed points, on the
    same error code and public value as the parallel regression. -/
namespace Cases

private def width (_ : Nat) := 8
private def entry (xs : List (Instruction width)) (fail : Bool) (lane : Nat := 2) : Lane Annotated :=
  let block : Block width := ⟨[],xs,if fail then .error 17 else .ret⟩
  let unit : FiniteUnit := {
    code := ⟨width,fun _ => false,0,fun pc => if pc = 0 then some block else none⟩
    keys := [0]
    covers := by intro pc b h; simp_all
    valid := by
      apply FiniteUnit.valid_of_blocks
      · exact ⟨block,rfl⟩
      intro pc b hit e m
      simp only at hit
      split at hit
      · cases hit; cases fail <;> contradiction
      · contradiction }
  ⟨lane,unit,⟨fun i => match i with
    | .effect .. => .call ⟨false,true⟩
    | _ => .other, by intro d args f h; contradiction⟩⟩

private def layout : Rewrite.Layout where
  working x := x == 2
  stable x := x == 1
  sparse x := x == 3
  object _ := 8
  limit := 255
  canonical _ := 1
  distinct := by intro x; simp_all
  separate := by intro x; simp_all
  already := by intro x; simp_all
  to_stable := by intro x; rfl
  to_object := by intro x; rfl

private def value : Instruction width := .imm 0 ⟨42,0⟩
private def write : Instruction width := .store 2 0 8 0 (by decide)
private def half : Instruction width := .store 2 0 4 0 (by decide)
private def old : Instruction width := .load 1 1 0
private def copy : Instruction width := .commit 2 1 0 8 []
private def seed : Instruction width := .commit 1 2 0 8 []

private def test (ev ap : List (Instruction width)) (evError apError : Bool := false) :=
  chosen layout (fun _ _ => none) ⟨[entry ev evError],[entry ap apError]⟩ 0 8

#guard test [value,write] [copy]
#guard test [value,seed,half] [copy,old]
#guard !test [value,half] [copy]
#guard !test [value,write] [old,copy]
#guard !test [value,write] [copy] true false
#guard test [value,write] [copy] false true
#guard !test [value,write] [.commit 2 1 0 8 [(1,0)]]

private def crossed (later earlier : Bool) :=
  let ev := entry [value,write] false
  let ap := entry [copy] false
  chosen layout (fun _ _ => none)
    ⟨[entry [] false 1,ev,entry [] later 3],[entry [] earlier 1,ap,entry [] false 3]⟩ 1 8

#guard crossed false false
#guard !crossed true false
#guard !crossed false true

end Cases

end Optimizer.Sir.Execution.Parallel.Trial
