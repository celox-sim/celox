

/- Model of memory/pass_partial_forward.rs. All endpoints are exclusive.
   An old register can describe many disjoint parts after subsequent writes. -/
namespace Optimizer.Sir.Execution.Partial

structure Piece where
  start : Nat
  stop : Nat
  src : Nat
  low : Nat
  deriving DecidableEq

namespace Piece

def bits (p : Piece) := p.stop - p.start

def make (limit src start bits : Nat) : Option Piece :=
  if bits ≠ 0 ∧ start + bits ≤ limit then some ⟨start, start + bits, src, 0⟩ else none

def contains (p q : Piece) := decide (p.start ≤ q.start ∧ q.stop ≤ p.stop)

def left (p : Piece) (cut : Nat) : Option Piece :=
  if p.start < cut then some { p with stop := min p.stop cut } else none

def right (p : Piece) (cut : Nat) : Option Piece :=
  if p.stop ≤ cut then none
  else some { p with start := max p.start cut, low := p.low + (cut - p.start) }

def whole (p : Piece) (width : Nat) := decide (p.low = 0 ∧ width = p.bits)

def fits (w : Nat → Nat) (p : Piece) := p.start < p.stop ∧ p.low + p.bits ≤ w p.src

theorem made {n src start size : Nat} {p : Piece} (h : make n src start size = some p) :
    p = ⟨start, start + size, src, 0⟩ ∧ 0 < size ∧ p.stop ≤ n := by
  unfold make at h
  split at h
  · cases h
    exact ⟨rfl, by omega, by simp; omega⟩
  · contradiction

theorem kept {w : Nat → Nat} {p q : Piece} {cut : Nat} (h : fits w p)
    (clip : left p cut = some q ∨ right p cut = some q) :
    fits w q ∧ q.src = p.src ∧ p.start ≤ q.start ∧ q.stop ≤ p.stop ∧
    q.low = p.low + (q.start - p.start) := by
  simp only [left, right, fits, bits] at *
  rcases clip with c | c <;> split at c <;> cases c <;>
    simp <;> omega

end Piece
#print axioms Piece.made
#print axioms Piece.kept
end Optimizer.Sir.Execution.Partial
