import SirAlgebraic
import SirRedirect
import SirSSAPipeline
import SirSimulation
import SirSpeculation

/- A single CFG edit. The new fragment can leave through any existing
   edge with the right parameter types. A reachability sweep collects
   blocks that lost their last incoming edge. -/
namespace Optimizer.Sir.Execution

structure Point (u : FiniteUnit) where
  pc : Nat
  code : Code u.code.width
  term : Terminator
  typed : ∀ e ∈ successors term, ∃ b,
    u.code.blocks e.target = some b ∧ b.params.map u.code.width = e.args.map u.code.width

namespace Point
open SSA Dce
variable {u : FiniteUnit} (p : Point u)
  {i : Nat} {b : Block u.code.width} {four : Bool} {s t : Frame u.code.width}

def block (i : Nat) (b : Block u.code.width) :=
  if i = p.pc then ⟨b.params, p.code, p.term⟩ else b

theorem params_block (i : Nat) (b : Block u.code.width) : (p.block i b).params = b.params := by
  unfold block; split <;> rfl

def change : ExecutionUnit := { u.code with
  blocks := fun i => (u.code.blocks i).map (p.block i) }

def unit : FiniteUnit where
  code := p.change
  keys := u.keys
  covers := by
    intro i b hb
    obtain ⟨a, found, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers i a found
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨b,hb⟩ := u.entry_block
      exact ⟨p.block u.code.entry b, by simp [change,hb]⟩
    intro i b hb e he
    obtain ⟨a, found, rfl⟩ := Option.map_eq_some_iff.mp hb
    have existsDst : ∃ t, u.code.blocks e.target = some t ∧
        t.params.map u.code.width = e.args.map u.code.width := by
      unfold block at he
      split at he
      · exact p.typed e he
      · exact FiniteUnit.target_block found he
    obtain ⟨t,ht,hp⟩ := existsDst
    exact ⟨p.block e.target t, by simp [change,ht], by rw [params_block]; exact hp⟩

theorem finish_eq (k : Terminator) (s : Frame u.code.width) :
    finish p.change k s = finish u.code k s := by
  simp only [finish, change]
  cases choose k s with
  | inr => rfl
  | inl e =>
    cases hb : u.code.blocks e.target <;> simp [hb, params_block]
    rename_i dst
    cases transfer s dst.params e.args s <;> rfl

def eval (u : FiniteUnit) (four : Bool) (xs : Code u.code.width) (k : Terminator)
    (s : Frame u.code.width) : List RuntimeEvent × Control u.code.width :=
  let (es,t,stop) := body four u.code.signed xs s
  (es, match stop with
    | some err => .exit err t.world
    | none => finish u.code k t)

theorem runs (hb : u.code.blocks i = some b) (four : Bool) (s : Frame u.code.width) :
    (lower four u.code).runBlock i s = eval u four b.instructions b.term s := by
  simp only [lower,hb,eval]
  rfl

theorem runs_change (hb : u.code.blocks i = some b) (four : Bool) (s : Frame u.code.width) :
    (lower four p.unit.code).runBlock i s =
      eval u four (p.block i b).instructions (p.block i b).term s := by
  rw [runs (u := p.unit) (b := p.block i b) (by simp [unit, change, hb])]
  simp only [eval, unit, p.finish_eq]
  rfl

def rel (u : FiniteUnit) (four : Bool) (i : Nat) (s : Frame u.code.width)
    (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ Entered u four i s ∧ FrameLink (available u i (params u i)) s t

def Match (u : FiniteUnit) (four : Bool) (i : Nat) (s : Frame u.code.width)
    (out : List RuntimeEvent × Control u.code.width) :=
  ∃ c, RunBlocks (lower four u.code) i s out.1 c ∧ ControlRel (rel u four) c out.2

#print axioms params_block
#print axioms finish_eq
#print axioms runs_change
end Point
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution

theorem RunBlocks.append {u : Executable} {i s j t es fs c}
    (l : RunBlocks u i s es (.go j t)) (r : RunBlocks u j t fs c) :
    RunBlocks u i s (es ++ fs) c := by
  generalize eq : Control.go j t = k at l
  induction l with
  | last step => cases eq; exact .cons step r
  | cons step _ ih =>
    rw [List.append_assoc]
    exact .cons step (ih eq)


structure Groups (u v : Executable) (rel : FrameRel u v) : Prop where
  params : u.params = v.params
  start : ∀ m seed, rel u.entry (preload u.width m seed) v.entry (preload v.width m seed)
  step : ∀ i s j t, rel i s j t → ∃ c, RunBlocks u i s (v.runBlock j t).1 c ∧
    ControlRel rel c (v.runBlock j t).2

def Packed (u v : Executable) := ∃ rel, Groups u v rel

variable {u v w : Executable} {r : FrameRel u v}

theorem Groups.run (h : Groups u v r) {i s j t es c}
    (p : RunBlocks v j t es c) (start : r i s j t) :
    ∃ d, RunBlocks u i s es d ∧ ControlRel r d c := by
  induction p generalizing i s with
  | last eq =>
    obtain ⟨_,a,b⟩ := h.step _ _ _ _ start
    rw [eq] at a b
    exact ⟨_,a,b⟩
  | cons eq _ ih =>
    obtain ⟨_,a,b⟩ := h.step _ _ _ _ start
    rw [eq] at a b
    cases b with
    | go ready =>
      obtain ⟨_,p,next⟩ := ih ready
      exact ⟨_,a.append p,next⟩

theorem Packed.trans (a : Packed u v) (b : Packed v w) : Packed u w := by
  obtain ⟨r,h⟩ := a
  obtain ⟨q,k⟩ := b
  refine ⟨fun i s y z => ∃ j t, r i s j t ∧ q j t y z, h.params.trans k.params, ?_, ?_⟩
  · exact fun m seed => ⟨_,_,h.start m seed,k.start m seed⟩
  rintro i s y z ⟨j,t,first,last⟩
  obtain ⟨_,path,ctrl⟩ := k.step _ _ _ _ last
  obtain ⟨_,steps,mid⟩ := h.run path first
  refine ⟨_,steps,?_⟩
  generalize (w.runBlock y z).2 = d at *
  cases mid with
  | exit _ same =>
    cases ctrl with | exit _ eq => exact .exit _ (same.trans eq)
  | go interior =>
    cases ctrl with | go rest => exact .go ⟨_,_,interior,rest⟩

theorem Packed.aligned (h : Packed u v) : Aligned Eq u v := by
  obtain ⟨r,sim⟩ := h
  refine ⟨r,sim.params,?_,?_⟩
  · rintro m _ rfl; exact sim.start m
  · intro i s j t pair
    obtain ⟨_,steps,ctrl⟩ := sim.step i s j t pair
    exact .pack steps ctrl

theorem Related.packed (h : Related u v) : Packed u v := by
  obtain ⟨r,sim⟩ := h
  refine ⟨r, sim.params, fun m => sim.start m m rfl,?_⟩
  intro i s j t pair
  obtain ⟨events,ctrl⟩ := sim.block i s j t pair
  exact ⟨_,.last (Prod.ext events rfl),ctrl⟩

#print axioms RunBlocks.append
#print axioms Groups.run
#print axioms Packed.trans
#print axioms Packed.aligned
#print axioms Related.packed
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Point
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {i : Nat} {b : Block u.code.width}
  {s t v : Frame u.code.width}

theorem terminal (h : Valid u) (visit : Entered u four i s)
    (hb : u.code.blocks i = some b)
    (done : (body four u.code.signed b.instructions s).2.2 = none)
    (link : FrameLink (after (available u i b.params) b.instructions)
      (body four u.code.signed b.instructions s).2.1 v) :
    ControlRel (rel u four)
      (finish u.code b.term (body four u.code.signed b.instructions s).2.1)
      (finish u.code b.term v) := by
  have use := (h.uses _ _ hb).terminal
  let x := (body four u.code.signed b.instructions s).2.1
  change ControlRel _ (finish u.code b.term x) _
  simp only [finish, link.chosen use]
  cases picked : choose b.term x with
  | inr =>
    exact .exit _ link.world
  | inl e =>
    have he := choose_mem picked
    obtain ⟨dst,ht,fit⟩ := FiniteUnit.target_block hb he
    have args : e.args.map (val x) = e.args.map (val v) := by
      apply List.map_congr_left
      exact fun r m => congrArg (Value.mk _) (link.regs r
        (use _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e,he,m⟩))))
    obtain ⟨a,z,l,r,post⟩ := (link.sub (b := prior u e.target)
      (fun _ old => across hb (edge_in hb he) old)).transfer fit args
    have run : Took u four i s e a := ⟨b,dst,hb,ht,done,picked,l⟩
    change transfer x dst.params e.args x = some a at l
    simp only [ht, Option.bind_some, l, r]
    apply ControlLink.go
    exact ⟨rfl,.step visit run, by simpa only [params, ht, Option.map_some,
      Option.getD_some] using post⟩

theorem ordinary (h : Valid u) (read : Copies.Explicit u) (visit : Entered u four i s)
    (hb : u.code.blocks i = some b) (link : FrameLink (available u i b.params) s t) :
    Match u four i s (eval u four b.instructions b.term t) := by
  obtain ⟨events, status, world, carry⟩ := link.same_body (h.uses _ _ hb)
    (fun _ m => read _ (FiniteUnit.rows_subset hb (fun _ b => b.instructions) m))
    four u.code.signed
  refine ⟨(eval u four b.instructions b.term s).2, .last ?_, ?_⟩
  · rw [runs hb]
    exact Prod.ext events rfl
  · simp only [eval, ← status]
    cases done : (body four u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ world
    | none => exact terminal h visit hb done (carry done)

def Local (p : Point u) (four : Bool) :=
  ∀ b, u.code.blocks p.pc = some b → ∀ s t, Entered u four p.pc s →
    FrameLink (available u p.pc b.params) s t → Match u four p.pc s (eval u four p.code p.term t)

theorem sound (h : Valid u) (read : Copies.Explicit u) {p : Point u} (proof : p.Local four) :
    Packed (lower four u.code) (lower four p.unit.code) := by
  refine ⟨rel u four, by simp [lower, signature, unit, change, params_block, Option.map_map, Function.comp_def], ?_, ?_⟩
  · intro m seed
    exact ⟨rfl,.start _ _,.refl ..⟩
  rintro i s _ t ⟨rfl,visit,link⟩
  cases hb : u.code.blocks i with
  | none =>
    refine ⟨.exit .invalid s.world, .last ?_, ?_⟩
    · simp [lower,unit,change,hb]
    · simp only [lower,unit,change,hb,Option.map_none]
      exact .exit _ link.world
  | some b =>
    simp only [params, hb, Option.map_some, Option.getD_some] at link
    have ok : Match u four i s ((lower four p.unit.code).runBlock i t) := by
      rw [p.runs_change hb]
      by_cases eq : i = p.pc
      · subst i; simpa only [block, ↓reduceIte] using proof b hb _ _ visit link
      · simpa only [block, eq, ↓reduceIte] using ordinary h read visit hb link
    exact ok

#print axioms terminal
#print axioms ordinary
#print axioms sound
end Optimizer.Sir.Execution.Point

namespace Optimizer.Sir.Execution.SSA
variable {u : FiniteUnit} {i j r : Nat} {b : Block u.code.width}

def decls {w} (b : Block w) := b.params ++ written b.instructions
def owned (u : FiniteUnit) (i : Nat) :=
  ((u.code.blocks i).map decls).getD []

theorem at_block (hb : u.code.blocks i = some b) : owned u i = decls b := by
  simp [owned,hb]

private theorem interleave {α β : Type} (f g : α → List β) (xs : List α) :
    (xs.flatMap f ++ xs.flatMap g).Perm (xs.flatMap fun x => f x ++ g x) := by
  induction xs with
  | nil => exact .nil
  | cons x xs ih =>
    simp only [List.flatMap_cons, List.append_assoc]
    apply List.Perm.append_left
    rw [← List.append_assoc]
    exact (List.perm_append_comm.append_right _).trans (by
      rw [List.append_assoc]; exact ih.append_left _)

theorem owned_perm (u : FiniteUnit) : (sites u).Perm (u.keys.flatMap (owned u)) := by
  simp only [sites, FiniteUnit.rows]
  apply (interleave _ _ _).trans
  apply List.Perm.of_eq
  apply congrArg (fun f => u.keys.flatMap f)
  funext i
  cases hb : u.code.blocks i <;> simp [owned,hb,decls]

theorem Valid.owned (h : Valid u) (i : Nat) : (SSA.owned u i).Nodup := by
  cases hb : u.code.blocks i with
  | none => simp [SSA.owned,hb]
  | some b =>
    exact (List.pairwise_flatMap.mp ((owned_perm u).nodup_iff.mp h.unique)).1 i (u.covers _ _ hb)

theorem Valid.owner (h : Valid u) (a : r ∈ SSA.owned u i) (b : r ∈ SSA.owned u j) : i = j := by
  have key (x : Nat) (m : r ∈ SSA.owned u x) : x ∈ u.keys := by
    cases hb : u.code.blocks x with
    | none => simp [SSA.owned,hb] at m
    | some => exact u.covers _ _ hb
  exact Classical.byContradiction fun ne => Schedule.rows_unique
    ((owned_perm u).nodup_iff.mp h.unique) (key j b) (key i a) ne b a

theorem distinct_sites (keys : u.keys.Nodup) (localKeys : ∀ i ∈ u.keys, (owned u i).Nodup)
    (unique : ∀ i ∈ u.keys, ∀ j ∈ u.keys, ∀ r ∈ owned u i, r ∈ owned u j → i = j) :
    (sites u).Nodup := by
  apply (owned_perm u).nodup_iff.mpr
  refine List.pairwise_flatMap.mpr ⟨localKeys, List.Pairwise.imp_of_mem ?_ keys⟩
  rintro i j hi hj ne r a _ b rfl
  exact ne (unique i hi j hj _ a b)

theorem prior_iff :
    prior u i r ↔ ∃ j, j ≠ i ∧ dominates u j i ∧ r ∈ owned u j := by
  constructor
  · rintro ⟨j,t,hb,ne,dom,mem⟩
    exact ⟨_,ne,dom,by rw [at_block hb]; exact List.mem_append.mpr mem⟩
  · rintro ⟨j,ne,dom,mem⟩
    cases hb : u.code.blocks j with
    | none => simp [owned,hb] at mem
    | some t =>
      rw [at_block hb] at mem
      exact ⟨_,_,hb,ne,dom,List.mem_append.mp mem⟩

#print axioms owned_perm
#print axioms Valid.owner
#print axioms distinct_sites
#print axioms prior_iff
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce
variable {u : FiniteUnit} {i j : Nat} {b z : Block u.code.width} {e : Edge}
  {xs : Code u.code.width} {args : List Nat}

/-- The short side of a triangle passes arguments straight to the join.
    Other sides enter an unparameterized block and take its only jump. -/
inductive Arm (u : FiniteUnit) (j : Nat) : Edge → Code u.code.width → List Nat → Prop where
  | direct (args : List Nat) : Arm u j ⟨j,args⟩ [] args
  | via {q : Nat} {xs : Code u.code.width} {args : List Nat}
      (other : q ≠ j) (found : u.code.blocks q = some ⟨[],xs,.jump ⟨j,args⟩⟩) :
      Arm u j ⟨q,[]⟩ xs args

def scope (u : FiniteUnit) (i : Nat) (b : Block u.code.width) :=
  after (available u i b.params) b.instructions

namespace Arm
variable (h : Arm u j e xs args) (hb : u.code.blocks i = some b) (he : e ∈ successors b.term)
include h hb he

theorem target (hz : u.code.blocks j = some z) : z.params.map u.code.width = args.map u.code.width := by
  have dst : ∃ t, u.code.blocks j = some t ∧ t.params.map u.code.width = args.map u.code.width := by
    cases h with
    | direct => exact FiniteUnit.target_block hb he
    | via _ hit => exact FiniteUnit.target_block hit (e := ⟨j,args⟩) List.mem_cons_self
  rw [hz] at dst
  simpa using dst

theorem prior_at_join {r : Nat} (m : prior u j r) : after (scope u i b) xs r := by
  cases h with
  | direct => exact .inl (across hb (edge_in hb he) m)
  | via _ hit =>
    rcases across hit (edge_in hit (e := ⟨j,args⟩) List.mem_cons_self) m with (arg | old) | d
    · contradiction
    · exact .inl (across hb (edge_in hb he) old)
    · exact .inr d

theorem uses (valid : Valid u) : defined (.jump ⟨j,args⟩) xs (scope u i b) := by
  cases h with
  | direct args =>
    intro r m
    have use : r ∈ args := by simpa [termUses, successors, Projected.controlUses] using m
    exact (valid.uses _ _ hb).terminal _ (List.mem_append_right _
      (List.mem_flatMap.mpr ⟨_,he,use⟩))
  | via _ hit =>
    apply (valid.uses _ _ hit).extend
    rintro r (arg | old)
    · contradiction
    · exact across hb (edge_in hb he) old

omit hb he in
theorem order (valid : Valid u) : xs.Pairwise Schedule.Before := by
  cases h with
  | direct => exact .nil
  | via _ hit => exact Schedule.ssa valid hit

theorem travel {four : Bool} {s v l a : Frame u.code.width} {es : List RuntimeEvent}
    (visit : Entered u four i s) (head : body four u.code.signed b.instructions s = (es,v,none))
    (picked : choose b.term v = .inl e) (run : body four u.code.signed xs v = ([],l,none))
    (hz : u.code.blocks j = some z) (tr : transfer l z.params args l = some a) :
    Entered u four j a ∧ RunBlocks (lower four u.code) i s es (.go j a) := by
  cases h with
  | direct =>
    have eq : v = l := (Prod.mk.inj (Prod.mk.inj run).2).1
    subst l
    have take : Took u four i s ⟨j,args⟩ a :=
      ⟨b,z,hb,hz,by simp [head],by simpa [head] using picked,by simpa [head] using tr⟩
    refine ⟨.step visit take, .last ?_⟩
    rw [Point.runs hb]
    simp only [Point.eval, head, finish, picked, hz, Option.bind_some, tr]
    rfl
  | @via q xs args _ hit =>
    have take : Took u four i s ⟨q,[]⟩ v :=
      ⟨b,_,hb,hit,by simp [head],by simpa [head] using picked,by simp [head,transfer]⟩
    have next : Took u four q v ⟨j,args⟩ a :=
      ⟨_,z,hit,hz,by simp [run],rfl,by simpa [run] using tr⟩
    refine ⟨.step (.step visit take) next, ?_⟩
    have step : (lower four u.code).runBlock i s = (es,.go q v) := by
      rw [Point.runs hb]
      simp only [Point.eval, head, finish, picked, hit, Option.bind_some, transfer]
      rfl
    have last : (lower four u.code).runBlock q v = ([],.go j a) := by
      rw [Point.runs hit]
      simp only [Point.eval, run, finish, choose, hz, Option.bind_some, tr]
      rfl
    simpa using RunBlocks.cons step (.last last)

#print axioms target
#print axioms prior_at_join
#print axioms uses
#print axioms order
#print axioms travel
end Arm
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.SSA
open Dce
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {s : Frame w} {xs : Code w} {k : Terminator} {i : Instruction w} {d : Nat}

/-- A pure assignment inside a successful SSA block can be recomputed
    at its end, including after later memory effects. -/
theorem Scoped.recompute (h : Scoped k xs a)
    (read : ∀ j ∈ xs, (info j).readsAll = false)
    (done : (body four sg xs s).2.2 = none)
    (mem : i ∈ xs) (dst : (info i).dst = some d)
    (f : Frame w → Word (w d))
    (value : ∀ v, (execute four sg i v).2.1.regs d = f v)
    (pure : ∀ v z, (∀ x ∈ required i, v.regs x = z.regs x) → f v = f z) :
    (body four sg xs s).2.1.regs d = f (body four sg xs s).2.1 := by
  induction xs generalizing s a with
  | nil => contradiction
  | cons j xs ih =>
    have tail : ∀ x ∈ xs, (info x).readsAll = false :=
      fun x m => read x (List.mem_cons_of_mem _ m)
    have stable (v : Frame w) (x) (m : afterDef a j x) :
        (body four sg xs v).2.1.regs x = v.regs x :=
      preserves_reg tail (fun hit => h.tail.fresh _ hit m)
    rw [body] at done ⊢
    generalize step : execute four sg j s = out at *
    obtain ⟨es, v, stop⟩ := out
    cases stop with
    | some => contradiction
    | none =>
      rcases List.mem_cons.mp mem with rfl | rest
      · have result := value s
        rw [step] at result
        refine (stable v d (.inr dst)).trans (result.trans (pure _ _ ?_))
        intro x mx
        have old := h.uses.1 x mx
        have eq := keeps four sg s i (read i List.mem_cons_self) (h.fresh_head old)
        rw [step] at eq
        exact (Subst.cast_congr rfl rfl eq).symm.trans (stable v x (.inl old)).symm
      · exact ih h.tail tail done rest

#print axioms Scoped.recompute
end Optimizer.Sir.Execution.SSA

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce Predicate
variable {w : Nat → Nat} {s t : Frame w} {c : Nat} {head xs : Code w} {sg : Nat → Bool}
  {flag four : Bool} {args inputs : List Nat} {k k' : Terminator} {a b : SSA.Set}

/-- The guarded-select planner forwards the true operand of an inner
    mux. Only the taken edge fixes that operand. -/
inductive Sources (head : Code w) (c : Nat) (xs : Code w) :
    Bool → List Nat → List Nat → Prop where
  | same (f : Bool) (rs : List Nat) : Sources head c xs f rs rs
  | guarded {d r y n : Nat} {hy : w y = w d} {hn : w n = w d}
      (sel : .localOp (.mux d r y n hy hn) ∈ xs)
      (ident : c = r ∨ Alu.unary w c r (Alu.toTwoState (w c)) ∈ head) :
      Sources head c xs true [d] [y]

namespace Sources
theorem defined (p : Sources head c xs flag args inputs)
    (ok : SSA.defined k xs a) (orig : ∀ x ∈ args, after a xs x) :
    ∀ x ∈ inputs, after a xs x := by
  cases p with
  | same => exact orig
  | guarded sel =>
    intro x m
    obtain rfl := List.mem_singleton.mp m
    exact ok.input sel (List.mem_cons_of_mem _ List.mem_cons_self)

theorem nonzero {r : Nat} (test : Matches true ((body four sg head s).2.1.regs c))
    (ident : c = r ∨ Alu.unary w c r (Alu.toTwoState (w c)) ∈ head)
    (ok : Scoped k head a) (read : ∀ i ∈ head, (info i).readsAll = false)
    (done : (body four sg head s).2.2 = none) :
    let v := (body four sg head s).2.1.regs r
    v.payload &&& ~~~v.mask ≠ 0 := by
  obtain ⟨clear,yes⟩ := test
  have hit := of_decide_eq_true yes
  rcases ident with rfl | mem
  · unfold Plane.Clear at clear
    simpa [clear] using hit
  have eq := ok.recompute read done mem (d := c) rfl
    (fun t => Alu.toTwoState (w c) (t.regs r)) (fun _ => by simp [write])
    (fun _ _ eq => congrArg _ (eq r List.mem_cons_self))
  rw [eq] at hit
  dsimp only
  intro miss
  simp only [Alu.toTwoState, miss] at hit
  exact hit (by simp)

theorem same_values (p : Sources head c xs flag args inputs)
    (test : Matches flag ((body four sg head s).2.1.regs c))
    (valid : Scoped k head a) (read : ∀ i ∈ head, (info i).readsAll = false)
    (done : (body four sg head s).2.2 = none)
    (ok : Scoped k' xs (after a head))
    (localRead : ∀ i ∈ xs, (info i).readsAll = false)
    (hc : after a head c)
    (run : body four sg xs (body four sg head s).2.1 = ([],t,none)) :
    inputs.map (val t) = args.map (val t) := by
  cases p with
  | same => rfl
  | @guarded d r y n hy hn sel ident =>
    have control := nonzero test ident valid read done
    have known : after a head r := ident.elim (fun he => he ▸ hc)
      (fun mem => valid.uses.input mem List.mem_cons_self)
    have kept : t.regs r = (body four sg head s).2.1.regs r := by
      have stable := preserves_reg (four := four) (sg := sg) (s := (body four sg head s).2.1)
        localRead (x := r) (fun m => ok.fresh _ m known)
      rw [run] at stable
      exact stable
    have eq := ok.recompute localRead (show (body four sg xs (body four sg head s).2.1).2.2 = none
      by rw [run]) sel (d := d) rfl
      (fun z => mux (z.regs r) (hy ▸ z.regs y) (hn ▸ z.regs n))
      (fun _ => by simp [execute, Sir.step, write]) (by
        intro l z regs
        simp only [regs r List.mem_cons_self, regs y (by exact List.mem_cons_of_mem _ List.mem_cons_self),
          regs n (by exact List.mem_cons_of_mem _ (List.mem_cons_of_mem _ List.mem_cons_self))])
    rw [run] at eq
    have same : t.regs d = (hy ▸ t.regs y : Word (w d)) := by
      refine eq.trans ?_
      dsimp only at control
      simp only [mux, kept, if_pos control]
    simp only [List.map_cons, List.map_nil, val, same]
    clear eq sel same
    generalize t.regs y = x
    generalize w y = width at *
    cases hy
    rfl

#print axioms defined
#print axioms nonzero
#print axioms same_values
end Sources
end Optimizer.Sir.Execution.Diamond
