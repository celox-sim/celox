import SirLaneRewrite

namespace Optimizer.Sir.Execution.Parallel.Sequence
open Optimization
variable {w v : Nat → Nat} {P Q R T : WorldRel} {u z : Executable}
variable {xs ys : List Executable} {V : Type} {four : Bool}

/-- The relation after an ordinary return need not be the public one.
    An error must restore the public relation immediately, as later lanes
    do not execute. -/
def leaving (R Q : WorldRel) : Status → WorldRel
  | .returned => Q
  | _ => R

inductive Next (R Q : WorldRel) (rel : Nat → Frame w → Nat → Frame v → Prop) :
    Control w → Control v → Prop where
  | go {i s j t} (h : rel i s j t) : Next R Q rel (.go i s) (.go j t)
  | exit (status) {m n} (h : leaving R Q status m n) :
      Next R Q rel (.exit status m) (.exit status n)

structure Step (R P Q : WorldRel) (u z : Executable) (rel : FrameRel u z) : Prop where
  params : u.params = z.params
  start : ∀ m n, P m n → ∀ seed, rel u.entry (preload u.width m seed) z.entry (preload z.width n seed)
  block : ∀ i s j t, rel i s j t →
    (u.runBlock i s).1 = (z.runBlock j t).1 ∧
      Next R Q rel (u.runBlock i s).2 (z.runBlock j t).2

def Piece (R P Q : WorldRel) (u z : Executable) := ∃ rel, Step R P Q u z rel

theorem stationary (h : RelatedOn R u z) : Piece R R R u z := by
  obtain ⟨rel,sim⟩ := h
  refine ⟨rel,sim.params,sim.start,?_⟩
  intro i s j t pair
  obtain ⟨events,ctrl⟩ := sim.block _ _ _ _ pair
  refine ⟨events,?_⟩
  generalize (u.runBlock i s).2 = a, (z.runBlock j t).2 = b at *
  cases ctrl with
  | go next => exact .go next
  | exit status h => exact .exit status (by cases status <;> exact h)

inductive Chain (R : WorldRel) :
    WorldRel → WorldRel → List Executable → List Executable → Prop where
  | nil {P : WorldRel} : Chain R P P [] []
  | cons {P Q T : WorldRel} {u z : Executable} {xs ys : List Executable} (head : Piece R P Q u z) (rest : Chain R Q T xs ys) :
      Chain R P T (u::xs) (z::ys)

theorem Chain.append {us vs} (a : Chain R P Q xs ys) (b : Chain R Q T us vs) :
    Chain R P T (xs ++ us) (ys ++ vs) := by
  induction a with
  | nil => exact b
  | cons h _ ih => exact .cons h (ih b)

def fits (us : List Executable) (req : Input) : Prop :=
  match us with
  | [] => True
  | a :: rest => a.params.length = (req.arguments.headD []).length ∧
      fits rest {req with arguments := req.arguments.tail}

def Legal (p : Roots Executable) (requests : List Input) :=
  ∀ req ∈ requests, ∀ us, select p req.request = some us → fits us req

def paired (R : WorldRel) : Option (List Executable) → Option (List Executable) → Prop
  | none,none => True
  | some a,some b => Chain R R R a b
  | _,_ => False
#print axioms stationary
#print axioms Chain.append
end Optimizer.Sir.Execution.Parallel.Sequence

namespace Optimizer.Sir.Execution.Parallel.Sequence
open Optimization
variable {w v : Nat → Nat} {P Q R T : WorldRel} {u z : Executable}
variable {xs ys : List Executable} {V : Type} {four : Bool}

inductive Linked (R : WorldRel) (p : Roots Executable) : Cursor → Cursor → Prop where
  | ready {m n rs} (inputs : Legal p rs) (h : R m n) :
      Linked R p (.ready m rs) (.ready n rs)
  | pending {m n req rest} {xs ys : List Executable} {P : WorldRel}
      (args : fits xs req) (inputs : Legal p rest) (h : P m n) (remaining : Chain R P R xs ys) :
      Linked R p (.pending m xs req rest) (.pending n ys req rest)
  | active {u z : Executable} {rel : FrameRel u z} {pc s j t req rest}
      {xs ys : List Executable} {P Q : WorldRel}
      (args : fits xs req) (inputs : Legal p rest) (remaining : Chain R Q R xs ys)
      (sim : Step R P Q u z rel) (pair : rel pc s j t) :
      Linked R p (.active u pc s xs req rest) (.active z j t ys req rest)
  | stopped (status) {m n} (h : R m n) :
      Linked R p (.stopped status m) (.stopped status n)

variable (p q : Roots Executable) (view : Memory → V)

theorem advance (obs : Observes R view)
    (pairs : ∀ request, paired R (select p request) (select q request))
    (s t : Cursor) (h : Linked R p s t) :
    Trace.InStep (Linked R p) (machine view p s) (machine view q t) := by
  cases h with
  | @ready m n rs legal eq =>
    cases rs with
    | nil => simp only [machine,obs.same eq]; exact .stop _
    | cons req rest =>
      have ok := pairs req.request
      have drive := obs.drive req eq
      have later : Legal p rest := fun i h => legal i (List.mem_cons_of_mem _ h)
      simp only [machine]
      cases a : select p req.request <;> cases b : select q req.request <;>
        rw [a,b] at ok
      · rw [obs.same drive]; exact .stop _
      · contradiction
      · contradiction
      · exact .more _ (.pending (legal _ List.mem_cons_self _ a) later drive ok)
  | pending args legal eq tail =>
    cases tail with
    | nil =>
      simp only [machine,obs.same eq]
      exact .more _ (.ready legal eq)
    | cons h rest =>
      obtain ⟨_,sim⟩ := h
      rw [fits] at args
      simp only [machine,← sim.params,args.1,↓reduceIte]
      exact .more _ (.active args.2 legal rest sim (sim.start _ _ eq _))
  | @active u z rel pc s j t _ _ _ _ _ _ args legal tail sim pair =>
    obtain ⟨events,ctrl⟩ := sim.block _ _ _ _ pair
    simp only [machine,events]
    generalize (u.runBlock pc s).2 = a, (z.runBlock j t).2 = b at *
    refine .more _ ?_
    cases ctrl with
    | go next => exact .active args legal tail sim next
    | exit status h =>
      cases status with
      | returned => exact .pending args legal h tail
      | _ => exact .stopped _ h
  | stopped _ eq => simp only [machine,obs.same eq]; exact .stop _

theorem all_inputs (obs : Observes R view)
    (pairs : ∀ request, paired R (select p request) (select q request))
    (m : Memory) (rs : List Input) (legal : Legal p rs) :
    Trace.observe (machine view p) (.ready m rs) = Trace.observe (machine view q) (.ready m rs) :=
  Trace.lockstep_sound (advance p q view obs pairs) (.ready legal (obs.refl m))
#print axioms advance
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Sequence

namespace Optimizer.Sir.Execution.Parallel.Sequence
open Optimization
variable {w v : Nat → Nat} {P Q R T : WorldRel} {u z : Executable}
variable {xs ys : List Executable} {V : Type} {four : Bool}

/-- An unchanged lane in the middle may only leave the pending
    relation by returning normally. Carry the concrete source route so
    that a block outside the CFG cannot contribute an invalid exit. -/
theorem passing (a : Annotated) (safe : canFail a = false)
    (h : RelatedOn P (run a four) (run a four)) :
    Piece R P P (run a four) (run a four) := by
  obtain ⟨rel,sim⟩ := h
  refine ⟨fun i s j t => Route a four i s ∧ rel i s j t,sim.params,?_,?_⟩
  · intro m n pair seed
    exact ⟨.start _,sim.start _ _ pair _⟩
  rintro i s j t ⟨path,pair⟩
  obtain ⟨events,ctrl⟩ := sim.block i s j t pair
  have ok := continues a safe path
  refine ⟨events,?_⟩
  generalize left : ((run a four).runBlock i s).2 = x at ctrl ok ⊢
  generalize ((run a four).runBlock j t).2 = y at ctrl ⊢
  cases ctrl with
  | go next => exact .go ⟨.step path left,next⟩
  | exit status related =>
    have eq : status = .returned := ok
    subst status
    exact .exit _ related

theorem all_pieces (ls : List α) (x y : α → Executable)
    (each : ∀ a ∈ ls, Piece R P P (x a) (y a)) :
    Chain R P P (ls.map x) (ls.map y) := by
  induction ls with
  | nil => exact .nil
  | cons a ls ih =>
    exact .cons (each a List.mem_cons_self) (ih fun b m => each b (List.mem_cons_of_mem _ m))

def executeLane (four : Bool) (a : Lane Annotated) := run a.unit four

variable (l : EventGraph.Layout) (f : Access.Effects) (k : Kernel Annotated)
variable (i : Nat) (d : Nat → Prop)

theorem middle (pick : Access.Chosen l f k i d)
    (summaries : ∀ a ∈ between k i, Access.Sound f a.unit)
    (x y : Memory) :
    let units := (between k i).map (executeLane four)
    Chain R (Access.pinned l d x y) (Access.pinned l d x y) units units := by
  apply all_pieces
  intro a here
  obtain ⟨obj,h⟩ := pick.nonempty
  have safe := (Access.isolated l f obj k i (pick.subset _ h) here).1
  exact passing a.unit safe (Access.unchanged l d x y f k i pick here (summaries a here))
#print axioms passing
#print axioms all_pieces
#print axioms middle
end Optimizer.Sir.Execution.Parallel.Sequence

namespace Optimizer.Sir.Execution.Parallel.Sequence
open Optimization
variable {w v : Nat → Nat} {P Q R T : WorldRel} {u z : Executable}
variable {xs ys : List Executable} {V : Type} {four : Bool}

variable (l : EventGraph.Layout) (d : Nat → Prop)

/-- A pending relation may constrain both versions of the selected
    objects. All other addresses agree, and changing those addresses in
    lockstep must preserve the relation. -/
structure Local (P : WorldRel) : Prop where
  outside : ∀ m n, P m n → Visibility.Same (Access.outside l d) m n
  closed : ∀ x y, P x y → ∀ m n, Access.pinned l d x y m n → P m n

theorem unpin (ok : Local l d P)
    (each : ∀ x y, RelatedOn (Access.pinned l d x y) u z) : RelatedOn P u z := by
  refine ⟨fun i s j t => ∃ x y rel, P x y ∧ Simulates (Access.pinned l d x y) u z rel ∧
    rel i s j t,?_,?_,?_⟩
  · obtain ⟨_,sim⟩ := each (fun _ _ => ⟨false,false⟩) (fun _ _ => ⟨false,false⟩)
    exact sim.params
  · intro x y h seed
    obtain ⟨rel,sim⟩ := each x y
    exact ⟨x,y,rel,h,sim,sim.start _ _ ⟨ok.outside x y h,fun _ _ _ => rfl,fun _ _ _ => rfl⟩ seed⟩
  · rintro i s j t ⟨x,y,rel,orig,sim,h⟩
    obtain ⟨events,next⟩ := sim.block _ _ _ _ h
    refine ⟨events,?_⟩
    generalize (u.runBlock i s).2 = a, (z.runBlock j t).2 = b at *
    cases next with
    | exit status h => exact .exit status (ok.closed x y orig _ _ h)
    | go next => exact .go ⟨x,y,rel,orig,sim,next⟩

variable (f : Access.Effects) (k : Kernel Annotated) (i : Nat)

theorem crossing (pick : Access.Chosen l f k i d)
    (summaries : ∀ a ∈ between k i, Access.Sound f a.unit) (ok : Local l d P) :
    let units := (between k i).map (executeLane four)
    Chain R P P units units := by
  apply all_pieces
  intro a here
  obtain ⟨obj,h⟩ := pick.nonempty
  have safe := (Access.isolated l f obj k i (pick.subset _ h) here).1
  exact passing a.unit safe (unpin _ _ ok fun x y =>
    Access.unchanged l d x y f k i pick here (summaries a here))

theorem bridge (pick : Access.Chosen l f k i d)
    (summaries : ∀ a ∈ between k i, Access.Sound f a.unit) (ok : Local l d P)
    {a b a' b' : Executable} (evaluate : Piece R R P a a') (apply : Piece R P R b b') :
    let units := (between k i).map (executeLane four)
    Chain R R R (a :: (units ++ [b])) (a' :: (units ++ [b'])) :=
  .cons evaluate ((crossing _ _ _ _ _ pick summaries ok).append (.cons apply .nil))
#print axioms unpin
#print axioms crossing
#print axioms bridge
end Optimizer.Sir.Execution.Parallel.Sequence

namespace Optimizer.Sir.Execution.Parallel.Sequence
open Optimization
variable {w v : Nat → Nat} {P Q R T : WorldRel} {u z : Executable}
variable {xs ys : List Executable} {V : Type} {four : Bool}

variable (l : Rewrite.Layout) (f : Access.Effects) (k : Kernel Annotated)
variable (i : Nat) (d : Nat → Bool)

def all (four : Bool) (k : Kernel Annotated) := k.units.map (executeLane four)

theorem surrounding (prefix' : List (Lane Annotated))
    (safe : ∀ a ∈ prefix', RelatedOn R (executeLane four a) (executeLane four a)) :
    Chain R R R (prefix'.map (executeLane four)) (prefix'.map (executeLane four)) :=
  all_pieces _ _ _ (fun a hit => stationary (safe a hit))

theorem pair (pick : Access.Chosen l.toGraph f k i (fun o => d o))
    (summaries : ∀ a ∈ between k i, Access.Sound f a.unit) (ok : Local l.toGraph (fun o => d o) P)
    {ev ap : Lane Annotated} (x : k.evaluations[i]? = some ev)
    (y : k.applications[i]? = some ap)
    (evaluate : Piece R R P (executeLane four ev) (executeLane four (Rewrite.lane l d ev)))
    (apply : Piece R P R (executeLane four ap) (executeLane four (Rewrite.lane l d ap)))
    (before : ∀ a ∈ k.evaluations.take i, RelatedOn R (executeLane four a) (executeLane four a))
    (later : ∀ a ∈ k.applications.drop (i+1), RelatedOn R (executeLane four a) (executeLane four a)) :
    Chain R R R (all four k) (all four (Rewrite.pair l d k i)) := by
  have pairStep := bridge (four := four) _ _ _ _ _ pick summaries ok evaluate apply
  have joined := (surrounding _ before).append (pairStep.append (surrounding _ later))
  rw [all,all,decomposition k i x y,Rewrite.through l d k i x y]
  simpa only [List.map_append,List.map_cons,List.append_assoc,List.cons_append,
    List.nil_append] using joined

theorem pair_trial (test : Rewrite.Trial) {ev ap : Lane Annotated}
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (computed : d = Rewrite.decision (Rewrite.choose l f k test) k i)
    (someTarget : ∃ obj, d obj = true) :
    d = (fun obj => Access.candidate l.toGraph f obj k i && !test ev.unit ap.unit obj) ∧
      Access.Chosen l.toGraph f k i (fun o => d o) := by
  have eq : d = (fun obj => Access.candidate l.toGraph f obj k i && !test ev.unit ap.unit obj) := by
    simp [computed,Rewrite.decision,Rewrite.choose,Access.part,Projected.Lanes.Window.left,
      Projected.Lanes.Window.right,x,y]
  refine ⟨eq,⟨someTarget,?_⟩⟩
  rw [computed]
  exact fun o h => Rewrite.decisions l f k test _ _ h
#print axioms surrounding
#print axioms pair
#print axioms pair_trial
end Optimizer.Sir.Execution.Parallel.Sequence

namespace Optimizer.Sir.Execution.Parallel.Sequence
open Optimization
variable {w v : Nat → Nat} {P Q R T : WorldRel} {u z : Executable}
variable {xs ys : List Executable} {V : Type} {four : Bool}

def roots (four : Bool) (p : Program Annotated) :=
  p.roots.map (fun a => run a four)

def valid (four : Bool) (p : Program Annotated) (inputs : List Input) :=
  Legal (roots four p) inputs

variable (p q : Program Annotated)

theorem dispatch
    (observe : Chain R R R (p.observe.map (executeLane four)) (q.observe.map (executeLane four)))
    (events : ∀ e, paired R ((p.events e).map (all four)) ((q.events e).map (all four)))
    (request : Request) :
    paired R (select (roots four p) request) (select (roots four q) request) := by
  cases request with
  | observe =>
    simp only [select,roots,Program.roots,Roots.map,List.map_map]
    exact observe
  | update e entry =>
    have h := events e
    cases entry with
    | sample | publish => trivial
    | transition =>
      simp only [select,roots,Program.roots,Roots.map,List.map_map,Option.map_map,Function.comp_def]
      simpa only [all,executeLane] using h
    | fromInputs =>
      cases x : p.events e <;> cases y : q.events e <;>
        simp only [select,roots,Program.roots,Roots.map,List.map_map,x,y,Option.map_none,
          Option.map_some,Option.orElse_none,paired] at h ⊢
      exact observe.append h

theorem schedules (view : Memory → V) (obs : Observes R view)
    (observe : Chain R R R (p.observe.map (executeLane four)) (q.observe.map (executeLane four)))
    (events : ∀ e, paired R ((p.events e).map (all four)) ((q.events e).map (all four)))
    (m : Memory) (inputs : List Input) (ok : valid four p inputs) :
    Execution.observe four view (p.roots.map fun a => a.unit.code) m inputs =
      Execution.observe four view (q.roots.map fun a => a.unit.code) m inputs := by
  have eq := all_inputs _ _ view obs (dispatch _ _ observe events) m inputs ok
  simpa only [Execution.observe,roots,run,Roots.map,List.map_map,Option.map_map,Function.comp_def] using eq
#print axioms dispatch
#print axioms schedules
end Optimizer.Sir.Execution.Parallel.Sequence
