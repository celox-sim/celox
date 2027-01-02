import SirDriverTrace

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Dispatching
variable {α β : Type} {four : Bool}

structure Lane (α : Type) where
  lane : Nat
  unit : α

def package (fields : List Nat) (units : List α) :=
  (fields.zip units).map fun p => Lane.mk p.1 p.2

/-- Extract lane numbers before moving the units, run the fixed-size
    pass manager, and put the lane numbers back by position. -/
def mapUnits (f : α → β) (xs : List (Lane α)) :=
  if xs.isEmpty then [] else package (xs.map Lane.lane) ((xs.map Lane.unit).map f)

theorem paired (f : α → β) (xs : List (Lane α)) :
    package (xs.map Lane.lane) ((xs.map Lane.unit).map f) =
      xs.map fun s => Lane.mk s.lane (f s.unit) := by
  unfold package
  induction xs with
  | nil => rfl
  | cons x xs ih => simp only [List.map_cons,List.zip_cons_cons,ih]

theorem by_unit (f : α → β) (xs : List (Lane α)) :
    mapUnits f xs = xs.map fun s => Lane.mk s.lane (f s.unit) := by
  simp only [mapUnits,paired]
  cases xs <;> rfl

theorem assigned (f : α → β) (xs : List (Lane α)) :
    (mapUnits f xs).map Lane.lane = xs.map Lane.lane := by
  rw [by_unit,List.map_map]
  rfl

theorem unpack (f : α → β) (xs : List (Lane α)) :
    (mapUnits f xs).map Lane.unit = (xs.map Lane.unit).map f := by
  rw [by_unit,List.map_map,List.map_map]
  rfl

structure Kernel (α : Type) where
  evaluations : List (Lane α)
  applications : List (Lane α)

def Kernel.units (k : Kernel α) := k.evaluations ++ k.applications

structure Program (α : Type) where
  observe : List (Lane α)
  events : Nat → Option (Kernel α)

variable (p : Program α)

/-- The sequential order of a partitioned kernel is all evaluations
    followed by all applications. Missing event entries stay absent. -/
def Program.roots : Roots α :=
  ⟨p.observe.map Lane.unit,fun addr entry =>
    match entry with
    | .transition => (p.events addr).map fun k => k.units.map Lane.unit
    | _ => none⟩

def Program.map (f : α → β) : Program β :=
  ⟨mapUnits f p.observe,fun addr => (p.events addr).map fun k =>
    ⟨mapUnits f k.evaluations,mapUnits f k.applications⟩⟩

theorem reassemble (f : α → β) :
    (p.map f).roots = p.roots.map f := by
  simp only [Program.roots,Program.map,Roots.map,unpack]
  congr 1
  funext a e
  cases e <;> cases p.events a <;> simp [Kernel.units,unpack,List.map_append]
#print axioms paired
#print axioms by_unit
#print axioms assigned
#print axioms unpack
#print axioms reassemble
end Optimizer.Sir.Execution.Parallel

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Dispatching
variable {α β : Type} {four : Bool}

variable (p : Program α)

def Program.tag : Program (Part × α) :=
  ⟨mapUnits (Prod.mk .observe) p.observe,fun a => (p.events a).map fun k =>
    ⟨mapUnits (Prod.mk .evaluations) k.evaluations,
     mapUnits (Prod.mk .applications) k.applications⟩⟩

theorem forget : p.tag.map Prod.snd = p := by
  have h (xs : List (Lane α)) (k : Part) :
      mapUnits Prod.snd (mapUnits (Prod.mk k) xs) = xs := by
    simp [by_unit,List.map_map,Function.comp_def]
  cases p with
  | mk obs events =>
    simp only [Program.tag,Program.map,h]
    congr 1
    funext a
    cases events a <;> simp [h]

/-- Lane numbers are independent of the manager, including repeated
    lane IDs. No component is lost by the zip after reassembly. -/
def Ownership (out : Program β) :=
  (out.observe.map Lane.lane = p.observe.map Lane.lane) ∧
  ∀ a, (out.events a).map (fun k =>
      (k.evaluations.map Lane.lane,k.applications.map Lane.lane)) =
    (p.events a).map (fun k => (k.evaluations.map Lane.lane,k.applications.map Lane.lane))

theorem unchanged (f : Part × α → β) : Ownership p (p.tag.map f) := by
  exact ⟨by simp [Program.tag,Program.map,assigned],fun a => by
    cases h : p.events a <;> simp [Program.tag,Program.map,h,assigned]⟩

theorem restored (f : α → β) :
    p.tag.roots.map (fun id => f id.2) = p.roots.map f := by
  have h := congrArg (fun x => x.roots.map f) (forget p)
  simpa only [reassemble,Roots.map,Option.map_map,List.map_map,Function.comp_def] using h

def input (code : Optimization.Program α) : Optimization.Program (Part × α) :=
  ⟨fun s => code.units s.2, fun s => code.valid s.2⟩

def job (part : Part) (manager : Manager) (flags : Projected.SirBuilder.Enabled)
    (opts : Manager → Execution.Builder.Options (Part × α) four) :
    Focus.Call (Part × α) four :=
  (fun i => decide (i.1 = part),opts manager,flags,mode manager)

def jobs (flags : Projected.SirBuilder.Enabled)
    (opts : Manager → Execution.Builder.Options (Part × α) four) :=
  [job .observe comb flags opts,job Projected.Lanes.initial evaluation flags opts,job later publication flags opts]

theorem order (flags : Projected.SirBuilder.Enabled)
    (opts : Manager → Execution.Builder.Options (Part × α) four) :
    jobs flags opts =
      [job .observe .combinational flags opts,job .evaluations .evalOnly flags opts,
        job .applications .applyOnly flags opts] := by
  simp [jobs,lanes_observe,lanes_initial,lanes_evaluate,lanes_later,lanes_publish]
#print axioms forget
#print axioms unchanged
#print axioms restored
#print axioms order
end Optimizer.Sir.Execution.Parallel

namespace Optimizer.Sir.Execution.Parallel
open Optimization Projected.Lanes Dispatching
variable {α β : Type} {four : Bool}

variable (p : Program α) (c : Context (Part × α)) (code : Optimization.Program α)
variable (enabled : Bool) (flags : Projected.SirBuilder.Enabled)
variable (opts : Manager → Execution.Builder.Options (Part × α) four)

def optimized := Focus.pipeline c (if enabled then jobs flags opts else []) (input code)

def output := p.tag.map (optimized c code enabled flags opts).units

def executable (src : Program FiniteUnit) := src.roots.map FiniteUnit.code

theorem ownership : Ownership p (output p c code enabled flags opts) :=
  unchanged _ _

theorem schedules (roots : Roots (Part × α)) :
    Builder.Preserves (Slots.replay c roots) four (input code) (optimized c code enabled flags opts) :=
  Slots.any_roots _ _ _ _

theorem stage {V : Type} (view : List (Nat → Cell) → V) :
    Equivalent four (c.view view) (executable (p.map code.units))
      (executable (output p c code enabled flags opts)) := by
  have h := (schedules c code enabled flags opts p.tag.roots).2 view
  have inp : (Slots.replay c p.tag.roots).program (input code).units =
      executable (p.map code.units) := by
    rw [executable,reassemble,← restored]
    simp only [Slots.replay,Context.program,input,Roots.map,List.map_map,
      Option.map_map,Function.comp_def]
  have out : (Slots.replay c p.tag.roots).program (optimized c code enabled flags opts).units =
      executable (output p c code enabled flags opts) := by
    rw [executable,output,reassemble]
    simp only [Slots.replay,Context.program,Roots.map,List.map_map,Option.map_map,
      Function.comp_def]
  rw [inp,out] at h
  exact h

def conditional (src : Option (Program α)) :=
  src.map fun prog => output prog c code enabled flags opts

theorem absent : conditional c code enabled flags opts none = none := rfl

/-- Any list of selected units in any order, using exactly the same
    order in the source and target. The scheduler's separate dependency
    condition for concurrent execution is outside this statement. -/
theorem any_order {V : Type} (view : List (Nat → Cell) → V) (xs : List (Lane (Part × α))) :
    Equivalent four (c.view view)
      ⟨(mapUnits (fun i => ((input code).units i).code) xs).map Lane.unit,fun _ _ => none⟩
      ⟨(mapUnits (fun i => ((optimized c code enabled flags opts).units i).code) xs).map Lane.unit,
        fun _ _ => none⟩ := by
  rw [unpack,unpack]
  exact (schedules c code enabled flags opts ⟨xs.map Lane.unit,fun _ _ => none⟩).2 view
#print axioms ownership
#print axioms schedules
#print axioms stage
#print axioms absent
#print axioms any_order
end Optimizer.Sir.Execution.Parallel
