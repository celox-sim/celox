import SirLaneGuard

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

/-- None denotes unknown state. A call contributes the concatenation of
    its read and write sets. The summary is local to each annotated unit. -/
abbrev Effects := (a : Annotated) → Instruction a.unit.code.width → Option (List Nat)

def direct : Instruction w → List Nat
  | .load _ a _ | .store a .. | .observedStore a .. => [a]
  | .commit a b .. => [a,b]
  | _ => []

def indirect (summary : Instruction w → Option (List Nat)) (i : Instruction w) :=
  if (direct i).isEmpty then (summary i).getD [] else []

def code (u : FiniteUnit) := u.rows fun _ b => b.instructions

theorem contains {u : FiniteUnit} {pc b} (h : u.code.blocks pc = some b)
    {i} (m : i ∈ b.instructions) : i ∈ code u :=
  FiniteUnit.rows_subset h _ m

theorem occurrence (u : FiniteUnit) {i} (m : i ∈ code u) :
    ∃ pc b, u.code.blocks pc = some b ∧ i ∈ b.instructions := by
  obtain ⟨pc,_,here⟩ := List.mem_flatMap.mp m
  cases hb : u.code.blocks pc with
  | none => simp [hb] at here
  | some b => exact ⟨pc,b,hb,by simpa [hb] using here⟩

variable (l : EventGraph.Layout) (f : Effects)

def unknownState (a : Annotated) :=
  (code a.unit).any fun i => opaqueLane (f a i).isNone

def keys (a : Annotated) :=
  ((code a.unit).flatMap fun i => (direct i ++ indirect (f a) i).map l.object).eraseDups

def touches (obj : Nat) (a : Lane Annotated) := decide (obj ∈ keys l f a.unit)

def directUsers (obj : Nat) (a : Lane Annotated) :=
  (code a.unit.unit).any fun i =>
    (direct i).any fun r => EventGraph.staged l r && l.object r == obj

def called (obj : Nat) (a : Lane Annotated) :=
  (code a.unit.unit).any fun i =>
    (indirect (f a.unit) i).any fun r => EventGraph.staged l r && l.object r == obj

theorem touches_iff (obj : Nat) (a : Lane Annotated) :
    touches l f obj a ↔ ∃ i ∈ code a.unit.unit, ∃ r ∈ direct i ++ indirect (f a.unit) i,
      l.object r = obj := by
  simp only [touches,decide_eq_true_eq,keys,List.mem_eraseDups,List.mem_flatMap,List.mem_map]

theorem direct_access {obj : Nat} {a : Lane Annotated} {i r}
    (hit : i ∈ code a.unit.unit) (mem : r ∈ direct i) (same : l.object r = obj) :
    touches l f obj a :=
  (touches_iff l f _ a).mpr ⟨i,hit,r,List.mem_append_left _ mem,same⟩

theorem call_access {obj : Nat} {a : Lane Annotated} {i r}
    (hit : i ∈ code a.unit.unit) (mem : r ∈ indirect (f a.unit) i) (same : l.object r = obj) :
    touches l f obj a :=
  (touches_iff l f _ a).mpr ⟨i,hit,r,List.mem_append_right _ mem,same⟩
#print axioms contains
#print axioms occurrence
#print axioms touches_iff
#print axioms direct_access
#print axioms call_access
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

/-- One column of last_evaluation. The first component is the next
    enumerate index and the second is the current map entry. -/
def save (acc : Nat × Option Nat) (present : Bool) :=
  (acc.1 + 1, if present then some acc.1 else acc.2)

def lastEvaluation (xs : List Bool) := (xs.foldl save (0,none)).2

theorem last_fold (xs : List Bool) (i : Nat) (before : Option Nat) :
    (xs.foldl save (i,before)).2 =
      match last? xs with
      | none => before
      | some k => some (i+k) := by
  induction xs generalizing i before with
  | nil => rfl
  | cons x xs ih =>
    simp only [List.foldl_cons,save,ih]
    cases h : last? xs <;> cases x <;> simp [last?,h,Nat.add_assoc,Nat.add_comm 1]

theorem last_eq (xs : List Bool) : lastEvaluation xs = last? xs := by
  rw [lastEvaluation,last_fold]
  cases last? xs <;> simp

theorem last_at (xs : List Bool) (i : Nat) :
    atIndex (lastEvaluation xs) i ↔ xs[i]? = some true ∧ true ∉ xs.drop (i+1) := by
  rw [last_eq]
  simp only [atIndex,beq_iff_eq]
  induction xs generalizing i with
  | nil => simp [last?]
  | cons x xs ih =>
    cases i with
    | zero =>
      rw [List.drop_succ_cons,List.drop_zero,← no_last]
      cases h : last? xs <;> cases x <;> simp [last?,h]
    | succ i =>
      rw [List.getElem?_cons_succ,List.drop_succ_cons,← ih]
      cases h : last? xs <;> cases x <;> simp [last?,h]
#print axioms last_fold
#print axioms last_eq
#print axioms last_at
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

/-- There is no entry until the first visit. Each boolean records set
    membership once, regardless of the number of accesses in that unit or pair. -/
def bump (step : Nat → Nat) (v : Option Nat) (hit : Bool) :=
  if hit then some (step (v.getD 0)) else v

def applications (xs : List Bool) := xs.foldl (bump addApplication) none

def users (xs : List Bool) := xs.foldl (bump addStaged) none

theorem count_fold (xs : List Bool) (start : Option Nat) :
    xs.foldl (bump addApplication) start =
      if xs.countP id = 0 then start else some (start.getD 0 + xs.countP id) := by
  induction xs generalizing start with
  | nil => rfl
  | cons x xs ih =>
    cases x
    · simp [bump,ih]
    · rw [List.foldl_cons,ih]
      cases h : xs.countP id <;> simp [bump,addApplication,h] <;> omega

theorem one_application (xs : List Bool) :
    uniqueCount (applications xs) ↔ xs.countP id = 1 := by
  rw [applications,count_fold]
  cases xs.countP id <;> simp [uniqueCount,countRequired]

theorem one_pair (xs : List Bool) :
    solePair (users xs) ↔ xs.countP id = 1 := one_application xs

theorem unshared {xs ys : List Bool} (len : xs.length = ys.length)
    (none : true ∉ List.zipWith (· || ·) xs ys) : true ∉ xs ∧ true ∉ ys := by
  induction xs generalizing ys with
  | nil => cases ys <;> simp_all
  | cons x xs ih =>
    cases ys with
    | nil => simp at len
    | cons y ys =>
      simp only [List.length_cons,Nat.succ.injEq] at len
      simp only [List.zipWith_cons_cons,List.mem_cons,not_or] at none
      obtain ⟨left,right⟩ := ih len none.2
      cases x <;> cases y <;> simp_all

theorem unique_at (xs : List Bool) (i : Nat) (hit : xs[i]? = some true)
    (once : uniqueCount (applications xs)) :
    true ∉ xs.take i ∧ true ∉ xs.drop (i+1) := by
  have count := (one_application xs).mp once
  obtain ⟨lt,eq⟩ := List.getElem?_eq_some_iff.mp hit
  have split := List.take_append_drop i xs
  rw [List.drop_eq_getElem_cons lt,eq] at split
  rw [← split,List.countP_append,List.countP_cons] at count
  simp only [id_eq,↓reduceIte] at count
  have none : ∀ ys : List Bool, ys.countP id = 0 → true ∉ ys := by
    intro ys empty
    simpa [List.countP_eq_zero] using empty
  exact ⟨none _ (by omega),none _ (by omega)⟩
#print axioms count_fold
#print axioms one_application
#print axioms one_pair
#print axioms unshared
#print axioms unique_at
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

def part (k : Kernel α) : Part → List (Lane α)
  | .evaluations => k.evaluations
  | .applications => k.applications
  | .observe => []

variable (l : EventGraph.Layout) (f : Effects) (obj : Nat)
variable (k : Kernel Annotated) (i : Nat)

def publication : Instruction w → Bool
  | .commit a b offset _ triggers =>
    staticOffset offset && EventGraph.staged l a && stableTarget (l.stable b) &&
    sameObject (l.object a) (l.object b) && triggers.isEmpty && l.object a == obj
  | _ => false

def publishes (a : Lane Annotated) :=
  (code a.unit.unit).any (publication l obj)

theorem publisher (a : Lane Annotated) (h : publishes l obj a) :
    touches l f obj a ∧ directUsers l obj a := by
  obtain ⟨ins,m,pub⟩ := List.any_eq_true.mp h
  cases ins <;> try contradiction
  case commit x y offset width tr =>
    simp only [publication,Bool.and_eq_true,beq_iff_eq] at pub
    exact ⟨direct_access l f m (r := x) List.mem_cons_self pub.2,
      List.any_eq_true.mpr ⟨_,m,List.any_eq_true.mpr ⟨x,List.mem_cons_self,
        Bool.and_eq_true_iff.mpr ⟨pub.1.1.1.1.2,beq_iff_eq.mpr pub.2⟩⟩⟩⟩

def known := !(k.units.any fun a => unknownState f a.unit)

/-- Membership is deduplicated across evaluation and application.
    The publishing application alone suffices to mark this pair. -/
def stagedPairs :=
  List.zipWith (· || ·) ((part k scanLeft).map (directUsers l obj))
    ((part k scanRight).map (directUsers l obj))

def allowed :=
  atIndex (lastEvaluation (k.evaluations.map (touches l f obj))) i &&
  uniqueCount (applications (k.applications.map (touches l f obj))) &&
  !(k.units.any (called l f obj)) && solePair (users (stagedPairs l obj k))

def candidate :=
  inWindow k i && known f k &&
    (part k right)[i]?.any (publishes l obj) && allowed l f obj k i

theorem conditions (h : candidate l f obj k i) :
    inWindow k i ∧ known f k ∧
    (∃ a, k.applications[i]? = some a ∧ publishes l obj a) ∧
    atIndex (lastEvaluation (k.evaluations.map (touches l f obj))) i ∧
    uniqueCount (applications (k.applications.map (touches l f obj))) ∧
    k.units.any (called l f obj) = false ∧
    solePair (users (stagedPairs l obj k)) := by
  simp only [candidate,right,part,allowed,Bool.and_eq_true,Bool.not_eq_true',
    and_assoc] at h
  obtain ⟨range,ok,pub,other⟩ := h
  refine ⟨range,ok,?_,other⟩
  cases hx : k.applications[i]? <;> rw [hx] at pub
  · contradiction
  · exact ⟨_,rfl,pub⟩
#print axioms publisher
#print axioms conditions
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

variable (l : EventGraph.Layout) (f : Effects) (obj : Nat)
variable (k : Kernel Annotated) (i : Nat) (chosen : candidate l f obj k i)

include chosen

theorem sides :
    (∃ a, k.evaluations[i]? = some a ∧ touches l f obj a) ∧
    (∃ a, k.applications[i]? = some a ∧ publishes l obj a) ∧
    (∀ a ∈ k.evaluations.drop (i+1), touches l f obj a = false) ∧
    (∀ a ∈ k.applications.take i ++ k.applications.drop (i+1), touches l f obj a = false) := by
  obtain ⟨_,_,pub,last,once,_⟩ := conditions l f obj k i chosen
  obtain ⟨a,h,p⟩ := pub
  obtain ⟨ev,es⟩ := (last_at _ _).mp last
  have app : (k.applications.map (touches l f obj))[i]? = some true := by
    simp [h,(publisher l f obj a p).1]
  obtain ⟨ps,rest⟩ := unique_at _ i app once
  simp only [← List.map_take,← List.map_drop,List.mem_map,not_exists,not_and,
    Bool.not_eq_true] at es ps rest
  refine ⟨?_,⟨a,h,p⟩,es,?_⟩
  · simpa [Option.map_eq_some_iff] using ev
  · intro b member
    exact (List.mem_append.mp member).elim (ps b) (rest b)

theorem exclusive :
    (∀ a ∈ k.units, called l f obj a = false) ∧
    ∀ a ∈ k.evaluations.take i ++ k.evaluations.drop (i+1) ++
      k.applications.take i ++ k.applications.drop (i+1), directUsers l obj a = false := by
  obtain ⟨window,_,⟨app,pos,pub⟩,_,_,calls,total⟩ := conditions l f obj k i chosen
  refine ⟨by simpa using calls,?_⟩
  have len := ((inWindow_iff k i).mp window).1
  obtain ⟨⟨ev,atEv,_⟩,_⟩ := sides l f obj k i chosen
  have hit : (stagedPairs l obj k)[i]? = some true := by
    simp [stagedPairs,scanLeft,scanRight,part,List.getElem?_zipWith,pos,atEv,
      (publisher l f obj app pub).2]
  have once := (one_application _).mpr ((one_pair _).mp total)
  obtain ⟨left,right⟩ := unique_at _ i hit once
  simp only [stagedPairs,scanLeft,scanRight,part,List.take_zipWith,List.drop_zipWith] at left right
  obtain ⟨eBefore,aBefore⟩ := unshared (by simp [len]) left
  obtain ⟨eAfter,aAfter⟩ := unshared (by simp [len]) right
  simp only [← List.map_take,← List.map_drop,List.mem_map,not_exists,not_and,
    Bool.not_eq_true] at eBefore aBefore eAfter aAfter
  simp only [List.mem_append]
  grind

theorem isolated {a : Lane Annotated} (mem : a ∈ between k i) :
    canFail a.unit = false ∧ touches l f obj a = false := by
  have clear := ((inWindow_iff k i).mp (conditions l f obj k i chosen).1).2.2 a mem
  obtain ⟨_,_,es,ps⟩ := sides l f obj k i chosen
  exact ⟨clear,(List.mem_append.mp mem).elim (es a)
    (fun m => ps a (List.mem_append_left _ m))⟩

theorem no_unknown {a : Lane Annotated} (mem : a ∈ k.units)
    {inst} (occurs : inst ∈ code a.unit.unit) : ∃ xs, f a.unit inst = some xs := by
  have ok : k.units.any (fun a => unknownState f a.unit) = false := by
    simpa [known] using (conditions l f obj k i chosen).2.1
  cases h : f a.unit inst with
  | some xs => exact ⟨xs,rfl⟩
  | none =>
    have stop : unknownState f a.unit :=
      List.any_eq_true.mpr ⟨_,occurs,by simp [opaqueLane,h]⟩
    exact False.elim (Bool.false_ne_true
      (ok.symm.trans (List.any_eq_true.mpr ⟨_,mem,stop⟩)))
#print axioms sides
#print axioms exclusive
#print axioms isolated
#print axioms no_unknown
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

open Visibility

/-- Contract for the opaque part of the instruction model. The concrete
    set returned by opaque_accessed_objects must include every location
    that can affect the result and every modified location. -/
structure Summary (i : Instruction w) (rs : List Nat) : Prop where
  reads : ∀ four sign (s t : Frame w), s.regs = t.regs →
    (∀ a ∈ rs, s.world a = t.world a) →
      Match (fun a _ => a ∈ rs) (execute four sign i s) (execute four sign i t)
  writes : ∀ four sign (s : Frame w) a, a ∉ rs →
    (execute four sign i s).2.1.world a = s.world a

def Sound (f : Effects) (a : Annotated) :=
  ∀ i ∈ code a.unit, Visibility.reads i = .all → ∀ rs, f a i = some rs → Summary i rs

def outside (l : EventGraph.Layout) (d : Nat → Prop) : Live :=
  fun r _ => ¬ d (l.object r)

def inside (l : EventGraph.Layout) (d : Nat → Prop) : Live :=
  fun r _ => d (l.object r)

theorem from_summary {i : Instruction w} {rs : List Nat} (sum : Summary i rs)
    {v : Live} (visible : ∀ r ∈ rs, ∀ j, v r j) (sg : Nat → Bool)
    {s t : Frame w} (eq : Agree v s t) :
    Match v (execute four sg i s) (execute four sg i t) := by
  have matchSet := sum.reads four sg s t eq.regs fun r m => funext fun j => eq.world r j (visible r m j)
  refine ⟨matchSet.events,matchSet.status,matchSet.frame.regs,?_⟩
  intro r j vis
  by_cases m : r ∈ rs
  · exact matchSet.frame.world r j m
  · rw [sum.writes four sg s r m,sum.writes four sg t r m]
    exact eq.world r j vis

theorem no_direct {i : Instruction w} (unknown : Visibility.reads i = .all) : direct i = [] := by
  cases i <;> try rfl
  all_goals simp [Visibility.reads] at unknown
  split at unknown <;> contradiction

theorem allowed_reads {i : Instruction w} {v : Live}
    (visible : ∀ r ∈ direct i, ∀ j, v r j) (known : Visibility.reads i ≠ .all) :
    Allowed v (Visibility.reads i) := by
  cases i with
  | load d a k => exact fun j _ _ => visible a List.mem_cons_self j
  | commit a b k n triggers => exact fun j _ _ => visible a List.mem_cons_self j
  | observedStore a =>
    unfold Visibility.reads
    split
    · exact visible a List.mem_cons_self
    · trivial
  | localOp op =>
    cases op <;> try trivial
    case other e =>
      cases e <;> first | contradiction | trivial
  | _ => first | contradiction | trivial
#print axioms from_summary
#print axioms no_direct
#print axioms allowed_reads
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

open Visibility

theorem preserved {i : Instruction w} {r : Nat} (absent : r ∉ direct i)
    (ordinary : Visibility.reads i ≠ .all) (sg : Nat → Bool) (s : Frame w) :
    (execute four sg i s).2.1.world r = s.world r := by
  cases i with
  | store | observedStore | commit =>
    simp [direct] at absent
    funext j
    simp [execute,store,absent]
  | localOp op =>
    cases op <;> try rfl
    case other e =>
      cases e <;> first | contradiction | rfl
  | _ => first | contradiction | rfl

structure Independent (l : EventGraph.Layout) (d : Nat → Prop)
    (exec : Frame w → Outcome w) : Prop where
  same : ∀ {s t}, Agree (outside l d) s t → Match (outside l d) (exec s) (exec t)
  fixed : ∀ s, Same (inside l d) (exec s).2.1.world s.world

variable {l : EventGraph.Layout} {d : Nat → Prop}

theorem ordinary {i : Instruction w} (sg : Nat → Bool)
    (visible : ∀ r ∈ direct i, ¬ d (l.object r)) (ok : Visibility.reads i ≠ .all) :
    Independent l d (execute four sg i) := by
  refine ⟨fun h => execute_same _ _ _ h (allowed_reads (fun r m _ => visible r m) ok),?_⟩
  intro s r j watched
  rw [preserved (fun mem => visible r mem watched) ok sg s]

theorem summarized {i : Instruction w} (sg : Nat → Bool)
    {rs : List Nat} (sum : Summary i rs) (visible : ∀ r ∈ rs, ¬ d (l.object r)) :
    Independent l d (execute four sg i) := by
  refine ⟨fun h => from_summary sum (fun r m _ => visible r m) sg h,?_⟩
  intro s r j watched
  rw [sum.writes _ _ _ r (fun m => visible r m watched)]

theorem sequence (sg : Nat → Bool) (xs : List (Instruction w))
    (locality : ∀ i ∈ xs, Independent l d (execute four sg i)) :
    Independent l d (body four sg xs) := by
  induction xs with
  | nil => exact ⟨fun h => ⟨rfl,rfl,h⟩,fun _ _ _ _ => rfl⟩
  | cons i xs ih =>
    have head := locality _ List.mem_cons_self
    have tail := ih fun j h => locality j (List.mem_cons_of_mem _ h)
    constructor
    · intro s t h
      obtain ⟨ev,status,link⟩ := head.same h
      simp only [body,ev,status]
      cases (execute four sg i t).2.2 with
      | some => exact ⟨rfl,rfl,link⟩
      | none =>
        obtain ⟨trace,result,fin⟩ := tail.same link
        exact ⟨by simp only [trace],result,fin⟩
    · intro s r j m
      simp only [body]
      cases (execute four sg i s).2.2 with
      | some => exact head.fixed s r j m
      | none =>
        exact (tail.fixed (execute four sg i s).2.1 r j m).trans (head.fixed s r j m)
#print axioms preserved
#print axioms ordinary
#print axioms summarized
#print axioms sequence
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

variable (l : EventGraph.Layout) (f : Effects)
variable (k : Kernel Annotated) (i : Nat) (d : Nat → Prop)

/-- The final filter can remove any number of candidates. All selected
    objects must satisfy the guards of this very pair. -/
structure Chosen : Prop where
  nonempty : ∃ obj, d obj
  subset : ∀ obj, d obj → candidate l f obj k i

theorem in_kernel {a : Lane Annotated} (h : a ∈ between k i) : a ∈ k.units := by
  apply List.mem_append.mpr
  exact (List.mem_append.mp h).imp (fun m => List.mem_of_mem_drop m) (fun m => List.mem_of_mem_take m)

variable (pick : Chosen l f k i d) {a : Lane Annotated} (here : a ∈ between k i)
include pick here

theorem early (pc s) (path : Route a.unit four pc s) {status m}
    (stop : ((run a.unit four).runBlock pc s).2 = .exit status m) : status = .returned := by
  obtain ⟨obj,h⟩ := pick.nonempty
  exact between_exit k i (conditions l f _ k i (pick.subset obj h)).1 here path stop

theorem instruction (ok : Sound f a.unit) {inst} (occurs : inst ∈ code a.unit.unit) :
    Independent l d (execute four a.unit.unit.code.signed inst) := by
  have excluded (r : Nat) (used : touches l f (l.object r) a) : ¬ d (l.object r) := by
    intro mem
    have clear := (isolated l f _ k i (pick.subset _ mem) here).2
    exact Bool.false_ne_true (clear.symm.trans used)
  by_cases all : Visibility.reads inst = .all
  · obtain ⟨obj,h⟩ := pick.nonempty
    obtain ⟨rs,summary⟩ := no_unknown l f obj k i (pick.subset _ h) (in_kernel k i here) occurs
    refine summarized _ (ok _ occurs all _ summary) ?_
    intro r m
    exact excluded r (call_access l f occurs (r := r)
      (by simp [indirect,no_direct all,summary,m]) rfl)
  · exact ordinary _ (fun r m => excluded r (direct_access l f occurs m rfl)) all

theorem block (ok : Sound f a.unit) {pc b} (hit : a.unit.unit.code.blocks pc = some b) :
    Independent l d (body four a.unit.unit.code.signed b.instructions) :=
  sequence _ _ fun _ m => instruction l f k i d pick here ok (contains hit m)
#print axioms in_kernel
#print axioms early
#print axioms instruction
#print axioms block
end Optimizer.Sir.Execution.Parallel.Access

namespace Optimizer.Sir.Execution.Parallel.Access
open Optimization Projected.Lanes Projected.Lanes.Window
variable {α : Type} {w : Nat → Nat} {four : Bool}

open Visibility

variable (l : EventGraph.Layout) (d : Nat → Prop) (x y : Memory)

/-- Pin the two versions of the target objects to their respective
    inputs. Updates elsewhere remain visible and must agree. -/
def pinned (m n : Memory) :=
  Same (outside l d) m n ∧ Same (inside l d) m x ∧ Same (inside l d) n y

def rel (pc : Nat) (s : Frame w) (pc' : Nat) (t : Frame w) :=
  pc = pc' ∧ s.regs = t.regs ∧ pinned l d x y s.world t.world

theorem pinned.next {m n m' n'} (h : pinned l d x y m n)
    (same : Same (outside l d) m' n')
    (fixed : Same (inside l d) m' m) (fixed' : Same (inside l d) n' n) :
    pinned l d x y m' n' :=
  ⟨same,fun r j ok => (fixed r j ok).trans (h.2.1 _ _ ok),
    fun r j ok => (fixed' r j ok).trans (h.2.2 _ _ ok)⟩

theorem transfer_link {u : FiniteUnit} {pc b} (hit : u.code.blocks pc = some b)
    {s t : Frame u.code.width} (regs : s.regs = t.regs) (h : pinned l d x y s.world t.world) :
    ControlLink (pinned l d x y) (rel l d x y)
      (finish u.code b.term s) (finish u.code b.term t) := by
  have eq : choose b.term s = choose b.term t := by
    generalize b.term = k
    cases k <;> simp only [choose,regs]
  unfold finish
  rw [eq]
  cases picked : choose b.term t with
  | inr status => exact .exit _ h
  | inl e =>
    obtain ⟨toBlock,found,fit⟩ := FiniteUnit.target_block hit (choose_mem picked)
    have link : Agree (outside l d) s t := ⟨regs,h.1⟩
    obtain ⟨s',t',p,q,same⟩ := transfer_eq fit link link
    simp only [found,Option.bind_some,p,q]
    refine .go ⟨rfl,same.regs,?_⟩
    rw [Bypass.Plan.transfer_world p,Bypass.Plan.transfer_world q]
    exact h

variable (f : Effects) (k : Kernel Annotated) (i : Nat)

/-- Executing an intervening lane preserves both versions, including
    every bit of staged storage, and emits identical events on every step. -/
theorem unchanged (pick : Chosen l f k i d) {a : Lane Annotated}
    (here : a ∈ between k i) (ok : Sound f a.unit) :
    RelatedOn (pinned l d x y) (run a.unit four) (run a.unit four) := by
  refine ⟨rel l d x y,rfl,fun _ _ h _ => ⟨rfl,rfl,h⟩,?_⟩
  rintro pc s _ t ⟨rfl,regs,h⟩
  simp only [lower]
  cases hit : a.unit.unit.code.blocks pc with
  | none => exact ⟨rfl,.exit _ h⟩
  | some b =>
    have localStep := block (four := four) l f k i d pick here ok hit
    obtain ⟨events,status,frame⟩ := localStep.same (s := s) (t := t) ⟨regs,h.1⟩
    have next := pinned.next l d x y h frame.world (localStep.fixed s) (localStep.fixed t)
    simp only [events,status]
    refine ⟨trivial,?_⟩
    cases (body four a.unit.unit.code.signed b.instructions t).2.2 with
    | some => exact .exit _ next
    | none => exact transfer_link l d x y hit frame.regs next
#print axioms pinned.next
#print axioms transfer_link
#print axioms unchanged
end Optimizer.Sir.Execution.Parallel.Access
