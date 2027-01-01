import SirJoinSolve

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

structure Scan (u : FiniteUnit) (four : Bool) where
  layout : Typed.Layout u four
  clear : Certificate u four
  data : Data
  valid : Sound u four data
  want : Nat → Nat → Bool
  early : Nat → Nat → Bool

namespace Scan
variable (g : Scan u four) {i j : Nat} {p : Arc} {q : Pick u.code.width}
    {b : Block u.code.width} {e : Edge}

def answer (j c : Nat) (p : Arc) :=
  (onEdge g.layout g.clear g.data j p).bind fun facts => query g.layout g.clear facts c

def vote (j c i : Nat) :=
  ((incoming u j).findSome? fun p => if p.1 == i then g.answer j c p else none).getD false

def usable (j : Nat) (q : Pick u.code.width) (p : Arc) :=
  p.1 != j && p.2 != .unsupported &&
  (g.answer j q.cond p == some (q.vote p.1)) &&
  (g.early p.1 (q.value p.1) ||
   (ready u p.1 (owned u p.1) (q.value p.1) && decide (q.value p.1 ∉ owned u j)))

def eligible (j : Nat) (q : Pick u.code.width) :=
  let preds := incoming u j
  g.want j q.dst && !pathEntry j u.code.entry && !preds.isEmpty &&
    decide (preds.map Prod.fst).Nodup && preds.all (g.usable j q)

def edit (j : Nat) (inst : Instruction u.code.width) : Edit u.code.width :=
  match inst with
  | .localOp (.mux d c y n left right) =>
    let q : Pick u.code.width := ⟨d,c,y,n,left,right,g.vote j c⟩
    if g.eligible j q then .select q else .keep inst
  | _ => .keep inst

def rows (j : Nat) :=
  (((u.code.blocks j).map Block.instructions).getD []).map (g.edit j)

def plans (j : Nat) := picks (g.rows j)

theorem source (hb : u.code.blocks j = some b) : original (g.rows j) = b.instructions := by
  simp only [original,rows,hb,Option.map_some,Option.getD_some,List.map_map]
  conv => rhs; rw [← List.map_id b.instructions]
  apply List.map_congr_left
  intro inst _
  simp only [Function.comp_apply,edit]
  split
  · split <;> rfl
  · rfl

theorem accepted (mem : q ∈ g.plans j) :
    j ≠ u.code.entry ∧ ∀ p ∈ incoming u j, g.usable j q p := by
  obtain ⟨i,hi,hit⟩ := List.mem_filterMap.mp mem
  obtain ⟨inst,_,rfl⟩ := List.mem_map.mp hi
  have ok : g.eligible j q := by
    split at hit
    · contradiction
    rename_i p he
    cases hit
    unfold edit at he
    split at he
    · dsimp only at he
      split at he
      · cases he; assumption
      · contradiction
    · contradiction
  simp only [eligible,path_entry,Bool.and_eq_true,Bool.not_eq_true',beq_eq_false_iff_ne,
    List.all_eq_true] at ok
  exact ⟨ok.1.1.1.2,ok.2⟩

theorem usable_at (mem : q ∈ g.plans j) (arc : p ∈ incoming u j) :
    p.1 ≠ j ∧ p.2 ≠ .unsupported ∧
    g.answer j q.cond p = some (q.vote p.1) ∧
    (g.early p.1 (q.value p.1) ∨
    (available u p.1 (owned u p.1) (q.value p.1) ∧ q.value p.1 ∉ owned u j)) := by
  have h := (g.accepted mem).2 _ arc
  simp only [usable,Bool.and_eq_true,Bool.or_eq_true,bne_iff_ne,beq_iff_eq,ready_iff,decide_eq_true_eq] at h
  exact ⟨h.1.1.1,h.1.1.2,h.1.2,h.2⟩

def Stationary := ∀ i r, g.early i r = false

theorem present (fixed : g.Stationary) (mem : q ∈ g.plans j) (arc : p ∈ incoming u j) :
    available u p.1 (owned u p.1) (q.value p.1) ∧ q.value p.1 ∉ owned u j :=
  (g.usable_at mem arc).2.2.2.resolve_left (by simp [fixed p.1 _])

theorem entry : g.plans u.code.entry = [] :=
  List.eq_nil_iff_forall_not_mem.mpr fun _ mem => (g.accepted mem).1 rfl
end Scan

#print axioms Scan.source
#print axioms Scan.accepted
#print axioms Scan.usable_at
#print axioms Scan.entry
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

namespace Scan
variable (g : Scan u four) {i j : Nat} {p : Arc} {q : Pick u.code.width}
    {b t : Block u.code.width} {e : Edge} {v : Frame u.code.width}

theorem route (hb : u.code.blocks i = some b) (he : e ∈ successors b.term) :
    ∃ f, (i,f) ∈ incoming u e.target := by
  rw [← route_list i] at he
  obtain ⟨⟨z,k,f⟩,mem,rfl⟩ := List.mem_map.mp he
  have eq : k = i := by
    generalize b.term = term at mem
    cases term <;> simp [routes] at mem <;> grind
  subst k
  exact ⟨f,incoming_mem hb mem⟩

theorem ready_value (fixed : g.Stationary) (hb : u.code.blocks i = some b) (he : e ∈ successors b.term)
    (mem : q ∈ g.plans e.target) :
    after (available u i b.params) b.instructions (q.value i) := by
  obtain ⟨f,r⟩ := route hb he
  have early : available u i (owned u i) (q.value i) := (g.present fixed mem r).1
  rw [at_block hb] at early
  rcases early with localName | prior
  · exact (List.mem_append.mp localName).imp_left Or.inl
  · exact .inl (.inr prior)

theorem votes (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four i s) (step : Took u four i s e v) :
    Votes four u.code.signed i (g.rows e.target) v := by
  obtain ⟨p,hp,src,z,hit,known⟩ := along g.layout g.clear h read g.valid visit step
  intro q mem pre post eq done
  have voted := (g.usable_at mem hp).2.2.1
  simp only [answer,hit,Option.bind_some,src] at voted
  rw [g.source step.target] at eq
  have before : pre <+: step.dst.instructions := ⟨_,eq.symm⟩
  have snap := g.layout.snapshot g.clear h read (.step visit step) step.target before done
  have scope := h.scope step.target
  rw [eq] at scope
  exact queried snap (scope.parts.2.uses.1 q.cond List.mem_cons_self)
    (known _ step.target _ before) voted

theorem accurate (fixed : g.Stationary) (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four i s) (step : Took u four i s e v) :
    Accurate four u.code.signed i (g.rows e.target) v := by
  obtain ⟨p,hp,src,z,hit,known⟩ := along g.layout g.clear h read g.valid visit step
  refine ⟨?_,g.votes h read visit step⟩
  · intro q mem
    have away := (g.present fixed mem hp).2
    rw [src,at_block step.target,decls,List.mem_append] at away
    rw [g.source step.target]
    exact (not_or.mp away).2
theorem enters (fixed : g.Stationary) (h : Valid u) (read : Copies.Explicit u)
    (visit : Entered u four i s) (step : Took u four i s e v) :
    let ps := g.plans e.target
    let before := (body four u.code.signed step.src.instructions s).2.1
    ∃ t, transfer before (step.dst.params ++ dsts ps) (e.args ++ args ps i) before = some t ∧
      Accurate four u.code.signed i (g.rows e.target) v ∧ Early ps i v t := by
  have distinct : (dsts (g.plans e.target)).Nodup := by
    apply names
    rw [g.source step.target]
    exact (h.scope step.target).unique
  obtain ⟨f,r⟩ := route step.found (choose_mem step.choice)
  have nonlocal (q : Pick u.code.width) (mem : q ∈ g.plans e.target) : q.value i ∉ step.dst.params := by
    have away : q.value i ∉ owned u e.target := (g.present fixed mem r).2
    rw [at_block step.target,decls,List.mem_append] at away
    exact (not_or.mp away).1
  obtain ⟨t,tr,early⟩ := append_args step.move distinct nonlocal
  exact ⟨_,tr,g.accurate fixed h read visit step,early⟩

end Scan

#print axioms Scan.route
#print axioms Scan.ready_value
#print axioms Scan.votes
#print axioms Scan.accurate
#print axioms Scan.enters
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

namespace Scan
variable (g : Scan u four) {i j : Nat} {p : Arc} {q : Pick u.code.width}
    {b t : Block u.code.width} {e : Edge} {v : Frame u.code.width}

def edge (i : Nat) (e : Edge) :=
  { e with args := e.args ++ args (g.plans e.target) i }

def term (i : Nat) : Terminator → Terminator
  | .jump e => .jump (g.edge i e)
  | .branch r y n => .branch r (g.edge i y) (g.edge i n)
  | k => k

def block (i : Nat) (b : Block u.code.width) : Block u.code.width :=
  ⟨b.params ++ dsts (g.plans i),edited (g.rows i),g.term i b.term⟩

def change : ExecutionUnit :=
  { u.code with blocks := fun i => (u.code.blocks i).map (g.block i) }

theorem no_args (hb : u.code.blocks i = some b)
    {c k : Nat} {cs : List (Nat × Nat)} (eq : b.term = .switch c cs k) (mem : e ∈ successors b.term) :
    g.edge i e = e := by
  have arc : (i,Trigger.unsupported) ∈ incoming u e.target := by
    apply incoming_mem hb
    rw [eq] at mem ⊢
    exact List.mem_map_of_mem mem
  have no : g.plans e.target = [] :=
    List.eq_nil_iff_forall_not_mem.mpr fun q h => (g.usable_at h arc).2.1 rfl
  simp [edge,no,args]

theorem paths (hb : u.code.blocks i = some b) :
    successors (g.term i b.term) = (successors b.term).map (g.edge i) := by
  generalize he : b.term = k
  cases k with
  | switch =>
    rw [← he]
    have fixed : (successors b.term).map (g.edge i) = successors b.term :=
      (List.map_congr_left (g := id) fun _ mem => g.no_args hb he mem).trans (List.map_id _)
    rw [fixed,he]; rfl
  | _ => rfl

theorem taken (hb : u.code.blocks i = some b) (s : Frame u.code.width) :
    choose (g.term i b.term) s = (choose b.term s).map (g.edge i) id := by
  generalize he : b.term = k
  cases k with
  | branch => simp only [term,choose]; split <;> rfl
  | switch =>
    have act : g.term i b.term = b.term := by rw [he]; rfl
    rw [← he, act]
    cases pick : choose b.term s with
    | inr => rfl
    | inl e => simp [g.no_args hb he (choose_mem pick)]
  | _ => rfl

def unit : FiniteUnit where
  code := g.change
  keys := u.keys
  covers := by
    intro i b hb
    obtain ⟨_,h,_⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ h
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨b,hb⟩ := u.entry_block
      exact ⟨g.block u.code.entry b, by simp [change,hb]⟩
    intro pc a ha e mem
    obtain ⟨b,hb,rfl⟩ := Option.map_eq_some_iff.mp ha
    rw [block] at mem
    simp only [g.paths hb] at mem
    obtain ⟨e,h,rfl⟩ := List.mem_map.mp mem
    obtain ⟨t,ht,fit⟩ := FiniteUnit.target_block hb h
    exact ⟨g.block e.target t,by simp [change,edge,ht],by simp [block,change,edge,fit,widths _ pc]⟩

end Scan

#print axioms Scan.no_args
#print axioms Scan.paths
#print axioms Scan.taken
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

theorem reduced {w : Nat → Nat} {xs : List (Edit w)} {k : Terminator} {a b : SSA.Set}
    (h : defined k (original xs) a) (more : ∀ r, a r ∨ r ∈ dsts (picks xs) → b r) :
    defined k (edited xs) b := by
  induction xs generalizing a b with
  | nil => exact fun r m => more _ (.inl (h r m))
  | cons x xs ih =>
    cases x with
    | keep inst =>
      refine ⟨fun r m => more _ (.inl (h.1 r m)),ih h.2 ?_⟩
      rintro r ((earlier | new) | arg)
      · exact .inl (more _ (.inl earlier))
      · exact .inr new
      · exact .inl (more _ (.inr arg))
    | select p =>
      apply ih h.2
      rintro r ((earlier | new) | arg)
      · exact more _ (.inl earlier)
      · have eq : some p.dst = some r := new
        cases eq
        exact more _ (.inr List.mem_cons_self)
      · exact more _ (.inr (List.mem_cons_of_mem _ arg))

namespace Scan
variable (g : Scan u four) {i j : Nat} {p : Arc} {q : Pick u.code.width}
    {b t : Block u.code.width} {e : Edge} {v : Frame u.code.width}

theorem cfg : edges g.unit = edges u := by
  funext i
  cases hb : u.code.blocks i with
  | none => simp [edges,unit,change,hb]
  | some b => simp [edges,unit,change,hb,block,g.paths hb,Function.comp_def,edge]

theorem perm (i : Nat) : (owned u i).Perm (owned g.unit i) := by
  cases hb : u.code.blocks i with
  | none => simp [owned,hb,unit,change]
  | some b =>
    have perm := declared (g.rows i)
    rw [g.source hb] at perm
    simp only [owned,hb,unit,change,Option.map_some,Option.getD_some,decls,block,List.append_assoc]
    exact perm.append_left _

theorem sites_perm : (sites u).Perm (sites g.unit) := by
  refine (owned_perm u).trans (List.Perm.trans ?_ (owned_perm g.unit).symm)
  change (u.keys.flatMap (owned u)).Perm (u.keys.flatMap (owned g.unit))
  induction u.keys with
  | nil => exact .nil
  | cons i xs ih => exact (g.perm i).append ih

theorem prior_new (h : prior u i r) : prior g.unit i r := by
  obtain ⟨j,ne,dom,mem⟩ := prior_iff.mp h
  refine prior_iff.mpr ⟨_,ne,?_,(g.perm _).mem_iff.mp mem⟩
  unfold dominates
  rw [g.cfg]
  exact dom

theorem end_ready (hb : u.code.blocks i = some b)
    (h : after (available u i b.params) b.instructions r) :
    after (available g.unit i (g.block i b).params) (g.block i b).instructions r := by
  have target : g.unit.code.blocks i = some (g.block i b) := by simp [unit,change,hb]
  have use (mem : r ∈ decls b) :
      after (available g.unit i (g.block i b).params) (g.block i b).instructions r := by
    have perm := g.perm i
    rw [at_block hb,at_block target] at perm
    exact (List.mem_append.mp (perm.mem_iff.mp mem)).imp_left Or.inl
  rcases h with (param | earlier) | store
  · exact use (List.mem_append_left _ param)
  · exact .inl (.inr (g.prior_new earlier))
  · exact use (List.mem_append_right _ store)

theorem controls (i : Nat) (k : Terminator) : controlUses (g.term i k) = controlUses k := by
  cases k <;> rfl

theorem available_end (fixed : g.Stationary) (h : Valid u) (hb : u.code.blocks i = some b) (m : r ∈ termUses (g.term i b.term)) :
    after (available u i b.params) b.instructions r := by
  have old := (h.uses i b hb).terminal
  rw [termUses,g.paths hb,g.controls] at m
  rcases List.mem_append.mp m with cond | args
  · exact old _ (List.mem_append_left _ cond)
  obtain ⟨e,m,v⟩ := List.mem_flatMap.mp args
  obtain ⟨orig,he,rfl⟩ := List.mem_map.mp m
  rcases List.mem_append.mp v with prev | extra
  · exact old _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨_,he,prev⟩))
  obtain ⟨p,mem,rfl⟩ := List.mem_map.mp extra
  exact g.ready_value fixed hb he mem

theorem preserves (fixed : g.Stationary) (h : Valid u) : Valid g.unit := by
  constructor
  · rw [g.cfg]; exact h.reachable
  · exact g.sites_perm.nodup_iff.mp h.unique
  · intro i b hb
    obtain ⟨b,hit,rfl⟩ := Option.map_eq_some_iff.mp hb
    have orig := h.uses _ _ hit
    rw [← g.source hit] at orig
    refine (reduced orig ?_).finish (fun _ m => g.end_ready hit (g.available_end fixed h hit m))
    rintro r ((prev | prior) | added)
    · exact .inl (List.mem_append_left _ prev)
    · exact .inr (g.prior_new prior)
    · exact .inl (List.mem_append_right _ added)
end Scan

#print axioms reduced
#print axioms Scan.cfg
#print axioms Scan.perm
#print axioms Scan.sites_perm
#print axioms Scan.prior_new
#print axioms Scan.end_ready
#print axioms Scan.available_end
#print axioms Scan.preserves
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

namespace Scan
variable (g : Scan u four) {i j : Nat} {p : Arc} {q : Pick u.code.width}
    {b t : Block u.code.width} {e : Edge} {v : Frame u.code.width}

def rel (i : Nat) (s : Frame u.code.width) (j : Nat) (t : Frame u.code.width) :=
  i = j ∧ Entered u four i s ∧ ∃ prev, Accurate four u.code.signed prev (g.rows i) s ∧
    Early (g.plans i) prev s t

theorem begin_at (mem : Memory) (seed : Seed) :
    g.rel u.code.entry (preload u.code.width mem seed) u.code.entry (preload u.code.width mem seed) := by
  refine ⟨rfl,.start _ _,0,?_,?_⟩
  · have empty : picks (g.rows u.code.entry) = [] := g.entry
    simp [Accurate,Untouched,Votes,empty]
  · rw [g.entry]; exact .empty _ _

theorem finish_sound (fixed : g.Stationary) (h : Valid u) (read : Copies.Explicit u)
    (hb : u.code.blocks i = some b) (visit : Entered u four i s)
    (done : (body four u.code.signed b.instructions s).2.2 = none) :
    let out := (body four u.code.signed b.instructions s).2.1
    ControlRel g.rel (finish u.code b.term out) (finish g.change (g.term i b.term) out) := by
  let out := (body four u.code.signed b.instructions s).2.1
  simp only [finish,change,g.taken hb]
  cases choice : choose b.term out with
  | inr => exact .exit _ rfl
  | inl e =>
    obtain ⟨dest,ht,fit⟩ := FiniteUnit.target_block hb (choose_mem choice)
    obtain ⟨v,_,move,_,_⟩ := FrameLink.transfer (s := out) (t := out) (ys := e.args)
      (FrameLink.refl (fun _ => True) out) fit rfl
    let run : Took u four i s e v := ⟨b,dest,hb,ht,done,choice,move⟩
    obtain ⟨t,next,legit,early⟩ := g.enters fixed h read visit run
    change transfer out (dest.params ++ dsts (g.plans e.target)) (e.args ++ args (g.plans e.target) i)
      out = some t at next
    dsimp only [out] at move next
    simp only [Sum.map_inl,edge,ht,Option.map_some,Option.bind_some,move,block,next]
    exact .go ⟨rfl,.step visit run,i,legit,early⟩

theorem sound (fixed : g.Stationary) (h : Valid u) (read : Copies.Explicit u) :
    Related (lower four u.code) (lower four g.unit.code) := by
  refine ⟨g.rel, by simp [lower, signature, unit, change, block, g.entry, dsts, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl seed
    exact g.begin_at m seed
  rintro i s _ t ⟨rfl,visit,prev,votes,early⟩
  simp only [lower,unit,change]
  cases hb : u.code.blocks i with
  | none =>
    have empty : g.plans i = [] := by simp [plans,picks,rows,hb]
    rw [empty] at early
    rw [early.equal]
    exact ⟨rfl,.exit _ rfl⟩
  | some b =>
    have scope := h.scope hb
    have sub := FiniteUnit.rows_subset hb (fun _ b => b.instructions)
    rw [← g.source hb] at scope sub
    obtain ⟨events,stop,world,eq⟩ := aligned scope (fun _ m => read _ (sub m)) votes early
    rw [g.source hb] at events stop world eq
    simp only [Option.map_some,block,← events,← stop]
    refine ⟨trivial,?_⟩
    cases done : (body four u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ world
    | none =>
      rw [← eq done]
      exact g.finish_sound fixed h read hb visit done

end Scan

#print axioms Scan.begin_at
#print axioms Scan.finish_sound
#print axioms Scan.sound
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

open VectorQueue (Policy)

def scan (l : Typed.Layout u four) (policy : Policy) (want : Nat → Nat → Bool)
    (h : Valid u) (read : Copies.Explicit u) : Scan u four :=
  let m := l.maskFacts
  ⟨l,m,solve l m policy,(fixed l m policy h read).1,want,fun _ _ => false⟩

variable (l : Typed.Layout u four) (policy : Policy) (want : Nat → Nat → Bool) (h : Valid u)

def optimize (h : Valid u) : FiniteUnit :=
  if clean : !(instructions u).any (fun i => (info i).readsAll) then
    (scan l policy want h (by simpa [Copies.Explicit] using clean)).unit
  else u

theorem preserves : Valid (optimize l policy want h) := by
  unfold optimize
  split
  · exact Scan.preserves _ (fun _ _ => rfl) h
  · exact h

theorem sound : Related (lower four u.code) (lower four (optimize l policy want h).code) := by
  unfold optimize
  split
  · rename_i clean
    exact Scan.sound _ (fun _ _ => rfl) h (by simpa [Copies.Explicit] using clean)
  · exact .refl _

theorem all_inputs {α V : Type} (four : Bool) (view : Memory → V) (roots : Roots α)
    (units : α → Typed.Source) (valid : ∀ i, Valid ((units i).unit four)) :
    Equivalent four view (roots.map fun i => ((units i).unit four).code)
      (roots.map fun i => (optimize ((units i).indexed four) policy want (valid i)).code) :=
  equivalent_of_units roots _ _ _ _ fun i => sound _ _ _ (valid i)

#print axioms preserves
#print axioms sound
#print axioms all_inputs
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

open VectorQueue (Policy)

/-- Executable check of a finished worklist. A short bound yields no
    answer. The theorem for the optimization itself uses total drain. -/
def replay (l : Typed.Layout u four) (m : Certificate u four) (p : Policy) :
    Nat → Data → List Nat → Option Data
  | _,d,[] => some d
  | 0,_,_::_ => none
  | n+1,d,i::xs =>
    if changed l m d i then replay l m p n (put l m d i) (p.merge xs (edges u i))
    else replay l m p n d xs

theorem replayed {p : Policy} {n : Nat} {d : Data} {s : State l m} {todo : List Nat}
    (h : replay l m p n s.facts todo = some d) : (s.drain p todo).facts = d := by
  induction n generalizing s todo with
  | zero =>
    cases todo with
    | nil => rw [State.drain]; exact Option.some.inj h
    | cons => contradiction
  | succ n ih =>
    cases todo with
    | nil => rw [State.drain]; exact Option.some.inj h
    | cons =>
      rw [State.drain]
      rw [replay] at h
      split
      · rename_i hit
        rw [if_pos hit] at h
        exact ih h
      · rename_i miss
        rw [if_neg miss] at h
        exact ih h

theorem solved {p : Policy} {n : Nat}
    (done : (replay l m p n (fun _ => []) u.keys).isSome) :
    solve l m p = (replay l m p n (fun _ => []) u.keys).getD (fun _ => []) := by
  cases e : replay l m p n (fun _ => []) u.keys with
  | none => rw [e] at done; contradiction
  | some d => exact replayed (s := start l m) e

#print axioms replayed
#print axioms solved
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join.Examples
open Typed SSA

private def w (r : Nat) := if 3 ≤ r ∧ r < 6 then 1 else 4

private def input : Source where
  width := w
  sign := fun _ => false
  bit := fun _ => true
  entry := 0
  nodes := fun i => match i with
    | 0 => some ⟨[],[.other (.load 0 0 0), .expr 1 (.imm 3 0) trivial, .expr 2 (.imm 5 0) trivial,
        .expr 3 (.binary ⟨.Eq,by decide⟩ 0 1) trivial],.branch 3 ⟨1,[]⟩ ⟨2,[]⟩⟩
    | 1 => some ⟨[],[],.jump ⟨3,[]⟩⟩
    | 2 => some ⟨[],[],.jump ⟨3,[]⟩⟩
    | 3 => some ⟨[],[
        .expr 4 (.binary ⟨.NeWildcard,by decide⟩ 0 1) trivial,
        .expr 5 (.unary .logicNot 4) rfl,
        .expr 6 (.mux 3 1 2) ⟨rfl,rfl⟩,
        .expr 7 (.mux 4 1 2) ⟨rfl,rfl⟩,
        .expr 8 (.mux 5 1 2) ⟨rfl,rfl⟩,
        .other (.runtimeEvent 8 [6,7,8])],.ret⟩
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

theorem legal (four : Bool) : Valid (input.unit four) := by
  apply check_iff.mp
  cases four <;> decide +kernel

private theorem read (four : Bool) : Copies.Explicit (input.unit four) := by
  have ok : !(Dce.instructions (input.unit four)).any (fun i => (Dce.info i).readsAll) := by
    cases four <;> decide +kernel
  simpa [Copies.Explicit] using ok

private def pass (four : Bool) :=
  scan (input.indexed four) Sccp.fifo (fun _ _ => true) (legal four) (read four)

private def inspect (s : Scan (input.unit false) false) :=
  (dsts (s.plans 3), args (s.plans 3) 1, args (s.plans 3) 2, written (edited (s.rows 3)))

private theorem done (four : Bool) : (replay (input.indexed four)
    (input.indexed four).maskFacts Sccp.fifo 8 (fun _ => []) input.keys).isSome := by
  cases four <;> decide +kernel

theorem inverted_batch :
    inspect (pass false) = ([6,7,8],[1,2,1],[2,1,2],[4,5]) := by
  simp only [pass,scan,solved (l := input.indexed false) (done false)]
  decide +kernel

theorem masked_load : dsts ((pass true).plans 3) = [] := by
  simp only [pass,scan,solved (l := input.indexed true) (done true)]
  decide +kernel

#print axioms masked_load
#print axioms legal
#print axioms inverted_batch
end Optimizer.Sir.Execution.Join.Examples
