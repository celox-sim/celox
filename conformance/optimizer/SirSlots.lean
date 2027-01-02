import SirPasses
import SirVisibility

/- Lift a visible-memory simulation to all blocks of a CFG. -/
namespace Optimizer.Sir.Execution.Visibility
variable {w : Nat → Nat} {v : Live} {s t : Frame w}

theorem transfer_eq {ps args : List Nat} (fit : ps.map w = args.map w)
    (h : Agree v s t) {l r : Frame w} (acc : Agree v l r) :
    ∃ x y, transfer s ps args l = some x ∧ transfer t ps args r = some y ∧ Agree v x y := by
  induction ps generalizing args l r with
  | nil =>
    cases args with
    | nil => exact ⟨_, _, rfl, rfl, acc⟩
    | cons => contradiction
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons a args =>
      obtain ⟨eq, rest⟩ := List.cons.inj fit
      simp only [transfer, eq.symm, ↓reduceDIte, h.regs]
      exact ih rest (acc.write _ _)

abbrev Edit (w : Nat → Nat) := Nat → List (Instruction w) → List (Instruction w)

def rewrite (u : ExecutionUnit) (f : Edit u.width) : ExecutionUnit :=
  {u with blocks := fun pc => (u.blocks pc).map fun b =>
    {b with instructions := f pc b.instructions}}

def apply (u : FiniteUnit) (f : Edit u.code.width) : FiniteUnit where
  code := rewrite u.code f
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨orig, h, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers pc orig h
  valid := by
    have same : layout (rewrite u.code f) = layout u.code := by
      funext pc
      simp only [layout, rewrite, Option.map_map]
      rfl
    unfold validCFG
    rw [same]
    exact u.valid

def rel (v : Live) (pc : Nat) (s : Frame w) (pc' : Nat) (t : Frame w) :=
  pc = pc' ∧ Agree v s t

theorem unit_sound (four : Bool) (u : FiniteUnit) (f : Edit u.code.width)
    (ok : ∀ pc b, u.code.blocks pc = some b → Sim v b.instructions (f pc b.instructions)) :
    RelatedOn (Same v) (lower four u.code) (lower four (rewrite u.code f)) := by
  refine ⟨rel v, by simp [lower, signature, rewrite, Option.map_map, Function.comp_def], fun _ _ h _ => ⟨rfl, rfl, h⟩, ?_⟩
  rintro pc s _ t ⟨rfl, h⟩
  simp only [lower, rewrite]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl, .exit _ h.world⟩
  | some b =>
    obtain ⟨events, status, same⟩ := ok pc b hb four u.code.signed h
    refine ⟨events, ?_⟩
    simp only [Option.map_some, status]
    cases (body four u.code.signed (f pc b.instructions) t).2.2 with
    | some => exact .exit _ same.world
    | none =>
      have eq : choose b.term (body four u.code.signed (f pc b.instructions) t).2.1 =
          choose b.term (body four u.code.signed b.instructions s).2.1 := by
        generalize b.term = k
        cases k <;> simp only [choose, same.regs]
      simp only [finish, eq]
      cases choice : choose b.term (body four u.code.signed b.instructions s).2.1 with
      | inr => exact .exit _ same.world
      | inl e =>
        obtain ⟨target, ht, fit⟩ := FiniteUnit.target_block hb (choose_mem choice)
        obtain ⟨x, y, left, right, next⟩ := transfer_eq fit same same
        simp only [ht, Option.map_some, Option.bind_some, left, right]
        exact .go ⟨rfl, next⟩

#print axioms transfer_eq
#print axioms unit_sound
end Optimizer.Sir.Execution.Visibility

namespace Optimizer.Sir.Execution.Publication

/-- A private WORKING range has no external reader. All other bits of
    both planes, including every STABLE bit, remain observable. -/
def Range.view (p : Range) (m : Memory) : Memory :=
  fun a i => if a = p.src ∧ p.off ≤ i ∧ i < p.off + p.bits then ⟨false, false⟩ else m a i

theorem Range.observes (p : Range) : Observes (Visibility.Same p.publicCell) p.view := by
  apply Visibility.observes
  intro m n h
  funext a i
  unfold view
  split
  · rfl
  · rename_i hx
    exact h a i hx

/-- The caller supplies a finite inventory so that every root, including
    update groups selected only at run time, participates in the guard. -/
structure Inventory where
  units : List FiniteUnit
  roots : Roots (Fin units.length)

namespace Inventory

variable (p : Inventory)

def original : Roots FiniteUnit := p.roots.map p.units.get

def checked (test : FiniteUnit → Bool) (apply : FiniteUnit → FiniteUnit) : Roots FiniteUnit :=
  if p.units.all test then p.roots.map (fun i => apply (p.units.get i)) else p.original

theorem checked_sound (four : Bool) (slot : Range)
    (test : FiniteUnit → Bool) (apply : FiniteUnit → FiniteUnit)
    (ok : ∀ u, test u → RelatedOn (Visibility.Same slot.publicCell)
      (Execution.lower four u.code) (Execution.lower four (apply u).code)) :
    Equivalent four slot.view (p.original.map FiniteUnit.code)
      ((p.checked test apply).map FiniteUnit.code) := by
  unfold checked
  split
  · rename_i all
    have h := equivalent_on p.roots (fun i => (p.units.get i).code)
      (fun i => (apply (p.units.get i)).code) four slot.observes
      (fun i => ok _ (List.all_eq_true.mp all _ (List.get_mem ..)))
    simpa only [original, Roots.map, List.map_map, Option.map_map, Function.comp_def] using h
  · exact fun _ _ => rfl

end Inventory

/-- Structural preservation for a transformation that leaves every
    terminator, parameter and register definition in place. -/
theorem preserves {u : FiniteUnit} {f : Visibility.Edit u.code.width}
    (h : SSA.Valid u)
    (edit : ∀ pc b, u.code.blocks pc = some b →
      SSA.Edit (fun _ => true) b.instructions (f pc b.instructions)) :
    SSA.Valid (Visibility.apply u f) := by
  apply SSA.Changes.preserves (track := fun _ => true) _ h
  refine ⟨rfl, rfl, ?_, ?_⟩
  · intro pc b hb
    simp only [Visibility.apply, Visibility.rewrite, hb, Option.map_some]
    exact ⟨_, rfl, (List.filter_eq_self.mpr (fun _ _ => rfl)).symm,
      edit pc b hb, fun _ hr => ⟨hr, rfl⟩, rfl⟩
  · intro pc hb
    simp [Visibility.apply, Visibility.rewrite, hb]

#print axioms Range.observes
#print axioms Inventory.checked_sound
#print axioms preserves
end Optimizer.Sir.Execution.Publication

/- A forward analysis for one dense WORKING range. A bit starts
   unconstrained. A seed makes it equal to STABLE. A pending write makes
   STABLE private until the next publication. A join admits all incoming
   states, including the initial state at a loop header. -/
namespace Optimizer.Sir.Execution.RoundTrip
open Publication (Range Safe)
variable {w : Nat → Nat} {p : Range}

inductive Flag where
  | uninitialized
  | clean
  | pending
  deriving DecidableEq, Repr

abbrev Facts := Nat → Flag

inductive Kind where
  | seed
  | publish
  | write
  | old
  | staged
  | other
  deriving DecidableEq

structure Op where
  kind : Kind
  off : Nat
  bits : Nat

namespace Op

def hit (a : Op) (i : Nat) := decide (a.off ≤ i ∧ i < a.off + a.bits)

def ready (a : Op) (i : Nat) (x : Flag) : Bool :=
  !a.hit i || match a.kind with
    | .old | .seed => Projected.canRedirect (decide (x = .pending)) false
    | .staged | .publish => Projected.canRedirect false (decide (x = .uninitialized))
    | .write | .other => true

theorem ready_eq (a : Op) (i : Nat) (x : Flag) :
    a.ready i x = (!a.hit i || match a.kind with
      | .old | .seed => decide (x ≠ .pending)
      | .staged | .publish => decide (x ≠ .uninitialized)
      | .write | .other => true) := by
  cases a with
  | mk kind k n => cases kind <;> simp [ready, Projected.can_redirect]

def next (a : Op) (i : Nat) (x : Flag) : Flag :=
  if a.hit i then match a.kind with
    | .seed | .publish => .clean
    | .write => .pending
    | _ => x
  else x

def update (a : Op) (f : Facts) : Facts := fun i => a.next i (f i)

end Op

def inside (p : Range) (k n : Nat) :=
  decide (p.off ≤ k ∧ k + n ≤ p.off + p.bits)

theorem within {k n} (h : inside p k n) (i : Nat) (lo : k ≤ i) (hi : i < k+n) :
    p.inside i := by
  simp only [inside, decide_eq_true_eq, Range.inside] at *
  omega

/-- Decoded operations carry their source and lowered form by construction.
    The check for the rest of the instruction set is syntactic. -/
inductive Action (p : Range) (w : Nat → Nat) where
  | seed (k n : Nat)
  | publish (k n : Nat)
  | write (k n r : Nat) (fit : n ≤ w r)
  | old (d k : Nat)
  | staged (d k : Nat)
  | other (i : Instruction w)

namespace Action

def source : Action p w → Instruction w
  | .seed k n => .commit p.dst p.src k n []
  | .publish k n => .commit p.src p.dst k n []
  | .write k n r fit => .store p.src k n r fit
  | .old d k => .load d p.dst k
  | .staged d k => .load d p.src k
  | .other i => i

def target : Action p w → List (Instruction w)
  | .seed k n => if Projected.keepCopy true true then [.commit p.dst p.src k n []] else []
  | .publish k n => if Projected.keepCopy false true then [.commit p.src p.dst k n []] else []
  | .write k n r fit => [.store (Projected.redirect p.src (some p.dst)) k n r fit]
  | .old d k => [.load d p.dst k]
  | .staged d k => [.load d (Projected.redirect p.src (some p.dst)) k]
  | .other i => [i]

def op : Action p w → Op
  | .seed k n => ⟨.seed, k, n⟩
  | .publish k n => ⟨.publish, k, n⟩
  | .write k n .. => ⟨.write, k, n⟩
  | .old d k => ⟨.old, k, w d⟩
  | .staged d k => ⟨.staged, k, w d⟩
  | .other _ => ⟨.other, 0, 0⟩

/-- An instruction can also be left in place if it touches neither
    address of the publication. Keep opaque evaluators out of this
    syntactic test, since even a pure one can inspect memory. -/
def separate (p : Range) (a : Nat) := a != p.src && a != p.dst

def independent (p : Range) : Instruction w → Bool
  | .load _ a .. | .store a .. | .observedStore a .. => separate p a
  | .commit a b .. => separate p a && separate p b
  | .localOp (.other (.region _)) | .pureOp .. | .effect .. => false
  | _ => true

def legal (a : Action p w) : Bool :=
  match a with
  | .other i => Sink.safe p i || independent p i
  | _ => inside p a.op.off a.op.bits

def decode (p : Range) (i : Instruction w) : Action p w :=
  match i with
  | .store a k n r fit => if a = p.src then .write k n r fit else .other i
  | .load d a k =>
    if a = p.src then .staged d k
    else if a = p.dst then .old d k else .other i
  | .commit a b k n [] =>
    if a = p.src ∧ b = p.dst then .publish k n
    else if a = p.dst ∧ b = p.src then .seed k n else .other i
  | _ => .other i

theorem source_decode (p : Range) (i : Instruction w) : (decode p i).source = i := by
  cases i with
  | store => simp only [decode]; split <;> simp_all [source]
  | load =>
    simp only [decode]
    split
    · rename_i h; simp [source, h]
    · split
      · rename_i h; simp [source, h]
      · rfl
  | commit _ _ _ _ tr =>
    cases tr with
    | nil =>
      simp only [decode]
      split
      · rename_i h; simp [source, h.1, h.2]
      · split
        · rename_i h; simp [source, h.1, h.2]
        · rfl
    | cons => rfl
  | _ => rfl

theorem edit (a : Action p w) :
    SSA.Edit (fun _ => true) [a.source] a.target := by
  cases a with
  | seed | publish => exact .drop (by intro _ h; contradiction) .nil
  | write k n r =>
    cases n <;> exact .keep rfl (fun _ h => ⟨h, rfl⟩) .nil
  | old | staged | other => exact .keep rfl (fun _ h => ⟨h, rfl⟩) .nil

end Action

def script (p : Range) (xs : List (Instruction w)) := xs.map (Action.decode p)
def source (xs : List (Action p w)) := xs.map Action.source
def target (xs : List (Action p w)) := xs.flatMap Action.target
def ops (xs : List (Action p w)) := xs.map Action.op

theorem source_script (p : Range) (xs : List (Instruction w)) :
    source (script p xs) = xs := by simp [script, source, Function.comp_def, Action.source_decode]

def walk (i : Nat) : List Op → Flag → Flag
  | [], x => x
  | a :: rest, x => walk i rest (a.next i x)

def ready (i : Nat) : List Op → Flag → Bool
  | [], _ => true
  | a :: rest, x => a.ready i x && ready i rest (a.next i x)

#print axioms Op.ready_eq
#print axioms Action.source_decode
#print axioms Action.edit
#print axioms source_script
end Optimizer.Sir.Execution.RoundTrip

/- The data-flow decision is constant on each fragment determined by
   access endpoints. No enumeration up to a declared signal width. -/
namespace Optimizer.Sir.Execution.RoundTrip
open Publication (Range)

def cuts (xs : List Op) := xs.flatMap fun a => [a.off, a.off + a.bits]

def anchor (lo i : Nat) : List Nat → Nat
  | [] => lo
  | x :: xs =>
    let a := anchor lo i xs
    if a < x ∧ x ≤ i then x else a

theorem anchor_ok {lo i : Nat} (h : lo ≤ i) (xs : List Nat) :
    anchor lo i xs ∈ lo :: xs ∧ lo ≤ anchor lo i xs ∧ anchor lo i xs ≤ i ∧
    ∀ x ∈ xs, x ≤ i → x ≤ anchor lo i xs := by
  induction xs with
  | nil => simp [anchor, h]
  | cons x xs ih =>
    obtain ⟨mem, min, max, largest⟩ := ih
    rw [anchor]
    split
    · refine ⟨by simp, by omega, by omega, ?_⟩
      intro y hy le
      rcases List.mem_cons.mp hy with rfl | h
      · exact Nat.le_refl _
      · have := largest _ h le; omega
    · refine ⟨by simp only [List.mem_cons] at mem ⊢; grind only, min, max, ?_⟩
      intro y hy le
      rcases List.mem_cons.mp hy with rfl | h
      · omega
      exact largest _ h le

def boundaries (u : FiniteUnit) (p : Range) :=
  u.rows fun _ b => cuts (ops (script p b.instructions))

def point (u : FiniteUnit) (p : Range) (i : Nat) :=
  anchor p.off i (boundaries u p)

variable {u : FiniteUnit} {p : Range} {i : Nat}

theorem point_ok (u : FiniteUnit) (h : p.inside i) :
    point u p i ∈ p.off :: boundaries u p ∧ p.inside (point u p i) := by
  obtain ⟨mem, min, max, _⟩ := anchor_ok h.1 (boundaries u p)
  exact ⟨mem, min, Nat.lt_of_le_of_lt max h.2⟩

theorem same_hit (h : p.inside i) {a : Op}
    (mem : a.off ∈ boundaries u p) (endp : a.off + a.bits ∈ boundaries u p) :
    a.hit (point u p i) = a.hit i := by
  obtain ⟨_, _, max, largest⟩ := anchor_ok h.1 (boundaries u p)
  have lo := largest _ mem
  have hi := largest _ endp
  unfold Op.hit point
  apply decide_eq_decide.mpr
  omega

theorem fragments (h : p.inside i) {xs : List Op} (sub : cuts xs ⊆ boundaries u p) (x : Flag) :
    walk (point u p i) xs x = walk i xs x ∧
    ready (point u p i) xs x = ready i xs x := by
  induction xs generalizing x with
  | nil => exact ⟨rfl, rfl⟩
  | cons a xs ih =>
    have rows : a.off :: (a.off + a.bits) :: cuts xs ⊆ boundaries u p := sub
    have hit := same_hit (a := a) h (rows (by simp)) (rows (by simp))
    have next : a.next (point u p i) x = a.next i x := by simp only [Op.next, hit]
    have test : a.ready (point u p i) x = a.ready i x := by simp only [Op.ready, hit]
    obtain ⟨walk_eq, ready_eq⟩ :=
      ih (fun _ hx => rows (List.mem_cons_of_mem _ (List.mem_cons_of_mem _ hx))) (a.next i x)
    simp only [walk, ready, test, next, walk_eq, ready_eq, and_self]

#print axioms anchor_ok
#print axioms fragments
end Optimizer.Sir.Execution.RoundTrip

namespace Optimizer.Sir.Execution.RoundTrip
open Worklist
open Publication (Range)

def flags := [Flag.uninitialized, .clean, .pending]

theorem enumerated (x : Flag) : x ∈ flags := by cases x <;> simp [flags]

variable {p : Range} {u : FiniteUnit} {pc i : Nat}

def rows {w} (p : Range) (i pc : Nat) (b : Block w) : Graph (Nat × Flag) :=
  flags.map fun x => ((pc, x),
    (successors b.term).map fun e => (e.target, walk i (ops (script p b.instructions)) x))

def reachable (u : FiniteUnit) (p : Range) (j : Nat) :=
  mark .onPush (u.rows (rows p j)) [(u.code.entry, Flag.uninitialized)]

def atBit (u : FiniteUnit) (p : Range) (pc : Nat) (b : Block u.code.width) (j : Nat) :=
  flags.all fun x =>
    let xs := ops (script p b.instructions)
    if (pc, x) ∈ reachable u p j then
      ready j xs x && (!(successors b.term).isEmpty || decide (walk j xs x ≠ .pending))
    else true

def checkBlock (u : FiniteUnit) (p : Range) (pc : Nat) (b : Block u.code.width) :=
  (script p b.instructions).all Action.legal &&
    (p.off :: boundaries u p).all (atBit u p pc b)

def accepts (u : FiniteUnit) (p : Range) : Bool :=
  (u.rows fun pc b => [checkBlock u p pc b]).all id

def Reaches (u : FiniteUnit) (p : Range) (pc : Nat) (f : Facts) :=
  ∀ i, p.inside i → (pc, f i) ∈ reachable u p (point u p i)

theorem start (u : FiniteUnit) (p : Range) :
    Reaches u p u.code.entry (fun _ => .uninitialized) :=
  fun _ _ => (mark_spec ..).1 List.mem_cons_self

theorem edge {b : Block u.code.width} (hb : u.code.blocks pc = some b)
    {f : Facts} (h : Reaches u p pc f) {e : Edge} (he : e ∈ successors b.term) :
    Reaches u p e.target (fun i => walk i (ops (script p b.instructions)) (f i)) := by
  intro i hi
  have sub : cuts (ops (script p b.instructions)) ⊆ boundaries u p :=
    FiniteUnit.rows_subset hb (fun _ b => cuts (ops (script p b.instructions)))
  have row := FiniteUnit.rows_subset hb (rows p (point u p i))
    (List.mem_map_of_mem (enumerated (f i)))
  have reached := (mark_spec .onPush _ _).2.1.row row (h i hi)
  simp only [← (fragments hi sub (f i)).1]
  exact reached (List.mem_map_of_mem he)

structure Checked {w} (p : Range) (f : Facts) (b : Block w) : Prop where
  legal : (script p b.instructions).all Action.legal
  safe : ∀ i, p.inside i → ready i (ops (script p b.instructions)) (f i)
  exit : successors b.term = [] → ∀ i, p.inside i →
    walk i (ops (script p b.instructions)) (f i) ≠ .pending

theorem checked {b : Block u.code.width} (hb : u.code.blocks pc = some b)
    {f : Facts} (h : Reaches u p pc f) (ok : accepts u p) : Checked p f b := by
  have atBlock : checkBlock u p pc b := List.all_eq_true.mp ok _ (FiniteUnit.rows_subset hb
    (fun pc b => [checkBlock u p pc b]) List.mem_cons_self)
  obtain ⟨legal, valid⟩ := Bool.and_eq_true_iff.mp atBlock
  have sub : cuts (ops (script p b.instructions)) ⊆ boundaries u p :=
    FiniteUnit.rows_subset hb (fun _ b => cuts (ops (script p b.instructions)))
  have pointwise (i) (hi : p.inside i) :
      ready i (ops (script p b.instructions)) (f i) = true ∧
      (successors b.term = [] → walk i (ops (script p b.instructions)) (f i) ≠ .pending) := by
    have test := List.all_eq_true.mp valid _ (point_ok u hi).1
    have yes := List.all_eq_true.mp test _ (enumerated (f i))
    obtain ⟨same, same'⟩ := fragments hi sub (f i)
    simp only [if_pos (h i hi), same, same', Bool.and_eq_true] at yes
    exact ⟨yes.1, fun exit => by simpa [exit] using yes.2⟩
  exact ⟨legal, fun i hi => (pointwise i hi).1, fun exit i hi => (pointwise i hi).2 exit⟩

#print axioms start
#print axioms edge
#print axioms checked
end Optimizer.Sir.Execution.RoundTrip

namespace Optimizer.Sir.Execution.RoundTrip
open Publication (Range Apart)
open SplitCommit (copy cell)
variable {w : Nat → Nat} {p : Range} {s t : Frame w} {f : Facts}

/-- The redirected stable bit holds the old value until a pending
    definition, and the private value after initialization. Both equalities
    hold in the clean state. -/
structure Agree (p : Range) (f : Facts) (s t : Frame w) : Prop where
  outside : Apart p s t
  old : ∀ i, p.inside i → f i ≠ .pending → s.world p.dst i = t.world p.dst i
  staged : ∀ i, p.inside i → f i ≠ .uninitialized → s.world p.src i = t.world p.dst i

theorem Agree.start (h : Visibility.Agree p.publicCell s t) :
    Agree p (fun _ => .uninitialized) s t := by
  refine ⟨⟨h.regs, ?_⟩, ?_, fun _ _ no => False.elim (no rfl)⟩
  · exact fun a i hx => h.world a i (fun eq => hx ⟨.inl eq.1, eq.2⟩)
  · exact fun i _ _ => h.world _ _ (fun eq => p.distinct eq.1.symm)

theorem Agree.finish (h : Agree p f s t) (clean : ∀ i, p.inside i → f i ≠ .pending) :
    Visibility.Agree p.publicCell s t := by
  refine ⟨h.outside.regs, ?_⟩
  intro a i outside
  by_cases hit : p.privateCell a i
  · have eq : a = p.dst := hit.1.resolve_left (fun hs => outside ⟨hs, hit.2⟩)
    subst a
    exact h.old i hit.2 (clean i hit.2)
  exact h.outside.memory _ _ hit

theorem Agree.write (h : Agree p f s t) (d) (x : Word (w d)) :
    Agree p f (Sir.write id s d x) (Sir.write id t d x) :=
  ⟨⟨by simp [Sir.write, h.outside.regs], h.outside.memory⟩, h.old, h.staged⟩

theorem Agree.seed (h : Agree p f s t) {k n : Nat} (inside : inside p k n)
    (safe : ∀ i, p.inside i → (Op.mk .seed k n).ready i (f i)) :
    Agree p ((Op.mk .seed k n).update f)
      {s with world := copy s.world p.dst p.src k n} t := by
  refine ⟨⟨h.outside.regs, ?_⟩, ?_, ?_⟩
  · intro a i hx
    change copy _ _ _ _ _ _ _ = _
    rw [cell, if_neg]
    · exact h.outside.memory a i hx
    · exact fun hit => hx ⟨.inl hit.1, within inside i hit.2.1 hit.2.2⟩
  · intro i hi old
    change copy _ _ _ _ _ _ _ = _
    rw [cell, if_neg (fun hit => p.distinct hit.1.symm)]
    apply h.old i hi
    have ok := safe i hi
    simp only [Op.ready_eq, Op.update, Op.next] at old ok
    split at old
    · rename_i hit
      simpa only [hit, Bool.not_true, Bool.false_or, decide_eq_true_eq] using ok
    · exact old
  · intro i hi known
    change copy _ _ _ _ _ _ _ = _
    rw [cell]
    by_cases hit : k ≤ i ∧ i < k+n
    · rw [if_pos ⟨rfl, hit⟩]
      exact h.old i hi (by simpa [Op.ready_eq, Op.hit, hit] using safe i hi)
    · rw [if_neg (fun h => hit h.2)]
      exact h.staged i hi (by simpa [Op.update, Op.next, Op.hit, hit] using known)

theorem Agree.publish (h : Agree p f s t) {k n : Nat} (inside : inside p k n)
    (safe : ∀ i, p.inside i → (Op.mk .publish k n).ready i (f i)) :
    Agree p ((Op.mk .publish k n).update f)
      {s with world := copy s.world p.src p.dst k n} t := by
  refine ⟨⟨h.outside.regs, ?_⟩, ?_, ?_⟩
  · intro a i hx
    change copy _ _ _ _ _ _ _ = _
    rw [cell, if_neg]
    · exact h.outside.memory a i hx
    · exact fun hit => hx ⟨.inr hit.1, within inside i hit.2.1 hit.2.2⟩
  · intro i hi old
    change copy _ _ _ _ _ _ _ = _
    rw [cell]
    by_cases hit : k ≤ i ∧ i < k+n
    · rw [if_pos ⟨rfl, hit⟩]
      exact h.staged i hi (by simpa [Op.ready_eq, Op.hit, hit] using safe i hi)
    · rw [if_neg (fun h => hit h.2)]
      exact h.old i hi (by simpa [Op.update, Op.next, Op.hit, hit] using old)
  · intro i hi known
    change copy _ _ _ _ _ _ _ = _
    rw [cell, if_neg (fun hit => p.distinct hit.1)]
    apply h.staged i hi
    have ok := safe i hi
    simp only [Op.ready_eq, Op.update, Op.next] at known ok
    split at known
    · rename_i hit
      simpa only [hit, Bool.not_true, Bool.false_or, decide_eq_true_eq] using ok
    · exact known

theorem Agree.store (h : Agree p f s t) {k n : Nat} (inside : inside p k n)
    (x : Nat → Cell) :
    Agree p ((Op.mk .write k n).update f)
      {s with world := Execution.store s.world p.src k n x}
      {t with world := Execution.store t.world p.dst k n x} := by
  refine ⟨⟨h.outside.regs, ?_⟩, ?_, ?_⟩
  · intro a i hx
    simp only [Execution.store]
    rw [if_neg (fun hit => hx ⟨.inl hit.1, within inside i hit.2.1 hit.2.2⟩),
        if_neg (fun hit => hx ⟨.inr hit.1, within inside i hit.2.1 hit.2.2⟩)]
    exact h.outside.memory a i hx
  · intro i hi old
    by_cases hit : k ≤ i ∧ i < k+n
    · simp [Op.next, Op.update, Op.hit, hit] at old
    · simp only [Execution.store, hit, and_false, ↓reduceIte]
      exact h.old i hi (by simpa [Op.next, Op.update, Op.hit, hit] using old)
  · intro i hi known
    simp only [Execution.store, true_and]
    split
    · rfl
    · rename_i miss
      exact h.staged i hi (by simpa [Op.next, Op.update, Op.hit, miss] using known)

#print axioms Agree.start
#print axioms Agree.finish
#print axioms Agree.seed
#print axioms Agree.publish
#print axioms Agree.store
end Optimizer.Sir.Execution.RoundTrip
