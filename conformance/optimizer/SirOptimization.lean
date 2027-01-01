import SirDeadStores
import SirWorking
import VectorQueue

namespace Optimizer.Sir.Execution.Working.Universe
open Visibility
variable {u : Universe} {w : Nat → Nat} {out : LiveIn} {s t : Frame w}

structure Result (v : Live) (x y : Outcome w) : Prop extends Match v x y where
  stopped : y.2.2 ≠ none → x.2.1.world = y.2.1.world

theorem block (four : Bool) (sg : Nat → Bool) {xs : List (Instruction w)}
    (tracked : ∀ i ∈ xs, u.indexed i) (h : Agree (u.visible (u.before xs out)) s t) :
    Result (u.visible out) (body four sg xs s) (body four sg (u.rewrite xs out) t) := by
  induction xs generalizing s t with
  | nil => exact ⟨⟨rfl, rfl, h⟩, fun ne => False.elim (ne rfl)⟩
  | cons i xs ih =>
    have head := tracked i List.mem_cons_self
    have tail (j) (m : j ∈ xs) := tracked j (List.mem_cons_of_mem _ m)
    change Agree (u.visible (u.step i (u.before xs out))) s t at h
    rw [rewrite]
    split
    · obtain ⟨events, status, frame⟩ := retained head h four sg
      simp only [body, events, status]
      cases ht : (execute four sg i t).2.2 with
      | some st =>
        have eq := stopped h (four := four) (sg := sg) (by simp [ht])
        subst t
        exact ⟨⟨rfl, rfl, rfl, fun _ _ _ => rfl⟩, fun _ => rfl⟩
      | none =>
        have rest := ih tail frame
        exact ⟨⟨by simp only [rest.events], rest.status, rest.frame⟩, rest.stopped⟩
    · rename_i drop
      obtain ⟨events, status, frame⟩ := removed head h drop four sg
      simp only [body, events, status, List.nil_append]
      exact ih tail frame

#print axioms block
end Optimizer.Sir.Execution.Working.Universe

/- One column per statically indexed interval, plus the unknown-read
   column. A predecessor may be revisited because *another* bit changed. -/
namespace Optimizer.Sir.Execution.Working
open BooleanFlow Visibility

def joinBit (exit : Bool) (term : Terminator) (s : Bits) :=
  if (successors term).isEmpty then exit else (successors term).any fun e => s e.target

theorem inherited {term : Terminator} {s : Bits} (exit : Bool) {e : Edge}
    (m : e ∈ successors term) (h : s e.target) : joinBit exit term s := by
  have ne : successors term ≠ [] := List.ne_nil_of_mem m
  simp only [joinBit, List.isEmpty_iff, ne, ↓reduceIte]
  exact List.any_eq_true.mpr ⟨e, m, h⟩

theorem join_mono {s t : Bits} (h : BooleanFlow.Le s t) (exit : Bool) (term : Terminator)
    (a : joinBit exit term s) : joinBit exit term t := by
  unfold joinBit at *
  by_cases empty : (successors term).isEmpty <;> simp only [empty, ↓reduceIte] at a ⊢
  · exact a
  · obtain ⟨e, m, val⟩ := List.any_eq_true.mp a
    exact List.any_eq_true.mpr ⟨e, m, h _ val⟩

def predecessors (v : FiniteUnit) (j : Nat) :=
  v.rows (fun k b => if (successors b.term).any (fun e => e.target == j) then [k] else [])

namespace Universe
variable {w : Nat → Nat} {u : Universe} {v : FiniteUnit} {q : Option Key}
  {x y : LiveIn} {pc : Nat} {b : Block v.code.width}

theorem before_mono (u : Universe) (xs : List (Instruction w))
    (h : x q → y q) : u.before xs x q → u.before xs y q := by
  induction xs with
  | nil => exact h
  | cons i xs ih =>
    change u.step i (u.before xs x) q → u.step i (u.before xs y) q
    cases co : writer u.toConfig i <;> cases q <;>
      simp only [step, co, Bool.or_eq_true, Bool.and_eq_true] <;> grind

theorem before_eq (u : Universe) (xs : List (Instruction w))
    (h : x q = y q) : u.before xs x q = u.before xs y q :=
  Bool.eq_iff_iff.mpr ⟨u.before_mono xs (by simp [h]), u.before_mono xs (by simp [h])⟩

def transfer (u : Universe) (v : FiniteUnit) (q : Option Key) : Transfer := fun s k =>
  match v.code.blocks k with
  | none => u.exit q
  | some b => u.before b.instructions (fun _ => joinBit (u.exit q) b.term s) q

theorem monotone (u : Universe) (v : FiniteUnit) (q : Option Key) :
    BooleanFlow.Monotone (u.transfer v q) := by
  intro s t h k
  unfold transfer
  split
  · exact id
  · exact u.before_mono _ (join_mono h _ _)

theorem depends (u : Universe) (v : FiniteUnit) (q : Option Key) :
    Depends (u.transfer v q) (predecessors v) := by
  intro s j k absent
  unfold transfer
  cases hb : v.code.blocks k with
  | none => rfl
  | some b =>
    apply u.before_eq
    have diff (e : Edge) (m : e ∈ successors b.term) : e.target ≠ j := by
      intro eq
      have mem : (successors b.term).any (fun e => e.target == j) :=
        List.any_eq_true.mpr ⟨_, m, by simp [eq]⟩
      exact absent (FiniteUnit.rows_subset hb (fun k b =>
        if (successors b.term).any (fun e => e.target == j) then [k] else []) (by simp [mem]))
    simp only [joinBit]
    split
    · rfl
    · apply Bool.eq_iff_iff.mpr
      simp only [List.any_eq_true]
      constructor
      · rintro ⟨e, m, h⟩
        exact ⟨e, m, by simpa [update, diff e m] using h⟩
      · rintro ⟨e, m, h⟩
        exact ⟨e, m, by simpa [update, diff e m] using h⟩

def live (u : Universe) (v : FiniteUnit) (pc : Nat) : LiveIn :=
  fun q => solve v.keys (u.exit q) (u.transfer v q) pc

def out (u : Universe) (v : FiniteUnit) (term : Terminator) : LiveIn :=
  fun q => joinBit (u.exit q) term (fun pc => u.live v pc q)

theorem queue {todo : List Nat} (all : v.keys ⊆ todo) {z : Bits}
    (run : Drains v.keys (predecessors v) (u.transfer v q) (fun _ => u.exit q) todo z) :
    ∀ k, z k = u.live v k q :=
  fun k => congrFun (drained (u.monotone v q) (u.depends v q) run (start all)) k

theorem live_eq (u : Universe) (hb : v.code.blocks pc = some b) :
    u.live v pc = u.before b.instructions (u.out v b.term) := by
  funext q
  rw [live, value (u.monotone v q) _ (v.covers pc b hb), transfer, hb]
  exact u.before_eq _ rfl

theorem successor (u : Universe) (v : FiniteUnit) {term : Terminator} {e : Edge}
    (m : e ∈ successors term) {a j : Nat} (h : u.visible (u.live v e.target) a j) :
    u.visible (u.out v term) a j := by
  rcases h with base | unk | ⟨k, mem, bit, hit⟩
  · exact .inl base
  · exact .inr (.inl (inherited (s := fun pc => u.live v pc none) _ m unk))
  · exact .inr (.inr ⟨_, mem, inherited (s := fun pc => u.live v pc (some k)) _ m bit, hit⟩)

theorem out_exit (u : Universe) {term : Terminator} {s : Frame v.code.width} {st}
    (h : choose term s = .inr st) : u.out v term = u.exit := by
  cases term <;> first | rfl | contradiction

#print axioms before_mono
#print axioms monotone
#print axioms depends
#print axioms queue
#print axioms live_eq
#print axioms successor
#print axioms out_exit
end Universe
end Optimizer.Sir.Execution.Working

/- At block boundaries require exactly the cells made visible by live-in.
   At unit boundaries exported working state remains observable. Scratch
   can instead be private when every external entry initializes it before
   reading it. Compute this condition from the same fixed point. -/
namespace Optimizer.Sir.Execution.Working
open Visibility
open Universe (publicCell)

def edit (c : Config) (v : FiniteUnit) : Edit v.code.width := fun pc xs =>
  match v.code.blocks pc with
  | none => xs
  | some b => let u := inventory c v; u.rewrite xs ((inventory c v).out v b.term)

def transform (c : Config) (v : FiniteUnit) := Visibility.apply v (edit c v)

def accepts (c : Config) (v : FiniteUnit) : Bool :=
  let u := inventory c v
  let demand := u.live v v.code.entry
  c.external || (!demand none && u.keys.all (fun r => !demand (some r)))

def rel (c : Config) (v : FiniteUnit) (pc : Nat) (s : Frame v.code.width)
    (pc' : Nat) (t : Frame v.code.width) :=
  let u := inventory c v
  pc = pc' ∧ Agree (u.visible (u.live v pc)) s t

variable {c : Config} {v : FiniteUnit}

theorem enter (ok : accepts c v) (a i : Nat)
    (live : (inventory c v).visible ((inventory c v).live v v.code.entry) a i) :
    publicCell c a i := by
  rcases Bool.or_eq_true_iff.mp ok with ext | clear
  · exact .inl ext
  obtain ⟨known, empty⟩ := Bool.and_eq_true_iff.mp clear
  rcases live with (other | ⟨ext, _⟩) | unk | ⟨k, m, active, _⟩
  · exact .inr other
  · exact .inl ext
  · simp [unk] at known
  · have absent := List.all_eq_true.mp empty _ m
    simp [active] at absent

theorem advance (c : Config) (v : FiniteUnit) (four : Bool) (pc : Nat) (s : Frame v.code.width)
    (pc' : Nat) (t : Frame v.code.width) (h : rel c v pc s pc' t) :
    ((lower four v.code).runBlock pc s).1 =
      ((lower four (transform c v).code).runBlock pc' t).1 ∧
    ControlLink (Same (publicCell c)) (rel c v) ((lower four v.code).runBlock pc s).2
      ((lower four (transform c v).code).runBlock pc' t).2 := by
  obtain ⟨rfl, same⟩ := h
  let u := inventory c v
  simp only [lower, transform, Visibility.apply, Visibility.rewrite]
  cases hb : v.code.blocks pc with
  | none =>
    refine ⟨rfl, .exit _ ?_⟩
    intro a j vis
    apply same.world
    have eq : u.live v pc = u.exit := by
      funext q
      by_cases m : pc ∈ v.keys
      · rw [Universe.live, BooleanFlow.value (u.monotone v q) _ m, Universe.transfer, hb]
      · exact (congrFun (BooleanFlow.fixed (u.monotone v q) v.keys (u.exit q)) pc).symm.trans
          (if_neg m)
    rw [show (inventory c v).live v pc = _ from eq]
    exact u.at_exit a j vis
  | some b =>
    rw [(inventory c v).live_eq hb] at same
    have result := Universe.block four v.code.signed (Universe.included c hb) same
    simp only [Option.map_some, edit, hb, result.status]
    refine ⟨result.events, ?_⟩
    cases status : (body four v.code.signed ((inventory c v).rewrite b.instructions ((inventory c v).out v b.term)) t).2.2 with
    | some =>
      have eq := result.stopped (by rw [status]; simp)
      exact .exit _ (fun a j _ => congrFun (congrFun eq a) j)
    | none =>
      have choice : choose b.term (body four v.code.signed ((inventory c v).rewrite b.instructions
          ((inventory c v).out v b.term)) t).2.1 = choose b.term (body four v.code.signed b.instructions s).2.1 := by
        generalize b.term = k at *
        cases k <;> simp only [choose, result.frame.regs]
      simp only [finish, choice]
      cases resultChoice : choose b.term (body four v.code.signed b.instructions s).2.1 with
      | inr =>
        refine .exit _ (fun a j alive => result.frame.world a j ?_)
        rw [Universe.out_exit _ resultChoice]
        exact u.at_exit _ _ alive
      | inl e =>
        have m := choose_mem resultChoice
        obtain ⟨_, ht, fit⟩ := FiniteUnit.target_block hb m
        obtain ⟨_, _, left, right, next⟩ := transfer_eq fit result.frame result.frame
        simp only [ht, Option.map_some, Option.bind_some, left, right]
        exact .go ⟨rfl, next.regs, fun a j live => next.world a j (u.successor v m live)⟩

theorem unit_sound (four : Bool) (ok : accepts c v) :
    RelatedOn (Same (publicCell c)) (lower four v.code) (lower four (transform c v).code) :=
  ⟨rel c v, by simp [lower, signature, transform, Visibility.apply, Visibility.rewrite,
      Option.map_map, Function.comp_def], fun _ _ h _ => ⟨rfl, rfl, fun a i live => h a i (enter ok a i live)⟩, advance c v four⟩

theorem valid (c : Config) (h : SSA.Valid v) : SSA.Valid (transform c v) := by
  apply Publication.preserves h
  intro pc b hb
  simp only [edit, hb]
  exact Universe.edit _ _ _

#print axioms enter
#print axioms advance
#print axioms unit_sound
#print axioms valid
end Optimizer.Sir.Execution.Working

/- Compose the local, CFG and whole-program passes in any order. Every
   decision uses the current intermediate image. The observation interface
   stays fixed for the whole run. -/
namespace Optimizer.Sir.Execution.Optimization
open Publication (Range)
open Publication.Inline (Choice)

structure Context (α : Type) where
  ids : List α
  complete : ∀ a, a ∈ ids
  roots : Roots α
  comb : α → Bool
  exposed : List Nat
  shared : Nat → Option Nat := fun _ => none
  dynamic : List Nat := []

inductive Phase where
  | unit (pass : Pipeline.Phase)
  | deadStores
  | workingStores (config : Working.Config)
  | roundTrip (slot : Range)
  | forward (slot : Range) (select : Choice)

namespace Context

variable {α V : Type} (c : Context α)

abbrev Code (α : Type) := α → FiniteUnit

def program (u : Code α) := c.roots.map fun a => (u a).code

def view (readout : List (Nat → Cell) → V) (m : Memory) := readout (c.exposed.map m)

def image (u : Code α) : DeadStores.Image :=
  { units := c.ids.map u, shared := c.shared, exposed := c.exposed, dynamic := c.dynamic }

def guarded (r : Range) (test : FiniteUnit → Bool) (apply : FiniteUnit → FiniteUnit) (u : Code α) :=
  if r.src ∉ c.exposed ∧ c.ids.all (fun a => test (u a)) then apply ∘ u else u

def working (config : Working.Config) (u : Code α) :=
  if (config.external || !c.exposed.any config.working) &&
      c.ids.all (fun a => Working.accepts config (u a))
  then Working.transform config ∘ u else u

def step (four : Bool) (u : Code α) : Phase → Code α
  | .unit phase => Pipeline.transform four phase ∘ u
  | .workingStores config => c.working config u
  | .deadStores => fun a => (c.image u).transform (c.comb a) (u a)
  | .roundTrip r => c.guarded r (fun v => RoundTrip.accepts v r) (RoundTrip.rewrite r) u
  | .forward r choose =>
    c.guarded r (Publication.Inline.check r choose) (Publication.Inline.transform r choose) u

def run (four : Bool) (passes : List Phase) (u : Code α) := passes.foldl (c.step four) u

theorem guarded_sound (four : Bool) (readout : List (Nat → Cell) → V) (u : Code α) (r : Range)
    (test : FiniteUnit → Bool) (apply : FiniteUnit → FiniteUnit)
    (ok : ∀ v, test v → RelatedOn (Visibility.Same r.publicCell)
      (lower four v.code) (lower four (apply v).code)) :
    Equivalent four (c.view readout) (c.program u) (c.program (c.guarded r test apply u)) := by
  unfold guarded
  split
  · rename_i accepted
    have obs : Observes (Visibility.Same r.publicCell) (c.view readout) := by
      apply Visibility.observes
      intro m n h
      apply congrArg readout
      apply List.map_congr_left
      intro a ha
      exact funext fun i => h a i (fun eq => accepted.1 (eq.1 ▸ ha))
    exact equivalent_on c.roots _ _ four obs (fun a =>
      ok _ (List.all_eq_true.mp accepted.2 _ (c.complete a)))
  · exact fun _ _ => rfl

theorem step_sound (four : Bool) (readout : List (Nat → Cell) → V) (u : Code α) (phase : Phase) :
    Equivalent four (c.view readout) (c.program u) (c.program (c.step four u phase)) := by
  cases phase with
  | unit phase =>
    exact equivalent_of_units c.roots _ _ four _ (fun a => Pipeline.unit_sound four phase (u a))
  | workingStores config =>
    simp only [step, working]
    split
    · rename_i ok
      obtain ⟨exposed, checked⟩ := Bool.and_eq_true_iff.mp ok
      have obs : Observes (Visibility.Same (Working.Universe.publicCell config)) (c.view readout) := by
        apply Visibility.observes
        intro m n h
        apply congrArg readout
        apply List.map_congr_left
        intro a ha
        refine funext fun j => h a j ?_
        rcases Bool.or_eq_true_iff.mp exposed with ext | privateOnly
        · exact .inl ext
        · right
          intro wk
          have hit : c.exposed.any config.working := List.any_eq_true.mpr ⟨a, ha, wk⟩
          simp [hit] at privateOnly
      exact equivalent_on c.roots _ _ four obs (fun a =>
        Working.unit_sound four (List.all_eq_true.mp checked _ (c.complete a)))
    · exact fun _ _ => rfl
  | deadStores =>
    have obs : Observes (Visibility.Same (c.image u).live) (c.view readout) :=
      Visibility.observes _ (fun _ _ h => congrArg readout ((c.image u).agrees h))
    exact equivalent_on c.roots _ _ four obs (fun a =>
      (c.image u).unit_sound four (c.comb a) (u a) (List.mem_map_of_mem (c.complete a)))
  | roundTrip slot =>
    exact c.guarded_sound four readout u slot _ _ (fun _ h => RoundTrip.unit_sound four h)
  | forward slot select =>
    exact c.guarded_sound four readout u slot _ _ (Publication.Inline.unit_sound four slot select)

theorem sound (four : Bool) (readout : List (Nat → Cell) → V) (passes : List Phase) (u : Code α) :
    Equivalent four (c.view readout) (c.program u) (c.program (c.run four passes u)) := by
  intro m inputs
  induction passes generalizing u with
  | nil => rfl
  | cons p ps ih => exact (c.step_sound four readout u p m inputs).trans (ih (c.step four u p))

theorem valid (four : Bool) (passes : List Phase) {u : Code α} (h : ∀ a, SSA.Valid (u a)) :
    ∀ a, SSA.Valid (c.run four passes u a) := by
  induction passes generalizing u with
  | nil => exact h
  | cons p ps ih =>
    apply ih (u := c.step four u p)
    intro a
    cases p with
    | unit phase => exact SSA.pipeline (h a) four [phase]
    | workingStores config =>
      simp only [step, working]
      split
      · exact Working.valid config (h a)
      · exact h a
    | deadStores => exact (c.image u).valid _ (h a)
    | roundTrip slot =>
      simp only [step, guarded]
      split
      · exact RoundTrip.valid (h a) _
      · exact h a
    | forward slot select =>
      simp only [step, guarded]
      split
      · exact Publication.Inline.valid slot select (h a)
      · exact h a

#print axioms step_sound
#print axioms sound
#print axioms valid
end Context
end Optimizer.Sir.Execution.Optimization
