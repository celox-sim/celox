import SirAlgebraic
import SirArithmetic
import SirInPlace
import SirJoinPredicate
import SirLogic
import SirRedirect
import SirSelection
import SirSpeculation

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

/-- The local plan classifies definitions by the arm that needs them.
    Only the registers outside this interface may differ at a block
    boundary, including new selector temporaries. -/
structure Split where
  arm : Nat → Option Bool
  visible : SSA.Set
  shared : ∀ r, visible r → arm r = none

namespace Split
variable {p : Split}

def side (p : Split) (i : Instruction w) := (info i).dst.bind p.arm
def head (p : Split) (xs : Code w) := xs.filter (fun i => (p.side i).isNone)
def taken (p : Split) (b : Bool) (xs : Code w) := xs.filter (fun i => p.side i == some b)
def live (p : Split) (b : Bool) : SSA.Set := fun d => p.visible d ∨ p.arm d = some b

structure Row (p : Split) (four : Bool) (sg : Nat → Bool) (i : Instruction w) (xs : Code w) : Prop where
  explicit : (info i).readsAll = false
  staying : p.side i = none → ∀ r ∈ required i, p.visible r
  delayed : ∀ b, p.side i = some b →
    (info i).effects = false ∧ Mobile four sg xs i ∧ ∀ r ∈ required i, p.live b r

def Safe (p : Split) (four : Bool) (sg : Nat → Bool) : Code w → Prop
  | [] => True
  | i::xs => p.Row four sg i xs ∧ p.Safe four sg xs

theorem private_dst (h : p.side i = some b) (dst : (info i).dst = some d) :
    p.arm d = some b ∧ ¬p.visible d := by
  rw [side,dst] at h
  have own : p.arm d = some b := h
  exact ⟨own, fun m => by have hit := p.shared d m; rw [hit] at own; contradiction⟩

theorem later (assign : Assignment i d) (h : Mobile four sg xs i)
    (endAt : (body four sg xs (execute four sg i s).2.1).2.1.world = t.world)
    (read : ∀ r ∈ required i, s.regs r = t.regs r) :
    (execute four sg i s).2.1.regs d = (execute four sg i t).2.1.regs d := by
  cases h with
  | op independent => exact independent _ assign.dst _ _ read
  | read dst a o quiet =>
    have eq := untouched quiet four sg (n := w dst) (execute four sg (.load dst a o) s).2.1
    have hd : dst = d := Option.some.inj assign.dst
    subst d
    rw [endAt] at eq
    change load t.world a o (w dst) = load s.world a o (w dst) at eq
    simp only [execute,eq,write,↓reduceDIte]

end Split

#print axioms Split.private_dst
#print axioms Split.later
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify.Split
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}
variable {p : Split}

theorem retained (ok : p.Safe four sg xs) (link : FrameLink p.visible s t) :
    ResultLink p.visible (body four sg xs s) (body four sg (p.head xs) t) := by
  induction xs generalizing s t with
  | nil => exact ⟨rfl,rfl,link⟩
  | cons i xs ih =>
    obtain ⟨row,rest⟩ := ok
    cases place : p.side i with
    | some b =>
      obtain ⟨d,h⟩ := Motion.assignment (row.delayed b place).1
      have hidden := (private_dst place h.dst).2
      have new : ∀ v, FrameLink p.visible (write id s d v) t := by
        refine fun v => ⟨link.world,?_⟩
        intro x seen
        have diff : d ≠ x := fun eq => hidden (eq.symm ▸ seen)
        simp [write,diff,link.regs _ seen]
      rw [body,h.one]
      simp only [head,List.filter_cons,place,Option.isNone_some,Bool.false_eq_true,↓reduceIte,
        List.nil_append]
      exact ih rest (new _)
    | none =>
      obtain ⟨events,stop,post⟩ := link.step (row.staying place) row.explicit four sg
      have next := post.sub (b := p.visible) (fun _ m => .inl m)
      simp only [head,List.filter_cons,place,Option.isNone_none,↓reduceIte,body]
      generalize execute four sg i s = l, execute four sg i t = r at *
      obtain ⟨es,u,c⟩ := l
      obtain ⟨fs,v,z⟩ := r
      simp only at events stop
      subst fs z
      cases c with
      | some => exact ⟨rfl,rfl,next⟩
      | none =>
        obtain ⟨same,status,carry⟩ := ih rest next
        exact ⟨congrArg (es ++ ·) same,status,carry⟩

theorem Safe.explicit (h : p.Safe four sg xs) : ∀ i ∈ xs, (info i).readsAll = false := by
  induction xs with
  | nil => simp
  | cons i xs ih =>
    intro j m
    rcases List.mem_cons.mp m with rfl | hit
    · exact h.1.explicit
    · exact ih h.2 _ hit

theorem Safe.stays (h : p.Safe four sg xs) (absent : r ∉ written xs) (s : Frame w) :
    (body four sg xs s).2.1.regs r = s.regs r := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    have neq : (info i).dst ≠ some r := fun eq => absent (List.mem_filterMap.mpr ⟨_,List.mem_cons_self,eq⟩)
    have unchanged := Typed.Layout.same_reg (keeps four sg s i h.1.explicit neq)
    have rest : r ∉ written xs := fun m => absent (by
      obtain ⟨j,m,eq⟩ := List.mem_filterMap.mp m
      exact List.mem_filterMap.mpr ⟨_,List.mem_cons_of_mem _ m,eq⟩)
    rw [body]
    generalize execute four sg i s = out at *
    obtain ⟨_,u,c⟩ := out
    cases c
    · exact (ih h.2 rest u).trans unchanged
    · exact unchanged

#print axioms retained
#print axioms Safe.explicit
#print axioms Safe.stays
end Optimizer.Sir.Execution.Branchify.Split

namespace Optimizer.Sir.Execution.Branchify.Split
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}
variable {p : Split}

/-- A delayed arm is replayed against the final memory of the retained
    instructions. Its input registers are split into shared and earlier
    private definitions. The original scope rules out future writes. -/
def Ready (p : Split) (b : Bool) (a : SSA.Set) (s t : Frame w) :=
  ∀ r, a r → p.arm r = some b → s.regs r = t.regs r

def Compared (p : Split) (b : Bool) (a : SSA.Set) : SSA.Set := fun d =>
  p.visible d ∨ a d ∧ p.arm d = some b

theorem Ready.skip (ready : p.Ready b a s t) (ok : p.Row four sg i xs)
    (stay : p.side i ≠ some b) :
    p.Ready b (afterDef a i) (execute four sg i s).2.1 t := by
  intro x live sel
  have miss : (info i).dst ≠ some x := fun dst => stay (by rw [side,dst]; exact sel)
  exact (Typed.Layout.same_reg (keeps four sg s i ok.explicit miss)).trans
    (ready x (live.resolve_right miss) sel)

theorem Ready.take (ready : p.Ready b a s t) (ok : p.Safe four sg (i::xs))
    (move : p.side i = some b) (scope : Scoped k (i::xs) a)
    (base : FrameLink p.visible (body four sg xs (execute four sg i s).2.1).2.1 t) :
    ∃ v, execute four sg i t = ([],v,none) ∧
      p.Ready b (afterDef a i) (execute four sg i s).2.1 v ∧
      FrameLink p.visible (body four sg xs (execute four sg i s).2.1).2.1 v := by
  obtain ⟨quiet,mobile,inputs⟩ := ok.1.delayed b move
  obtain ⟨d,assign⟩ := Motion.assignment quiet
  have hidden := (private_dst move assign.dst).2
  have args : ∀ x ∈ required i, s.regs x = t.regs x := by
    intro x use
    have prev := scope.uses.1 x use
    rcases inputs _ use with visible | sel
    · have diff : (info i).dst ≠ some x := by
        intro hit
        exact hidden ((Option.some.inj (assign.dst.symm.trans hit)).symm ▸ visible)
      have live : x ∉ written xs := fun m => scope.tail.fresh _ m (.inl prev)
      exact (Typed.Layout.same_reg (keeps four sg s i ok.1.explicit diff)).symm.trans
        ((ok.2.stays live _).symm.trans (base.regs _ visible))
    · exact ready _ prev sel
  have eq := later assign mobile base.world args
  refine ⟨_,assign.one _ _ _,?_,base.world,?_⟩
  · intro r m vote
    by_cases hit : d = r
    · subst r; simpa only [write,↓reduceDIte] using eq
    · have miss : (info i).dst ≠ some r := fun e => hit (Option.some.inj (assign.dst.symm.trans e))
      rw [show (write id t d _).regs r = t.regs r from dif_neg hit]
      exact (Typed.Layout.same_reg (keeps four sg s i ok.1.explicit miss)).trans
        (ready _ (m.resolve_right miss) vote)
  · intro x vis
    have diff : d ≠ x := fun eq => hidden (eq.symm ▸ vis)
    simp [write,diff,base.regs _ vis]

#print axioms Ready.skip
#print axioms Ready.take
end Optimizer.Sir.Execution.Branchify.Split

namespace Optimizer.Sir.Execution.Branchify.Split
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}
variable {p : Split}

theorem replay (ok : p.Safe four sg xs) (scope : Scoped k xs a)
    (ready : p.Ready b a s t) (done : (body four sg xs s).2.2 = none)
    (base : FrameLink p.visible (body four sg xs s).2.1 t) :
    ∃ v, body four sg (p.taken b xs) t = ([],v,none) ∧
      FrameLink (p.Compared b (after a xs)) (body four sg xs s).2.1 v := by
  induction xs generalizing a s t with
  | nil =>
    rw [after_nil]
    exact ⟨_,rfl,base.world,fun x m => m.elim (base.regs x) (fun h => ready x h.1 h.2)⟩
  | cons i xs ih =>
    have go : (execute four sg i s).2.2 = none := by
      rw [body] at done
      generalize execute four sg i s = step at done ⊢
      obtain ⟨_,_,c⟩ := step
      cases c <;> first | rfl | contradiction
    simp only [body,go,after_cons] at done base ⊢
    have arm : p.taken b (i::xs) =
        if p.side i = some b then i::p.taken b xs else p.taken b xs := by
      simp [taken,List.filter_cons]
    rw [arm]
    split
    · rename_i hit
      obtain ⟨v,one,next,link⟩ := ready.take ok hit scope base
      obtain ⟨u,tail,post⟩ := ih ok.2 scope.tail next done link
      exact ⟨_,by rw [body,one]; simp only [tail,List.nil_append],post⟩
    · exact ih ok.2 scope.tail (ready.skip ok.1 (by assumption)) done base

theorem deliver (ok : p.Safe four sg xs) (scope : Scoped k xs a) (b : Bool)
    (own : ∀ r, p.arm r = some b → r ∈ written xs)
    (done : (body four sg xs s).2.2 = none)
    (base : FrameLink p.visible (body four sg xs s).2.1 t) :
    ∃ v, body four sg (p.taken b xs) t = ([],v,none) ∧
      FrameLink (p.live b) (body four sg xs s).2.1 v := by
  have ready : p.Ready b a s t := fun r live vote =>
    False.elim (scope.fresh _ (own r vote) live)
  obtain ⟨v,eval,post⟩ := replay ok scope ready done base
  exact ⟨_,eval,post.sub (fun r m => m.imp_right (fun k => ⟨.inr (own r k),k⟩))⟩

#print axioms replay
#print axioms deliver
end Optimizer.Sir.Execution.Branchify.Split

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

/-- The selector follows normalize_branch_condition. Scratch registers
    are local to this head, so they need no value at block entry. -/
inductive Test (w : Nat → Nat) (c : Nat) where
  | raw (hc : w c = 1)
  | bit (d : Nat) (hc : w c = 1) (hd : w d = 1)
  | wide (k d : Nat) (hk : w k = 1) (hd : w d = 1)

namespace Test
variable {c : Nat} {q : Test w c}

def code : Test w c → Code w
  | .raw _ => []
  | .bit y .. => [Alu.unary w y c (Alu.toTwoState (w y))]
  | .wide x y .. => [Alu.unary w x c (fun v => Alu.trim _ (Logic.reduction v)),
      Alu.unary w y x (Alu.toTwoState (w y))]

def out : Test w c → Nat
  | .raw _ => c
  | .bit y .. | .wide _ y .. => y

theorem one (q : Test w c) : w q.out = 1 := by cases q <;> assumption

theorem two {m n : Nat} {x : Word m} (h : Predicate.Matches b x)
    (hm : m = 1) (hn : n = 1) : Predicate.Matches b (Alu.toTwoState n x) := by
  subst m n
  have eq : x.payload &&& ~~~x.mask = x.payload := by
    rw [show x.mask = 0 from h.1]
    bv_decide
  exact ⟨rfl,by simpa only [Alu.toTwoState,eq,BitVec.setWidth_eq] using h.2⟩

theorem red {m n : Nat} {x : Word m} (h : Predicate.Matches b x)
    (hn : n = 1) : Predicate.Matches b (Alu.trim n (Logic.reduction x)) := by
  subst n
  rw [← h.2]
  simp only [Logic.reduction,show x.mask = 0 from h.1,ne_eq,not_true_eq_false,↓reduceIte]
  split <;> simp_all [Predicate.Matches,Plane.Clear,Alu.trim]

theorem scratch (h : FrameLink a s t) (v : Word (w d)) (hd : ¬a d) :
    FrameLink a s (write id t d v) := by
  refine ⟨h.world, fun r hr => ?_⟩
  have diff : d ≠ r := fun eq => hd (eq.symm ▸ hr)
  simp [write,diff,h.regs _ hr]

theorem runs (link : FrameLink a s t) (keep : a c) (cond : Predicate.Matches b (s.regs c))
    (fresh : ∀ x ∈ written q.code, ¬a x) (four : Bool) (sg : Nat → Bool) :
    ∃ u, body four sg q.code t = ([],u,none) ∧ FrameLink a s u ∧
      Predicate.Matches b (u.regs q.out) := by
  rw [link.regs _ keep] at cond
  cases q with
  | raw => exact ⟨_,rfl,link,cond⟩
  | bit y hc hy =>
    simp only [code,body,Alu.unary_value,List.nil_append,out]
    exact ⟨_,rfl,scratch link _ (fresh y List.mem_cons_self),
      by simpa only [write,↓reduceDIte] using two cond hc hy⟩
  | wide x y hx hy =>
    have hx' := fresh x List.mem_cons_self
    have hy' := fresh y (List.mem_cons_of_mem _ List.mem_cons_self)
    simp only [code,body,Alu.unary_value,List.nil_append,out]
    exact ⟨_,rfl,scratch (scratch link _ hx') _ hy',
      by simpa only [write,↓reduceDIte] using two (red cond hx) hx hy⟩

end Test

#print axioms Test.one
#print axioms Test.two
#print axioms Test.red
#print axioms Test.runs
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

open Diamond (Choice)

def muxInst (q : Choice w) (c : Nat) : Instruction w :=
  .localOp (.mux q.out c q.yes q.no q.hy q.hn)

inductive Target (q : Choice w) where
  | preserve
  | plain (addr offset n : Nat) (fit : n ≤ w q.out)
  | observed (addr offset n : Nat) (fit : n ≤ w q.out)
      (triggers : List Trigger) (sites : List Nat)
  | indexed (args : List Nat) (run : Bool → Memory → List Value → List RuntimeEvent × Memory)

namespace Target
variable {q : Choice w} {m : Target q} {c : Nat}

def extra : Target q → List Nat
  | .indexed args _ => args
  | _ => []

def emit (r : Nat) (eq : w r = w q.out) : Target q → Code w
  | .preserve => []
  | .plain x k n fit => [.store x k n r (by rw [eq]; exact fit)]
  | .observed x k n fit tr sites => [.observedStore x k n r (by rw [eq]; exact fit) tr sites]
  | .indexed args run => [.effect none (r::args) fun mode mem vs =>
      let (es,new) := run mode mem vs
      ⟨es,new,none,fun _ h => nomatch h⟩]

def before (m : Target q) := m.emit q.out rfl
def arm (m : Target q) (b : Bool) :=
  m.emit (Projected.localStore q.out q.yes q.no b) (q.fit b)
theorem arm_eq (m : Target q) (b : Bool) : m.arm b = m.emit (q.src b) (q.fit b) := rfl

def params : Target q → List Nat
  | .preserve => [Projected.localParam q.out q.yes q.no]
  | _ => []

def args (m : Target q) (b : Bool) := m.params.map fun _ =>
  Projected.localArg q.out q.yes q.no b

theorem args_eq (m : Target q) (b : Bool) : m.args b = m.params.map fun _ => q.src b := rfl

theorem fit (m : Target q) (b : Bool) : m.params.map w = (m.args b).map w := by
  cases m <;> simp [args_eq,params,Projected.local_param,q.fit]

def allowed (m : Target q) (a : SSA.Set) :=
  (a q.out → q.out ∈ m.params) ∧ ∀ x ∈ m.extra, a x

theorem select (test : Predicate.Matches b (s.regs c)) (q : Choice w) (four : Bool)
    (sg : Nat → Bool) :
    execute four sg (muxInst q c) s =
      ([],write id s q.out (q.fit b ▸ s.regs (q.src b)),none) := by
  cases b <;> simp only [muxInst,execute,Sir.step,test.select,Bool.false_eq_true,↓reduceIte]
  all_goals rfl

theorem assigned {x : Nat} (eq : w x = w d) (s : Frame w) :
    val (write id s d (eq ▸ s.regs x)) d = val s x := by
  simp only [val,write,↓reduceDIte]
  generalize s.regs x = word
  generalize w x = n at *
  cases eq
  rfl

end Target

#print axioms Target.fit
#print axioms Target.select
#print axioms Target.assigned
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify.Target
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}
open Diamond (Choice)
variable {q : Choice w} {m : Target q} {c : Nat}

theorem send (ok : m.allowed a) (test : Predicate.Matches b (s.regs c))
    (same : FrameLink a s t) (own : s.regs (q.src b) = t.regs (q.src b))
    (four : Bool) (sg : Nat → Bool) :
    ∃ es l r u, body four sg (muxInst q c :: m.before) s = (es,l,none) ∧
      body four sg (m.arm b) t = (es,r,none) ∧
      transfer r m.params (m.args b) r = some u ∧ FrameLink a l u := by
  rw [body, select test]
  let z := write id s q.out (q.fit b ▸ s.regs (q.src b))
  have post (h : q.out ∉ m.params) : FrameLink a z t := by
    have hidden : ¬a q.out := fun v => h (ok.1 v)
    exact ⟨same.world,fun r seen => by
      have neq : q.out ≠ r := fun eq => hidden (eq.symm ▸ seen)
      simp [z,write,neq,same.regs _ seen]⟩
  have value : val z q.out = val t (q.src b) :=
    (assigned (q.fit b) s).trans (congrArg (Value.mk _) own)
  have unpacked : unpack (z.regs q.out) = unpack (t.regs (q.src b)) :=
    Subst.value_congr (fun v => unpack v) value
  change ∃ es l r u, ([] ++ (body four sg m.before z).1, (body four sg m.before z).2) =
    (es,l,none) ∧ _ ∧ _ ∧ _
  cases m with
  | preserve =>
    simp only [before,arm_eq,emit,params,Projected.local_param,args_eq,body,List.nil_append,List.map_cons,List.map_nil,
      transfer,q.fit,↓reduceDIte]
    unfold z
    rw [own]
    exact ⟨_,_,_,_,rfl,rfl,rfl,(same.assign _ _).sub (fun _ h => .inl h)⟩
  | plain | observed =>
    have link := post (by simp [params])
    simp only [before,arm_eq,emit,params,args_eq,body,execute,List.nil_append,List.map_nil,transfer,
      link.world,unpacked]
    exact ⟨_,_,_,_,rfl,rfl,rfl,rfl,link.regs⟩
  | indexed operands run =>
    have link := post (by simp [params])
    have inputs : Execution.operands z (q.out::operands) =
        Execution.operands t (q.src b::operands) := by
      change val z q.out :: Execution.operands z operands =
        val t (q.src b) :: Execution.operands t operands
      rw [value,link.operands_eq (args := operands) ok.2]
    simp only [before,arm_eq,emit,params,args_eq,body,execute,List.nil_append,List.map_nil,transfer,
      link.world,inputs,respond]
    exact ⟨_,_,_,_,rfl,rfl,rfl,rfl,link.regs⟩

#print axioms send
end Optimizer.Sir.Execution.Branchify.Target

namespace Optimizer.Sir.Execution.Branchify
open SSA Dce Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s t z : Frame w} {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}
  {b : Bool}

open Diamond (Choice)

def Exposed (a : SSA.Set) (xs : Code w) (k : Terminator) :=
  (∀ i ∈ xs, ∀ r ∈ required i, a r) ∧ ∀ r ∈ termUses k, a r

theorem Exposed.exec (yes : Exposed a xs k) (read : ∀ i ∈ xs, (info i).readsAll = false)
    (link : FrameLink a s t) (four : Bool) (sg : Nat → Bool) :
    ResultLink a (body four sg xs s) (body four sg xs t) := by
  let p : Split := ⟨fun _ => none,a,fun _ _ => rfl⟩
  have stay (i : Instruction w) : p.side i = none := by simp [Split.side,p]
  have all : p.Safe four sg xs := by
    induction xs with
    | nil => trivial
    | cons i xs ih =>
      refine ⟨⟨read _ List.mem_cons_self,fun _ => yes.1 _ List.mem_cons_self,?_⟩,
        ih ⟨fun _ h => yes.1 _ (List.mem_cons_of_mem i h),yes.2⟩
          (fun _ h => read _ (List.mem_cons_of_mem i h))⟩
      simp [stay]
  have head : p.head xs = xs := by simp [Split.head,stay]
  have result := Split.retained all link
  rw [head] at result
  exact result

structure Plan (w : Nat → Nat) where
  pc : Nat
  start : Nat
  ps : List Nat
  pre : Code w
  cond : Nat
  q : Choice w
  send : Target q
  tail : Code w
  term : Terminator
  test : Test w cond
  split : Split

namespace Plan
variable (p : Plan w)

def mid := muxInst p.q p.cond :: p.send.before
def original : Block w := ⟨p.ps,p.pre ++ (p.mid ++ p.tail),p.term⟩
def join := p.start+2
def next (b : Bool) := Projected.localDest p.start (p.start+1) p.join b
def branch (b : Bool) : Edge := ⟨p.next b,[]⟩
def edge (b : Bool) : Edge :=
  ⟨Projected.localMerge p.start (p.start+1) p.join b,p.send.args b⟩

theorem edge_eq (b : Bool) : p.edge b = ⟨p.join,p.send.args b⟩ := by
  rw [edge,Projected.local_merge]

def head : Block w := ⟨p.ps,p.split.head p.pre ++ p.test.code,
  .branch p.test.out (p.branch true) (p.branch false)⟩
def arm (b : Bool) : Block w :=
  ⟨[],p.split.taken b p.pre ++ p.send.arm b,.jump (p.edge b)⟩
def last : Block w := ⟨p.send.params,p.tail,p.term⟩
def owns (r : Nat) := ∃ b, p.split.arm r = some b

end Plan

structure Site (u : FiniteUnit) (four : Bool) extends Plan u.code.width where
  found : u.code.blocks pc = some toPlan.original
  room : ∀ i ∈ u.keys, i < start
  marks : Plane.Certificate u four
  known : marks.mark cond
  mobile : split.Safe four u.code.signed pre
  moved : ∀ r, toPlan.owns r → r ∈ written pre
  source : ∀ b, split.live b (q.src b)
  publicCond : split.visible cond
  allowed : send.allowed split.visible
  hidden : ∀ r ∈ written test.code, ¬ split.visible r
  suffix : Exposed split.visible tail term
  external : ∀ i, i ≠ pc → ∀ b, u.code.blocks i = some b →
    Exposed split.visible b.instructions b.term
  explicit : Copies.Explicit u

#print axioms Exposed.exec
#print axioms Plan.edge_eq
end Optimizer.Sir.Execution.Branchify

namespace Optimizer.Sir.Execution.Branchify.Site
open SSA Dce Schedule
variable {u : FiniteUnit} {four : Bool} (p : Site u four)
  {i : Nat} {b : Block u.code.width} {s t v : Frame u.code.width}

def keys := p.start :: (p.start+1) :: p.join :: u.keys

def atOld (i : Nat) (b : Block u.code.width) := if i = p.pc then p.head else b

def change : ExecutionUnit := { u.code with
  blocks := fun i =>
    if i = p.start then some (p.arm true)
    else if i = p.start+1 then some (p.arm false)
    else if i = p.join then some p.last
    else (u.code.blocks i).map (p.atOld i)}

theorem covers (hit : p.change.blocks i = some b) : i ∈ p.keys := by
  simp only [change] at hit
  simp only [keys,List.mem_cons]
  split at hit
  · exact .inl (by assumption)
  split at hit
  · exact .inr (.inl (by assumption))
  split at hit
  · exact .inr (.inr (.inl (by assumption)))
  obtain ⟨a,h,_⟩ := Option.map_eq_some_iff.mp hit
  exact .inr (.inr (.inr (u.covers _ _ h)))

theorem head_old (hb : u.code.blocks i = some b) (same : i = p.pc) : b = p.original :=
  Option.some.inj (hb.symm.trans (same.symm ▸ p.found))

theorem old (hb : u.code.blocks i = some b) :
    p.change.blocks i = some (p.atOld i b) := by
  have lt := p.room i (u.covers _ _ hb)
  simp only [change,Plan.join,hb,Option.map_some]
  repeat' first | rfl | omega | split

theorem same_params (hb : u.code.blocks i = some b) : (p.atOld i b).params = b.params := by
  unfold atOld
  split
  · rw [p.head_old hb (by assumption)]; rfl
  · rfl

theorem first : p.change.blocks p.pc = some p.head := by simp [p.old p.found,atOld]

theorem side (f : Bool) : p.change.blocks (p.next f) = some (p.arm f) := by
  cases f <;> simp [change,Plan.next,Projected.local_dest]

theorem merge : p.change.blocks p.join = some p.last := by simp [change,Plan.join]

theorem blocks (hit : p.change.blocks i = some b) :
    (∃ a, u.code.blocks i = some a ∧ b = p.atOld i a) ∨
    (∃ f, i = p.next f ∧ b = p.arm f) ∨ i = p.join ∧ b = p.last := by
  simp only [change] at hit
  split at hit
  · exact .inr (.inl ⟨true,by assumption,(Option.some.inj hit).symm⟩)
  split at hit
  · exact .inr (.inl ⟨false,by assumption,(Option.some.inj hit).symm⟩)
  split at hit
  · exact .inr (.inr ⟨by assumption,(Option.some.inj hit).symm⟩)
  obtain ⟨a,h,eq⟩ := Option.map_eq_some_iff.mp hit
  exact .inl ⟨_,h,eq.symm⟩

theorem fresh_keys (ok : u.keys.Nodup) : p.keys.Nodup := by
  have extra (d) (h : p.start ≤ d) : d ∉ u.keys := fun m => Nat.not_lt.mpr h (p.room _ m)
  simp [keys,Plan.join,extra _ (Nat.le_refl _),extra _ (Nat.le_add_right _ 1),
    extra _ (Nat.le_add_right _ 2),ok]

#print axioms covers
#print axioms old
#print axioms same_params
#print axioms first
#print axioms side
#print axioms merge
#print axioms blocks
#print axioms fresh_keys
end Optimizer.Sir.Execution.Branchify.Site
