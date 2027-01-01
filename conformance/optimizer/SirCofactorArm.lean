import SirCofactor

namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate
variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag four : Bool}

/-- One iteration of build_same_predicate_arm, with fresh IDs and
    liveness supplied by the plan. No semantic premise on a replacement
    instruction is accepted. Both arms must reproduce the same source. -/
inductive Step (w : Nat → Nat) (sg : Nat → Bool) (c : Context) (flag : Bool) (tab : Table) where
  | skip (d : Nat) (i : Instruction w) (pure : Schedule.movable i)
      (defines : (info i).dst = some d)
      (inside : Private c d) (unused : ¬ Knows c tab d)
  | copy (d a : Nat) (p : Producer (w d)) (inside : Private c d) (fresh : Fresh c tab a)
      (ty : Typed w sg d a) (ready : ∀ x ∈ p.inputs, Knows c tab x)
  | mux (d y n : Nat) (inside : Private c d) (yes : Typed w sg d y) (no : Typed w sg d n)
      (ready : Knows c tab (if flag then y else n))
  | gate (d : Nat) (g : Gate w sg c d) (inside : Private c d)
      (yes : flag = true → Knows c tab g.payload)
      (no : flag = false → ∃ z, c.zero = some z ∧ Typed w sg d z)

namespace Step
open Projected.Specialize
variable (step : Step w sg c flag tab)

def source : Instruction w :=
  match step with
  | .skip _ i .. => i
  | .copy d _ p .. => p.inst id d rfl
  | .mux d y n _ yes no _ => .localOp (.mux d c.cond y n yes.1 no.1)
  | .gate _ g .. => g.inst

def emit : Code w :=
  match step with
  | .copy _ a p _ _ ty _ => [p.inst (resolve tab) a ty.1.symm]
  | _ => []

def next : Table :=
  match step with
  | .skip .. => tab
  | .copy d a .. => Projected.Specialize.insert (d,a) :: tab
  | .mux d y n .. => (d,resolve tab (Projected.Specialize.source (arm flag) (y,n))) :: tab
  | .gate d g .. =>
    let args := if g.swap then (g.payload,c.cond) else (c.cond,g.payload)
    (d,if arm flag then resolve tab (other g.swap args) else c.zero.getD 0) :: tab

theorem sound (h : Link sg c flag tab s t) :
    ∃ l r, execute four sg step.source s = ([],l,none) ∧
      body four sg step.emit t = ([],r,none) ∧ Link sg c flag step.next l r := by
  cases step with
  | skip d i pure defines hidden unused =>
    have one : Schedule.Assignment i d := by
      cases Schedule.shape pure with
      | assign h =>
        obtain rfl := Option.some.inj (h.dst.symm.trans defines)
        exact h
      | store => contradiction
    exact ⟨_,t,one.one four sg s,rfl,h.skip hidden unused _⟩
  | copy d a p inside fresh ty ready =>
    obtain ⟨l,r,left,right,both⟩ := p.clone (four := four) h inside fresh ty ready
    simp only [next,clone_binding]
    exact ⟨l,r,left,by simp only [emit,body,right,List.append_nil],both⟩
  | mux d y n inside yes no ready =>
    simp only [source,execute,Sir.step,h.test.select,emit,body,next,selected_arm,selected_value]
    cases flag
    · exact ⟨_,t,rfl,rfl,h.use inside no ready⟩
    · exact ⟨_,t,rfl,rfl,h.use inside yes ready⟩
  | gate d g inside yes no =>
    have actual : other g.swap (if g.swap then (g.payload,c.cond) else (c.cond,g.payload)) =
        g.payload := by cases b : g.swap <;> simp [selected_input]
    simp only [source,g.eval h,emit,body,next,selected_arm,actual]
    cases flag
    · obtain ⟨z,eq,ty⟩ := no rfl
      rw [eq]
      exact ⟨_,t,rfl,rfl,h.zero_use inside eq ty⟩
    · exact ⟨_,t,rfl,rfl,h.use inside g.data (yes rfl)⟩

#print axioms sound
end Step
end Optimizer.Sir.Execution.Cofactor

namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate
variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag four : Bool}

/-- For a simultaneous jump all arguments come from t, including
    those whose source name is also a destination parameter. -/
theorem send (s t acc : Frame w) (live : Live) (xs : List Nat)
    (eq : ∀ x ∈ xs, val s x = val t (resolve tab x))
    (same : acc.world = s.world) (outside : ∀ r, live r → r ∉ xs → acc.regs r = s.regs r) :
    ∃ r, transfer t xs (xs.map (resolve tab)) acc = some r ∧ Agree live r s := by
  induction xs generalizing acc with
  | nil => exact ⟨acc,rfl,same,fun x m => outside x m (by simp)⟩
  | cons x xs ih =>
    obtain ⟨width,_⟩ := Value.mk.inj (eq x List.mem_cons_self)
    have cast : (width.symm ▸ t.regs (resolve tab x) : Word (w x)) = s.regs x := by
      exact eq_of_heq ((Value.mk.inj ((promote _ width.symm).trans
        (eq x List.mem_cons_self).symm)).2)
    simp only [List.map_cons,transfer,width.symm,↓reduceDIte,cast]
    apply ih (write id acc x (s.regs x)) (fun r m => eq r (List.mem_cons_of_mem _ m)) same
    intro r m rest
    by_cases ne : x = r
    · subst r; simp [write]
    · simp [write,ne,outside r m (by simp [Ne.symm ne,rest])]

inductive Arm (w : Nat → Nat) (sg : Nat → Bool) (c : Context) (flag : Bool) : Table → Type where
  | done {tab : Table} (all : ∀ d ∈ c.outputs, d ∈ tab.map Prod.fst) : Arm w sg c flag tab
  | more {tab : Table} (head : Step w sg c flag tab) (tail : Arm w sg c flag head.next) :
      Arm w sg c flag tab

namespace Arm
variable (p : Arm w sg c flag tab)

def original {tab : Table} (p : Arm w sg c flag tab) : Code w :=
  match p with
  | .done .. => []
  | .more h tl => h.source :: tl.original

def code {tab : Table} (p : Arm w sg c flag tab) : Code w :=
  match p with
  | .done .. => []
  | .more h tl => h.emit ++ tl.code

def args {tab : Table} (p : Arm w sg c flag tab) : List Nat :=
  match p with
  | .done .. => c.outputs.map (resolve tab)
  | .more _ tl => tl.args

theorem sound (h : Link sg c flag tab s t) :
    ∃ l r z, body four sg p.original s = ([],l,none) ∧
      body four sg p.code t = ([],r,none) ∧
      transfer r c.outputs p.args r = some z ∧ Agree c.live z l := by
  induction p generalizing s t with
  | done all =>
    obtain ⟨z,ok,same⟩ := send (tab := _) s t t c.live c.outputs
      (fun r m => h.regs r (.inr (all r m))) h.world.symm
      (fun r m n => (h.fixed m n).symm)
    exact ⟨s,t,z,rfl,rfl,ok,same⟩
  | more step rest ih =>
    obtain ⟨l,r,left,right,next⟩ := step.sound (four := four) h
    obtain ⟨x,y,z,hx,hy,hz,close⟩ := ih next
    refine ⟨x,y,z,?_,?_,hz,close⟩
    · simp only [original,body,left,hx,List.nil_append]
    · simp only [code,body_append,right,hy,List.nil_append]

#print axioms sound
end Arm
#print axioms send
end Optimizer.Sir.Execution.Cofactor

namespace Optimizer.Sir.Execution.Cofactor
open Dce Predicate
variable {w : Nat → Nat} {sg : Nat → Bool} {c : Context} {tab : Table}
  {s t : Frame w} {d r a : Nat} {flag four : Bool}
open IndexedStore

/-- Clear witnesses available at the head of the segment. -/
inductive Prepare (w : Nat → Nat) (live : Live) (four : Bool) : List Nat → Type where
  | nil : Prepare w live four []
  | add {keys : List Nat} (prev : Prepare w live four keys) (d : Nat)
      (q : Selector w d) (ok : q.allowed four)
      (read : ∀ r ∈ SSA.required q.inst, live r) : Prepare w live four (d :: keys)

namespace Prepare
variable {live : Live} {keys : List Nat}

def code {ks : List Nat} : Prepare w live four ks → Code w
  | .nil => []
  | .add prev _ q .. => prev.code ++ [q.inst]

theorem run (p : Prepare w live four keys)
    (h : FrameLink (fun r => live r) s t) (sg : Nat → Bool) :
    ∃ l r, body four sg p.code s = ([],l,none) ∧
      body four sg p.code t = ([],r,none) ∧
      FrameLink (fun r => live r) l r ∧ ∀ x ∈ keys, Plane.Clear (l.regs x) := by
  induction p with
  | nil => exact ⟨s,t,rfl,rfl,h,by simp⟩
  | add prev d q ok read ih =>
    obtain ⟨l,r,left,right,link,known⟩ := ih
    obtain ⟨x,hx,z⟩ := q.ready_in four ok l sg
    obtain ⟨y,hy,_⟩ := q.ready_in four ok r sg
    have explicit : (info q.inst).readsAll = false := by cases q <;> rfl
    have same := (link.step (i := q.inst) read explicit four sg).2.2
    rw [hx,hy] at same
    refine ⟨x,y,?_,?_,same.sub (fun _ m => .inl m),?_⟩
    · simp only [code,body_append,left,body,hx,List.nil_append]
    · simp only [code,body_append,right,body,hy,List.nil_append]
    intro i m
    rcases List.mem_cons.mp m with rfl | old
    · exact z
    by_cases eq : d = i
    · subst i; exact z
    have dst : (info q.inst).dst = some d := by cases q <;> rfl
    have keep := keeps four sg l q.inst explicit (r := i) (by simp [dst,eq])
    rw [hx] at keep
    exact (show x.regs i = l.regs i from eq_of_heq (Value.mk.inj keep).2).symm ▸ known i old

#print axioms run
end Prepare

def Context.side (c : Context) (flag : Bool) :=
  {c with zero := if flag then none else c.zero}

/-- A single pure zero for all implicit false arms. Its definition is
    placed before the edge computations with a fresh, private ID. -/
def init (w : Nat → Nat) (c : Context) : Code w :=
  match c.zero with
  | none => []
  | some z => [.imm z ⟨BitVec.ofNat _ Projected.Specialize.literal,0⟩]

theorem start (h : FrameLink (fun r => c.live r) s t)
    (m : Matches flag (s.regs c.cond)) (clear : ∀ r ∈ c.clear, Plane.Clear (s.regs r))
    (free : ∀ z, c.zero = some z → ¬ c.live z) (four : Bool) (sg : Nat → Bool) :
    ∃ r, body four sg (init w (c.side flag)) t = ([],r,none) ∧
      Link sg (c.side flag) flag [] s r := by
  have make (r : Frame w) (h : FrameLink (fun i => c.live i) s r) (z : Blank (c.side flag) r) :
      Link sg (c.side flag) flag [] s r := by
    refine ⟨h.world,?_,fun _ _ => rfl,by simp,m,clear,z⟩
    intro i e
    have live : c.live i := by simpa [Knows,Context.side] using e
    exact congrArg (Value.mk _) (h.regs i live)
  cases eq : (c.side flag).zero with
  | none => exact ⟨t,by simp [init,eq,body],make t h (by simp [Blank,eq])⟩
  | some z =>
    have fresh : ¬ c.live z := by
      cases flag <;> simp [Context.side] at eq
      exact free _ eq
    refine ⟨write id t z ⟨0,0⟩,?_,make _ (Branchify.Test.scratch h _ fresh) ?_⟩
    · cases four <;> simp [init,eq,body,execute,Projected.Specialize.shared_zero]
    · simp [Blank,eq,write]

#print axioms start
end Optimizer.Sir.Execution.Cofactor
