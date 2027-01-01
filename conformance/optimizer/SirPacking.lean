import SirGvn
import SirJoinPredicate
import SirSccpValue
import SvValues

/- IEEE 1800-2023 §§11.4.12 and 11.5.1. An elaborated expression supplies
   nonempty sized operands in textual order. The representation indexes
   each vector from its least significant bit. The part-select below has
   a fixed, in-range base after resolving the original index direction. -/
namespace Optimizer.SV
open Sir Sir.Execution
open Coalesce (cat concat)
variable {n m k : Nat}

abbrev Field := (n : Nat) × Vec n

def concatenate (xs : List Field) := xs.reverse.flatMap fun x => List.ofFn x.2

def part (v : Vec m) (fits : k + n ≤ m) : Vec n :=
  fun i => v ⟨k + i.val,by omega⟩

def field (v : Value) : Field := ⟨v.width,decode v.word⟩

theorem join_bits (x y : Value) :
    List.ofFn (decode (cat x y).word) = List.ofFn (decode y.word) ++ List.ofFn (decode x.word) := by
  apply List.ext_getElem
  · simp [cat,Nat.add_comm]
  intro i l r
  rw [List.getElem_ofFn]
  by_cases h : i < y.width
  · rw [List.getElem_append_left (by simpa using h),List.getElem_ofFn]
    simp [cat,decode,BitVec.getLsbD_append,h]
  · rw [List.getElem_append_right (by simpa using Nat.le_of_not_lt h),List.getElem_ofFn]
    simp [cat,decode,BitVec.getLsbD_append,h]

theorem append_bits (xs : List Value) (v : Value) :
    List.ofFn (decode (xs.foldl cat v).word) =
      concatenate (xs.map field) ++ List.ofFn (decode v.word) := by
  induction xs generalizing v with
  | nil => simp [concatenate]
  | cons x xs ih =>
    rw [List.foldl_cons,ih,join_bits]
    simp [concatenate,field]

theorem concat_bits (xs : List Value) :
    List.ofFn (decode (concat xs).word) = concatenate (xs.map field) := by
  rw [concat,append_bits]
  simp

theorem pack_bits (xs : List Value) (size : (concat xs).width = n) :
    List.ofFn (decode (Sccp.packWord n xs)) = concatenate (xs.map field) := by
  subst n
  simpa only [Sccp.packWord,Coalesce.low,BitVec.setWidth_eq] using concat_bits xs

theorem part_bits (v : Word m) (fits : k + n ≤ m) :
    decode (Sccp.cut n k v) = part (decode v) fits := by
  funext i
  simp [Sccp.cut,decode,part,i.isLt]

#print axioms join_bits
#print axioms append_bits
#print axioms concat_bits
#print axioms pack_bits
#print axioms part_bits
end Optimizer.SV

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}

def span (w : Nat → Nat) (xs : List Nat) := (xs.map w).sum

theorem span_cons (w : Nat → Nat) (x : Nat) (xs : List Nat) :
    span w (x::xs) = w x + span w xs := by simp [span]

theorem span_append (w : Nat → Nat) (xs ys : List Nat) :
    span w (xs ++ ys) = span w xs + span w ys := by simp [span]

def roll (s : Frame w) (v : Value) (xs : List Nat) := (operands s xs).foldl cat v

@[simp] theorem cons (s : Frame w) (v : Value) (x : Nat) (xs : List Nat) :
    roll s v (x::xs) = roll s (cat v (val s x)) xs := rfl

theorem append (s : Frame w) (v : Value) (xs ys : List Nat) :
    roll s v (xs ++ ys) = roll s (roll s v xs) ys := by
  simp only [roll,operands,List.map_append,List.foldl_append]

theorem width (s : Frame w) (v : Value) (xs : List Nat) :
    (roll s v xs).width = v.width + span w xs := by
  induction xs generalizing v with
  | nil => rfl
  | cons x xs ih => simp [ih,cat,val,span_cons,Nat.add_assoc]

theorem size (s : Frame w) (xs : List Nat) :
    (concat (operands s xs)).width = span w xs := by
  change (roll s ⟨0,0,0⟩ xs).width = _
  rw [width,Nat.zero_add]

theorem upper (s : Frame w) (v : Value) (xs : List Nat) (i : Nat) :
    unpack (roll s v xs).word (span w xs + i) = unpack v.word i := by
  induction xs generalizing v i with
  | nil => simp [span,roll,operands]
  | cons x xs ih =>
    rw [cons,span_cons, Nat.add_comm (w x),Nat.add_assoc,ih,cat_bit]
    simp [val,Nat.not_lt.mpr (Nat.le_add_right (w x) i)]

theorem lower (h : i < span w xs) (s : Frame w) (v u : Value) :
    unpack (roll s v xs).word i = unpack (roll s u xs).word i := by
  induction xs generalizing v u with
  | nil => exact (Nat.not_lt_zero _ h).elim
  | cons x xs ih =>
    rw [cons,cons]
    by_cases hit : i < span w xs
    · exact ih hit _ _
    · rw [span_cons] at h
      have eq : i = span w xs + (i - span w xs) := by omega
      rw [eq,upper,upper,cat_bit,cat_bit]
      have inside : i - span w xs < (val s x).width := by change _ < w x; omega
      simp [inside]

theorem cut_bit {m : Nat} (v : Word m) (k : Nat) (h : i < n) :
    unpack (cut n k v) i = unpack v (k+i) := by simp [cut,unpack,h]

#print axioms span_cons
#print axioms span_append
#print axioms append
#print axioms width
#print axioms size
#print axioms upper
#print axioms lower
#print axioms cut_bit
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}

theorem field (s : Frame w) (hi lo : List Nat) (x : Nat) (h : i < w x) :
    unpack (concat (operands s (hi ++ x :: lo))).word (span w lo + i) =
    unpack (s.regs x) i := by
  change unpack (roll s ⟨0,0,0⟩ _).word _ = _
  rw [append,cons,upper,cat_bit,if_pos (show i < (val s x).width from h)]
  rfl

theorem middle (s : Frame w) (hi lo : List Nat) (h : i < span w xs) :
    unpack (concat (operands s (hi ++ xs ++ lo))).word (span w lo + i) =
      unpack (concat (operands s xs)).word i := by
  change unpack (roll s ⟨0,0,0⟩ _).word _ = unpack (roll s ⟨0,0,0⟩ xs).word i
  rw [append,upper,append]
  exact lower h _ _ _

theorem pack_bit (vs : List Value) (h : i < n) :
    unpack (packWord n vs) i = unpack (concat vs).word i :=
  low_bit (x := concat vs) h

theorem project (s : Frame w) (hi lo : List Nat) (x off : Nat)
    (h : off + n ≤ w x) (within : span w lo + off + n ≤ k) :
    cut n (span w lo + off) (packWord k (operands s (hi ++ x :: lo))) =
      cut n off (s.regs x) := by
  apply Partial.same_word
  intro j hj
  rw [cut_bit _ _ hj,cut_bit _ _ hj]
  rw [pack_bit _ (by omega),Nat.add_assoc,field _ _ _ _ (by omega)]

theorem select (s : Frame w) (hi lo : List Nat) (h : span w xs = n) (within : span w lo + n ≤ k) :
    cut n (span w lo) (packWord k (operands s (hi ++ xs ++ lo))) =
      packWord n (operands s xs) := by
  apply Partial.same_word
  intro j hj
  rw [cut_bit _ _ hj]
  rw [pack_bit _ (by omega),pack_bit _ hj,middle _ _ _ (by omega)]

theorem full {m : Nat} (x : Word m) (eq : m = n) (sg : Bool) : cut n 0 x = castWord n sg x := by
  subst n
  simp [cut,Alu.cast_same]

#print axioms field
#print axioms middle
#print axioms pack_bit
#print axioms project
#print axioms select
#print axioms full
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected

def locate (w : Nat → Nat) (offset n : Nat) : Nat → List Nat → Option (Nat × Nat)
  | _, [] => none
  | base, x::xs =>
    let top := base + w x
    if top ≥ 2^64 then none
    else if insideField offset base (offset+n) top then some (x, offset - base)
    else locate w offset n top xs

theorem located {off base : Nat}
    (h : locate w off n base xs = some (x,k)) :
    ∃ hi lo, xs.reverse = hi ++ x :: lo ∧ off = base + span w lo + k ∧ k + n ≤ w x := by
  induction xs generalizing base with
  | nil => contradiction
  | cons a xs ih =>
    rw [locate] at h
    split at h
    · contradiction
    split at h
    · rename_i hit
      simp only [field_inside,Bool.and_eq_true,decide_eq_true_eq] at hit
      cases h
      refine ⟨xs.reverse,[],List.reverse_cons,?_,?_⟩
      · simp [span]; omega
      · omega
    · obtain ⟨hi,lo,eq,r,b⟩ := ih h
      refine ⟨hi,lo++[a],?_,?_,b⟩
      · simp [eq]
      · rw [span_append,span_cons]; simp only [show span w [] = 0 from rfl]; omega

def findField (w : Nat → Nat) (offset n : Nat) (xs : List Nat) :=
  if offset + n ≥ 2^64 then none else locate w offset n 0 xs.reverse

theorem extract {off : Nat} (h : findField w off n xs = some (x,k))
    {m : Nat} (bound : off + n ≤ m) (s : Frame w) :
    x ∈ xs ∧ cut n off (packWord m (operands s xs)) = cut n k (s.regs x) := by
  unfold findField at h
  split at h
  · contradiction
  obtain ⟨hi,lo,eq,r,b⟩ := located h
  rw [List.reverse_reverse] at eq
  rw [Nat.zero_add] at r
  subst off xs
  exact ⟨by simp, project s hi lo x k b bound⟩

/-- The set of fields accumulated since the low boundary, in MSB order. -/
def region (w : Nat → Nat) (offset n total : Nat) :
    Nat → Option (List Nat) → List Nat → Option (List Nat)
  | _, _, [] => none
  | base, prev, x::xs =>
    let here := if fieldsBegin base offset then some [] else prev
    let top := base + w x
    let fields := here.map (x :: ·)
    if top ≥ 2^64 then none
    else if fieldsEnd top (offset+n) then
      fields.filter (fun ys => fieldsKeep top (offset+n) ys.length total)
    else region w offset n total top fields xs

def selected (w : Nat → Nat) (offset n : Nat) (xs : List Nat) :=
  if offset + n ≥ 2^64 then none else region w offset n xs.length 0 none xs.reverse

#print axioms located
#print axioms extract
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected

def Low (w : Nat → Nat) (off : Nat) (lo : List Nat) (prev : Option (List Nat)) :=
  ∀ vs, prev = some vs → ∃ tail, lo = vs ++ tail ∧ span w tail = off

theorem grow {off : Nat} {prev : Option (List Nat)} (good : Low w off xs prev) (x : Nat) :
    Low w off (x :: xs)
      ((if fieldsBegin (span w xs) off then some [] else prev).map (x :: ·)) := by
  intro vs h
  rw [fields_begin] at h
  split at h
  · rename_i eq
    cases h
    exact ⟨xs,rfl,beq_iff_eq.mp eq⟩
  · obtain ⟨ys,hit,rfl⟩ := Option.map_eq_some_iff.mp h
    obtain ⟨tail,rfl,eq⟩ := good ys hit
    exact ⟨tail,rfl,eq⟩

theorem skipped {off total : Nat} {prev : Option (List Nat)}
    (good : Low w off zs prev) (hit : region w off n total (span w zs) prev xs = some ys) :
    ∃ hi lo, xs.reverse ++ zs = hi ++ ys ++ lo ∧ span w lo = off ∧ span w ys = n := by
  induction xs generalizing zs prev with
  | nil => contradiction
  | cons x xs ih =>
    rw [region] at hit
    rw [List.reverse_cons,List.append_assoc,List.singleton_append]
    have eq : span w zs + w x = span w (x::zs) := by rw [span_cons, Nat.add_comm]
    rw [eq] at hit
    split at hit
    · contradiction
    split at hit
    · obtain ⟨get, keep⟩ := Option.filter_eq_some_iff.mp hit
      simp only [fields_keep,Bool.and_eq_true,beq_iff_eq] at keep
      obtain ⟨lo,r,low⟩ := grow good x ys get
      have sum := keep.1.1
      rw [r,span_append,low] at sum
      exact ⟨xs.reverse,lo,by rw [r,List.append_assoc],low,by omega⟩
    · exact ih (grow good x) hit

theorem selected_fields {off m : Nat} (hit : selected w off n xs = some ys)
    (bound : off+n ≤ m) (s : Frame w) :
    ys ⊆ xs ∧ cut n off (packWord m (operands s xs)) = packWord n (operands s ys) := by
  unfold selected at hit
  split at hit
  · contradiction
  obtain ⟨hi,lo,r,eq,b⟩ := skipped (zs := []) (by intro a h; contradiction) hit
  rw [List.reverse_reverse,List.append_nil] at r
  subst off xs
  refine ⟨fun _ mem => ?_, select s hi lo b bound⟩
  simp [mem]

#print axioms grow
#print axioms skipped
#print axioms selected_fields
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Typed.Layout
open SSA Dce
variable {u : FiniteUnit} {four : Bool} {l : Layout u four}

abbrev Result (w : Nat → Nat) (d : Nat) := { e : Expr // e.Fits w d }

/-- A pure rewrite on the original expression graph. A candidate that
    needs operands outside the current SSA scope is silently skipped. -/
structure Transform (l : Layout u four) where
  choose : (d : Nat) → Expr → Option (Result u.code.width d)
  correct : ∀ {d e r} {s : Frame u.code.width} {a : SSA.Set}, choose d e = some r →
    e.Fits u.code.width d → (∀ x ∈ e.uses, a x) → l.Available a s →
    r.val.eval l.config d s = e.eval l.config d s

namespace Transform
variable (f : Transform l) {a : SSA.Set} {seen : Nat → Bool} {i : Line u.code.width}

def change (seen : Nat → Bool) : Line u.code.width → Instruction u.code.width
  | .other i => i
  | .expr d e fit =>
    match f.choose d e with
    | some r =>
      if r.val.uses.all seen then (r.val.row _ l.config d r.property).src
      else (e.row _ l.config d fit).src
    | none => (e.row _ l.config d fit).src

theorem dst (seen : Nat → Bool) (i : Line u.code.width) :
    (info (f.change seen i)).dst = i.dst l.config := by
  cases i with
  | other => simp [Line.dst,change]
  | expr d e fit =>
    rw [Line.expr_dst,change]
    split
    · split <;> exact Expr.dst ..
    · exact Expr.dst ..

theorem inputs (scope : ∀ x, seen x → a x)
    (uses : ∀ v ∈ required (i.inst l.config), a v) :
    ∀ v ∈ required (f.change seen i), a v := by
  cases i with
  | other => simpa [change] using uses
  | expr d e fit =>
    rw [change]
    split
    · split
      · rename_i ok
        rw [Expr.operands_eq]
        exact fun v m => scope v (List.all_eq_true.mp ok v m)
      · exact uses
    · exact uses

theorem step {s : Frame u.code.width}
    (uses : ∀ v ∈ required (i.inst l.config), a v) (facts : l.Available a s) :
    execute four u.code.signed (f.change seen i) s =
    execute four u.code.signed (i.inst l.config) s := by
  cases i with
  | other => simp [change]
  | expr d e fit =>
    change ∀ v ∈ required (e.row _ l.config d fit).src, a v at uses
    rw [Expr.operands_eq] at uses
    change execute l.config.four l.config.signed (f.change seen _) s =
      execute l.config.four l.config.signed (e.row _ l.config d fit).src s
    rw [change]
    split
    · rename_i hit
      split
      · rw [Expr.execute_eq,Expr.execute_eq,f.correct hit fit uses facts]
      · rfl
    · rfl

def rewrite : Rewrite l where
  line := f.change
  dst := f.dst
  inputs := f.inputs
  step := fun _ => f.step

end Transform

#print axioms Transform.dst
#print axioms Transform.inputs
#print axioms Transform.step
#print axioms Transform.rewrite
end Optimizer.Sir.Execution.Typed.Layout

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
open Typed.Layout
variable {u : FiniteUnit} {four : Bool} {l : Layout u four}
    {p : Nat} {a : SSA.Set} {v : Frame u.code.width} {r : Result u.code.width d}

inductive Action where
  | inner
  | privateFields

def args (l : Layout u four) (p : Nat) : Option (List Nat) :=
  match Join.lookup l p with
  | some (.concat xs) => some xs
  | _ => none

theorem values (f : l.Available a v) (ready : a p) (h : args l p = some xs) :
    v.regs p = packWord _ (operands v xs) := by
  unfold args at h
  split at h
  · rename_i get
    cases h
    exact (Join.available_expr f ready get).2.2
  · contradiction

def useField (l : Layout u four) (d x k : Nat) : Result u.code.width d :=
  if fieldIdent k (u.code.width d) (u.code.width x) (l.sameType d x)
  then ⟨.unary .ident x, trivial⟩
  else ⟨.slice x k,trivial⟩

theorem use_field (l : Layout u four) (d x k : Nat) (v : Frame u.code.width) :
    (useField l d x k).val.eval l.config d v = cut (u.code.width d) k (v.regs x) := by
  unfold useField
  split
  · rename_i hit
    simp only [field_ident,Bool.and_eq_true,beq_iff_eq] at hit
    rw [hit.1.1]
    exact (full _ hit.1.2.symm _).symm
  · rfl

def slice (l : Layout u four) (act : Action) (d p off : Nat) : Option (Result u.code.width d) := do
  let xs ← args l p
  let w := u.code.width
  if off + w d > w p then none
  else match act with
    | .inner => (findField w off (w d) xs).map fun (x,k) => useField l d x k
    | .privateFields =>
      if xs.length ≥ 2 && (u.rows fun _ b => Execution.reads b.term b.instructions).count p == 1 then
        (selected w off (w d) xs).map fun ys => ⟨.concat ys,trivial⟩
      else none

theorem sliced {act : Action} {off : Nat} (h : slice l act d p off = some r)
    (ready : a p) (f : l.Available a v) :
    r.val.eval l.config d v = Expr.eval l.config d v (.slice p off) := by
  obtain ⟨xs,hit,rule⟩ := Option.bind_eq_some_iff.mp h
  have regs := values f ready hit
  rw [Expr.eval,regs]
  dsimp only at rule
  split at rule
  · contradiction
  rename_i bound
  cases act with
  | inner =>
    obtain ⟨⟨x,k⟩,get,rfl⟩ := Option.map_eq_some_iff.mp rule
    rw [use_field]
    exact (extract get (Nat.le_of_not_gt bound) v).2.symm
  | privateFields =>
    simp only at rule
    split at rule
    · obtain ⟨ys,get,rfl⟩ := Option.map_eq_some_iff.mp rule
      exact (selected_fields get (Nat.le_of_not_gt bound) v).2.symm
    · contradiction

#print axioms values
#print axioms use_field
#print axioms sliced
end Optimizer.Sir.Execution.Packing
