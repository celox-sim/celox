import Program

/- A block-level model of the two-state shift-and-mask rule. The original
   load produces a private snapshot. Intermediate operations and the use
   form a single-entry region. Only the result escapes the expression.
   Locations and widths are mathematical naturals. -/
namespace Optimizer.Extract

structure Shape where
  base : Nat
  n : Nat      -- bits in the source load
  k : Nat      -- logical right shift
  t : Nat      -- width after the shift
  w : Nat      -- low ones in the AND
  r : Nat      -- result width

def original (a : Shape) (mem : Nat → Bool) (extension : Bool) (j : Fin a.r) : Bool :=
  let source := if j.val + a.k < a.n then mem (a.base + (j.val + a.k)) else false
  let shifted := if j.val < a.t then source else extension
  if j.val < a.w then shifted else false

def field (a : Shape) (mem : Nat → Bool) (j : Fin a.r) : Bool :=
  if j.val < min a.w a.r then mem (a.base + a.k + j.val) else false

theorem field_eq (a : Shape) (mem : Nat → Bool) (extension : Bool)
    (inBounds : a.k + a.w ≤ a.n) (kept : min a.w a.r ≤ a.t) :
    field a mem = original a mem extension := by
  funext j
  have := j.isLt
  unfold field original
  by_cases h : j.val < a.w
  · have pos : a.base + a.k + j.val = a.base + (j.val + a.k) := by omega
    simp [h, pos, show j.val < min a.w a.r by omega, show j.val < a.t by omega,
          show j.val + a.k < a.n by omega]
  · simp [h, show ¬j.val < min a.w a.r by omega]

/-- A sound write summary, like state_writes, may overestimate its footprint.
    Unknown effects mark every object as possibly written. -/
structure Action (State Addr Event : Type) (read : State → Addr → Nat → Bool) where
  exec : State → List Event × State
  writes : Addr → Bool
  frame : ∀ s addr, writes addr = false → read (exec s).2 addr = read s addr

variable {State Addr Event PC : Type} {read : State → Addr → Nat → Bool}
abbrev Body (read : State → Addr → Nat → Bool) (Event : Type) :=
  List (Action State Addr Event read)

def perform : Body read Event → State → List Event × State
  | [], s => ([], s)
  | i :: is, s =>
    let (e, t) := i.exec s
    let (es, u) := perform is t
    (e ++ es, u)

theorem stable (body : Body read Event) (addr : Addr)
    (safe : body.any (fun i => i.writes addr) = false) (s : State) :
    read (perform body s).2 addr = read s addr := by
  induction body generalizing s with
  | nil => rfl
  | cons i is ih =>
    simp only [List.any_cons, Bool.or_eq_false_iff] at safe
    exact (ih safe.2 (i.exec s).2).trans (i.frame s addr safe.1)

inductive Region (read : State → Addr → Nat → Bool) (Event : Type) where
  | shiftAnd (a : Shape) (addr : Addr) (body : Body read Event)
      (extend : State → Bool) (write : (Fin a.r → Bool) → State → State)
  | loadField (a : Shape) (addr : Addr) (body : Body read Event)
      (write : (Fin a.r → Bool) → State → State)
  | other (exec : State → List Event × State)

def canExtract (a : Shape) (written : Bool) : Bool :=
  decide (a.k + a.w ≤ a.n ∧ min a.w a.r ≤ a.t ∧ written = false)

def rewrite : Region read Event → Region read Event
  | .shiftAnd a addr body extend write =>
    if canExtract a (body.any (fun i => i.writes addr))
    then .loadField a addr body write
    else .shiftAnd a addr body extend write
  | op => op

def step : Region read Event → State → List Event × State
  | .shiftAnd a addr body extend write, s =>
    let (es, t) := perform body s
    (es, write (original a (read s addr) (extend s)) t)
  | .loadField a addr body write, s =>
    let (es, t) := perform body s
    (es, write (field a (read t addr)) t)
  | .other exec, s => exec s

theorem rewrite_step (op : Region read Event) (s : State) :
    step (rewrite op) s = step op s := by
  cases op with
  | shiftAnd a addr body extend write =>
    simp only [rewrite, canExtract, decide_eq_true_eq]
    split
    · next h =>
        simp only [step, stable body addr h.2.2, field_eq a _ (extend s) h.1 h.2.1]
    · rfl
  | _ => rfl

theorem extract_sound (fetch : State → PC) (p : Program PC (Region read Event)) :
    run step fetch (p.map rewrite) = run step fetch p :=
  program_sound step fetch rewrite rewrite_step p

/-- The original width counterexample. Bit 4 should have been discarded. -/
example : let a : Shape := ⟨0, 64, 3, 4, 8, 16⟩
          let mem := fun i => (0x780 : BitVec 64).getLsbD i
          field a mem ⟨4, by decide⟩ ≠ original a mem false ⟨4, by decide⟩ := by decide

#print axioms extract_sound
end Optimizer.Extract
