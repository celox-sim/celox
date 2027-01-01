import SirCofactorArm
import SirGuardedTransfer

namespace Optimizer.Sir.Execution.Cofactor
open Predicate Process
variable {u : FiniteUnit} {four : Bool}

structure Plan (u : FiniteUnit) (four : Bool) where
  c : Context
  one : u.code.width c.cond = 1
  control : c.live c.cond
  proven : c.cond ∈ c.clear
  prepare : Prepare u.code.width c.live four c.clear
  test : Branchify.Test u.code.width c.cond
  spare : ∀ r ∈ SSA.written test.code, ¬ c.live r
  blank : ∀ z, c.zero = some z → ¬ c.live z
  arm : ∀ flag, Arm u.code.width u.code.signed (c.side flag) flag []
  segment : Code u.code.width
  common : ∀ flag, (arm flag).original = segment
  site : Segment u (prepare.code ++ segment)
  join : Nat
  free : ∀ i ∈ u.keys, i < join

namespace Plan
open Projected.Routes
variable (p : Plan u four)

def branchId (flag : Bool) := p.join + (if flag then 1 else 2)

def edge (flag : Bool) : Edge := ⟨p.branchId (branch flag),[]⟩

def block (flag : Bool) : Block u.code.width :=
  let side := cofactor flag
  ⟨[],init _ (p.c.side side) ++ (p.arm side).code,
    .jump ⟨p.join,(p.arm side).args⟩⟩

theorem block_eq (flag : Bool) : p.block flag =
    ⟨[],init _ (p.c.side flag) ++ (p.arm flag).code,.jump ⟨p.join,(p.arm flag).args⟩⟩ := by
  unfold block
  rw [region_arms]

def graph : Subgraph u where
  original := p.prepare.code ++ p.segment
  site := p.site
  join := p.join
  fresh := p.free
  outputs := p.c.outputs
  start := p.prepare.code ++ p.test.code
  route := .branch p.test.out (p.edge true) (p.edge false)
  inside := [p.block true,p.block false]

theorem locate (flag : Bool) : p.graph.change.blocks (p.branchId flag) = some (p.block flag) := by
  cases flag
  · exact p.graph.at_offset (i := 1) rfl
  · exact p.graph.at_offset (i := 0) rfl

theorem choose_arm (flag : Bool) (s : Frame u.code.width)
    (m : Matches flag (s.regs p.test.out)) :
    finish p.graph.change p.graph.route s = .go (p.branchId flag) s := by
  refine p.graph.arrive ?_ (p.locate flag) rfl
  simp only [graph,edge,choose,region_targets,← m.2]
  split <;> simp_all

theorem execute_arm (flag : Bool) (s t : Frame u.code.width)
    (h : FrameLink (fun r => p.c.live r) s t)
    (m : Matches flag (s.regs p.c.cond))
    (known : ∀ r ∈ p.c.clear, Plane.Clear (s.regs r)) :
    ∃ l z, body four u.code.signed p.segment s = ([],l,none) ∧
      (lower four p.graph.change).runBlock (p.branchId flag) t = ([],.go p.join z) ∧
      Dce.Agree p.c.live z l := by
  obtain ⟨v,first,initial⟩ := start h m known p.blank four u.code.signed
  obtain ⟨l,r,z,src,run,send,same⟩ := (p.arm flag).sound (four := four) initial
  rw [p.common flag] at src
  refine ⟨l,z,src,p.graph.run (p.locate flag) (t := r) ?_ ?_,same⟩
  · simp only [p.block_eq,body_append,first,run,List.nil_append]
  · simp only [p.block_eq]
    exact p.graph.transfer_to rfl p.graph.merge send

theorem refines : p.graph.Refines p.c.live four := by
  intro t s same
  have link : FrameLink (fun r => p.c.live r) s t :=
    ⟨same.world.symm,fun r m => (same.regs r m).symm⟩
  obtain ⟨l,r,left,right,next,known⟩ := p.prepare.run link u.code.signed
  let flag := decide ((l.regs p.c.cond).payload ≠ 0)
  have m : Matches flag (l.regs p.c.cond) := ⟨known _ p.proven,rfl⟩
  obtain ⟨x,head,after,test⟩ := Branchify.Test.runs next p.control m p.spare four u.code.signed
  obtain ⟨a,b,source,path,close⟩ := p.execute_arm flag l x after m known
  exact ⟨a,b,x,p.branchId flag,x,
    by simp only [graph,body_append,left,source,List.nil_append],
    by simp only [graph,body_append,right,head,List.nil_append],
    p.choose_arm flag x test,.last path,close⟩

def apply (edge : p.graph.Boundary p.c.live) (legal : SSA.Valid u) : Expansion.Edit four ⟨u,legal⟩ :=
  p.graph.replace legal edge p.refines

#print axioms block_eq
#print axioms locate
#print axioms choose_arm
#print axioms execute_arm
#print axioms refines
#print axioms apply
end Plan

abbrev Policy (α : Type) (four : Bool) := α → ∀ u,
  Option (GuardedRegion.Plan u ⊕ {p : Plan u four // p.graph.Boundary p.c.live})

def action {α : Type} (policy : Policy α four) : Expansion.Action α four := fun a u =>
  match policy a u.val with
  | none => Expansion.keep u
  | some (.inl p) => p.apply four u.property
  | some (.inr ⟨p,ok⟩) => p.apply ok u.property

#print axioms action
end Optimizer.Sir.Execution.Cofactor

namespace Optimizer.Sir.Execution.Cofactor.Examples

/- A signed Mux feeds a widening Ident. An explicit AND and an
   implicit logical AND in the other order share the predicate. -/
private def w (r : Nat) :=
  if r ∈ [4,5,6,14] then 8 else if r ∈ [7,8,9] then 16 else 1
private def sg (r : Nat) := [4,5,6].contains r
private def c : Context where
  live := fun r => [0,1,2,3,4,5,7,10,11].contains r
  outputs := [7,10,11]
  clear := [1,3]
  cond := 1
  zero := some 12

private def setup : Prepare w c.live true c.clear :=
  .add (.add .nil 3 (.convert 2 rfl) rfl (by intro x m; cases List.mem_singleton.mp m; rfl))
    1 (.convert 0 rfl) rfl (by intro x m; cases List.mem_singleton.mp m; rfl)

private def g (flag : Bool) (d : Nat) (one : w d = 1) (sign : sg d = false)
    (swap : Bool) : Gate w sg (c.side flag) d where
  logic := swap
  swap := swap
  payload := 3
  control := ⟨one.symm,sign.symm⟩
  data := ⟨one.symm,sign.symm⟩
  one := one
  known := by simp [Context.side,c]

private def arms (flag : Bool) : Arm w sg (c.side flag) flag [] := by
  refine .more (.mux 6 4 5 ?_ ⟨rfl,rfl⟩ ⟨rfl,rfl⟩ ?_)
    (.more (.copy 7 (if flag then 8 else 9) (.ident 6) ?_ ?_ ?_ ?_)
      (.more (.gate 10 (g flag 10 rfl rfl false) ?_ ?_ ?_)
        (.more (.gate 11 (g flag 11 rfl rfl true) ?_ ?_ ?_) (.done ?_))))
  · simp [Private,c,Context.side]
  · cases flag <;> exact .inl rfl
  · simp [Private,c,Context.side]
  · cases flag <;> simp [Fresh,Step.next,c,Context.side,resolve,
      Projected.Specialize.selected_arm,Projected.Specialize.selected_value]
  · cases flag <;> exact ⟨rfl,rfl⟩
  · simp [Producer.inputs,Knows,Step.next]
  · simp [Private,c,Context.side]
  · exact fun _ => .inl rfl
  · rintro rfl; exact ⟨12,rfl,rfl,rfl⟩
  · simp [Private,c,Context.side]
  · exact fun _ => .inl rfl
  · rintro rfl; exact ⟨12,rfl,rfl,rfl⟩
  · simp [Context.side,c,Step.next,Projected.Specialize.clone_binding]

private def tail : Code w := [.runtimeEvent 0 [7,10,11]]
private def single := straightLine [0,2,4,5] ((setup.code ++ (arms true).original) ++ tail)
private def unit : FiniteUnit :=
  ⟨{single.code with signed := sg},single.keys,single.covers,single.valid⟩

private def plan : Plan unit true where
  c := c
  one := rfl
  control := rfl
  proven := List.mem_cons_self
  prepare := setup
  test := .raw rfl
  spare := by simp [Branchify.Test.code,SSA.written]
  blank := by simp [c]
  arm := arms
  segment := (arms true).original
  common := by intro b; cases b <;> rfl
  site := ⟨0,[0,2,4,5],[],tail,.ret,rfl⟩
  join := 1
  free := by intro i m; cases List.mem_singleton.mp m; decide

private theorem edge : plan.graph.Boundary plan.c.live := by
  constructor
  · intro j m; contradiction
  · intro j m
    obtain rfl := List.mem_singleton.mp m
    constructor
    · change _ → ∀ r ∈ [7,10,11], c.live r
      simp [c]
    · intro h; contradiction
  · intro i b hb ne
    have mem := unit.covers _ _ hb
    exact False.elim (ne (List.mem_singleton.mp mem))
  · intro i b hb
    have mem := unit.covers _ _ hb
    obtain rfl := List.mem_singleton.mp mem
    have eq := Option.some.inj (hb.symm.trans plan.site.found)
    subst b; intro r m; contradiction

private theorem valid : SSA.Valid unit := SSA.check_iff.mp (by decide +kernel)

theorem committed : (plan.apply edge valid).result.val.keys.length = 4 := by decide +kernel

theorem shared : (arms false).args = [9,12,12] ∧ (arms false).code.length = 1 ∧
    (arms true).args = [8,3,3] := by decide +kernel

theorem signed_guard : w 6 = w 14 ∧ ¬ Typed w sg 6 14 := ⟨rfl,by simp [Typed,sg]⟩

#print axioms committed
#print axioms shared
#print axioms signed_guard
end Optimizer.Sir.Execution.Cofactor.Examples
