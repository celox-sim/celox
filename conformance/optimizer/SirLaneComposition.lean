import SirLaneTrial

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

abbrev Mask := Nat → Bool
abbrev Selection := Nat → Mask

def union (d e : Mask) : Mask := fun o => d o || e o

variable (l : Rewrite.Layout) (d e : Mask)

open Rewrite

theorem selects (a : Nat) :
    chosen l (union d e) a = (chosen l d a || chosen l e a) := by
  apply Bool.eq_iff_iff.mpr
  simp only [chosen_iff,union,Bool.or_eq_true,and_or_left]

theorem redirect (a : Nat) :
    address l e (address l d a) = address l (union d e) a := by
  by_cases h : chosen l d a
  · rw [Rewrite.stable _ _ _ h, Rewrite.stable l (union d e) a (by simp [selects,h])]
    have fixed := EventGraph.exclusive_region l.toGraph (l.to_stable a)
    have no : chosen l e (l.canonical (l.object a)) = false := by
      simp [← Bool.not_eq_true,chosen_iff,fixed]
    simp [address,no]
  · simp [address,selects,h]

theorem retained (a b : Nat) :
    keep l (union d e) a b = (keep l d a b && keep l e a b) := by
  suffices keep l (union d e) a b = false ↔ (keep l d a b && keep l e a b) = false by
    revert this
    cases keep l (union d e) a b <;> cases (keep l d a b && keep l e a b) <;> decide
  rw [Bool.and_eq_false_iff]
  simp only [omitted,union,Bool.or_eq_true,or_and_right]

#print axioms selects
#print axioms redirect
#print axioms retained
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (d e : Mask)

theorem step (x : Instruction w) :
    (Rewrite.instruction l d x).bind (Rewrite.instruction l e) =
      Rewrite.instruction l (union d e) x := by
  cases x with
  | commit a b =>
    cases h : Rewrite.keep l d a b <;> simp [Rewrite.instruction,retained,h]
  | load | store | observedStore =>
    simp [Rewrite.instruction,Projected.Lanes.Edit.retainAccess,redirect]
  | _ => rfl

theorem block (xs : List (Instruction w)) :
    (xs.filterMap (Rewrite.instruction l d)).filterMap (Rewrite.instruction l e) =
      xs.filterMap (Rewrite.instruction l (union d e)) := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    rw [List.filterMap_cons,List.filterMap_cons,← step]
    cases Rewrite.instruction l d x <;> simp [List.filterMap_cons,ih]

theorem unit (u : FiniteUnit) :
    Rewrite.unit l e (Rewrite.unit l d u) = Rewrite.unit l (union d e) u := by
  have blocks : (Rewrite.unit l e (Rewrite.unit l d u)).code.blocks =
      (Rewrite.unit l (union d e) u).code.blocks := by
    funext pc
    simp only [Rewrite.unit,Visibility.apply,Visibility.rewrite,Option.map_map]
    cases u.code.blocks pc <;> simp [block]
  have lift (x y : FiniteUnit) (code : x.code = y.code) (keys : x.keys = y.keys) : x = y := by
    cases x; cases y; cases code; cases keys; rfl
  exact lift _ _ (congrArg (fun f => { u.code with blocks := f }) blocks) rfl

theorem lane (a : Lane Annotated) :
    Rewrite.lane l e (Rewrite.lane l d a) = Rewrite.lane l (union d e) a := by
  have lift (u v : FiniteUnit) (x : Calls u.code.width) (y : Calls v.code.width)
      (eq : u = v) (he : HEq x y) : Annotated.mk u x = Annotated.mk v y := by
    cases eq; cases he; rfl
  exact congrArg (Lane.mk a.lane)
    (lift (Rewrite.unit l e (Rewrite.unit l d a.unit.unit)) (Rewrite.unit l (union d e) a.unit.unit)
      a.unit.calls a.unit.calls (unit l d e a.unit.unit) HEq.rfl)

#print axioms step
#print axioms block
#print axioms unit
#print axioms lane
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout)

def noneSelected : Selection := fun _ _ => false

def add (d e : Selection) : Selection := fun i => union (d i) (e i)

def transform (d : Selection) (k : Kernel Annotated) : Kernel Annotated :=
  let edit := fun j => Rewrite.lane l (d j)
  ⟨k.evaluations.mapIdx edit,k.applications.mapIdx edit⟩

theorem entries (d : Selection) (k : Kernel Annotated) (i : Nat) :
    Rewrite.atPair (transform l d k) i =
      ((Rewrite.atPair k i).1.map (Rewrite.lane l (d i)),
       (Rewrite.atPair k i).2.map (Rewrite.lane l (d i))) := by
  simp [Rewrite.atPair,transform]

theorem identity (k : Kernel Annotated) : transform l noneSelected k = k := by
  apply Dense.ext
  intro i
  have idle : Rewrite.lane l (noneSelected i) = id :=
    funext (Rewrite.empty_lane _ _ (fun _ => rfl))
  rw [entries,idle]
  simp

theorem compose (d e : Selection) (k : Kernel Annotated) :
    transform l e (transform l d k) = transform l (add d e) k := by
  apply Dense.ext
  intro i
  rw [entries,entries,entries]
  simp [Option.map_map,Function.comp_def,lane,add]

theorem commute (d e : Selection) (k : Kernel Annotated) :
    transform l e (transform l d k) = transform l d (transform l e k) := by
  rw [compose,compose]
  have eq : add d e = add e d := by
    funext i obj
    exact Bool.or_comm _ _
  rw [eq]

theorem idempotent (d : Selection) (k : Kernel Annotated) :
    transform l d (transform l d k) = transform l d k := by
  rw [compose]
  have eq : add d d = d := by funext i obj; simp [add,union]
  rw [eq]

theorem reconstruct (info : Trial.Info) (k : Kernel Annotated) :
    transform l (Trial.chosen l info k) k =
      Rewrite.publish l (Trial.effects info) k (Trial.trial l info) :=
  (Rewrite.each_pair ..).symm

#print axioms entries
#print axioms identity
#print axioms compose
#print axioms commute
#print axioms idempotent
#print axioms reconstruct
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (d : Selection) (k : Kernel Annotated)

def one (o : Nat) : Selection := fun i x => d i x && x == o

theorem miss (none : ∀ j, d j o = false) : transform l (one d o) k = k := by
  have empty : one d o = noneSelected := by
    funext j y
    by_cases h : y = o
    · subst y; simp [one,none,noneSelected]
    · simp [one,h,noneSelected]
  rw [empty,identity]

theorem hit (p : Range) (yes : d i (l.object p.src))
    (unique : ∀ j, d j (l.object p.src) → i = j) :
    transform l (one d (l.object p.src)) k = Rewrite.pair l (Dense.select l p) k i := by
  apply Dense.ext
  intro j
  rw [entries]
  by_cases eq : i = j
  · subst j
    have here : one d (l.object p.src) i = Dense.select l p := by
      funext x
      by_cases h : x = l.object p.src
      · subst x; simp [one,yes,Dense.select]
      · simp [one,h,Dense.select]
    rw [here]
    exact (Rewrite.current l (fun _ _ _ => Dense.select l p) k i).symm
  · have empty : Rewrite.lane l (one d (l.object p.src) j) = id := by
      apply funext
      apply Rewrite.empty_lane
      intro x
      apply Bool.eq_false_iff.mpr
      intro on
      obtain ⟨pick,matchKey⟩ := Bool.and_eq_true_iff.mp on
      exact eq (unique _ ((beq_iff_eq.mp matchKey) ▸ pick))
    rw [empty]
    simp only [Option.map_id_fun]
    exact (Rewrite.different l (fun _ _ _ => Dense.select l p) k i j eq).symm

#print axioms miss
#print axioms hit
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)

def included (ps : List Range) (obj : Nat) :=
  ps.any fun q => obj == l.object q.src

def restrict (ps : List Range) (d : Selection) : Selection :=
  fun i obj => d i obj && included l ps obj

theorem insert (ps : List Range) (p : Range) (d : Selection) :
    restrict l (p::ps) d = add (restrict l ps d) (one d (l.object p.src)) := by
  funext i o
  simp only [restrict,included,one,add,union,List.any_cons]
  cases d i o <;> simp [Bool.or_comm]

/-- Each decision is evaluated on the original kernel. Only its
    write set is restricted for the intermediate program. -/
def phase (ps : List Range) (k : Kernel Annotated) :=
  transform l (restrict l ps (Trial.chosen l info k)) k

theorem start (k : Kernel Annotated) : phase l info [] k = k := by
  have empty : restrict l [] (Trial.chosen l info k) = noneSelected := by
    funext i obj; simp [restrict,included,noneSelected]
  rw [phase,empty,identity]

theorem inactive (p : Range) (ps : List Range) (k : Kernel Annotated)
    (off : ∀ j, Trial.chosen l info k j (l.object p.src) = false) :
    phase l info (p::ps) k = phase l info ps k := by
  rw [phase,insert,← compose,miss _ _ _ off]
  rfl

theorem active (p : Range) (ps : List Range) (k : Kernel Annotated)
    (yes : Trial.chosen l info k i (l.object p.src)) :
    phase l info (p::ps) k =
      Rewrite.pair l (Dense.select l p) (phase l info ps k) i := by
  rw [phase,insert,← compose,hit _ _ _ p yes (fun j h => Trial.unique l info k yes h)]
  rfl

theorem finish (ps : List Range) (k : Kernel Annotated)
    (covers : ∀ i o, Trial.chosen l info k i o → ∃ p ∈ ps, o = l.object p.src) :
    phase l info ps k = Rewrite.publish l (Trial.effects info) k (Trial.trial l info) := by
  have same : restrict l ps (Trial.chosen l info k) = Trial.chosen l info k := by
    funext i o
    cases hit : Trial.chosen l info k i o with
    | false => simp [restrict,hit]
    | true =>
      obtain ⟨p,m,eq⟩ := covers i o hit
      exact Bool.and_eq_true_iff.mpr ⟨hit,List.any_eq_true.mpr ⟨p,m,beq_iff_eq.mpr eq⟩⟩
  rw [phase,same,reconstruct]

#print axioms insert
#print axioms start
#print axioms inactive
#print axioms active
#print axioms finish
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (d : Selection) (four : Bool)

theorem args (a : Lane Annotated) (i : Nat) :
    (Sequence.executeLane four (Rewrite.lane l (d i) a)).params =
      (Sequence.executeLane four a).params := by
  simp only [Sequence.executeLane,run,Rewrite.lane,Rewrite.unit,Visibility.apply,
    Visibility.rewrite,lower,signature,Option.map_map]
  rfl

theorem bindings (xs : List (Lane Annotated)) :
    let t := xs.mapIdx fun j => Rewrite.lane l (d j)
    (t.map (Sequence.executeLane four)).map Executable.params =
      (xs.map (Sequence.executeLane four)).map Executable.params := by
  apply List.ext_getElem?
  intro i
  simp [List.getElem?_mapIdx,Function.comp_def,args]

theorem parameters (k : Kernel Annotated) :
    (Sequence.all four (transform l d k)).map Executable.params =
    (Sequence.all four k).map Executable.params := by
  simp only [Sequence.all,transform,Kernel.units,List.map_append]
  rw [bindings,bindings]

theorem fits {xs ys : List Executable} (eq : xs.map Executable.params = ys.map Executable.params)
    (req : Input) : Sequence.fits xs req ↔ Sequence.fits ys req := by
  induction xs generalizing ys req with
  | nil => cases ys <;> simp_all
  | cons x xs ih =>
    cases ys with
    | nil => contradiction
    | cons y ys =>
      obtain ⟨first,rest⟩ := List.cons.inj eq
      simp only [Sequence.fits,first,ih rest]

#print axioms args
#print axioms bindings
#print axioms parameters
#print axioms fits
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info) (ps : List Range)
variable (src : Program Annotated)

def program : Program Annotated :=
  { src with events := fun e => (src.events e).map (phase l info ps) }

theorem no_change : program l info [] src = src := by
  have eq : phase l info [] = id := funext (start l info)
  simp [program,eq]

def Covers := ∀ e k, src.events e = some k →
  ∀ i o, Trial.chosen l info k i o → ∃ p ∈ ps, o = l.object p.src

theorem complete (all : Covers l info ps src) :
    program l info ps src = Trial.publish l info src := by
  unfold program Trial.publish Dense.publish
  congr 1
  funext e
  cases hit : src.events e with
  | none => rfl
  | some k => exact congrArg some (finish l info ps k (all _ _ hit))

def arities (four : Bool) (p : Program Annotated) (request : Request) :=
  (Execution.select (Sequence.roots four p) request).map (List.map Executable.params)

theorem dispatch (request : Request) :
    arities four (program l info ps src) request = arities four src request := by
  have same (k : Kernel Annotated) :
      (Sequence.all four (phase l info ps k)).map Executable.params =
        (Sequence.all four k).map Executable.params :=
    parameters _ _ _ _
  unfold Sequence.all Sequence.executeLane at same
  cases request with
  | observe => rfl
  | update e entry =>
    cases entry with
    | sample | publish => rfl
    | transition | fromInputs =>
      cases hit : src.events e <;> simp only [arities,program,Execution.select,Sequence.roots,
        Program.roots,Roots.map,hit,Option.map_some,Option.map_none,Option.orElse_none,
        List.map_append,List.map_map,Function.comp_def] at *
      all_goals first | rfl | exact congrArg some (same _) | rw [same]

#print axioms no_change
#print axioms complete
#print axioms dispatch
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info)
variable (ps : List Range) (src : Program Annotated)

theorem valid (reqs : List Input) (input : Sequence.valid four src reqs) :
    Sequence.valid four (program l info ps src) reqs := by
  intro req mem xs selected
  have eq := dispatch (four := four) l info ps src req.request
  rw [arities,selected,Option.map_some,arities] at eq
  obtain ⟨ys,orig,params⟩ := Option.map_eq_some_iff.mp eq.symm
  exact (fits params req).mp (input _ mem _ orig)

def Step (four : Bool) (p : Range) (prior : List Range) :=
  ∀ e k, src.events e = some k →
    Sequence.Chain (Dense.visible p) (Dense.visible p) (Dense.visible p)
      (Sequence.all four (phase l info prior k)) (Sequence.all four (phase l info (p::prior) k))

theorem transition {V : Type} (view : Memory → V) (p : Range)
    (observes : ∀ m n, Dense.visible p m n → view m = view n)
    (obs : Dense.inactive (Trial.effects info) p src.observe)
    (step : Step l info src four p ps)
    (m : Memory) (reqs : List Input) (input : Sequence.valid four src reqs) :
    Execution.observe four view ((program l info ps src).roots.map fun a => a.unit.code) m reqs =
      Execution.observe four view ((program l info (p::ps) src).roots.map fun a => a.unit.code) m reqs := by
  refine Sequence.schedules (program l info ps src) (program l info (p::ps) src)
    view (Visibility.observes view observes) (Dense.inactive_steps _ _ obs) ?_
    m reqs (valid l info ps src reqs input)
  intro e
  simp only [program]
  cases h : src.events e with
  | none => trivial
  | some k => exact step e k h

#print axioms valid
#print axioms transition
end Optimizer.Sir.Execution.Parallel.Batch

namespace Optimizer.Sir.Execution.Parallel.Batch
open Optimization
open Publication (Range)
variable {w : Nat → Nat} {l : Rewrite.Layout} {p : Range} {i j o : Nat} {four : Bool}

variable (l : Rewrite.Layout) (info : Trial.Info) (src : Program Annotated)

def Chain (four : Bool) : List Range → Prop
  | [] => True
  | p :: ps => Step l info src four p ps ∧ Chain four ps

/-- Add targets one at a time, each with its own private address.
    Only the original program's argument arities are assumed. -/
theorem compare {V : Type} (view : Memory → V)
    (m : Memory) (reqs : List Input) (input : Sequence.valid four src reqs)
    (ps : List Range)
    (observes : ∀ p ∈ ps, ∀ x y, Dense.visible p x y → view x = view y)
    (obs : ∀ p ∈ ps, Dense.inactive (Trial.effects info) p src.observe)
    (steps : Chain l info src four ps) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m reqs =
      Execution.observe four view ((program l info ps src).roots.map fun a => a.unit.code) m reqs := by
  induction ps with
  | nil => rw [no_change]
  | cons p ps ih =>
    obtain ⟨step,rest⟩ := steps
    exact (ih (fun q mem => observes q (List.mem_cons_of_mem _ mem))
      (fun q mem => obs q (List.mem_cons_of_mem _ mem)) rest).trans
        (transition l info ps src view p (observes p List.mem_cons_self)
          (obs p List.mem_cons_self) step m reqs input)

theorem all_inputs {V : Type} (view : Memory → V)
    (ps : List Range) (cover : Covers l info ps src)
    (observes : ∀ p ∈ ps, ∀ x y, Dense.visible p x y → view x = view y)
    (obs : ∀ p ∈ ps, Dense.inactive (Trial.effects info) p src.observe)
    (steps : Chain l info src four ps)
    (m : Memory) (reqs : List Input) (input : Sequence.valid four src reqs) :
    Execution.observe four view (src.roots.map fun a => a.unit.code) m reqs =
      Execution.observe four view ((Trial.publish l info src).roots.map fun a => a.unit.code) m reqs := by
  rw [← complete l info ps src cover]
  exact compare l info src view m reqs input ps observes obs steps

#print axioms compare
#print axioms all_inputs
end Optimizer.Sir.Execution.Parallel.Batch
