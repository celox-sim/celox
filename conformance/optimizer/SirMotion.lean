import SirJoin
import SirMotionTrace

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

theorem Ready.defined_prelude (p : Ready g o) (h : Valid u) (hb : u.code.blocks src = some b) :
    defined .ret (prelude u o src) (middle g o src b) := by
  cases edges : successors b.term with
  | nil =>
    rw [stop hb edges]
    exact fun _ m => by contradiction
  | cons e es =>
    have he : e ∈ successors b.term := by rw [edges]; exact List.mem_cons_self
    obtain ⟨z,hz,_⟩ := FiniteUnit.target_block hb he
    rw [p.code hb he hz]
    let sl := slice u o src e.target
    have ok := (p.edge src b hb e he z hz).ok
    apply filter_defined sl.relevant sl.move (h.uses _ _ hz) _ (fun _ m _ read => ok.operands m read)
    · intro i m d dst rel
      have no : ¬sl.input d := by
        intro input
        have mem : d ∈ written z.instructions := List.mem_filterMap.mpr ⟨i,m,dst⟩
        exact input.2.1 (by rw [at_block hz]; exact List.mem_append_right _ mem)
      exact Slice.move_iff.mpr ⟨_,dst,rel.resolve_right no⟩
    · intro r prev need
      have input := need.resolve_left (outside h hz src prev)
      exact available_mid g hb input.1 input.2.2

theorem Ready.ends (p : Ready g o) (h : Valid u) (hb : u.code.blocks src = some b)
    (m : r ∈ termUses (g.term src b.term)) :
    after (middle g o src b) (prelude u o src) r := by
  have prev (use : r ∈ termUses b.term) : middle g o src b r := by
    apply available_mid g hb ((p.source _ _ hb).term _ use)
    rw [at_block hb]
    rcases (h.uses src b hb).terminal r use with (arg | prior) | defn
    · exact .inl (List.mem_append_left _ arg)
    · exact .inr prior
    · exact .inl (List.mem_append_right _ defn)
  rw [termUses,g.paths hb,g.controls] at m
  rcases List.mem_append.mp m with ctrl | values
  · exact .inl (prev (List.mem_append_left _ ctrl))
  obtain ⟨e,me,read⟩ := List.mem_flatMap.mp values
  obtain ⟨a,he,rfl⟩ := List.mem_map.mp me
  rcases List.mem_append.mp read with arg | extra
  · exact .inl (prev (List.mem_append_right _ (List.mem_flatMap.mpr ⟨a,he,arg⟩)))
  obtain ⟨q,mem,rfl⟩ := List.mem_map.mp extra
  obtain ⟨z,hz,_⟩ := FiniteUnit.target_block hb he
  rcases (p.edge _ _ hb a he _ hz).covers _ mem with moved | input
  · apply Or.inr
    rw [p.code hb he hz]
    exact Slice.code_written.mpr ⟨((selected hz).mp moved).2,moved⟩
  · exact .inl (available_mid g hb input.1 input.2.2)

theorem Ready.preserves (p : Ready g o) (h : Valid u) (keys : u.keys.Nodup) : Valid (unit g o) := by
  constructor
  · rw [cfg]; exact h.reachable
  · exact p.unique h keys
  · intro i b hb
    obtain ⟨b,found,rfl⟩ := Option.map_eq_some_iff.mp hb
    exact (p.defined_base h found).append ((p.defined_prelude h found).finish (fun _ => p.ends h found))

#print axioms Ready.defined_prelude
#print axioms Ready.ends
#print axioms Ready.preserves
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

def active (u : FiniteUnit) (o : Owner) (src dst r : Nat) :=
  (slice u o src dst).take r ||
    ((o r).isNone && decide (r ∉ owned u dst) && ready u src (owned u src) r)

theorem active_iff : active u o src dst r ↔ (slice u o src dst).relevant r := by
  simp only [active,Bool.or_eq_true,Bool.and_eq_true,Option.isNone_iff_eq_none,
    decide_eq_true_eq,ready_iff,Slice.relevant,slice,publicReg,and_assoc]

def checkReads (l : Layout u four) (o : Owner) (src dst : Nat) :
    Bool → Code u.code.width → Bool
  | _, [] => true
  | dirty, i::xs =>
    let test := !(info i).effects &&
      (!dirty || (info i).dst.any (fun d => (Join.lookup l d).isSome)) &&
      (required i).all (active u o src dst)
    (!(slice u o src dst).move i || test) &&
      checkReads l o src dst (dirty || (info i).effects) xs

theorem checked {l : Layout u four} {xs : Code u.code.width} {dirty : Bool}
    (h : Valid u) (read : Copies.Explicit u) (hz : u.code.blocks dst = some z)
    (sub : xs ⊆ z.instructions) (test : checkReads l o src dst dirty xs) :
    (slice u o src dst).OK four u.code.signed dirty xs := by
  induction xs generalizing dirty with
  | nil => trivial
  | cons i xs ih =>
    have mem := sub List.mem_cons_self
    have hit := FiniteUnit.rows_subset hz (fun _ b => b.instructions) mem
    rw [checkReads] at test
    obtain ⟨guard,rest⟩ := Bool.and_eq_true_iff.mp test
    refine ⟨⟨read _ hit,?_,?_,?_,?_⟩,ih (fun _ m => sub (List.mem_cons_of_mem _ m)) rest⟩
    · intro r eq live
      exact live.2.1 (by
        rw [at_block hz]
        exact List.mem_append_right _ (List.mem_filterMap.mpr ⟨_,mem,eq⟩))
    · intro move
      simp [move] at guard
      exact guard.1.1
    · intro move was
      simp [move,was,Option.any_eq_true] at guard
      obtain ⟨d,eq,yes⟩ := guard.1.2
      exact typed_lookup l h hit eq yes
    · intro move r m
      simp [move,List.all_eq_true,active_iff] at guard
      exact guard.2 r m

def supplied (g : Join.Scan u four) (o : Owner) (i j : Nat) :=
  checkReads g.layout o i j false (blockCode u j) &&
    (g.plans j).all (fun p => active u o i j (p.value i))

theorem covered (h : Valid u) (read : Copies.Explicit u) (hz : u.code.blocks dst = some z)
    (ok : supplied g o src dst) : Supply g o src dst z := by
  simp only [supplied,Bool.and_eq_true,List.all_eq_true,active_iff,blockCode,hz,Option.map_some,
    Option.getD_some] at ok
  exact ⟨checked h read hz (List.Subset.refl _) ok.1,ok.2⟩

#print axioms active_iff
#print axioms checked
#print axioms covered
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

def goesTo (u : FiniteUnit) (src dst : Nat) :=
  match (u.code.blocks src).map Block.term with
  | some (.jump e) => e.target == dst
  | _ => false

theorem jumps (h : goesTo u src dst) : Jumps u src dst := by
  unfold goesTo at h
  split at h
  · rename_i e eq
    obtain ⟨b,hb,t⟩ := Option.map_eq_some_iff.mp eq
    exact ⟨_,_,hb,t,beq_iff_eq.mp h⟩
  · contradiction

def visible (o : Owner) (xs : List Nat) := xs.all fun r => (o r).isNone

theorem visible_iff {xs : List Nat} : visible o xs ↔ ∀ r ∈ xs, publicReg o r := by
  simp [visible,publicReg]

def localCheck (g : Join.Scan u four) (o : Owner) (j : Nat) (b : Block u.code.width) :=
  visible o b.params && visible o (dsts (g.plans j)) && visible o (termUses b.term) &&
    (edited (g.rows j)).all (fun inst =>
      if keep o inst then visible o (required inst) else !(info inst).effects) &&
    (written b.instructions).all (fun r => (o r).all fun i => goesTo u i j)

theorem localOK (read : Copies.Explicit u) (hb : u.code.blocks src = some b)
    (h : localCheck g o src b) : Source g o src b := by
  simp only [localCheck,Bool.and_eq_true,visible_iff,List.all_eq_true] at h
  obtain ⟨⟨⟨⟨args,results⟩,term⟩,all⟩,jump⟩ := h
  refine ⟨⟨?_,?_,?_⟩,args,results,term,?_⟩
  · rw [g.source hb]
    exact fun _ m => read _ (FiniteUnit.rows_subset hb (fun _ b => b.instructions) m)
  · intro i m
    obtain ⟨mem,stay⟩ := List.mem_filter.mp m
    exact visible_iff.mp (by simpa only [if_pos stay] using all i mem)
  · intro i m gone
    simpa [gone] using all i m
  · intro r mem i owner
    exact jumps (by simpa [owner] using jump r mem)

def check (g : Join.Scan u four) (o : Owner) :=
  u.keys.all fun i => (u.code.blocks i).all fun b =>
    localCheck g o i b && (successors b.term).all fun e => supplied g o i e.target

theorem prepare (h : Valid u) (read : Copies.Explicit u) (ok : check g o) : Ready g o := by
  have row (i b) (hb : u.code.blocks i = some b) :
      localCheck g o i b ∧ ∀ e ∈ successors b.term, supplied g o i e.target := by
    simpa [hb,List.all_eq_true] using List.all_eq_true.mp ok i (u.covers _ _ hb)
  exact ⟨fun i b hb => localOK read hb (row i b hb).1,
    fun i b hb e he _ ht => covered h read ht ((row i b hb).2 e he)⟩

#print axioms jumps
#print axioms visible_iff
#print axioms localOK
#print axioms prepare
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

open Projected

structure Location (w : Nat → Nat) where
  block : Nat
  index : Nat
  inst : Instruction w

def location (u : FiniteUnit) (r : Nat) : Option (Location u.code.width) :=
  (u.rows fun j b => b.instructions.zipIdx.map fun (i,k) => (⟨j,k,i⟩ : Location _)).find?
    fun x => (info x.inst).dst == some r

def count (u : FiniteUnit) (r : Nat) :=
  (u.rows fun _ b => Execution.reads b.term b.instructions).count r

def tag (l : Layout u four) (r : Nat) (i : Instruction u.code.width) : Nat :=
  match i with
  | .load .. => 3
  | _ => match Join.lookup l r with
    | some (.imm ..) => 0
    | some (.binary ..) => 1
    | some (.unary ..) => 2
    | some (.concat ..) => 6
    | some (.slice ..) => 7
    | _ => 8

def firstEffect (u : FiniteUnit) (j : Nat) :=
  (blockCode u j).findIdx fun i => (info i).effects

def allowed (l : Layout u four) (j r user : Nat) (x : Location u.code.width) :=
  let k := tag l r x.inst
  !joinUse (count u r) && !joinForeign x.block j && !joinLate x.index user &&
    joinKind k && !(k == 3 && joinLoadBarrier x.index (firstEffect u j))

/-- Each recursive edge goes to an earlier instruction in the same block.
    Use the root user's position as the initial depth bound. -/
def collect (l : Layout u four) (j : Nat) : Nat → Nat → Nat → List Nat
  | 0, _, _ => []
  | fuel+1, user, r =>
    match location u r with
    | none => []
    | some x =>
      if allowed l j r user x then
        r :: (required x.inst).flatMap (collect l j fuel x.index)
      else []

theorem guarded {l : Layout u four} {j fuel user : Nat} (mem : d ∈ collect l j fuel user r) :
    count u d = 1 ∧ ∃ x, location u d = some x ∧ x.block = j ∧ x.index < user ∧
      tag l d x.inst ∈ [0,1,2,3,6,7] ∧
      (tag l d x.inst = 3 → x.index < firstEffect u j) := by
  induction fuel generalizing user r with
  | zero => contradiction
  | succ fuel ih =>
    rw [collect] at mem
    split at mem
    · contradiction
    rename_i x hx
    split at mem
    · rename_i ok
      simp [allowed,join_use,join_foreign,join_late,join_kind,join_load_barrier] at ok
      rcases List.mem_cons.mp mem with rfl | sub
      · exact ⟨ok.1.1.1.1,x,hx,ok.1.1.1.2,ok.1.1.2,by simpa using ok.1.2,fun eq =>
          ok.2.resolve_left (fun ne => ne eq)⟩
      obtain ⟨r,_,hr⟩ := List.mem_flatMap.mp sub
      obtain ⟨one,z,hz,eq,lt,rest⟩ := ih hr
      exact ⟨one,z,hz,eq,Nat.lt_trans lt ok.1.1.2,rest⟩
    · contradiction

#print axioms guarded
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

def requested (l : Layout u four) (j : Nat) (p : Pick u.code.width) (arc : Arc) :=
  let r := p.value arc.1
  if !goesTo u arc.1 j || ready u arc.1 (owned u arc.1) r then []
  else match location u p.dst with
    | none => []
    | some x => (collect l j x.index x.index r).map fun d => (d,arc.1)

def claims (g : Join.Scan u four) :=
  u.keys.flatMap fun j => (g.plans j).flatMap fun p =>
    (incoming u j).flatMap (requested g.layout j p)

def assign (g : Join.Scan u four) : Owner := fun r => (claims g).lookup r

theorem accepted (owner : assign g r = some src) :
    count u r = 1 ∧ ∃ x, location u r = some x ∧ goesTo u src x.block ∧
      tag g.layout r x.inst ∈ [0,1,2,3,6,7] ∧
      (tag g.layout r x.inst = 3 → x.index < firstEffect u x.block) := by
  obtain ⟨xs,ys,eq,_⟩ := List.lookup_eq_some_iff.mp owner
  have mem : (r,src) ∈ claims g := by rw [eq]; simp
  obtain ⟨j,_,row⟩ := List.mem_flatMap.mp mem
  obtain ⟨p,_,arcs⟩ := List.mem_flatMap.mp row
  obtain ⟨a,_,hit⟩ := List.mem_flatMap.mp arcs
  simp only [requested] at hit
  split at hit
  · contradiction
  rename_i jump
  simp at jump
  split at hit
  · contradiction
  obtain ⟨d,hd,eq⟩ := List.mem_map.mp hit
  obtain ⟨one,x,hx,rfl,_,allow⟩ := guarded hd
  cases eq
  exact ⟨one,x,hx,jump.1,allow⟩

#print axioms accepted
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion
open SSA Dce Schedule Typed
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set} {s t : Frame w}
    {i : Instruction w} {k : Terminator} {xs ys : Code w} {r d : Nat}

open Join
variable {u : FiniteUnit} {g : Join.Scan u four} {o : Owner} {src dst : Nat}
    {b z : Block u.code.width} {edge : Edge} {q : Pick u.code.width}

open VectorQueue (Policy)

variable (l : Layout u four) (policy : Policy) (want : Nat → Nat → Bool) (h : Valid u)

def candidates (read : Copies.Explicit u) :=
  { Join.scan l policy want h read with early := fun _ _ => true }

/-- Analyze all candidates in one snapshot. If a group conflicts, leave
    the computations in place and only convert already available arms. -/
def optimize : FiniteUnit :=
  if clean : !(instructions u).any (fun i => (info i).readsAll) then
    let plan := candidates l policy want h (by simpa [Copies.Explicit] using clean)
    if u.keys.Nodup ∧ check plan (assign plan) then unit plan (assign plan)
    else Join.optimize l policy want h
  else u

theorem result : Valid (optimize l policy want h) ∧
    Related (lower four u.code) (lower four (optimize l policy want h).code) := by
  unfold optimize
  split
  · rename_i clean
    have rd : Copies.Explicit u := by simpa [Copies.Explicit] using clean
    dsimp only
    split
    · rename_i ok
      have ready := prepare h rd ok.2
      exact ⟨ready.preserves h ok.1,ready.sound h rd⟩
    · exact ⟨Join.preserves ..,Join.sound ..⟩
  · exact ⟨h,.refl _⟩

theorem all_inputs {α V : Type} (four : Bool) (view : Memory → V) (roots : Roots α)
    (units : α → Typed.Source) (valid : ∀ i, Valid ((units i).unit four)) :
    Equivalent four view (roots.map fun i => ((units i).unit four).code)
      (roots.map fun i => (optimize ((units i).indexed four) policy want (valid i)).code) :=
  equivalent_of_units roots _ _ _ _ fun i => (result _ _ _ (valid i)).2

#print axioms result
#print axioms all_inputs
end Optimizer.Sir.Execution.Motion

namespace Optimizer.Sir.Execution.Motion.Examples
open Typed SSA Join

private def w (r : Nat) := if r = 0 then 1 else 4

private def input (barrier : Bool) : Typed.Source where
  width := w
  sign := fun _ => false
  bit := fun _ => true
  entry := 0
  nodes := fun i => match i with
    | 0 => some ⟨[],[.other (.load 0 0 0), .expr 1 (.imm 3 0) trivial],
        .branch 0 ⟨1,[]⟩ ⟨2,[]⟩⟩
    | 1 => some ⟨[],[],.jump ⟨3,[]⟩⟩
    | 2 => some ⟨[],[],.jump ⟨3,[]⟩⟩
    | 3 => some ⟨[],(if barrier then [.other (.store 1 0 4 1 (by decide))] else []) ++ [
        .other (.load 2 1 0),
        .expr 3 (.binary ⟨.Add, by decide⟩ 2 1) trivial,
        .expr 4 (.unary .bitNot 1) rfl,
        .expr 5 (.mux 0 3 4) ⟨rfl,rfl⟩,
        .other (.runtimeEvent 8 [5])],.ret⟩
    | _ => none
  keys := [3,2,1,0]
  complete := by intro i b h; split at h <;> simp_all
  cfg := by
    refine ⟨⟨_, _,rfl⟩,?_⟩
    intro i ps t hb e he
    simp only [layout] at hb
    split at hb <;> simp at hb
    all_goals
      rcases hb with ⟨rfl,rfl⟩
      simp [Node.block,successors] at he
    all_goals first
      | contradiction
      | subst e; exact ⟨_,_,rfl,rfl⟩
      | rcases he with rfl | rfl <;> exact ⟨_,_,rfl,rfl⟩


theorem legal (b : Bool) : Valid ((input b).unit false) := by
  apply check_iff.mp
  cases b <;> decide +kernel

private theorem done (b : Bool) : (replay ((input b).indexed false)
    ((input b).indexed false).maskFacts Sccp.fifo 8 (fun _ => []) (input b).keys).isSome := by
  cases b <;> decide +kernel

private def pass (b : Bool) :=
  Motion.optimize ((input b).indexed false) Sccp.fifo (fun _ _ => true) (legal b)

private def inspect (u : FiniteUnit) :=
  (written (blockCode u 1),written (blockCode u 2),written (blockCode u 3),
    ((u.code.blocks 3).map Block.params).getD [])

theorem load_and_chain : inspect (pass false) = ([2,3],[4],[],[5]) := by
  simp only [pass,Motion.optimize,candidates,Join.optimize,scan,solved (l := (input false).indexed false) (done false)]
  decide +kernel

theorem write_prevents_hoisting : inspect (pass true) = ([],[],[2,3,4,5],[]) := by
  simp only [pass,Motion.optimize,candidates,Join.optimize,scan,solved (l := (input true).indexed false) (done true)]
  decide +kernel

#print axioms legal
#print axioms load_and_chain
#print axioms write_prevents_hoisting
end Optimizer.Sir.Execution.Motion.Examples
