import SvSpec

/- IEEE 1800-2023 §§4.4.2.2, 4.4.2.4, 4.5, 4.6, 4.9.4 and 10.4.2.
   One batch of delay-free nonblocking assignments to static, whole variables
   of a common width. Statements are given in execution order. The RHSs are
   pure and no other event changes the sampled state during this batch. -/
namespace Optimizer.SV.NBA

abbrev State (w : Nat) := Nat → Vec w

inductive RHS where
  | read (src : Nat)
  | select (cond yes no : Nat)

structure Assignment where
  dst : Nat
  rhs : RHS

variable {w : Nat}

def evaluate (s : State w) : RHS → Vec w
  | .read src => s src
  | .select cond yes no => conditional (s cond) (s yes) (s no)

abbrev Update (w : Nat) := Nat × Vec w

/-- Capture each target and its value at evaluation time. -/
def sample (s : State w) (xs : List Assignment) : List (Update w) :=
  xs.map fun a => (a.dst, evaluate s a.rhs)

def put (s : State w) (dst : Nat) (value : Vec w) : State w :=
  fun a => if a = dst then value else s a

/-- The NBA queue drains in execution order, including repeated targets. -/
def publish : List (Update w) → State w → State w
  | [], s => s
  | (dst, value) :: rest, s => publish rest (put s dst value)

def slot (s : State w) (xs : List Assignment) := publish (sample s xs) s

theorem swap (s : State w) (a b : Nat) (different : a ≠ b) :
    let t := slot s [⟨a, .read b⟩, ⟨b, .read a⟩]
    t a = s b ∧ t b = s a := by
  simp [slot, sample, publish, put, evaluate, different]

theorem last_write (s : State w) (xs : List Assignment) (a : Assignment) :
    slot s (xs ++ [a]) a.dst = evaluate s a.rhs := by
  suffices ∀ q (t : State w), publish (q ++ [(a.dst, evaluate s a.rhs)]) t a.dst = evaluate s a.rhs by
    simpa [slot, sample] using this (sample s xs) s
  intro q
  induction q with
  | nil => simp [publish, put]
  | cons e q ih => intro t; exact ih (put t e.1 e.2)

#print axioms swap
#print axioms last_write
end Optimizer.SV.NBA
