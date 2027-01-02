import SirLaneChecks

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

/-- This projection retains a packed constant as distinct from Static.
    A dense copy can use either, while a sparse flush requires Static(0). -/
inductive Offset where
  | exact (k : Nat)
  | packed (k : Nat)
  | indexed

def Offset.constant : Offset → Option Nat
  | .exact k | .packed k => some k
  | .indexed => none

def Offset.start : Offset → Bool
  | .exact k => Projected.Working.atStart k
  | _ => false

def Offset.overflow (limit n : Nat) (off : Offset) :=
  off.constant.any fun k => decide (limit < k+n)

structure Call where
  reads : List Nat
  writes : List Nat

/-- Keep only fields inspected by the collector and the final edit.
    The absence of a call summary denotes unknown state. -/
inductive Site where
  | load (a : Nat) (offset : Offset) (bits : Nat)
  | store (a : Nat) (offset : Offset) (bits : Nat) (triggers sites : Bool)
  | commit (a b : Nat) (offset : Offset) (bits : Nat) (triggers : Bool)
  | effect (info : Option Call)
  | other

def project (info : Instruction w → Option Call) (i : Instruction w) : Site :=
  match i with
  | .load d a k => .load a (.exact k) (w d)
  | .store a k n .. => .store a (.exact k) n false false
  | .observedStore a k n _ _ tr sites => .store a (.exact k) n (!tr.isEmpty) (!sites.isEmpty)
  | .commit a b k n tr => .commit a b (.exact k) n (!tr.isEmpty)
  | .localOp (.other (.region _)) | .pureOp .. | .effect .. => .effect (info i)
  | _ => .other

def code (u : FiniteUnit) (info : Instruction u.code.width → Option Call) :=
  (Access.code u).map (project info)

theorem occurs (u : FiniteUnit) (info : Instruction u.code.width → Option Call) (s : Site) :
    s ∈ code u info ↔ ∃ i ∈ Access.code u, project info i = s := List.mem_map
#print axioms occurs
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

open Projected.Working

inductive Fact where
  | stop
  | blocked (object : Nat)
  | dense (object : Nat)
  | sparseStore (object : Nat)
  | denseCopy (object : Nat)
  | sparseCopy (object : Nat)
  deriving DecidableEq

variable (l : Rewrite.Layout)

def overflow (a : Nat) (off : Offset) (n : Nat) : List Fact :=
  if off.overflow l.limit n then [.blocked (l.object a)] else []

def commit (part : Bool) (a b : Nat) (off : Offset) (tr : Bool) : List Fact :=
  let obj := l.object a
  if foreign obj (l.object b) || tr || off.constant.isNone then [.blocked obj,.blocked (l.object b)]
  else
    let dst := Rewrite.region l b
    match Rewrite.region l a with
    | .stable => if seed dst then [.dense obj] else [.blocked obj]
    | .working => if publish dst then [.dense obj,.denseCopy obj] else [.blocked obj]
    | .sparse => if flush dst && !part && off.start then [.sparseCopy obj] else [.blocked obj]
    | .rest => [.blocked obj]

def collect (part : Bool) : Site → List Fact
  | .load a off n =>
    let src := Rewrite.region l a
    overflow l a off n ++
      if denseRead src then [.dense (l.object a)]
      else if sparseRead src then [.blocked (l.object a)] else []
  | .store a off n tr sites =>
    let dst := Rewrite.region l a
    overflow l a off n ++
      if publicWrite dst || tr || sites then [.blocked (l.object a)]
      else if denseWrite dst then [.dense (l.object a)]
      else if sparseWrite dst then [.sparseStore (l.object a)] else []
  | .commit a b off n tr => overflow l a off n ++ commit l part a b off tr
  | .effect none => [.stop]
  | .effect (some info) =>
    if (info.reads ++ info.writes).any (fun a => forbidden (Rewrite.region l a)) then [.stop]
    else info.writes.map (fun a => .blocked (l.object a))
  | .other => []

def inventory (part : Bool) (xs : List Site) := xs.flatMap (collect l part)

theorem append (part : Bool) (xs ys : List Site) :
    inventory l part (xs ++ ys) = inventory l part xs ++ inventory l part ys :=
  List.flatMap_append

theorem collected {fact : Fact} {part : Bool} {xs : List Site} :
    fact ∈ inventory l part xs ↔ ∃ i ∈ xs, fact ∈ collect l part i := List.mem_flatMap
#print axioms append
#print axioms collected
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

open Projected.Working

variable (l : Rewrite.Layout)

def Protocol (xs : List Fact) (o : Nat) :=
  .stop ∉ xs ∧ .blocked o ∉ xs

def dense (xs : List Fact) (o : Nat) :=
  !xs.contains .stop && xs.contains (.denseCopy o) &&
    denseTarget (xs.contains (.blocked o)) (xs.contains (.sparseStore o))
      (xs.contains (.sparseCopy o))

def sparse (xs : List Fact) (o : Nat) :=
  !xs.contains .stop && xs.contains (.sparseCopy o) &&
    sparseTarget (xs.contains (.blocked o)) (xs.contains (.dense o))
      (xs.contains (.sparseStore o))

theorem dense_iff (xs : List Fact) (o : Nat) :
    dense xs o ↔ Protocol xs o ∧ .denseCopy o ∈ xs ∧ .sparseStore o ∉ xs ∧ .sparseCopy o ∉ xs := by
  simp [dense,denseTarget,Protocol,and_assoc,and_left_comm,and_comm]

theorem sparse_iff (xs : List Fact) (o : Nat) :
    sparse xs o ↔ Protocol xs o ∧ .sparseCopy o ∈ xs ∧ .dense o ∉ xs ∧ .sparseStore o ∈ xs := by
  simp [sparse,sparseTarget,Protocol,and_assoc,and_left_comm]

theorem exclusive (xs : List Fact) (o : Nat) (d : dense xs o) : sparse xs o = false := by
  exact Bool.eq_false_iff.mpr fun s => ((dense_iff _ _).mp d).2.2.2 ((sparse_iff _ _).mp s).2.1

theorem dense_mem {part : Bool} {xs : List Site} {s : Site} (mem : s ∈ xs)
    (d : dense (inventory l part xs) o) :
    Protocol (collect l part s) o ∧ .sparseStore o ∉ collect l part s ∧
      .sparseCopy o ∉ collect l part s := by
  have sub : collect l part s ⊆ inventory l part xs :=
    fun _ m => (collected l).mpr ⟨s,mem,m⟩
  obtain ⟨⟨stop,blocked⟩,_,store,copy⟩ := (dense_iff _ _).mp d
  exact ⟨⟨fun m => stop (sub m),fun m => blocked (sub m)⟩,
    fun m => store (sub m),fun m => copy (sub m)⟩

theorem sparse_mem {part : Bool} {xs : List Site} {s : Site} (mem : s ∈ xs)
    (d : sparse (inventory l part xs) o) :
    Protocol (collect l part s) o ∧ .dense o ∉ collect l part s := by
  have sub : collect l part s ⊆ inventory l part xs :=
    fun _ m => (collected l).mpr ⟨s,mem,m⟩
  obtain ⟨⟨stop,blocked⟩,_,exclude,_⟩ := (sparse_iff _ _).mp d
  exact ⟨⟨fun m => stop (sub m),fun m => blocked (sub m)⟩,fun m => exclude (sub m)⟩
#print axioms dense_iff
#print axioms sparse_iff
#print axioms exclusive
#print axioms dense_mem
#print axioms sparse_mem
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

open Projected.Working

/-- Each map discards any object with an old-value hazard. Only the
    dense map uses the second worklist. -/
structure Analysis where
  pending : List Hazards.Interval
  undefined : List Hazards.Interval

structure Direct where
  dense : Nat → Bool
  sparse : Nat → Bool

def targets (xs : List Fact) (h : Analysis) : Direct where
  dense a := dense xs a && eligible (Undefined.contains h.pending a) (Undefined.contains h.undefined a)
  sparse a := sparse xs a && !Undefined.contains h.pending a

def selected (l : Rewrite.Layout) (part : Bool) (xs : List Site) (h : Analysis) :=
  targets (inventory l part xs) h

theorem dense_target {xs : List Fact} {h : Analysis} :
    (targets xs h).dense o ↔ dense xs o ∧
      Undefined.contains h.pending o = false ∧ Undefined.contains h.undefined o = false := by
  simp [targets,working_eligible,Projected.can_redirect]

theorem sparse_target {xs : List Fact} {h : Analysis} :
    (targets xs h).sparse o ↔ sparse xs o ∧ Undefined.contains h.pending o = false := by
  simp [targets]

theorem one_map {xs : List Fact} {h : Analysis}
    (d : (targets xs h).dense o) : (targets xs h).sparse o = false := by
  exact Bool.eq_false_iff.mpr fun s =>
    Bool.false_ne_true ((exclusive xs o (dense_target.mp d).1).symm.trans (sparse_target.mp s).1)

variable (l : Rewrite.Layout) (d : Direct)

def dropCopy (a b : Nat) :=
  let fromRegion := Rewrite.region l a
  let toRegion := Rewrite.region l b
  let key := l.object a
  if fromRegion == .stable && toRegion == .working && d.dense key then !keepSeed
  else if fromRegion == .working && toRegion == .stable && d.dense key then !keepPublish
  else if fromRegion == .sparse && toRegion == .stable && d.sparse key then !keepFlush
  else false

def redirect (store : Bool) (a : Nat) :=
  let r := Rewrite.region l a
  if (r == .working && d.dense (l.object a)) ||
      (store && redirectSparse r && d.sparse (l.object a)) then
    l.canonical (l.object a)
  else a

def edit : Site → Option Site
  | .commit a b k n tr => if dropCopy l d a b then none else some (.commit a b k n tr)
  | .load a k n => some (.load (redirect l d false a) k n)
  | .store a k n tr sites =>
    if redirectSparse (Rewrite.region l a) && !keepStore then none
    else some (.store (redirect l d true a) k n tr sites)
  | s => some s

def publish (s : Site) (o : Nat) :=
  match s with
  | .commit a b .. => l.stable b && l.object a == o
  | _ => false

def survives (xs : List Site) (o : Nat) :=
  (xs.filterMap (edit l d)).any fun s => publish l s o
#print axioms dense_target
#print axioms sparse_target
#print axioms one_map
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

variable (l : Rewrite.Layout) (d : Direct)

theorem remains {xs : List Site} :
    survives l d xs o ↔ ∃ a b k n tr, .commit a b k n tr ∈ xs ∧
      l.stable b ∧ l.object a = o ∧ dropCopy l d a b = false := by
  constructor
  · intro h
    obtain ⟨s,mem,hit⟩ := List.any_eq_true.mp h
    obtain ⟨i,m,found⟩ := List.mem_filterMap.mp mem
    obtain ⟨a,b,k,n,tr,rfl,dst,eq⟩ :
        ∃ a b k n tr, s = .commit a b k n tr ∧ l.stable b ∧ l.object a = o := by
      cases s <;> try contradiction
      case commit =>
        obtain ⟨dst,h⟩ := Bool.and_eq_true_iff.mp hit
        exact ⟨_,_,_,_,_,rfl,dst,beq_iff_eq.mp h⟩
    cases i <;> simp [edit] at found
    rcases found with ⟨clear,rfl,rfl,rfl,rfl,rfl⟩
    exact ⟨_,_,_,_,_,m,dst,eq,clear⟩
  · rintro ⟨a,b,k,n,tr,m,dst,eq,off⟩
    exact List.any_eq_true.mpr ⟨.commit a b k n tr,List.mem_filterMap.mpr
      ⟨_,m,by simp [edit,off]⟩,by simp [publish,dst,eq]⟩

theorem stable_region (h : l.stable b) : Rewrite.region l b = .stable := by
  obtain ⟨hw,hs⟩ := Bool.or_eq_false_iff.mp (EventGraph.exclusive_region l.toGraph h)
  simp [Rewrite.region,hw,hs,h]

theorem dropped (h : l.stable b) :
    dropCopy l d a b ↔ (l.working a ∧ d.dense (l.object a)) ∨
      (l.sparse a ∧ d.sparse (l.object a)) := by
  rw [dropCopy,stable_region l h]
  by_cases s : l.sparse a
  · have w := (l.separate a s).1
    simp [Rewrite.region,w,s,Projected.Working.keepFlush]
  · cases w : l.working a <;> cases c : l.stable a <;>
      simp [Rewrite.region,w,c,s,Projected.Working.keepPublish]

theorem removed {xs : List Site} {k : Offset} {tr : Bool}
    (m : .commit a b k n tr ∈ xs) (dst : l.stable b)
    (absent : survives l d xs (l.object a) = false) :
    (l.working a ∧ d.dense (l.object a)) ∨ (l.sparse a ∧ d.sparse (l.object a)) := by
  apply (dropped l d dst).mp
  cases e : dropCopy l d a b
  · exact False.elim (Bool.false_ne_true (absent.symm.trans ((remains l d).mpr
      ⟨_,_,_,_,_,m,dst,rfl,e⟩)))
  · rfl
#print axioms remains
#print axioms stable_region
#print axioms dropped
#print axioms removed
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

variable (l : Rewrite.Layout) {part tr : Bool} {off : Offset}

theorem classified (dst : l.stable b)
    (allowed : .blocked (l.object a) ∉ collect l part (.commit a b off n tr)) :
    l.object a = l.object b ∧ tr = false ∧ off.constant.isSome ∧
      ((l.working a ∧ .dense (l.object a) ∈ collect l part (.commit a b off n tr)) ∨
       (l.sparse a ∧ .sparseCopy (l.object a) ∈ collect l part (.commit a b off n tr))) := by
  have good : .blocked (l.object a) ∉ commit l part a b off tr :=
    fun m => allowed (List.mem_append_right _ m)
  have ok : ¬(Projected.Working.foreign (l.object a) (l.object b) || tr ||
      off.constant.isNone) = true := by
    intro bad
    simp [commit,bad] at good
  obtain ⟨⟨same,empty⟩,static⟩ := show
      (l.object a = l.object b ∧ tr = false) ∧ off.constant.isSome = true from by
    simpa [Projected.Working.foreign,Option.isSome_iff_ne_none] using ok
  refine ⟨same,empty,static,?_⟩
  simp only [collect,commit,if_neg ok,stable_region l dst] at good ⊢
  unfold Rewrite.region at good ⊢
  cases hw : l.working a
  · rw [hw] at good
    cases hs : l.sparse a
    · rw [hs] at good
      cases h : l.stable a <;> simp [h,Projected.Working.seed] at good
    · rw [hs] at good
      by_cases yes : part = false ∧ off.start
      · simp [yes.1,yes.2,Projected.Working.flush]
      · simp [Projected.Working.flush,yes] at good
  · simp [Projected.Working.publish]

theorem rewritten {xs : List Site} {h : Analysis} (dst : l.stable b)
    (mem : .commit a b off n tr ∈ xs)
    (target : (selected l part xs h).dense (l.object a) ∨
      (selected l part xs h).sparse (l.object a)) :
    dropCopy l (selected l part xs h) a b := by
  rw [dropped l _ dst]
  rcases target with dense|sparse
  · obtain ⟨ok,_,exclude⟩ := dense_mem l mem (dense_target.mp dense).1
    rcases (classified l dst ok.2).2.2.2 with hw|hs
    · exact .inl ⟨hw.1,dense⟩
    · exact False.elim (exclude hs.2)
  · obtain ⟨ok,exclude⟩ := sparse_mem l mem (sparse_target.mp sparse).1
    rcases (classified l dst ok.2).2.2.2 with hw|hs
    · exact False.elim (exclude hw.2)
    · exact .inr ⟨hs.1,sparse⟩
#print axioms classified
#print axioms rewritten
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

variable (l : Rewrite.Layout) {xs : List Site} {part tr : Bool} {off : Offset} {h : Analysis}

/-- This is the subtraction performed after the sequential trial: use
    the source object of each residual Commit to STABLE. The equivalence
    requires an original publication, guaranteed by the candidate test. -/
theorem subtraction (dst : l.stable b) (mem : .commit a b off n tr ∈ xs) :
    survives l (selected l part xs h) xs (l.object a) = false ↔
    (selected l part xs h).dense (l.object a) ∨ (selected l part xs h).sparse (l.object a) := by
  constructor
  · intro absent
    exact (removed l _ mem dst absent).imp And.right And.right
  · intro target
    apply Bool.eq_false_iff.mpr
    intro present
    obtain ⟨src,dst,k,n,tr,m,stable,same,off⟩ := (remains l _).mp present
    rw [← same] at target
    exact Bool.false_ne_true (off.symm.trans (rewritten l stable m target))

theorem dense_iff_absent (hw : l.working a) (dst : l.stable b)
    (mem : .commit a b off n tr ∈ xs) :
    survives l (selected l part xs h) xs (l.object a) = false ↔
    dense (inventory l part xs) (l.object a) ∧
      Undefined.contains h.pending (l.object a) = false ∧
      Undefined.contains h.undefined (l.object a) = false := by
  constructor
  · intro absent
    rcases removed l _ mem dst absent with w|s
    · exact dense_target.mp w.2
    · exact False.elim (Bool.false_ne_true ((l.separate _ s.1).1.symm.trans hw))
  · intro yes
    exact (subtraction l dst mem).mpr (.inl (dense_target.mpr yes))

theorem sparse_iff_absent (hs : l.sparse a) (dst : l.stable b)
    (mem : .commit a b off n tr ∈ xs) :
    survives l (selected l part xs h) xs (l.object a) = false ↔
    sparse (inventory l part xs) (l.object a) ∧
      Undefined.contains h.pending (l.object a) = false := by
  constructor
  · intro absent
    rcases removed l _ mem dst absent with w|s
    · exact False.elim (Bool.false_ne_true ((l.separate _ hs).1.symm.trans w.1))
    · exact sparse_target.mp s.2
  · intro yes
    exact (subtraction l dst mem).mpr (.inr (sparse_target.mpr yes))
#print axioms subtraction
#print axioms dense_iff_absent
#print axioms sparse_iff_absent
end Optimizer.Sir.Execution.Parallel.Targets

namespace Optimizer.Sir.Execution.Parallel.Targets
open Projected.Lanes.Edit (Region)
variable {w : Nat → Nat} {a b k n o : Nat}

private def layout : Rewrite.Layout where
  object _ := 7
  working x := x == 1
  sparse x := x == 2
  stable x := x == 0
  canonical _ := 0
  limit := 127
  distinct := by intro x; simp_all
  separate := by intro x; simp_all
  already := by intro x; simp_all
  to_stable := by intro x; rfl
  to_object := by intro x; rfl

private def denseSites : List Site :=
  [.store 1 (.packed 0) 16 false false,.commit 1 0 (.exact 0) 16 false]

private def sparseSites : List Site :=
  [.store 2 .indexed 8 false false,.commit 2 0 (.exact 0) 64 false]

private def hazard : List Hazards.Interval := [⟨7,5,7⟩]

private def remainsAt (xs : List Site) (part := false)
    (h : Analysis := ⟨[],[]⟩) :=
  survives layout (selected layout part xs h) xs 7

#guard !(remainsAt denseSites)
#guard !(remainsAt sparseSites)
#guard remainsAt (denseSites ++ sparseSites)
#guard remainsAt sparseSites true
#guard remainsAt denseSites false ⟨hazard,[]⟩
#guard remainsAt denseSites false ⟨[],hazard⟩
#guard remainsAt (denseSites ++ [.effect none])
#guard remainsAt (denseSites ++ [.effect (some ⟨[1],[]⟩)])
#guard remainsAt (denseSites ++ [.effect (some ⟨[],[0]⟩)])
#guard remainsAt (denseSites ++ [.store 1 (.packed 116) 12 false false])
#guard remainsAt (denseSites ++ [.commit 0 1 .indexed 8 false])
#guard remainsAt (denseSites ++ [.commit 1 0 (.exact 0) 8 true])
#guard remainsAt (sparseSites ++ [.load 2 (.exact 0) 8])
#guard remainsAt [.store 2 .indexed 8 false false,.commit 2 0 (.packed 0) 64 false]
end Optimizer.Sir.Execution.Parallel.Targets
