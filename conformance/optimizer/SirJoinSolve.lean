import SirJoinFlow

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {d a b : Data} {j : Nat} {v : Fact} {z : Table}

def Inc (a b : Data) := ∀ i, a i ⊆ b i

theorem offered (inc : Inc a b) (h : Allows (offer l m a j) v) : Allows (offer l m b j) v := by
  unfold offer
  split
  · rename_i entry
    simpa only [offer, if_pos entry] using h
  apply (intersect_allows _ _).mpr
  intro x mem y hit
  obtain ⟨p,hp,rfl⟩ := List.mem_map.mp mem
  obtain ⟨z,hz,sub,_⟩ := monotone_edge l m j p (inc p.1) _ hit
  exact sub (includes h hp hz)

def Moving (l : Typed.Layout u four) (m : Certificate u four) (d : Data) :=
  ∀ i, ∀ v ∈ d i, Allows (offer l m d i) v

abbrev put (l : Typed.Layout u four) (m : Certificate u four) := VectorQueue.put (update l m)

theorem Moving.inc (h : Moving l m d) (j : Nat) : Inc d (put l m d j) := by
  intro i v hv
  rw [put,VectorQueue.put]
  split
  · subst i
    rw [update]
    cases hp : offer l m d j with
    | none => exact hv
    | some z => exact h _ _ hv _ hp
  · exact hv

theorem Moving.put (h : Moving l m d) (j : Nat) : Moving l m (Join.put l m d j) := by
  intro i v hv
  apply offered (h.inc j)
  rw [Join.put,VectorQueue.put] at hv
  split at hv
  · subst i
    intro z hz
    rw [update,hz] at hv
    exact hv
  · exact h i v hv

def columns (l : Typed.Layout u four) (m : Certificate u four) : Table :=
  u.keys.flatMap fun j => (incoming u j).flatMap fun p =>
    (onEdge l m (fun _ => []) j p).getD []

def Bounded (l : Typed.Layout u four) (m : Certificate u four) (d : Data) :=
  ∀ i, d i ⊆ columns l m

theorem has_edge {es : List (Option Table)} (hit : intersect es = some z) :
    ∃ y, some y ∈ es := by
  induction es with
  | nil => contradiction
  | cons x xs ih =>
    cases x with
    | none =>
      obtain ⟨y,h⟩ := ih hit
      exact ⟨_,List.mem_cons_of_mem _ h⟩
    | some t => exact ⟨_,List.mem_cons_self⟩

theorem Bounded.put (h : Bounded l m d) (known : j ∈ u.keys) :
    Bounded l m (Join.put l m d j) := by
  intro i v hv
  rw [Join.put,VectorQueue.put] at hv
  split at hv
  · subst i
    rw [update] at hv
    cases he : offer l m d j with
    | none => rw [he] at hv; exact h j hv
    | some z =>
      have allow : Allows (offer l m d j) v := by
        rw [he] at hv ⊢
        simpa [Allows] using hv
      unfold offer at he
      split at he
      · cases he
        exact (List.not_mem_nil (allow _ (by simp [offer, ‹pathEntry j u.code.entry = true›]))).elim
      obtain ⟨y,mem⟩ := has_edge he
      obtain ⟨p,hp,hit⟩ := List.mem_map.mp mem
      obtain ⟨x,hx,_,upper⟩ := monotone_edge l m (a := fun _ => []) (b := d) j p (List.nil_subset _) y hit
      rcases List.mem_append.mp (upper (includes allow hp hit)) with fresh | old
      · exact List.mem_flatMap.mpr ⟨j,known,List.mem_flatMap.mpr ⟨p,hp,by rw [hx]; exact fresh⟩⟩
      · exact h p.1 old
  · exact h i hv

#print axioms offered
#print axioms Moving.inc
#print axioms Moving.put
#print axioms has_edge
#print axioms Bounded.put
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {j : Nat} {d : Data}

def flags (d : Data) (i : Nat) (v : Fact) := decide (v ∈ d i)
def zero (_ : Fact) := false

theorem Bounded.grid (h : Bounded l m d) : VectorQueue.Bounded (columns l m) (flags d) zero := by
  intro i v outside
  exact decide_eq_false fun mem => outside (h i mem)

def capacity (l : Typed.Layout u four) (m : Certificate u four) (d : Data) :=
  VectorQueue.remaining u.keys (columns l m) zero (flags d)

def changed (l : Typed.Layout u four) (m : Certificate u four) (d : Data) (j : Nat) :=
  decide (j ∈ u.keys) && (update l m d j).any (fun v => decide (v ∉ d j))

theorem inside (hit : changed l m d j) : j ∈ u.keys :=
  of_decide_eq_true (Bool.and_eq_true_iff.mp hit).1

theorem progress (moving : Moving l m d) (bound : Bounded l m d) (hit : changed l m d j) :
    capacity l m (put l m d j) < capacity l m d := by
  apply VectorQueue.progress _ bound.grid (bound.put (inside hit)).grid j (inside hit)
  · intro eq
    obtain ⟨v,hv,fresh⟩ := List.any_eq_true.mp (Bool.and_eq_true_iff.mp hit).2
    have absent := of_decide_eq_true fresh
    simpa [flags,put,VectorQueue.put,hv,absent] using congrFun eq v
  · intro i v
    simpa [flags,zero] using (show v ∈ d i → v ∈ put l m d j i from fun mem => moving.inc j i mem)

theorem stable (moving : Moving l m d) (known : j ∈ u.keys) (same : ¬ changed l m d j) :
    ∀ v, v ∈ update l m d j ↔ v ∈ d j := by
  intro v
  refine ⟨fun h => ?_,fun mem => ?_⟩
  · exact Classical.byContradiction fun absent => same (Bool.and_eq_true_iff.mpr
      ⟨decide_eq_true known,List.any_eq_true.mpr ⟨v,h,decide_eq_true absent⟩⟩)
  · simpa only [put,VectorQueue.put,↓reduceIte] using moving.inc j j mem

#print axioms Bounded.grid
#print axioms inside
#print axioms progress
#print axioms stable
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

open VectorQueue (Policy)
variable {d : Data} {i j : Nat} {todo : List Nat}

theorem arc_edge {p : Arc} (h : p ∈ incoming u j) : j ∈ edges u p.1 := by
  obtain ⟨b,e,hb,rfl,he⟩ := incoming_source h
  exact edge_in hb (by rw [← route_list p.1]; exact List.mem_map_of_mem he)

theorem untouched (l : Typed.Layout u four) (m : Certificate u four) (d : Data) (outside : j ∉ edges u i) :
    offer l m (put l m d i) j = offer l m d j := by
  have eq : (incoming u j).map (onEdge l m (put l m d i) j) =
      (incoming u j).map (onEdge l m d j) := by
    apply List.map_congr_left
    intro p mem
    have ne : p.1 ≠ i := fun h => outside (h ▸ arc_edge mem)
    simp only [onEdge, extend, put, VectorQueue.put, if_neg ne]
  rw [offer,offer,eq]

structure State (l : Typed.Layout u four) (m : Certificate u four) where
  facts : Data
  moving : Moving l m facts
  bound : Bounded l m facts

def start (l : Typed.Layout u four) (m : Certificate u four) : State l m :=
  ⟨fun _ => [],by simp [Moving],fun _ => List.nil_subset _⟩

namespace State
variable (s : State l m) (policy : Policy)

def grow (i : Nat) (hit : changed l m s.facts i) : State l m :=
  ⟨put l m s.facts i,s.moving.put i,s.bound.put (inside hit)⟩

def drain (s : State l m) (todo : List Nat) : State l m :=
  match todo with
  | [] => s
  | i :: rest =>
    if h : changed l m s.facts i then
      drain (s.grow i h) (policy.merge rest (edges u i))
    else drain s rest
termination_by (capacity l m s.facts, todo.length)
decreasing_by
  · exact Prod.Lex.left _ _ (progress s.moving s.bound h)
  · exact Prod.Lex.right _ (Nat.lt_succ_self _)

def Pending (s : State l m) (todo : List Nat) :=
  ∀ j ∈ u.keys, j ∉ todo → update l m s.facts j ⊆ s.facts j

theorem pop (pending : s.Pending (i::todo)) (hit : changed l m s.facts i) :
    (s.grow i hit).Pending (policy.merge todo (edges u i)) := by
  intro j known left
  obtain ⟨rest,miss⟩ := not_or.mp (mt (policy.members _ _ _).mpr left)
  change update l m (put l m s.facts i) j ⊆ put l m s.facts i j
  rw [update, untouched _ _ _ miss]
  by_cases eq : j = i
  · subst j
    simp only [put,VectorQueue.put,↓reduceIte,update]
    cases offer l m s.facts i <;> exact List.Subset.refl _
  · simpa only [put,VectorQueue.put,if_neg eq,update] using
      pending j known (by simp [eq,rest])

theorem skip (pending : s.Pending (i::todo)) (miss : ¬changed l m s.facts i) :
    s.Pending todo := by
  intro j known left v mem
  by_cases eq : j = i
  · subst j; exact (stable s.moving known miss v).mp mem
  · exact pending j known (by simp [eq,left]) mem

end State

#print axioms arc_edge
#print axioms untouched
#print axioms State.pop
#print axioms State.skip
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

open VectorQueue (Policy)

theorem State.done (policy : Policy) (h : Valid u) (read : Copies.Explicit u)
    (s : State l m) (todo : List Nat) (ok : Sound u four s.facts) (pending : s.Pending todo) :
    Sound u four (s.drain policy todo).facts ∧ (s.drain policy todo).Pending [] := by
  induction s,todo using State.drain.induct policy with
  | case1 s => rw [drain]; exact ⟨ok,pending⟩
  | case2 s i rest hit ih =>
    rw [drain,dif_pos hit]
    exact ih (put_sound l m h read ok i) (s.pop policy pending hit)
  | case3 s i rest miss ih =>
    rw [drain,dif_neg miss]
    exact ih ok (s.skip pending miss)

/-- Visits list target blocks directly. Scheduling them in groups by
    predecessor, or suppressing duplicates as in Rust, is also safe by
    the independent theorem for arbitrary visit sequences. -/
def solve (l : Typed.Layout u four) (m : Certificate u four) (policy : Policy) :=
  ((start l m).drain policy u.keys).facts

theorem fixed (l : Typed.Layout u four) (m : Certificate u four) (policy : Policy)
    (h : Valid u) (read : Copies.Explicit u) :
    let d := solve l m policy
    Sound u four d ∧ (∀ i ∈ u.keys, ∀ v, v ∈ update l m d i ↔ v ∈ d i) := by
  have ok : Sound u four (start l m).facts := by simp [Sound,start,At,Holds]
  have pending : (start l m).Pending u.keys := fun _ hit miss => (miss hit).elim
  obtain ⟨result,last⟩ := State.done policy h read _ _ ok pending
  refine ⟨result, fun i hi v => ⟨fun mem => last i hi List.not_mem_nil mem, ?_⟩⟩
  intro mem
  have keep := ((start l m).drain policy u.keys).moving.inc i i mem
  simpa only [put,VectorQueue.put,↓reduceIte] using keep

#print axioms State.done
#print axioms fixed
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

/-- All selected muxes in a block are removed in one scan. Their
    destinations and incoming values use the same instruction order. -/
structure Pick (w : Nat → Nat) where
  dst : Nat
  cond : Nat
  yes : Nat
  no : Nat
  left : w yes = w dst
  right : w no = w dst
  vote : Nat → Bool

inductive Edit (w : Nat → Nat) where
  | keep (i : Instruction w)
  | select (p : Pick w)

variable {w : Nat → Nat} {i j : Nat} {sg : Nat → Bool} {q : Pick w}
    {xs : List (Edit w)} {ps : List (Pick w)} {z t : Frame w}

def Pick.value (p : Pick w) (i : Nat) := pathArg (p.vote i) p.yes p.no

def Pick.inst (p : Pick w) : Instruction w :=
  .localOp (.mux p.dst p.cond p.yes p.no p.left p.right)

theorem Pick.width (p : Pick w) (i : Nat) : w (p.value i) = w p.dst := by
  rw [value,path_arg]
  split
  · exact p.left
  · exact p.right

def Edit.src : Edit w → Instruction w
  | .keep inst => inst
  | .select p => p.inst

def original (xs : List (Edit w)) := xs.map Edit.src

def edited (xs : List (Edit w)) := xs.filterMap fun
  | .keep inst => some inst
  | .select _ => none

def picks (xs : List (Edit w)) := xs.filterMap fun
  | .keep _ => none
  | .select p => some p

def dsts (ps : List (Pick w)) := ps.map Pick.dst
def args (ps : List (Pick w)) (i : Nat) := ps.map (fun p => p.value i)

theorem widths (ps : List (Pick w)) (i : Nat) : (dsts ps).map w = (args ps i).map w := by
  simp [dsts,args,Function.comp_def,Pick.width]

@[simp] theorem original_cons (i : Edit w) (xs : List (Edit w)) :
    original (i::xs) = i.src :: original xs := rfl

@[simp] theorem picks_keep (inst : Instruction w) (xs : List (Edit w)) :
    picks (.keep inst::xs) = picks xs := rfl

@[simp] theorem picks_select (p : Pick w) (xs : List (Edit w)) :
    picks (.select p::xs) = p::picks xs := rfl

@[simp] theorem edited_keep (inst : Instruction w) (xs : List (Edit w)) :
    edited (.keep inst::xs) = inst::edited xs := rfl

@[simp] theorem edited_select (p : Pick w) (xs : List (Edit w)) :
    edited (.select p::xs) = edited xs := rfl

theorem declared (xs : List (Edit w)) :
    (written (original xs)).Perm (dsts (picks xs) ++ written (edited xs)) := by
  induction xs with
  | nil => exact .nil
  | cons e xs ih =>
    cases e with
    | select p => exact ih.cons p.dst
    | keep inst =>
      have keep (ys : Code w) :
          written (inst::ys) = (info inst).dst.toList ++ written ys := by
        simp [written,List.filterMap_cons]
        split <;> simp_all
      rw [original_cons,Edit.src,keep,picks_keep,edited_keep,keep]
      exact (ih.append_left _).trans (List.perm_append_comm_assoc ..)

theorem member {r : Nat} (m : r ∈ dsts (picks xs)) : r ∈ written (original xs) :=
  (declared xs).mem_iff.mpr (List.mem_append_left _ m)

theorem names (nd : (written (original xs)).Nodup) : (dsts (picks xs)).Nodup :=
  (List.nodup_append.mp ((declared xs).nodup_iff.mp nd)).1

#print axioms Pick.width
#print axioms widths
#print axioms declared
#print axioms member
#print axioms names
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {w : Nat → Nat} {i j : Nat} {sg : Nat → Bool} {q : Pick w}
    {xs : List (Edit w)} {ps : List (Pick w)} {z t : Frame w}

structure Early (ps : List (Pick w)) (i : Nat) (z t : Frame w) : Prop where
  same : FrameLink (fun r => r ∉ dsts ps) z t
  assigned : ∀ q ∈ ps, val t q.dst = val z (q.value i)

theorem Early.empty (i : Nat) (z : Frame w) : Early [] i z z :=
  ⟨FrameLink.refl _ _,by simp⟩

theorem Early.equal (h : Early [] i z t) : z = t := by
  have regs : z.regs = t.regs := funext fun r => h.same.regs _ (by simp [dsts])
  have world := h.same.world
  cases z; cases t; congr

theorem transferred {before acc : Frame w} {as bs : List Nat} (tr : transfer before as bs acc = some z)
    (cs ds : List Nat) :
    transfer before (as ++ cs) (bs ++ ds) acc = transfer before cs ds z := by
  induction as generalizing acc bs with
  | nil => cases bs <;> cases tr; rfl
  | cons p as ih =>
    cases bs with
    | nil => contradiction
    | cons r bs =>
      simp only [transfer] at tr
      split at tr
      · rename_i fit
        simp only [List.cons_append,transfer,fit,↓reduceDIte]
        exact ih tr
      · contradiction

theorem zipped (i : Nat) (nd : (dsts ps).Nodup) (m : q ∈ ps) :
    Bypass.lookup (dsts ps) (args ps i) q.dst = q.value i := by
  induction ps with
  | nil => contradiction
  | cons p ps ih =>
    obtain ⟨fresh,rest⟩ := List.nodup_cons.mp nd
    rw [dsts,args,List.map_cons,List.map_cons,Bypass.lookup]
    rcases List.mem_cons.mp m with rfl | mem
    · exact if_pos ⟨rfl,fresh⟩
    · have ne : p.dst ≠ q.dst := fun eq => fresh (eq.symm ▸ List.mem_map_of_mem mem)
      rw [if_neg (fun h => ne h.1)]
      exact ih rest mem

theorem append_args {s : Frame w} {as bs : List Nat} (tr : transfer s as bs s = some z)
    (nd : (dsts ps).Nodup) (away : ∀ q ∈ ps, q.value i ∉ as) :
    ∃ t, transfer s (as ++ dsts ps) (bs ++ args ps i) s = some t ∧ Early ps i z t := by
  rw [transferred tr]
  obtain ⟨t,_,hit,_,_⟩ := FrameLink.transfer (s := s) (t := s) (ys := args ps i)
    (FrameLink.refl (fun _ => True) z) (widths ps i) rfl
  refine ⟨_,hit,⟨⟨(Bypass.Plan.transfer_world hit).symm,?_⟩,?_⟩⟩
  · exact fun r absent => Typed.Layout.same_reg (Subst.transfer_keeps absent hit).symm
  · intro q mem
    rw [Bypass.actual hit (List.mem_map_of_mem mem),zipped _ nd mem,Subst.transfer_keeps (away _ mem) tr]

#print axioms Early.equal
#print axioms transferred
#print axioms zipped
#print axioms append_args
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {w : Nat → Nat} {i j : Nat} {sg : Nat → Bool} {q : Pick w}
    {xs : List (Edit w)} {ps : List (Pick w)} {z t : Frame w}
variable {k : Terminator} {inst : Instruction w}

theorem Pick.inst_value (p : Pick w) (vote : Matches (p.vote i) (z.regs p.cond)) :
    val (execute four sg p.inst z).2.1 p.dst = val z (p.value i) := by
  rw [value,path_arg]
  simp only [inst,execute,Sir.step,vote.select]
  have e {a b : Nat} (h : a = b) (x : Word a) : Value.mk b (h ▸ x) = Value.mk a x := by
    subst b; rfl
  split <;> simp only [val, write, ↓reduceDIte]
  · exact e p.left (z.regs p.yes)
  · exact e p.right (z.regs p.no)

def Untouched (ps : List (Pick w)) (i : Nat) (code : Code w) :=
  ∀ p ∈ ps, p.value i ∉ written code

theorem untouched_head (h : Untouched ps i (inst::original xs)) (m : q ∈ ps) :
    (info inst).dst ≠ some (q.value i) :=
  fun eq => h q m (List.mem_filterMap.mpr ⟨_, List.mem_cons_self,eq⟩)

theorem Early.keep (h : Early (picks xs) i z t) (scope : Scoped k (inst::original xs) a)
    (read : (info inst).readsAll = false) (away : Untouched (picks xs) i (inst::original xs)) :
    let left := execute four sg inst z
    let right := execute four sg inst t
    left.1 = right.1 ∧ left.2.2 = right.2.2 ∧ Early (picks xs) i left.2.1 right.2.1 := by
  have use : ∀ r ∈ required inst, r ∉ dsts (picks xs) :=
    fun r m hit => scope.tail.fresh r (member hit) (.inl (scope.uses.1 r m))
  obtain ⟨events,stop,same⟩ := h.same.step use read four sg
  refine ⟨events,stop,⟨same.sub fun _ m => .inl m,?_⟩⟩
  intro q m
  have ne : (info inst).dst ≠ some q.dst :=
    fun eq => scope.tail.fresh _ (member (List.mem_map_of_mem m)) (.inr eq)
  rw [keeps four sg t inst read ne,keeps four sg z inst read (untouched_head away m)]
  exact h.assigned _ m

theorem Early.consume (h : Early (q::ps) i z t) (vote : Matches (q.vote i) (z.regs q.cond))
    (away : Untouched (q::ps) i (q.inst::original xs)) :
    Early ps i (execute four sg q.inst z).2.1 t := by
  refine ⟨⟨h.same.world,?_⟩,?_⟩
  · intro r absent
    by_cases hit : r = q.dst
    · subst r
      exact Typed.Layout.same_reg ((q.inst_value vote).trans (h.assigned q List.mem_cons_self).symm)
    · have miss : r ∉ dsts (q::ps) := by simp [dsts,hit,show r ∉ ps.map Pick.dst from absent]
      exact (Typed.Layout.same_reg (keeps (r := r) four sg z q.inst rfl (fun eq => hit (Option.some.inj eq).symm))).trans
        (h.same.regs r miss)
  · intro p mem
    have m := List.mem_cons_of_mem q mem
    exact (h.assigned p m).trans (keeps _ _ _ _ rfl (untouched_head away m)).symm

#print axioms Pick.inst_value
#print axioms Early.keep
#print axioms Early.consume
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {w : Nat → Nat} {i j : Nat} {sg : Nat → Bool} {q : Pick w}
    {xs : List (Edit w)} {ps : List (Pick w)} {z t : Frame w}
variable {k : Terminator} {e : Edit w}

def Votes (four : Bool) (sg : Nat → Bool) (i : Nat) (xs : List (Edit w)) (s : Frame w) :=
  ∀ q ∈ picks xs, ∀ pre post, original xs = pre ++ q.inst :: post →
    (body four sg pre s).2.2 = none →
    Matches (q.vote i) ((body four sg pre s).2.1.regs q.cond)

def Accurate (four : Bool) (sg : Nat → Bool) (i : Nat) (xs : List (Edit w)) (s : Frame w) :=
  Untouched (picks xs) i (original xs) ∧ Votes four sg i xs s

theorem Accurate.tail (h : Accurate four sg i (e::xs) z)
    (done : (execute four sg e.src z).2.2 = none) :
    Accurate four sg i xs (execute four sg e.src z).2.1 := by
  have sub : picks xs ⊆ picks (e::xs) := by
    cases e
    · exact List.Subset.refl _
    · exact fun _ m => List.mem_cons_of_mem _ m
  refine ⟨fun p m bad => h.1 _ (sub m) (((List.Sublist.cons _ (.refl _)).filterMap _).subset bad),?_⟩
  intro q mem pre post eq good
  have shape : original (e::xs) = (e.src::pre) ++ q.inst::post := by rw [original_cons,eq]; rfl
  have step := h.2 q (sub mem) _ _ shape
  simp only [body,done] at step
  exact step good

def Aligned (x y : Outcome w) :=
  x.1 = y.1 ∧ x.2.2 = y.2.2 ∧ x.2.1.world = y.2.1.world ∧
    (x.2.2 = none → x.2.1 = y.2.1)

theorem Aligned.refl (x : Outcome w) : Aligned x x := ⟨rfl,rfl,rfl,fun _ => rfl⟩

theorem aligned (scope : Scoped k (original xs) a)
    (read : ∀ inst ∈ original xs, (info inst).readsAll = false)
    (facts : Accurate four sg i xs z) (before : Early (picks xs) i z t) :
    Aligned (body four sg (original xs) z) (body four sg (edited xs) t) := by
  induction xs generalizing a z t with
  | nil => rw [Early.equal before]; exact .refl _
  | cons e xs ih =>
    have rd := fun inst m => read inst (List.mem_cons_of_mem e.src m)
    cases e with
    | keep inst =>
      obtain ⟨events,err,next⟩ := before.keep (inst := inst) (four := four) (sg := sg) (xs := xs)
        scope (read _ List.mem_cons_self) facts.1
      have cont := fun done => ih scope.tail rd (facts.tail done) next
      rw [original_cons,Edit.src,edited_keep,body,body]
      simp only [Edit.src] at cont
      generalize execute four sg inst z = x, execute four sg inst t = y at *
      obtain ⟨es,left,l⟩ := x
      obtain ⟨fs,right,r⟩ := y
      simp only at events err
      subst fs r
      cases l with
      | some code => exact ⟨rfl,rfl,next.same.world,by simp⟩
      | none =>
        obtain ⟨same,rest⟩ := cont rfl
        exact ⟨congrArg (es ++ ·) same,rest⟩
    | select p =>
      have vote : Matches (p.vote i) (z.regs p.cond) := facts.2 p List.mem_cons_self [] _ rfl rfl
      have next := before.consume (four := four) (sg := sg) vote facts.1
      exact ih scope.tail rd (facts.tail rfl) next

#print axioms Accurate.tail
#print axioms aligned
end Optimizer.Sir.Execution.Join
