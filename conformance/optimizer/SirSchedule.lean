import SirVisibility

namespace Optimizer.Sir.Execution.Schedule
open Dce SSA
variable {w : Nat → Nat} {i j : Instruction w} {four : Bool} {sg : Nat → Bool}

theorem write_commute {x y : Nat} (ne : x ≠ y) (s : Frame w) (u : Word (w x)) (v : Word (w y)) :
    write id (write id s x u) y v = write id (write id s y v) x u := by
  unfold write
  congr 1
  funext r
  by_cases a : x = r
  · subst r; simp [Ne.symm ne]
  · simp [a]

theorem assigns {x y : Nat} (a : Assignment i x) (b : Assignment j y)
    (ij : registers i j) (ji : registers j i) (s : Frame w) :
    body four sg [i, j] s = body four sg [j, i] s := by
  simp [registers, a.dst, b.dst] at ij ji
  have e := a.one four sg s
  have f := b.one four sg s
  conv => lhs; rw [body, e]
  conv => rhs; rw [body, f]
  simp only [body, List.nil_append]
  have bv := b.one four sg (write id s x ((execute four sg i s).2.1.regs x))
  have av := a.one four sg (write id s y ((execute four sg j s).2.1.regs y))
  rw [b.write_eq ij.1 ij.2] at bv
  rw [a.write_eq ji.1 ji.2] at av
  simp only [bv, av, write_commute ji.1]

theorem assign_store {d a k n x fit} (assign : Assignment i d)
    (noUse : registers i (.store a k n x fit)) (dis : memory (.store a k n x fit) i)
    (s : Frame w) :
    body four sg [i, .store a k n x fit] s = body four sg [.store a k n x fit, i] s := by
  simp only [registers, assign.dst] at noUse
  have ne : d ≠ x := by simpa [info, effect] using noUse
  conv => lhs; rw [body, assign.one]
  have sw (t : Frame w) :
      execute four sg (.store a k n x fit) t =
      ([], {t with world := store t.world a k n (unpack (t.regs x))}, none) := rfl
  simp only [body, sw, List.nil_append]
  have av := assign.one four sg {s with world := store s.world a k n (unpack (s.regs x))}
  rw [assign.store_eq dis] at av
  simp [av, write, ne]

theorem commute (h : independent i j) (s : Frame w) :
    body four sg [i,j] s = body four sg [j,i] s := by
  simp only [independent, Bool.and_eq_true_iff] at h
  obtain ⟨⟨⟨⟨⟨a,b⟩,ij⟩,ji⟩,read⟩,back⟩ := h
  cases shape a with
  | assign x =>
    cases shape b with
    | assign y => exact assigns x y ij ji s
    | store => exact assign_store x ij back s
  | store addr k n x fit =>
    cases shape b with
    | assign y => exact (assign_store y ji read s).symm
    | store dst l m y fit' =>
      have dis : apart addr k n dst l m := read
      simp only [body, execute, stores_commute _ _ _ dis]

theorem no_dep (h : registers i j) (d : Nat)
    (mem : d ∈ required j) : (info i).dst ≠ some d := by
  intro eq
  have use : d ∈ (info j).uses := by
    cases j with
    | store _ _ n | observedStore _ _ n =>
      cases n with
      | zero => contradiction
      | succ => exact mem
    | _ => exact mem
  simp [registers, eq, use] at h

theorem exchange (h : independent i j) : Change four sg [i,j] [j,i] := by
  refine ⟨commute h, (List.Perm.swap ..).filterMap _, ?_⟩
  intro k a rest init
  simp only [independent, Bool.and_eq_true_iff] at h
  have dep := no_dep h.1.1.1.2
  simp only [List.cons_append, List.nil_append, defined] at init ⊢
  refine ⟨fun r hr => (init.2.1 r hr).resolve_right (dep r hr), fun r hr => .inl (init.1 r hr), ?_⟩
  have eq : (fun r => (a r ∨ (info i).dst = some r) ∨ (info j).dst = some r) =
      (fun r => (a r ∨ (info j).dst = some r) ∨ (info i).dst = some r) := by
    funext r
    exact propext (or_right_comm)
  rw [← eq]
  exact init.2.2

#print axioms write_commute
#print axioms assigns
#print axioms assign_store
#print axioms commute
#print axioms exchange
end Optimizer.Sir.Execution.Schedule

/- Semantic version of schedule_block_interleaved. Test availability by
   examining all earlier unissued instructions. An indexed dependency graph
   and a ready queue can choose any instruction passing the same test. -/
namespace Optimizer.Sir.Execution.Schedule
open Dce

variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}

/-- Moving the first eligible instruction to the front preserves all
    unselected instructions in their original order. -/
def pick (want : Instruction w → Bool) : Code w → Code w → Option (Instruction w × Code w)
  | _, [] => none
  | prev, i :: xs =>
    if want i && prev.all (fun j => independent j i) then some (i, xs)
    else (pick want (i :: prev) xs).map fun (j, ys) => (j, i :: ys)

theorem ready {want : Instruction w → Bool} {prev xs ys : Code w} {i : Instruction w}
    (hit : pick want prev xs = some (i, ys)) :
    want i ∧ (∀ j ∈ prev, independent j i) ∧ ys.length + 1 = xs.length ∧
    Change four sg xs (i :: ys) := by
  induction xs generalizing prev ys with
  | nil => contradiction
  | cons j xs ih =>
    rw [pick] at hit
    split at hit
    · rename_i test
      cases hit
      obtain ⟨yes, all⟩ := Bool.and_eq_true_iff.mp test
      exact ⟨yes, List.all_eq_true.mp all, rfl, .refl _⟩
    · obtain ⟨⟨k, tail⟩, hk, eq⟩ := Option.map_eq_some_iff.mp hit
      cases eq
      obtain ⟨yes, all, len, change⟩ := ih hk
      refine ⟨yes, fun a ha => all a (List.mem_cons_of_mem _ ha), by simp [len], ?_⟩
      exact (change.cons j).trans ((exchange (all j List.mem_cons_self)).append tail)

/-- This relation permits arbitrary tie breaking and arbitrary limits on
    simultaneous loads, including an unbounded number of priority changes. -/
inductive Order : Code w → Code w → Prop where
  | done (xs) : Order xs xs
  | issue {xs ys zs i want} (hit : pick want [] xs = some (i, ys))
      (later : Order ys zs) : Order xs (i :: zs)

theorem Order.correct {xs ys : Code w} (h : Order xs ys) : Change four sg xs ys := by
  induction h with
  | done => exact .refl _
  | @issue _ _ _ i _ hit _ ih => exact (ready hit).2.2.2.trans (ih.cons i)

def isLoad : Instruction w → Bool
  | .load .. => true
  | _ => false

def isStore : Instruction w → Bool
  | .store .. => true
  | _ => false

def pending (active : List Nat) (i : Instruction w) :=
  if !movable i then []
  else
    let set := match i with
      | .load d .. => active.insert d
      | _ => active
    set.filter fun r => !(info i).uses.contains r

def issue (limit : Nat) (active : List Nat) (xs : Code w) :=
  (pick isStore [] xs).or
    (if active.length < limit then pick isLoad [] xs else none)

def go (limit : Nat) : Nat → List Nat → Code w → Code w
  | 0, _, xs => xs
  | _+1, _, [] => []
  | fuel+1, active, i :: xs =>
    match issue limit active (i :: xs) with
    | some (j, ys) => j :: go limit fuel (pending active j) ys
    | none => i :: go limit fuel (pending active i) xs

theorem ordered (limit fuel : Nat) (active : List Nat) (xs : Code w) :
    Order xs (go limit fuel active xs) := by
  induction fuel generalizing active xs with
  | zero => exact .done _
  | succ fuel ih =>
    cases xs with
    | nil => exact .done _
    | cons i xs =>
      rw [go]
      split
      · rename_i j ys hit
        have some : ∃ want, pick want [] (i :: xs) = some (j,ys) := by
          unfold issue at hit
          cases h : pick isStore [] (i :: xs) with
          | some pair =>
            simp [h] at hit
            exact ⟨isStore, hit ▸ h⟩
          | none =>
            simp only [h, Option.none_or] at hit
            split at hit
            · exact ⟨isLoad, hit⟩
            · contradiction
        obtain ⟨_, h⟩ := some
        exact .issue h (ih _ _)
      · exact .issue (want := fun _ => true) (ys := xs) rfl (ih _ _)

def schedule (limit : Nat) (xs : Code w) :=
  if xs.length ≤ 2 then xs else go limit xs.length [] xs

theorem correct (limit : Nat) (xs : Code w) : Change four sg xs (schedule limit xs) := by
  unfold schedule
  split
  · exact .refl _
  · exact (ordered _ _ _ _).correct

def rule (limit : Nat) (four : Bool) : Change.Rule four :=
  ⟨fun _ _ xs => schedule limit xs, fun _ _ _ => correct _ _⟩

theorem sound (limit : Nat) (u : FiniteUnit) :
    lower four ((rule limit four).apply u).code = lower four u.code :=
  (rule limit four).lower_eq u.code

#print axioms ready
#print axioms Order.correct
#print axioms ordered
#print axioms sound
end Optimizer.Sir.Execution.Schedule

/- schedule_block_interleaved probes earlier loads and stores separately.
   Bucket order, iteration order and duplicate edges do not affect membership.
   Here limit is the largest representable bit offset. -/
namespace Optimizer.Sir.Execution.Schedule.Index

structure Access where
  object : Nat
  offset : Option Nat
  width : Nat
  index : Nat

structure Bucket where
  fixed : List (Nat × Nat × Nat) := []
  dynamic : List Nat := []
  widest : Nat := 0

abbrev Index := Nat → Bucket

def Bucket.insert (b : Bucket) (a : Access) : Bucket :=
  match a.offset with
  | none => { b with dynamic := a.index :: b.dynamic }
  | some off => { b with fixed := (off,a.width,a.index) :: b.fixed, widest := max b.widest a.width }

def add (t : Index) (a : Access) : Index :=
  fun obj => if obj = a.object then (t obj).insert a else t obj

def build (xs : List Access) : Index := xs.foldl add (fun _ => {})

def bounds (limit widest start bits : Nat) :=
  (start - (widest - 1), min limit (start + (max bits 1 - 1)))

def probe (limit widest : Nat) (q : Access) (start bits : Nat) :=
  match q.offset with
  | none => true
  | some off =>
    let span := bounds limit widest off q.width
    decide (span.1 ≤ start ∧ start ≤ span.2) &&
      Projected.rangesAlias (some start) bits (some off) q.width

theorem probe_eq {limit start bits widest : Nat} (fit : start ≤ limit)
    (covered : bits ≤ widest) (q : Access) :
    probe limit widest q start bits =
      Projected.rangesAlias (some start) bits q.offset q.width := by
  cases h : q.offset with
  | none => simp [probe, h, Projected.rangesAlias]
  | some off =>
    apply Bool.eq_iff_iff.mpr
    simp [probe, bounds, h, Projected.alias_eq]
    omega

def hits (limit : Nat) (q : Access) (t : Index) :=
  let b := t q.object
  b.dynamic ++ b.fixed.filterMap fun (off, bits, idx) =>
    if probe limit b.widest q off bits then some idx else none

def recorded (t : Index) (a : Access) :=
  match a.offset with
  | none => a.index ∈ (t a.object).dynamic
  | some off => (off,a.width,a.index) ∈ (t a.object).fixed

-- A dynamic entry records the instruction index and object only, because
-- every query of the same object must include it irrespective of width.
def key (a : Access) : Access :=
  match a.offset with
  | none => {a with width := 0}
  | some _ => a

def valid (limit : Nat) (xs : List Access) :=
  ∀ a ∈ xs, ∀ off, a.offset = some off → off ≤ limit

def below (limit : Nat) (t : Index) :=
  ∀ obj off bits idx, (off,bits,idx) ∈ (t obj).fixed → off ≤ limit ∧ bits ≤ (t obj).widest

theorem limits {limit : Nat} {xs : List Access} (h : valid limit xs) :
    below limit (build xs) := by
  suffices go : ∀ t, below limit t → below limit (xs.foldl add t) from
    go _ (by simp [below])
  induction xs with
  | nil => exact fun _ ht => ht
  | cons a xs ih =>
    intro t ht
    apply ih (fun i hi => h _ (List.mem_cons_of_mem _ hi)) _
    intro obj off bits idx mem
    by_cases eq : obj = a.object
    · subst obj
      cases ha : a.offset with
      | none =>
        simp only [add, ↓reduceIte, Bucket.insert, ha] at mem ⊢
        exact ht _ _ _ _ mem
      | some k =>
        simp only [add, ↓reduceIte, Bucket.insert, ha, List.mem_cons] at mem ⊢
        rcases mem with eq | prev
        · cases eq
          exact ⟨h a List.mem_cons_self _ ha, Nat.le_max_right _ _⟩
        · have ok := ht _ _ _ _ prev
          exact ⟨ok.1, Nat.le_trans ok.2 (Nat.le_max_left _ _)⟩
    · simp only [add, if_neg eq] at mem ⊢
      exact ht _ _ _ _ mem

theorem record_after (a new : Access) (t : Index) :
    recorded (add t new) a ↔ key a = key new ∨ recorded t a := by
  obtain ⟨obj,off,bits,idx⟩ := a
  obtain ⟨obj',off',bits',idx'⟩ := new
  by_cases eq : obj = obj' <;> cases off <;> cases off' <;>
    simp [recorded, add, Bucket.insert, key, eq]

theorem records (a : Access) (xs : List Access) :
    recorded (build xs) a ↔ ∃ b ∈ xs, key a = key b := by
  have go (xs : List Access) (t : Index) :
      recorded (xs.foldl add t) a ↔ (∃ b ∈ xs, key a = key b) ∨ recorded t a := by
    induction xs generalizing t with
    | nil => simp
    | cons b xs ih =>
      simp only [List.foldl_cons, ih, record_after, List.mem_cons]
      grind only
  rw [build, go]
  cases h : a.offset <;> simp [recorded, h]

theorem complete {limit : Nat} {xs : List Access} (h : valid limit xs)
    (q : Access) (idx : Nat) :
    idx ∈ hits limit q (build xs) ↔ ∃ a ∈ xs, a.object = q.object ∧ a.index = idx ∧
      Projected.rangesAlias a.offset a.width q.offset q.width := by
  have rows := limits h
  constructor
  · intro hit
    rcases List.mem_append.mp hit with dyn | fix
    · obtain ⟨⟨obj,off,bits,k⟩, mem, eq⟩ := (records ⟨q.object, none, 0, idx⟩ xs).mp dyn
      cases off <;> simp [key] at eq
      exact ⟨_, mem, eq.1.symm, eq.2.symm, rfl⟩
    · obtain ⟨⟨off,bits,k⟩, mem, hit⟩ := List.mem_filterMap.mp fix
      obtain ⟨fit, cov⟩ := rows _ _ _ _ mem
      simp only [probe_eq fit cov] at hit
      obtain ⟨⟨obj,o,b,j⟩, old, eq⟩ := (records ⟨q.object, some off, bits, k⟩ xs).mp mem
      cases o <;> simp [key] at eq
      split at hit
      · rename_i alias
        obtain ⟨rfl,rfl,rfl,rfl⟩ := eq
        exact ⟨_, old, rfl, Option.some.inj hit, alias⟩
      · contradiction
  · rintro ⟨a, mem, obj, rfl, test⟩
    have stored := (records a xs).mpr ⟨a,mem,rfl⟩
    unfold recorded at stored
    rw [obj] at stored
    cases he : a.offset with
    | none =>
      rw [he] at stored
      exact List.mem_append_left _ stored
    | some off =>
      rw [he] at stored test
      apply List.mem_append_right
      obtain ⟨fit,cov⟩ := rows _ _ _ _ stored
      exact List.mem_filterMap.mpr ⟨_, stored, if_pos ((probe_eq fit cov q).trans test)⟩

#print axioms probe_eq
#print axioms limits
#print axioms records
#print axioms complete
end Optimizer.Sir.Execution.Schedule.Index

/- The Rust graph creates a register edge from each definition to its
   uses. Within a legal SSA block the other direction and write/write
   conflicts are impossible. -/
namespace Optimizer.Sir.Execution.Schedule
open SSA Dce
variable {w : Nat → Nat}

theorem rows_unique {α : Type} {keys : List α} {row : α → List Nat}
    (unique : (keys.flatMap row).Nodup)
    {pc src : α} (here : pc ∈ keys) (there : src ∈ keys) (ne : src ≠ pc)
    {r : Nat} (inBlock : r ∈ row pc) : r ∉ row src := by
  intro other
  induction keys with
  | nil => contradiction
  | cons k keys ih =>
    obtain ⟨_, tail, dis⟩ := List.nodup_append.mp unique
    rcases List.mem_cons.mp here with rfl | mem
    · exact dis _ inBlock _ (List.mem_flatMap.mpr ⟨_, (List.mem_cons.mp there).resolve_left ne,
        other⟩) rfl
    rcases List.mem_cons.mp there with rfl | key
    · exact dis _ other _ (List.mem_flatMap.mpr ⟨_, mem, inBlock⟩) rfl
    · exact ih tail mem key

theorem available_fresh {u : FiniteUnit} (h : Valid u) {pc b} (hb : u.code.blocks pc = some b)
    {r} (mem : r ∈ written b.instructions) : ¬ available u pc b.params r := by
  obtain ⟨_, distinct, dis⟩ := List.nodup_append.mp h.unique
  have away (q c) (hc : u.code.blocks q = some c) (arg : r ∈ c.params) : False :=
    dis _ (FiniteUnit.rows_subset hc (fun _ y => y.params) arg) _
      (FiniteUnit.rows_subset hb (fun _ y => written y.instructions) mem) rfl
  rintro (param | ⟨src, block, hit, ne, _, uses⟩)
  · exact away _ _ hb param
  rcases uses with arg | defn
  · exact away _ _ hit arg
  · apply rows_unique distinct (u.covers _ _ hb) (u.covers _ _ hit) ne (r := r)
    · simpa [hb] using mem
    · simpa [hit] using defn

theorem declared {i : Instruction w} (h : movable i) : required i = (info i).uses := by
  cases i with
  | store _ _ n | observedStore _ _ n => cases n <;> first | rfl | contradiction
  | _ => rfl

def Before (i j : Instruction w) := movable i → registers j i = true

theorem before {xs : Code w} {k : Terminator} {a : SSA.Set} (uses : defined k xs a)
    (unique : (written xs).Nodup) (fresh : ∀ r ∈ written xs, ¬ a r) :
    xs.Pairwise Before := by
  induction xs generalizing a with
  | nil => exact .nil
  | cons i xs ih =>
    have later (d : Nat) (mem : d ∈ written xs) : ¬a d ∧ (info i).dst ≠ some d := by
      constructor
      · apply fresh d
        obtain ⟨j, hj, dst⟩ := List.mem_filterMap.mp mem
        exact List.mem_filterMap.mpr ⟨_, List.mem_cons_of_mem _ hj, dst⟩
      · intro eq
        simp only [written, List.filterMap_cons, eq] at unique
        exact (List.nodup_cons.mp unique).1 mem
    apply List.pairwise_cons.mpr
    constructor
    · intro j hj mov
      unfold registers
      cases dst : (info j).dst with
      | none => rfl
      | some d =>
        obtain ⟨absent, distinct⟩ := later d (List.mem_filterMap.mpr ⟨j, hj, dst⟩)
        have no : d ∉ (info i).uses := by
          rw [← declared mov]
          exact fun mem => absent (uses.1 _ mem)
        simp [distinct, no]
    · apply ih uses.2
      · exact unique.sublist ((List.Sublist.cons i (.refl xs)).filterMap _)
      · exact fun r mem => not_or.mpr (later r mem)

theorem ssa {u : FiniteUnit} (h : Valid u) {pc b} (hb : u.code.blocks pc = some b) :
    b.instructions.Pairwise Before := by
  apply before (h.uses pc b hb)
  · have all := (List.nodup_append.mp h.unique).2.1
    have row := (List.pairwise_flatMap.mp all).1 pc (u.covers pc b hb)
    simpa [hb] using row
  · exact fun _ mem => available_fresh h hb mem

/-- Only definitions read by a later instruction need a register edge.
    Memory edges and window boundaries are checked separately. -/
def readyAfter (i j : Instruction w) :=
  movable i && movable j && (info i).dst.all (fun d => !(info j).uses.contains d) &&
    memory i j && memory j i

theorem can_exchange {i j : Instruction w} (earlier : Before i j) (ok : readyAfter i j) :
    independent i j := by
  simp only [readyAfter, Bool.and_eq_true_iff] at ok
  obtain ⟨⟨⟨⟨mov, mov'⟩, inputs⟩, m⟩, m'⟩ := ok
  have reverse := earlier mov
  simp only [independent, Bool.and_eq_true_iff]
  refine ⟨⟨⟨⟨⟨mov, mov'⟩, ?_⟩, reverse⟩, m⟩, m'⟩
  cases hi : (info i).dst <;> cases hj : (info j).dst <;>
    simp [registers, hi, hj] at reverse inputs ⊢ <;> grind only

variable {four : Bool} {sg : Nat → Bool}

/-- A legal topological traversal may choose *any* node without a predecessor
    among the remaining instructions. No ready-queue policy is assumed. -/
inductive Topological : Code w → Code w → Prop where
  | nil : Topological [] []
  | next {l r i out} (ready : ∀ j ∈ l, readyAfter j i)
      (next : Topological (l ++ r) out) : Topological (l ++ i :: r) (i :: out)

theorem pull {i : Instruction w} {l r : Code w} (ok : ∀ j ∈ l, independent j i) :
    Change four sg (l ++ i :: r) (i :: (l ++ r)) := by
  induction l with
  | nil => exact .refl _
  | cons j l ih =>
    exact ((ih (fun k h => ok _ (List.mem_cons_of_mem _ h))).cons j).trans
      ((exchange (ok _ List.mem_cons_self)).append _)

theorem Topological.correct {xs ys : Code w} (h : Topological xs ys)
    (valid : xs.Pairwise Before) : Change four sg xs ys := by
  induction h with
  | nil => exact .refl _
  | @next l r i out ready _ ih =>
    have first : ∀ j ∈ l, independent j i := fun j hj =>
      can_exchange (valid.rel_of_mem_append hj List.mem_cons_self) (ready j hj)
    have sub : (l ++ r).Sublist (l ++ i :: r) := .append (.refl _) ((List.Sublist.refl r).cons i)
    exact (pull first).trans ((ih (valid.sublist sub)).cons i)

theorem all_orders {u : FiniteUnit} (h : Valid u) {pc b} (hb : u.code.blocks pc = some b)
    {ys : Code u.code.width} (order : Topological b.instructions ys) :
    Change four u.code.signed b.instructions ys := order.correct (ssa h hb)

#print axioms rows_unique
#print axioms available_fresh
#print axioms before
#print axioms ssa
#print axioms can_exchange
#print axioms pull
#print axioms all_orders
end Optimizer.Sir.Execution.Schedule
