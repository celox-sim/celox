import Std

/- Expression-level proof for pass_xor_chain_folding.rs. All single-bit
   slices read the same source. Bit zero passes unchanged through any
   positive-width Ident cast. Binary XOR computes it independently of
   higher bits. This model assumes those matching facts and an unsigned
   one-bit root. It does not model SSA matching or dead code removal. -/
namespace Optimizer.Parity

inductive Bit where
  | zero | one | x | z
  deriving DecidableEq

def Bit.known : Bit → Bool
  | .zero | .one => true
  | .x | .z => false

def plus : Bit → Bit → Bit
  | .zero, .zero | .one, .one => .zero
  | .zero, .one | .one, .zero => .one
  | _, _ => .x

/-- AND with a known bit clears the bit or normalizes Z to X. -/
def pick (a : Bit) (enabled : Bool) : Bit :=
  if enabled then plus a .zero else .zero

private theorem reassoc (a b c d : Bit) :
    plus (plus a b) (plus c d) = plus (plus a c) (plus b d) := by
  cases a <;> cases b <;> cases c <;> cases d <;> rfl

private theorem combine (a : Bit) (l r : Bool)
    (h : a.known ∨ ¬ (l && r)) :
    pick a (l ^^ r) = plus (pick a l) (pick a r) := by
  cases a <;> cases l <;> cases r <;> first | rfl | simp [Bit.known] at h

abbrev Source := Nat → Bit
abbrev Mask := Nat → Bool
def merge (p q : Mask) : Mask := fun i => p i ^^ q i

/-- Count the set bits of the mask over the source width. -/
def weight (m : Mask) : Nat → Nat
  | 0 => 0
  | n+1 => weight m n + (if m n then 1 else 0)

/-- Unary reduction XOR of the source after the mask AND. -/
def reduce (s : Source) (m : Mask) : Nat → Bit
  | 0 => .zero
  | n+1 => plus (reduce s m n) (pick (s n) (m n))

private theorem weight_le (p q : Mask) (n : Nat) :
    weight (merge p q) n ≤ weight p n + weight q n := by
  induction n with
  | zero => exact Nat.le_refl 0
  | succ n ih =>
    simp only [weight]
    change weight (merge p q) n + (if p n ^^ q n then 1 else 0) ≤ _
    cases hp : p n <;> cases hq : q n <;> simp <;> omega

/-- Equality of weights rules out even a single collision. -/
private theorem split_weight (p q : Mask) (n : Nat)
    (h : weight (merge p q) (n+1) = weight p (n+1) + weight q (n+1)) :
    weight (merge p q) n = weight p n + weight q n ∧ ¬ (p n && q n) := by
  have := weight_le p q n
  simp only [weight] at h
  change weight (merge p q) n + (if p n ^^ q n then 1 else 0) = _ at h
  cases hp : p n <;> cases hq : q n <;> simp [hp, hq] at h ⊢ <;> omega

def known (s : Source) (n : Nat) := ∀ i, i < n → (s i).known = true

private theorem reduce_merge (s : Source) (p q : Mask) (n : Nat)
    (h : known s n ∨ weight (merge p q) n = weight p n + weight q n) :
    reduce s (merge p q) n = plus (reduce s p n) (reduce s q n) := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have tail : known s n ∨ weight (merge p q) n = weight p n + weight q n :=
      h.imp (fun hk i hi => hk i (by omega)) (fun hw => (split_weight p q n hw).1)
    have bit : (s n).known ∨ ¬ (p n && q n) :=
      h.imp (fun hk => hk n (by omega)) (fun hw => (split_weight p q n hw).2)
    simp only [reduce, ih tail]
    rw [reassoc]
    exact congrArg _ (combine (s n) (p n) (q n) bit)

def singleton (i : Nat) : Mask := fun j => j == i

private theorem one_bit (s : Source) (i n : Nat) :
    weight (singleton i) n = (if i < n then 1 else 0) ∧
    reduce s (singleton i) n = (if i < n then plus (s i) .zero else .zero) := by
  induction n with
  | zero => simp [weight, reduce]
  | succ n ih =>
    simp only [weight, reduce, ih.1, ih.2]
    by_cases hi : n = i
    · subst n
      simp [singleton, pick]
      cases s i <;> rfl
    · have lt : i < n + 1 ↔ i < n := by omega
      simp [lt, singleton, hi, pick]
      split <;> cases s i <;> rfl

/-- Each leaf is in bounds by construction. -/
inductive Tree (w : Nat) where
  | slice (i : Fin w)
  | xor (l r : Tree w)

variable {w : Nat}

def eval (s : Source) : Tree w → Bit
  | .slice i => s i
  | .xor l r => plus (eval s l) (eval s r)

def mask : Tree w → Mask
  | .slice i => singleton i
  | .xor l r => merge (mask l) (mask r)

def leaves : Tree w → Nat
  | .slice _ => 1
  | .xor l r => leaves l + leaves r

private theorem bound (t : Tree w) : weight (mask t) w ≤ leaves t := by
  induction t with
  | slice i => simp [mask, leaves, (one_bit (fun _ => .zero) i w).1, i.isLt]
  | xor l r il ir =>
    exact Nat.le_trans (weight_le (mask l) (mask r) w) (Nat.add_le_add il ir)

private theorem normalize (a b : Bit) :
    plus (plus a .zero) (plus b .zero) = plus (plus a b) .zero := by
  cases a <;> cases b <;> rfl

private theorem fold (s : Source) (t : Tree w)
    (guard : known s w ∨ weight (mask t) w = leaves t) :
    reduce s (mask t) w = plus (eval s t) .zero := by
  induction t with
  | slice i => simp [mask, eval, (one_bit s i w).2, i.isLt]
  | xor l r il ir =>
    have le := weight_le (mask l) (mask r) w
    have hl := bound l
    have hr := bound r
    simp only [mask, leaves] at guard ⊢
    rw [reduce_merge s (mask l) (mask r) w (guard.imp_right (by omega)),
        il (guard.imp_right (by omega)), ir (guard.imp_right (by omega))]
    exact normalize _ _

/-- Any binary root, regardless of width, shape, and slice positions.
    On two-state sources repetitions may cancel. Otherwise the exact
    popcount guard from the pass prevents loss of unknown bits. -/
theorem xor_chain_sound (s : Source) (l r : Tree w)
    (guard : known s w ∨ weight (mask (.xor l r)) w = leaves (.xor l r)) :
    reduce s (mask (.xor l r)) w = eval s (.xor l r) := by
  rw [fold s _ guard]
  simp only [eval]
  cases eval s l <;> cases eval s r <;> rfl

/-- Without the guard, Z XOR Z XOR 0 would turn X into zero. -/
example :
    let s : Source := fun i => if i = 0 then .z else .zero
    let t : Tree 2 := .xor (.xor (.slice 0) (.slice 0)) (.slice 1)
    eval s t = .x ∧ reduce s (mask t) 2 = .zero := by decide

#print axioms xor_chain_sound
end Optimizer.Parity
