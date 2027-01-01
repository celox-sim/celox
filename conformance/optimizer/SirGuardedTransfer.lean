import SirFan
import SirIndexed
import SirSpeculation

/- The same-predicate pass routes a group of live outputs together.
   This is the transfer at the region boundary, with any common code
   already executed in the predecessor. -/
namespace Optimizer.Sir.Execution.GuardedRegion
open Diamond Predicate
variable {w : Nat → Nat} {c : Nat} {xs : List (Choice w)} {flag : Bool}

def muxes (c : Nat) (xs : List (Choice w)) : Code w :=
  xs.map fun x => .localOp (.mux x.out c x.yes x.no x.hy x.hn)

def Independent (c : Nat) (xs : List (Choice w)) : Prop :=
  (∀ x ∈ xs, x.out ≠ c) ∧
    xs.Pairwise (fun x y => x.out ≠ y.yes ∧ x.out ≠ y.no)

theorem widths (xs : List (Choice w)) (flag : Bool) :
    (outs xs).map w = (srcs flag xs).map w := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    change w x.out :: (outs xs).map w = w (x.src flag) :: (srcs flag xs).map w
    rw [x.fit,ih]

/-- Jump arguments read one snapshot. Each Mux in the old program
    reads the updated frame, which must agree on the remaining inputs. -/
theorem parallel (four : Bool) (h : Independent c xs) (before acc : Frame w)
    (test : Matches flag (acc.regs c))
    (reads : ∀ x ∈ xs, acc.regs (x.src flag) = before.regs (x.src flag))
    (sg : Nat → Bool) :
    ∃ t, transfer before (outs xs) (srcs flag xs) acc = some t ∧
      body four sg (muxes c xs) acc = ([],t,none) := by
  induction xs generalizing acc with
  | nil => exact ⟨_,rfl,rfl⟩
  | cons x xs ih =>
    obtain ⟨left,rest⟩ := List.pairwise_cons.mp h.2
    have ne := h.1 x List.mem_cons_self
    let next := write id acc x.out (x.fit flag ▸ before.regs (x.src flag))
    have test' : Matches flag (next.regs c) := by simpa [next,write,ne] using test
    have inputs : ∀ y ∈ xs, next.regs (y.src flag) = before.regs (y.src flag) := by
      intro y m
      obtain ⟨yes,no⟩ := left y m
      have untouched : x.out ≠ y.src flag := by cases flag <;> assumption
      simpa [next,write,untouched] using reads y (List.mem_cons_of_mem _ m)
    obtain ⟨t,send,run⟩ :=
      ih ⟨fun y m => h.1 y (List.mem_cons_of_mem _ m),rest⟩ next test' inputs
    refine ⟨t,?_,?_⟩
    · simp only [outs,srcs,List.map_cons,transfer,x.fit,↓reduceDIte]
      exact send
    · have same := reads x List.mem_cons_self
      have one : execute four sg (.localOp (.mux x.out c x.yes x.no x.hy x.hn)) acc =
          ([],next,none) := by
        unfold next
        rw [← same]
        cases flag <;> simp [execute,Sir.step,test.select,Choice.src,pick]
      simp only [muxes,List.map_cons,body,one]
      exact run

#print axioms widths
#print axioms parallel
end Optimizer.Sir.Execution.GuardedRegion

namespace Optimizer.Sir.Execution.GuardedRegion
open Diamond Predicate Process
variable {u : FiniteUnit}

structure Plan (u : FiniteUnit) where
  pc : Nat
  params : List Nat
  pre : Code u.code.width
  tail : Code u.code.width
  term : Terminator
  cond : Nat
  selector : IndexedStore.Selector u.code.width cond
  choices : List (Choice u.code.width)
  independent : Independent cond choices
  found : u.code.blocks pc = some
    ⟨params,pre ++ ((selector.inst :: muxes cond choices) ++ tail),term⟩
  join : Nat
  free : ∀ i ∈ u.keys, i < join

namespace Plan
variable (p : Plan u)

def edge (side : Bool) : Edge :=
  ⟨if Projected.Routes.branch side then p.join+1 else p.join+2,[]⟩

def branch := Terminator.branch p.cond (p.edge true) (p.edge false)
def fan : Fan u where
  pc := p.pc
  params := p.params
  pre := p.pre
  expression := p.selector.inst :: muxes p.cond p.choices
  tail := p.tail
  term := p.term
  found := p.found
  decision := [p.selector.inst]
  route := p.branch
  merge := p.join
  fresh := p.free
  later := by
    intro e m
    simp [branch,edge,Projected.Routes.region_targets,successors] at m
    rcases m with rfl | rfl <;> simp
  outputs := outs p.choices
  args := fun i => srcs (Projected.Routes.cofactor (i == p.join+1)) p.choices
  fit := fun _ _ => widths _ _

theorem routes (four : Bool) (ok : p.selector.allowed four) : p.fan.Routes four := by
  intro s
  obtain ⟨v,read,known⟩ := p.selector.ready_in four ok s u.code.signed
  let flag := decide ((v.regs p.cond).payload ≠ 0)
  have fact : Matches flag (v.regs p.cond) := ⟨known,rfl⟩
  obtain ⟨t,send,run⟩ := parallel four p.independent v v fact (fun _ _ => rfl) u.code.signed
  let target := if flag then p.join+1 else p.join+2
  refine ⟨v,t,⟨target,[]⟩,?_,?_,?_,?_⟩
  · simp [fan,body,read]
  · simp [fan,branch,edge,Projected.Routes.region_targets,choose,target,flag]
    split <;> rfl
  · have hit : (target == p.join+1) = flag := by unfold target; cases flag <;> simp
    simp only [fan,Projected.Routes.region_arms,hit]
    exact send
  · simp only [fan,body,read,run,List.nil_append]

def apply (four : Bool) (legal : SSA.Valid u) : Expansion.Edit four ⟨u,legal⟩ :=
  if ok : p.selector.allowed four
    then Expansion.commit p.fan legal (p.routes four ok)
    else Expansion.keep ⟨u,legal⟩
end Plan

abbrev Policy (α : Type) := α → ∀ u, Option (Plan u)

def action {α : Type} {four : Bool} (policy : Policy α) : Expansion.Action α four := fun a u =>
  match policy a u.val with
  | some p => p.apply four u.property
  | none => Expansion.keep u

#print axioms Plan.routes
#print axioms Plan.apply
#print axioms action
end Optimizer.Sir.Execution.GuardedRegion

namespace Optimizer.Sir.Execution
/-- A one-block input for executable checks on the generated CFG. -/
def straightLine {w : Nat → Nat} (params : List Nat) (xs : Code w) : FiniteUnit where
  code := ⟨w,fun _ => false,0,fun i => if i = 0 then some ⟨params,xs,.ret⟩ else none⟩
  keys := [0]
  covers := by
    intro i b hb
    simp only at hb
    split at hb <;> simp_all
  valid := by
    apply FiniteUnit.valid_of_blocks
    · exact ⟨_,rfl⟩
    intro pc b hb e he
    simp only at hb
    split at hb
    · cases hb
      contradiction
    · contradiction

namespace GuardedRegion.Examples
open Diamond

private def w (i : Nat) := if i < 2 then 1 else 65
private def selector : IndexedStore.Selector w 1 := .convert 0 rfl
private def pairs : List (Choice w) :=
  [⟨2,3,5,rfl,rfl⟩,⟨4,2,6,rfl,rfl⟩,⟨3,4,7,rfl,rfl⟩]
private def tail : Code w := [.runtimeEvent 11 [5,6,7]]
private def unit := straightLine [0,2,3,4] (selector.inst :: muxes 1 pairs ++ tail)

private def plan : Plan unit where
  pc := 0
  params := [0,2,3,4]
  pre := []
  tail := tail
  term := .ret
  cond := 1
  selector := selector
  choices := pairs
  independent := by
    change Independent (w := w) 1 pairs
    simp [Independent,pairs]
  found := rfl
  join := 1
  free := by simp [unit,straightLine]

private theorem legal : SSA.Valid unit := SSA.check_iff.mp (by decide +kernel)

theorem split (four : Bool) : (plan.apply four legal).result.val.keys.length = 4 := by
  cases four <;> decide +kernel

theorem keeps_values (four : Bool) : plan.fan.Routes four := plan.routes four rfl

theorem rejects_masked_load :
    !(IndexedStore.Selector.small (w := w) (x := 1) 0 0 (by decide)).allowed true := rfl

#print axioms rejects_masked_load

#print axioms split
#print axioms keeps_values
end GuardedRegion.Examples
end Optimizer.Sir.Execution
