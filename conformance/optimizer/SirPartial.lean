import SirStoreForward

namespace Optimizer.Sir.Execution.Partial
variable {w : Nat → Nat} {l r a n : Nat} {s : Frame w} {xs : List Piece}
  {p q : Piece} {four : Bool}

structure Kept (p q : Piece) : Prop where
  src : q.src = p.src
  lower : p.start ≤ q.start
  upper : q.stop ≤ p.stop
  pos : q.low = p.low + (q.start - p.start)

/-- Every bit of the result comes either from the Store or from a piece
    whose retained portion is disjoint from the write. -/
theorem origin (h : Partition w l r xs) (m : q ∈ Projected.overlay xs p) :
    q = p ∨ ∃ old ∈ xs, Kept old q ∧ (q.stop ≤ p.start ∨ p.stop ≤ q.start) := by
  rw [Projected.overlay, List.mem_append, List.mem_cons] at m
  rcases m with left | same | right
  · obtain ⟨x, hx, step⟩ := List.mem_filterMap.mp left
    rw [Projected.piece_left] at step
    obtain ⟨_, src, lo, hi, pos⟩ := Piece.kept (h.member hx).1 (.inl step)
    refine .inr ⟨x, hx, ⟨src, lo, hi, pos⟩, .inl ?_⟩
    unfold Piece.left at step
    split at step <;> cases step
    exact Nat.min_le_right _ _
  · exact .inl same
  · obtain ⟨x, hx, step⟩ := List.mem_filterMap.mp right
    rw [Projected.piece_right] at step
    obtain ⟨_, src, lo, hi, pos⟩ := Piece.kept (h.member hx).1 (.inr step)
    refine .inr ⟨x, hx, ⟨src, lo, hi, pos⟩, .inr ?_⟩
    unfold Piece.right at step
    split at step <;> cases step
    exact Nat.le_max_right _ _

theorem Kept.valid (h : Kept p q) (ok : Represents four n a s p) :
    Represents four n a s q := by
  intro i lo hi
  rcases h with ⟨src, low, high, pos⟩
  rw [src, pos, show p.low + (q.start - p.start) + (i - q.start) =
      p.low + (i - p.start) by omega]
  exact ok _ (by omega) (by omega)

theorem update (h : Partition w l r xs) (ok : ∀ p ∈ xs, Represents four n a s p)
    (zero : p.low = 0) (m : q ∈ Projected.overlay xs p) :
    Represents four n a
      { s with world := store s.world a p.start p.bits (unpack (s.regs p.src)) } q := by
  intro i lo hi
  simp only [store, true_and, Piece.bits]
  rcases origin h m with eq | ⟨old, mem, kept, apart⟩
  · subst q
    rw [zero, Nat.zero_add, if_pos (by omega)]
  · rw [if_neg (by omega)]
    exact kept.valid (ok _ mem) i lo hi

theorem initial (four : Bool) (d a k : Nat) (s : Frame w) :
    Represents four (w d) a (write id s d (loaded four (load s.world a k (w d))))
      ⟨k, k + w d, d, 0⟩ := by
  intro i lo hi
  change k ≤ i at lo
  change i < k + w d at hi
  simp only [write, ↓reduceDIte, id_eq, Nat.zero_add]
  rw [loaded_bit, visible_twice, load_bit _ _ _ (by omega : i - k < w d),
    Nat.add_sub_of_le lo]

#print axioms origin
#print axioms Kept.valid
#print axioms update
#print axioms initial
end Optimizer.Sir.Execution.Partial

/- Realizing the expression with the Slice temporaries from synthesize_load.
   The width table reserves every input register, including the original Load
   destination. Each newly allocated register extends that set. -/
namespace Optimizer.Sir.Execution.Partial
open Coalesce (low concat packReg)
variable {w : Nat → Nat} {s : Frame w} {xs : List Piece} {four : Bool} {sg : Nat → Bool}

def slice (d src k : Nat) : Instruction w :=
  .pureOp d [src] fun _ _ vs =>
    match vs with
    | [v] => ⟨(v.word.payload >>> k).setWidth (w d), (v.word.mask >>> k).setWidth (w d)⟩
    | _ => ⟨0,0⟩

inductive Emit (w : Nat → Nat) : SSA.Set → List Piece → Code w → List Nat → Prop where
  | nil (used) : Emit w used [] [] []
  | whole {used : SSA.Set} {p : Piece} {xs code args}
      (ok : Projected.wholePiece p (w p.src))
      (next : Emit w used xs code args) :
      Emit w used (p :: xs) code (p.src :: args)
  | slice {used : SSA.Set} {p : Piece} {xs code args d}
      (part : ¬Projected.wholePiece p (w p.src)) (fresh : ¬used d) (size : w d = p.bits)
      (next : Emit w (fun r => used r ∨ r = d) xs code args) :
      Emit w used (p :: xs) (slice d p.src p.low :: code) (d :: args)

variable {used : SSA.Set} {code : Code w} {args : List Nat}

theorem prepare (out : Emit w used xs code args) (s : Frame w)
    (old : ∀ p ∈ xs, used p.src) :
    ∃ t, body four sg code s = ([], t, none) ∧ t.world = s.world ∧
      (∀ r, used r → t.regs r = s.regs r) ∧ operands t args = values xs (sources s xs) := by
  induction out generalizing s with
  | nil => exact ⟨s, rfl, rfl, fun _ _ => rfl, rfl⟩
  | @whole used p xs code args ok next ih =>
    obtain ⟨t, done, world, kept, val⟩ := ih s (fun q m => old q (by simp [m]))
    refine ⟨t, done, world, kept, ?_⟩
    change Value.mk _ (t.regs p.src) :: operands t args =
      clip p ⟨w p.src, s.regs p.src⟩ :: values xs (sources s xs)
    rw [kept _ (old p List.mem_cons_self), val, whole (v := ⟨w p.src, s.regs p.src⟩) ok]
  | @slice used p xs code args d part fresh size next ih =>
    let x := s.regs p.src
    let mid := write id s d ⟨(x.payload >>> p.low).setWidth (w d), (x.mask >>> p.low).setWidth (w d)⟩
    obtain ⟨t, done, world, kept, val⟩ := ih mid (fun q m => .inl (old q (by simp [m])))
    have before (r) (hr : used r) : mid.regs r = s.regs r := by
      have ne : d ≠ r := fun eq => fresh (eq.symm ▸ hr)
      simp [mid, write, ne]
    refine ⟨t, ?_, world, fun r hr => (kept _ (.inl hr)).trans (before _ hr), ?_⟩
    · change (let (es, u, result) := body four sg code mid; ([] ++ es, u, result)) = _
      rw [done]; rfl
    · have same : sources mid xs = sources s xs := by
        apply List.map_congr_left
        intro r hr
        obtain ⟨q, m, rfl⟩ := List.mem_map.mp hr
        simp only [before _ (old q (by simp [m]))]
      change Value.mk _ (t.regs d) :: operands t args =
        clip p ⟨w p.src, s.regs p.src⟩ :: values xs (sources s xs)
      rw [kept d (.inr rfl), val, same]
      simp only [mid, x, write, clip, ↓reduceDIte]
      rw [size]

def finishLoad (dst : Nat) : List Nat → Instruction w
  | [r] => .localOp (.ident dst r)
  | args => packReg dst args.reverse

theorem single_value (v : Value) : concat [v] = v := by
  cases v with
  | mk n x =>
    have aux {m : Nat} (h : n = m) : (⟨m, x.payload.cast h, x.mask.cast h⟩ : Value) = ⟨n, x⟩ := by
      cases h; rfl
    simp [concat, Coalesce.cat]
    exact (Value.mk.inj (aux (Nat.zero_add n).symm)).2

theorem emitted (d : Nat) (args : List Nat) (s : Frame w)
    (size : (concat (operands s args).reverse).width = w d) :
    execute four sg (finishLoad d args) s =
      ([], write id s d (low (w d) (concat (operands s args).reverse)).word, none) := by
  match args with
  | [r] =>
    simp only [operands, List.map_cons, List.map_nil, List.reverse_cons,
      List.reverse_nil, List.nil_append, single_value] at size
    change w r = w d at size
    rw [show (operands s [r]).reverse = [⟨w r,s.regs r⟩] from rfl, single_value]
    simp [finishLoad, execute, step, castWord, low, Nat.not_lt.mpr (Nat.le_of_eq size.symm)]
  | [] => rfl
  | _ :: _ :: _ =>
    rw [show (operands s (_ :: _ :: _)).reverse = _ from List.map_reverse.symm]
    rfl

#print axioms prepare
#print axioms single_value
#print axioms emitted
end Optimizer.Sir.Execution.Partial

namespace Optimizer.Sir.Execution.Partial
open Coalesce (low concat)
variable {w : Nat → Nat} {s : Frame w} {xs : List Piece} {four : Bool} {sg : Nat → Bool}
  {used : SSA.Set} {code : Code w} {args : List Nat} {k a d : Nat}

theorem clean (xs : List Piece) (s : Frame w)
    (two : ∀ p ∈ xs, (s.regs p.src).mask = 0) :
    (result s xs).word.mask = 0 := by
  induction xs with
  | nil => rfl
  | cons p xs ih =>
    rw [cons]
    have first := two _ List.mem_cons_self
    have rest := ih (fun q h => two q (List.mem_cons_of_mem _ h))
    simp [Coalesce.cat, clip, first, rest]

/-- In the two-state ABI a narrow result carries no mask. A four-state
    simulation has no side condition on any source mask. The wide path
    also works with arbitrary masks. -/
def Mode (four : Bool) (n : Nat) (s : Frame w) (xs : List Piece) :=
  four = true ∨ 64 < n ∨ ∀ p ∈ xs, (s.regs p.src).mask = 0

theorem Mode.base (s : Frame w) (four : Bool) (d a k : Nat) :
    Mode four (w d) (write id s d (loaded four (load s.world a k (w d)))) [⟨k,k + w d,d,0⟩] := by
  by_cases fast : four = false ∧ w d ≤ 64
  · right; right
    simp [write,loaded,fast.1,fast.2]
  · cases four
    · exact .inr (.inl (by simp at fast; exact fast))
    · exact .inl rfl

/-- Overlay only creates fragments of the previous sources and the
    incoming store. Test the width of the original Load for every store. -/
theorem Mode.overlay {l n : Nat} {p : Piece} {known : Option Bool}
    (old : Mode four n s xs) (part : Partition w l (l+n) xs)
    (clear : known.getD true → (s.regs p.src).mask = 0)
    (pass : Projected.forwardPlanes four n known) :
    Mode four n {s with world := store s.world a p.start p.bits (unpack (s.regs p.src))}
      (Projected.overlay xs p) := by
  rcases old with h | h | h
  · exact .inl h
  · exact .inr (.inl h)
  by_cases slow : four = true ∨ 64 < n
  · exact slow.elim Or.inl (fun k => .inr (.inl k))
  right; right
  intro q mem
  change (s.regs q.src).mask = 0
  rcases origin part mem with eq | ⟨r,hr,kept,_⟩
  · rw [eq]
    apply clear
    simp only [Projected.forward_planes,Bool.or_eq_true,decide_eq_true_eq] at pass
    exact pass.resolve_left slow
  · rw [kept.src]; exact h r hr

theorem actual (h : Partition w k (k+w d) xs)
    (ok : ∀ p ∈ xs, Represents four (w d) a s p) (mode : Mode four (w d) s xs) :
    (low (w d) (result s xs)).word = loaded four (load s.world a k (w d)) := by
  refine Eq.trans ?_ (reconstruct h ok)
  rcases mode with h | h | h
  · subst four; rfl
  · cases four <;> simp [loaded, low, Nat.not_le.mpr h]
  · unfold loaded
    split
    · rfl
    split
    · simp [low, clean xs s h]
    · rfl

/-- Equality after executing all private slices followed by Ident or
    Concat. All pre-existing registers other than the Load destination,
    including any registers not referenced by the packing plan, survive. -/
theorem emit (out : Emit w used xs code args) (old : ∀ p ∈ xs, used p.src)
    (h : Partition w k (k+w d) xs) (ok : ∀ p ∈ xs, Represents four (w d) a s p)
    (mode : Mode four (w d) s xs) :
    ∃ t, body four sg (code ++ [finishLoad d args]) s = ([], t, none) ∧
      t.world = s.world ∧
      t.regs d = loaded four (load s.world a k (w d)) ∧
      ∀ r, used r → d ≠ r → t.regs r = s.regs r := by
  obtain ⟨mid, done, world, kept, val⟩ := prepare (four := four) (sg := sg) out s old
  have same : concat (operands mid args).reverse = result s xs := by
    rw [val, result, packed, Projected.piece_order]
  have width : (concat (operands mid args).reverse).width = w d := by
    rw [same, size h]; omega
  rw [body_append, done]
  simp only [body, emitted (four := four) (sg := sg) d args mid width, List.nil_append]
  refine ⟨_, rfl, world, ?_, ?_⟩
  · simp [write]
    rw [same]; exact actual h ok mode
  · intro r live ne; simp [write, ne, kept _ live]

#print axioms Mode.base
#print axioms Mode.overlay
#print axioms clean
#print axioms actual
#print axioms emit
end Optimizer.Sir.Execution.Partial

namespace Optimizer.Sir.Execution.Partial
open MemoryScan
variable {w : Nat → Nat} {s : Frame w} {av : SSA.Set} {four : Bool}
  {limit a k n x : Nat}

structure Cache where
  base : Piece
  parts : List Piece
  dirty : Bool

def record (limit d k n : Nat) :=
  (Projected.piece limit d k n).map fun base => Cache.mk base [base] false

def overlay (limit : Nat) (t : Option Cache) (k n x : Nat) (observed : Bool) : Option Cache := do
  if observed then none else
    let c ← t
    let p ← Projected.piece limit x k n
    if Projected.coversPiece c.base p then
      some { c with parts := Projected.overlay c.parts p, dirty := true }
    else none

def kill (t : Option Cache) (d : Nat) : Option Cache :=
  t.filter fun c => !c.parts.any (fun p => p.src == d)

def lookup (w : Nat → Nat) (t : Option Cache) (d k : Nat) : Option (Replacement (w d)) := do
  let c ← t
  if Projected.rebuild c.base k (w d) c.dirty then
    some ⟨c.parts.map Piece.src, fun four vs =>
      loaded four (Coalesce.low (w d) (packed c.parts vs)).word⟩
  else none

structure Tracks (four : Bool) (c : Cache) (av : SSA.Set) (s : Frame w) (a : Nat) : Prop where
  partition : Partition w c.base.start c.base.stop c.parts
  available : ∀ p ∈ c.parts, av p.src
  values : ∀ p ∈ c.parts, Represents four c.base.bits a s p

def Valid (four : Bool) (t : Option Cache) (av : SSA.Set) (s : Frame w) (a : Nat) :=
  ∀ c, t = some c → Tracks four c av s a

variable {t : Option Cache}

theorem assigned (h : Valid four t av s a) (d : Nat) (v : Word (w d)) :
    Valid four (kill t d) (Def av d) (write id s d v) a := by
  intro c hc
  rw [kill, Option.filter_eq_some_iff] at hc
  have old := h c hc.1
  refine ⟨old.partition, fun p m => .inl (old.available p m), ?_⟩
  intro p m i lo hi
  have ne : d ≠ p.src := by
    intro eq
    have missing := hc.2
    simp [eq] at missing
    exact missing p m rfl
  simpa only [write, ne, ↓reduceDIte] using old.values p m i lo hi

theorem framed (h : Valid four t av s a) {m : Memory} (eq : m a = s.world a) :
    Valid four t av {s with world := m} a := by
  intro c hc
  have old := h c hc
  refine ⟨old.partition, old.available, ?_⟩
  intro p mem i lo hi
  simpa only [eq] using old.values p mem i lo hi

theorem recorded (limit d k : Nat) :
    Valid four (record limit d k (w d)) (Def av d) (loadState four s d a k) a := by
  intro c hc
  rw [record, Option.map_eq_some_iff] at hc
  obtain ⟨base, hb, rfl⟩ := hc
  rw [Projected.piece_eq] at hb
  obtain ⟨rfl, pos, _⟩ := Piece.made hb
  constructor
  · exact .cons (by simp [Piece.fits, Piece.bits, pos]) (.nil _)
  · simp [Def]
  · simpa [Piece.bits, loadState] using initial four d a k s

theorem stored (limit : Nat) (obs : Bool) (h : Valid four t av s a)
    (fit : n ≤ w x) (use : n ≠ 0 → av x) :
    Valid four (overlay limit t k n x obs) av (storeState s a k n x) a := by
  intro c hc
  unfold overlay at hc
  split at hc
  · contradiction
  obtain ⟨b, prev, step⟩ := Option.bind_eq_some_iff.mp hc
  obtain ⟨p, part, hc⟩ := Option.bind_eq_some_iff.mp step
  rw [Projected.piece_eq] at part
  obtain ⟨eq, pos, _⟩ := Piece.made part
  split at hc
  · rename_i inside
    rw [Projected.piece_contains, Piece.contains, decide_eq_true_eq] at inside
    cases hc
    have old := h b prev
    have good : p.fits w := by rw [eq]; simp [Piece.fits, Piece.bits, pos, fit]
    constructor
    · exact old.partition.overlay good inside.1 inside.2
    · intro q m
      rcases origin old.partition m with same | ⟨r, mem, kept, _⟩
      · rw [same, eq]; exact use (by omega)
      · rw [kept.src]; exact old.available _ mem
    · intro q m
      have updated := update old.partition old.values (p := p) (by rw [eq]) m
      subst p
      simpa [Piece.bits, storeState] using updated
  · contradiction

#print axioms assigned
#print axioms framed
#print axioms recorded
#print axioms stored
end Optimizer.Sir.Execution.Partial

namespace Optimizer.Sir.Execution.Partial
open MemoryScan
variable {w : Nat → Nat} {s : Frame w} {av : SSA.Set} {four : Bool} {a d k : Nat}
  {t : Option Cache} {r : Replacement (w d)}

theorem lookup_ok (h : Valid four t av s a) (hit : lookup w t d k = some r) :
    (∀ x ∈ r.args, av x) ∧
    r.eval four (operands s r.args) = loaded four (load s.world a k (w d)) := by
  obtain ⟨c, old, step⟩ := Option.bind_eq_some_iff.mp hit
  split at step
  · rename_i matches'
    obtain ⟨lo, hi, _⟩ := Projected.piece_read _ _ _ _ |>.mp matches'
    cases step
    have facts := h c old
    constructor
    · intro x hx
      obtain ⟨p,m,rfl⟩ := List.mem_map.mp hx
      exact facts.available _ m
    · have range := facts.partition
      rw [lo, hi] at range
      exact reconstruct range (by simpa [Piece.bits, lo, hi] using facts.values)
  · contradiction

def plan (w : Nat → Nat) (limit : Nat) : Plan w (Option Cache) where
  empty := none
  kill := kill
  read _ d k := record limit d k (w d)
  put := overlay limit
  get := lookup w
  valid := Valid
  start _ _ _ _ _ := by simp
  assign _ _ _ _ _ _ _ h := assigned h _ _
  frame _ _ _ _ _ _ h eq := framed h eq
  load _ _ _ _ _ _ _ _ := recorded _ _ _
  store _ _ _ _ _ _ _ _ _ := stored _ _
  lookup _ _ _ _ _ _ _ _ := lookup_ok

def rule (limit : Nat) (four : Bool) : Change.Rule four where
  rewrite u _ := (plan u.width limit).block u.signed four
  correct u _ _ := (plan u.width limit).correct _ _ _

theorem sound (limit : Nat) (four : Bool) (u : FiniteUnit) :
    lower four ((rule limit four).apply u).code = lower four u.code := (rule limit four).lower_eq _

theorem preserves (limit : Nat) (four : Bool) {u : FiniteUnit} (h : SSA.Valid u) :
    SSA.Valid ((rule limit four).apply u) := (rule limit four).valid h

#print axioms lookup_ok
#print axioms sound
#print axioms preserves
end Optimizer.Sir.Execution.Partial

namespace Optimizer.Sir.Execution.Partial.Examples
open Dce
private def w (_ : Nat) := 8
private def known := record 255 0 13 8
private def first := overlay 255 known 15 4 1 false
private def second := overlay 255 first 16 2 2 false

theorem remaining :
    second.map Cache.parts = some
      [⟨13,15,0,0⟩, ⟨15,16,1,0⟩, ⟨16,18,2,0⟩, ⟨18,19,1,3⟩, ⟨19,21,0,6⟩] := rfl

private def changed (xs : Code w) :=
  (plan w 255).block (fun _ => false) true <|
    [.load 0 7 13, .store 7 15 2 1 (by decide)] ++ xs ++ [.load 2 7 13]

private def deps (xs : Code w) := ((changed xs).getLast?.map info).map Info.uses

theorem barriers :
    deps [] = some [0, 1, 0] ∧
    deps [.commit 1 8 13 8 []] = some [0, 1, 0] ∧
    deps [.commit 1 7 13 8 []] = some [] ∧
    deps [.store 7 255 2 1 (by decide)] = some [] ∧
    deps [.observedStore 7 16 1 1 (by decide) [(0,1)] []] = some [] :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

/-- Before the correction the middle operand was the entire 8-bit
    register. A Concat would then require a 14-bit destination. -/
theorem narrow :
    let args : List Value := [⟨8, 0, 0⟩, ⟨8, 0xfd, 0xfe⟩, ⟨8, 0, 0⟩]
    let bits := packed [⟨13,15,0,0⟩, ⟨15,17,1,0⟩, ⟨17,21,0,4⟩] args
    bits.width = 8 ∧ bits.word.payload.toNat = 4 ∧ bits.word.mask.toNat = 8 :=
  ⟨rfl, rfl, rfl⟩

#print axioms remaining
#print axioms barriers
#print axioms narrow
end Optimizer.Sir.Execution.Partial.Examples
