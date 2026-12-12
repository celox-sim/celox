import Std

/- A program counter can include a block label and an instruction index.
   State includes the counter, external inputs and any scheduler state.
   An event may be a list of effects or an exit status. A stopped state
   can repeat a silent self-transition. -/
namespace Optimizer

variable {PC Op State Event : Type}

def Program (PC Op : Type) := PC → Op

def Program.map (p : Program PC Op) (f : Op → Op) : Program PC Op :=
  fun pc => f (p pc)

def run (step : Op → State → Event × State) (fetch : State → PC)
    (p : Program PC Op) : Nat → State → List Event × State
  | 0, s => ([], s)
  | n+1, s =>
    let (e, t) := step (p (fetch s)) s
    let (es, u) := run step fetch p n t
    (e :: es, u)

/-- Any selection of sites can be rewritten, including none. The induction
    covers every execution prefix, including repeated visits to a site. -/
theorem sites_sound (step : Op → State → Event × State) (fetch : State → PC)
    (rewrite : Op → Op) (local_eq : ∀ i s, step (rewrite i) s = step i s)
    (p : Program PC Op) (selected : PC → Bool) :
    run step fetch (fun pc => if selected pc then rewrite (p pc) else p pc) =
      run step fetch p := by
  funext n s
  induction n generalizing s with
  | zero => rfl
  | succ n ih =>
    simp only [run]
    cases selected (fetch s) <;> simp [local_eq, ih]

theorem program_sound (step : Op → State → Event × State) (fetch : State → PC)
    (rewrite : Op → Op) (local_eq : ∀ i s, step (rewrite i) s = step i s)
    (p : Program PC Op) :
    run step fetch (p.map rewrite) = run step fetch p :=
  sites_sound step fetch rewrite local_eq p (fun _ => true)

#print axioms program_sound
end Optimizer
