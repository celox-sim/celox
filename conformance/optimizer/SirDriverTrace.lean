import SirEventSites
import SvIntegralProgram

namespace Optimizer.Sir.Execution.DriverTrace
open SV.NBA SV.NBA.Driver
variable {n w : Nat}

variable (p : Optimization.Program (Fin n)) (visible : List Nat)

def roots : Roots FiniteUnit := (context n visible).roots.map p.units

theorem transition {a : Nat} {e : Entry} {g : List FiniteUnit}
    (found : (roots p visible).updates a e = some g) :
    ∃ h : a < n, e = .transition ∧ g = [p.units ⟨a,h⟩] := by
  cases e <;> try contradiction
  simp only [roots,context,Roots.map] at found
  split at found
  · rename_i lt
    exact ⟨lt,rfl,(Option.some.inj found).symm⟩
  · contradiction

def source : Slots.Source where
  event :=
    { roots := roots p visible
      keys := List.range n
      coverage := by
        intro a e g hit
        obtain ⟨lt,_⟩ := transition p visible hit
        exact List.mem_range.mpr lt
      valid := by
        refine ⟨?_,?_⟩
        · intro u m; contradiction
        intro a e g hit u mem
        obtain ⟨lt,_,rfl⟩ := transition p visible hit
        obtain rfl := List.mem_singleton.mp mem
        exact p.valid _ }
  processes := []
  functions := []
  processOk _ m := nomatch m
  functionOk _ m := nomatch m

variable (l : Sparse.Layout)

theorem scheduled : Sparse.EventOk l (source p visible).event.roots := by
  intro a e g hit _ many
  obtain ⟨_,_,rfl⟩ := transition p visible hit
  simp at many

theorem canonical : Sparse.canonical l (roots p visible) = roots p visible := by
  refine congrArg (Roots.mk []) ?_
  funext a e
  change (Sparse.canonical l (roots p visible)).updates a e = (roots p visible).updates a e
  rw [Sparse.order]
  cases h : (roots p visible).updates a e with
  | none => simp
  | some g =>
    obtain ⟨_,_,rfl⟩ := transition p visible h
    split <;> rfl

def interface : Slots.Interface ((source p visible).prepare l) where
  exposed := visible
  comb _ := false

theorem original :
    ((roots p visible).map FiniteUnit.code) = (context n visible).program p.units := by
  simp only [roots,Roots.map,Optimization.Context.program,List.map_map,Option.map_map,
    Function.comp_def]
#print axioms transition
#print axioms scheduled
#print axioms canonical
#print axioms original
end Optimizer.Sir.Execution.DriverTrace

namespace Optimizer.Sir.Execution.DriverTrace
open SV.NBA SV.NBA.Driver
variable {n w : Nat}

variable (p : Optimization.Program (Fin n)) (visible : List Nat) (l : Sparse.Layout)
variable [DecidableEq ExecutionUnit]

abbrev Options := EventGraph.Settings ((source p visible).prepare l) true

def run (config : Options p visible l) :=
  let s := (source p visible).prepare l
  let i := interface p visible l
  let optimized := EventGraph.optimize s i config
  (s.context i).program optimized.units

theorem correct {V : Type} (config : Options p visible l) (out : List (Nat → Cell) → V) :
    Equivalent true ((context n visible).view out) ((context n visible).program p.units)
      (run p visible l config) := by
  intro m requests
  have h := EventGraph.all_inputs (source p visible) l (scheduled p visible l)
    (interface p visible l) config out m requests
  dsimp only at h
  rw [Sparse.all_requests (scheduled p visible l)] at h
  change observe true ((context n visible).view out)
      ((Sparse.canonical l (roots p visible)).map FiniteUnit.code) m requests =
    observe true ((context n visible).view out) (run p visible l config) m requests at h
  rw [canonical,original] at h
  exact h

/-- A finite design of closed batches, including arbitrary input drives
    and repeated invocations of the same address. -/
theorem batches (c : Circuit w n) (config : Options (Driver.source c) visible l)
    (s : SV.NBA.State w) (xs : List (Activation w n)) :
    let result := history c visible s xs
    observe true ((context n visible).view (readout w))
        (run (Driver.source c) visible l config) (memory s) (xs.map Activation.input) =
      resultOf result.1 result.2 := by
  dsimp only
  rw [← correct]
  exact Driver.all_inputs c visible [] s xs
#print axioms correct
#print axioms batches
end Optimizer.Sir.Execution.DriverTrace

namespace Optimizer.Sir.Execution.DriverTrace
open SV.NBA SV.NBA.Driver
variable {n w : Nat}

open SV.NBA.Integral
variable [DecidableEq ExecutionUnit]

/-- The source evaluator samples every RHS before publishing, and
    fold order decides repeated writes. Compare its entire observation
    history to the SIR program after typed simplification and dispatch. -/
theorem source_to_runner (bs : Bodies w n) (visible : List Nat) (pre : Preparation)
    (l : Sparse.Layout) (config : Options (prepare bs pre) visible l)
    (s : SV.NBA.State w) (xs : List (Activation w n)) :
    let result := simulate bs visible s xs
    observe true ((context n visible).view (readout w)) (run (prepare bs pre) visible l config)
        (memory s) (xs.map Activation.input) =
      resultOf result.1 result.2 := by
  dsimp only
  rw [← correct]
  exact Integral.source_to_builder bs visible pre [] s xs

theorem same_history (bs : Bodies w n) (visible : List Nat) (p q : Preparation)
    (l : Sparse.Layout) (left : Options (prepare bs p) visible l)
    (right : Options (prepare bs q) visible l)
    (s : SV.NBA.State w) (xs : List (Activation w n)) :
    let sample := (context n visible).view (readout w)
    observe true sample (run (prepare bs p) visible l left) (memory s) (xs.map Activation.input) =
      observe true sample (run (prepare bs q) visible l right) (memory s) (xs.map Activation.input) :=
  (source_to_runner bs visible p l left s xs).trans (source_to_runner bs visible q l right s xs).symm
#print axioms source_to_runner
#print axioms same_history
end Optimizer.Sir.Execution.DriverTrace
