import SirEquivalence

/- Recover a parity tree from register definitions. Two uses of the
   same definition are two occurrences, even in a shared DAG. A bounded
   scan can decline an expansion without changing the original XOR. -/
namespace Optimizer.Sir.Execution.XorScan
open Parity

inductive Node where
  | slice (src pos : Nat)
  | xor (lhs rhs : Nat)
  | ident (arg : Nat)
  | other

abbrev Definitions := Nat → Node
variable {w : Nat → Nat} {v : ∀ r, Word (w r)} {defs : Definitions}

def low (v : ∀ r, Word (w r)) (r : Nat) := source (v r) 0

/-- Facts at the use of a reaching definition. Only bit zero of a
    cast or a binary instruction is used by a one-bit XOR root. -/
def Reaches (defs : Definitions) (v : ∀ r, Word (w r)) (bit : Nat → Bit) : Prop :=
  ∀ r, match defs r with
  | .slice x i => i < w x ∧ bit r = source (v x) i
  | .xor a b => bit r = plus (bit a) (bit b)
  | .ident x => bit r = bit x
  | .other => True

/-- The first list is a stack. Its head is the last register pushed.
    Positions are also recorded in reverse order. -/
def walk (defs : Definitions) :
    Nat → List Nat → Option Nat → List Nat → Option (Nat × List Nat)
  | _, [], base, acc => base.map fun x => (x,acc)
  | 0, _ :: _, _, _ => none
  | f + 1, r :: pending, base, acc =>
    match defs r with
    | .slice x i =>
      if base.any (· != x) then none
      else walk defs f pending (some x) (i :: acc)
    | .xor a b => walk defs f (b :: a :: pending) base acc
    | .ident x => walk defs f (x :: pending) base acc
    | .other => none

def total (f : Nat → Bit) : List Nat → Bit
  | [] => .zero
  | x :: xs => plus (f x) (total f xs)

theorem zero (s : Nat → Bit) (xs : List Nat) : plus (total s xs) .zero = total s xs := by
  cases xs with
  | nil => rfl
  | cons i xs => simp only [total]; cases s i <;> cases total s xs <;> rfl

private theorem reassoc (a b c : Bit) : plus (plus b a) c = plus a (plus b c) := by
  cases a <;> cases b <;> cases c <;> rfl

private theorem move (a b c : Bit) : plus b (plus a c) = plus (plus a b) c := by
  cases a <;> cases b <;> cases c <;> rfl

theorem traced {bit : Nat → Bit} (valid : Reaches defs v bit) (fuel : Nat) (todo : List Nat) (base : Option Nat)
    (acc : List Nat) {src : Nat} {xs : List Nat} (hit : walk defs fuel todo base acc = some (src,xs)) :
    (base = none ∨ base = some src) ∧
    (∀ i ∈ xs, i ∈ acc ∨ i < w src) ∧
    total (source (v src)) xs = plus (total (source (v src)) acc) (total bit todo) := by
  induction fuel generalizing todo base acc with
  | zero =>
    cases todo with
    | nil =>
      cases base <;> simp [walk] at hit
      rcases hit with ⟨rfl,rfl⟩
      exact ⟨.inr rfl,fun _ m => .inl m,(zero ..).symm⟩
    | cons => contradiction
  | succ n ih =>
    cases todo with
    | nil => exact ih [] base acc (by simpa only [walk] using hit)
    | cons r todo =>
      have step := valid r
      cases defn : defs r with
      | other => simp [walk,defn] at hit
      | ident x =>
        simp only [walk,defn] at hit
        simp only [defn] at step
        obtain ⟨seen,bound,value⟩ := ih _ _ _ hit
        exact ⟨seen,bound,by simpa only [total,step] using value⟩
      | xor a b =>
        simp only [walk,defn] at hit
        simp only [defn] at step
        obtain ⟨seen,bound,value⟩ := ih _ _ _ hit
        refine ⟨seen,bound,?_⟩
        rw [value,total,total,total,step,move (bit a) (bit b)]
      | slice x i =>
        simp only [walk,defn] at hit
        simp only [defn] at step
        split at hit
        · contradiction
        rename_i same
        obtain ⟨seen,bound,value⟩ := ih _ _ _ hit
        have eq := Option.some.inj (seen.resolve_left (by simp))
        subst x
        refine ⟨?_,?_,?_⟩
        · cases base <;> simp_all
        · intro j mem
          rcases bound j mem with early | ok
          · rcases List.mem_cons.mp early with rfl | m
            · exact .inr step.1
            · exact .inl m
          · exact .inr ok
        · rw [value,total,total,step.2,reassoc]

def toggle : List Nat → Mask
  | [] => fun _ => false
  | i :: xs => merge (singleton i) (toggle xs)

private theorem extend (a b : Bit) : plus a (plus b .zero) = plus a b := by
  cases a <;> cases b <;> rfl

theorem tree {n : Nat} (f : Source) (xs : List Nat) (present : xs ≠ [])
    (inside : ∀ i ∈ xs, i < n) :
    ∃ t : Tree n, mask t = toggle xs ∧ leaves t = xs.length ∧
      total f xs = plus (eval f t) .zero := by
  induction xs with
  | nil => contradiction
  | cons i xs ih =>
    let bit : Fin n := ⟨i,inside i List.mem_cons_self⟩
    by_cases empty : xs = []
    · subst xs
      exact ⟨.slice bit, by funext j; simp [mask,toggle,merge,bit],rfl,rfl⟩
    · obtain ⟨t,m,k,e⟩ := ih empty (fun j h => inside _ (List.mem_cons_of_mem _ h))
      refine ⟨.xor (.slice bit) t,?_,?_,?_⟩
      · rw [toggle,mask,m]; rfl
      · simp [leaves,k,Nat.add_comm]
      · rw [total,e,eval,eval,extend]
        change plus (f i) (eval f t) = plus (plus (f i) (eval f t)) .zero
        cases f i <;> cases eval f t <;> rfl

private theorem pair (a b : Bit) : plus .zero (plus b (plus a .zero)) = plus a b := by
  cases a <;> cases b <;> rfl

def plan {w : Nat → Nat} (defs : Definitions) (mayMask : Nat → Bool) (budget lhs rhs : Nat) : Option (Nat × Mask) :=
  match walk defs budget [rhs,lhs] none [] with
  | none => none
  | some (src,positions) =>
    let bits := toggle positions
    if parityRule (mayMask src) positions.length (weight bits (w src)) then some (src,bits)
    else none

def result (v : ∀ r, Word (w r)) (bit : Nat → Bit) (lhs rhs : Nat) : Option (Nat × Mask) → Bit
  | none => plus (bit lhs) (bit rhs)
  | some (src,m) => reduce (source (v src)) m (w src)

/-- A mask fact about a different register is of no use here. Witnesses
    are consulted at the unique slice source that the scan discovers. -/
theorem sound {bit : Nat → Bit} (valid : Reaches defs v bit) (mayMask : Nat → Bool)
    (clear : ∀ r, mayMask r = false → (v r).mask = 0) (budget lhs rhs : Nat) :
    result v bit lhs rhs (plan (w := w) defs mayMask budget lhs rhs) =
      plus (bit lhs) (bit rhs) := by
  unfold plan
  split
  · rfl
  rename_i src xs found
  dsimp
  split
  · rename_i accept
    obtain ⟨_,bound,value⟩ := traced valid _ _ _ _ found
    simp only [List.not_mem_nil, false_or] at bound
    simp only [total,pair] at value
    have len : 3 ≤ xs.length := by
      rw [parity_guard, canFold, decide_eq_true_eq] at accept
      exact accept.1
    cases xs with
    | nil => contradiction
    | cons i xs =>
      let s := source (v src)
      let left : Tree (w src) := .slice ⟨i,bound i List.mem_cons_self⟩
      obtain ⟨right,m,k,e⟩ := tree (n := w src) s xs (by
        intro nil
        subst xs
        contradiction) (fun j h => bound _ (List.mem_cons_of_mem _ h))
      have size : leaves (.xor left right) = (i :: xs).length := by
        simp [leaves,left,k,Nat.add_comm]
      have eq : mask (.xor left right) = toggle (i :: xs) := by rw [mask,toggle,m]; rfl
      rw [result, ← eq,projected_parity (v src) left right (mayMask src) (clear src)
        (by rw [size,eq]; exact accept),← value,total,e,extend]
      rfl
  · rfl

/-- A slice may read any incoming word. The operand graph above
    those words can share nodes and name them in any order. -/
structure Graph (width : Nat → Nat) where
  nodes : Definitions
  rank : Nat → Nat
  well : ∀ r, match nodes r with
    | .slice x i => i < width x
    | .xor a b => rank a < rank r ∧ rank b < rank r
    | .ident a => rank a < rank r
    | .other => True

namespace Graph
variable (g : Graph w)

def evalBit (v : ∀ r, Word (w r)) (r : Nat) : Bit :=
  match _h : g.nodes r with
  | .slice x i => source (v x) i
  | .xor a b => plus (evalBit v a) (evalBit v b)
  | .ident x => evalBit v x
  | .other => low v r
termination_by g.rank r
decreasing_by
  all_goals have good := g.well r; simp only [_h] at good; omega

theorem replays (v : ∀ r, Word (w r)) : Reaches g.nodes v (g.evalBit v) := by
  intro r
  have step := g.well r
  rw [evalBit]
  cases e : g.nodes r <;> simp [e] at step ⊢
  exact step

/-- Any budget suffices for soundness, including one too small to
    expand all shared paths. The caller may pass X or Z in any bit. -/
theorem all_inputs (v : ∀ r, Word (w r)) (budget lhs rhs : Nat) :
    result v (g.evalBit v) lhs rhs
      (plan (w := w) g.nodes (fun _ => true) budget lhs rhs) =
      plus (g.evalBit v lhs) (g.evalBit v rhs) :=
  sound (g.replays v) (fun _ => true) (by simp) budget lhs rhs

theorem with_facts (v : ∀ r, Word (w r)) (mayMask : Nat → Bool)
    (h : ∀ r, mayMask r = false → (v r).mask = 0) (budget lhs rhs : Nat) :
    result v (g.evalBit v) lhs rhs
      (plan (w := w) g.nodes mayMask budget lhs rhs) =
      plus (g.evalBit v lhs) (g.evalBit v rhs) :=
  sound (g.replays v) mayMask h budget lhs rhs

end Graph

#print axioms Graph.replays
#print axioms Graph.all_inputs
#print axioms Graph.with_facts

#print axioms traced
#print axioms tree
#print axioms sound
namespace Examples

private def exampleDefs : Definitions
  | 2 => .slice 0 0
  | 3 => .slice 0 1
  | 4 => .ident 2
  | 5 => .xor 2 4
  | 6 => .slice 1 0
  | 7 => .slice 0 2
  | 8 => .xor 2 3
  | _ => .other

private def changed (mayMask : Bool) (fuel x y : Nat) :=
  (plan (w := fun _ => 3) exampleDefs (fun _ => mayMask) fuel x y).isSome

/-- The duplicated slice has two paths. One passes through Ident. -/
theorem repeated : changed true 8 5 3 = false ∧ changed false 8 5 3 = true := by decide

theorem mixed_sources : changed false 8 5 6 = false := by decide

theorem budget : changed true 3 8 7 = false ∧ changed true 4 8 7 = true := by decide

#print axioms repeated
#print axioms mixed_sources
#print axioms budget
end Examples
end Optimizer.Sir.Execution.XorScan
