import SirExecution
import SirTrace

/- Matching segments may group several transitions and emit events at
   different block boundaries. Every segment makes progress on both
   sides. The inductive delays cannot hide infinite silent loops. -/
namespace Optimizer.Sir.Trace

variable {S T E R : Type} {a : Machine S E R} {b : Machine T E R} {rel : S → T → Prop}

inductive InStep (rel : S → T → Prop) : Step S E R → Step T E R → Prop where
  | stop (r) : InStep rel (.stop r) (.stop r)
  | more (es) {s t} (h : rel s t) : InStep rel (.more es s) (.more es t)

inductive Segment (a : Machine S E R) : S → List E → S → Prop where
  | cons {s u v es fs} (head : a s = .more es u) (tail : Path a u fs v) :
      Segment a s (es ++ fs) v

theorem Segment.path {s es t} (h : Segment a s es t) : Path a s es t := by
  cases h with | cons first rest => exact .cons first rest

theorem Segment.one {s es t} (h : a s = .more es t) : Segment a s es t := by
  simpa using Segment.cons h (.refl t)

inductive Align (a : Machine S E R) (b : Machine T E R) (rel : S → T → Prop) : S → T → Prop where
  | now {s t} (matchStep : InStep rel (a s) (b t)) : Align a b rel s t
  | group {s t u v es} (p : Segment a s es u) (q : Segment b t es v) (h : rel u v) :
      Align a b rel s t
  | left {s u t} (step : a s = .more [] u) (later : Align a b rel u t) : Align a b rel s t
  | right {s t v} (step : b t = .more [] v) (later : Align a b rel s v) : Align a b rel s t

theorem Align.symm {s t} (h : Align a b rel s t) : Align b a (fun y x => rel x y) t s := by
  induction h with
  | @now s t step =>
    apply Align.now
    generalize a s = p, b t = q at *
    cases step with
    | stop => exact .stop _
    | more _ next => exact .more _ next
  | group p q h => exact .group q p h
  | left step _ ih => exact .right step ih
  | right step _ ih => exact .left step ih

/-- Events emitted early on the right are accounted for by a concrete
    path on the left. A terminating state cannot owe any events. -/
private def Pending (a : Machine S E R) (b : Machine T E R) (rel : S → T → Prop)
    (s : S) (es : List E) (t : T) := ∃ u, Path a s es u ∧ Align a b rel u t

variable (close : ∀ s t, rel s t → Align a b rel s t)
include close in
private theorem advance {s t es u debt} (h : Pending a b rel s debt t)
    (step : a s = .more es u) :
    ∃ fs v rest, Path b t fs v ∧ debt ++ fs = es ++ rest ∧ Pending a b rel u rest v := by
  obtain ⟨_, p, matched⟩ := h
  cases p with
  | cons first tail =>
    rw [step] at first
    cases first
    exact ⟨_, _, _, .refl _, List.append_nil _, _, tail, matched⟩
  | refl =>
    induction matched with
    | @now x y same =>
      rw [step] at same
      generalize hb : b y = out at same
      cases same with
      | more _ next => exact ⟨_, _, _, .cons hb (.refl _), rfl, _, .refl _, close _ _ next⟩
    | group left right next =>
      cases left with
      | cons first tail =>
        rw [step] at first
        cases first
        exact ⟨_, _, _, right.path, rfl, _, tail, close _ _ next⟩
    | left first later _ =>
      rw [step] at first
      cases first
      exact ⟨_, _, _, .refl _, rfl, _, .refl _, later⟩
    | right first _ ih =>
      obtain ⟨_, _, _, p, eq, next⟩ := ih step
      exact ⟨_, _, _, .cons first p, eq, next⟩

private theorem finish {s t r debt} (h : Pending a b rel s debt t)
    (stop : a s = .stop r) : debt = [] ∧ ∃ v, Path b t [] v ∧ b v = .stop r := by
  obtain ⟨_, p, matched⟩ := h
  cases p with
  | cons first => rw [stop] at first; contradiction
  | refl =>
    refine ⟨rfl, ?_⟩
    induction matched with
    | @now x y same =>
      rw [stop] at same
      generalize hb : b y = out at same
      cases same
      exact ⟨_, .refl _, hb⟩
    | group left _ _ =>
      cases left with | cons first => rw [stop] at first; contradiction
    | left first => rw [stop] at first; contradiction
    | right first _ ih =>
      obtain ⟨_, p, last⟩ := ih stop
      exact ⟨_, .cons first p, last⟩

include close in
private theorem follow {s t es u debt} (h : Pending a b rel s debt t) (p : Path a s es u) :
    ∃ fs v rest, Path b t fs v ∧ debt ++ fs = es ++ rest ∧ Pending a b rel u rest v := by
  induction p generalizing t debt with
  | refl => exact ⟨[], _, _, .refl _, List.append_nil _, h⟩
  | cons step _ ih =>
    obtain ⟨xs, v, mid, q, eq, next⟩ := advance close h step
    obtain ⟨ys, y, rem, z, last, done⟩ := ih next
    refine ⟨_, y, rem, q.append z, ?_, done⟩
    rw [← List.append_assoc, eq, List.append_assoc, last, List.append_assoc]

include close in
theorem aligned {s t} (h : rel s t) (o : Observation E R) : observe a s o → observe b t o := by
  have start : Pending a b rel s [] t := ⟨_, .refl _, close s t h⟩
  cases o with
  | seen es =>
    rintro ⟨ys, _, p⟩
    obtain ⟨fs, _, rest, q, eq, _⟩ := follow close start p
    exact ⟨ys ++ rest, _, by rw [← List.append_assoc, ← eq]; exact q⟩
  | finished es r =>
    rintro ⟨_, p, last⟩
    obtain ⟨fs, _, rest, q, eq, done⟩ := follow close start p
    obtain ⟨rfl, _, tail, stop⟩ := finish done last
    simp only [List.nil_append, List.append_nil] at eq
    subst fs
    exact ⟨_, by simpa using q.append tail, stop⟩

theorem stutter_sound (close : ∀ s t, rel s t → Align a b rel s t)
    {s t} (h : rel s t) : observe a s = observe b t := by
  funext o
  exact propext ⟨aligned close h o,
    aligned (rel := fun y x => rel x y) (fun y x m => (close x y m).symm) h o⟩

theorem lockstep_sound (matchStep : ∀ s t, rel s t → InStep rel (a s) (b t))
    {s t} (h : rel s t) : observe a s = observe b t :=
  stutter_sound (fun s t m => .now (matchStep s t m)) h

#print axioms aligned
#print axioms stutter_sound
#print axioms lockstep_sound
end Optimizer.Sir.Trace

/- Each unit may keep a different set of private registers. Two matched
   steps must emit the same events, and exits must relate their memories.
   Finite silent runs permit passes that change the number of blocks. -/
namespace Optimizer.Sir.Execution

abbrev FrameRel (u v : Executable) :=
  Nat → Frame u.width → Nat → Frame v.width → Prop

abbrev WorldRel := Memory → Memory → Prop

inductive ControlLink {w v} (R : WorldRel) (rel : Nat → Frame w → Nat → Frame v → Prop) :
    Control w → Control v → Prop where
  | exit (status) {m n} (h : R m n) : ControlLink R rel (.exit status m) (.exit status n)
  | go {pc s pc' t} (h : rel pc s pc' t) : ControlLink R rel (.go pc s) (.go pc' t)

abbrev ControlRel {w v} (rel : Nat → Frame w → Nat → Frame v → Prop) :=
  ControlLink Eq rel

structure Simulates (R : WorldRel) (u v : Executable) (rel : FrameRel u v) : Prop where
  params : u.params = v.params
  start : ∀ m n, R m n → ∀ seed, rel u.entry (preload u.width m seed) v.entry (preload v.width n seed)
  block : ∀ pc s pc' t, rel pc s pc' t →
    (u.runBlock pc s).1 = (v.runBlock pc' t).1 ∧
    ControlLink R rel (u.runBlock pc s).2 (v.runBlock pc' t).2

def RelatedOn (R : WorldRel) (u v : Executable) : Prop := ∃ rel, Simulates R u v rel
def Related (u v : Executable) := RelatedOn Eq u v

theorem Related.refl (u : Executable) : Related u u := by
  refine ⟨fun pc s pc' t => pc = pc' ∧ s = t, rfl, ?_, ?_⟩
  · rintro m _ rfl _; exact ⟨rfl, rfl⟩
  rintro pc s _ _ ⟨rfl, rfl⟩
  refine ⟨rfl, ?_⟩
  cases (u.runBlock pc s).2 with
  | exit => exact .exit _ rfl
  | go => exact .go ⟨rfl, rfl⟩

/-- One or more complete blocks with their combined observable events. -/
inductive RunBlocks (u : Executable) :
    Nat → Frame u.width → List RuntimeEvent → Control u.width → Prop where
  | last {i s es ctrl} (step : u.runBlock i s = (es, ctrl)) : RunBlocks u i s es ctrl
  | cons {i s es j t fs ctrl} (step : u.runBlock i s = (es, .go j t))
      (rest : RunBlocks u j t fs ctrl) : RunBlocks u i s (es ++ fs) ctrl

inductive AlignBlocks (R : WorldRel) (u v : Executable) (rel : FrameRel u v) : FrameRel u v where
  | now {i s j t} (events : (u.runBlock i s).1 = (v.runBlock j t).1)
      (ctrl : ControlLink R rel (u.runBlock i s).2 (v.runBlock j t).2) :
      AlignBlocks R u v rel i s j t
  | pack {i s j t c} (steps : RunBlocks u i s (v.runBlock j t).1 c)
      (ctrl : ControlLink R rel c (v.runBlock j t).2) : AlignBlocks R u v rel i s j t
  | left {i s x a j t} (step : u.runBlock i s = ([], .go x a))
      (next : AlignBlocks R u v rel x a j t) : AlignBlocks R u v rel i s j t
  | right {i s j t y b} (step : v.runBlock j t = ([], .go y b))
      (next : AlignBlocks R u v rel i s y b) : AlignBlocks R u v rel i s j t

structure Stutters (R : WorldRel) (u v : Executable) (rel : FrameRel u v) : Prop where
  params : u.params = v.params
  start : ∀ m n, R m n → ∀ seed, rel u.entry (preload u.width m seed) v.entry (preload v.width n seed)
  block : ∀ i s j t, rel i s j t → AlignBlocks R u v rel i s j t

def Aligned (R : WorldRel) (u v : Executable) : Prop := ∃ rel, Stutters R u v rel

theorem RelatedOn.aligned {R : WorldRel} {u v : Executable} (h : RelatedOn R u v) : Aligned R u v := by
  obtain ⟨rel, sim⟩ := h
  refine ⟨rel, sim.params, sim.start, ?_⟩
  intro i s j t m
  obtain ⟨es, ctrl⟩ := sim.block i s j t m
  exact .now es ctrl

private inductive Chain (R : WorldRel) : List Executable → List Executable → Prop where
  | nil : Chain R [] []
  | cons {u v us vs} (h : Aligned R u v) (tail : Chain R us vs) : Chain R (u :: us) (v :: vs)

private inductive Pair (R : WorldRel) : Option (List Executable) → Option (List Executable) → Prop where
  | none : Pair R none none
  | some {us vs} (h : Chain R us vs) : Pair R (some us) (some vs)

private inductive CursorRel (R : WorldRel) : Cursor → Cursor → Prop where
  | ready {m n} (inputs) (h : R m n) : CursorRel R (.ready m inputs) (.ready n inputs)
  | pending {m n} (req rest) {us vs} (hs : R m n) (h : Chain R us vs) :
      CursorRel R (.pending m us req rest) (.pending n vs req rest)
  | active {u v rel pc pc' s t us vs} (req rest) (h : Chain R us vs) (sim : Stutters R u v rel)
      (hr : rel pc s pc' t) :
      CursorRel R (.active u pc s us req rest) (.active v pc' t vs req rest)
  | stopped (status) {m n} (h : R m n) : CursorRel R (.stopped status m) (.stopped status n)

variable {View α : Type} {R : WorldRel}

structure Observes (R : WorldRel) (view : Memory → View) : Prop where
  refl : ∀ m, R m m
  drive : ∀ i : Input, ∀ {m n}, R m n → R (i.drive m) (i.drive n)
  same : ∀ {m n}, R m n → view m = view n

private def resume (u : Executable) (us : List Executable) (req : Input) (rest : List Input) :
    Control u.width → Cursor
  | .go pc s => .active u pc s us req rest
  | .exit .returned m => .pending m us req rest
  | .exit status m => .stopped status m

private theorem RunBlocks.emit {u : Executable} {pc s es c} (run : RunBlocks u pc s es c)
    (view : Memory → View) (p : Roots Executable) (us : List Executable)
    (req : Input) (rest : List Input) :
    Trace.Segment (machine view p) (.active u pc s us req rest)
      (es.map Event.emit) (resume u us req rest c) := by
  induction run with
  | last step =>
    apply Trace.Segment.one
    simp only [machine, step]
    cases c with
    | go => rfl
    | exit status => cases status <;> rfl
  | cons step _ ih =>
    rw [List.map_append]
    exact .cons (by simp [machine, step]) ih.path

private theorem machine_step {p q : Roots Executable} {view : Memory → View}
    (obs : Observes R view) (roots : ∀ request, Pair R (select p request) (select q request))
    (s t : Cursor) (h : CursorRel R s t) :
    Trace.Align (machine view p) (machine view q) (CursorRel R) s t := by
  cases h with
  | ready inputs hs =>
    apply Trace.Align.now
    cases inputs with
    | nil => simp only [machine, obs.same hs]; exact .stop _
    | cons i rest =>
      have driven := obs.drive i hs
      simp only [machine]
      have r := roots i.request
      generalize select p i.request = a, select q i.request = b at *
      cases r with
      | none => rw [obs.same driven]; exact .stop _
      | some us => exact .more _ (.pending _ _ driven us)
  | pending _ _ hs h =>
    apply Trace.Align.now
    cases h with
    | nil =>
      simp only [machine, obs.same hs]
      exact .more _ (.ready _ hs)
    | cons h tail =>
      obtain ⟨_, sim⟩ := h
      simp only [machine, sim.params]
      split
      · exact .more _ (.active _ _ tail sim (sim.start _ _ hs _))
      · rw [obs.same hs]; exact .stop _
  | @active u v rel pc pc' s t us vs req rest tail sim hr =>
    have align := sim.block pc s pc' t hr
    clear hr
    induction align with
    | @now i a j b es ctrl =>
      apply Trace.Align.now
      simp only [machine, es]
      generalize (u.runBlock i a).2 = l, (v.runBlock j b).2 = r at *
      refine .more _ ?_
      cases ctrl with
      | go next => exact .active _ _ tail sim next
      | exit status hs =>
        cases status with
        | returned => exact .pending _ _ hs tail
        | _ => exact .stopped _ hs
    | @pack i a j b c steps ctrl =>
      refine Trace.Align.group (steps.emit view p us req rest)
        (RunBlocks.emit (u := v) (pc := j) (s := b) (RunBlocks.last rfl) view q vs req rest) ?_
      generalize (v.runBlock j b).2 = d at *
      cases ctrl with
      | go next => exact .active _ _ tail sim next
      | exit status hs =>
        cases status with
        | returned => exact .pending _ _ hs tail
        | _ => exact .stopped _ hs
    | left step _ ih => exact .left (by simp [machine, step]) ih
    | right step _ ih => exact .right (by simp [machine, step]) ih
  | stopped _ hs => apply Trace.Align.now; simp only [machine, obs.same hs]; exact .stop _

private theorem select_map (p : Roots α) (f g : α → Executable)
    (h : ∀ x, Aligned R (f x) (g x)) (req : Request) :
    Pair R (select (p.map f) req) (select (p.map g) req) := by
  have all : ∀ xs : List α, Chain R (xs.map f) (xs.map g) := by
    intro xs
    induction xs with
    | nil => exact .nil
    | cons x _ ih => exact .cons (h x) ih
  have opt : ∀ xs : Option (List α), Pair R (xs.map (List.map f)) (xs.map (List.map g)) := by
    rintro (_ | xs)
    · exact .none
    · exact .some (all xs)
  cases req with
  | observe => exact .some (all _)
  | update e entry =>
    cases entry with
    | fromInputs =>
      simp only [select, Roots.map]
      cases p.updates e .fromInputs with
      | some => exact .some (all _)
      | none =>
        cases p.updates e .transition with
        | none => exact .none
        | some xs => exact .some (by simpa using all (p.observe ++ xs))
    | _ => exact opt _

/-- This also applies to expanded control-flow graphs whose private
    temporaries have been inlined into executable block expressions. -/
theorem executable_traces (p : Roots α) (f g : α → Executable)
    {view : Memory → View} (obs : Observes R view)
    (h : ∀ x, Aligned R (f x) (g x)) (m : Memory) (inputs : List Input) :
    Trace.observe (machine view (p.map f)) (.ready m inputs) =
      Trace.observe (machine view (p.map g)) (.ready m inputs) := by
  apply Trace.stutter_sound (rel := CursorRel R) _ (.ready inputs (obs.refl m))
  apply machine_step obs
  exact select_map p f g h

/-- A relation on memories is admissible when external input patches
    preserve it and all observations agree, including error exits. -/
theorem equivalent_aligned (p : Roots α) (f g : α → ExecutionUnit) (four : Bool)
    {view : Memory → View} (obs : Observes R view)
    (h : ∀ x, Aligned R (lower four (f x)) (lower four (g x))) :
    Equivalent four view (p.map f) (p.map g) := by
  intro m inputs
  simpa only [observe, Roots.map, List.map_map, Option.map_map, Function.comp_def] using
    executable_traces p (lower four ∘ f) (lower four ∘ g) obs h m inputs

theorem equivalent_on (p : Roots α) (f g : α → ExecutionUnit) (four : Bool)
    {view : Memory → View} (obs : Observes R view)
    (h : ∀ x, RelatedOn R (lower four (f x)) (lower four (g x))) :
    Equivalent four view (p.map f) (p.map g) :=
  equivalent_aligned p f g four obs fun x => (h x).aligned

theorem equivalent_of_units (p : Roots α) (f g : α → ExecutionUnit) (four : Bool)
    (view : Memory → View) (h : ∀ x, Related (lower four (f x)) (lower four (g x))) :
    Equivalent four view (p.map f) (p.map g) :=
  equivalent_on (R := Eq) p f g four
    ⟨fun _ => rfl, fun i {_ _} => congrArg i.drive, fun {_ _} => congrArg view⟩ h

#print axioms executable_traces
#print axioms equivalent_aligned
#print axioms equivalent_on
#print axioms equivalent_of_units
end Optimizer.Sir.Execution
