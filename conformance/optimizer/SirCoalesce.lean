import SirSchedule
import SirVisibility

/- A static Store observes only the low bits of its source. Concat, in
   contrast, consumes all bits of each register, in MSB-first order. -/
namespace Optimizer.Sir.Execution.Coalesce

variable {w : Nat → Nat}

structure Lane (w : Nat → Nat) where
  src : Nat
  bits : Nat
  fits : bits ≤ w src
  active : Projected.coalescible bits true true

def low (n : Nat) (x : Value) : Value :=
  ⟨n, x.word.payload.setWidth n, x.word.mask.setWidth n⟩

def cat (hi lo : Value) : Value :=
  ⟨hi.width + lo.width, hi.word.payload ++ lo.word.payload, hi.word.mask ++ lo.word.mask⟩

def concat (args : List Value) : Value := args.foldl cat ⟨0, 0, 0⟩

def narrow (xs : List (Lane w)) (args : List Value) : List Value :=
  List.zipWith Projected.concatSource (xs.map Lane.bits) args

theorem narrow_eq (xs : List (Lane w)) (args : List Value) :
    narrow xs args = List.zipWith low (xs.map Lane.bits) args := by
  have eq : Projected.concatSource = low := funext fun n => funext fun v =>
    Projected.concat_source n v
  rw [narrow, eq]

def inputs (xs : List (Lane w)) (s : Frame w) : List Value :=
  narrow xs (operands s (xs.map Lane.src))

/-- Lanes are sorted by increasing bit offset. -/
def merged (xs : List (Lane w)) (s : Frame w) :=
  concat (inputs (Projected.concatOrder xs) s)

def total (xs : List (Lane w)) := (xs.map Lane.bits).sum

theorem low_bit {x : Value} {i n : Nat} (h : i < n) :
    unpack (low n x).word i = unpack x.word i := by
  simp [low, unpack, h]

theorem cat_bit (hi lo : Value) (i : Nat) :
    unpack (cat hi lo).word i =
      if i < lo.width then unpack lo.word i else unpack hi.word (i - lo.width) := by
  simp only [unpack, cat, BitVec.getLsbD_append]
  split <;> rfl

theorem merged_cons (x : Lane w) (xs : List (Lane w)) (s : Frame w) :
    merged (x :: xs) s =
      cat (merged xs s) (low x.bits ⟨w x.src, s.regs x.src⟩) := by
  simp only [merged, inputs, Projected.concatOrder, narrow_eq, operands, List.map_map, List.zipWith_map, List.zipWith_self]
  simp [concat]

theorem width (xs : List (Lane w)) (s : Frame w) :
    (merged xs s).width = total xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    rw [merged_cons]
    simp [cat, low, total, show (merged xs s).width = (xs.map Lane.bits).sum from ih,
      Nat.add_comm]

theorem join (m : Memory) (a k n : Nat) (hi lo : Value) :
    store m a k (hi.width + n) (unpack (cat hi (low n lo)).word) =
    store (store m a k n (unpack lo.word)) a (k+n) hi.width (unpack hi.word) := by
  funext b i
  simp only [store, cat_bit, show (low n lo).width = n from rfl]
  by_cases ha : b = a
  · subst b
    by_cases h : i - k < n
    · rw [if_pos h, low_bit h]
      repeat' first | rfl | omega | split
    · rw [if_neg h, Nat.sub_sub]
      repeat' first | rfl | omega | split
  · simp [ha]

def stores (a : Nat) : Nat → List (Lane w) → Code w
  | _, [] => []
  | k, x :: xs => .store a k x.bits x.src x.fits :: stores a (k + x.bits) xs

theorem store_run (four : Bool) (sg : Nat → Bool) (a k : Nat) (xs : List (Lane w)) (s : Frame w) :
    body four sg (stores a k xs) s =
      ([], {s with world := store s.world a k (total xs) (unpack (merged xs s).word)}, none) := by
  induction xs generalizing k s with
  | nil =>
    simp only [stores, body]
    have empty : store s.world a k (total ([] : List (Lane w)))
        (unpack (merged [] s).word) = s.world := by
      funext b i
      simp [store, total]
      omega
    rw [empty]
  | cons x xs ih =>
    rw [stores, body, execute, merged_cons, show total (x::xs) = (merged xs s).width + x.bits by
      rw [width]; simp [total, Nat.add_comm]]
    rw [join]
    rw (occs := .pos [1]) [width]
    simp only [ih, List.nil_append]
    rfl

#print axioms narrow_eq
#print axioms low_bit
#print axioms cat_bit
#print axioms merged_cons
#print axioms width
#print axioms join
#print axioms store_run
end Optimizer.Sir.Execution.Coalesce

/- Expansion into actual instructions with fresh temporaries. At each
   allocation the live set grows. Reusing an existing full-width source
   requires no new name, even if several lanes share the same source. -/
namespace Optimizer.Sir.Execution.Coalesce

variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}

def slice (dst src : Nat) : Instruction w :=
  .pureOp dst [src] fun _ _ vs =>
    match vs with
    | [v] => (low (w dst) v).word
    | _ => ⟨0, 0⟩

def packReg (dst : Nat) (args : List Nat) : Instruction w :=
  .pureOp dst args fun _ _ vs => (low (w dst) (concat vs)).word

/-- The register map already reserves every old register in `used`.
    Widths for all fresh IDs are those in the extended map. -/
inductive Slices : SSA.Set → List (Lane w) → Code w → List Nat → Prop where
  | nil (used) : Slices used [] [] []
  | full {used : SSA.Set} {x : Lane w} {xs code args}
      (old : used x.src) (size : w x.src = x.bits)
      (rest : Slices used xs code args) :
      Slices used (x :: xs) code (x.src :: args)
  | part {used : SSA.Set} {x : Lane w} {xs code args d}
      (old : used x.src) (fresh : ¬used d) (size : w d = x.bits)
      (rest : Slices (fun r => used r ∨ r = d) xs code args) :
      Slices used (x :: xs) (slice d x.src :: code) (d :: args)

theorem low_same (v : Value) : low v.width v = v := by simp [low]

theorem inputs_cons (x : Lane w) (xs : List (Lane w)) (s : Frame w) :
    inputs (x :: xs) s = low x.bits ⟨w x.src, s.regs x.src⟩ :: inputs xs s := by
  simp only [inputs, narrow_eq, operands, List.map_cons, List.zipWith_cons_cons]

theorem prepare {used : SSA.Set} {xs : List (Lane w)} {code args}
    (emit : Slices used xs code args) (s : Frame w) (old : ∀ x ∈ xs, used x.src) :
    ∃ t, body four sg code s = ([], t, none) ∧ t.world = s.world ∧
      (∀ r, used r → t.regs r = s.regs r) ∧ operands t args = inputs xs s := by
  induction emit generalizing s with
  | nil => exact ⟨s, rfl, rfl, fun _ _ => rfl, rfl⟩
  | @full used x xs code args live size rest ih =>
    obtain ⟨t, done, world, kept, values⟩ := ih s (fun y hy => old y (by simp [hy]))
    refine ⟨t, done, world, kept, ?_⟩
    rw [inputs_cons]
    change Value.mk _ (t.regs x.src) :: operands t args =
      low x.bits ⟨w x.src, s.regs x.src⟩ :: inputs xs s
    rw [kept _ live, values, ← size]
    exact congrArg (· :: inputs xs s) (low_same _).symm
  | @part used x xs code args d live fresh size rest ih =>
    let mid := write id s d (low (w d) ⟨w x.src, s.regs x.src⟩).word
    obtain ⟨t, done, world, kept, values⟩ :=
      ih mid (fun y hy => .inl (old y (by simp [hy])))
    have before (r : Nat) (hr : used r) : mid.regs r = s.regs r := by
      have ne : d ≠ r := fun e => fresh (e.symm ▸ hr)
      simp [mid, write, ne]
    refine ⟨t, ?_, world, fun r hr => (kept r (.inl hr)).trans (before r hr), ?_⟩
    · change (let (es, u, result) := body four sg code mid; ([] ++ es, u, result)) = _
      rw [done]
      rfl
    · have same : inputs xs mid = inputs xs s := by
        unfold inputs operands
        congr 1
        apply List.map_congr_left
        intro r hr
        obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hr
        rw [before _ (old y (by simp [hy]))]
      rw [inputs_cons]
      change Value.mk _ (t.regs d) :: operands t args =
        low x.bits ⟨w x.src, s.regs x.src⟩ :: inputs xs s
      rw [values, same, kept _ (.inr rfl), ← size]
      simp [mid, write, low]

theorem emit {used : SSA.Set} {xs : List (Lane w)} {code args tmp}
    (slices : Slices used xs.reverse code args) (original : ∀ x ∈ xs, used x.src)
    (fresh : ¬used tmp) (size : w tmp = total xs) (s : Frame w) (a k : Nat) :
    ∃ t, body four sg (code ++ [packReg tmp args, .store a k (total xs) tmp (by omega)]) s =
      ([], t, none) ∧
      (∀ r, used r → t.regs r = s.regs r) ∧
      body four sg (stores a k xs) s = ([], {s with world := t.world}, none) := by
  obtain ⟨mid, done, world, kept, values⟩ :=
    prepare (four := four) (sg := sg) slices s (by simpa using original)
  rw [body_append, done, store_run]
  simp only [body, packReg, execute, write, ↓reduceDIte, id_eq, List.nil_append]
  refine ⟨_, rfl, ?_, ?_⟩
  · intro r hr
    have ne : tmp ≠ r := fun e => fresh (e.symm ▸ hr)
    simp [ne, kept r hr]
  · rw [world]
    have eq : low (w tmp) (merged xs s) = merged xs s := by
      rw [size, ← width xs s]
      exact low_same _
    unfold merged Projected.concatOrder at eq ⊢
    rw [values]
    exact congrArg (fun v : Value =>
        (([], {s with world := store s.world a k (total xs) (unpack v.word)}, none) : Outcome w))
      eq.symm

#print axioms low_same
#print axioms prepare
#print axioms emit
end Optimizer.Sir.Execution.Coalesce

/- Fuse a run in a selected block interval. Move unrelated instructions
   before the run, then take lanes in increasing offset order. Every
   interchange must pass the same independence check as the scheduler. -/
namespace Optimizer.Sir.Execution.Coalesce
open Dce SSA Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}

/-- The fused operation has private temporaries. Theorem `emit` relates
    it to the instruction sequence with explicitly allocated registers. -/
def wide (a k : Nat) (xs : List (Lane w)) : Instruction w :=
  .effect none (xs.reverse.map Lane.src) fun _ m vs =>
    ⟨[], store m a k (total xs) (unpack (concat (narrow xs.reverse vs)).word),
      none, fun _ h => nomatch h⟩

theorem ready_inputs (a k : Nat) (xs : List (Lane w)) (t : Terminator) (env : SSA.Set)
    (rest : Code w) (ok : defined t (stores a k xs ++ rest) env) :
    (∀ x ∈ xs, env x.src) ∧ defined t rest env := by
  induction xs generalizing k with
  | nil => exact ⟨by simp, ok⟩
  | cons x xs ih =>
    have active : x.bits ≠ 0 := by simpa [Projected.coalescible_eq] using x.active
    have need : required (Instruction.store (width := w) a k x.bits x.src x.fits) = [x.src] := by
      obtain ⟨r, _|n, fit, ok⟩ := x
      · contradiction
      · rfl
    simp only [stores, List.cons_append, defined, need, List.mem_singleton, forall_eq, info,
      effect, reduceCtorEq, or_false] at ok
    obtain ⟨live, tail⟩ := ih _ ok.2
    exact ⟨by simpa using And.intro ok.1 live, tail⟩

theorem fuse (a k : Nat) (xs : List (Lane w)) :
    Change four sg (stores a k xs) [wide a k xs] := by
  constructor
  · intro s; rw [store_run]; rfl
  · have empty (j : Nat) : written (stores a j xs) = [] := by
      induction xs generalizing j with
      | nil => rfl
      | cons x xs ih => exact ih _
    rw [empty]; exact .nil
  · intro t env rest ok
    obtain ⟨live, tail⟩ := ready_inputs a k xs t env rest ok
    simp only [List.cons_append, List.nil_append, defined, wide, required, info, effect,
      reduceCtorEq, or_false]
    refine ⟨?_, tail⟩
    intro r hr
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp hr
    exact live _ (List.mem_reverse.mp hx)

def start (a k : Nat) : Instruction w → Bool
  | .store b l n .. => a == b && k == l && Projected.coalescible n true true
  | _ => false

def decode (a k : Nat) : Instruction w → Option (Lane w)
  | .store b l n r fit =>
    if a = b ∧ k = l then
      if h : Projected.coalescible n true true then some ⟨r, n, fit, h⟩ else none
    else none
  | _ => none

theorem decoded {a k : Nat} {i : Instruction w} {x : Lane w}
    (h : decode a k i = some x) : i = .store a k x.bits x.src x.fits := by
  cases i with
  | store b l n r fit =>
    simp only [decode] at h
    split at h
    · rename_i eq
      obtain ⟨rfl, rfl⟩ := eq
      split at h
      · cases h; rfl
      · contradiction
    · contradiction
  | _ => contradiction

def collect (a : Nat) : Nat → Nat → Code w → Option (List (Lane w))
  | _, _, [] => some []
  | 0, _, _::_ => none
  | fuel+1, k, i :: xs => do
    let (j, ys) ← pick (start a k) [] (i::xs)
    let x ← decode a k j
    let rest ← collect a fuel (k+x.bits) ys
    pure (x::rest)

theorem ordered_stores {a fuel k} {xs : Code w} {lanes : List (Lane w)}
    (hit : collect a fuel k xs = some lanes) :
    Change four sg xs (stores a k lanes) := by
  induction fuel generalizing k xs lanes with
  | zero =>
    cases xs with
    | nil => cases hit; exact .refl _
    | cons => contradiction
  | succ fuel ih =>
    cases xs with
    | nil => cases hit; exact .refl _
    | cons i xs =>
      rw [collect] at hit
      obtain ⟨⟨j, ys⟩, sel, hit⟩ := Option.bind_eq_some_iff.mp hit
      obtain ⟨x, dx, hit⟩ := Option.bind_eq_some_iff.mp hit
      obtain ⟨tail, ok, hit⟩ := Option.bind_eq_some_iff.mp hit
      cases hit
      rw [stores]
      have h := (ready (four := four) (sg := sg) sel).2.2.2
      rw [decoded dx] at h
      exact h.trans ((ih ok).cons _)

#print axioms ready_inputs
#print axioms fuse
#print axioms decoded
#print axioms ordered_stores
end Optimizer.Sir.Execution.Coalesce

namespace Optimizer.Sir.Execution.Coalesce
open Schedule
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}

structure Run where
  addr : Nat
  off : Nat
  bits : Nat
  maxBits : Nat
  limit : Nat

def outside (r : Run) : Instruction w → Bool
  | .store a k .. => a != r.addr || k < r.off || k ≥ r.off + r.bits
  | _ => true

def packRun (r : Run) (xs : Code w) : Option (Code w) := do
  let lanes ← collect r.addr xs.length r.off xs
  if 2 ≤ lanes.length ∧ total lanes = r.bits ∧ r.bits ≤ r.maxBits ∧ r.off + r.bits ≤ r.limit
    then some [wide r.addr r.off lanes] else none

theorem pack_ok {r : Run} {xs ys : Code w} (hit : packRun r xs = some ys) :
    Change four sg xs ys := by
  obtain ⟨lanes, sorted, hit⟩ := Option.bind_eq_some_iff.mp hit
  split at hit
  · cases hit
    exact (ordered_stores sorted).trans (fuse ..)
  · contradiction

/-- The anchor in the input is the last selected write. The other
    instructions keep their relative order when extracted from a run. -/
def gather (r : Run) : Nat → Code w → Option (Code w)
  | 0, xs => packRun r xs
  | fuel+1, xs =>
    match pick (outside r) [] xs with
    | some (i, ys) => (gather r fuel ys).map (i :: ·)
    | none => packRun r xs

theorem gather_ok {r : Run} {fuel} {xs ys : Code w}
    (hit : gather r fuel xs = some ys) : Change four sg xs ys := by
  induction fuel generalizing xs ys with
  | zero => exact pack_ok hit
  | succ fuel ih =>
    rw [gather] at hit
    split at hit
    · rename_i i zs sel
      obtain ⟨tail, ok, rfl⟩ := Option.map_eq_some_iff.mp hit
      exact (ready sel).2.2.2.trans ((ih ok).cons _)
    · exact pack_ok hit

structure Proposal extends Run where
  startIndex : Nat
  length : Nat

def attempt (p : Proposal) (xs : Code w) : Code w :=
  let rest := xs.drop p.startIndex
  match gather p.toRun p.length (rest.take p.length) with
  | none => xs
  | some ys => xs.take p.startIndex ++ (ys ++ rest.drop p.length)

theorem attempt_ok (p : Proposal) (xs : Code w) :
    Change four sg xs (attempt p xs) := by
  unfold attempt
  dsimp only
  split
  · exact .refl _
  · rename_i ys hit
    have prepend (pre : Code w) {as bs : Code w} (h : Change four sg as bs) :
        Change four sg (pre ++ as) (pre ++ bs) := by
      induction pre with
      | nil => exact h
      | cons i _ ih => exact ih.cons i
    simpa only [List.take_append_drop] using
      prepend (xs.take p.startIndex) ((gather_ok hit).append ((xs.drop p.startIndex).drop p.length))

abbrev Plan := (u : ExecutionUnit) → Nat → Code u.width → List Proposal

def rule (plan : Plan) (four : Bool) : Change.Rule four where
  rewrite u pc xs := (plan u pc xs).foldl (fun code p => attempt p code) xs
  correct := by
    intro u pc xs
    generalize plan u pc xs = ps
    induction ps generalizing xs with
    | nil => exact .refl _
    | cons p ps ih => exact (attempt_ok p xs).trans (ih _)

theorem sound (plan : Plan) (u : FiniteUnit) (four : Bool) :
    lower four ((rule plan four).apply u).code = lower four u.code :=
  (rule plan four).lower_eq u.code

#print axioms pack_ok
#print axioms gather_ok
#print axioms attempt_ok
#print axioms sound
end Optimizer.Sir.Execution.Coalesce

namespace Optimizer.Sir.Execution.Coalesce.Examples

private def w (_ : Nat) := 4
private def lo : Instruction w := .store 3 5 1 0 (by decide)
private def hi : Instruction w := .store 3 6 3 1 (by decide)
private def observer : Instruction w := .observedStore 3 5 1 0 (by decide) [] [7]
private def fail : Instruction w :=
  .effect none [] fun _ m _ => ⟨[], m, some (.fatal 1), fun _ h => nomatch h⟩
private def combine (xs : Code w) :=
  attempt ⟨⟨3, 5, 4, 64, 100⟩, 0, xs.length⟩ xs

/- The high bits are defined after the first store. The sources are
    wider than both stores. Reversing the encounter order works too. -/
#guard (combine [lo, .imm 1 ⟨5, 7⟩, hi]).length == 2
#guard (combine [hi, .load 2 3 9, lo]).length == 2
#guard (combine [lo, .load 2 3 5, hi]).length == 3
#guard (combine [lo, hi, hi]).length == 3
#guard (combine [lo, fail, hi]).length == 3
#guard (combine [observer, hi]).length == 2
#guard (combine [lo, .store 3 6 0 9 (by decide), hi]).length == 3

private def zero : Memory := fun _ _ => ⟨false, false⟩
private def run (xs : Code w) := body true (fun _ => false) xs (initial w zero)

/-- A change confined to the unobserved upper lane must not wake site 7. -/
theorem widened_capture :
    (run [.imm 1 ⟨0, 1⟩, observer, hi]).1 = [] ∧
    (run [.imm 1 ⟨0, 2⟩, .observedStore 3 5 4 1 (by decide) [] [7]]).1 = [.capture [7]] :=
  ⟨rfl, rfl⟩

theorem moved_after_error :
    let one : Instruction w := .imm 0 ⟨1, 0⟩
    (run [one, lo, fail, hi]).2.2 = some (.fatal 1) ∧
    ((run [one, lo, fail, hi]).2.1.world 3 5).payload = true ∧
    ((run [one, fail, lo, hi]).2.1.world 3 5).payload = false := ⟨rfl, rfl, rfl⟩

#print axioms widened_capture
#print axioms moved_after_error
end Optimizer.Sir.Execution.Coalesce.Examples
