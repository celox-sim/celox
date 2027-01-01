import SirAllocation
import SirInPlace

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

inductive Base where
  | reg (x : Nat)
  | mem (addr : Nat)
  deriving DecidableEq

structure Segment where
  src : Base
  off : Nat
  deriving DecidableEq

def Base.ready (a : SSA.Set) : Base → Prop
  | .reg x => a x
  | .mem _ => True

def Base.bit (four : Bool) (s : Frame w) (i : Nat) : Base → Cell
  | .reg x => unpack (s.regs x) i
  | .mem x => Partial.visible four 64 (s.world x i)

def Base.allow (four : Bool) (n : Nat) : Base → Bool
  | .reg _ => true
  | .mem _ => mergedPlanes four n

def Describes (four : Bool) (a : SSA.Set) (s : Frame w) (d : Nat) (seg : Segment) :=
  seg.src.ready a ∧
  ∀ i, i < w d → unpack (s.regs d) i = seg.src.bit four s (seg.off + i)

theorem planes {m : Nat} (ok : sameLoadPlanes four n m) (c : Cell) :
    Partial.visible four n c = Partial.visible four m c := by
  cases four with
  | true => rfl
  | false =>
    simp [load_planes] at ok
    simp [Partial.visible,ok]

theorem snapshot (s : Frame w) (d : Nat) (live : a d) :
    Describes four a s d ⟨.reg d,0⟩ := by
  refine ⟨live,?_⟩
  simp [Base.bit]

theorem compose {r : Segment} (shape : Describes four a s x r)
    (fit : k + w d ≤ w x) (get : s.regs d = cut _ k (s.regs x)) :
    Describes four a s d ⟨r.src,r.off + k⟩ := by
  refine ⟨shape.1,?_⟩
  intro i hi
  rw [get,cut_bit _ _ hi,shape.2 _ (by omega),Nat.add_assoc]

theorem read_mem (ok : sameLoadPlanes four (w d) 64)
    (get : s.regs d = Partial.loaded four (load s.world x k (w d))) :
    Describes four a s d ⟨.mem x,k⟩ := by
  refine ⟨trivial,?_⟩
  intro i hi
  rw [get,Partial.loaded_bit,load_bit _ _ _ hi,planes ok]
  rfl

structure Facts (l : Layout u four) (pre : Code u.code.width) (a : SSA.Set)
    (s : Frame u.code.width) : Prop where
  regs : l.Available a s
  mem : ∀ {d x k}, findLoad u.code.width d pre = some (x,k) →
    s.regs d = Partial.loaded four (load s.world x k (u.code.width d))

theorem facts (l : Layout u four) (p : InPlace u) (h : Valid u) (read : Copies.Explicit u)
    (enter : Entered u four p.pc v) (done : (body four u.code.signed p.pre v).2.2 = none) :
    Facts l p.pre p.before (body four u.code.signed p.pre v).2.1 := by
  have inside : p.pre <+: p.block.instructions := ⟨_, by rw [p.split,List.append_assoc]⟩
  refine ⟨l.known_after h read p.found inside (l.known_before h read enter) done,?_⟩
  intro d x k hit
  exact read_back hit (p.scope h).1.unique (fun _ m => read _
    (FiniteUnit.rows_subset p.found (fun _ b => b.instructions) (inside.subset m))) done

#print axioms planes
#print axioms snapshot
#print axioms compose
#print axioms read_mem
#print axioms facts
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

structure Limits where
  width : Nat
  element : Nat → Option Nat

/-- Base registers need no memory assumptions. Retain the register
    snapshot whenever replaying a load would change its mask plane. -/
def direct (cfg : Limits) (w : Nat → Nat) (four : Bool) (pre : Code w) (d : Nat) : Segment :=
  match findLoad w d pre with
  | some (addr,off) =>
    if off + w d < 2^64 && originalPlanes four (w d) && cfg.element addr != some 0 then
      ⟨.mem addr,off⟩
    else ⟨.reg d,0⟩
  | none => ⟨.reg d,0⟩

def resolve (l : Layout u four) (cfg : Limits) (pre : Code u.code.width) : Nat → Nat → Segment
  | 0,d => ⟨.reg d,0⟩
  | n+1,d =>
    match Join.lookup l d with
    | some (.slice src off) =>
      if off + u.code.width d ≤ u.code.width src then
        let seg := resolve l cfg pre n src
        ⟨seg.src,seg.off+off⟩
      else ⟨.reg d,0⟩
    | _ => direct cfg u.code.width four pre d

variable {code : Code u.code.width}

theorem direct_ok (cfg : Limits) (f : Facts l code a v) (use : a d) :
    Describes four a v d (direct cfg _ four code d) := by
  unfold direct
  split
  · rename_i hit
    split
    · rename_i ok
      simp only [Bool.and_eq_true,original_planes] at ok
      exact read_mem ok.1.2 (f.mem hit)
    · exact snapshot _ _ use
  · exact snapshot _ _ use

theorem resolved (cfg : Limits) (n : Nat) (f : Facts l code a v) (use : a d) :
    Describes four a v d (resolve l cfg code n d) := by
  induction n generalizing d with
  | zero => exact snapshot _ _ use
  | succ n ih =>
    rw [resolve]
    split
    · rename_i src off hit
      split
      · rename_i fit
        obtain ⟨_,ready,eq⟩ := Join.available_expr f.regs use hit
        exact compose (ih (ready src List.mem_cons_self)) fit eq
      · exact snapshot _ _ use
    · exact direct_ok cfg f use

def table (l : Layout u four) (cfg : Limits) (pre : Code u.code.width) (r : Nat) :=
  let seg := resolve l cfg pre (l.all.length+1) r
  if seg.src = .reg r ∧ seg.off = 0 then none else some seg

def Accurate (four : Bool) (a : SSA.Set) (s : Frame w) (get : Nat → Option Segment) :=
  ∀ d, a d → ∀ r, get d = some r → Describes four a s d r

theorem table_ok (cfg : Limits) (f : Facts l code a v) : Accurate four a v (table l cfg code) := by
  intro d use r get
  simp only [table] at get
  split at get
  · contradiction
  · cases get
    exact resolved _ _ f use

#print axioms direct_ok
#print axioms resolved
#print axioms table_ok
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

theorem value_eq {x y : Value} (h : x.width = y.width)
    (same : ∀ j, j < x.width → unpack x.word j = unpack y.word j) : x = y := by
  obtain ⟨u,x⟩ := x
  obtain ⟨v,y⟩ := y
  change u = v at h
  subst v
  exact congrArg (Value.mk u) (Partial.same_word same)

def bits (s : Frame w) (xs : List Nat) := concat (operands s xs)

@[simp] theorem bits_width (s : Frame w) (xs : List Nat) :
    (bits s xs).width = span w xs := size ..

@[simp] theorem bits_one (s : Frame w) (x : Nat) :
    bits s [x] = val s x := Partial.single_value _

theorem bits_append (s : Frame w) (xs ys : List Nat) :
    bits s (xs ++ ys) = cat (bits s xs) (bits s ys) := by
  apply value_eq
  · simp [cat,span_append]
  intro i _
  rw [cat_bit]
  have we := bits_width s ys
  change unpack (roll s ⟨0,0,0⟩ (xs++ys)).word i = _
  rw [append]
  split
  · rename_i lt
    exact lower (xs := ys) (w := w) (i := i) (by omega) _ _ _
  · rename_i le
    have eq : i = span w ys + (i-(bits s ys).width) := by omega
    conv => lhs; rw [eq,upper]
    rfl

def Sequence (four : Bool) (a : SSA.Set) (s : Frame w) (xs : List Nat) (r : Segment) :=
  r.src.ready a ∧
    ∀ i, i < span w xs → unpack (bits s xs).word i = r.src.bit four s (r.off+i)

variable {seg : Segment}

theorem singleton (ok : Describes four a s d seg) : Sequence four a s [d] seg := by
  refine ⟨ok.1,?_⟩
  rw [bits_one]
  simp only [span_cons,show span w [] = 0 from rfl,Nat.add_zero]
  exact ok.2

theorem extend (first : Describes four a s d ⟨seg.src,seg.off+span w xs⟩)
    (rest : Sequence four a s xs seg) : Sequence four a s (d::xs) seg := by
  refine ⟨rest.1,?_⟩
  intro i hi
  rw [span_cons] at hi
  rw [← List.singleton_append,bits_append,bits_one,cat_bit]
  have we := bits_width s xs
  split
  · exact rest.2 _ (by omega)
  · have sum : seg.off + i = seg.off + span w xs + (i - (bits s xs).width) := by omega
    rw [sum]
    exact first.2 _ (by omega)

#print axioms value_eq
#print axioms bits_one
#print axioms bits_append
#print axioms singleton
#print axioms extend
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

inductive Group where
  | one (x : Nat) (seg : Option Segment)
  | merged (xs : List Nat) (seg : Segment)
  deriving DecidableEq

def Group.fields : Group → List Nat
  | .one x _ => [x]
  | .merged xs _ => xs

def Group.base : Group → Option Segment
  | .one _ s => s
  | .merged _ s => some s

def Group.Valid (four : Bool) (a : SSA.Set) (s : Frame w) : Group → Prop
  | .one x opt => a x ∧ ∀ seg, opt = some seg → Describes four a s x seg
  | .merged xs seg => Sequence four a s xs seg ∧ seg.src.allow four (span w xs)

def elements (cfg : Limits) (r : Segment) (n : Nat) :=
  match r.src with
  | .reg _ => true
  | .mem addr =>
    match cfg.element addr with
    | none => true
    | some k =>
      k != 0 && !splitsElement r.off n k

def canMerge (cfg : Limits) (four : Bool) (n m : Nat) (seg next : Segment) :=
  let total := combined next.off n m
  next.src == seg.src && adjacentFields next.off seg.off n &&
    decide (total < 2^64) && !beyondWidth total cfg.width &&
    seg.src.allow four total && elements cfg seg total

def add (cfg : Limits) (four : Bool) (w : Nat → Nat) (g : Group)
    (x : Nat) (src : Option Segment) : Option Group :=
  match g.base,src with
  | some r,some t =>
    if canMerge cfg four (span w g.fields) (w x) r t then some (.merged (x :: g.fields) r)
    else none
  | _,_ => none

variable {cfg : Limits} {g j : Group} {seg : Segment} {get : Nat → Option Segment}

theorem Group.sequence (ok : g.Valid four a s) (fromBase : g.base = some seg) :
    Sequence four a s g.fields seg := by
  cases g with
  | one x t => exact singleton (ok.2 seg fromBase)
  | merged => cases fromBase; exact ok.1

theorem added (ok : g.Valid four a s) (correct : Accurate four a s get) (ready : a x)
    (hit : add cfg four w g x (get x) = some j) :
    j.fields = x :: g.fields ∧ j.Valid four a s := by
  unfold add at hit
  split at hit
  · rename_i r d fromBase fromNext
    split at hit
    · rename_i guard
      cases hit
      simp only [canMerge,combined_width,adjacent_fields,Bool.and_eq_true,beq_iff_eq] at guard
      obtain ⟨⟨⟨⟨⟨same,off⟩,_⟩,_⟩,allow⟩,_⟩ := guard
      have eq : d = ⟨r.src,r.off + span w g.fields⟩ := by cases d; simp_all only
      have first := correct x ready d fromNext
      rw [eq] at first
      refine ⟨rfl,extend first (Group.sequence ok fromBase),?_⟩
      rw [span_cons,Nat.add_comm]; exact allow
    · contradiction
  · contradiction

#print axioms Group.sequence
#print axioms added
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

def flatten (gs : List Group) := gs.flatMap Group.fields

def Built (four : Bool) (a : SSA.Set) (s : Frame w) (gs : List Group) :=
  ∀ g ∈ gs, Group.Valid four a s g

def push (cfg : Limits) (four : Bool) (w : Nat → Nat) (get : Nat → Option Segment)
    (x : Nat) : List Group → List Group
  | [] => [.one x (get x)]
  | g :: gs =>
    match add cfg four w g x (get x) with
    | some j => j :: gs
    | none => .one x (get x) :: g :: gs

/-- Right fold over the MSB-first input. A failed extension retains
    the previous group and starts the next one with the rejected operand. -/
def scan (cfg : Limits) (four : Bool) (w : Nat → Nat) (get : Nat → Option Segment) (xs : List Nat) :=
  if xs.length < 3 then xs.map fun x => Group.one x (get x)
  else xs.foldr (push cfg four w get) []

variable {cfg : Limits} {gs : List Group} {get : Nat → Option Segment}

theorem pushed (cfg : Limits) (f : Accurate four a s get) (live : a x) (good : Built four a s gs) :
    let out := push cfg four w get x gs
    flatten out = x :: flatten gs ∧ Built four a s out := by
  have one : Group.Valid four a s (.one x (get x)) := ⟨live,f x live⟩
  cases gs with
  | nil => exact ⟨rfl,fun g m => List.mem_singleton.mp m ▸ one⟩
  | cons g gs =>
    simp only [push]
    split
    · rename_i hit
      obtain ⟨eq,next⟩ := added (good g List.mem_cons_self) f live hit
      refine ⟨by simp only [flatten,List.flatMap_cons,eq,List.cons_append],?_⟩
      exact fun _ m => (List.mem_cons.mp m).elim (fun e => e ▸ next)
        (fun old => good _ (List.mem_cons_of_mem _ old))
    · exact ⟨rfl,fun _ m => (List.mem_cons.mp m).elim (fun e => e ▸ one) (good _)⟩

theorem scanned (cfg : Limits) (f : Accurate four a s get) (live : ∀ x ∈ xs, a x) :
    let out := scan cfg four w get xs
    flatten out = xs ∧ Built four a s out := by
  unfold scan
  split
  · induction xs with
    | nil => exact ⟨rfl,fun _ h => by contradiction⟩
    | cons x xs ih =>
      have use := live _ List.mem_cons_self
      obtain ⟨eq,good⟩ := ih (fun _ m => live _ (List.mem_cons_of_mem _ m)) (by simp_all; omega)
      refine ⟨congrArg (x :: ·) eq, ?_⟩
      intro g m
      rcases List.mem_cons.mp m with rfl | old
      · exact ⟨use,f x use⟩
      · exact good g old
  · rename_i big; clear big
    induction xs with
    | nil => exact ⟨rfl,fun _ h => by contradiction⟩
    | cons x xs ih =>
      obtain ⟨eq,good⟩ := ih (fun _ m => live _ (List.mem_cons_of_mem _ m))
      obtain ⟨same,ok⟩ := pushed cfg f (live x List.mem_cons_self) good
      exact ⟨same.trans (congrArg (x :: ·) eq),ok⟩

#print axioms pushed
#print axioms scanned
end Optimizer.Sir.Execution.Packing

namespace Optimizer.Sir.Execution.Packing
open SSA Dce Typed
open Coalesce (cat concat low_bit cat_bit)
open Sccp (cut packWord)
variable {w : Nat → Nat} {s t : Frame w} {xs ys zs : List Nat} {i k n d x : Nat}
open Projected
variable {u : FiniteUnit} {four : Bool} {sg : Nat → Bool} {a : SSA.Set}
  {pre tail : Code w} {origin : Nat} {l : Layout u four} {v : Frame u.code.width}

variable {r : Segment}

def helper (w : Nat → Nat) (d : Nat) (r : Segment) : Instruction w :=
  match r.src with
  | .reg x => Partial.slice d x (mergedSlice r.off (w d)).1
  | .mem x => .load d x r.off

def result (four : Bool) (s : Frame w) (d : Nat) (r : Segment) : Word (w d) :=
  match r.src with
  | .reg x => cut (w d) r.off (s.regs x)
  | .mem x => Partial.loaded four (load s.world x r.off (w d))

theorem helper_step (four : Bool) (sg : Nat → Bool) (s : Frame w) (d : Nat) (r : Segment) :
    execute four sg (helper w d r) s = ([],write id s d (result four s d r),none) := by
  unfold helper result; cases r.src <;> simp only [merged_slice] <;> rfl

theorem helper_name (w : Nat → Nat) (d : Nat) (r : Segment) :
    (info (helper w d r)).dst = some d := by unfold helper; cases r.src <;> rfl

theorem helper_dep (live : r.src.ready a) :
    ∀ x ∈ required (helper w d r), a x := by
  unfold helper
  cases h : r.src with
  | reg src =>
    rw [h] at live
    intro x hx
    cases List.mem_singleton.mp (show x ∈ [src] from hx)
    exact live
  | mem => intro x hx; contradiction

theorem output (ok : Sequence four a s xs r) (link : FrameLink a s t) (size : w d = span w xs)
    (allowed : r.src.allow four (span w xs)) :
    Value.mk _ (result four t d r) = bits s xs := by
  apply value_eq (size.trans (bits_width s xs).symm)
  intro j hj
  change j < w d at hj
  rw [ok.2 _ (size ▸ hj)]
  change unpack (result four t d r) j = _
  have live := ok.1
  unfold result
  cases src : r.src with
  | reg x =>
    rw [src] at live
    rw [cut_bit _ _ hj, ← link.regs x live]
    rfl
  | mem addr =>
    rw [src,← size,Base.allow,merged_planes] at allowed
    rw [Partial.loaded_bit,load_bit _ _ _ hj,← link.world,← planes (m := w d) allowed]
    rfl

theorem retains (t : Frame w) (z : Word (w d)) (fresh : ¬a d) :
    FrameLink a t (write id t d z) := by
  refine ⟨rfl,?_⟩
  intro r old
  have ne : d ≠ r := by rintro rfl; contradiction
  simp [write,ne]

#print axioms helper_step
#print axioms helper_name
#print axioms helper_dep
#print axioms output
#print axioms retains
end Optimizer.Sir.Execution.Packing
