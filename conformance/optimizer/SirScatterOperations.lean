import SirScatterPrune

namespace Optimizer.Sir.Execution.Scatter.Materialize
open SSA Dce Recognize ControlFlow
variable {w : Nat → Nat} {s t : Frame w} {p : Plan} {d i k : Nat} {sg : Nat → Bool}

/-- Decode the typed list passed to an explicit-operand evaluator. The
    missing case is unreachable for any register named by the operation. -/
def arg (w : Nat → Nat) (r : Nat) : List Nat → List Value → Word (w r)
  | j :: js, v :: vs =>
    if j = r then ⟨v.word.payload.setWidth (w r), v.word.mask.setWidth (w r)⟩ else arg w r js vs
  | _, _ => ⟨0,0⟩

theorem arg_eq (xs : List Nat) (s : Frame w) (mem : d ∈ xs) :
    arg w d xs (operands s xs) = s.regs d := by
  induction xs with
  | nil => contradiction
  | cons j xs ih =>
    simp only [operands,List.map_cons,arg]
    by_cases eq : j = d
    · subst j; simp
    · exact (if_neg eq).trans (ih (by simpa [Ne.symm eq] using mem))

def frame (w : Nat → Nat) (m : Memory) (args : List Nat) (vs : List Value) : Frame w :=
  ⟨(),fun r => arg w r args vs,m⟩

def silent (w : Nat → Nat) (m : Memory) : Response w none where
  events := []
  world := m
  status := none
  result := fun _ bad => nomatch bad

def change (w : Nat → Nat) (args : List Nat) (f : Frame w → Memory) : Instruction w :=
  .effect none args (fun _ m vs => silent w (f (frame w m args vs)))

def reads (args : List Nat) (f : Frame w → Memory) :=
  ∀ s t : Frame w, FrameLink (fun r => r ∈ args) s t → f s = f t

theorem restored (args : List Nat) (s : Frame w) :
    FrameLink (fun r => r ∈ args) (frame w s.world args (operands s args)) s :=
  ⟨rfl,fun _ mem => arg_eq args s mem⟩

theorem execute_change (args : List Nat) (f : Frame w → Memory) (h : reads args f)
    (s : Frame w) :
    execute false sg (change w args f) s = ([],{s with world := f s},none) := by
  simp only [change,execute,silent,respond,h _ _ (restored args s)]

theorem sequence {A : Type} (f : A → Instruction w) (g : Frame w → Memory → A → Memory)
    (step : ∀ a (s : Frame w), execute false sg (f a) s = ([],{s with world := g s s.world a},none))
    (independent : ∀ s m, g {s with world := m} = g s)
    (xs : List A) (s : Frame w) :
    body false sg (xs.map f) s = ([],{s with world := xs.foldl (g s) s.world},none) := by
  induction xs generalizing s with
  | nil => rfl
  | cons a xs ih =>
    simp only [List.map_cons,body,step,ih,independent,List.foldl_cons,List.nil_append]
#print axioms arg_eq
#print axioms restored
#print axioms execute_change
#print axioms sequence
end Optimizer.Sir.Execution.Scatter.Materialize

namespace Optimizer.Sir.Execution.Scatter.Materialize
open SSA Dce Recognize ControlFlow
variable {w : Nat → Nat} {s t : Frame w} {p : Plan} {d i k : Nat} {sg : Nat → Bool}

open Group (Destination)

def size (p : Plan) := p.ladder.laneWidth * p.ladder.count

def baseStep (p : Plan) (s : Frame w) (m : Memory) (t : Destination) :=
  let src := p.ladder.first.base
  store m t.a p.stores.region.start (size p)
    (unpack (Group.baseCopy (size p) src.2 (s.regs src.1)))

/-- Use a static store with the original source when it spans the
    entire root. It can itself expose a concat during the next scan. -/
def baseStore (w : Nat → Nat) (p : Plan) (t : Destination) : Instruction w :=
  let src := p.ladder.first.base
  if src.2 = 0 ∧ size p = w src.1 then
    .store t.a p.stores.region.start (w src.1) src.1 (Nat.le_refl _)
  else
    change w [src.1] (fun s => baseStep p s s.world t)

theorem whole {n : Nat} (x : Word n) : Group.baseCopy n 0 x = x := by
  simp [Group.baseCopy,Projected.Scatter.Build.fromRoot,Projected.Scatter.Build.entire]

theorem copied {n m : Nat} (x : Word n) (eq : m = n) :
    unpack (Group.baseCopy m 0 x) = unpack x := by
  subst m; rw [whole]

theorem trimmed {n m : Nat} (x : Word n) (eq : m = n) :
    unpack (Alu.trim m x) = unpack x := by
  subst m; simp [Alu.trim]

theorem base_step (p : Plan) (t : Destination) (s : Frame w) :
    execute false sg (baseStore w p t) s = ([],{s with world := baseStep p s s.world t},none) := by
  unfold baseStore
  dsimp only
  split
  · rename_i direct
    simp only [baseStep,direct.1,direct.2,copied _ direct.2,execute]
  · apply execute_change
    intro y z link
    simp only [baseStep,link.world,link.regs _ List.mem_cons_self]

def copies (w : Nat → Nat) (p : Plan) := p.stores.targets.map (baseStore w p)

theorem copy_body (p : Plan) (s : Frame w) : body false sg (copies w p) s = ([],base p s,none) :=
  sequence (baseStore w p) (baseStep p) (base_step p) (fun _ _ => rfl) _ s

def offset (p : Plan) (s : Frame w) (key : Option Nat) : Index.Shape → Option Nat :=
  match key with
  | none => (prepareIndex p s).at?
  | some k => fixed p k

def writeStep (p : Plan) (key : Option Nat) (s : Frame w) (m : Memory) (t : Destination) :=
  match offset p s key t.shape with
  | none => m
  | some k => store m t.a k p.ladder.laneWidth
      (unpack (Alu.trim p.ladder.laneWidth (s.regs p.ladder.first.value)))

def updateArgs (p : Plan) (key : Option Nat) :=
  p.ladder.first.value :: (if key.isSome then [] else [p.ladder.first.test.selector])

def writeStore (w : Nat → Nat) (p : Plan) (key : Option Nat) (t : Destination) : Instruction w :=
  let r := p.ladder.first.value
  match key with
  | some k =>
    if p.ladder.laneWidth = w r then
      .store t.a (Index.staticBit p.stores.region.start p.ladder.laneWidth p.ladder.first.test.literal k)
        (w r) r (Nat.le_refl _)
    else change w (updateArgs p key) (fun s => writeStep p key s s.world t)
  | none => change w (updateArgs p key) (fun s => writeStep p key s s.world t)

theorem write_step (p : Plan) (key : Option Nat) (t : Destination) (s : Frame w) :
    execute false sg (writeStore w p key t) s =
      ([],{s with world := writeStep p key s s.world t},none) := by
  have run := @execute_change w sg (updateArgs p key)
    (fun s => writeStep p key s s.world t) (by
      intro y z link
      have same : offset p y key = offset p z key := by
        cases key with
        | some => rfl
        | none =>
          unfold offset prepareIndex input
          rw [link.regs p.ladder.first.test.selector (by simp [updateArgs])]
      simp only [writeStep,same,link.world,link.regs _ List.mem_cons_self]) s
  cases key with
  | none => exact run
  | some k =>
    simp only [writeStore]
    split
    · rename_i width
      simp [execute,writeStep,offset,fixed,width,trimmed _ width]
    · exact run

def writes (w : Nat → Nat) (p : Plan) (key : Option Nat) :=
  p.stores.targets.map (writeStore w p key)

theorem write_body (p : Plan) (key : Option Nat) (s : Frame w) :
    body false sg (writes w p key) s = ([],edit p s (offset p s key),none) :=
  sequence (writeStore w p key) (writeStep p key) (write_step p key) (fun _ _ => rfl) _ s
#print axioms whole
#print axioms copied
#print axioms trimmed
#print axioms base_step
#print axioms copy_body
#print axioms write_step
#print axioms write_body
end Optimizer.Sir.Execution.Scatter.Materialize

namespace Optimizer.Sir.Execution.Scatter.Materialize
open SSA Dce Recognize ControlFlow
variable {w : Nat → Nat} {s t : Frame w} {p : Plan} {d i k : Nat} {sg : Nat → Bool}

def flagArgs (p : Plan) := p.ladder.first.test.selector :: p.ladder.first.gate.toList

def test (p : Plan) (key : Option Nat) (s : Frame w) : Bool :=
  match key with
  | none => Index.enabled (guard p s)
  | some k => Index.peeledTest (gate p s) (input p s).toNat k

theorem gate_eq (h : FrameLink (fun r => r ∈ flagArgs p) s t) : gate p s = gate p t := by
  unfold gate
  cases hk : p.ladder.first.gate with
  | none => rfl
  | some r => simp only [Option.map_some,h.regs r (by simp [flagArgs,hk])]

theorem test_eq (h : FrameLink (fun r => r ∈ flagArgs p) s t) (key : Option Nat) :
    test p key s = test p key t := by
  have same : input p s = input p t :=
    congrArg Word.payload (h.regs p.ladder.first.test.selector List.mem_cons_self)
  cases key <;> simp only [test,ControlFlow.guard,same,gate_eq h]

def flag (n : Nat) (b : Bool) : Word n := ⟨if b then 1 else 0,0⟩

theorem flag_eq {n : Nat} (one : n = 1) (v : Bool) : (flag n v).payload = 0 ↔ v = false := by
  subst n; cases v <;> decide

def compute (w : Nat → Nat) (p : Plan) (r : Nat) (key : Option Nat) : Instruction w :=
  .pureOp r (flagArgs p) fun _ m vs =>
    flag (w r) (test p key (frame w m (flagArgs p) vs))

theorem computed (p : Plan) (r : Nat) (key : Option Nat) (s : Frame w) :
    execute false sg (compute w p r key) s =
      ([],write id s r (flag (w r) (test p key s)),none) := by
  simp only [execute,compute,test_eq (restored (flagArgs p) s)]

def tests (w : Nat → Nat) (p : Plan) : Nat → List (Option Nat) → List (Instruction w)
  | _, [] => []
  | r, k :: ks => compute w p r k :: tests w p (r+1) ks

def placed (p : Plan) (first : Nat) (ks : List (Option Nat)) (s t : Frame w) :=
  ∀ i k, ks[i]? = some k → t.regs (first+i) = flag (w (first+i)) (test p k s)

/-- All decisions are computed in the head, before the base stores.
    Filling later flags leaves the previously defined registers intact. -/
theorem execute_tests (p : Plan) (first : Nat) (ks : List (Option Nat)) (s : Frame w)
    (old : ∀ r ∈ flagArgs p, r < first) :
    ∃ t, body false sg (tests w p first ks) s = ([],t,none) ∧
      FrameLink (fun r => r < first) s t ∧ placed p first ks s t := by
  induction ks generalizing first s with
  | nil => exact ⟨s,rfl,FrameLink.refl _ _,by simp [placed]⟩
  | cons key tail ih =>
    let y := write id s first (flag (w first) (test p key s))
    have before : FrameLink (fun r => r < first) s y := by
      refine ⟨rfl,fun r h => ?_⟩
      simp [y,write,show first ≠ r by omega]
    obtain ⟨t,bodyEq,stable,done⟩ := ih (first+1) y (fun r m => Nat.lt_succ_of_lt (old r m))
    refine ⟨t,?_,⟨stable.world,fun r h => (before.regs r h).trans
      (stable.regs r (Nat.lt_succ_of_lt h))⟩,?_⟩
    · simp only [tests,body,computed,show write id s first (flag (w first) (test p key s)) = y from rfl,
        bodyEq,List.nil_append]
    intro i k hit
    cases i with
    | zero =>
      simp at hit
      subst k
      simp [← stable.regs first (Nat.lt_succ_self _),y,write]
    | succ j =>
      have eq := done j k (by simpa using hit)
      rw [test_eq (before.sub old)]
      rw [show first + j.succ = first + 1 + j by omega]
      exact eq
#print axioms gate_eq
#print axioms test_eq
#print axioms flag_eq
#print axioms computed
#print axioms execute_tests
end Optimizer.Sir.Execution.Scatter.Materialize

namespace Optimizer.Sir.Execution.Scatter.Materialize
open SSA Dce Recognize ControlFlow
variable {w : Nat → Nat} {s t : Frame w} {p : Plan} {d i k : Nat} {sg : Nat → Bool}

abbrev Same (first : Nat) (s t : Frame w) := FrameLink (fun r => r < first) s t

def arguments (p : Plan) := p.ladder.first.base.1 :: p.ladder.first.value :: flagArgs p

def slots (p : Plan) : List (Option Nat) := none :: p.partition.peeled.map some

structure Temps (p : Plan) (w : Nat → Nat) (first : Nat) : Prop where
  before : ∀ r ∈ arguments p, r < first
  widths : conditional p w → ∀ j ≤ p.partition.peeled.length, w (first+j) = 1

variable {first : Nat}

theorem Temps.flag_args (h : Temps p w first) : ∀ r ∈ flagArgs p, r < first :=
  fun _ mem => h.before _ (List.mem_cons_of_mem _ (List.mem_cons_of_mem _ mem))

theorem Temps.same_base (h : Temps p w first) (link : Same first s t) :
    Same first (base p s) (base p t) := by
  refine ⟨?_,link.regs⟩
  simp only [base,link.world,link.regs p.ladder.first.base.1 (h.before _ List.mem_cons_self)]

theorem Temps.same_write (h : Temps p w first) (link : Same first s t) (key : Option Nat) :
    Same first (edit p s (offset p s key)) (edit p t (offset p t key)) := by
  have off : offset p s key = offset p t key := by
    cases key with
    | some => rfl
    | none =>
      unfold offset prepareIndex input
      rw [link.regs p.ladder.first.test.selector (h.flag_args _ List.mem_cons_self)]
  have value := link.regs p.ladder.first.value
    (h.before _ (List.mem_cons_of_mem _ List.mem_cons_self))
  exact ⟨by simp only [edit,link.world,off,value],link.regs⟩

def headOps (w : Nat → Nat) (p : Plan) (first : Nat) :=
  if conditional p w then tests w p first (slots p) ++ copies w p
  else copies w p ++ writes w p none

def decided (p : Plan) (first : Nat) (s t : Frame w) :=
  ∀ i k, p.partition.peeled[i]? = some k →
    ((t.regs (first+(i+1))).payload = 0 ↔ test p (some k) s = false)

theorem branched (h : Temps p w first) (yes : conditional p w) (link : Same first s t) :
    ∃ y, body false sg (headOps w p first) t = ([],y,none) ∧
      Same first (base p s) y ∧ decided p first (base p s) y ∧
      ((y.regs first).payload = 0 ↔ test p none s = false) := by
  obtain ⟨z,run,eq,flags⟩ := execute_tests (sg := sg) p first (slots p) t h.flag_args
  have stable : Same first s z :=
    ⟨link.world.trans eq.world,fun r m => (link.regs r m).trans (eq.regs r m)⟩
  refine ⟨base p z,by simp [headOps,yes,body_append,run,copy_body],h.same_base stable,?_,?_⟩
  · intro i k hit
    have placed := flags (i+1) (some k) (by simp [slots,hit])
    change (z.regs _).payload = 0 ↔ test p (some k) s = false
    rw [placed,test_eq (link.sub h.flag_args)]
    exact flag_eq (h.widths yes _ (List.getElem?_eq_some_iff.mp hit).choose) _
  · have placed := flags 0 none rfl
    change (z.regs (first+0)).payload = 0 ↔ _
    rw [placed,test_eq (link.sub h.flag_args)]
    exact flag_eq (h.widths yes 0 (Nat.zero_le _)) _

theorem straight (h : Temps p w first) (no : conditional p w = false) (link : Same first s t) :
    ∃ y, body false sg (headOps w p first) t = ([],y,none) ∧
      Same first (edit p (base p s) (offset p (base p s) none)) y := by
  refine ⟨_,?_,h.same_write (h.same_base link) none⟩
  simp [headOps,no,body_append,copy_body,write_body]
#print axioms Temps.flag_args
#print axioms Temps.same_base
#print axioms Temps.same_write
#print axioms branched
#print axioms straight
end Optimizer.Sir.Execution.Scatter.Materialize

namespace Optimizer.Sir.Execution.Scatter.Materialize
open SSA Dce Recognize ControlFlow
variable {w : Nat → Nat} {s t : Frame w} {p : Plan} {d i k : Nat} {sg : Nat → Bool}

structure Uses (p : Plan) (xs : List (Instruction w)) : Prop where
  explicit : ∀ i ∈ xs, (info i).readsAll = false
  names : ∀ i ∈ xs, (info i).uses ⊆ arguments p

theorem Uses.append {xs ys : List (Instruction w)} (x : Uses p xs) (y : Uses p ys) :
    Uses p (xs ++ ys) := by
  constructor
  · intro i m
    exact (List.mem_append.mp m).elim (x.explicit i) (y.explicit i)
  · intro i m
    exact (List.mem_append.mp m).elim (x.names i) (y.names i)

theorem copies_uses (w : Nat → Nat) (p : Plan) : Uses p (copies w p) ∧ written (copies w p) = [] := by
  have row (t : Group.Destination) :
      info (baseStore w p t) = effect none [p.ladder.first.base.1] := by
    unfold baseStore; dsimp only; split <;> rfl
  constructor
  · constructor
    · intro i m
      obtain ⟨t,_,rfl⟩ := List.mem_map.mp m
      rw [row]; rfl
    · intro i m
      obtain ⟨t,_,rfl⟩ := List.mem_map.mp m
      rw [row]
      simp [effect,arguments]
  · simp [written,copies,List.filterMap_map,Function.comp_def,row,effect]

theorem write_uses (w : Nat → Nat) (p : Plan) (key : Option Nat) :
    Uses p (writes w p key) ∧ written (writes w p key) = [] := by
  have row (t : Group.Destination) :
      info (writeStore w p key t) = effect none (updateArgs p key) := by
    cases key with
    | none => rfl
    | some k => simp only [writeStore]; split <;> rfl
  constructor
  · constructor
    · intro i m
      obtain ⟨t,_,rfl⟩ := List.mem_map.mp m
      rw [row]; rfl
    · intro i m
      obtain ⟨t,_,rfl⟩ := List.mem_map.mp m
      rw [row]
      cases key <;> simp [effect,arguments,updateArgs,flagArgs]
  · simp [written,writes,List.filterMap_map,Function.comp_def,row,effect]

theorem test_uses (w : Nat → Nat) (p : Plan) (first : Nat) (ks : List (Option Nat)) :
    Uses p (tests w p first ks) ∧
    written (tests w p first ks) = List.range' first ks.length := by
  induction ks generalizing first with
  | nil => exact ⟨⟨by simp [tests],by simp [tests]⟩,rfl⟩
  | cons key ks ih =>
    have head : Uses p [compute w p first key] := by
      constructor
      · simp [compute,info,pureDef]
      · simp [compute,info,pureDef,arguments]
    refine ⟨head.append (ih (first+1)).1,?_⟩
    rw [List.length_cons,List.range'_succ,← (ih (first+1)).2]
    rfl

theorem header_uses (w : Nat → Nat) (p : Plan) (first : Nat) :
    Uses p (headOps w p first) ∧ written (headOps w p first) =
      if conditional p w then List.range' first (slots p).length else [] := by
  obtain ⟨copy,empty⟩ := copies_uses w p
  have together (xs ys : List (Instruction w)) :
      written (xs ++ ys) = written xs ++ written ys := List.filterMap_append
  unfold headOps
  split
  · obtain ⟨args,ids⟩ := test_uses w p first (slots p)
    exact ⟨args.append copy,by rw [together,ids,empty,List.append_nil]⟩
  · obtain ⟨args,ids⟩ := write_uses w p none
    exact ⟨copy.append args,by rw [together,ids,empty,List.append_nil]⟩
#print axioms Uses.append
#print axioms copies_uses
#print axioms write_uses
#print axioms test_uses
#print axioms header_uses
end Optimizer.Sir.Execution.Scatter.Materialize
