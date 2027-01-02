import SirSlots

namespace Optimizer.Sir.Execution.RoundTrip
open Publication (Range)
variable {w : Nat → Nat} {p : Range} {s t : Frame w} {f : Facts}

structure Match (p : Range) (f : Facts) (a b : Outcome w) : Prop where
  events : a.1 = b.1
  left : a.2.2 = none
  right : b.2.2 = none
  frame : Agree p f a.2.1 b.2.1

theorem load (h : Agree p f s t) (four : Bool) (signed : Nat → Bool) {a k d}
    (same : ∀ i, k ≤ i → i < k + w d → s.world a i = t.world p.dst i) :
    Match p f (execute four signed (.load d a k) s)
      (body four signed [.load d p.dst k] t) := by
  have eq : Execution.load s.world a k (w d) = Execution.load t.world p.dst k (w d) := by
    have bits (g : Cell → Bool) :
        (fun j : Fin (w d) => g (s.world a (k + j.val))) =
        (fun j => g (t.world p.dst (k + j.val))) :=
      funext fun j => congrArg g (same _ (by omega) (by omega))
    unfold Execution.load pack
    rw [bits Cell.payload, bits Cell.mask]
  simp only [execute, body, eq]
  exact ⟨rfl, rfl, rfl, h.write _ _⟩

private theorem outside_address {a : Nat} (ok : Action.separate p a) (j : Nat) :
    ¬p.privateCell a j := by
  simp [Action.separate] at ok
  simp [Publication.Range.privateCell,ok]

private theorem readable {i : Instruction w} (ok : Action.independent p i) :
    Visibility.Allowed (fun a j => ¬p.privateCell a j) (Visibility.reads i) := by
  cases i with
  | load => exact fun j _ _ => outside_address ok j
  | commit => exact fun j _ _ => outside_address (Bool.and_eq_true_iff.mp ok).1 j
  | observedStore =>
    rw [Visibility.reads]
    split
    · exact outside_address ok
    · trivial
  | localOp op =>
    cases op <;> try trivial
    case other x => cases x <;> first | contradiction | trivial
  | _ => first | contradiction | trivial

private theorem passive {i : Instruction w} (ok : Action.independent p i)
    (four : Bool) (signed : Nat → Bool) (s : Frame w) :
    (execute four signed i s).2.2 = none ∧
      Publication.Preserved p s (execute four signed i s).2.1 := by
  have fixed (a k n : Nat) (x : Nat → Cell) (outside : Action.separate p a) :
      ∀ b j, p.privateCell b j → store s.world a k n x b j = s.world b j := by
    intro b j inside
    have ne : b ≠ a := fun h => outside_address outside j (h ▸ inside)
    simp [store,ne]
  cases i with
  | store | observedStore => exact ⟨rfl,fixed _ _ _ _ ok⟩
  | commit a b k n =>
    exact ⟨rfl,fixed b k n (fun j => s.world a (k+j)) (Bool.and_eq_true_iff.mp ok).2⟩
  | localOp op =>
    cases op <;> try exact ⟨rfl,fun _ _ _ => rfl⟩
    case other x =>
      cases x <;> first | contradiction | exact ⟨rfl,fun _ _ _ => rfl⟩
  | _ => first | contradiction | exact ⟨rfl,fun _ _ _ => rfl⟩

theorem other_step {i : Instruction w} (ok : (Action.other (p := p) i).legal)
    (four : Bool) (signed : Nat → Bool) (h : Publication.Apart p s t) :
    let a := execute four signed i s
    let b := execute four signed i t
    a.1 = b.1 ∧ a.2.2 = none ∧ b.2.2 = none ∧ Publication.Apart p a.2.1 b.2.1 ∧
      Publication.Preserved p s a.2.1 ∧ Publication.Preserved p t b.2.1 := by
  rcases Bool.or_eq_true_iff.mp ok with old|sep
  · exact Publication.safe_step (Sink.safe_ok old) four signed h
  have same := Visibility.execute_same four signed i ⟨h.regs,h.memory⟩ (readable sep)
  obtain ⟨left,x⟩ := passive sep four signed s
  obtain ⟨right,y⟩ := passive sep four signed t
  exact ⟨same.events,left,right,⟨same.frame.regs,same.frame.world⟩,x,y⟩

theorem one (four : Bool) (signed : Nat → Bool) (x : Action p w)
    (h : Agree p f s t) (legal : x.legal)
    (ok : ∀ i, p.inside i → x.op.ready i (f i)) :
    Match p (x.op.update f) (execute four signed x.source s) (body four signed x.target t) := by
  cases x with
  | seed k n => exact ⟨rfl, rfl, rfl, h.seed (k := k) (n := n) legal ok⟩
  | publish k n => exact ⟨rfl, rfl, rfl, h.publish (k := k) (n := n) legal ok⟩
  | write k n r =>
    simp only [Action.target, Action.source, execute, body, congrFun h.outside.regs r]
    exact ⟨rfl, rfl, rfl, h.store (k := k) (n := n) legal _⟩
  | old d k =>
    have same : (Action.old (p := p) (w := w) d k).op.update f = f := by
      funext i; simp [Op.update, Op.next, Action.op]
    rw [same]
    apply load h four signed
    intro i lo hi
    have bound := within (p := p) (k := k) (n := w d) legal i lo hi
    exact h.old i bound (by simpa [Action.op, Op.ready_eq, Op.hit, lo, hi] using ok i bound)
  | staged d k =>
    have same : (Action.staged (p := p) (w := w) d k).op.update f = f := by
      funext i; simp [Op.update, Op.next, Action.op]
    rw [same]
    apply load h four signed
    intro i lo hi
    have bound := within (p := p) (k := k) (n := w d) legal i lo hi
    exact h.staged i bound (by simpa [Action.op, Op.ready_eq, Op.hit, lo, hi] using ok i bound)
  | other i =>
    obtain ⟨eq, l, r, rel, left, right⟩ :=
      other_step (i := i) legal four signed h.outside
    have same : (Action.other (p := p) i).op.update f = f := by
      funext j; simp [Op.update, Op.next, Action.op]
    simp only [same, Action.target, Action.source, body, r, List.append_nil]
    refine ⟨eq, l, rfl, rel, ?_, ?_⟩
    · intro j hj clear
      exact (left _ j ⟨.inr rfl, hj⟩).trans
        ((h.old j hj clear).trans (right _ j ⟨.inr rfl, hj⟩).symm)
    · intro j hj known
      exact (left _ j ⟨.inl rfl, hj⟩).trans
        ((h.staged j hj known).trans (right _ j ⟨.inr rfl, hj⟩).symm)

theorem block (four : Bool) (signed : Nat → Bool) (xs : List (Action p w))
    (h : Agree p f s t) (legal : xs.all Action.legal)
    (ok : ∀ i, p.inside i → ready i (ops xs) (f i)) :
    Match p (fun i => walk i (ops xs) (f i))
      (body four signed (source xs) s) (body four signed (target xs) t) := by
  induction xs generalizing s t f with
  | nil => exact ⟨rfl, rfl, rfl, h⟩
  | cons a xs ih =>
    obtain ⟨first, rest⟩ := Bool.and_eq_true_iff.mp (show a.legal && xs.all Action.legal from legal)
    have ok' := fun i hi => Bool.and_eq_true_iff.mp
      (show a.op.ready i (f i) && ready i (ops xs) (a.op.next i (f i)) from ok i hi)
    obtain ⟨events, l, r, mid⟩ := one four signed a h first (fun i hi => (ok' i hi).1)
    obtain ⟨tail, le, re, fin⟩ := ih mid rest (fun i hi => (ok' i hi).2)
    change Match _ _ (body _ _ (a.source :: source xs) s)
      (body _ _ (a.target ++ target xs) t)
    rw [body_append]
    simp only [body, events, l, r, tail]
    exact ⟨rfl, le, re, fin⟩

#print axioms other_step
#print axioms one
#print axioms block
end Optimizer.Sir.Execution.RoundTrip

/- Dense working-round-trip elimination across a complete CFG. Any
   uncertainty in a reachable state retains the original program. -/
namespace Optimizer.Sir.Execution.RoundTrip
open Publication (Range Inventory)
variable {w : Nat → Nat} {u : FiniteUnit} {p : Range} {s t : Frame w} {f : Facts}

theorem transfer_eq {ps args : List Nat} (fit : ps.map w = args.map w)
    (h : Agree p f s t) {l r : Frame w} (acc : Agree p f l r) :
    ∃ x y, transfer s ps args l = some x ∧ transfer t ps args r = some y ∧ Agree p f x y := by
  induction ps generalizing args l r with
  | nil =>
    cases args with
    | nil => exact ⟨_, _, rfl, rfl, acc⟩
    | cons => contradiction
  | cons param ps ih =>
    cases args with
    | nil => contradiction
    | cons a args =>
      obtain ⟨eq, rest⟩ := List.cons.inj fit
      simp only [transfer, eq.symm, ↓reduceDIte, h.outside.regs]
      exact ih rest (acc.write _ _)

theorem edit (xs : List (Action p w)) : SSA.Edit (fun _ => true) (source xs) (target xs) := by
  induction xs with
  | nil => exact .nil
  | cons a xs ih =>
    cases a with
    | seed | publish => exact .drop (by intro _ h; contradiction) ih
    | write k n r =>
      cases n <;> exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih
    | old | staged | other => exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih

def rewrite (p : Range) (u : FiniteUnit) :=
  Visibility.apply u fun _ xs => target (script p xs)

theorem valid (h : SSA.Valid u) (p : Range) : SSA.Valid (rewrite p u) := by
  apply Publication.preserves h
  intro pc b _
  simpa only [source_script] using edit (script p b.instructions)

def rel (u : FiniteUnit) (p : Range) (pc : Nat) (s : Frame u.code.width)
    (pc' : Nat) (t : Frame u.code.width) :=
  pc = pc' ∧ ∃ b f, u.code.blocks pc = some b ∧ Reaches u p pc f ∧ Agree p f s t

private theorem exits {k : Terminator} {status} (h : choose k s = .inr status) :
    successors k = [] := by
  cases k <;> simp [choose, successors] at h ⊢

theorem unit_sound (four : Bool) (ok : accepts u p) :
    RelatedOn (Visibility.Same p.publicCell) (lower four u.code) (lower four (rewrite p u).code) := by
  refine ⟨rel u p, by simp [lower, signature, rewrite, Visibility.apply, Visibility.rewrite, Option.map_map, Function.comp_def], ?_, ?_⟩
  · intro m n hm _
    obtain ⟨b, hb⟩ := u.entry_block
    exact ⟨rfl, b, _, hb, start u p, Agree.start ⟨rfl, hm⟩⟩
  rintro pc s _ t ⟨rfl, b, f, hb, reached, h⟩
  have check := checked hb reached ok
  have step := block four u.code.signed (script p b.instructions) h check.legal check.safe
  rw [source_script] at step
  obtain ⟨events, left, right, same⟩ := step
  simp only [lower, rewrite, Visibility.apply, Visibility.rewrite, hb, Option.map_some, left, right]
  refine ⟨events, ?_⟩
  have eq : choose b.term
      (body four u.code.signed (target (script p b.instructions)) t).2.1 =
      choose b.term (body four u.code.signed b.instructions s).2.1 := by
    generalize b.term = k
    cases k <;> simp only [choose, same.outside.regs]
  simp only [finish, eq]
  cases choice : choose b.term (body four u.code.signed b.instructions s).2.1 with
  | inr => exact .exit _ (same.finish (check.exit (exits choice))).world
  | inl e =>
    obtain ⟨dest, ht, fit⟩ := FiniteUnit.target_block hb (choose_mem choice)
    obtain ⟨x, y, l, r, next⟩ := transfer_eq fit same same
    simp only [ht, Option.map_some, Option.bind_some, l, r]
    exact .go ⟨rfl, dest, _, ht, edge hb reached (choose_mem choice), next⟩

def optimize (p : Range) (a : Inventory) :=
  a.checked (fun u => accepts u p) (rewrite p)

/-- The entry state and request list are arbitrary. The public view
    includes all bits outside the designated WORKING slice. -/
theorem sound (four : Bool) (p : Range) (a : Inventory) :
    Equivalent four p.view (a.original.map FiniteUnit.code)
      ((optimize p a).map FiniteUnit.code) :=
  a.checked_sound four p _ _ (fun _ ok => unit_sound four ok)

theorem pipeline (four : Bool) (p : Range) (a : Inventory) (phases : List Pipeline.Phase) :
    Equivalent four p.view (a.original.map FiniteUnit.code)
      (Pipeline.optimize four phases (optimize p a)) :=
  fun m inputs => (sound four p a m inputs).trans (Pipeline.sound four p.view phases _ m inputs)

#print axioms valid
#print axioms unit_sound
#print axioms sound
#print axioms pipeline
end Optimizer.Sir.Execution.RoundTrip

/- The whole-program dead-store pass. Every unit belongs to a finite
   inventory. All can contribute reads, regardless of which roots run.
   Only observe units have their stores filtered. -/
namespace Optimizer.Sir.Execution.DeadStores
open Visibility (Access Live Allowed reads Sim Same)
open Projected (storeKeep store_keep homeOf)

structure Image where
  units : List FiniteUnit
  shared : Nat → Option Nat
  exposed : List Nat
  -- Optional additional dynamic accesses. All explicit reads are collected too.
  dynamic : List Nat := []

namespace Image

variable (p : Image) {w : Nat → Nat}

def home := homeOf p.shared

def named (xs : List Nat) (a : Nat) : Bool := xs.any fun b => p.home b == p.home a

def touches (a : Nat) : Access → Bool
  | .none => false
  | .range b .. | .object b => p.home b == p.home a
  | .all => true

def loaded (a : Nat) := p.units.any fun u =>
  (Dce.instructions u).any fun i => p.touches a (reads i)

def live : Live := fun a _ =>
  (p.named p.exposed a || p.loaded a || p.named p.dynamic a) = true

theorem readable {u : FiniteUnit} (hu : u ∈ p.units) {pc b} (hb : u.code.blocks pc = some b)
    (i : Instruction u.code.width) (hi : i ∈ b.instructions) : Allowed p.live (reads i) := by
  have seen (a : Nat) (h : p.touches a (reads i)) (j : Nat) : p.live a j := by
    have mem : i ∈ Dce.instructions u := FiniteUnit.rows_subset hb (fun _ b => b.instructions) hi
    have found : p.loaded a := List.any_eq_true.mpr ⟨u, hu, List.any_eq_true.mpr ⟨i, mem, h⟩⟩
    simp [live, found]
  cases hr : reads i with
  | none => trivial
  | object a => exact seen a (by simp [hr, touches])
  | range a k n => exact fun j _ _ => seen a (by simp [hr, touches]) j
  | all => exact fun a => seen a (by simp [hr, touches])

def visible (m : Memory) := p.exposed.map m

theorem agrees {m n : Memory} (h : Same p.live m n) : p.visible m = p.visible n := by
  apply List.map_congr_left
  intro a ha
  have exposed : p.named p.exposed a := List.any_eq_true.mpr ⟨a, ha, by simp⟩
  exact funext fun j => h _ j (by simp [live, exposed])

def retain (observe : Bool) (a : Nat) (tr : List Trigger) (sites : List Nat) :=
  !observe || storeKeep true tr.isEmpty sites.isEmpty
    (p.named p.exposed a) (p.loaded a) (p.named p.dynamic a)

def keep (observe : Bool) : Instruction w → Bool
  | .store a .. => p.retain observe a [] []
  | .observedStore a _ _ _ _ tr sites => p.retain observe a tr sites
  | _ => true

theorem removed {observe a tr sites} (h : ¬p.retain observe a tr sites) :
    tr = [] ∧ sites = [] ∧ ∀ j, ¬p.live a j := by
  cases tr <;> cases sites <;> simp [retain, store_keep, live] at *
  exact h.2

theorem discarded {observe} {i : Instruction w} (h : ¬p.keep observe i) :
    (Dce.info i).dst = none ∧
    ∀ four signed (s : Frame w), (execute four signed i s).1 = [] ∧
      (execute four signed i s).2.2 = none ∧
      Visibility.Agree p.live (execute four signed i s).2.1 s := by
  have unobserved (a k n : Nat) (x : Nat → Cell) (m : Memory) (dead : ∀ j, ¬p.live a j) :
      Same p.live (store m a k n x) m := by
    intro b j hj
    have ne : b ≠ a := fun eq => dead j (eq ▸ hj)
    simp [store, ne]
  cases i with
  | store a k n src =>
    have dead := (p.removed h).2.2
    exact ⟨rfl, fun _ _ s => ⟨rfl, rfl, rfl, unobserved a k n _ s.world dead⟩⟩
  | observedStore a k n src fit tr sites =>
    obtain ⟨rfl, rfl, dead⟩ := p.removed (observe := observe) (a := a) (tr := tr) (sites := sites) h
    refine ⟨rfl, fun _ _ s => ⟨?_, rfl, rfl, unobserved a k n _ s.world dead⟩⟩
    simp [execute, storeEvents]
  | _ => exact False.elim (h rfl)

theorem filter (observe : Bool) (xs : List (Instruction w))
    (ok : ∀ i ∈ xs, Allowed p.live (reads i)) : Sim p.live xs (xs.filter (p.keep observe)) := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    have tail := ih (fun j hj => ok _ (List.mem_cons_of_mem _ hj))
    rw [List.filter_cons]
    split
    · exact .keep (ok i List.mem_cons_self) tail
    · rename_i drop
      intro four signed s t h
      obtain ⟨quiet, success, same⟩ := (p.discarded drop).2 four signed s
      have next := tail four signed (t := t) (s := (execute four signed i s).2.1)
        ⟨same.regs.trans h.regs, fun a j hj => (same.world a j hj).trans (h.world _ _ hj)⟩
      simpa only [body, quiet, success, List.nil_append] using next

theorem edit (observe : Bool) (xs : List (Instruction w)) :
    SSA.Edit (fun _ => true) xs (xs.filter (p.keep observe)) := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    rw [List.filter_cons]
    split
    · exact .keep rfl (fun _ h => ⟨h, rfl⟩) ih
    · rename_i drop
      exact .drop (fun _ eq => by rw [(p.discarded drop).1] at eq; contradiction) ih

def transform (observe : Bool) (u : FiniteUnit) :=
  Visibility.apply u (fun _ xs => xs.filter (p.keep observe))

theorem valid (observe : Bool) {u : FiniteUnit} (h : SSA.Valid u) :
    SSA.Valid (p.transform observe u) :=
  Publication.preserves h (fun _ b _ => p.edit observe b.instructions)

abbrev Id := Bool × Fin p.units.length

def scheduled (roots : Roots (Fin p.units.length)) : Roots p.Id :=
  ⟨roots.observe.map (true, ·), fun e k => (roots.updates e k).map (List.map (false, ·))⟩

def original (i : p.Id) := p.units.get i.2
def result (i : p.Id) := p.transform i.1 (p.original i)

theorem unit_sound (four observe : Bool) (u : FiniteUnit) (hu : u ∈ p.units) :
    RelatedOn (Same p.live) (lower four u.code) (lower four (p.transform observe u).code) := by
  apply Visibility.unit_sound four u (fun _ xs => xs.filter (p.keep observe))
  intro pc b hb
  exact p.filter observe b.instructions (p.readable hu hb)

theorem pair (four : Bool) (i : p.Id) :
    RelatedOn (Same p.live) (lower four (p.original i).code) (lower four (p.result i).code) :=
  p.unit_sound four i.1 (p.original i) (List.get_mem ..)

theorem sound (roots : Roots (Fin p.units.length)) (four : Bool) :
    Equivalent four p.visible (roots.map fun i => (p.units.get i).code)
      ((p.scheduled roots).map fun i => (p.result i).code) := by
  have proof := equivalent_on (p.scheduled roots) (fun i => (p.original i).code)
    (fun i => (p.result i).code) four (Visibility.observes p.visible (fun _ _ h => p.agrees h))
    (p.pair four)
  simpa only [scheduled, Roots.map, List.map_map, Option.map_map, Function.comp_def, original] using proof

/-- Compose with arbitrary repetitions of the unit-local passes. -/
theorem pipeline (roots : Roots (Fin p.units.length)) (four : Bool) (stages : List Pipeline.Phase) :
    Equivalent four p.visible (roots.map fun i => (p.units.get i).code)
      (Pipeline.optimize four stages ((p.scheduled roots).map p.result)) := by
  intro m inputs
  refine (p.sound roots four m inputs).trans ?_
  simpa only [Roots.map, List.map_map, Option.map_map, Function.comp_def] using
    Pipeline.sound four p.visible stages ((p.scheduled roots).map p.result) m inputs

#print axioms readable
#print axioms discarded
#print axioms valid
#print axioms sound
#print axioms pipeline
end Image
end Optimizer.Sir.Execution.DeadStores
