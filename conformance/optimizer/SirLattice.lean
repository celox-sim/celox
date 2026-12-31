import SirExecution

/- SCCP has one implicit bottom and a distinct element for every pair
   of payload and mask vectors. A join must preserve *both* planes. -/
namespace Optimizer.Sir.Execution.Sccp

inductive Fact (α : Type) where
  | unknown
  | constant (v : α)
  | over
  deriving DecidableEq

namespace Fact
variable {α : Type}

def holds (x : α) : Fact α → Prop
  | .unknown => False
  | .constant y => x = y
  | .over => True

def join [DecidableEq α] : Fact α → Fact α → Fact α
  | cur, .unknown => cur
  | .unknown, next => next
  | .constant a, .constant b => if a = b then .constant a else .over
  | _, _ => .over

def room : Fact α → Nat
  | .unknown => 2
  | .constant _ => 1
  | .over => 0

def Le (a b : Fact α) := a = b ∨ a = .unknown ∨ b = .over

variable {a b d : Fact α} {x : α}

theorem Le.refl (a : Fact α) : Le a a := Or.inl rfl

theorem Le.trans (h : Le a b) (g : Le b d) : Le a d := by
  rcases h with rfl | rfl | rfl
  · exact g
  · exact Or.inr (Or.inl rfl)
  · rcases g with rfl | bad | rfl
    · exact Or.inr (Or.inr rfl)
    · contradiction
    · exact Or.inr (Or.inr rfl)

theorem Le.keeps (h : Le a b) (value : holds x a) : holds x b := by
  rcases h with rfl | rfl | rfl
  · exact value
  · contradiction
  · trivial

theorem Le.decreases (h : Le a b) : b.room ≤ a.room ∧ (a ≠ b → b.room < a.room) := by
  cases a <;> cases b <;> simp_all [Le, room]

theorem upper [DecidableEq α] (a b : Fact α) :
    Le a (join a b) ∧ Le b (join a b) := by
  cases a <;> cases b <;> simp [join, Le] <;> split <;> simp_all

end Fact

abbrev Table (w : Nat → Nat) := (r : Nat) → Fact (Word (w r))

def effective (four : Bool) {n : Nat} (x : Word n) : Word n :=
  if four then x else ⟨x.payload, 0⟩

def truth {n : Nat} : Fact (Word n) → Option Bool
  | .constant x => if x.mask = 0 then some (decide (x.payload ≠ 0)) else none
  | _ => none

#print axioms Fact.Le.keeps
#print axioms Fact.Le.decreases
#print axioms Fact.upper
end Optimizer.Sir.Execution.Sccp
