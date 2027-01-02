import SirSparseMarks

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


theorem Region.locations (r : Region l p) : Locations l p :=
  ⟨by simp [EventGraph.staged,r.sparse],r.stable,r.same⟩

theorem compatible_of_body {u : FiniteUnit} (ok : bodyOK l p u) : compatible l p u := by
  refine List.all_eq_true.mpr ?_
  intro a mem
  have test := List.all_eq_true.mp ok a mem
  simp only [allowed,Bool.and_eq_true] at test
  exact test.1.2

theorem verdict (region : Region l p) (x : k.evaluations[i]? = some ev)
    (y : k.applications[i]? = some ap) (agrees : compatible l p ap.unit.unit) :
    Trial.chosen l info k i (l.object p.src) ↔
      Access.candidate l.toGraph (Trial.effects info) (l.object p.src) k i ∧
        Discipline.sparseMode l info ev ap (l.object p.src) ∧
          safe l (endpoints l ev ap) p := by
  rw [Trial.choice l info k x y]
  apply and_congr_right
  intro candidate
  obtain ⟨_,⟨a,h,pub⟩,_⟩ := Access.sides _ _ _ _ _ candidate
  cases Option.some.inj (h.symm.trans y)
  obtain ⟨n,m⟩ := Trial.original l p region.stable agrees pub
  have mem : Targets.Site.commit p.src p.dst (.exact 0) n false ∈ Trial.code info ev.unit ap.unit :=
    Trial.in_application info ev.unit ap.unit m
  unfold Trial.trial Trial.remove
  rw [Targets.sparse_iff_absent l region.sparse region.stable mem]
  rfl

theorem accepts (region : Region l p)
    (selected : Trial.chosen l info k i (l.object p.src))
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (left : bodyOK l p ev.unit.unit) (right : bodyOK l p ap.unit.unit) :
    Accepted l (endpoints l ev ap) p := by
  have ok := (verdict region x y (compatible_of_body right)).mp selected
  exact ⟨rfl,region,fun phase => by cases phase; exact left; exact right,ok.2.2⟩

#print axioms Region.locations
#print axioms compatible_of_body
#print axioms verdict
#print axioms accepts
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


variable (l : Rewrite.Layout) (p : Range) (ev ap : Lane Annotated)

theorem evaluation (ok : Accepted l (endpoints l ev ap) p) :
    Sequence.Piece (Dense.visible p) (Dense.visible p) (waiting l (endpoints l ev ap) p)
      (enter (snapshot p) (logical four p ev.unit.unit))
      (Sequence.executeLane four (Rewrite.lane l (Dense.select l p) ev)) := by
  have left : bodyOK l p ev.unit.unit := ok.instructions false
  simp only [Sequence.executeLane,run,Rewrite.lane,
    rewrite_eq l p ok.region.locations _ (compatible_of_body left)]
  exact evaluate ok

theorem application (ok : Accepted l (endpoints l ev ap) p) :
    Sequence.Piece (Dense.visible p) (waiting l (endpoints l ev ap) p) (Dense.visible p)
      (logical four p ap.unit.unit)
      (Sequence.executeLane four (Rewrite.lane l (Dense.select l p) ap)) := by
  have right : bodyOK l p ap.unit.unit := ok.instructions true
  simp only [Sequence.executeLane,run,Rewrite.lane,
    rewrite_eq l p ok.region.locations _ (compatible_of_body right)]
  exact apply ok

variable (f : Access.Effects) (k : Kernel Annotated) (i : Nat)

theorem middle (ok : Accepted l (endpoints l ev ap) p)
    (pick : Access.candidate l.toGraph f (l.object p.src) k i)
    (summaries : ∀ a ∈ k.units, Access.Sound f a.unit) :
    let units := (between k i).map (Sequence.executeLane four)
    let edit := Rewrite.lane l (Dense.select l p)
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (enter (snapshot p) (logical four p ev.unit.unit) :: (units ++ [logical four p ap.unit.unit]))
      (Sequence.executeLane four (edit ev) :: (units ++ [Sequence.executeLane four (edit ap)])) := by
  have selected : Access.Chosen l.toGraph f k i (affected (endpoints l ev ap) p) := by
    refine ⟨⟨_,rfl⟩,?_⟩
    intro o h
    exact (show o = l.object p.src from h).symm ▸ pick
  have localState := local_cut (endpoints l ev ap) p (reach l (endpoints l ev ap) p) ok.region.same
  exact Sequence.bridge _ _ f k i selected (fun a m => summaries a (Access.in_kernel k i m))
    localState (evaluation l p ev ap ok) (application l p ev ap ok)

#print axioms evaluation
#print axioms application
#print axioms middle
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


/-- The source interpreter opens the dirty overlay at invocation of
    the owning evaluation. An application runs against that same overlay.
    Intervening lanes may issue arbitrary disjoint events. -/
def atLane (four : Bool) (i : Nat) (f : Lane Annotated → Executable)
    (xs : List (Lane Annotated)) :=
  (xs.take i).map (Sequence.executeLane four) ++ (xs[i]?.map f).toList ++
    (xs.drop (i+1)).map (Sequence.executeLane four)

def schedule (four : Bool) (p : Range) (k : Kernel Annotated) (i : Nat) :=
  atLane four i (fun a => enter (snapshot p) (logical four p a.unit.unit)) k.evaluations ++
    atLane four i (fun a => logical four p a.unit.unit) k.applications

variable (l : Rewrite.Layout) (f : Access.Effects) (p : Range)
variable (k : Kernel Annotated) (i : Nat)

theorem outside (r : Region l p) (pick : Access.candidate l.toGraph f (l.object p.src) k i)
    (summaries : ∀ a ∈ k.units, Access.Sound f a.unit)
    (a : Lane Annotated) (mem : a ∈ k.evaluations.take i ++ k.applications.drop (i+1)) :
    RelatedOn (Dense.visible p) (Sequence.executeLane four a) (Sequence.executeLane four a) := by
  have here : a ∈ k.units := List.mem_append.mpr
    ((List.mem_append.mp mem).imp (fun h => List.mem_of_mem_take h)
      (fun h => List.mem_of_mem_drop h))
  exact stationary f p a (summaries a here)
    (clear_of_unused _ f k i p r.locations.staged pick here (other_pairs _ _ _ _ _ pick a mem))

theorem kernel (ok : Accepted l (endpoints l ev ap) p)
    (pick : Access.candidate l.toGraph f (l.object p.src) k i)
    (summaries : ∀ a ∈ k.units, Access.Sound f a.unit)
    (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (schedule four p k i) (Sequence.all four (Rewrite.pair l (Dense.select l p) k i)) := by
  have outer := outside (four := four) l f p k i ok.region pick summaries
  have first := Sequence.surrounding (k.evaluations.take i)
    (fun a mem => outer a (List.mem_append_left _ mem))
  have last := Sequence.surrounding (k.applications.drop (i+1))
    (fun a mem => outer a (List.mem_append_right _ mem))
  have pair := middle (four := four) l p ev ap f k i ok pick summaries
  rw [Sequence.all,Rewrite.through l _ k i x y]
  simpa only [schedule,atLane,x,y,Option.map_some,Option.toList_some,between,
    List.map_append,List.map_cons,List.append_assoc,List.cons_append,List.nil_append] using
      first.append (pair.append last)

#print axioms outside
#print axioms kernel
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


/-- Find the sparse owner from the source addresses alone. This
    definition does not consult the optimizer or its trial. -/
def uses (p : Range) (a : Lane Annotated) :=
  (Access.code a.unit.unit).any fun ins => (Access.direct ins).contains p.src

def owner (p : Range) (k : Kernel Annotated) := k.applications.findIdx? (uses p)

def source (four : Bool) (p : Range) (k : Kernel Annotated) :=
  match owner p k with
  | none => Sequence.all four k
  | some i => schedule four p k i

theorem unused {f : Access.Effects} {a : Lane Annotated} (off : Dense.clear f p a) :
    uses p a = false := by
  apply List.any_eq_false.mpr
  intro ins mem
  have h := (Bool.and_eq_true_iff.mp (List.all_eq_true.mp off _ mem)).1
  simpa using h

theorem no_owner {f : Access.Effects} (off : inactive f p k.units) : owner p k = none :=
  List.findIdx?_eq_none_iff_findIdx_eq.mpr (List.findIdx_eq_length_of_false
    (fun a mem => unused (off a (List.mem_append_right _ mem)).2))

theorem owner_of_trial (region : Region l p)
    (hit : Trial.chosen l info k i (l.object p.src)) (y : k.applications[i]? = some ap)
    (ok : compatible l p ap.unit.unit) : owner p k = some i := by
  have pick := Trial.candidate l info k hit
  obtain ⟨_,⟨a,h,pub⟩,_⟩ := Access.sides _ _ _ _ _ pick
  cases Option.some.inj (h.symm.trans y)
  obtain ⟨n,m⟩ := Trial.original l p region.stable ok pub
  obtain ⟨bound,eq⟩ := List.getElem?_eq_some_iff.mp y
  refine List.findIdx?_eq_some_iff_findIdx_eq.mpr ⟨bound,(List.findIdx_eq bound).mpr ⟨?_,?_⟩⟩
  · rw [eq]
    exact List.any_eq_true.mpr ⟨_,m,by simp [Access.direct]⟩
  · intro j hj
    have mem : k.applications[j] ∈ k.applications.take i :=
      List.mem_take_iff_getElem.mpr ⟨j,by omega,rfl⟩
    exact unused (clear_of_unused _ _ k i p region.locations.staged pick
      (List.mem_append_right _ (List.mem_of_mem_take mem))
      ((Access.exclusive _ _ _ _ _ pick).2 _ (List.mem_append_left _ (List.mem_append_right _ mem))))

#print axioms unused
#print axioms no_owner
#print axioms owner_of_trial
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


abbrev Interpreter := Kernel Annotated → List Executable

def roots (four : Bool) (s : Program Annotated) (interpret : Interpreter) : Roots Executable :=
  ⟨s.observe.map (Sequence.executeLane four),fun e entry =>
    match entry with
    | .transition => (s.events e).map interpret
    | _ => none⟩

variable {R P Q : WorldRel} {xs ys : List Executable}
open Sequence (Chain Legal)

theorem parameters (link : Chain R P Q xs ys) :
    xs.map Executable.params = ys.map Executable.params := by
  induction link with
  | nil => rfl
  | cons h _ rest =>
    obtain ⟨_,sim⟩ := h
    rw [List.map_cons,List.map_cons,sim.params,rest]

theorem legal {a b : Roots Executable} {reqs : List Input} (ok : Legal b reqs)
    (related : ∀ request, Sequence.paired R (Execution.select a request) (Execution.select b request)) :
    Legal a reqs := by
  intro req mem xs first
  have link := related req.request
  rw [first] at link
  cases second : Execution.select b req.request with
  | none => rw [second] at link; contradiction
  | some ys =>
    rw [second] at link
    exact (Batch.fits (parameters (show Chain R R R xs ys from link)) req).mpr (ok _ mem _ second)

theorem dispatch (s : Program Annotated) (a b : Interpreter)
    (observe : Chain R R R (s.observe.map (Sequence.executeLane four))
      (s.observe.map (Sequence.executeLane four)))
    (events : ∀ e k, s.events e = some k → Chain R R R (a k) (b k))
    (request : Request) :
    Sequence.paired R (Execution.select (roots four s a) request)
      (Execution.select (roots four s b) request) := by
  cases request with
  | observe => exact observe
  | update e entry =>
    cases entry with
    | sample | publish => trivial
    | transition | fromInputs =>
      cases h : s.events e <;> simp only [Execution.select,roots,h,Option.orElse_none,
        Option.map_none,Option.map_some,Sequence.paired]
      all_goals first | trivial | exact events _ _ h | exact observe.append (events _ _ h)

theorem compiled (s : Program Annotated) (f : Kernel Annotated → Kernel Annotated) :
    roots four s (Sequence.all four ∘ f) =
      Sequence.roots four {s with events := fun e => (s.events e).map f} := by
  unfold roots Sequence.roots Program.roots Roots.map
  congr 1
  · simp only [List.map_map]; rfl
  · funext e entry
    cases entry <;> simp only [Option.map_map,Function.comp_def,Sequence.all,List.map_map] <;> rfl

#print axioms parameters
#print axioms legal
#print axioms dispatch
#print axioms compiled
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}
open Dense
open Dense.Checks (key changes written bounded)
variable {g : Pair} {l : Rewrite.Layout} {x : Flag} {old : Bool}
variable {k : Kernel Annotated} {ev ap : Lane Annotated} {info : Trial.Info}


variable (l : Rewrite.Layout) (info : Trial.Info) (p : Range)
variable (k : Kernel Annotated) (s : Program Annotated)

/-- One object across any number of invocations. A later proof can
    discharge the instruction checks using the source inventory. -/
inductive Certified (k : Kernel Annotated) : Prop where
  | inactive (none : ∀ j obj, Trial.chosen l info k j obj = false)
      (free : Dense.inactive (Trial.effects info) p k.units)
  | active {i : Nat} {ev ap : Lane Annotated} (hit : Trial.chosen l info k i (l.object p.src))
      (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
      (summaries : ∀ a ∈ k.units, Access.Sound (Trial.effects info) a.unit)
      (left : bodyOK l p ev.unit.unit) (right : bodyOK l p ap.unit.unit)

theorem compare (region : Region l p) (scope : ∀ j o, Trial.chosen l info k j o → o = l.object p.src)
    (h : Certified l info p k) :
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (source four p k) (Sequence.all four (Rewrite.publish l (Trial.effects info) k (Trial.trial l info))) := by
  cases h with
  | inactive none free =>
    rw [source,no_owner free,Trial.identity l info k none]
    exact inactive_steps _ _ free
  | active hit x y summaries left right =>
    rw [source,owner_of_trial region hit y (compatible_of_body right),
      one_edit l (Trial.effects info) p k (Trial.trial l info) scope hit]
    exact Lazy.kernel l _ p k _ (Lazy.accepts region hit x y left right)
      (Trial.candidate l info k hit) summaries x y

def interpret {V : Type} (four : Bool) (view : Memory → V) (s : Program Annotated)
    (run : Interpreter) (m : Memory) (inputs : List Input) :=
  Trace.observe (machine view (roots four s run)) (.ready m inputs)

theorem all_inputs {V : Type} (view : Memory → V) (observes : Observes (Dense.visible p) view)
    (region : Region l p) (scope : Batch.Covers l info [p] s)
    (obs : Dense.inactive (Trial.effects info) p s.observe)
    (cases' : ∀ e k, s.events e = some k → Certified l info p k)
    (m : Memory) (inputs : List Input) (valid : Sequence.valid four s inputs) :
    interpret four view s (source four p) m inputs =
      Execution.observe four view ((Trial.publish l info s).roots.map fun a => a.unit.code) m inputs := by
  let edit := fun k => Rewrite.publish l (Trial.effects info) k (Trial.trial l info)
  have link := dispatch (four := four) s (source four p) (Sequence.all four ∘ edit)
    (inactive_steps _ _ obs) fun e k event =>
      Lazy.compare l info p k region (by simpa using scope _ _ event) (cases' e k event)
  rw [compiled] at link
  have args := Batch.valid l info [p] s inputs valid
  rw [Batch.complete l info [p] s scope] at args
  have eq := Sequence.all_inputs _ (Sequence.roots four (Trial.publish l info s)) view observes
    link m inputs (legal args link)
  simpa only [interpret,Execution.observe,Sequence.roots,run,Roots.map,List.map_map,Option.map_map,
    Function.comp_def] using eq

#print axioms compare
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Lazy
