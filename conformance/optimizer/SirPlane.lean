import SirArithmetic
import SirPasses
import SirSubstitution
import VectorQueue

namespace Optimizer.Sir.Execution.Sccp
open Projected SSA

variable {w : Nat → Nat} {a b : Table w} {k : Terminator} {s : Frame w} {n : Nat}

/-- Only exact conditions decide a branch. In particular, a masked
    condition keeps both edges, regardless of its payload. -/
def reduce (a : Table w) : Terminator → Terminator
  | .branch x yes no =>
    match sccpTruth (a x) with
    | some v => sccpJump v yes no
    | none => .branch x yes no
  | k => k

theorem edges_subset (a : Table w) (k : Terminator) :
    successors (reduce a k) ⊆ successors k := by
  cases k with
  | branch x y z =>
    cases h : sccpTruth (a x) with
    | none => simp [reduce, h]
    | some v => cases v <;> simp [reduce, h, sccp_jump, successors]
  | _ => exact List.Subset.refl _

theorem term_subset (a : Table w) (k : Terminator) :
    termUses (reduce a k) ⊆ termUses k := by
  intro r m
  rcases List.mem_append.mp m with flag | arg
  · apply List.mem_append_left
    cases k with
    | branch x =>
      cases h : sccpTruth (a x) with
      | some v => simp [reduce, h, sccp_jump, controlUses] at flag
      | none => simpa only [reduce, h] using flag
    | _ => exact flag
  · obtain ⟨e, mem, hit⟩ := List.mem_flatMap.mp arg
    exact List.mem_append_right _ (List.mem_flatMap.mpr ⟨_, edges_subset _ _ mem, hit⟩)

def Same (xs : List Nat) (a b : Table w) := ∀ r ∈ xs, a r = b r

theorem reduce_eq (h : Same (termUses k) a b) : reduce a k = reduce b k := by
  cases k with
  | branch x => simp only [reduce, h x (List.mem_append_left _ List.mem_cons_self)]
  | _ => rfl

theorem truth_value {v : Fact (Word n)} {x : Word n} {test : Bool}
    (h : Fact.holds x v) (ok : sccpTruth v = some test) :
    x.mask = 0 ∧ decide (x.payload ≠ 0) = test := by
  rw [sccp_truth] at ok
  cases v with
  | constant word =>
    change x = word at h
    subst word
    simp only [truth] at ok
    split at ok
    · exact ⟨by assumption, Option.some.inj ok⟩
    · contradiction
  | _ => contradiction

def Holds (a : Table w) (s : Frame w) (ready : SSA.Set) := ∀ r, ready r → Fact.holds (s.regs r) (a r)

theorem selected (ok : ∀ r ∈ termUses k, Fact.holds (s.regs r) (a r)) :
    choose (reduce a k) s = choose k s := by
  cases k with
  | branch x y z =>
    cases h : sccpTruth (a x) with
    | none => simp [reduce, h]
    | some v =>
      have truthy := (truth_value (ok x (List.mem_append_left _ List.mem_cons_self)) h).2
      simp [reduce, h, sccp_jump, ← truthy, choose, ite_not]
  | _ => rfl

#print axioms edges_subset
#print axioms term_subset
#print axioms reduce_eq
#print axioms truth_value
#print axioms selected
end Optimizer.Sir.Execution.Sccp

/- The mask analysis only asserts absence of X and Z. In particular,
   the Bit declaration alone does not certify a load or a call. -/
namespace Optimizer.Sir.Execution.Plane
open Dce SSA
open BooleanFlow (Bits)
variable {w : Nat → Nat} {four : Bool} {d x : Nat}

def Clear {n : Nat} (x : Word n) := x.mask = 0

def Safe (mark : Bits) (s : Frame w) (ready : SSA.Set) :=
  ∀ r, ready r → mark r → Clear (s.regs r)

def agree (mark : Bits) (s : Frame w) (i : Instruction w) :=
  ∀ r ∈ required i, mark r → Clear (s.regs r)

/-- None means that no combination of clear operands suffices. An
    empty dependency list certifies an unconditionally clear result. -/
abbrev Need := Option (List Nat)
def supported (mark : Bits) (xs : Need) :=
  match xs with
  | none => false
  | some rs => rs.all mark

def feeds (sign : Nat → Bool) (four : Bool) (i : Instruction w) (d : Nat) (xs : Need) :=
  ∀ mark s, agree mark s i → supported mark xs →
    Clear ((execute four sign i s).2.1.regs d)

def needs (four : Bool) : Instruction w → Need
  | .imm _ x => if four && x.mask != 0 then none else some []
  | .load d .. => if !four && w d ≤ 64 then some [] else none
  | .localOp (.ident _ x) => some [x]
  | .localOp (.mux _ c y n ..) => some [c,y,n]
  | _ => none

theorem cast {n k : Nat} {x : Word n} (h : Clear x) (sign : Bool) :
    Clear (castWord k sign x) := by
  unfold Clear at *
  simp [castWord, h]
  split <;> simp [BitVec.signExtend]

theorem resize {n k : Nat} {x : Word n} (h : Clear x) (eq : n = k) :
    Clear (eq ▸ x : Word k) := by subst k; exact h

theorem mux_clear {n k : Nat} {c : Word k} {y z : Word n}
    (hc : Clear c) (hy : Clear y) (hz : Clear z) : Clear (mux c y z) := by
  unfold Clear at *
  simp [mux, hc]
  split <;> assumption

theorem basic (sign : Nat → Bool) (four : Bool) {i : Instruction w} (dst : (info i).dst = some d) :
    feeds sign four i d (needs four i) := by
  intro mark s args ok
  cases i with
  | imm a x =>
    simp [info, pureDef] at dst
    subst d
    cases four <;> simp [Clear, execute, write]
    apply Classical.byContradiction
    intro bad
    simp [needs, supported, bad] at ok
  | load a p k =>
    simp [info, pureDef] at dst
    subst d
    simp only [needs] at ok
    split at ok
    · rename_i good
      simp [Bool.and_eq_true] at good
      simp [execute, write, Clear, good.1, good.2]
    · contradiction
  | localOp op =>
    cases op with
    | ident a x =>
      simp [info, pureDef] at dst
      subst d
      simp [needs, supported] at ok
      simp only [execute, step, write, ↓reduceDIte]
      exact cast (args x List.mem_cons_self ok) _
    | mux a c y n hy hn =>
      simp [info, pureDef] at dst
      subst d
      change ∀ r ∈ [c, y, n], mark r → Clear (s.regs r) at args
      simp [needs, supported] at ok
      simp only [execute, step, write, ↓reduceDIte]
      exact mux_clear (args c (by simp) ok.1) (resize (args y (by simp) ok.2.1) hy)
        (resize (args n (by simp) ok.2.2) hn)
    | other => contradiction
  | _ => contradiction

#print axioms cast
#print axioms mux_clear
#print axioms basic
end Optimizer.Sir.Execution.Plane

/- A register is known two-state only if its defining operation or every
   incoming argument warrants it. Each iteration reads a snapshot. -/
namespace Optimizer.Sir.Execution.Plane
open Dce SSA
open BooleanFlow (Bits)

abbrev Rules := List (Nat × Need)
variable {u : FiniteUnit} {four : Bool} {i : Instruction u.code.width} {d x : Nat}

structure Encoding (u : FiniteUnit) (four : Bool) where
  rules : Rules
  cover : ∀ i ∈ instructions u, ∀ d, (info i).dst = some d →
    ∃ need, (d, need) ∈ rules ∧ feeds u.code.signed four i d need

def encoding (u : FiniteUnit) (four : Bool) : Encoding u four where
  rules := (instructions u).filterMap fun i => (info i).dst.map fun d => (d, needs four i)
  cover := by
    intro i m d dst
    exact ⟨_, List.mem_filterMap.mpr ⟨_, m, by simp [dst]⟩, basic _ _ dst⟩

def links (u : FiniteUnit) : Rules := u.rows fun _ b =>
  (successors b.term).flatMap fun e =>
    ((Dce.params u e.target).zip e.args).map fun p => (p.1, some [p.2])

theorem records {pc : Nat} {b : Block u.code.width} (hb : u.code.blocks pc = some b)
    {e : Edge} (he : e ∈ successors b.term) {t : Block u.code.width}
    (ht : u.code.blocks e.target = some t) (pair : (d,x) ∈ t.params.zip e.args) :
    (d, some [x]) ∈ links u := by
  apply FiniteUnit.rows_subset hb _
  refine List.mem_flatMap.mpr ⟨e, he, List.mem_map.mpr ⟨(d,x), ?_, rfl⟩⟩
  simpa [Dce.params, ht] using pair

def advance (rules : Rules) (s : Bits) (d : Nat) :=
  rules.all fun r => r.1 != d || supported s r.2

theorem advance_iff {rules : Rules} {s : Bits} :
    advance rules s d ↔ ∀ need, (d,need) ∈ rules → supported s need := by
  simp only [advance, List.all_eq_true, Prod.forall, Bool.or_eq_true, bne_iff_ne]
  constructor
  · intro h need mem; exact (h d need mem).resolve_left (fun ne => ne rfl)
  · intro h r need mem
    by_cases eq : r = d
    · subst r; exact .inr (h _ mem)
    · exact .inl eq

theorem mono (rules : Rules) : BooleanFlow.Monotone (advance rules) := by
  intro a b inc r ok
  rw [advance_iff] at ok ⊢
  intro need mem
  specialize ok need mem
  cases need with
  | none => contradiction
  | some rs => exact List.all_eq_true.mpr (fun x m => inc x (List.all_eq_true.mp ok x m))

structure Certificate (u : FiniteUnit) (four : Bool) where
  mark : Bits
  caller : ∀ r ∈ params u u.code.entry, ¬mark r
  row : ∀ i ∈ instructions u, ∀ d, (info i).dst = some d → mark d →
    ∀ s, agree mark s i → Clear ((execute four u.code.signed i s).2.1.regs d)
  arg : ∀ pc b, u.code.blocks pc = some b → ∀ e ∈ successors b.term,
    ∀ t, u.code.blocks e.target = some t → ∀ p x, (p,x) ∈ t.params.zip e.args → mark p → mark x

def infer (e : Encoding u four) : Certificate u four :=
  let rs := e.rules ++ links u ++ (params u u.code.entry).map (fun r => (r, none))
  let a := BooleanFlow.solve (sites u) false (advance rs)
  have ok : ∀ d, a d → ∀ need, (d,need) ∈ rs → supported a need := by
    intro d hit
    have eq : BooleanFlow.step (sites u) false (advance rs) a d = true :=
      (congrFun (BooleanFlow.fixed (mono rs) (sites u) false) d).trans hit
    simp only [BooleanFlow.step] at eq
    split at eq
    · exact advance_iff.mp eq
    · contradiction
  { mark := a
    caller := by
      intro r hr marked
      have denied := ok r marked none (List.mem_append_right _ (List.mem_map.mpr ⟨r, hr, rfl⟩))
      contradiction
    row := by
      intro i m d dst live s args
      obtain ⟨need, mem, proof⟩ := e.cover i m d dst
      exact proof a s args (ok d live need (List.mem_append_left _ (List.mem_append_left _ mem)))
    arg := by
      intro pc b hb edge he t ht p x pair live
      have known := ok _ live _ (List.mem_append_left _ (List.mem_append_right _ (records hb he ht pair)))
      simpa [supported] using known }

theorem Certificate.start (m : Certificate u four) (s : Frame u.code.width) :
    Safe m.mark s (available u u.code.entry (params u u.code.entry)) := by
  rintro r (arg | prev) marked
  · exact (m.caller r arg marked).elim
  · exact (entry_prior u r prev).elim

def analyze (u : FiniteUnit) (four : Bool) := infer (encoding u four)

#print axioms encoding
#print axioms records
#print axioms mono
#print axioms infer
end Optimizer.Sir.Execution.Plane

namespace Optimizer.Sir.Execution
open Dce SSA

theorem transfer_param {w : Nat → Nat} {s acc t : Frame w} {p : Nat} {ps args : List Nat}
    (tr : transfer s ps args acc = some t) (mem : p ∈ ps) :
    ∃ x, (p,x) ∈ ps.zip args ∧ val t p = val s x := by
  induction ps generalizing args acc with
  | nil => contradiction
  | cons q ps ih =>
    cases args with
    | nil => contradiction
    | cons x xs =>
      simp only [transfer] at tr
      split at tr
      · rename_i eq
        by_cases late : p ∈ ps
        · obtain ⟨y, my, e⟩ := ih tr late
          exact ⟨y, List.mem_cons_of_mem _ my, e⟩
        · obtain rfl := (List.mem_cons.mp mem).resolve_right late
          refine ⟨x, List.mem_cons_self, ?_⟩
          rw [Subst.transfer_keeps late tr]
          simp only [val, write, ↓reduceDIte]
          clear tr
          generalize s.regs x = word
          generalize w x = n at *
          subst n; rfl
      · contradiction

theorem edge_in {u : FiniteUnit} {pc : Nat} {b : Block u.code.width}
    (hb : u.code.blocks pc = some b) {e : Edge} (he : e ∈ successors b.term) :
    e.target ∈ edges u pc := by
  simp only [edges, hb, Option.map_some, Option.getD_some]
  exact List.mem_map_of_mem he

theorem argument_use {e : Edge} {k : Terminator} (he : e ∈ successors k)
    {ps : List Nat} {p x : Nat} (pair : (p,x) ∈ ps.zip e.args) : x ∈ termUses k :=
  List.mem_append_right _ (List.mem_flatMap.mpr ⟨e, he, List.of_mem_zip pair |>.2⟩)

namespace Plane.Certificate
variable {u : FiniteUnit} {four : Bool} {i : Instruction u.code.width}
  {xs : Code u.code.width} {a : SSA.Set} {s t : Frame u.code.width} {k : Terminator}
  {pc : Nat} {b c : Block u.code.width}
variable (m : Certificate u four)

theorem next (read : Copies.Explicit u) (scope : Scoped k (i::xs) a)
    (pre : Safe m.mark s a) (hit : i ∈ instructions u) :
    Safe m.mark (execute four u.code.signed i s).2.1 (afterDef a i) := by
  rintro r (old | dst) marked
  · have eq := keeps four u.code.signed s i (read _ hit) (scope.fresh_head old)
    rw [Subst.value_congr Clear eq]
    exact pre _ old marked
  · exact m.row _ hit _ dst marked s fun _ use => pre _ (scope.uses.1 _ use)

theorem enter (h : Valid u) (hb : u.code.blocks pc = some b) {e : Edge}
    (he : e ∈ successors b.term) (ht : u.code.blocks e.target = some c)
    (pre : Safe m.mark s (after (available u pc b.params) b.instructions))
    (tr : transfer s c.params e.args s = some t) : Safe m.mark t (available u e.target c.params) := by
  rintro r (arg | old) marked
  · obtain ⟨x, pair, eq⟩ := transfer_param tr arg
    rw [Subst.value_congr Clear eq]
    exact pre _ ((h.uses _ _ hb).terminal _ (argument_use he pair))
      (m.arg _ _ hb _ he _ ht _ _ pair marked)
  · rw [Subst.value_congr Clear (Subst.transfer_keeps (h.fresh_params ht old) tr)]
    exact pre _ (across hb (edge_in hb he) old) marked

#print axioms transfer_param
#print axioms argument_use
#print axioms next
#print axioms enter
end Plane.Certificate
end Optimizer.Sir.Execution
