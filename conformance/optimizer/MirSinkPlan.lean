import MirAliases
import MirRewrite
import Projected

/- Local motion on the decoded MIR. A constant has no world dependency
   and can move across a call or store that does not read its destination.
   A constant-table address is fixed for a given compiled function. -/
namespace Optimizer.Mir.Sink
open MirDce Uses

variable {E : Type} {d : Reg} {v : Word} {j : Op E} {xs ys zs : List (Op E)}

def literal (d : Reg) (v : Word) : Op E := .defn d false [] (fun _ _ => v)

inductive Motion : List (Op E) → List (Op E) → Prop where
  | same (xs : List (Op E)) : Motion xs xs
  | cons (i : Op E) {ys zs : List (Op E)} (tail : Motion ys zs) : Motion (i :: ys) (i :: zs)
  | swap (d : Reg) (v : Word) (j : Op E) (xs : List (Op E)) (avoid : d ∉ reads j) :
      Motion (literal d v :: j :: xs) (j :: literal d v :: xs)
  | trans {xs ys zs : List (Op E)} (one : Motion xs ys) (two : Motion ys zs) : Motion xs zs

theorem Motion.perm (h : Motion xs ys) : ys.Perm xs := by
  induction h with
  | same => exact .refl _
  | cons i _ ih => exact .cons _ ih
  | swap => exact .swap ..
  | trans _ _ one two => exact two.trans one

theorem Motion.writes_perm (h : Motion xs ys) : (writes ys).Perm (writes xs) :=
  h.perm.filterMap _

theorem Motion.skip (pre : List (Op E)) (h : Motion xs ys) : Motion (pre ++ xs) (pre ++ ys) := by
  induction pre with
  | nil => exact h
  | cons i _ ih => exact .cons i ih

theorem Motion.cross (pre : List (Op E)) (avoid : ∀ i ∈ pre, d ∉ reads i) :
    Motion (literal d v :: (pre ++ xs)) (pre ++ literal d v :: xs) := by
  induction pre with
  | nil => exact .same _
  | cons j rest ih =>
    exact .trans (.swap d v j _ (avoid j List.mem_cons_self))
      (.cons _ (ih fun i m => avoid _ (List.mem_cons_of_mem _ m)))

theorem independent {other : Option Reg} (ne : other ≠ some d) (r : File) (v w : Word) :
    write (write r (some d) v) other w = write (write r other w) (some d) v := by
  funext k; unfold write; grind

theorem reads_before {src : List Reg} (avoid : d ∉ src) (r : File) (v : Word) :
    src.map (write r (some d) v) = src.map r := by
  apply List.map_congr_left
  intro k m
  have ne : k ≠ d := by rintro rfl; contradiction
  simp [write, ne]

theorem exchange (avoid : d ∉ reads j) (ne : destination j ≠ some d)
    (snap : File) (s : State E) :
    exec snap (literal d v :: j :: xs) s = exec snap (j :: literal d v :: xs) s := by
  rcases s with ⟨e,r⟩
  cases j with
  | defn k entry args f =>
    change some k ≠ some d at ne
    cases entry <;>
      simp only [literal, exec, Bool.false_eq_true, ↓reduceIte, independent ne]
    rw [reads_before (src := args) avoid]
  | effect k args f =>
    change k ≠ some d at ne
    simp only [literal, exec, reads_before (src := args) avoid, independent ne]

theorem Motion.execute (h : Motion xs ys) (unique : (writes xs).Nodup) (snap : File) (s : State E) :
    exec snap ys s = exec snap xs s := by
  induction h generalizing s with
  | same => rfl
  | cons i tail ih =>
    rw [exec_cons, exec_cons snap i]
    apply ih
    unfold writes at *
    rw [List.filterMap_cons] at unique
    cases e : destination i with
    | none => rw [e] at unique; exact unique
    | some d => rw [e] at unique; exact (List.nodup_cons.mp unique).2
  | swap d v j xs avoid =>
    have different : destination j ≠ some d :=
      fun eq => (List.nodup_cons.mp unique).1 (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, eq⟩)
    exact (exchange avoid different snap s).symm
  | trans a _ ih next => exact (next (a.writes_perm.nodup_iff.mpr unique) s).trans (ih unique s)

#print axioms Motion.perm
#print axioms Motion.cross
#print axioms exchange
#print axioms Motion.execute
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Flow Uses

variable {E : Type} {xs ys : List (Op E)} {s : Scope}

theorem Motion.defined (h : Motion xs ys) (ok : Defined s xs) : Defined s ys := by
  induction h generalizing s with
  | same => exact ok
  | cons _ _ ih => exact ⟨ok.1, ih ok.2⟩
  | swap d v j xs avoid =>
    have same : add (add s j) (literal (E := E) d v) = add (add s (literal (E := E) d v)) j := by
      funext r; apply propext; simp only [add]; grind
    refine ⟨?_, ?_, ?_⟩
    · intro r m
      rcases ok.2.1 _ m with before | eq
      · exact before
      · have eq' : d = r := Option.some.inj eq
        subst r
        cases j with
        | defn _ isPhi => cases isPhi <;> first | contradiction | exact False.elim (avoid m)
        | effect => exact False.elim (avoid m)
    · intro _ m; contradiction
    · rw [same]; exact ok.2.2
  | trans _ _ one two => exact two (one ok)

theorem Motion.phis (h : Motion xs ys) {z : E} (ok : Phis s z xs) : Phis s z ys := by
  induction h generalizing z with
  | same => exact ok
  | cons _ _ ih => exact ⟨ok.1, fun a b => ih (ok.2 a b)⟩
  | swap d v j xs avoid =>
    have rest : Phis s z (j :: xs) := ok.2 (fun _ => 0) (fun _ => 0)
    exact ⟨rest.1, fun a b => ⟨trivial, fun _ _ => rest.2 a b⟩⟩
  | trans _ _ one two => exact two (one ok)

theorem Motion.paths (h : Motion xs ys) {z : E} {done : E → Prop} (ok : Paths xs z done) :
    Paths ys z done := by
  induction h generalizing z with
  | same => exact ok
  | cons i _ ih =>
    cases i with
    | defn => exact ih ok
    | effect => exact fun r => ih (ok r)
  | swap d v j xs avoid => cases j <;> exact ok
  | trans _ _ one two => exact two (one ok)

#print axioms Motion.defined
#print axioms Motion.phis
#print axioms Motion.paths
end Optimizer.Mir.Sink

/- The x86 load scheduler records predecessor links in an array. Only
   the cells along the nonempty suffix and the sentinel are live.
   The first element's own cell can still contain any stale index. -/
namespace Optimizer.Mir.Order

abbrev ArrayMap := Nat → Nat

def put (p : ArrayMap) (i v : Nat) : ArrayMap := fun j => if j = i then v else p j

inductive Links (p : ArrayMap) (stop : Nat) : List Nat → Prop where
  | nil : Links p stop []
  | cons {x : Nat} {xs : List Nat} (edge : p (xs.headD stop) = x)
      (tail : Links p stop xs) : Links p stop (x :: xs)

variable {p : ArrayMap} {n i t : Nat} {xs : List Nat}

theorem head_bound (fresh : i ∉ xs) (ne : n ≠ i) : xs.headD n ≠ i := by
  cases xs <;> simp_all
  exact Ne.symm fresh.1

theorem absent {x : Nat} (h : i ∉ x :: xs) : i ≠ x ∧ i ∉ xs := by simpa using h

theorem Links.stale (h : Links p n xs) (fresh : i ∉ xs) (ne : n ≠ i) (v : Nat) :
    Links (put p i v) n xs := by
  induction h with
  | nil => exact .nil
  | cons e _ ih =>
    have tail := (absent fresh).2
    exact .cons (by rw [put, if_neg (head_bound tail ne), e]) (ih tail)

theorem Links.prepend (h : Links p n xs) (fresh : n ∉ xs) (nd : xs.Nodup) (x : Nat) :
    Links (put p (xs.headD n) x) n (x :: xs) := by
  refine .cons (by simp [put]) ?_
  cases h with
  | nil => exact .nil
  | @cons y ys e tail =>
    have m := (List.nodup_cons.mp nd).1
    have ne := (absent fresh).1
    exact .cons (by simp only [put, List.headD_cons, if_neg (head_bound m ne), e]) (tail.stale m ne _)

def insert (p : ArrayMap) (i t : Nat) := put (put p i (p t)) t i

/-- Splice a new element immediately before a known target. Existing
    predecessor links after the target retain their meaning. -/
theorem Links.inserted {left right : List Nat} (h : Links p n (left ++ t :: right))
    (sentinel : n ∉ left ++ t :: right) (nd : (left ++ t :: right).Nodup)
    (fresh : i ∉ left ++ t :: right) (ne : n ≠ i) :
    Links (insert p i t) n (left ++ i :: t :: right) := by
  induction left with
  | nil =>
    have old := h.stale fresh ne (p t)
    have head := old.prepend sentinel nd i
    simpa [insert] using head
  | cons x left ih =>
    rw [List.cons_append] at *
    cases h with
    | cons edge rest =>
      have later := ih rest (absent sentinel).2 (List.nodup_cons.mp nd).2
        (absent fresh).2
      apply Links.cons _ later
      cases left with
      | nil =>
        have diff : i ≠ t := by simp at fresh; exact fresh.2.1
        simpa [insert, put, diff] using edge
      | cons y ys =>
        have diff : y ≠ i ∧ y ≠ t := by
          have ny := (List.nodup_cons.mp (List.nodup_cons.mp nd).2).1
          simp at fresh ny
          exact ⟨Ne.symm fresh.2.1, ny.2.1⟩
        simpa [insert, put, diff.1, diff.2] using edge

#print axioms Links.prepend
#print axioms Links.inserted
end Optimizer.Mir.Order

namespace Optimizer.Mir.Order

/- Consume the predecessor chain backwards. The in-place replacement
   writes the destination and transfers the old link to the cursor. -/
structure Cursor where
  table : ArrayMap
  node : Nat

def Cursor.place (s : Cursor) (d : Nat) : Cursor :=
  ⟨put s.table s.node d, s.table s.node⟩

def fill : Nat → Nat → Cursor → Cursor
  | 0, _, state => state
  | n+1, offset, state => (fill n (offset+1) state).place offset

inductive Filled (n : Nat) : Nat → Nat → Cursor → Cursor → Prop where
  | nil (offset start) : Filled n 0 offset start start
  | step {k off : Nat} {start s : Cursor} (earlier : Filled n k (off+1) start s)
      (nodeOk : s.node < n) (dstOk : off < n) : Filled n (k+1) off start (s.place off)

variable {p : ArrayMap} {n : Nat} {xs : List Nat}

structure Result (p : ArrayMap) (n : Nat) (xs : List Nat) (off : Nat) (s : Cursor) : Prop where
  ran : Filled n xs.length off ⟨p, p n⟩ s
  assigned : ∀ k x, xs[k]? = some x → s.table x = off+k
  cursor : s.node = p (xs.headD n)
  unchanged : ∀ x ∉ xs, s.table x = p x

theorem fill_correct (h : Links p n xs) (nd : xs.Nodup) (small : ∀ x ∈ xs, x < n)
    (off : Nat) (fit : off + xs.length ≤ n) :
    Result p n xs off (fill xs.length off ⟨p, p n⟩) := by
  induction h generalizing off with
  | nil => exact ⟨.nil .., fun k x m => by simp at m, rfl, fun _ _ => rfl⟩
  | @cons x xs edge rest ih =>
    obtain ⟨fresh, nd⟩ := List.nodup_cons.mp nd
    have next := ih nd (fun y m => small _ (List.mem_cons_of_mem _ m)) (off+1)
      (by simp at fit; omega)
    have cursor := next.cursor.trans edge
    simp only [List.length_cons] at fit
    rw [List.length_cons, fill]
    constructor
    · exact .step next.ran (cursor ▸ small x List.mem_cons_self) (by omega)
    · intro k y m
      cases k with
      | zero =>
        cases m
        simp [Cursor.place, put, cursor]
      | succ k =>
        rw [List.getElem?_cons_succ] at m
        have ne : y ≠ x := by rintro rfl; exact fresh (List.mem_of_getElem? m)
        simp [Cursor.place, put, cursor, ne, next.assigned k y m]
        omega
    · exact cursor ▸ next.unchanged x fresh
    · intro y h
      obtain ⟨diff, old⟩ := absent h
      simp [Cursor.place, put, cursor, diff, next.unchanged y old]

def positions (n : Nat) (p : ArrayMap) := (fill n 0 ⟨p, p n⟩).table

structure Arranged (n : Nat) (f : ArrayMap) : Prop where
  bound : ∀ i, i < n → f i < n
  injective : ∀ i j, i < n → j < n → f i = f j → i = j

theorem positions_ok (perm : xs.Perm (List.range n)) (h : Links p n xs) :
    Filled n n 0 ⟨p, p n⟩ (fill n 0 ⟨p, p n⟩) ∧ Arranged n (positions n p) ∧
    ∀ i, i < n → xs[positions n p i]? = some i := by
  have len : xs.length = n := by simpa using perm.length_eq
  have lt (x : Nat) : x ∈ xs ↔ x < n := perm.mem_iff.trans List.mem_range
  have proof := fill_correct h (perm.nodup_iff.mpr List.nodup_range) (fun x => (lt x).mp)
    0 (by simp [len])
  have anIndex (i : Nat) (hi : i < n) : xs[positions n p i]? = some i := by
    obtain ⟨k, m⟩ := List.mem_iff_getElem?.mp ((lt _).mpr hi)
    have dest : positions n p i = k := by simpa [positions, len] using proof.assigned k i m
    rw [dest]; exact m
  refine ⟨by simpa only [len] using proof.ran, ⟨?_, ?_⟩, anIndex⟩
  · intro i hi
    obtain ⟨m, _⟩ := List.getElem?_eq_some_iff.mp (anIndex i hi)
    exact len ▸ m
  · intro i j hi hj eq
    have same := anIndex i hi
    rw [eq, anIndex j hj] at same
    exact (Option.some.inj same).symm

#print axioms fill_correct
#print axioms positions_ok
end Optimizer.Mir.Order

namespace Optimizer.Mir.Order

def exchange (i j k : Nat) := if k = i then j else if k = j then i else k

theorem exchange_twice (i j k : Nat) : exchange i j (exchange i j k) = k := by
  unfold exchange
  grind

variable {α : Type} {n i j : Nat}

theorem exchange_lt (hi : i < n) (hj : j < n) {k : Nat} (hk : k < n) : exchange i j k < n := by
  unfold exchange; grind

structure Cells (α : Type) where
  value : Nat → α
  dest : ArrayMap

def Cells.swap (s : Cells α) (i : Nat) : Cells α :=
  let f := exchange i (s.dest i)
  ⟨s.value ∘ f, s.dest ∘ f⟩

def Cells.pending (s : Cells α) (n : Nat) := (List.range n).filter (fun k => s.dest k != k)

structure Correct (s : Cells α) (n : Nat) (expect : Nat → α) extends Arranged n s.dest where
  placed : ∀ i, i < n → s.value i = expect (s.dest i)

variable {s t : Cells α} {expect : Nat → α}

theorem Correct.swap (h : Correct s n expect) (hi : i < n) : Correct (s.swap i) n expect where
  bound _ lt := h.bound _ (exchange_lt hi (h.bound _ hi) lt)
  injective a b ha hb eq := by
    have same := h.injective _ _ (exchange_lt hi (h.bound _ hi) ha)
      (exchange_lt hi (h.bound _ hi) hb) eq
    rw [← exchange_twice i (s.dest i) a, same, exchange_twice]
  placed _ lt := h.placed _ (exchange_lt hi (h.bound _ hi) lt)

theorem fixed (s : Cells α) (i : Nat) : (s.swap i).dest (s.dest i) = s.dest i := by
  simp only [Cells.swap, Function.comp_apply, exchange]
  split <;> simp_all

theorem frozen (i : Nat) (s : Cells α) (k : Nat) (eq : s.dest k = k) :
    (s.swap i).dest k = k := by
  by_cases h : k = i
  · subst k; simp [Cells.swap, exchange, eq]
  · by_cases m : k = s.dest i
    · rw [m, fixed]
    · simp [Cells.swap, exchange, h, m, eq]

theorem decreases (h : Correct s n expect) (hi : i < n) (change : s.dest i ≠ i) :
    ((s.swap i).pending n).length < (s.pending n).length := by
  have fresh : s.dest i ∉ (s.swap i).pending n := by simp [Cells.pending, fixed]
  have old : s.dest i ∈ s.pending n := by
    have ne : s.dest (s.dest i) ≠ s.dest i :=
      fun eq => change (h.injective _ _ (h.bound _ hi) hi eq)
    exact List.mem_filter.mpr ⟨List.mem_range.mpr (h.bound _ hi), bne_iff_ne.mpr ne⟩
  have sub : (s.swap i).pending n ⊆ s.pending n := by
    intro k m
    obtain ⟨hk, moved⟩ := List.mem_filter.mp m
    exact List.mem_filter.mpr ⟨hk, bne_iff_ne.mpr
      (fun eq => (bne_iff_ne.mp moved) (frozen _ _ _ eq))⟩
  have nd : ((s.swap i).pending n).Nodup := List.nodup_range.sublist List.filter_sublist
  exact Aliases.length_of_subset (List.nodup_cons.mpr ⟨fresh, nd⟩) (List.cons_subset.mpr ⟨old, sub⟩)

#print axioms exchange_twice
#print axioms Correct.swap
#print axioms frozen
#print axioms decreases
end Optimizer.Mir.Order

namespace Optimizer.Mir.Order
variable {α : Type} {s t : Cells α} {expect : Nat → α} {n i : Nat}

def settle (i : Nat) : Nat → Cells α → Cells α
  | 0, s => s
  | fuel+1, s => if Projected.sinkSwap (s.dest i) i then settle i fuel (s.swap i) else s

inductive Loop (n i : Nat) : Cells α → Cells α → Prop where
  | stop (s : Cells α) (fixed : s.dest i = i) : Loop n i s s
  | step {s t : Cells α} (lt : i < n) (bound : s.dest i < n) (change : s.dest i ≠ i)
      (rest : Loop n i (s.swap i) t) : Loop n i s t

theorem Loop.remains (h : Loop n i s t) (k : Nat) (eq : s.dest k = k) : t.dest k = k := by
  induction h with
  | stop => exact eq
  | step _ _ _ _ ih => exact ih (frozen _ _ _ eq)

theorem Loop.fixed (h : Loop n i s t) : t.dest i = i := by
  induction h with
  | stop _ eq => exact eq
  | step _ _ _ _ ih => exact ih

theorem total (ok : Correct s n expect) (lt : i < n) (fuel : Nat)
    (enough : (s.pending n).length ≤ fuel) :
    Loop n i s (settle i fuel s) ∧ Correct (settle i fuel s) n expect := by
  induction fuel generalizing s with
  | zero =>
    have eq : s.dest i = i := by
      by_cases eq : s.dest i = i
      · exact eq
      · have less := decreases ok lt eq
        omega
    exact ⟨.stop s eq, ok⟩
  | succ fuel ih =>
    simp only [settle, Projected.sink_swap, bne_iff_ne]
    by_cases ne : s.dest i ≠ i
    · rw [if_pos ne]
      have less := decreases ok lt ne
      obtain ⟨loop, valid⟩ := ih (ok.swap lt) (by omega)
      exact ⟨.step lt (ok.bound _ lt) ne loop, valid⟩
    · rw [if_neg ne]; exact ⟨.stop s (Classical.byContradiction ne), ok⟩

def permute (n : Nat) (s : Cells α) (todo : List Nat) :=
  todo.foldl (fun state j => settle j n state) s

inductive Runs (n : Nat) : List Nat → Cells α → Cells α → Prop where
  | nil (s : Cells α) : Runs n [] s s
  | cons {i : Nat} {todo : List Nat} {s t u : Cells α}
      (loop : Loop n i s t) (tail : Runs n todo t u) : Runs n (i :: todo) s u

theorem permutes (todo : List Nat) (bounded : ∀ j ∈ todo, j < n) (ok : Correct s n expect) :
    let t := permute n s todo
    Runs n todo s t ∧ Correct t n expect ∧ ∀ j, j ∈ todo ∨ s.dest j = j → t.dest j = j := by
  induction todo generalizing s with
  | nil => exact ⟨.nil _, ok, fun _ h => h.resolve_left (List.not_mem_nil)⟩
  | cons i todo ih =>
    have count : (s.pending n).length ≤ n := by
      simpa only [List.length_range] using (List.length_filter_le (fun k => s.dest k != k) (List.range n))
    obtain ⟨loop, next⟩ := total ok (bounded _ List.mem_cons_self) n count
    obtain ⟨rest, result, fixed⟩ := ih (fun j m => bounded j (List.mem_cons_of_mem _ m)) next
    refine ⟨.cons loop rest, result, fun j h => fixed _ ?_⟩
    rcases h with m | eq
    · rcases List.mem_cons.mp m with rfl | later
      · exact .inr loop.fixed
      · exact .inl later
    · exact .inr (loop.remains _ eq)

def place (n : Nat) (p : ArrayMap) (data : Nat → α) :=
  permute n ⟨data, positions n p⟩ (List.range n)

/-- The in-place algorithm puts the original values in precisely the
    order described by the list of predecessor links. -/
theorem correct {p : ArrayMap} {xs : List Nat} (perm : xs.Perm (List.range n))
    (h : Links p n xs) (data : Nat → α) (desired : Nat → α)
    (want : ∀ j i, xs[j]? = some i → desired j = data i) :
    Filled n n 0 ⟨p,p n⟩ (fill n 0 ⟨p,p n⟩) ∧
    Runs n (List.range n) ⟨data, positions n p⟩ (place n p data) ∧
    ∀ j, j < n → (place n p data).value j = desired j := by
  obtain ⟨filled, inj, eq⟩ := positions_ok perm h
  have ok : Correct ⟨data, positions n p⟩ n desired :=
    ⟨inj, fun i hi => (want _ _ (eq i hi)).symm⟩
  obtain ⟨ran, out, fixed⟩ := permutes (List.range n) (fun _ => List.mem_range.mp) ok
  exact ⟨filled, ran, fun j hj =>
    (out.placed j hj).trans (congrArg desired (fixed j (.inl (List.mem_range.mpr hj))))⟩

#print axioms total
#print axioms permutes
#print axioms correct
end Optimizer.Mir.Order

namespace Optimizer.Mir.Sink
open MirDce

/- A materialization reads no registers. The other instructions remain
   fixed relative to each other and participate in the first-use table. -/
inductive Kind
  | materialize (d : Reg)
  | other (uses : List Reg)

def Kind.reads : Kind → List Reg
  | .materialize _ => []
  | .other xs => xs

abbrev Classifier (α : Type) := α → Kind
abbrev Items (α : Type) := List (α × Nat)
abbrev Users := Reg → Nat

variable {α : Type} {src : Classifier α} {a : α} {v : Users} {base i : Nat}
  {xs left right : Items α} {d : Reg}

def first (src : Classifier α) (xs : Items α) (d : Reg) :=
  xs.find? (fun x => (src x.1).reads.contains d)

def position (v : Users) (base : Nat) (d : Reg) :=
  if v d ≥ base then some (v d - base) else none

def Accurate (src : Classifier α) (base : Nat) (v : Users) (xs : Items α) :=
  ∀ d, position v base d = (first src xs d).map Prod.snd

def mark (v : Users) (pos : Nat) (xs : List Reg) : Users :=
  xs.foldl (fun u x r => if r = x then pos else u r) v

theorem recorded (v : Users) (pos : Nat) (xs : List Reg) (d : Reg) :
    mark v pos xs d = if d ∈ xs then pos else v d := by
  induction xs generalizing v with
  | nil => simp [mark]
  | cons x xs ih =>
    rw [show mark v pos (x :: xs) = mark (fun r => if r = x then pos else v r) pos xs from rfl, ih]
    simp only [List.mem_cons]; grind

theorem Accurate.prepend (h : Accurate src base v xs) (a : α) (i : Nat) :
    Accurate src base (mark v (base + i) (src a).reads) ((a,i) :: xs) := by
  intro d
  unfold position
  rw [recorded]
  by_cases m : d ∈ (src a).reads
  · simp [first, m]
  · simpa [position, first, m] using h d

theorem Accurate.inserted (h : Accurate src base v (left ++ right))
    (kind : src a = .materialize d) (i : Nat) :
    Accurate src base v (left ++ (a,i) :: right) := by
  intro r
  rw [h]
  simp [first, List.find?_append, kind, Kind.reads]

theorem Accurate.found (h : Accurate src base v xs) (d : Reg) (m : v d ≥ base) :
    ∃ left b right, xs = left ++ (b, v d - base) :: right ∧ d ∈ (src b).reads ∧
      ∀ x ∈ left, d ∉ (src x.1).reads := by
  have hit := (h d).symm
  rw [position, if_pos m] at hit
  obtain ⟨⟨b,k⟩, gets, eq⟩ := Option.map_eq_some_iff.mp hit
  change k = _ at eq
  subst k
  obtain ⟨reads, left, right, split, fresh⟩ := List.find?_eq_some_iff_append.mp gets
  exact ⟨left, b, right, split, List.contains_iff_mem.mp reads, fun x hx => by simpa using fresh x hx⟩

theorem Accurate.bounded (h : Accurate src base v xs) {n : Nat}
    (small : ∀ x ∈ xs, x.2 < n) (d : Reg) : v d < base + n := by
  by_cases m : v d ≥ base
  · obtain ⟨left, b, right, rfl, _⟩ := h.found d m
    have lt : v d - base < n := small (b, v d - base) (by simp)
    omega
  · omega

#print axioms recorded
#print axioms Accurate.prepend
#print axioms Accurate.inserted
#print axioms Accurate.found
#print axioms Accurate.bounded
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Order

variable {α : Type} {src : Classifier α} {n i t base : Nat} {xs : Items α}

def near (n : Nat) (xs : List Nat) :=
  (xs ++ List.replicate Projected.sinkWindow n).take Projected.sinkWindow

theorem window (xs : List Nat) (n i : Nat) : near n (i :: xs) =
    i :: (near n xs).take (Projected.sinkWindow - 1) := by
  simp only [near, List.cons_append, Projected.sink_window, List.take_take]
  rfl

theorem far {left right : List Nat} (h : t ∉ near n (left ++ t :: right)) :
    Projected.sinkWindow ≤ left.length := by
  by_cases lt : left.length < Projected.sinkWindow
  · have eq : Projected.sinkWindow = left.length + (Projected.sinkWindow - left.length - 1 + 1) :=
      by omega
    unfold near at h
    rw [eq, List.append_assoc, List.take_length_add_append, List.cons_append, List.take_succ_cons] at h
    simp at h
  · omega

theorem unchanged {left right : List Nat} (h : Projected.sinkWindow ≤ left.length) :
    near n (left ++ i :: right) = near n (left ++ right) := by
  simp only [near, List.append_assoc, List.take_append_of_le_length h]

structure Plan where
  users : Users
  previous : ArrayMap
  front : Nat
  near : List Nat
  changed : Bool

def seed (n : Nat) (v : Users) (p : ArrayMap) : Plan :=
  ⟨v, p, n, List.replicate Projected.sinkWindow n, false⟩

def prepend (s : Plan) (base i : Nat) (kind : Kind) : Plan :=
  ⟨mark s.users (base+i) kind.reads, put s.previous s.front i, i,
    i :: s.near.take (Projected.sinkWindow-1), s.changed⟩

def splice (s : Plan) (i t : Nat) : Plan :=
  { s with previous := insert s.previous i t, changed := Projected.sinkChanged }

def step (src : Classifier α) (base : Nat) (item : α × Nat) (s : Plan) :=
  match src item.1 with
  | .materialize d =>
    let pos := s.users d
    if Projected.sinkMove pos base s.near then splice s item.2 (pos - base)
    else prepend s base item.2 (src item.1)
  | .other _ => prepend s base item.2 (src item.1)

def ids (xs : Items α) := xs.map Prod.snd

structure Good (src : Classifier α) (base n : Nat) (s : Plan) (xs : Items α) : Prop where
  links : Links s.previous n (ids xs)
  first : s.front = (ids xs).headD n
  recent : s.near = near n (ids xs)
  uses : Accurate src base s.users xs
  unique : (ids xs).Nodup
  small : ∀ i ∈ ids xs, i < n

variable {v : Users} {s : Plan}

theorem initial (src : Classifier α) (n : Nat) (p : ArrayMap) (old : ∀ d, v d < base) :
    Good src base n (seed n v p) [] := by
  exact ⟨.nil, rfl, by simp [near, seed, ids], fun d => by
    simp [seed, first, position, Nat.not_le.mpr (old d)], .nil, fun _ m => by contradiction⟩

theorem Good.prepend (h : Good src base n s xs) (a : α) (valid : i < n) (fresh : i ∉ ids xs) :
    Good src base n (Sink.prepend s base i (src a)) ((a,i) :: xs) := by
  have bound : n ∉ ids xs := fun m => Nat.lt_irrefl _ (h.small n m)
  constructor
  · simp only [Sink.prepend, h.first]
    exact h.links.prepend bound h.unique i
  · rfl
  · change i :: s.near.take _ = near n (i :: ids xs)
    rw [h.recent, window]
  · exact h.uses.prepend a _
  · exact List.nodup_cons.mpr ⟨fresh, h.unique⟩
  · intro j m
    rcases List.mem_cons.mp m with rfl | old
    · exact valid
    · exact h.small j old

#print axioms window
#print axioms far
#print axioms unchanged
#print axioms initial
#print axioms Good.prepend
end Optimizer.Mir.Sink
