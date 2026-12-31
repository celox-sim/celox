import SirAlgebraic
import SirLogic
import SirPasses
import SirSccpValue
import SvNumeric
import VectorQueue

namespace Optimizer.SV
open Sir Sir.Execution
variable {w : Nat}

def bitNotWord (v : Word w) : Word w := ⟨~~~v.payload ||| v.mask, v.mask⟩
def negateWord (v : Word w) : Word w := if v.mask = 0 then ⟨-v.payload,0⟩ else unknown w
def andReduction (v : Word w) : Word 1 :=
  if ~~~v.payload &&& ~~~v.mask ≠ 0 then ⟨0,0⟩ else if v.mask ≠ 0 then ⟨1,1⟩ else ⟨1,0⟩

def xorReduction (v : Word w) : Word 1 :=
  if v.mask ≠ 0 then ⟨1,1⟩
  else ⟨BitVec.ofBool (parity (List.ofFn fun i : Fin w => v.payload.getLsbD i.val)),0⟩

theorem bit_not_word (v : Word w) :
    decode (bitNotWord v) = fun i => complement (decode v i) := by
  funext i
  simp only [decode, bitNotWord, BitVec.getLsbD_or, BitVec.getLsbD_not, decide_eq_true i.isLt,
    Bool.true_and]
  cases v.payload.getLsbD i.val <;> cases v.mask.getLsbD i.val <;> rfl

theorem negate_word (v : Word w) :
    decode (negateWord v) = arithmetic .sub (decode (Word.mk (0 : BitVec w) 0)) (decode v) := by
  rw [← arithmetic_word]
  simp [negateWord, arithmeticWord]

theorem logic_not_word (v : Word w) :
    decode (Alu.logicNot 1 v) = fun _ => complement (truth (decode v)).asLogic := by
  funext i
  have hi : i = 0 := Subsingleton.elim _ _
  subst i
  rw [truth_sound]
  simp only [Alu.logicNot, ne_eq, ite_not]
  split <;> first | rfl | (split <;> rfl)

theorem and_reduction (v : Word w) :
    decode (andReduction v) = fun _ => reductionAnd (List.ofFn (decode v)) := by
  have zeros : (∃ i, decode v i = .zero) ↔ ~~~v.payload &&& ~~~v.mask ≠ 0 := by
    rw [← nz]
    apply exists_congr
    intro i
    simp only [decode, BitVec.getLsbD_and, BitVec.getLsbD_not, decide_eq_true i.isLt, Bool.true_and]
    cases v.payload.getLsbD i.val <;> cases v.mask.getLsbD i.val <;> decide
  funext j
  have hj : j = 0 := Subsingleton.elim _ _
  subst j
  rw [reduce_and]
  simp [zeros]
  by_cases z : ~~~v.payload &&& ~~~v.mask ≠ 0
  · unfold andReduction
    rw [if_pos z, if_neg (show ~~~v.payload &&& ~~~v.mask ≠ 0#w from z)]
    rfl
  have ones : (∀ i, decode v i = .one) ↔ v.mask = 0 := by
    rw [← clear_mask]
    unfold determinate
    have no := mt zeros.mp z
    grind
  unfold andReduction
  rw [if_neg z, if_pos (show ~~~v.payload &&& ~~~v.mask = 0#w from Classical.byContradiction z)]
  simp only [ones, ne_eq, ite_not]
  split <;> rfl

theorem xor_reduction (v : Word w) :
    decode (xorReduction v) = fun _ => reductionXor (List.ofFn (decode v)) := by
  funext j
  have hj : j = 0 := Subsingleton.elim _ _
  subst j
  rw [reduce_xor]
  simp
  have cond : (∀ i, decode v i = .zero ∨ decode v i = .one) ↔ v.mask = 0 := clear_mask v
  simp only [cond,xorReduction,ne_eq,ite_not]
  by_cases h : v.mask = 0
  · have map : toBit ∘ decode v = fun i : Fin w => v.payload.getLsbD i.val := by
      funext i
      simp [decode, h, logic]
      cases v.payload[i] <;> rfl
    simp only [h, ↓reduceIte, map]
    cases parity (List.ofFn fun i : Fin w => v.payload.getLsbD i.val) <;> rfl
  · rw [if_neg h, if_neg h]
    rfl

#print axioms bit_not_word
#print axioms negate_word
#print axioms logic_not_word
#print axioms and_reduction
#print axioms xor_reduction
end Optimizer.SV

/- Local uses do not require another visit. A forward scan of an SSA
   block has already updated their definitions when it sees those uses. -/
namespace Optimizer.Sir.Execution.Sccp
open Dce SSA

variable {w : Nat → Nat} {m : Mode} {xs : List (Row w m)} {a b : Table w}
  {k : Terminator} {s : SSA.Set} {r : Nat}

def original (xs : List (Row w m)) := xs.map Row.src
def edited (a : Table w) (xs : List (Row w m)) := xs.map (fun row => row.edit a)
def reads (xs : List (Row w m)) := (original xs).flatMap required

def scan (xs : List (Row w m)) (a : Table w) := xs.foldl (fun t row => row.update t) a
def Settled (xs : List (Row w m)) (a : Table w) := ∀ row ∈ xs, row.Done a

theorem grows (xs : List (Row w m)) (a : Table w) : Table.Le a (scan xs a) := by
  induction xs generalizing a with
  | nil => exact .refl _
  | cons row xs ih => exact (row.grows _).trans (ih _)

theorem unchanged (absent : r ∉ written (original xs)) (a : Table w) : scan xs a r = a r := by
  induction xs generalizing a with
  | nil => rfl
  | cons row xs ih =>
    have ne : (info row.src).dst ≠ some r :=
      fun eq => absent (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, eq⟩)
    have later : r ∉ written (original xs) := by
      intro m
      exact absent (((List.Sublist.cons row.src (.refl (original xs))).filterMap _).subset m)
    exact (ih later _).trans (Row.unchanged ne a)

theorem Settled.keeps (h : Settled xs a) (eq : Same (reads xs) a b)
    (later : Table.Le a b) : Settled xs b := by
  intro row hit
  exact (h _ hit).keeps (fun _ use => eq _ (List.mem_flatMap.mpr
    ⟨_, List.mem_map_of_mem hit, use⟩)) later

theorem settled (scope : Scoped k (original xs) s)
    (args : ∀ r ∈ reads xs, s r → a r = b r)
    (out : Same (written (original xs)) (scan xs a) b)
    (later : Table.Le (scan xs a) b) : Settled xs b := by
  induction xs generalizing a s with
  | nil => intro row m; contradiction
  | cons row xs ih =>
    have scopedTail : Scoped k (original xs) (afterDef s row.src) := scope.tail
    have first : Same (required row.src) a b := fun r use => args r
      (List.mem_flatMap.mpr ⟨_, List.mem_cons_self, use⟩) (scope.uses.1 _ use)
    have tail : Same (written (original xs)) (scan xs (row.update a)) b :=
      fun _ hit => out _ (((List.Sublist.cons row.src (.refl (original xs))).filterMap _).subset hit)
    have deps : ∀ r ∈ reads xs, afterDef s row.src r → row.update a r = b r := by
      intro r use live
      have stop : r ∉ written (original xs) := fun mem => scopedTail.fresh _ mem live
      rcases live with prior | here
      · rw [Row.unchanged (scope.fresh_head prior)]
        exact args r (List.mem_append_right (required row.src) use) prior
      · rw [← unchanged stop (row.update a)]
        exact out r (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, here⟩)
    intro i hit
    rcases List.mem_cons.mp hit with rfl | rest
    · exact Row.settled first ((grows xs _).trans later)
    · exact ih scopedTail deps tail later i rest

theorem written_eq (xs : List (Row w m)) (a : Table w) :
    written (edited a xs) = written (original xs) := by
  simp only [original, edited, written, List.filterMap_map, Function.comp_def, Row.dst]

theorem defined_edit (h : defined k (original xs) s) (a : Table w) :
    defined (reduce a k) (edited a xs) s := by
  induction xs generalizing s with
  | nil => exact fun r x => h _ (term_subset _ _ x)
  | cons row xs ih =>
    simp only [edited, List.map_cons, defined, Row.dst]
    exact ⟨fun _ use => h.1 _ (row.uses a use), ih h.2⟩

#print axioms grows
#print axioms settled
#print axioms written_eq
#print axioms defined_edit
end Optimizer.Sir.Execution.Sccp

/- Edge arguments can be a permutation of the target's own parameters.
   During analysis run the Rust pairwise merges in order. At run time all
   argument reads instead use the common predecessor snapshot. -/
namespace Optimizer.Sir.Execution.Sccp
open SSA

variable {w : Nat → Nat} {p x r : Nat} {ps args : List Nat} {a b : Table w}

def sourceFact (a : Table w) (p x : Nat) : Fact (Word (w p)) :=
  if h : w x = w p then h ▸ a x else .over

def send (a : Table w) : List Nat → List Nat → Table w
  | p :: ps, x :: xs => send (a.merge p (sourceFact a p x)) ps xs
  | _, _ => a

def Receives (a : Table w) (ps args : List Nat) :=
  ∀ p x, (p,x) ∈ ps.zip args → Fact.Le (sourceFact a p x) (a p)

theorem send_grows (a : Table w) (ps args : List Nat) : Table.Le a (send a ps args) := by
  induction ps generalizing args a with
  | nil => exact .refl _
  | cons p ps ih =>
    cases args with
    | nil => exact .refl _
    | cons x xs => exact (Table.grows _ _ _).trans (ih _ _)

theorem send_keeps (miss : r ∉ ps) (a : Table w) (args : List Nat) :
    send a ps args r = a r := by
  induction ps generalizing args a with
  | nil => rfl
  | cons p ps ih =>
    obtain ⟨diff, rest⟩ := not_or.mp (mt List.mem_cons.mpr miss)
    cases args with
    | nil => rfl
    | cons x xs => exact (ih rest _ _).trans (Table.miss diff)

theorem source_same (eq : a x = b x) (p : Nat) : sourceFact a p x = sourceFact b p x := by
  simp only [sourceFact, eq]

theorem received (after : Table.Le (send a ps args) b) (same : Same args a b) :
    Receives b ps args := by
  induction ps generalizing a args with
  | nil => simp [Receives]
  | cons p ps ih =>
    cases args with
    | nil => simp [Receives]
    | cons x xs =>
      let next := a.merge p (sourceFact a p x)
      have later : Table.Le next b := (send_grows next ps xs).trans after
      intro q y pair
      rcases List.mem_cons.mp pair with eq | rest
      · cases eq
        rw [← source_same (same _ List.mem_cons_self)]
        exact (Table.bound _ _ _).trans (later _)
      · exact ih (a := next) (args := xs) after (fun z hz =>
          (Table.grows a p _).between later (same z (List.mem_cons_of_mem x hz))) _ _ rest

theorem Receives.keeps (h : Receives a ps args) (later : Table.Le a b) (same : Same args a b) :
    Receives b ps args := by
  intro p x pair
  rw [← source_same (same x (List.of_mem_zip pair).2)]
  exact (h _ _ pair).trans (later _)

theorem source_value {value : Word (w x)} (h : Fact.holds value (a x)) (fit : w x = w p) :
    Fact.holds (fit ▸ value) (sourceFact a p x) := by
  simp only [sourceFact, dif_pos fit]
  exact (show ∀ {k l} (eq : k = l) (v : Word k) (f : Fact (Word k)),
    Fact.holds v f → Fact.holds (eq ▸ v : Word l) (eq ▸ f) by rintro _ _ rfl _ _ h; exact h)
    fit _ _ h

theorem transfer_ok {s acc out : Frame w} {ready : SSA.Set}
    (argsOk : ∀ x ∈ args, Fact.holds (s.regs x) (a x)) (recv : Receives a ps args)
    (init : Holds a acc ready) (run : transfer s ps args acc = some out) :
    Holds a out (fun r => r ∈ ps ∨ ready r) := by
  induction ps generalizing args acc ready with
  | nil =>
    cases args <;> cases run
    exact fun _ m => init _ (m.resolve_left List.not_mem_nil)
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons x xs =>
      simp only [transfer] at run
      split at run
      · rename_i fit
        have val := (recv _ _ List.mem_cons_self).keeps (source_value (argsOk _ List.mem_cons_self) fit)
        have post : Holds a (write id acc p (fit ▸ s.regs x)) (fun r => r = p ∨ ready r) := by
          intro r m
          by_cases eq : p = r
          · subst r; simpa only [write, ↓reduceDIte] using val
          · simp only [write, dif_neg eq]
            exact init _ (m.resolve_left (Ne.symm eq))
        have next := ih (fun _ mem => argsOk _ (List.mem_cons_of_mem _ mem))
          (fun _ _ pair => recv _ _ (List.mem_cons_of_mem _ pair)) post run
        intro r m
        apply next
        simp only [List.mem_cons] at m
        exact (or_assoc.mp m).elim (fun eq => .inr (.inl eq))
          (fun later => later.imp_right Or.inr)
      · contradiction

#print axioms send_grows
#print axioms send_keeps
#print axioms received
#print axioms Receives.keeps
#print axioms transfer_ok
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open SSA
open Dce (params)

variable {u : FiniteUnit} {s t : Analysis u.code.width} {es : List Edge} {k : Terminator}

def push (u : FiniteUnit) (s : Analysis u.code.width) (e : Edge) : Analysis u.code.width :=
  { s.activate e.target with values := send s.values (params u e.target) e.args }

def propagate (u : FiniteUnit) (s : Analysis u.code.width) (es : List Edge) :=
  es.foldl (push u) s

def Delivered (u : FiniteUnit) (s : Analysis u.code.width) (k : Terminator) :=
  ∀ e ∈ successors (reduce s.values k),
    s.executable e.target ∧ Receives s.values (params u e.target) e.args

theorem push_grows (u : FiniteUnit) (s : Analysis u.code.width) (e : Edge) :
    s.Le (push u s e) := ⟨send_grows _ _ _, (s.activate_grows _).2⟩

theorem propagate_grows (u : FiniteUnit) (s : Analysis u.code.width) (es : List Edge) :
    s.Le (propagate u s es) := by
  induction es generalizing s with
  | nil => exact .refl _
  | cons e es ih => exact (push_grows u s e).trans (ih _)

theorem propagate_keeps {r : Nat} (absent : ∀ e ∈ es, r ∉ params u e.target) :
    (propagate u s es).values r = s.values r := by
  induction es generalizing s with
  | nil => rfl
  | cons e es ih =>
    exact (ih (s := push u s e) (fun _ m => absent _ (List.mem_cons_of_mem _ m))).trans
      (send_keeps (absent _ List.mem_cons_self) _ _)

theorem no_new {b : Nat} (miss : ∀ e ∈ es, b ≠ e.target) :
    (propagate u s es).executable b = s.executable b := by
  induction es generalizing s with
  | nil => rfl
  | cons e es ih =>
    change (propagate u (push u s e) es).executable b = _
    rw [ih (fun _ m => miss _ (List.mem_cons_of_mem _ m))]
    simp [push, Analysis.activate, (miss e List.mem_cons_self).symm]

theorem propagated (later : (propagate u s es).Le t)
    (same : ∀ e ∈ es, Same e.args s.values t.values) :
    ∀ e ∈ es, t.executable e.target ∧ Receives t.values (params u e.target) e.args := by
  induction es generalizing s with
  | nil => intros; contradiction
  | cons e es ih =>
    have bound := (propagate_grows u (push u s e) es).trans later
    intro f mem
    rcases List.mem_cons.mp mem with rfl | rest
    · exact ⟨bound.2 _ (by simp [push, Analysis.activate]),
        received bound.1 (same _ List.mem_cons_self)⟩
    · exact ih (s := push u s e) later (fun _ m _ use =>
        (push_grows u s e).1.between bound.1 (same _ (List.mem_cons_of_mem e m) _ use)) _ rest

theorem arg_same {w : Nat → Nat} {a b : Table w} (same : Same (termUses k) a b)
    (e) (mem : e ∈ successors (reduce a k)) : Same e.args a b :=
  fun _ m => same _ (List.mem_append_right _ (List.mem_flatMap.mpr
    ⟨e, edges_subset _ _ mem, m⟩))

theorem delivered (same : Same (termUses k) s.values t.values)
    (later : (propagate u s (successors (reduce s.values k))).Le t) : Delivered u t k := by
  unfold Delivered
  rw [← reduce_eq same]
  exact propagated later (arg_same same)

theorem Delivered.keeps (ok : Delivered u s k) (later : s.Le t)
    (same : Same (termUses k) s.values t.values) : Delivered u t k := by
  unfold Delivered
  rw [← reduce_eq same]
  intro e he
  exact ⟨later.2 _ (ok _ he).1, (ok _ he).2.keeps later.1 (arg_same same _ he)⟩

#print axioms propagate_grows
#print axioms propagate_keeps
#print axioms no_new
#print axioms delivered
#print axioms Delivered.keeps
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Dce SSA

/-- A layout retains the interpretation of each original instruction.
    Additional syntax for specialized pure operations can refine the
    default dynamic row without changing CFG semantics. -/
structure Layout (u : FiniteUnit) where
  four : Bool
  bit : Nat → Bool
  cert : Plane.Certificate u four
  rows : Nat → List (Row u.code.width ⟨four, u.code.signed, bit, cert.mark⟩)
  source : ∀ pc b, u.code.blocks pc = some b → original (rows pc) = b.instructions

namespace Layout
variable {u : FiniteUnit} {s t : Analysis u.code.width} {pc q r : Nat} {b : Block u.code.width}

def basic (u : FiniteUnit) (four : Bool) (bit : Nat → Bool) : Layout u where
  four := four
  bit := bit
  cert := Plane.analyze u four
  rows := fun pc =>
    ((u.code.blocks pc).map fun b =>
      b.instructions.map (core ⟨four, u.code.signed, bit, (Plane.analyze u four).mark⟩)).getD []
  source := by
    intro pc b hb
    simp [original, hb, List.map_map, Function.comp_def]

variable (l : Layout u)

def mid (pc : Nat) (s : Analysis u.code.width) : Analysis u.code.width :=
  { s with values := scan (l.rows pc) s.values }

def chosen (pc : Nat) (s : Analysis u.code.width) (k : Terminator) :=
  successors (reduce (l.mid pc s).values k)

def runBlock (pc : Nat) (s : Analysis u.code.width) (k : Terminator) :=
  propagate u (l.mid pc s) (l.chosen pc s k)

def visit (pc : Nat) (s : Analysis u.code.width) :=
  match u.code.blocks pc with
  | none => s
  | some b => l.runBlock pc s b.term

def Complete (s : Analysis u.code.width) (pc : Nat) :=
  ∀ b, u.code.blocks pc = some b → Settled (l.rows pc) s.values ∧ Delivered u s b.term

theorem grows (pc : Nat) (s : Analysis u.code.width) : s.Le (l.visit pc s) := by
  simp only [visit]
  split
  · exact .refl _
  · rename_i b _
    exact Analysis.Le.trans (t := l.mid pc s) ⟨Sccp.grows (l.rows pc) s.values, fun _ => id⟩
      (propagate_grows u (l.mid pc s) (l.chosen pc s b.term))

theorem after_scan (hb : u.code.blocks pc = some b) (s : Analysis u.code.width) :
    Table.Le (scan (l.rows pc) s.values) (l.visit pc s).values := by
  rw [visit, hb]
  exact (propagate_grows u (l.mid pc s) (l.chosen pc s b.term)).1

theorem fixed_definition (h : Valid u) (hb : u.code.blocks pc = some b)
    (m : r ∈ written b.instructions) (target : Nat) : r ∉ params u target := by
  cases ht : u.code.blocks target with
  | none => simp [params, ht]
  | some y =>
    simp only [params, ht, Option.map_some, Option.getD_some]
    intro mem
    exact (List.nodup_append.mp h.unique).2.2 _
      (FiniteUnit.rows_subset ht (fun _ t => t.params) mem) _
      (FiniteUnit.rows_subset hb (fun _ t => written t.instructions) m) rfl

theorem output_eq (h : Valid u) (hb : u.code.blocks pc = some b)
    (m : r ∈ written b.instructions) (s : Analysis u.code.width) :
    scan (l.rows pc) s.values r = (l.visit pc s).values r := by
  rw [visit, hb]
  exact (propagate_keeps (s := l.mid pc s) (es := l.chosen pc s b.term)
    (fun e _ => fixed_definition h hb m e.target)).symm

theorem foreign (h : Valid u) (hb : u.code.blocks pc = some b)
    (m : r ∈ written b.instructions) (ne : q ≠ pc) (s : Analysis u.code.width) :
    s.values r = (l.visit q s).values r := by
  rw [visit]
  cases ht : u.code.blocks q with
  | none => rfl
  | some y =>
    have away : r ∉ written (original (l.rows q)) := by
      rw [l.source _ _ ht]
      intro hit
      apply Schedule.rows_unique (List.nodup_append.mp h.unique).2.1
        (u.covers _ _ hb) (u.covers _ _ ht) ne (r := r)
      · simpa [hb] using m
      · simpa [ht] using hit
    exact (unchanged away _).symm.trans
      (propagate_keeps (s := l.mid q s) (es := l.chosen q s y.term)
        (fun e _ => fixed_definition h hb m e.target)).symm

#print axioms basic
#print axioms grows
#print axioms output_eq
#print axioms foreign
end Layout
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open SSA Dce

variable {u : FiniteUnit} {pc q : Nat} {b : Block u.code.width}
  {s t : Analysis u.code.width} {w : Nat → Nat}

/-- Registers read from other blocks and all used block parameters.
    A user can be queued by a change on a backedge to itself. -/
def external (b : Block w) :=
  (b.instructions.flatMap required ++ termUses b.term).filter
    (fun r => decide (r ∉ written b.instructions))

def wake (u : FiniteUnit) (s t : Analysis u.code.width) (pc : Nat) : Bool :=
  t.executable pc && (!s.executable pc ||
    ((u.code.blocks pc).map fun b =>
      (external b).any fun r => decide (s.values r ≠ t.values r)).getD false)

theorem quiet (hb : u.code.blocks pc = some b) (live : t.executable pc)
    (h : wake u s t pc = false) : s.executable pc ∧ Same (external b) s.values t.values := by
  simpa [wake, Same, live, hb, List.any_eq_false] using h

theorem idle (s : Analysis u.code.width) (pc : Nat) : wake u s s pc = false := by
  cases h : u.code.blocks pc <;> simp [wake, h, List.any_eq_false]

namespace Layout
variable (l : Layout u)

theorem inputs (hb : u.code.blocks pc = some b)
    (eq : Same (external b) s.values t.values) :
    ∀ r ∈ reads (l.rows pc) ++ termUses b.term, r ∉ written b.instructions → s.values r = t.values r := by
  intro r m other
  rw [reads, l.source _ _ hb] at m
  exact eq _ (List.mem_filter.mpr ⟨m, decide_eq_true other⟩)

theorem complete_self (valid : Valid u) (hb : u.code.blocks pc = some b)
    (eq : Same (external b) s.values (l.visit pc s).values) :
    Settled (l.rows pc) (l.visit pc s).values ∧ Delivered u (l.visit pc s) b.term := by
  have early := l.inputs hb eq
  have scope := valid.scope hb
  constructor
  · apply settled (k := b.term) (s := available u pc b.params) _ _ _ (l.after_scan hb s)
    · rw [l.source _ _ hb]; exact scope
    · intro r m avail
      exact early r (List.mem_append_left _ m) (fun w => scope.fresh _ w avail)
    · intro r m
      rw [l.source _ _ hb] at m
      exact l.output_eq valid hb m s
  · apply delivered (s := l.mid pc s)
    · intro r use
      by_cases writtenHere : r ∈ written b.instructions
      · exact l.output_eq valid hb writtenHere s
      · change scan _ _ _ = _
        rw [unchanged (by rw [l.source _ _ hb]; exact writtenHere)]
        exact early r (List.mem_append_right _ use) writtenHere
    · rw [visit, hb]; exact .refl _

theorem complete_other (valid : Valid u) (hb : u.code.blocks pc = some b) (ne : q ≠ pc)
    (done : l.Complete s pc) (eq : Same (external b) s.values (l.visit q s).values) :
    Settled (l.rows pc) (l.visit q s).values ∧ Delivered u (l.visit q s) b.term := by
  have all : Same (reads (l.rows pc) ++ termUses b.term) s.values (l.visit q s).values := by
    intro r m
    by_cases atPc : r ∈ written b.instructions
    · exact l.foreign valid hb atPc ne s
    · exact l.inputs hb eq r m atPc
  obtain ⟨ready, sent⟩ := done _ hb
  exact ⟨ready.keeps (fun _ m => all _ (List.mem_append_left _ m)) (l.grows _ _).1,
    sent.keeps (l.grows _ _) (fun _ m => all _ (List.mem_append_right _ m))⟩

theorem complete (valid : Valid u) (old : q ≠ pc → l.Complete s pc)
    (live : (l.visit q s).executable pc) (no : wake u s (l.visit q s) pc = false) :
    l.Complete (l.visit q s) pc := by
  intro b hb
  have eq := (quiet hb live no).2
  by_cases current : q = pc
  · subst q; exact l.complete_self valid hb eq
  · exact l.complete_other valid hb current (old current) eq

#print axioms complete_self
#print axioms complete_other
#print axioms complete
end Layout
end Optimizer.Sir.Execution.Sccp

/- Only changes observed by a user can create work. Count the remaining
   possible activations and the remaining two increases of each input.
   Changes to a dead register need no contribution to this bound. -/
namespace Optimizer.Sir.Execution.Sccp

namespace Score

variable {f g : Nat → Nat} {keys : List Nat}

def sum (keys : List Nat) (f : Nat → Nat) := (keys.map f).sum

theorem le (keys : List Nat) (bound : ∀ r, g r ≤ f r) : sum keys g ≤ sum keys f := by
  induction keys with
  | nil => exact Nat.le_refl _
  | cons r xs ih => simp only [sum, List.map_cons, List.sum_cons] at *; exact Nat.add_le_add (bound r) ih

theorem lt (bound : ∀ r, g r ≤ f r) {r : Nat} (hit : r ∈ keys) (strict : g r < f r) :
    sum keys g < sum keys f := by
  induction keys with
  | nil => contradiction
  | cons x xs ih =>
    simp only [sum, List.map_cons, List.sum_cons]
    rcases List.mem_cons.mp hit with rfl | m
    · exact Nat.add_lt_add_of_lt_of_le strict (le xs bound)
    · exact Nat.add_lt_add_of_le_of_lt (bound x) (ih m)

end Score

variable {u : FiniteUnit} {s t : Analysis u.code.width} {pc : Nat}

def watched (u : FiniteUnit) (pc : Nat) :=
  ((u.code.blocks pc).map external).getD []

def score (u : FiniteUnit) (s : Analysis u.code.width) (pc : Nat) :=
  (if s.executable pc then 0 else 1) + Score.sum (watched u pc) fun r => (s.values r).room

def remaining (u : FiniteUnit) (s : Analysis u.code.width) := Score.sum u.keys (score u s)

theorem score_le (h : s.Le t) (pc : Nat) : score u t pc ≤ score u s pc := by
  apply Nat.add_le_add _ (Score.le _ (fun r => (h.1 r).decreases.1))
  by_cases active : s.executable pc
  · simp [active, h.2 _ active]
  · split <;> simp_all

theorem score_lt (h : s.Le t) (hit : wake u s t pc) : score u t pc < score u s pc := by
  obtain ⟨active, why⟩ := Bool.and_eq_true_iff.mp hit
  rcases Bool.or_eq_true_iff.mp why with first | changed
  · apply Nat.add_lt_add_of_lt_of_le _ (Score.le _ (fun r => (h.1 r).decreases.1))
    simp only [Bool.not_eq_true'] at first
    simp [active, first]
  · have gain : ∃ r ∈ watched u pc, s.values r ≠ t.values r := by
      cases hb : u.code.blocks pc with
      | none => simp [hb] at changed
      | some b => simpa [watched, hb] using changed
    obtain ⟨r, m, diff⟩ := gain
    apply Nat.add_lt_add_of_le_of_lt _ (Score.lt (fun i => (h.1 i).decreases.1) m ((h.1 r).decreases.2 diff))
    simp [active]

theorem drops (h : s.Le t) (hit : pc ∈ u.keys) (why : wake u s t pc) :
    remaining u t < remaining u s := Score.lt (score_le h) hit (score_lt h why)

#print axioms score_le
#print axioms drops
end Optimizer.Sir.Execution.Sccp

/- Any queue policy that preserves the pending users suffices.
   The concrete policy appends and suppresses duplicate entries. -/
namespace Optimizer.Sir.Execution.Sccp
open SSA
open Dce (params)
open VectorQueue (Policy)

def fifo : Policy where
  merge := fun pending users => (pending ++ users).eraseDups
  members := by simp

variable {u : FiniteUnit} {s t : Analysis u.code.width} {todo : List Nat} {pc : Nat}

def queue (u : FiniteUnit) (p : Policy) (s t : Analysis u.code.width) (tail : List Nat) :=
  let changed := u.keys.filter (wake u s t)
  if changed = [] then tail else p.merge tail changed

theorem queued (p : Policy) (tail : List Nat) (pc : Nat) :
    pc ∈ queue u p s t tail ↔ pc ∈ tail ∨ (pc ∈ u.keys ∧ wake u s t pc) := by
  simp only [queue, ← List.mem_filter]
  split
  · rename_i h
    simp [h]
  · exact p.members _ _ _

theorem less (p : Policy) (h : s.Le t) (tail : List Nat) :
    Prod.Lex (· < ·) (· < ·) (remaining u t, (queue u p s t tail).length)
      (remaining u s, (pc :: tail).length) := by
  have le : remaining u t ≤ remaining u s := Score.le _ (score_le h)
  rcases Nat.lt_or_eq_of_le le with lt | eq
  · exact Prod.Lex.left _ _ lt
  · have nil : u.keys.filter (wake u s t) = [] := by
      apply List.eq_nil_iff_forall_not_mem.mpr
      intro x m
      obtain ⟨mem, changed⟩ := List.mem_filter.mp m
      exact Nat.ne_of_lt (drops h mem changed) eq
    simp only [queue, nil, ↓reduceIte, eq]
    exact Prod.Lex.right _ (Nat.lt_succ_self _)

namespace Layout
variable (l : Layout u)

def drain (p : Policy) (s : Analysis u.code.width) (todo : List Nat) : Analysis u.code.width :=
  match todo with
  | [] => s
  | pc :: tail =>
    let t := l.visit pc s
    drain p t (queue u p s t tail)
termination_by (remaining u s, todo.length)
decreasing_by exact less p (l.grows _ _) _

def init (u : FiniteUnit) : Analysis u.code.width :=
  ⟨fun pc => decide (pc = u.code.entry), Table.initial _ (params u u.code.entry)⟩

def solve (p : Policy) := l.drain p (init u) [u.code.entry]

structure Pending (s : Analysis u.code.width) (todo : List Nat) : Prop where
  entry : s.executable u.code.entry
  ready : ∀ pc, s.executable pc → pc ∉ todo → l.Complete s pc

theorem start : l.Pending (init u) [u.code.entry] := by
  constructor
  · simp [init]
  · intro pc live miss
    simp [init] at live
    exact False.elim (miss (List.mem_singleton.mpr live))

theorem pop (valid : Valid u) (h : l.Pending s (pc :: todo)) (t : Analysis u.code.width)
    (eq : t = l.visit pc s) {next : List Nat} (carry : todo ⊆ next)
    (users : ∀ b ∈ u.keys, wake u s t b → b ∈ next) : l.Pending t next := by
  subst t
  refine ⟨(l.grows pc s).2 _ h.entry, fun b live miss block hb => ?_⟩
  have no : wake u s (l.visit pc s) b = false :=
    Bool.eq_false_iff.mpr (fun changed => miss (users b (u.covers _ _ hb) changed))
  have was := (quiet hb live no).1
  apply l.complete valid _ live no block hb
  intro ne
  exact h.ready b was (fun m => miss (carry ((List.mem_cons.mp m).resolve_left ne.symm)))

theorem drained (p : Policy) (valid : Valid u) (h : l.Pending s todo) :
    l.Pending (l.drain p s todo) [] := by
  induction s, todo using Layout.drain.induct l p with
  | case1 => rw [drain]; exact h
  | case2 s pc tail t ih =>
    rw [drain]
    apply ih
    exact l.pop valid h t rfl (fun _ mem => (queued _ _ _).mpr (.inl mem))
      (fun _ m changed => (queued _ _ _).mpr (.inr ⟨m, changed⟩))

theorem growing (p : Policy) (s : Analysis u.code.width) (todo : List Nat) :
    s.Le (l.drain p s todo) := by
  induction s, todo using Layout.drain.induct l p with
  | case1 => rw [drain]; exact .refl _
  | case2 s pc tail t ih =>
    rw [drain]
    exact (l.grows pc s).trans ih

theorem caller (p : Policy) (s : Frame u.code.width) :
    Holds (l.solve p).values s (available u u.code.entry (params u u.code.entry)) := by
  rintro r (arg | old)
  · exact ((l.growing p (init u) [u.code.entry]).1 r).keeps (Table.caller _ _ s.regs r arg)
  · exact (entry_prior u r old).elim

theorem fixed (p : Policy) (valid : Valid u) :
    (l.solve p).executable u.code.entry ∧ ∀ pc, (l.solve p).executable pc → l.Complete (l.solve p) pc := by
  have done := l.drained p valid l.start
  exact ⟨done.entry, fun b live => done.ready b live List.not_mem_nil⟩

#print axioms drain
#print axioms pop
#print axioms fixed
end Layout
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open SSA Dce
variable {w : Nat → Nat} {m : Mode} {xs : List (Row w m)} {a : Table w}
  {k : Terminator} {ready : SSA.Set} {s : Frame w} {row : Row w m}

theorem step (scope : Scoped k (row.src :: original xs) ready)
    (explicit : (info row.src).readsAll = false)
    (h : row.Done a) (ok : Holds a s ready) (safe : Plane.Safe m.clear s ready) :
    execute m.four m.signed (row.edit a) s = execute m.four m.signed row.src s ∧
    Holds a (execute m.four m.signed row.src s).2.1 (afterDef ready row.src) := by
  obtain ⟨same, hit⟩ := h.executes (s := s)
    ⟨fun _ use => ok _ (scope.uses.1 _ use), fun _ use => safe _ (scope.uses.1 _ use)⟩
  refine ⟨same, ?_⟩
  rintro r (old | dst)
  · have eq := keeps m.four m.signed s row.src explicit (scope.fresh_head old)
    simp only [val, Value.mk.injEq, heq_eq_eq, true_and] at eq
    rw [eq]
    exact ok _ old
  · exact hit _ dst

theorem same_body {u : FiniteUnit} {four : Bool} {bit : Nat → Bool}
    (cert : Plane.Certificate u four)
    {xs : List (Row u.code.width ⟨four,u.code.signed,bit,cert.mark⟩)}
    {a : Table u.code.width} {s : Frame u.code.width}
    (scope : Scoped k (original xs) ready)
    (read : Copies.Explicit u) (sub : original xs ⊆ instructions u)
    (h : Settled xs a) (ok : Holds a s ready) (safe : Plane.Safe cert.mark s ready) :
    body four u.code.signed (edited a xs) s = body four u.code.signed (original xs) s ∧
    (let out := body four u.code.signed (original xs) s
     out.2.2 = none → Holds a out.2.1 (after ready (original xs)) ∧
       Plane.Safe cert.mark out.2.1 (after ready (original xs))) := by
  induction xs generalizing ready s with
  | nil => rw [show original ([] : List (Row u.code.width ⟨four,u.code.signed,bit,cert.mark⟩)) = []
      from rfl, after_nil]; exact ⟨rfl, fun _ => ⟨ok,safe⟩⟩
  | cons row xs ih =>
    simp only [original, List.map_cons] at scope sub
    have mem := sub List.mem_cons_self
    obtain ⟨head, now⟩ := step (xs := xs) scope (read _ mem)
      (h _ List.mem_cons_self) ok safe
    obtain ⟨same, final⟩ := ih scope.tail
      (fun _ hi => sub (List.mem_cons_of_mem _ hi))
      (fun y hy => h _ (List.mem_cons_of_mem _ hy)) now (cert.next read scope safe mem)
    simp only [show original (row::xs) = row.src :: original xs from rfl,
      show edited a (row::xs) = row.edit a :: edited a xs from rfl, body, head, after_cons]
    generalize he : execute four u.code.signed row.src s = out at *
    obtain ⟨events, t, status⟩ := out
    cases status with
    | some => exact ⟨rfl, by simp⟩
    | none =>
      simp only at same final ⊢
      rw [same]
      exact ⟨rfl, final⟩

#print axioms step
#print axioms same_body
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp.Layout
open SSA Dce
open VectorQueue (Policy)
variable {u : FiniteUnit} {pc : Nat} {b : Block u.code.width}
variable (l : Layout u)

def replace (a : Table u.code.width) (pc : Nat) (b : Block u.code.width) :
    Block u.code.width := ⟨b.params, edited a (l.rows pc), reduce a b.term⟩

def transform (a : Table u.code.width) : ExecutionUnit :=
  { u.code with blocks := fun pc => (u.code.blocks pc).map (l.replace a pc) }

def unit (a : Table u.code.width) : FiniteUnit where
  code := l.transform a
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨_, ho, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ ho
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨b, hb⟩ := u.entry_block
      exact ⟨l.replace a u.code.entry b, by simp [transform, hb]⟩
    intro pc b hb e he
    simp only [transform, Option.map_eq_some_iff] at hb
    obtain ⟨orig, ho, rfl⟩ := hb
    obtain ⟨t, ht, fit⟩ := FiniteUnit.target_block ho (edges_subset a orig.term he)
    exact ⟨l.replace a e.target t, by simp [transform, ht], fit⟩

def rel (v : Analysis u.code.width)
    (pc : Nat) (s : Frame u.code.width) (pc' : Nat) (t : Frame u.code.width) :=
  pc = pc' ∧ s = t ∧ v.executable pc ∧ Holds v.values s (available u pc (params u pc)) ∧
    Plane.Safe l.cert.mark s (available u pc (params u pc))

theorem finish_sound (h : Valid u) (hb : u.code.blocks pc = some b) {s : Frame u.code.width}
    {v : Analysis u.code.width} (done : Delivered u v b.term)
    (ok : Holds v.values s (after (available u pc b.params) b.instructions))
    (safe : Plane.Safe l.cert.mark s (after (available u pc b.params) b.instructions)) :
    ControlRel (rel l v) (finish u.code b.term s)
      (finish (l.transform v.values) (reduce v.values b.term) s) := by
  have use := (h.uses _ _ hb).terminal
  have same := selected (a := v.values) (s := s) (k := b.term) (fun _ m => ok _ (use _ m))
  simp only [finish, transform, same]
  cases picked : choose b.term s with
  | inr => exact .exit _ rfl
  | inl e =>
    have he := choose_mem picked
    have chosen := choose_mem (same.trans picked)
    obtain ⟨target, ht, _⟩ := FiniteUnit.target_block hb he
    obtain ⟨live, recv⟩ := done _ chosen
    have args : ∀ r ∈ e.args, Fact.holds (s.regs r) (v.values r) :=
      fun r m => ok _ (use _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨e, he, m⟩)))
    have step : e.target ∈ edges u pc := by
      simp only [edges, hb, Option.map_some, Option.getD_some]
      exact List.mem_map_of_mem he
    have prev : Holds v.values s (prior u e.target) := fun r m => ok r (across hb step m)
    simp only [ht, Option.map_some, Option.bind_some, replace]
    cases run : transfer s target.params e.args s with
    | none => exact .exit _ rfl
    | some out =>
      refine .go ⟨rfl, rfl, live, ?_⟩
      simp only [params, ht, Option.map_some, Option.getD_some] at recv ⊢
      exact ⟨transfer_ok args recv prev run, l.cert.enter h hb he ht safe run⟩

theorem trace (p : Policy) (h : Valid u) (read : Copies.Explicit u) :
    Related (lower l.four u.code) (lower l.four (l.unit (l.solve p).values).code) := by
  obtain ⟨entry, fixed⟩ := l.fixed p h
  refine ⟨rel l (l.solve p), by simp [lower, signature, unit, transform, replace, Option.map_map, Function.comp_def], ?_, ?_⟩
  · rintro m _ rfl seed
    exact ⟨rfl, rfl, entry, l.caller p _, l.cert.start _⟩
  rintro pc s _ _ ⟨rfl, rfl, live, ok, safe⟩
  simp only [lower, unit, transform]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl, .exit _ rfl⟩
  | some b =>
    obtain ⟨rows, targets⟩ := fixed _ live _ hb
    simp only [params, hb, Option.map_some, Option.getD_some] at ok safe
    have scope := h.scope hb
    have sub := FiniteUnit.rows_subset hb (fun _ b => b.instructions)
    rw [← l.source _ _ hb] at scope sub
    obtain ⟨same, carry⟩ := same_body l.cert scope read sub rows ok safe
    rw [l.source _ _ hb] at same carry
    simp only [Option.map_some, replace, same]
    refine ⟨trivial, ?_⟩
    cases stop : (body l.four u.code.signed b.instructions s).2.2 with
    | some => exact .exit _ rfl
    | none => exact l.finish_sound h hb targets (carry stop).1 (carry stop).2

#print axioms unit
#print axioms finish_sound
#print axioms trace
end Optimizer.Sir.Execution.Sccp.Layout
