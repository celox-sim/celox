import Projected

/- Dense numbering is the prefix count of marked IDs. Each successful
   increment writes the current count before advancing it. -/
namespace Optimizer.Mir.Compact
open MirDce

abbrev Marks := Nat → Bool

def mark (r : Reg) (used : Marks) : Marks := fun i =>
  if i = r.toNat then Projected.compactMark else used i

def marks (xs : List Reg) := xs.foldr mark (fun _ => false)

theorem marked (xs : List Reg) (i : Nat) : marks xs i = true ↔ ∃ r ∈ xs, i = r.toNat := by
  induction xs with
  | nil => simp [marks]
  | cons r xs ih =>
    rw [show marks (r :: xs) = mark r (marks xs) by rfl]
    by_cases eq : i = r.toNat <;> simp [mark, Projected.compact_mark, eq, ih]

structure Table where
  count : Nat
  slot : Nat → Reg

def missing : Reg := 4294967295

def Table.visit (a : Table) (i : Nat) (used : Bool) : Table :=
  if used then
    ⟨Projected.compactNext a.count, fun j => if j = i then BitVec.ofNat 32 a.count else a.slot j⟩
  else a

def build (used : Marks) : Nat → Table
  | 0 => ⟨Projected.compactZero, fun _ => missing⟩
  | n+1 => (build used n).visit n (used n)

def rank (used : Marks) (i : Nat) := (build used i).count
variable {u : Marks} {n i j : Nat}

theorem next (u : Marks) (n : Nat) :
    rank u (n+1) = if u n then rank u n + 1 else rank u n := by
  unfold rank; rw [build, Table.visit]; cases h : u n <;> simp [Projected.compact_next]

theorem bounds (u : Marks) (h : i ≤ j) :
    rank u i ≤ rank u j ∧ rank u j ≤ rank u i + (j-i) := by
  induction h with
  | refl => omega
  | @step j h ih => change i ≤ j at h; rw [next]; split <;> omega

theorem small (u : Marks) (i : Nat) : rank u i ≤ i := by
  simpa [show rank u 0 = 0 by rfl] using (bounds u (Nat.zero_le i)).2

theorem strict (hit : u i = true) (lt : i < j) : rank u i < rank u j := by
  have lower := (bounds u lt).1
  rw [next, if_pos hit] at lower
  exact lower

theorem inject (a : u i = true) (b : u j = true) (eq : rank u i = rank u j) : i = j := by
  rcases Nat.lt_trichotomy i j with lt | same | gt
  · exact False.elim (Nat.ne_of_lt (strict a lt) eq)
  · exact same
  · exact False.elim (Nat.ne_of_lt (strict b gt) eq.symm)

theorem dense (lt : j < rank u n) : ∃ i < n, u i = true ∧ rank u i = j := by
  induction n with
  | zero => exact False.elim (Nat.not_lt_zero j lt)
  | succ n ih =>
    by_cases low : j < rank u n
    · obtain ⟨i, lim, rest⟩ := ih low
      exact ⟨_, Nat.lt_succ_of_lt lim, rest⟩
    · rw [next] at lt
      split at lt
      next used => exact ⟨_, Nat.lt_succ_self _, used, by omega⟩
      next => contradiction

theorem at_id (u : Marks) (i n : Nat) : (build u n).slot i =
    if i < n ∧ u i then BitVec.ofNat 32 (rank u i) else missing := by
  induction n with
  | zero => simp [build]
  | succ n ih =>
    rw [build, Table.visit]
    by_cases eq : i = n
    · subst i
      rw [if_neg (by simp : ¬(n < n ∧ u n = true))] at ih
      cases h : u n <;> simp [ih, rank]
    · have same : i < n + 1 ↔ i < n := by omega
      cases h : u n <;> simp [eq, ih, same]

theorem skip_id (eq : Projected.compactSkip (rank u n) n = true) (h : i < n) : rank u i = i := by
  rw [Projected.compact_skip, beq_iff_eq] at eq
  have le := small u i
  have b := (bounds u (Nat.le_of_lt h)).2
  omega

#print axioms marked
#print axioms bounds
#print axioms strict
#print axioms inject
#print axioms dense
#print axioms at_id
#print axioms skip_id
end Optimizer.Mir.Compact

/- A bounded buffer is swept from low register numbers to high ones.
   The output prefix contains exactly the distinct values seen so far
   and never overlaps the unprocessed suffix. -/
namespace Optimizer.Mir.Compact
open MirDce

def asc (x y : Reg) := x.toNat < y.toNat
abbrev nonstrict (x y : Reg) := x.toNat ≤ y.toNat

def distinct (xs : List Reg) (v : Reg) :=
  match xs.getLast? with
  | none => [v]
  | some last => if Projected.compactKeep v last then xs ++ [v] else xs

def ordered (xs : List Reg) := xs.mergeSort (fun a b => decide (nonstrict a b))
def sortedUnique (xs : List Reg) := (ordered xs).foldl distinct []

theorem order_spec (xs : List Reg) :
    (ordered xs).Pairwise nonstrict ∧ (ordered xs).Perm xs := by
  have h := List.pairwise_mergeSort (le := fun a b => decide (nonstrict a b))
    (fun _ _ _ ab bc => decide_eq_true (Nat.le_trans (of_decide_eq_true ab) (of_decide_eq_true bc)))
    (fun a b => by simp [nonstrict]; omega) xs
  exact ⟨h.imp (fun v => of_decide_eq_true v), List.mergeSort_perm ..⟩

theorem distinct_step {xs : List Reg} {x : Reg} (ord : xs.Pairwise asc)
    (le : ∀ y ∈ xs, nonstrict y x) :
    (distinct xs x).Pairwise asc ∧
    (∀ y, y ∈ distinct xs x ↔ y ∈ xs ∨ y = x) ∧
    (distinct xs x).length ≤ xs.length + 1 := by
  rw [distinct]
  cases e : xs.getLast? with
  | none =>
    have nil : xs = [] := by simpa using e
    simp [nil]
  | some last =>
    have m : last ∈ xs := by
      obtain ⟨ys, rfl⟩ := List.getLast?_eq_some_iff.mp e
      simp
    simp only [Projected.compact_keep, bne_iff_ne]
    split
    next ne =>
      have lt : last.toNat < x.toNat := Nat.lt_of_le_of_ne (le last m)
        (fun eq => ne (BitVec.eq_of_toNat_eq eq.symm))
      refine ⟨List.pairwise_append.mpr ⟨ord, by simp, ?_⟩, by simp, by simp⟩
      intro y my z mz
      obtain rfl := List.mem_singleton.mp mz
      obtain ⟨ys, rfl⟩ := List.getLast?_eq_some_iff.mp e
      rcases List.mem_append.mp my with old | endAt
      · exact Nat.lt_trans ((List.pairwise_append.mp ord).2.2 y old last (by simp)) lt
      · rw [List.mem_singleton.mp endAt]; exact lt
    next same =>
      obtain rfl := Classical.byContradiction same
      exact ⟨ord, fun y => ⟨.inl, fun h => h.elim id (fun eq => eq ▸ m)⟩, by omega⟩

theorem sweep {xs used : List Reg} (ok : xs.Pairwise nonstrict) (ord : used.Pairwise asc)
    (bound : ∀ x ∈ used, ∀ y ∈ xs, nonstrict x y) :
    let out := xs.foldl distinct used
    out.Pairwise asc ∧ (∀ v, v ∈ out ↔ v ∈ used ∨ v ∈ xs) ∧ out.length ≤ used.length + xs.length := by
  induction xs generalizing used with
  | nil => simp [ord]
  | cons x xs ih =>
    obtain ⟨low, rest⟩ := List.pairwise_cons.mp ok
    obtain ⟨unique, mem, len⟩ := distinct_step ord (fun y m => bound y m _ List.mem_cons_self)
    have sub : ∀ v ∈ distinct used x, ∀ y ∈ xs, nonstrict v y := by
      intro v hv y hy
      rcases (mem v).mp hv with before | rfl
      · exact bound _ before _ (List.mem_cons_of_mem _ hy)
      · exact low _ hy
    obtain ⟨sorted, seen, size⟩ := ih rest unique sub
    refine ⟨sorted, fun v => ?_, ?_⟩
    · simp only [List.foldl_cons, seen, mem, List.mem_cons, or_assoc]
    · simp only [List.foldl_cons, List.length_cons]; omega

theorem spec (xs : List Reg) :
    (sortedUnique xs).Pairwise asc ∧ (∀ v, v ∈ sortedUnique xs ↔ v ∈ xs) ∧
    (sortedUnique xs).length ≤ xs.length := by
  obtain ⟨ok, perm⟩ := order_spec xs
  obtain ⟨lt, mem, len⟩ := sweep ok (used := []) .nil (by simp)
  exact ⟨lt, fun v => by simpa [perm.mem_iff] using mem v, by simpa [perm.length_eq] using len⟩

#print axioms order_spec
#print axioms distinct_step
#print axioms sweep
#print axioms spec
end Optimizer.Mir.Compact

/- The in-place substitutions run in ascending order. Their targets are
   bounded by their sources so they cannot be rewritten a second time. -/
namespace Optimizer.Mir.Compact
open MirDce Visitor

abbrev Names := Reg → Reg
def Contracts (xs : List Reg) (f : Names) := ∀ x ∈ xs, (f x).toNat ≤ x.toNat

def replace (f : Names) (x old : Reg) := Visitor.subst old (f old) x
def applyKeys (f : Names) (xs : List Reg) (x : Reg) := xs.foldl (replace f) x
def replaceUses (f : Names) (xs : List Reg) :=
  (sortedUnique xs).foldl (fun ys old => ys.map (Visitor.subst old (f old))) xs

variable {xs : List Reg} {x : Reg} {f : Names}

theorem skip_keys (absent : x ∉ xs) : applyKeys f xs x = x := by
  induction xs with
  | nil => rfl
  | cons y ys ih =>
    simp only [List.mem_cons, not_or] at absent
    rw [applyKeys, List.foldl_cons, replace, Visitor.subst, if_neg absent.1]
    exact ih absent.2

theorem apply_spec (lt : xs.Pairwise asc) (shrink : Contracts xs f) (hit : x ∈ xs) :
    applyKeys f xs x = f x := by
  induction xs with
  | nil => contradiction
  | cons y ys ih =>
    obtain ⟨low, rest⟩ := List.pairwise_cons.mp lt
    rw [applyKeys, List.foldl_cons, replace, Visitor.subst]
    by_cases eq : x = y
    · subst y
      rw [if_pos rfl]
      exact skip_keys (fun m => Nat.not_lt_of_ge (shrink _ hit) (low _ m))
    · rw [if_neg eq]
      exact ih rest (fun z m => shrink z (List.mem_cons_of_mem _ m)) ((List.mem_cons.mp hit).resolve_left eq)

theorem sorted_keys (shrink : Contracts xs f) (hit : x ∈ xs) :
    applyKeys f (sortedUnique xs) x = f x := by
  obtain ⟨lt, mem, _⟩ := spec xs
  exact apply_spec lt (fun y m => shrink y ((mem y).mp m)) ((mem x).mpr hit)

theorem fold_keys (f : Names) (keys xs : List Reg) :
    keys.foldl (fun ys old => ys.map (Visitor.subst old (f old))) xs = xs.map (applyKeys f keys) := by
  induction keys generalizing xs with
  | nil => simp [show applyKeys f [] = id by rfl]
  | cons y ys ih =>
    rw [List.foldl_cons, ih, List.map_map]
    rfl

theorem simultaneous (shrink : Contracts xs f) : replaceUses f xs = xs.map f := by
  rw [replaceUses, fold_keys]
  exact List.map_congr_left (fun _ h => sorted_keys shrink h)

def renameFields (l : Layout) (v : Fields) (f : Names) :=
  l.assign ((sortedUnique (l.uses v)).foldl (fun z old => l.use z old (f old)) v) f

variable {l : Layout} {v : Fields}

theorem fold_layout (h : l.valid = true) (keys : List Reg) (v : Fields) (i : Nat) :
    keys.foldl (fun z old => l.use z old (f old)) v i =
    if i < l.count ∧ some i ≠ l.dst then applyKeys f keys (v i) else v i := by
  induction keys generalizing v with
  | nil => simp [applyKeys]
  | cons y ys ih =>
    rw [List.foldl_cons, ih, rewritten h]
    split <;> rfl

theorem field (h : l.valid = true) (shrink : Contracts (l.uses v) f)
    (i : Nat) (bound : i < l.count) : renameFields l v f i = f (v i) := by
  obtain ⟨_, w, sources, _⟩ := valid_fields h
  have hit : some i ≠ l.dst → v i ∈ l.uses v := by
    intro ne
    rw [Layout.uses, sources]
    exact List.mem_map_of_mem ((members l i).mpr ⟨bound, ne⟩)
  rw [renameFields, Layout.assign, w]
  cases eq : l.dst with
  | none =>
    simpa [fold_layout h, eq, bound] using sorted_keys shrink (hit (by simp [eq]))
  | some k =>
    by_cases same : i = k
    · simp [atSlot, fold_layout h, eq, same]
    · simpa [atSlot, same, fold_layout h, eq, bound] using sorted_keys shrink (hit (by simp [eq, same]))

theorem projected_fields {tag : String} (entry : (tag, l) ∈ Projected.operands)
    (shrink : Contracts (l.uses v) f) :
    let w := renameFields l v f
    (sortedUnique (l.uses v)).length ≤ 5 ∧
    (∀ i < l.count, w i = f (v i) ∧ (l.dest v = some (v i) ∨ v i ∈ l.uses v)) ∧
    l.dest w = (l.dest v).map f ∧ l.uses w = replaceUses f (l.uses v) := by
  have h : l.valid = true := List.all_eq_true.mp Projected.operand_layout _ entry
  obtain ⟨r, _, sources, _, len, bounded⟩ := valid_fields h
  have size : (l.uses v).length ≤ 5 := by simpa [Layout.uses] using len
  refine ⟨Nat.le_trans (spec _).2.2 size, fun i b => ⟨field h shrink i b, complete h v i b⟩, ?_, ?_⟩
  · simp only [Layout.dest, r]
    cases eq : l.dst with
    | none => rfl
    | some i => simp [field h shrink i (bounded i eq)]
  · rw [simultaneous shrink, Layout.uses, Layout.uses, List.map_map, sources]
    exact List.map_congr_left (fun i hi => field h shrink i ((members l i).mp hi).1)

#print axioms apply_spec
#print axioms simultaneous
#print axioms field
#print axioms projected_fields
end Optimizer.Mir.Compact

/- The mathematical renaming depends only on the list of live references.
   A concrete bounded table implements this function for every admissible
   allocator count, including empty and already dense namespaces. -/
namespace Optimizer.Mir.Compact
open MirDce

def name (xs : List Reg) (x : Reg) : Reg := BitVec.ofNat 32 (rank (marks xs) x.toNat)
def InRange (xs : List Reg) (n : Nat) := ∀ x ∈ xs, x.toNat < n

variable {xs : List Reg} {x y : Reg} {n : Nat}

theorem hits (xs : List Reg) (x : Reg) : marks xs x.toNat = true ↔ x ∈ xs := by
  rw [marked]
  constructor
  · rintro ⟨y, m, eq⟩
    exact (BitVec.eq_of_toNat_eq eq).symm ▸ m
  · exact fun h => ⟨_, h, rfl⟩

theorem value (xs : List Reg) (x : Reg) :
    (name xs x).toNat = rank (marks xs) x.toNat := by
  exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (small _ _) x.isLt)

theorem contracting (xs ys : List Reg) : Contracts ys (name xs) := by
  intro x _
  rw [value]
  exact small _ _

theorem one_to_one (hx : x ∈ xs) (hy : y ∈ xs) (eq : name xs x = name xs y) : x = y := by
  have same := congrArg BitVec.toNat eq
  rw [value, value] at same
  exact BitVec.eq_of_toNat_eq (inject ((hits _ _).mpr hx) ((hits _ _).mpr hy) same)

theorem in_bounds (hi : InRange xs n) (hx : x ∈ xs) : (name xs x).toNat < rank (marks xs) n := by
  rw [value]
  exact strict ((hits _ _).mpr hx) (hi _ hx)

theorem onto (xs : List Reg) {j : Nat} (lt : j < rank (marks xs) n) :
    ∃ x ∈ xs, (name xs x).toNat = j := by
  obtain ⟨i, _, h, eq⟩ := dense lt
  obtain ⟨x, m, rfl⟩ := (marked _ _).mp h
  exact ⟨_, m, (value xs x).trans eq⟩

theorem table_on (hi : InRange xs n) (hx : x ∈ xs) :
    (build (marks xs) n).slot x.toNat = name xs x := by
  rw [at_id, if_pos ⟨hi _ hx, (hits _ _).mpr hx⟩]; rfl

theorem not_missing (lim : n < 2^32) (hi : InRange xs n) (hx : x ∈ xs) :
    name xs x ≠ missing := by
  have lt := in_bounds hi hx
  have le := small (marks xs) n
  intro eq
  rw [eq, show missing.toNat = 4294967295 by rfl] at lt
  omega

theorem absent_iff (lim : n < 2^32) (hi : InRange xs n) :
    Projected.compactDrop ((build (marks xs) n).slot x.toNat) = true ↔ x ∉ xs := by
  by_cases hit : x ∈ xs
  · rw [Projected.compact_drop, beq_iff_eq, table_on hi hit]
    exact iff_of_false (not_missing lim hi hit) (fun bad => bad hit)
  · rw [at_id, if_neg (fun h => hit ((hits _ _).mp h.2))]
    exact iff_of_true rfl hit

theorem same_name (hi : InRange xs n) (skip : Projected.compactSkip (rank (marks xs) n) n = true)
    (hx : x ∈ xs) : name xs x = x :=
  BitVec.eq_of_toNat_eq ((value xs x).trans (skip_id skip (hi _ hx)))

def Match (xs : List Reg) (r q : File) := ∀ x ∈ xs, r x = q (name xs x)
def pack (xs : List Reg) (r : File) : File := fun k =>
  match xs.find? (fun x => name xs x == k) with
  | some v => r v
  | none => 0

theorem initial (xs : List Reg) (r : File) : Match xs r (pack xs r) := by
  intro x hit
  rw [pack]
  cases eq : xs.find? (fun v => name xs v == name xs x) with
  | none => exact False.elim (List.find?_eq_none.mp eq x hit (beq_self_eq_true _))
  | some v =>
    have found := List.find?_some eq
    exact congrArg r (one_to_one (List.mem_of_find?_eq_some eq) hit
      (beq_iff_eq.mp found)).symm

#print axioms value
#print axioms contracting
#print axioms one_to_one
#print axioms in_bounds
#print axioms onto
#print axioms table_on
#print axioms not_missing
#print axioms absent_iff
#print axioms same_name
#print axioms initial
end Optimizer.Mir.Compact
