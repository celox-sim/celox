import SirFocus

namespace Optimizer.Sir.Execution.Slots
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}

variable (c : Context α) (roots : Roots α)

def replay (c : Context α) (roots : Roots α) := { c with roots := roots }

theorem pass_eq (four : Bool) (p : Optimization.Program α) (s : Optimization.Pass) :
    (replay c roots).pass four p s = c.pass four p s := by
  cases s with
  | phase f => cases f <;> rfl
  | _ => rfl

theorem stage_eq (f : α → Bool) (s : Optimization.Stage four p) :
    Focus.stage (replay c roots) f p s = Focus.stage c f p s := by
  cases s with
  | passes xs =>
    have eq : Focus.pass (replay c roots) f four = Focus.pass c f four := by
      funext t x
      unfold Focus.pass
      rw [pass_eq]
    simp only [Focus.stage,Focus.passes,eq]
  | _ => rfl

theorem step_eq (f : α → Bool) (op : Builder.Op α four) :
    Focus.step (replay c roots) f p op = Focus.step c f p op := by
  cases op with
  | typed make => exact stage_eq c roots f (make p)
  | _ => rfl

theorem ops_eq (call : Builder.Invocation α four) :
    Focus.ops (replay c roots) call = Focus.ops c call := by
  have eq : Builder.expand (replay c roots) call.1 = Builder.expand c call.1 := by
    funext task
    cases task <;> rfl
  rw [Focus.ops,eq]
  rfl

/-- The program-wide analyses use the whole inventory and visibility.
    Changing the sequence of invocations at runtime cannot change the
    code that was generated for any of its members. -/
theorem pipeline_eq (calls : List (Focus.Call α four)) (p : Optimization.Program α) :
    Focus.pipeline (replay c roots) calls p = Focus.pipeline c calls p := by
  induction calls generalizing p with
  | nil => rfl
  | cons call rest ih =>
    have eq : Focus.step (replay c roots) call.1 (four := four) = Focus.step c call.1 :=
      funext fun _ => funext fun _ => step_eq c roots _ _
    rw [Focus.pipeline,ih,ops_eq,Focus.run,eq]
    rfl

theorem any_roots (calls : List (Focus.Call α four)) (p : Optimization.Program α) :
    Builder.Preserves (replay c roots) four p (Focus.pipeline c calls p) := by
  rw [← pipeline_eq c roots]
  exact Focus.arbitrary _ _ _
#print axioms pass_eq
#print axioms stage_eq
#print axioms step_eq
#print axioms ops_eq
#print axioms pipeline_eq
#print axioms any_roots
end Optimizer.Sir.Execution.Slots

namespace Optimizer.Sir.Execution.Slots
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}

inductive Owner where
  | observe
  | update (event : Nat) (atEntry : Execution.Entry)
  | process
  | function

structure Slot where
  owner : Owner
  ordinal : Nat
  body : FiniteUnit

/-- Repeated units remain distinct both within a group and across
    groups. Structural equality of code does not determine its owner. -/
def number (owner : Owner) : Nat → List FiniteUnit → List Slot
  | _, [] => []
  | i, u :: rest => ⟨owner,i,u⟩ :: number owner (i+1) rest

theorem numbers (owner : Owner) (i : Nat) (us : List FiniteUnit) :
    (number owner i us).map (fun s => (s.owner,s.ordinal)) =
      (List.range' i us.length).map (fun j => (owner,j)) := by
  induction us generalizing i with
  | nil => rfl
  | cons x xs ih => simp [number,List.range',ih]

theorem recover (owner : Owner) (i : Nat) (us : List FiniteUnit) :
    (number owner i us).map (fun s => s.body.code) = us.map FiniteUnit.code := by
  induction us generalizing i with
  | nil => rfl
  | cons x xs ih => simp [number,ih]

theorem lookup (owner : Owner) (i : Nat) (us : List FiniteUnit)
    {s : Slot} (m : s ∈ number owner i us) : s.owner = owner ∧ s.body ∈ us := by
  induction us generalizing i with
  | nil => simp [number] at m
  | cons x xs ih =>
    rcases List.mem_cons.mp m with rfl | tail
    · exact ⟨rfl,List.mem_cons_self⟩
    · exact ⟨(ih _ tail).1,List.mem_cons_of_mem _ (ih _ tail).2⟩

structure Source where
  event : Sparse.Program
  processes : List FiniteUnit
  functions : List FiniteUnit
  processOk : ∀ u ∈ processes, SSA.Valid u
  functionOk : ∀ u ∈ functions, SSA.Valid u

variable (r : Source)

def Source.get (a : Nat) (e : Execution.Entry) := r.event.roots.updates a e

def Source.updates := r.event.keys.flatMap fun a => Sparse.kinds.flatMap fun e =>
  number (.update a e) 0 ((r.get a e).getD [])

def Source.inventory :=
  number .observe 0 r.event.roots.observe ++
    (r.updates ++ (number .process 0 r.processes ++ number .function 0 r.functions))

theorem Source.member {a : Nat} {e : Execution.Entry} {g : List FiniteUnit}
    (hit : r.get a e = some g) : number (.update a e) 0 g ⊆ r.inventory := by
  intro s mem
  have k : e ∈ Sparse.kinds := by cases e <;> simp [Sparse.kinds]
  exact List.mem_append_right _ (List.mem_append_left _ (List.mem_flatMap.mpr
    ⟨a,r.event.coverage hit,List.mem_flatMap.mpr ⟨e,k,by simpa [hit]⟩⟩))

theorem Source.valid {s : Slot} (m : s ∈ r.inventory) : SSA.Valid s.body := by
  rcases List.mem_append.mp m with obs | rest
  · exact r.event.valid.1 _ (lookup _ _ _ obs).2
  rcases List.mem_append.mp rest with evt | aux
  · obtain ⟨a,_,entries⟩ := List.mem_flatMap.mp evt
    obtain ⟨e,_,mem⟩ := List.mem_flatMap.mp entries
    cases hit : r.get a e with
    | none => simp [hit,number] at mem
    | some g =>
      exact r.event.valid.2 hit s.body
        (lookup (.update a e) 0 g (s := s) (by simpa [hit] using mem)).2
  rcases List.mem_append.mp aux with process | fn
  · exact r.processOk _ (lookup _ _ _ process).2
  · exact r.functionOk _ (lookup _ _ _ fn).2
#print axioms numbers
#print axioms recover
#print axioms lookup
#print axioms Source.member
#print axioms Source.valid
end Optimizer.Sir.Execution.Slots

namespace Optimizer.Sir.Execution.Slots
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}

variable (r : Source)

abbrev Id (r : Source) := {s : Slot // s ∈ r.inventory}

def attach (xs : List Slot) (h : xs ⊆ r.inventory) : List (Id r) :=
  xs.attach.map fun s => ⟨s.val,h s.property⟩

def Source.observe :=
  attach r (number .observe 0 r.event.roots.observe) fun _ m => List.mem_append_left _ m

def Source.indexed (a : Nat) (e : Execution.Entry) : Option (List (Id r)) :=
  match hit : r.get a e with
  | none => none
  | some g => some (attach r (number (.update a e) 0 g) (r.member hit))

def Source.process :=
  attach r (number .process 0 r.processes) fun _ m =>
    List.mem_append_right _ (List.mem_append_right _ (List.mem_append_left _ m))

def Source.function :=
  attach r (number .function 0 r.functions) fun _ m =>
    List.mem_append_right _ (List.mem_append_right _ (List.mem_append_right _ m))

def Source.roots : Roots (Id r) := ⟨r.observe,r.indexed⟩

def Source.original : Optimization.Program (Id r) :=
  ⟨fun u => u.val.body,fun u => r.valid u.property⟩

theorem owner {kind : Owner} {us : List FiniteUnit}
    (h : number kind 0 us ⊆ r.inventory) {s : Id r}
    (m : s ∈ attach r (number kind 0 us) h) : s.val.owner = kind := by
  obtain ⟨u,_,rfl⟩ := List.mem_map.mp m
  exact (lookup _ _ _ u.property).1

theorem restored (kind : Owner) (us : List FiniteUnit)
    (h : number kind 0 us ⊆ r.inventory) :
    (attach r (number kind 0 us) h).map (fun a => (r.original.units a).code) =
      us.map FiniteUnit.code := by
  simpa [attach,Source.original,List.map_map,Function.comp_def] using recover kind 0 us

theorem event (a : Nat) (e : Execution.Entry) :
    (r.indexed a e).map (List.map fun s => (r.original.units s).code) =
      (r.get a e).map (List.map FiniteUnit.code) := by
  unfold Source.indexed
  split
  · rename_i hit
    rw [hit]
    rfl
  · rename_i hit
    rw [Option.map_some,restored,hit]
    rfl

theorem roots_eq :
    r.roots.map (fun s => (r.original.units s).code) = r.event.roots.map FiniteUnit.code := by
  simp only [Roots.map,Source.roots,Source.observe,restored]
  exact congrArg (Roots.mk _) (funext fun a => funext (event r a))

theorem auxiliary :
    r.process.map (fun s => (r.original.units s).code) = r.processes.map FiniteUnit.code ∧
    r.function.map (fun s => (r.original.units s).code) = r.functions.map FiniteUnit.code :=
  ⟨restored r _ _ _,restored r _ _ _⟩
#print axioms owner
#print axioms restored
#print axioms event
#print axioms roots_eq
#print axioms auxiliary
end Optimizer.Sir.Execution.Slots

namespace Optimizer.Sir.Execution.Slots
open Optimization
variable {α V : Type} {four : Bool} {p q : Optimization.Program α}

variable (r : Source)

structure Interface (r : Source) where
  exposed : List Nat
  comb : Id r → Bool
  shared : Nat → Option Nat := fun _ => none
  dynamic : List Nat := []

def Source.context (i : Interface r) : Context (Id r) where
  ids := r.inventory.attach
  complete := by simp [Id]
  roots := r.roots
  exposed := i.exposed
  comb := i.comb
  shared := i.shared
  dynamic := i.dynamic

def Source.prepare (l : Sparse.Layout) := { r with event := r.event.prepare l }

def Source.output (i : Interface r) (calls : List (Focus.Call (Id r) four)) :=
  Focus.pipeline (r.context i) calls r.original

theorem all_roots (i : Interface r) (calls : List (Focus.Call (Id r) four))
    (roots : Roots (Id r)) :
    Builder.Preserves (replay (r.context i) roots) four r.original (r.output i calls) :=
  any_roots _ _ _ _

theorem optional (i : Interface r) (calls : List (Focus.Call (Id r) four))
    (view : List (Nat → Cell) → V) :
    Equivalent four ((r.context i).view view) (r.event.roots.map FiniteUnit.code)
      ((r.context i).program (r.output i calls).units) := by
  rw [← roots_eq r]
  exact (all_roots r i calls r.roots).2 view

/-- Observe every activation of either list of standalone units.
    Runtime call effects within a unit still use the SIR call interface. -/
theorem standalone (i : Interface r) (calls : List (Focus.Call (Id r) four))
    (view : List (Nat → Cell) → V) (functions : Bool) :
    let code := if functions then r.functions else r.processes
    let ids := if functions then r.function else r.process
    Equivalent four ((r.context i).view view)
      ⟨code.map FiniteUnit.code,fun _ _ => none⟩
      ⟨ids.map (fun s => ((r.output i calls).units s).code),fun _ _ => none⟩ := by
  cases functions
  · simp only [Bool.false_eq_true, ↓reduceIte,← (auxiliary r).1]
    exact (all_roots r i calls ⟨r.process,fun _ _ => none⟩).2 view
  · simp only [↓reduceIte,← (auxiliary r).2]
    exact (all_roots r i calls ⟨r.function,fun _ _ => none⟩).2 view

theorem all_inputs (l : Sparse.Layout) (ok : Sparse.EventOk l r.event.roots)
    (i : Interface (r.prepare l)) (calls : List (Focus.Call (Id (r.prepare l)) four))
    (view : List (Nat → Cell) → V) (m : Memory) (inputs : List Input) :
    let s := r.prepare l
    let c := s.context i
    Sparse.before l four (c.view view) r.event.roots m inputs =
      observe four (c.view view) (c.program (s.output i calls).units) m inputs :=
  (Sparse.all_requests ok four _ m inputs).trans (optional (r.prepare l) i calls view m inputs)
#print axioms all_roots
#print axioms optional
#print axioms standalone
#print axioms all_inputs
end Optimizer.Sir.Execution.Slots
