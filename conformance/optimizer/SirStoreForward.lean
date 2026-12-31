import Projected
import SirAliases
import SirCoalesce
import SirStoreTable

/- Correctness of the two filter_map calls surrounding each Store. -/
namespace Optimizer.Sir.Execution.Partial
variable {w : Nat → Nat} {l m r : Nat} {xs ys : List Piece} {p q : Piece}

inductive Partition (w : Nat → Nat) : Nat → Nat → List Piece → Prop where
  | nil (k) : Partition w k k []
  | cons {p : Piece} {r xs} (ok : p.fits w) (tail : Partition w p.stop r xs) :
      Partition w p.start r (p :: xs)

namespace Partition

theorem bounds (h : Partition w l r xs) : l ≤ r := by
  induction h with
  | nil => exact Nat.le_refl _
  | cons ok _ ih => exact Nat.le_trans (Nat.le_of_lt ok.1) ih

theorem member (h : Partition w l r xs) (hp : p ∈ xs) :
    p.fits w ∧ l ≤ p.start ∧ p.stop ≤ r := by
  induction h with
  | nil => contradiction
  | @cons q _ _ ok tail ih =>
    rcases List.mem_cons.mp hp with eq | mem
    · cases eq; exact ⟨ok, Nat.le_refl _, tail.bounds⟩
    · obtain ⟨good, lo, hi⟩ := ih mem
      exact ⟨good, Nat.le_trans (Nat.le_of_lt ok.1) lo, hi⟩

theorem append (h : Partition w l m xs) (k : Partition w m r ys) :
    Partition w l r (xs ++ ys) := by
  induction h with
  | nil => exact k
  | cons ok _ ih => exact .cons ok (ih k)

theorem no_left (h : Partition w l r xs) (lo : m ≤ l) :
    xs.filterMap (Projected.prefixPiece · m) = [] := by
  induction h with
  | nil => rfl
  | @cons p _ _ ok _ ih =>
    rw [List.filterMap_cons, Projected.piece_left, Piece.left,
      if_neg (Nat.not_lt.mpr lo)]
    exact ih (Nat.le_trans lo (Nat.le_of_lt ok.1))

theorem all_right (h : Partition w l r xs) (lo : m ≤ l) :
    xs.filterMap (Projected.suffixPiece · m) = xs := by
  induction h with
  | nil => rfl
  | @cons p _ _ ok _ ih =>
    have lt := Nat.lt_of_le_of_lt lo ok.1
    rw [List.filterMap_cons, ih (Nat.le_of_lt lt), Projected.piece_right, Piece.right,
      if_neg (Nat.not_le.mpr lt), Nat.sub_eq_zero_of_le lo, Nat.max_eq_left lo]
    rfl

theorem left (h : Partition w l r xs) (lo : l ≤ m) (hi : m ≤ r) :
    Partition w l m (xs.filterMap (Projected.prefixPiece · m)) := by
  induction h with
  | nil => cases Nat.le_antisymm lo hi; exact .nil _
  | @cons p _ _ ok tail ih =>
    by_cases first : p.start = m
    · cases first; rw [(Partition.cons ok tail).no_left (Nat.le_refl _)]; exact .nil _
    rw [List.filterMap_cons, Projected.piece_left, Piece.left, if_pos (by omega)]
    have good : Piece.fits w { p with stop := min p.stop m } :=
      (Piece.kept (cut := m) ok (.inl (by rw [Piece.left, if_pos (by omega)]))).1
    refine .cons good ?_
    by_cases cut : m ≤ p.stop
    · simp only [tail.no_left cut, Nat.min_eq_right cut]; exact .nil _
    · rw [Nat.min_eq_left (by omega : p.stop ≤ m)]; exact ih (by omega) hi

theorem right (h : Partition w l r xs) (lo : l ≤ m) (hi : m ≤ r) :
    Partition w m r (xs.filterMap (Projected.suffixPiece · m)) := by
  induction h with
  | nil => cases Nat.le_antisymm lo hi; exact .nil _
  | @cons p _ _ ok tail ih =>
    rw [List.filterMap_cons, Projected.piece_right, Piece.right]
    by_cases lt : p.stop ≤ m
    · rw [if_pos lt]; exact ih lt hi
    · rw [if_neg lt, Nat.max_eq_right lo, tail.all_right (by omega)]
      have keep : p.right m =
          some { p with start := m, low := p.low + (m - p.start) } := by
        simp [Piece.right, lt, Nat.max_eq_right lo]
      exact .cons (Piece.kept ok (.inr keep)).1 tail

theorem overlay (h : Partition w l r xs) (good : p.fits w)
    (lo : l ≤ p.start) (hi : p.stop ≤ r) : Partition w l r (Projected.overlay xs p) :=
  let mid := Nat.le_of_lt good.1
  (h.left lo (Nat.le_trans mid hi)).append
    (.cons good (h.right (Nat.le_trans lo mid) hi))

theorem total (h : Partition w l r xs) : (xs.map Piece.bits).sum = r - l := by
  induction h with
  | nil => simp
  | cons ok tail ih =>
    have lt := ok.1
    have le := tail.bounds
    simp only [List.map_cons, List.sum_cons, ih, Piece.bits]
    omega

end Partition
#print axioms Partition.member
#print axioms Partition.left
#print axioms Partition.right
#print axioms Partition.overlay
#print axioms Partition.total
end Optimizer.Sir.Execution.Partial

namespace Optimizer.Sir.Execution.Partial
open Coalesce (low cat concat low_bit cat_bit)
variable {w : Nat → Nat} {l r a n : Nat} {s : Frame w} {xs : List Piece} {p : Piece}
  {four : Bool}

/-- The two-state fast path of Load only carries a payload for narrow words. -/
def visible (four : Bool) (n : Nat) (x : Cell) : Cell :=
  if four then x else if n ≤ 64 then ⟨x.payload, false⟩ else x

def loaded (four : Bool) {n : Nat} (x : Word n) : Word n :=
  if four then x else if n ≤ 64 then ⟨x.payload, 0⟩ else x

theorem visible_twice (four : Bool) (n : Nat) (x : Cell) :
    visible four n (visible four n x) = visible four n x := by
  unfold visible; split <;> first | rfl | split <;> rfl

theorem loaded_bit (four : Bool) (x : Word n) (i : Nat) :
    unpack (loaded four x) i = visible four n (unpack x i) := by
  unfold loaded visible
  split <;> first | rfl | split <;> simp [unpack]

def clip (p : Piece) (v : Value) : Value :=
  ⟨p.bits, (v.word.payload >>> p.low).setWidth p.bits, (v.word.mask >>> p.low).setWidth p.bits⟩

theorem clip_bit (v : Value) {i : Nat} (lt : i < p.bits) :
    unpack (clip p v).word i = unpack v.word (p.low + i) := by
  simp [clip, unpack, lt]

theorem whole {v : Value} (h : Projected.wholePiece p v.width) : clip p v = v := by
  rw [Projected.piece_whole, Piece.whole, decide_eq_true_eq] at h
  rw [show clip p v = low p.bits v by simp [clip, h.1, low], ← h.2, Coalesce.low_same]

def sources (s : Frame w) (xs : List Piece) := operands s (xs.map Piece.src)

def values (xs : List Piece) (args : List Value) := List.zipWith clip xs args

def packed (xs : List Piece) (args : List Value) :=
  concat (Projected.packPieces (values xs args))

def result (s : Frame w) (xs : List Piece) := packed xs (sources s xs)

theorem cons (p : Piece) (xs : List Piece) (s : Frame w) :
    result s (p::xs) = cat (result s xs) (clip p ⟨w p.src, s.regs p.src⟩) := by
  simp [result, packed, Projected.piece_order, values, sources, operands, concat]

theorem size (h : Partition w l r xs) (s : Frame w) : (result s xs).width = r - l := by
  induction h with
  | nil => simp [result, packed, values, concat, Projected.piece_order]
  | cons ok tail ih =>
    rw [cons]
    have le := tail.bounds
    have lt := ok.1
    simp only [clip, cat, ih, Piece.bits]
    omega

/-- Correctness is per bit, including bits where the mask is set. -/
def Represents (four : Bool) (n a : Nat) (s : Frame w) (p : Piece) :=
  ∀ i, p.start ≤ i → i < p.stop →
    visible four n (unpack (s.regs p.src) (p.low + (i - p.start))) =
    visible four n (s.world a i)

theorem assemble (h : Partition w l r xs)
    (ok : ∀ p ∈ xs, Represents four n a s p) (j : Nat) (hj : j < r - l) :
    visible four n (unpack (result s xs).word j) = visible four n (s.world a (l+j)) := by
  induction h generalizing j with
  | nil => omega
  | @cons p _ xs fit tail ih =>
    rw [cons, cat_bit]
    change visible four n (if j < p.bits then
      unpack (clip p ⟨w p.src, s.regs p.src⟩).word j else unpack (result s xs).word (j - p.bits)) = _
    have lt := fit.1
    by_cases first : j < p.bits
    · rw [if_pos first, clip_bit _ first]
      unfold Piece.bits at first
      simpa using ok p List.mem_cons_self (p.start + j) (by omega) (by omega)
    · rw [if_neg first]
      unfold Piece.bits at first ⊢
      rw [ih (fun q m => ok q (List.mem_cons_of_mem _ m)) _ (by omega)]
      rw [show p.stop + (j - (p.stop - p.start)) = p.start + j by omega]

theorem same_word {x y : Word n} (ok : ∀ j, j < n → unpack x j = unpack y j) : x = y := by
  cases x with
  | mk xp xm =>
    cases y with
    | mk yp ym =>
      simp only [unpack, Cell.mk.injEq] at ok
      simp only [Word.mk.injEq]
      constructor
      · ext j hj; simpa [BitVec.getLsbD_eq_getElem hj] using (ok j hj).1
      · ext j hj; simpa [BitVec.getLsbD_eq_getElem hj] using (ok j hj).2

theorem reconstruct (h : Partition w l (l+n) xs)
    (ok : ∀ p ∈ xs, Represents four n a s p) :
    loaded four (low n (result s xs)).word = loaded four (load s.world a l n) := by
  apply same_word (n := n)
  intro j hj
  refine (loaded_bit four (low n (result s xs)).word j).trans ?_
  change visible four n (unpack (low n (result s xs)).word j) = _
  rw [low_bit hj, loaded_bit, load_bit _ _ _ hj]
  exact assemble h ok _ (by omega)

#print axioms loaded_bit
#print axioms whole
#print axioms size
#print axioms assemble
#print axioms reconstruct
end Optimizer.Sir.Execution.Partial

/- A table indexed by object (address includes the region). Both local
   forwarding passes can reuse these invalidation and availability proofs.
   Unknown writes are barriers. Calls with narrower effects may be modeled
   by retaining only the entries disjoint from their write set. -/
namespace Optimizer.Sir.Execution.MemoryScan
open SSA Dce

variable {w : Nat → Nat} {T : Type} {sg : Nat → Bool} {four : Bool}

structure Replacement (n : Nat) where
  args : List Nat
  eval : Bool → List Value → Word n

def Replacement.code (d : Nat) (r : Replacement (w d)) : Instruction w :=
  .pureOp d r.args fun four _ => r.eval four

abbrev Table (T : Type) := Nat → T
abbrev Def (a : SSA.Set) (d : Nat) : SSA.Set := fun r => a r ∨ some d = some r

def loadState (four : Bool) (s : Frame w) (d a k : Nat) :=
  write id s d (Partial.loaded four (load s.world a k (w d)))

def storeState (s : Frame w) (a k n x : Nat) :=
  {s with world := Execution.store s.world a k n (unpack (s.regs x))}

structure Plan (w : Nat → Nat) (T : Type) where
  empty : T
  kill : T → Nat → T
  read : T → Nat → Nat → T
  put : T → Nat → Nat → Nat → Bool → T
  get : T → (d : Nat) → Nat → Option (Replacement (w d))
  valid : Bool → T → SSA.Set → Frame w → Nat → Prop
  start : ∀ four av s a, valid four empty av s a
  assign : ∀ four t av s a d x, valid four t av s a →
    valid four (kill t d) (Def av d) (write id s d x) a
  frame : ∀ four t av (s : Frame w) a m, valid four t av s a → m a = s.world a →
    valid four t av {s with world := m} a
  load : ∀ four t av s a d k, valid four t av s a →
    valid four (read t d k) (Def av d) (loadState four s d a k) a
  store : ∀ four t av s a k n x obs, valid four t av s a → n ≤ w x → (n ≠ 0 → av x) →
    valid four (put t k n x obs) av (storeState s a k n x) a
  lookup : ∀ four t av s a d k r, valid four t av s a → get t d k = some r →
    (∀ x ∈ r.args, av x) ∧ r.eval four (operands s r.args) =
      Partial.loaded four (Execution.load s.world a k (w d))

namespace Plan
variable (p : Plan w T)

def Valid (four : Bool) (t : Table T) (av : SSA.Set) (s : Frame w) :=
  ∀ a, p.valid four (t a) av s a

def edit (t : Table T) : Instruction w → Instruction w
  | .load d a k =>
    match p.get (t a) d k with
    | none => .load d a k
    | some r => r.code d
  | i => i

def assignAll (t : Table T) (d : Nat) : Table T := fun a => p.kill (t a) d

def record (t : Table T) (a k n x : Nat) (obs : Bool) : Table T :=
  fun b => if b = a then p.put (t b) k n x obs else t b

def advance (t : Table T) : Instruction w → Table T
  | .load d a k => fun b => if b = a then p.read (t b) d k else p.kill (t b) d
  | .store a k n x _ => p.record t a k n x false
  | .observedStore a k n x _ triggers _ => p.record t a k n x (!triggers.isEmpty)
  | .commit _ a .. => fun b => if b = a then p.empty else t b
  | .localOp (.other (.region _)) | .effect .. => fun _ => p.empty
  | i => ((info i).dst.map (p.assignAll t)).getD t

theorem dest (t : Table T) (i : Instruction w) : (info (p.edit t i)).dst = (info i).dst := by
  cases i <;> try rfl
  simp only [edit]
  split <;> rfl

variable {p} {t : Table T} {av : SSA.Set} {s : Frame w}

theorem read_ok (h : p.Valid four t av s) (d a k : Nat) :
    (∀ x ∈ required (p.edit t (.load d a k)), av x) ∧
    execute four sg (p.edit t (.load d a k)) s = execute four sg (.load d a k) s := by
  simp only [edit]
  split
  · exact ⟨by simp [required, info, pureDef], rfl⟩
  · rename_i r found
    obtain ⟨ok, eq⟩ := p.lookup _ _ _ _ _ _ _ _ (h a) found
    refine ⟨ok, ?_⟩
    change ([], write id s d (r.eval four (operands s r.args)), none) = _
    rw [eq]; rfl

theorem after_read (h : p.Valid four t av s) (d a k : Nat) :
    p.Valid four (p.advance t (.load d a k)) (Def av d) (loadState four s d a k) := by
  intro b
  simp only [advance]
  split
  · subst b; exact p.load _ _ _ _ _ _ _ (h a)
  · exact p.assign _ _ _ _ _ _ _ (h b)

theorem other (h : p.Valid four t av s) (a b k n : Nat) (x : Nat → Cell) (ne : b ≠ a) :
    p.valid four (t b) av {s with world := Execution.store s.world a k n x} b := by
  refine p.frame _ _ _ _ _ _ (h b) ?_
  funext j; simp [Execution.store, ne]

theorem after_store (h : p.Valid four t av s) (a k n x : Nat) (obs : Bool)
    (fit : n ≤ w x) (use : n ≠ 0 → av x) :
    p.Valid four (p.record t a k n x obs) av (storeState s a k n x) := by
  intro b
  simp only [record]
  split
  · subst b; exact p.store _ _ _ _ _ _ _ _ _ (h a) fit use
  · exact other h _ _ _ _ _ (by assumption)

theorem after_assign (h : p.Valid four t av s) (d : Nat) (v : Word (w d)) :
    p.Valid four (p.assignAll t d) (Def av d) (write id s d v) :=
  fun a => p.assign _ _ _ _ _ _ _ (h a)

#print axioms dest
#print axioms read_ok
#print axioms after_read
#print axioms after_store
end Plan
end Optimizer.Sir.Execution.MemoryScan

namespace Optimizer.Sir.Execution.MemoryScan
open SSA Dce
variable {w : Nat → Nat} {T : Type} {sg : Nat → Bool} {four : Bool}

namespace Plan
variable {p : Plan w T} {t : Table T} {av : SSA.Set} {s : Frame w}

theorem next (h : p.Valid four t av s) (i : Instruction w) (use : ∀ r ∈ required i, av r) :
    p.Valid four (p.advance t i) (afterDef av i) (execute four sg i s).2.1 := by
  have no (i : Instruction w) (e : (info i).dst = none) : afterDef av i = av := by
    funext r; simp [afterDef, e]
  cases i with
  | load d a k => exact after_read h d a k
  | store a k n x fit =>
    rw [no _ rfl]
    apply after_store h a k n x false fit
    intro nz
    apply use
    cases n <;> simp_all [required, info, effect]
  | observedStore a k n x fit tr sites =>
    rw [no _ rfl]
    apply after_store h a k n x (!tr.isEmpty) fit
    intro nz
    apply use
    cases n <;> simp_all [required, info, effect]
  | commit src a k n tr =>
    intro b
    rw [no _ rfl]
    simp only [advance]
    split
    · exact p.start _ _ _ _
    · exact other h a b k n (fun i => s.world src (k+i)) (by assumption)
  | runtimeEvent =>
    rw [no _ rfl]
    exact h
  | effect => exact fun _ => p.start _ _ _ _
  | localOp op =>
    cases op with
    | other op =>
      cases op with
      | region => exact fun _ => p.start _ _ _ _
      | _ => exact after_assign h _ _
    | _ => exact after_assign h _ _
  | _ => exact after_assign h _ _

theorem step (h : p.Valid four t av s) (i : Instruction w) (use : ∀ r ∈ required i, av r) :
    execute four sg (p.edit t i) s = execute four sg i s ∧
    (∀ x ∈ required (p.edit t i), av x) ∧
    p.Valid four (p.advance t i) (afterDef av i) (execute four sg i s).2.1 := by
  have post := next (sg := sg) h i use
  cases i with
  | load d a k =>
    obtain ⟨available, eq⟩ := read_ok (sg := sg) h d a k
    exact ⟨eq, available, post⟩
  | _ => exact ⟨rfl, use, post⟩

def scanner (p : Plan w T) (sg : Nat → Bool) (four : Bool) : Scan w sg (Table T) four where
  empty := fun _ => p.empty
  advance := p.advance
  rewrite := p.edit
  valid := p.Valid four
  start _ _ _ := p.start _ _ _ _
  dest := p.dest
  step _ _ _ i h := step h i

def block (p : Plan w T) (sg : Nat → Bool) (four : Bool) (xs : Code w) :=
  (p.scanner sg four).run (fun _ => p.empty) xs

theorem correct (p : Plan w T) (four : Bool) (sg : Nat → Bool) (xs : Code w) :
    Change four sg xs (p.block sg four xs) := (p.scanner sg four).correct xs

#print axioms next
#print axioms step
#print axioms correct
end Plan
end Optimizer.Sir.Execution.MemoryScan

namespace Optimizer.Sir.Execution.Forwarding
open MemoryScan

variable {w : Nat → Nat} {s : Frame w} {av : SSA.Set} {t : Index}
  {limit a k n x d : Nat} {p : Entry}

structure Valid (limit : Nat) (t : Index) (av : SSA.Set) (s : Frame w) (a : Nat) : Prop
    extends Bounded limit t where
  available : ∀ p ∈ t, av p.src
  fits : ∀ p ∈ t, p.bits ≤ w p.src
  data : ∀ p ∈ t, ∀ i, p.off ≤ i → i < p.stop →
    unpack (s.regs p.src) (i - p.off) = s.world a i

theorem start : Valid limit [] av s a :=
  ⟨empty _, by simp, by simp, by simp⟩

def kill (t : Index) (d : Nat) := t.filter fun p => p.src != d

theorem assigned (h : Valid limit t av s a) (v : Word (w d)) :
    Valid limit (kill t d) (Def av d) (write id s d v) a := by
  refine ⟨h.toBounded.filter _, ?_, ?_, ?_⟩
  · intro p m; exact .inl (h.available p (List.mem_filter.mp m).1)
  · intro p m; exact h.fits p (List.mem_filter.mp m).1
  · intro p m i lo hi
    obtain ⟨mem, ne⟩ := List.mem_filter.mp m
    have diff := Ne.symm (bne_iff_ne.mp ne)
    simpa only [write, diff, ↓reduceDIte] using h.data p mem i lo hi

theorem framed (h : Valid limit t av s a) {m : Memory} (eq : m a = s.world a) :
    Valid limit t av {s with world := m} a := by
  refine ⟨h.toBounded, h.available, h.fits, ?_⟩
  intro p mem i lo hi
  simpa only [eq] using h.data p mem i lo hi

theorem origin (h : Ordered t) (m : p ∈ put limit t k n x) :
    (p = ⟨k,n,x⟩ ∧ 0 < n) ∨ p ∈ t ∧ (n = 0 ∨ disjoint ⟨k,n,x⟩ p) := by
  unfold put at m
  split at m
  · split at m
    · subst n
      exact .inr ⟨m, .inl rfl⟩
    · have ok : 0 < (Entry.mk k n x).bits := by simp; omega
      exact ((member h ok).mp m).imp (fun eq => ⟨eq, ok⟩) (fun a => a.imp_right Or.inr)
  · contradiction

theorem stored (h : Valid limit t av s a) (fit : n ≤ w x) (use : n ≠ 0 → av x) :
    Valid limit (put limit t k n x) av (storeState s a k n x) a := by
  refine ⟨h.toBounded.put _ _ _, ?_, ?_, ?_⟩
  · intro p mem
    rcases origin h.toOrdered mem with ⟨rfl, nz⟩ | ⟨m, _⟩
    · exact use (by omega)
    · exact h.available _ m
  · intro p mem
    rcases origin h.toOrdered mem with ⟨rfl, _⟩ | ⟨m, _⟩
    · exact fit
    · exact h.fits _ m
  · intro p mem i lo hi
    simp only [storeState, store, true_and]
    rcases origin h.toOrdered mem with ⟨rfl, _⟩ | ⟨m, apart⟩
    · exact (if_pos ⟨lo, hi⟩).symm
    · unfold disjoint before Entry.stop at apart
      unfold Entry.stop at hi
      simp only at apart
      rw [if_neg (by omega)]
      exact h.data _ m _ lo hi

#print axioms assigned
#print axioms framed
#print axioms origin
#print axioms stored
end Optimizer.Sir.Execution.Forwarding

namespace Optimizer.Sir.Execution.Forwarding
open MemoryScan

variable {w : Nat → Nat} {s : Frame w} {av : SSA.Set} {t : Index}
  {limit a k n x d : Nat} {p : Entry}

def extract {m : Nat} (k bits : Nat) (x : Word m) : Word bits :=
  ⟨(x.payload >>> k).setWidth bits, (x.mask >>> k).setWidth bits⟩

theorem extract_eq (h : Valid limit t av s a) (hit : find limit t k n = some p) :
    extract (Projected.sliceStart k p.off) n (s.regs p.src) = load s.world a k n := by
  obtain ⟨m, left, right⟩ := found hit
  apply Partial.same_word
  intro i lt
  rw [load_bit _ _ _ lt, ← h.data p m (k+i) (by omega) (by omega)]
  simp [extract, unpack, Projected.sliceStart, lt, show k+i-p.off = k-p.off+i by omega]

theorem exact_copy (h : Valid limit t av s a) (hit : find limit t k (w d) = some p)
    (lo : p.off = k) (size : w p.src = w d) :
    (size ▸ s.regs p.src : Word (w d)) = load s.world a k (w d) := by
  refine Eq.trans ?_ (extract_eq h hit)
  generalize s.regs p.src = x
  generalize w d = n at *
  subst n
  simp [extract, Projected.sliceStart, lo]

/-- A Slice preserves both planes. The extra eligibility check in
    forward_and_simplify permits skipping the Load's conversion. -/
theorem raw_slice (h : Valid limit t av s a) (hit : find limit t k n = some p)
    {four : Bool} {known : Option Bool}
    (clear : known.getD true → (s.regs p.src).mask = 0)
    (pass : Projected.forwardPlanes four n known) :
    extract (Projected.sliceStart k p.off) n (s.regs p.src) =
      Partial.loaded four (load s.world a k n) := by
  rw [← extract_eq h hit]
  rw [Projected.forward_planes] at pass
  by_cases small : n ≤ 64
  · cases four
    · have ok : known.getD true := by simpa [Nat.not_lt.mpr small] using pass
      simp [Partial.loaded,small,extract,clear ok]
    · rfl
  · cases four <;> simp [Partial.loaded,small]

/-- The caller may restrict rewrites further according to register types,
    signedness or mode. The value proof works for every such choice. -/
abbrev Allow := Nat → Nat → Bool

def lookup (w : Nat → Nat) (limit : Nat) (permit : Allow) (t : Index) (d k : Nat) :
    Option (Replacement (w d)) := do
  let p ← find limit t k (w d)
  if p.bits == w p.src && permit d p.src then
    some ⟨[p.src], fun four args =>
      match args with
      | [v] => Partial.loaded four (extract (Projected.sliceStart k p.off) (w d) v.word)
      | _ => ⟨0,0⟩⟩
  else none

theorem lookup_ok (h : Valid limit t av s a) (four : Bool)
    {r : Replacement (w d)} {permit : Allow} (hit : lookup w limit permit t d k = some r) :
    (∀ x ∈ r.args, av x) ∧
    r.eval four (operands s r.args) = Partial.loaded four (load s.world a k (w d)) := by
  obtain ⟨p, before, rule⟩ := Option.bind_eq_some_iff.mp hit
  split at rule
  · cases rule
    exact ⟨by simpa using h.available p (found before).1, congrArg (Partial.loaded four)
      (extract_eq h before)⟩
  · contradiction

def plan (w : Nat → Nat) (limit : Nat) (permit : Allow) : Plan w Index where
  empty := []
  kill := kill
  read t d _ := kill t d
  put t k n x _ := put limit t k n x
  get := lookup w limit permit
  valid _ := Valid limit
  start _ _ _ _ := start
  assign _ _ _ _ _ _ _ h := assigned h _
  frame _ _ _ _ _ _ h eq := framed h eq
  load _ _ _ _ _ _ _ h := assigned h _
  store _ _ _ _ _ _ _ _ _ := stored
  lookup four _ _ _ _ _ _ _ h := lookup_ok h four

abbrev Cache := Table Index × Known.Env

/-- A copy is a special case of a slice. The narrow two-state fast path
    of Load clears the mask. Keep that conversion unless it is redundant. -/
def copy (w : Nat → Nat) (four : Bool) (limit : Nat) (permit : Allow)
    (t : Cache) (d a k : Nat) : Option Nat := do
  let p ← find limit (t.1 a) k (w d)
  if p.off == k && p.bits == w d && w p.src == w d && permit d p.src &&
      Projected.forwardPlanes four (w d) (some (t.2 p.src).known) then some p.src
  else none

def edit (four : Bool) (limit : Nat) (permit : Allow) (t : Cache) : Instruction w → Instruction w
  | .load d a k =>
    match copy w four limit permit t d a k with
    | some x => .localOp (.ident d x)
    | none => (plan w limit permit).edit t.1 (.load d a k)
  | i => i

variable {four : Bool} {sg : Nat → Bool} {permit : Allow}

theorem copy_ok {c : Cache} (h : (plan w limit permit).Valid four c.1 av s)
    (facts : Known.Holds c.2 s) (hit : copy w four limit permit c d a k = some x) :
    av x ∧ castWord (w d) (sg x) (s.regs x) = Partial.loaded four (load s.world a k (w d)) := by
  obtain ⟨p, before, got⟩ := Option.bind_eq_some_iff.mp hit
  split at got
  · next cond =>
    cases got
    simp only [Projected.forward_planes, Option.getD_some, Bool.and_eq_true, beq_iff_eq,
      Bool.or_eq_true, decide_eq_true_eq] at cond
    obtain ⟨⟨⟨⟨lo, _⟩, size⟩, _⟩, mode⟩ := cond
    have mem : Valid limit (c.1 a) av s a := h a
    refine ⟨mem.available _ (found before).1, ?_⟩
    rw [← exact_copy mem before lo size]
    have mask : four = false → w d ≤ 64 → (s.regs p.src).mask = 0 := by
      intro m small
      apply Known.unmasked facts
      exact mode.resolve_left (not_or.mpr ⟨by simp [m], Nat.not_lt.mpr small⟩)
    generalize s.regs p.src = y at *
    generalize w d = n at *
    subst n
    cases four
    · by_cases small : w p.src ≤ 64
      · simp [castWord, Partial.loaded, small, mask rfl small]
      · simp [castWord, Partial.loaded, small]
    · simp [castWord, Partial.loaded]
  · contradiction

theorem dest (four : Bool) (limit : Nat) (permit : Allow) (t : Cache) (i : Instruction w) :
    (Dce.info (edit four limit permit t i)).dst = (Dce.info i).dst := by
  cases i <;> try rfl
  simp only [edit]
  split
  · rfl
  · exact Plan.dest _ _ _

def scan (four : Bool) (limit : Nat) (permit : Allow) (w : Nat → Nat) (sg : Nat → Bool) :
    Scan w sg Cache four where
  empty := (fun _ => [], fun _ => .unknown)
  advance c i := ((plan w limit permit).advance c.1 i, Known.advance four c.2 i)
  rewrite := edit four limit permit
  valid c a s := (plan w limit permit).Valid four c.1 a s ∧ Known.Holds c.2 s
  start _ _ := ⟨fun _ => start, fun _ => trivial⟩
  dest := dest four limit permit
  step := by
    rintro c av s i ⟨h, facts⟩ use
    refine ⟨?_, ?_, Plan.next h i use, Known.next facts i sg four⟩
    · cases i <;> try rfl
      simp only [edit]
      split
      · rename_i x got
        have eq := (copy_ok (sg := sg) h facts got).2
        simp only [execute, Sir.step, eq]
        rfl
      · exact (Plan.read_ok h _ _ _).2
    · cases i with
      | load d a k =>
        simp only [edit]
        split
        · rename_i x got
          simpa [SSA.required, Dce.info, Dce.pureDef] using (copy_ok (sg := sg) h facts got).1
        · exact (Plan.read_ok (sg := sg) h _ _ _).1
      | _ => exact use

def rule (limit : Nat) (permit : Allow) (four : Bool) : Change.Rule four where
  rewrite u _ xs :=
    let f := scan four limit permit u.width u.signed
    f.run f.empty xs
  correct u _ _ := (scan four limit permit u.width u.signed).correct _

theorem sound (limit : Nat) (permit : Allow) (four : Bool) (u : FiniteUnit) :
    lower four ((rule limit permit four).apply u).code = lower four u.code :=
  (rule limit permit four).lower_eq _

theorem preserves (limit : Nat) (permit : Allow) (four : Bool) {u : FiniteUnit} (h : SSA.Valid u) :
    SSA.Valid ((rule limit permit four).apply u) := (rule limit permit four).valid h

#print axioms extract_eq
#print axioms exact_copy
#print axioms raw_slice
#print axioms lookup_ok
#print axioms copy_ok
#print axioms dest
#print axioms sound
#print axioms preserves
end Optimizer.Sir.Execution.Forwarding
