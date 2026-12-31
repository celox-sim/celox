import SvOperators
import SvSpec

/- IEEE 1800-2023 §§11.4.7 Logical operators and 11.4.8 Bitwise operators.
   Logical operators take the truth of each whole operand. Bitwise operators
   below apply after elaboration and extension to a common width. -/
namespace Optimizer.SV

def bitOr : Logic → Logic → Logic
  | .one, _ | _, .one => .one
  | .zero, .zero => .zero
  | _, _ => .x

def Truth.asLogic : Truth → Logic
  | .yes => .one
  | .no => .zero
  | .ambiguous => .x

def logicalOr {u v : Nat} (x : Vec u) (y : Vec v) :=
  bitOr (truth x).asLogic (truth y).asLogic

def logicalAnd {u v : Nat} (x : Vec u) (y : Vec v) :=
  bitAnd (truth x).asLogic (truth y).asLogic

theorem or_self (b : Logic) : bitOr b b = b ↔ b ≠ .z := by cases b <;> decide
theorem and_self_value (b : Logic) : bitAnd b b = b ↔ b ≠ .z := by cases b <;> decide

#print axioms or_self
#print axioms and_self_value
end Optimizer.SV

namespace Optimizer.SV
open Sir
variable {w u v : Nat}

/-- The two planes computed by the interpreter, including its final
    normalization of unknown bits. -/
def orWord (x y : Word w) : Word w :=
  let ones := fun b : Word w => b.payload ^^^ (b.payload &&& b.mask)
  let yes := ones x ||| ones y
  let either := x.mask ||| y.mask
  let m := either ^^^ (either &&& yes)
  ⟨yes ||| m, m⟩

def andWord (x y : Word w) : Word w :=
  let maybe := (x.payload ||| x.mask) &&& (y.payload ||| y.mask)
  let m := (x.mask ||| y.mask) &&& maybe
  ⟨maybe ||| m, m⟩

theorem or_word (x y : Word w) :
    decode (orWord x y) = fun i => bitOr (decode x i) (decode y i) := by
  funext i
  simp only [orWord, decode, BitVec.getLsbD_or, BitVec.getLsbD_xor, BitVec.getLsbD_and]
  cases x.payload.getLsbD i <;> cases y.payload.getLsbD i <;>
    cases x.mask.getLsbD i <;> cases y.mask.getLsbD i <;> rfl

theorem and_word (x y : Word w) :
    decode (andWord x y) = fun i => bitAnd (decode x i) (decode y i) := by
  funext i
  simp only [andWord, decode, BitVec.getLsbD_or, BitVec.getLsbD_and]
  cases x.payload.getLsbD i <;> cases y.payload.getLsbD i <;>
    cases x.mask.getLsbD i <;> cases y.mask.getLsbD i <;> rfl

def logical (isOr : Bool) (x : Word u) (y : Word v) : Word 1 :=
  if isOr then
    if x.payload &&& ~~~x.mask ≠ 0 ∨ y.payload &&& ~~~y.mask ≠ 0 then ⟨1,0⟩
    else if x.mask ≠ 0 ∨ y.mask ≠ 0 then ⟨1,1⟩ else ⟨0,0⟩
  else
    if (x.payload = 0 ∧ x.mask = 0) ∨ (y.payload = 0 ∧ y.mask = 0) then ⟨0,0⟩
    else if x.payload &&& ~~~x.mask ≠ 0 ∧ y.payload &&& ~~~y.mask ≠ 0 then ⟨1,0⟩ else ⟨1,1⟩

theorem logical_word (isOr : Bool) (x : Word u) (y : Word v) :
    decode (logical isOr x y) =
    fun _ => if isOr then logicalOr (decode x) (decode y) else logicalAnd (decode x) (decode y) := by
  funext i
  have only : i = 0 := Subsingleton.elim _ _
  subst i
  simp only [logicalOr, logicalAnd, truth_sound, logical]
  have hx : x.mask = 0 → x.payload &&& ~~~x.mask = x.payload := by intro eq; simp [eq]
  have hy : y.mask = 0 → y.payload &&& ~~~y.mask = y.payload := by intro eq; simp [eq]
  cases isOr <;> simp only [Bool.false_eq_true, ↓reduceIte]
  all_goals repeat' first | rfl | split | grind only

#print axioms or_word
#print axioms and_word
#print axioms logical_word
end Optimizer.SV

namespace Optimizer.SV.TruthBounds
open Sir
variable {w u v : Nat}

/-- Nonzero tests performed by the backends. The raw payload can be
    either 0 or 1 for a word that is ambiguous under §11.4.7. -/
structure Flags where
  possible : Bool
  definite : Bool
  raw : Bool
  deriving DecidableEq

def flags (x : Word w) : Flags :=
  ⟨x.payload ||| x.mask != 0, x.payload &&& ~~~x.mask != 0, x.payload != 0⟩

def represent : Truth → Bool → Flags
  | .no, _ => ⟨false, false, false⟩
  | .yes, _ => ⟨true, true, true⟩
  | .ambiguous, b => ⟨true, false, b⟩

theorem flags_sound (x : Word w) :
    flags x = represent (truth (decode x)) (x.payload != 0) := by
  have hp : x.payload = 0 → x.payload &&& ~~~x.mask = 0 := by intro h; simp [h]
  simp only [truth_sound, flags, ne_eq]
  split
  · rename_i h
    have h' : x.payload ≠ 0 := mt hp h
    simp [represent, bne_iff_ne, BitVec.or_eq_zero_iff] <;> grind only
  · rename_i h
    split
    · rename_i m
      simp [represent, m, show x.payload = 0 by simpa [m] using h]
    · rename_i m
      simp [represent, bne_iff_ne, BitVec.or_eq_zero_iff] <;> grind only

def combine (isOr : Bool) (l r : Bool) := if isOr then l || r else l && r

def mask (isOr : Bool) (l r : Flags) :=
  combine isOr l.possible r.possible ^^ combine isOr l.definite r.definite

def wasmMask (isOr : Bool) (l r : Flags) :=
  combine (!isOr) (!l.possible) (!r.possible) ^^
  combine (!isOr) (!l.definite) (!r.definite)

theorem wasm_mask (isOr : Bool) (l r : Flags) : wasmMask isOr l r = mask isOr l r := by
  unfold wasmMask mask
  cases isOr <;> cases l.possible <;> cases l.definite <;> cases r.possible <;>
    cases r.definite <;> rfl

def result (isOr : Bool) (l r : Flags) : Word 1 :=
  let m := mask isOr l r
  ⟨BitVec.ofBool (combine isOr l.raw r.raw || m), BitVec.ofBool m⟩

private theorem truth_table (isOr : Bool) (x y : Truth) (rx ry : Bool) (i : Fin 1) :
    decode (result isOr (represent x rx) (represent y ry)) i =
    if isOr then bitOr x.asLogic y.asLogic else bitAnd x.asLogic y.asLogic := by
  have hi : i = 0 := Subsingleton.elim _ _
  subst i
  cases isOr <;> cases x <;> cases y <;> cases rx <;> cases ry <;> rfl

theorem scalar (isOr : Bool) (x : Word u) (y : Word v) :
    result isOr (flags x) (flags y) = logical isOr x y := by
  rw [← encode_decode (result ..), ← encode_decode (logical ..), logical_word,
    flags_sound, flags_sound]
  exact congrArg encode (funext fun i => truth_table isOr _ _ _ _ i)

#print axioms flags_sound
#print axioms wasm_mask
#print axioms scalar
end Optimizer.SV.TruthBounds

namespace Optimizer.SV.TruthBounds
open Sir
variable {w u v : Nat}

private theorem append_zero (x : BitVec u) (y : BitVec v) :
    x ++ y = 0 ↔ x = 0 ∧ y = 0 := by
  constructor
  · intro h
    constructor
    · apply BitVec.eq_of_getLsbD_eq
      intro i hi
      have := congrArg (fun z => z.getLsbD (v+i)) h
      simpa [BitVec.getLsbD_append] using this
    · apply BitVec.eq_of_getLsbD_eq
      intro i hi
      have := congrArg (fun z => z.getLsbD i) h
      simpa [BitVec.getLsbD_append, hi] using this
  · rintro ⟨rfl, rfl⟩
    simp

/-- A little-endian array of chunks. This includes zero padding in the
    top chunk when the source width is not a multiple of the chunk size. -/
def pack : (xs : List (Word w)) → Word (w * xs.length)
  | [] => ⟨0,0⟩
  | x :: xs =>
    let hi := pack xs
    ⟨hi.payload ++ x.payload, hi.mask ++ x.mask⟩

inductive Test where
  | possible | definite | raw

def plane (t : Test) (x : Word w) : BitVec w := match t with
  | .possible => x.payload ||| x.mask
  | .definite => x.payload &&& ~~~x.mask
  | .raw => x.payload

private theorem plane_cons (t : Test) (x : Word w) (xs : List (Word w)) :
    plane t (pack (x::xs)) = plane t (pack xs) ++ plane t x := by
  cases t
  · exact BitVec.or_append
  · exact Eq.trans (congrArg (fun z => ((pack xs).payload ++ x.payload) &&& z)
      (BitVec.not_append (x := (pack xs).mask) (y := x.mask))) BitVec.and_append
  · rfl

private theorem step (start x : BitVec w) (y : BitVec v) :
    ((start ||| x != 0) || (y != 0)) = ((start != 0) || (y ++ x != 0)) := by
  apply Bool.eq_iff_iff.mpr
  have or_zero : start ||| x = 0 ↔ start = 0 ∧ x = 0 := BitVec.or_eq_zero_iff
  simp only [bne_iff_ne, Bool.or_eq_true, ne_eq, append_zero, or_zero]
  grind only

private theorem reduce_nonzero (t : Test) (xs : List (Word w)) (start : BitVec w) :
    (xs.foldl (fun a x => a ||| plane t x) start != 0) =
      ((start != 0) || (plane t (pack xs) != 0)) := by
  induction xs generalizing start with
  | nil => cases t <;> simp [pack, plane]
  | cons x xs ih =>
    rw [List.foldl_cons, ih, plane_cons]
    exact step start (plane t x) (plane t (pack xs))

def reduce (xs : List (Word w)) : Flags :=
  let test := fun t => xs.foldl (fun a x => a ||| plane t x) 0 != 0
  ⟨test .possible, test .definite, test .raw⟩

theorem reduce_eq (xs : List (Word w)) :
    reduce xs = flags (pack xs) := by
  simp only [reduce, reduce_nonzero]
  simp [flags, plane]

theorem wide (isOr : Bool) (xs : List (Word u)) (ys : List (Word v)) :
    result isOr (reduce xs) (reduce ys) = logical isOr (pack xs) (pack ys) := by
  rw [reduce_eq, reduce_eq, scalar]

#print axioms reduce_eq
#print axioms wide
end Optimizer.SV.TruthBounds
