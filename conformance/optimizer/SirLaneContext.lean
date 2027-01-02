import SirLaneDense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (f : Access.Effects) (p : Range) (a : Lane Annotated)

/-- Outside a selected pair, an instruction may use or change any public
    bit, including the STABLE value of this object. -/
def clear :=
  (Access.code a.unit.unit).all fun ins =>
    !(Access.direct ins).contains p.src &&
      match f a.unit ins with
      | none => false
      | some _ => !(Access.indirect (f a.unit) ins).contains p.src

theorem visible_step (ok : Access.Sound f a.unit) (safe : clear f p a)
    {ins} (mem : ins ∈ Access.code a.unit.unit) (sg : Nat → Bool)
    {s t : Frame a.unit.unit.code.width} (link : Visibility.Agree p.publicCell s t) :
    Visibility.Match p.publicCell (execute four sg ins s) (execute four sg ins t) := by
  have parts := Bool.and_eq_true_iff.mp (List.all_eq_true.mp safe _ mem)
  by_cases unknown : Visibility.reads ins = .all
  · have h := parts.2
    cases hx : f a.unit ins with
    | none => simp [hx] at h
    | some rs =>
      simp [Access.indirect,Access.no_direct unknown,hx] at h
      refine Access.from_summary (ok ins mem unknown rs hx) ?_ sg link
      rintro _ m _ ⟨rfl,_⟩
      exact h m
  · refine Visibility.execute_same _ _ _ link (Access.allowed_reads ?_ unknown)
    rintro _ m _ ⟨rfl,_⟩
    have h : p.src ∉ Access.direct ins := by simpa using parts.1
    exact h m

theorem visible_body (ok : Access.Sound f a.unit) (safe : clear f p a)
    (xs : List (Instruction a.unit.unit.code.width)) (sub : xs ⊆ Access.code a.unit.unit) :
    Visibility.Sim p.publicCell xs xs := by
  induction xs with
  | nil => exact .nil
  | cons ins xs ih =>
    intro four sg s t link
    obtain ⟨events,status,next⟩ := visible_step (four := four) f p a ok safe
      (sub List.mem_cons_self) sg link
    simp only [body,events,status]
    cases (execute four sg ins t).2.2 with
    | some => exact ⟨rfl,rfl,next⟩
    | none =>
      obtain ⟨eq,st,fin⟩ := ih (fun _ h => sub (List.mem_cons_of_mem _ h)) four sg next
      exact ⟨by simp only [eq],st,fin⟩

theorem stationary (ok : Access.Sound f a.unit) (safe : clear f p a) :
    RelatedOn (visible p) (Sequence.executeLane four a) (Sequence.executeLane four a) := by
  have same (u : ExecutionUnit) : Visibility.rewrite u (fun _ xs => xs) = u := by
    suffices (Visibility.rewrite u (fun _ xs => xs)).blocks = u.blocks from
      congrArg (fun blocks => {u with blocks}) this
    funext pc
    simp [Visibility.rewrite]
  have sim := Visibility.unit_sound (v := p.publicCell) four a.unit.unit (fun _ xs => xs)
    (fun _ b hb => visible_body f p a ok safe b.instructions (fun _ h => Access.contains hb h))
  rw [same] at sim
  exact sim
#print axioms visible_step
#print axioms visible_body
#print axioms stationary
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : EventGraph.Layout) (f : Access.Effects) (obj : Nat)
variable (k : Kernel Annotated) (i : Nat) {ev ap : Lane Annotated}

theorem other_pairs (pick : Access.candidate l f obj k i) :
    ∀ a ∈ k.evaluations.take i ++ k.applications.drop (i+1),
      Access.directUsers l obj a = false := by
  intro a m
  apply (Access.exclusive l f obj k i pick).2
  simp only [List.mem_append] at m ⊢
  exact m.imp (fun h => .inl (.inl h)) id

variable (p : Range)

theorem clear_of_unused (working : l.working p.src)
    (pick : Access.candidate l f (l.object p.src) k i)
    {a : Lane Annotated} (here : a ∈ k.units) (off : Access.directUsers l (l.object p.src) a = false) :
    clear f p a := by
  have staged : EventGraph.staged l p.src := by simp [EventGraph.staged,working]
  have skip := (Access.exclusive l f _ k i pick).1 a here
  refine List.all_eq_true.mpr ?_
  intro ins mem
  obtain ⟨rs,known⟩ := Access.no_unknown l f _ k i pick here mem
  have absent (xs : List Nat)
      (none : (xs.any fun r => EventGraph.staged l r && l.object r == l.object p.src) ≠ true) :
      p.src ∉ xs := by
    intro hit
    exact none (List.any_eq_true.mpr ⟨_,hit,by simp [staged]⟩)
  have notDirect := absent (Access.direct ins) ((List.any_eq_false.mp off) _ mem)
  have notCall := absent (Access.indirect (f a.unit) ins) ((List.any_eq_false.mp skip) _ mem)
  simp [known,notDirect,notCall]
#print axioms other_pairs
#print axioms clear_of_unused
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : Rewrite.Layout) (f : Access.Effects) (p : Range) (k : Kernel Annotated)

theorem surrounding (ok : Regions l p)
    (pick : Access.candidate l.toGraph f (l.object p.src) k i) :
    ∀ a ∈ k.evaluations.take i ++ k.applications.drop (i+1), clear f p a := by
  intro a mem
  apply clear_of_unused _ f k i p ok.working pick _ (other_pairs _ _ _ _ _ pick a mem)
  apply List.mem_append.mpr
  exact (List.mem_append.mp mem).imp (fun m => List.mem_of_mem_take m)
    (fun m => List.mem_of_mem_drop m)

theorem kernel (ok : Regions l p)
    (summaries : ∀ a ∈ k.units, Access.Sound f a.unit)
    (pick : Access.candidate l.toGraph f (l.object p.src) k i)
    {ev ap : Lane Annotated} (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
    (accepted : check l p ev ap) :
    Sequence.Chain (visible p) (visible p) (visible p) (Sequence.all four k)
      (Sequence.all four (Rewrite.pair l (select l p) k i)) := by
  have subset : Access.Chosen l.toGraph f k i (fun o => select l p o) := by
    refine ⟨⟨_,by exact decide_eq_true rfl⟩,?_⟩
    intro obj selected
    have eq : obj = l.object p.src := of_decide_eq_true selected
    exact eq.symm ▸ pick
  have outer := surrounding l f p k ok pick
  apply pair l f k p ev ap ok subset (fun a mem => summaries a (Access.in_kernel k i mem)) x y accepted
  · exact fun a mem => stationary f p a (summaries a (List.mem_append_left _
      (List.mem_of_mem_take mem))) (outer a (List.mem_append_left _ mem))
  · exact fun a mem => stationary f p a (summaries a (List.mem_append_right _
      (List.mem_of_mem_drop mem))) (outer a (List.mem_append_right _ mem))
#print axioms surrounding
#print axioms kernel
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : Rewrite.Layout) (f : Access.Effects) (p : Range)
variable (k : Kernel Annotated) (test : Rewrite.Trial)

def decides := Rewrite.decision (Rewrite.choose l f k test) k

def only := ∀ j obj, decides l f k test j obj → obj = l.object p.src

theorem ext {k' : Kernel Annotated}
    (eq : ∀ j, Rewrite.atPair k j = Rewrite.atPair k' j) : k = k' := by
  have e : k.evaluations = k'.evaluations := List.ext_getElem? fun j => congrArg Prod.fst (eq j)
  have a : k.applications = k'.applications := List.ext_getElem? fun j => congrArg Prod.snd (eq j)
  cases k; cases k'; cases e; cases a; rfl

theorem no_edit (none : ∀ j obj, decides l f k test j obj = false) :
    Rewrite.publish l f k test = k := by
  apply ext
  intro j
  have idle : Rewrite.lane l (Rewrite.decision (Rewrite.choose l f k test) k j) = id :=
    funext (Rewrite.empty_lane l _ (none j))
  rw [Rewrite.at_index,idle]
  simp

theorem one_edit (one : only l f p k test) (yes : decides l f k test i (l.object p.src)) :
    Rewrite.publish l f k test = Rewrite.pair l (select l p) k i := by
  let choose := Rewrite.choose l f k test
  have eq : Rewrite.decision choose k i = select l p := by
    funext obj
    by_cases same : obj = l.object p.src
    · subst obj
      exact Eq.trans yes (by simp [select])
    · have no : decides l f k test i obj = false :=
        Bool.eq_false_iff.mpr fun h => same (one i obj h)
      exact Eq.trans no (by simp [select,same])
  rw [← eq]
  apply ext
  intro j
  rw [Rewrite.at_index]
  by_cases same : i = j
  · subst j
    exact (Rewrite.current l choose k i).symm
  · have none (obj : Nat) : Rewrite.decision choose k j obj = false := by
      apply Bool.eq_false_iff.mpr
      intro picked
      have atj : decides l f k test j (l.object p.src) := (one j obj picked) ▸ picked
      exact same (Rewrite.unique_writer l f k test yes atj)
    have idle : Rewrite.lane l (Rewrite.decision (Rewrite.choose l f k test) k j) = id :=
      funext (Rewrite.empty_lane l _ none)
    rw [idle]
    simp only [Option.map_id_fun]
    exact (Rewrite.different l choose k i j same).symm
#print axioms ext
#print axioms no_edit
#print axioms one_edit
end Optimizer.Sir.Execution.Parallel.Dense

namespace Optimizer.Sir.Execution.Parallel.Dense
open Optimization Worklist RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {pc i : Nat} {p : Range} {four : Bool}

variable (l : Rewrite.Layout) (f : Access.Effects) (p : Range)
variable (test : Rewrite.Trial)

def inactive (xs : List (Lane Annotated)) :=
  ∀ a ∈ xs, Access.Sound f a.unit ∧ clear f p a

theorem inactive_steps {xs} (ok : inactive f p xs) :
    Sequence.Chain (visible p) (visible p) (visible p)
      (xs.map (Sequence.executeLane four)) (xs.map (Sequence.executeLane four)) :=
  Sequence.surrounding xs fun a m => stationary f p a (ok _ m).1 (ok _ m).2

/-- Kernels without this edit can still use the STABLE value. Kernels
    with the edit have no other rewrite target in this specialization. -/
inductive Certified (k : Kernel Annotated) : Prop where
  | untouched (none : ∀ j obj, decides l f k test j obj = false)
      (rest : inactive f p k.units)
  | publish {ev ap i} (one : only l f p k test) (yes : decides l f k test i (l.object p.src))
      (x : k.evaluations[i]? = some ev) (y : k.applications[i]? = some ap)
      (summaries : ∀ a ∈ k.units, Access.Sound f a.unit)
      (accepted : check l p ev ap)

theorem compare (ok : Regions l p) (k : Kernel Annotated) (input : Certified l f p test k) :
    Sequence.Chain (visible p) (visible p) (visible p) (Sequence.all four k)
      (Sequence.all four (Rewrite.publish l f k test)) := by
  cases input with
  | untouched none rest =>
    rw [no_edit l f k test none]
    exact inactive_steps f p rest
  | publish one yes x y summaries accepted =>
    rw [one_edit l f p k test one yes]
    exact kernel l f p k ok summaries (Rewrite.decisions _ _ _ _ _ _ yes) x y accepted

def publish (src : Program Annotated) : Program Annotated :=
  {src with events := fun e => (src.events e).map fun k => Rewrite.publish l f k test}

theorem all_inputs {V : Type} (view : Memory → V) (observes : Observes (visible p) view)
    (ok : Regions l p) (src : Program Annotated) (obs : inactive f p src.observe)
    (events : ∀ e k, src.events e = some k → Certified l f p test k)
    (m : Memory) (inputs : List Input) (valid : Sequence.valid four src inputs) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m inputs =
      Execution.observe four view ((publish l f test src).roots.map fun a => a.unit.code) m inputs := by
  refine Sequence.schedules src (publish l f test src) view observes (inactive_steps f p obs)
    ?_ m inputs valid
  intro e
  simp only [publish]
  cases hit : src.events e with
  | none => trivial
  | some k => exact compare l f p test ok k (events _ _ hit)
#print axioms inactive_steps
#print axioms compare
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Dense
