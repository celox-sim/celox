import Projected
import SirDce
import SirSSA

/- Resolve collisions in the actual usize ID space, including wraparound.
   A finite table with fewer entries than representable IDs always has
   room for another register. -/
namespace Optimizer.Sir.Execution.Fresh
open Projected
variable {limit last n : Nat} {used : List Nat}

def search (limit : Nat) (used : List Nat) : Nat → Nat → Option Nat
  | 0, _ => none
  | n+1, last =>
    let r := nextId limit last
    if retryId (used.contains r) then search limit used n r else some r

def allocate (limit : Nat) (used : List Nat) (last : Nat) := search limit used limit last

inductive Returns (limit : Nat) (used : List Nat) : Nat → Nat → Prop where
  | done {p} (free : retryId (used.contains (nextId limit p)) = false) :
      Returns limit used p (nextId limit p)
  | retry {p r} (taken : retryId (used.contains (nextId limit p)))
      (tail : Returns limit used (nextId limit p) r) : Returns limit used p r

theorem hole (short : used.length < limit) : ∃ r < limit, r ∉ used := by
  induction limit generalizing used with
  | zero => omega
  | succ limit ih =>
    by_cases taken : limit ∈ used
    · have shorter := List.length_erase_of_mem taken
      have large : 0 < used.length := List.length_pos_of_mem taken
      obtain ⟨r, lt, free⟩ := ih (used := used.erase limit) (by omega)
      exact ⟨r, by omega, mt (List.mem_erase_of_ne (Nat.ne_of_lt lt)).mpr free⟩
    · exact ⟨limit, by omega, taken⟩

theorem successor (small : last < limit) :
    nextId limit last = if last+1 = limit then 0 else last+1 := by
  rw [next_id]
  split
  · rename_i eq; rw [eq, Nat.mod_self]
  · exact Nat.mod_eq_of_lt (by omega)

def distance (limit last target : Nat) :=
  if last < target then target - last else limit - last + target

theorem reachable {target : Nat} (small : last < limit) (bound : target < limit)
    (free : target ∉ used) (enough : distance limit last target ≤ n) :
    ∃ r, search limit used n last = some r ∧ Returns limit used last r := by
  induction n generalizing last with
  | zero => unfold distance at enough; split at enough <;> omega
  | succ n ih =>
    rw [search]
    split
    · rename_i hit
      have occupied : nextId limit last ∈ used := by
        simpa only [retry_id, List.contains_iff_mem] using hit
      have ne : nextId limit last ≠ target := fun eq => free (eq ▸ occupied)
      have small' : nextId limit last < limit := by rw [successor small]; split <;> omega
      have closer : distance limit (nextId limit last) target ≤ n := by
        rw [successor small] at ne ⊢
        unfold distance at enough ⊢
        split at ne <;> split at enough <;> split <;> split <;> omega
      obtain ⟨r, done, tail⟩ := ih small' closer
      exact ⟨r, done, .retry hit tail⟩
    · exact ⟨_, rfl, .done (by simp_all)⟩

theorem Returns.fresh {r : Nat} (h : Returns limit used last r) (positive : 0 < limit) :
    r < limit ∧ r ∉ used := by
  induction h with
  | done free =>
    rw [retry_id] at free
    exact ⟨by rw [next_id]; exact Nat.mod_lt _ positive, fun m => by simp [m] at free⟩
  | retry _ _ ih => exact ih

theorem correct (small : last < limit) (short : used.length < limit) :
    ∃ r, allocate limit used last = some r ∧ Returns limit used last r ∧ r < limit ∧ r ∉ used := by
  obtain ⟨hole, bound, free⟩ := hole short
  have enough : distance limit last hole ≤ limit := by unfold distance; split <;> omega
  obtain ⟨r, found, h⟩ := reachable small bound free enough
  exact ⟨_, found, h, h.fresh (by omega)⟩

theorem overflow : allocate (2^64) [0,2^64-1,1] (2^64-1) = some 2 := by decide +kernel

#print axioms hole
#print axioms successor
#print axioms reachable
#print axioms Returns.fresh
#print axioms correct
#print axioms overflow
end Optimizer.Sir.Execution.Fresh

/- Local instruction sequence changes that preserve the set of definitions
   and their availability. The proof lifts to every block, including blocks
   revisited by a back edge. -/
namespace Optimizer.Sir.Execution
open SSA

variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
abbrev Code (w : Nat → Nat) := List (Instruction w)

structure Change (four : Bool) (sg : Nat → Bool) (xs ys : Code w) : Prop where
  same : ∀ s, body four sg xs s = body four sg ys s
  defs : (written xs).Perm (written ys)
  valid : ∀ k a rest, defined k (xs ++ rest) a → defined k (ys ++ rest) a

namespace Change
variable {xs ys zs : Code w}

theorem refl (xs : Code w) : Change four sg xs xs :=
  ⟨fun _ => rfl, .refl _, fun _ _ _ => id⟩

theorem trans (first : Change four sg xs ys) (second : Change four sg ys zs) :
    Change four sg xs zs :=
  ⟨fun s => (first.same s).trans (second.same s), first.defs.trans second.defs,
    fun k a rest => second.valid k a rest ∘ first.valid k a rest⟩

theorem cons (i : Instruction w) (h : Change four sg xs ys) :
    Change four sg (i :: xs) (i :: ys) := by
  constructor
  · intro s; simp only [body, h.same]
  · simp only [written, List.filterMap_cons]
    split
    · exact h.defs
    · exact .cons _ h.defs
  · intro k a rest init
    exact ⟨init.1, h.valid _ _ _ init.2⟩

theorem append (h : Change four sg xs ys) (zs : Code w) :
    Change four sg (xs ++ zs) (ys ++ zs) := by
  constructor
  · intro s; simp only [body_append, h.same]
  · simp only [written, List.filterMap_append]
    exact h.defs.append_right _
  · intro k a rest
    rw [List.append_assoc, List.append_assoc]
    exact h.valid _ _ _

structure Rule (four : Bool) where
  rewrite : (u : ExecutionUnit) → Nat → Code u.width → Code u.width
  correct : ∀ u pc xs, Change four u.signed xs (rewrite u pc xs)

namespace Rule

variable (r : Rule four)

def unit (u : ExecutionUnit) : ExecutionUnit :=
  { u with blocks := fun pc => (u.blocks pc).map fun b =>
    { b with instructions := r.rewrite u pc b.instructions } }

def apply (u : FiniteUnit) : FiniteUnit where
  code := r.unit u.code
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨t, ht, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers pc t ht
  valid := by
    have same : layout (r.unit u.code) = layout u.code := by
      funext pc
      simp only [layout, unit, Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact u.valid

theorem finish_eq (u : ExecutionUnit) (k : Terminator) (s : Frame u.width) :
    finish (r.unit u) k s = finish u k s := by
  simp only [finish, unit]
  cases choose k s with
  | inr => rfl
  | inl e =>
    simp only
    cases u.blocks e.target with
    | none => rfl
    | some b =>
      simp only [Option.map_some, Option.bind_some]
      cases transfer s b.params e.args s <;> rfl

theorem lower_eq (u : ExecutionUnit) : lower four (r.unit u) = lower four u := by
  unfold lower
  congr 1
  · simp [signature, unit, Option.map_map, Function.comp_def]
  funext pc s
  simp only [finish_eq]
  simp only [unit]
  cases u.blocks pc with
  | none => rfl
  | some b =>
    simp only [Option.map_some, ← (r.correct u pc b.instructions).same]

private theorem edges_eq (u : FiniteUnit) : edges (r.apply u) = edges u := by
  funext pc
  simp [edges, apply, unit, Option.map_map, Function.comp_def]

private theorem sites_perm (u : FiniteUnit) : (sites u).Perm (sites (r.apply u)) := by
  unfold sites FiniteUnit.rows
  simp only [apply, unit, Option.map_map, Function.comp_def]
  apply List.Perm.append (.refl _)
  induction u.keys with
  | nil => exact .nil
  | cons pc _ ih =>
    apply List.Perm.append _ ih
    dsimp only
    cases u.code.blocks pc with
    | none => exact .refl _
    | some b => exact (r.correct u.code pc b.instructions).defs

theorem valid {u : FiniteUnit} (h : Valid u) : Valid (r.apply u) := by
  constructor
  · rw [edges_eq]; exact h.reachable
  · exact (r.sites_perm u).nodup h.unique
  · intro pc b hb
    simp only [apply, unit, Option.map_eq_some_iff] at hb
    obtain ⟨orig, ho, rfl⟩ := hb
    have prev := h.uses pc orig ho
    have same : available u pc orig.params = available (r.apply u) pc orig.params := by
      funext k
      apply propext
      simp only [available, dominates, edges_eq]
      simp only [apply, unit, Option.map_eq_some_iff]
      constructor
      · rintro (arg | ⟨src, b, hb, ne, dom, mem⟩)
        · exact .inl arg
        · exact .inr ⟨src, _, ⟨_, hb, rfl⟩, ne, dom,
            mem.imp_right (r.correct u.code src b.instructions).defs.mem_iff.mp⟩
      · rintro (arg | ⟨src, _, ⟨b, hb, rfl⟩, ne, dom, mem⟩)
        · exact .inl arg
        · exact .inr ⟨src, b, hb, ne, dom,
            mem.imp_right (r.correct u.code src b.instructions).defs.mem_iff.mpr⟩
    rw [same] at prev
    simpa using (r.correct u.code pc orig.instructions).valid orig.term _ []
      (by simpa using prev)

#print axioms trans
#print axioms cons
#print axioms append
#print axioms lower_eq
#print axioms valid
end Rule
end Change
end Optimizer.Sir.Execution

/- Keep exactly the memory bits needed across block, unit and request
   boundaries. Registers agree within a unit. -/
namespace Optimizer.Sir.Execution.Visibility

abbrev Live := Nat → Nat → Prop
def Same (v : Live) (m n : Memory) := ∀ a i, v a i → m a i = n a i

variable {v : Live} {m n : Memory} {w : Nat → Nat} {s t : Frame w}

structure Agree (v : Live) (s t : Frame w) : Prop where
  regs : s.regs = t.regs
  world : Same v s.world t.world

structure Match (v : Live) (a b : Outcome w) : Prop where
  events : a.1 = b.1
  status : a.2.2 = b.2.2
  frame : Agree v a.2.1 b.2.1

theorem Same.store (h : Same v m n) (a k size : Nat) (x : Nat → Cell) :
    Same v (Execution.store m a k size x) (Execution.store n a k size x) := by
  intro b j live
  simp only [Execution.store, h _ _ live]

theorem observes {V : Type} (view : Memory → V)
    (visible : ∀ m n, Same v m n → view m = view n) : Observes (Same v) view := by
  refine ⟨fun _ _ _ _ => rfl, ?_, fun {_ _} h => visible _ _ h⟩
  intro input m n h
  unfold Input.drive
  induction input.writes generalizing m n with
  | nil => exact h
  | cons i xs ih => exact ih (h.store _ _ _ _)

/-- Every precise access names one contiguous range. The opaque case
    conservatively exposes all of memory. -/
inductive Access where
  | none
  | range (a k size : Nat)
  | object (a : Nat)
  | all

def reads : Instruction w → Access
  | .load d a k => .range a k (w d)
  | .observedStore a _ bits _ _ tr sites =>
    if Projected.storeReads bits tr.isEmpty sites.isEmpty then .object a else .none
  | .commit a _ k size _ => .range a k size
  | .localOp (.other (.region _)) | .effect .. | .pureOp .. => .all
  | _ => .none

def Allowed (v : Live) : Access → Prop
  | .none => True
  | .range a k size => ∀ i, k ≤ i → i < k + size → v a i
  | .object a => ∀ i, v a i
  | .all => ∀ a i, v a i

def copied (m : Memory) (src dst k size : Nat) :=
  store m dst k size (fun i => m src (k+i))

theorem copy_eq {src dst k size : Nat} (h : Same v m n)
    (ok : Allowed v (.range src k size)) :
    Same v (copied m src dst k size) (copied n src dst k size) ∧
    load (copied m src dst k size) dst k size = load (copied n src dst k size) dst k size := by
  have written (i : Nat) (lo : k ≤ i) (hi : i < k + size) :
      m src (k + (i-k)) = n src (k + (i-k)) := by
    rw [Nat.add_sub_of_le lo]
    exact h _ _ (ok i lo hi)
  constructor
  · intro a i live
    simp only [copied, store]
    split
    · rename_i hit
      exact written i hit.2.1 hit.2.2
    · exact h _ _ live
  · apply load_eq_of_cells
    intro i lo hi
    simp [copied, store, lo, hi, h _ _ (ok i lo hi)]

theorem Agree.full (h : Agree v s t) (ok : Allowed v .all) : s = t := by
  have em : s.world = t.world := funext fun a => funext fun i => h.world _ _ (ok a i)
  have er := h.regs
  cases s; cases t; simp_all only

theorem Agree.write (h : Agree v s t) (d) (x : Word (w d)) :
    Agree v (Sir.write id s d x) (Sir.write id t d x) :=
  ⟨by simp [Sir.write, h.regs], h.world⟩

theorem store_events (a k size : Nat) (tr : List Trigger) (sites : List Nat)
    (x : Nat → Cell) (h : Same v m n)
    (ok : Allowed v (if Projected.storeReads size tr.isEmpty sites.isEmpty
                        then .object a else .none)) :
    storeEvents m (store m a k size x) a k size tr sites =
    storeEvents n (store n a k size x) a k size tr sites := by
  have after : load (store m a k size x) a k size = load (store n a k size x) a k size := by
    apply load_eq_of_cells
    intro i lo hi
    simp [store, lo, hi]
  rw [Projected.store_reads] at ok
  by_cases zero : size = 0
  · subst size
    cases tr with
    | nil => rfl
    | cons =>
      have eq : load m a 0 8 = load n a 0 8 :=
        load_eq_of_cells fun i _ _ => h _ _ (ok i)
      simp [storeEvents, eq]
  · simp only [zero, ↓reduceIte] at ok
    cases sites with
    | nil => simp [storeEvents, zero, after]
    | cons =>
      have eq : load m a k size = load n a k size :=
        load_eq_of_cells fun i _ _ => h _ _ (ok i)
      simp only [storeEvents, zero, ↓reduceIte, after, eq]

theorem execute_same (four : Bool) (signed : Nat → Bool) (i : Instruction w)
    (h : Agree v s t) (ok : Allowed v (reads i)) :
    Match v (execute four signed i s) (execute four signed i t) := by
  have everything (all : Allowed v .all) :
      Match v (execute four signed i s) (execute four signed i t) := by
    rw [h.full all]
    exact ⟨rfl, rfl, rfl, fun _ _ _ => rfl⟩
  cases i with
  | load d a k =>
    have eq : load s.world a k (w d) = load t.world a k (w d) :=
      load_eq_of_cells fun i lo hi => h.world _ _ (ok i lo hi)
    simp only [execute, eq]
    exact ⟨rfl, rfl, h.write _ _⟩
  | store a k size src =>
    simp only [execute, h.regs]
    exact ⟨rfl, rfl, rfl, h.world.store _ _ _ _⟩
  | observedStore a k size src fit tr sites =>
    simp only [execute, h.regs]
    exact ⟨store_events a k size tr sites _ h.world ok, rfl, rfl, h.world.store _ _ _ _⟩
  | commit a b k size tr =>
    obtain ⟨memory, val⟩ := copy_eq (dst := b) (src := a) (k := k) (size := size) h.world ok
    unfold copied at val
    simp only [execute, val]
    exact ⟨rfl, rfl, h.regs, memory⟩
  | runtimeEvent => exact ⟨by simp [execute, operands, h.regs], rfl, h⟩
  | imm => exact ⟨rfl, rfl, h.write _ _⟩
  | normalizeConditional =>
    simp only [execute, h.regs]
    exact ⟨rfl, rfl, h.write _ _⟩
  | effect | pureOp => exact everything ok
  | localOp i =>
    cases i with
    | other x =>
      cases x with
      | region => exact everything ok
      | _ =>
        simp only [execute, step, extraStep, h.regs]
        exact ⟨rfl, rfl, h.write _ _⟩
    | _ =>
      simp only [execute, step, h.regs]
      exact ⟨rfl, rfl, h.write _ _⟩

def Sim (v : Live) (xs ys : List (Instruction w)) :=
  ∀ (four : Bool) (signed : Nat → Bool) {s t : Frame w}, Agree v s t →
    Match v (body four signed xs s) (body four signed ys t)

theorem Sim.nil : Sim (w := w) v [] [] := fun _ _ _ _ h => ⟨rfl, rfl, h⟩

theorem Sim.keep {i : Instruction w} {xs ys} (ok : Allowed v (reads i))
    (tail : Sim v xs ys) : Sim v (i :: xs) (i :: ys) := by
  intro four signed s t h
  obtain ⟨events, status, rel⟩ := execute_same four signed i h ok
  simp only [body, events, status]
  cases (execute four signed i t).2.2 with
  | some => exact ⟨rfl, rfl, rel⟩
  | none =>
    obtain ⟨eq, st, frame⟩ := tail four signed rel
    exact ⟨by simp only [eq], st, frame⟩

theorem Sim.unchanged {xs : List (Instruction w)} (ok : ∀ i ∈ xs, Allowed v (reads i)) :
    Sim v xs xs := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    exact .keep (ok _ List.mem_cons_self) (ih fun j h => ok _ (List.mem_cons_of_mem _ h))

theorem Sim.append {xs ys zs ts : List (Instruction w)}
    (l : Sim v xs ys) (r : Sim v zs ts) : Sim v (xs ++ zs) (ys ++ ts) := by
  intro four signed s t h
  obtain ⟨events, status, rel⟩ := l four signed h
  rw [body_append, body_append]
  simp only [events, status]
  cases (body four signed ys t).2.2 with
  | some => exact ⟨rfl, rfl, rel⟩
  | none =>
    obtain ⟨eq, st, frame⟩ := r four signed rel
    exact ⟨by simp only [eq], st, frame⟩

#print axioms store_events
#print axioms Sim.append
#print axioms observes
#print axioms execute_same
end Optimizer.Sir.Execution.Visibility

/- Adjacent interchange in a scheduler window. Loads can move past stores
   of disjoint ranges. A pure operation with unknown memory inputs can
   still move past other register definitions. -/
namespace Optimizer.Sir.Execution.Schedule
open Dce

variable {w : Nat → Nat} {i j : Instruction w} {four : Bool} {sg : Nat → Bool}

def movable : Instruction w → Bool
  | .store _ _ n .. => n != 0
  | .commit .. => !Projected.barrier false false true
  | .effect .. => !Projected.barrier false true false
  | i => !Projected.barrier (info i).effects false false

def apart (a k n b l m : Nat) := a != b || !Projected.rangesAlias (some k) n (some l) m

def memory (i j : Instruction w) : Bool :=
  match i with
  | .store a k n .. =>
    match j with
    | .store b l m .. => apart a k n b l m
    | _ =>
      match Visibility.reads j with
      | .none => true
      | .range b l m => apart a k n b l m
      | .object b => a != b
      | .all => false
  | _ => true

def registers (i j : Instruction w) :=
  (info i).dst.all fun d => (info j).dst != some d && !(info j).uses.contains d

def independent (i j : Instruction w) :=
  movable i && movable j && registers i j && registers j i && memory i j && memory j i

theorem apart_safe {a k n b l m x r : Nat} (h : apart a k n b l m)
    (inLeft : x = a ∧ k ≤ r ∧ r < k+n) (inRight : x = b ∧ l ≤ r ∧ r < l+m) : False := by
  simp [apart, Projected.alias_eq] at h
  omega

theorem stores_commute (s : Memory) (f g : Nat → Cell) {a k n b l m}
    (h : apart a k n b l m) :
    store (store s a k n f) b l m g = store (store s b l m g) a k n f := by
  funext x r
  simp only [store]
  split <;> split <;> first | rfl | exact False.elim (apart_safe h (by assumption) (by assumption))

def outside (a k n : Nat) : Visibility.Live := fun x r => ¬(x = a ∧ k ≤ r ∧ r < k+n)

theorem no_read {a k n src fit}
    (h : memory (Instruction.store a k n src fit : Instruction w) j)
    (pure : (info j).effects = false) :
    Visibility.Allowed (outside a k n) (Visibility.reads j) := by
  suffices ok : (match Visibility.reads j with
      | .none => true
      | .range b l m => apart a k n b l m
      | .object b => a != b
      | .all => false) = true by
    cases he : Visibility.reads j with
    | none => trivial
    | range b l m =>
      simp only [he] at ok
      exact fun _ lo hi left => apart_safe ok left ⟨rfl, lo, hi⟩
    | object b =>
      simp [he] at ok
      exact fun _ left => ok left.1.symm
    | all => simp [he] at ok
  cases j with
  | store => contradiction
  | _ => exact h

/-- Register-only result with an explicit dependency contract. -/
structure Assignment (i : Instruction w) (d : Nat) : Prop where
  dst : (info i).dst = some d
  pure : (info i).effects = false
  explicit : (info i).readsAll = false
  one : ∀ four sg (s : Frame w),
    execute four sg i s = ([], write id s d ((execute four sg i s).2.1.regs d), none)

inductive Shape : Instruction w → Prop where
  | assign {i d} (a : Assignment i d) : Shape i
  | store (a k n src fit) : Shape (.store a k n src fit)

theorem shape (h : movable i) : Shape i := by
  have assign (s : Frame w) d (x : Word (w d)) : (write id s d x).regs d = x := by simp [write]
  cases i with
  | store => exact .store ..
  | observedStore | commit | runtimeEvent => contradiction
  | effect dst => cases dst <;> contradiction
  | localOp op =>
    cases op with
    | other extra =>
      cases extra with
      | region => contradiction
      | _ => exact .assign ⟨rfl, rfl, rfl, fun _ _ _ => by simp only [execute, step, extraStep, assign, Option.getD_none]⟩
    | _ => exact .assign ⟨rfl, rfl, rfl, fun _ _ _ => by simp only [execute, step, assign, Option.getD_none]⟩
  | _ => exact .assign ⟨rfl, rfl, rfl, fun _ _ _ => by simp only [execute, assign]⟩

theorem Assignment.write_eq {d x : Nat} (a : Assignment i d) (dx : d ≠ x)
    (unused : x ∉ (info i).uses) (s : Frame w) (v : Word (w x)) :
    (execute four sg i (write id s x v)).2.1.regs d = (execute four sg i s).2.1.regs d := by
  let live : Live := fun k => decide (k ≠ x)
  have same : Agree live (write id s x v) s := by
    refine ⟨rfl, fun k hk => ?_⟩
    have ne := (of_decide_eq_true hk).symm
    simp [write, ne]
  have read : Covered live (info i) :=
    ⟨fun _ k mem => decide_eq_true (fun eq => unused (eq ▸ mem)), by simp [a.explicit]⟩
  have keep : (info i).keep live := by
    simp [Info.keep, a.dst, a.pure, Projected.sirKeep_eq, live, dx]
  exact (execute_kept four sg i same read keep).2.1.regs _ (decide_eq_true dx)

theorem Assignment.store_eq {d a k n src fit} (c : Assignment i d)
    (h : memory (.store a k n src fit) i) (s : Frame w) (f : Nat → Cell) :
    (execute four sg i {s with world := store s.world a k n f}).2.1.regs d =
    (execute four sg i s).2.1.regs d := by
  have same : Visibility.Agree (outside a k n) {s with world := store s.world a k n f} s :=
    ⟨rfl, fun x r away => if_neg away⟩
  exact congrFun (Visibility.execute_same four sg i same (no_read h c.pure)).frame.regs _

#print axioms stores_commute
#print axioms no_read
#print axioms shape
#print axioms Assignment.write_eq
#print axioms Assignment.store_eq
end Optimizer.Sir.Execution.Schedule
