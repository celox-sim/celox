import SirArithmetic
import SirLogic
import SirPlane
import SvNumeric

/- A row packages a static transfer and a replacement for one instruction.
   Rows are constructed from instruction syntax. Their proofs apply to all
   input tables and all frames consistent with those tables. -/
namespace Optimizer.Sir.Execution.Sccp
open Dce SSA

structure Mode where
  four : Bool
  signed : Nat → Bool
  bit : Nat → Bool
  clear : Nat → Bool

variable {w : Nat → Nat} {mode : Mode} {a b : Table w} {s : Frame w}

structure Inputs (mode : Mode) (i : Instruction w) (a : Table w) (s : Frame w) : Prop where
  fact : ∀ x ∈ required i, Fact.holds (s.regs x) (a x)
  clear : Plane.agree mode.clear s i

structure Row (w : Nat → Nat) (m : Mode) where
  src : Instruction w
  result : Table w → Table w
  edit : Table w → Instruction w
  depends : ∀ a b, Same (required src) a b → result a = result b
  dst : ∀ a, (info (edit a)).dst = (info src).dst
  uses : ∀ a, required (edit a) ⊆ required src
  predicts : ∀ a s, Inputs m src a s → ∀ d, (info src).dst = some d →
    Fact.holds ((execute m.four m.signed src s).2.1.regs d) (result a d)
  same : ∀ a s, Inputs m src a s →
    (∀ d, (info src).dst = some d → Fact.holds ((execute m.four m.signed src s).2.1.regs d) (a d)) →
    execute m.four m.signed (edit a) s = execute m.four m.signed src s

namespace Row
variable {row : Row w mode}

def Done (row : Row w mode) (a : Table w) :=
  ∀ d, (info row.src).dst = some d → Fact.Le (row.result a d) (a d)

def update (row : Row w mode) (a : Table w) : Table w :=
  match (info row.src).dst with
  | none => a
  | some d => a.merge d (row.result a d)

theorem grows (row : Row w mode) (a : Table w) : Table.Le a (row.update a) := by
  simp only [update]
  split
  · exact .refl _
  · exact Table.grows _ _ _

theorem unchanged {d : Nat} (ne : (info row.src).dst ≠ some d) (a : Table w) :
    row.update a d = a d := by
  cases dst : (info row.src).dst with
  | none => simp only [update, dst]
  | some x =>
    simp only [update, dst]
    exact Table.miss (fun eq => ne (eq.symm ▸ dst))

theorem settled (h : Same (required row.src) a b) (later : Table.Le (row.update a) b) :
    row.Done b := by
  intro d dst
  rw [← row.depends a b h]
  apply Fact.Le.trans _ (later d)
  simp only [update, dst]
  exact Table.bound ..

theorem Done.keeps (h : row.Done a) (same : Same (required row.src) a b)
    (later : Table.Le a b) : row.Done b := by
  intro d dst
  rw [← row.depends _ _ same]
  exact (h d dst).trans (later _)

theorem Done.executes (h : row.Done a) (args : Inputs mode row.src a s) :
    execute mode.four mode.signed (row.edit a) s = execute mode.four mode.signed row.src s ∧
    ∀ d, (info row.src).dst = some d →
      Fact.holds ((execute mode.four mode.signed row.src s).2.1.regs d) (a d) := by
  have hit := fun d dst => (h d dst).keeps (row.predicts a s args d dst)
  exact ⟨row.same _ _ args hit, hit⟩

def dynamic (mode : Mode) (i : Instruction w) : Row w mode where
  src := i
  result := fun _ _ => .over
  edit := fun _ => i
  depends := fun _ _ _ => rfl
  dst := fun _ => rfl
  uses := fun _ => List.Subset.refl _
  predicts := fun _ _ _ _ _ => trivial
  same := fun _ _ _ _ => rfl

/-- A masked word cannot be represented by an immediate in a Bit
    register. In two-state mode materialization also clears its mask. -/
def encode (m : Mode) (a : Table w) (d : Nat) (fallback : Instruction w) :=
  match a d with
  | .constant x =>
    if x.mask = 0 ∨ (m.four ∧ m.bit d = false) then Instruction.imm d x else fallback
  | _ => fallback

def single (d : Nat) (v : Fact (Word (w d))) : Table w :=
  fun r => if h : d = r then h ▸ v else .over

structure Pure (w : Nat → Nat) (m : Mode) (d : Nat) where
  inst : Instruction w
  dst : (info inst).dst = some d
  value : Frame w → Word (w d)
  sem : ∀ s, execute m.four m.signed inst s = ([], write id s d (value s), none)
  eval : Table w → Fact (Word (w d))
  depends : ∀ a b, Same (required inst) a b → eval a = eval b
  sound : ∀ a s, Inputs m inst a s → Fact.holds (value s) (eval a)

structure Fallback {d : Nat} (p : Pure w mode d) where
  inst : Table w → Instruction w
  dst : ∀ a, (info (inst a)).dst = some d
  uses : ∀ a, required (inst a) ⊆ required p.inst
  same : ∀ a s, Inputs mode p.inst a s →
    execute mode.four mode.signed (inst a) s = execute mode.four mode.signed p.inst s

variable {d : Nat}

def unchangedCode (p : Pure w mode d) : Fallback p :=
  ⟨fun _ => p.inst, fun _ => p.dst, fun _ => List.Subset.refl _, fun _ _ _ => rfl⟩

def fold (p : Pure w mode d) (f : Fallback p) : Row w mode where
  src := p.inst
  result := fun a => single d (p.eval a)
  edit := fun a => encode mode a d (f.inst a)
  depends := fun a b h => congrArg (single d) (p.depends _ _ h)
  dst := by
    intro a
    rw [p.dst]
    unfold encode
    split
    · split; rfl; exact f.dst _
    · exact f.dst _
  uses := by
    intro a
    unfold encode
    split
    · split; exact List.nil_subset _; exact f.uses _
    · exact f.uses _
  predicts := by
    intro a s args x dst
    rw [p.dst] at dst
    cases dst
    simpa [single, p.sem, write] using p.sound a s args
  same := by
    intro a s args value
    have v := value d p.dst
    simp only [p.sem, write, ↓reduceDIte] at v
    unfold encode
    split
    · rename_i x hit
      split
      · rename_i yes
        rw [hit] at v
        change p.value s = x at v
        rw [p.sem, v, execute]
        rcases yes with no | ⟨four, _⟩
        · cases x; simp_all
        · simp [four]
      · exact f.same _ _ args
    · exact f.same _ _ args

#print axioms settled
#print axioms Done.executes
#print axioms fold
end Row
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Projected

namespace Fact
variable {α β : Type}

def map (f : α → β) : Fact α → Fact β
  | .constant x => .constant (f x)
  | .unknown => .unknown
  | .over => .over

theorem mapped {v : Fact α} {x : α} (h : holds x v) (f : α → β) :
    holds (f x) (map f v) := by
  cases v with
  | unknown => contradiction
  | constant y => exact congrArg f (show x = y from h)
  | over => trivial

end Fact

variable {w : Nat → Nat} {m : Mode} {n u : Nat}

def literal (w : Nat → Nat) (m : Mode) (d : Nat) (x : Word (w d)) : Row.Pure w m d where
  inst := .imm d x
  dst := rfl
  value := fun _ => effective m.four x
  sem := fun _ => rfl
  eval := fun _ => .constant (sccpImm m.four x)
  depends := fun _ _ _ => rfl
  sound := fun _ _ _ => (sccp_imm _ _).symm

def identity (w : Nat → Nat) (m : Mode) (d x : Nat) : Row.Pure w m d where
  inst := .localOp (.ident d x)
  dst := rfl
  value := fun s => castWord (w d) (m.signed x) (s.regs x)
  sem := fun _ => rfl
  eval := fun a => Fact.map (castWord (w d) (sccpUnary (m.signed x) (m.signed d))) (a x)
  depends := fun _ _ same => congrArg _ (same x List.mem_cons_self)
  sound := by
    intro a s args
    rw [sccp_unary]
    exact Fact.mapped (args.fact x List.mem_cons_self) _

def arms (x y : Fact (Word n)) : Fact (Word n) :=
  if x = y then x
  else if x = .unknown ∨ y = .unknown then .unknown else .over

theorem arms_ok {a b : Fact (Word n)} {x y : Word n}
    (yes : Fact.holds x a) (no : Fact.holds y b) (c : Word u) :
    Fact.holds (mux c x y) (arms a b) := by
  have notBottom {z : Word n} {v : Fact (Word n)} (h : Fact.holds z v) : v ≠ .unknown := by
    rintro rfl; contradiction
  simp only [arms, notBottom yes, notBottom no, or_self, ↓reduceIte]
  split
  · subst b
    cases a with
    | unknown => contradiction
    | over => trivial
    | constant v =>
      change x = v at yes
      change y = v at no
      subst x; subst y
      exact mux_same _ _
  · trivial

def chooseValue (c : Fact (Word u)) (a b : Fact (Word n)) : Fact (Word n) :=
  match sccpTruth c with
  | some true => a
  | some false => b
  | none => arms a b

theorem pick {condition : Word u} {c : Fact (Word u)} {flag : Bool}
    (h : Fact.holds condition c) (ok : sccpTruth c = some flag) (x y : Word n) :
    mux condition x y = if flag then x else y := by
  obtain ⟨mask, eq⟩ := truth_value h ok
  simp [mux, mask, ← eq]

theorem choice_ok {condition : Word u} {c : Fact (Word u)} {a b : Fact (Word n)} {x y : Word n}
    (hc : Fact.holds condition c) (yes : Fact.holds x a) (no : Fact.holds y b) :
    Fact.holds (mux condition x y) (chooseValue c a b) := by
  simp only [chooseValue]
  cases test : sccpTruth c with
  | none => exact arms_ok yes no _
  | some v =>
    rw [pick hc test]
    cases v
    · exact no
    · exact yes

#print axioms literal
#print axioms identity
#print axioms arms_ok
#print axioms choice_ok
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Projected
variable {w : Nat → Nat} {u v n d x y : Nat} {m : Mode}
variable {a : Fact (Word u)} {z : Word u} {p : Algebraic}

def condition (f : Word u → Bool) (a : Fact (Word u)) : Bool :=
  match a with
  | .constant k => f k
  | _ => false

theorem observed {f : Word u → Bool} (h : Fact.holds z a) (c : condition f a) : f z := by
  cases a with
  | constant k => rw [show z = k from h]; exact c
  | _ => contradiction

def describe (w : Nat → Nat) (m : Mode) (d x : Nat) (a : Fact (Word (w x))) : Algebraic where
  fits := w x == w d && m.signed x == m.signed d && m.bit x == m.bit d
  clear := m.clear x
  zero := condition Logic.isZero a
  one := condition Logic.isOne a
  exact := condition (fun k => k.mask == 0) a
  ones := condition (fun k => k.payload == BitVec.allOnes _) a

/-- Each flag carries only its positive information. For instance a value
    outside the table of known clear registers can still be a constant. -/
structure Accurate (n : Nat) (z : Word u) (p : Algebraic) : Prop where
  fits : p.fits → u = n
  clear : p.clear → z.mask = 0
  zero : p.zero → z.payload = 0 ∧ z.mask = 0
  one : p.one → z.payload.toNat = 1 ∧ z.mask = 0
  exact : p.exact → z.mask = 0
  ones : p.ones → z.payload = BitVec.allOnes u

theorem accurate {k : Word (w x)} {f : Fact (Word (w x))}
    (h : Fact.holds k f) (clear : m.clear x → Plane.Clear k) :
    Accurate (w d) k (describe w m d x f) where
  fits := by simp [describe]; grind
  clear := clear
  zero := fun c => by simpa [Logic.isZero] using observed (f := Logic.isZero) h c
  one := fun c => by simpa [Logic.isOne] using observed (f := Logic.isOne) h c
  exact := fun c => by simpa using observed (f := fun k => k.mask == 0) h c
  ones := fun c => by simpa using observed (f := fun k => k.payload == BitVec.allOnes _) h c

def Accurate.logic (h : Accurate n z p) : Logic.Facts z where
  zero := p.zero
  one := p.one
  zero_ok := fun g => by simpa [Logic.isZero] using h.zero g
  one_ok := fun g => by simpa [Logic.isOne] using h.one g

theorem select_left {l r : Algebraic} {side : Bool} (h : algebraicId l r false = some side) :
    l.fits ∧ side = false := by
  simpa [algebraic_id] using h

theorem select_right {l r : Algebraic} {side : Bool} (h : algebraicId l r true = some side) :
    r.fits ∧ side = true := by
  simpa [algebraic_id] using h

#print axioms observed
#print axioms accurate
#print axioms Accurate.logic
#print axioms select_left
#print axioms select_right
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Projected Alu
variable {u v n : Nat} {x : Word u} {y : Word v} {l r : Algebraic}
variable {sg t side : Bool} {op : Numeric}

def copied (n : Nat) (sg t side : Bool) (x : Word u) (y : Word v) :=
  if side then castWord n t y else castWord n sg x

theorem neutral_value (a : Accurate n x l) (b : Accurate n y r)
    (choice : if mul then op = .arith .mul else usesZero op)
    (h : neutralId l r mul (positiveOne sg u) = some side) :
    eval op sg n x y = copied n sg t side x y := by
  rw [neutral_id] at h
  by_cases test : (if mul then l.one && r.clear && positiveOne sg u else l.zero && r.clear) = true
  · rw [if_pos test] at h
    obtain ⟨fit,rfl⟩ := select_right h
    obtain rfl := b.fits fit
    simp only [copied, ↓reduceIte, Alu.cast_same]
    cases mul <;> simp only [Bool.false_eq_true, ↓reduceIte, Bool.and_eq_true] at test choice
    · obtain ⟨zero,clear⟩ := a.zero test.1
      exact zero_lhs _ _ _ choice zero clear (b.clear test.2)
    · subst op
      obtain ⟨one,clear⟩ := a.one test.1.1
      exact one_lhs _ _ _ test.2 one clear (b.clear test.1.2)
  · rw [if_neg test] at h
    by_cases right : ((if mul then r.one else r.zero) && l.clear) = true
    · rw [if_pos right] at h
      clear test
      have test := right
      obtain ⟨fit,rfl⟩ := select_left h
      obtain rfl := a.fits fit
      simp only [copied, Bool.false_eq_true, ↓reduceIte, Alu.cast_same]
      cases mul <;> simp only [Bool.false_eq_true, ↓reduceIte, Bool.and_eq_true] at test choice
      · obtain ⟨zero,clear⟩ := b.zero test.1
        exact zero_rhs _ _ _ choice zero (a.clear test.2) clear
      · subst op
        obtain ⟨one,clear⟩ := b.one test.1
        exact one_rhs _ _ _ one (a.clear test.2) clear
    · rw [if_neg right] at h; contradiction

theorem all_ones_value (a : Accurate n x l) (b : Accurate n y r)
    (h : andId l r = some side) :
    eval .band sg n x y = copied n sg t side x y := by
  unfold andId at h
  split at h
  · rename_i test
    cases h
    simp [keep_and] at test
    obtain ⟨⟨⟨⟨clear,kl⟩,kr⟩,exact⟩,ones⟩ := test
    obtain rfl := a.fits kl
    obtain rfl := b.fits kr
    simp only [copied, ↓reduceIte, Alu.cast_same]
    exact ones_lhs _ _ _ (a.ones ones) (a.exact exact) (b.clear clear)
  · split at h
    · rename_i test
      cases h
      simp [keep_and] at test
      obtain ⟨⟨⟨⟨clear,kr⟩,kl⟩,exact⟩,ones⟩ := test
      obtain rfl := a.fits kl
      obtain rfl := b.fits kr
      simp only [copied, Bool.false_eq_true, ↓reduceIte, Alu.cast_same]
      exact ones_rhs _ _ _ (b.ones ones) (a.clear clear) (b.exact exact)
    · contradiction

theorem shift_value (a : Accurate n x l) (b : Accurate n y r)
    (shift : SV.Shift) (h : unshift l r = some side) :
    shifted shift sg n x y = copied n sg t side x y := by
  rw [unshift_id] at h
  split at h
  · rename_i zero
    obtain ⟨fit,rfl⟩ := select_left h
    obtain rfl := a.fits fit
    exact neutral_shift _ _ _ _ (b.zero zero).1 (b.zero zero).2
  · contradiction

theorem same_value (a : Accurate n x l)
    (choice : op = .band ∨ op = .bor) (h : selfId l l true = some side) :
    eval op sg n x x = copied n sg sg side x x := by
  rw [self_id] at h
  split at h
  · rename_i clear
    obtain ⟨fit,rfl⟩ := select_left h
    obtain rfl := a.fits fit
    simp only [copied, Bool.false_eq_true, ↓reduceIte, Alu.cast_same]
    exact idempotent _ _ choice (a.clear (by simpa using clear))
  · contradiction

#print axioms neutral_value
#print axioms all_ones_value
#print axioms shift_value
#print axioms same_value
end Optimizer.Sir.Execution.Sccp

/- Typed ALU instructions inhabit the pure operation part of SIR.
   Only declared operands are available to the evaluator. -/
namespace Optimizer.Sir.Execution.Alu
open Dce SSA
variable {w : Nat → Nat} {d x y : Nat} {four : Bool} {sg : Nat → Bool}

def atWidth (n : Nat) (v : Value) : Word n :=
  if fit : v.width = n then fit ▸ v.word else ⟨0,0⟩

@[simp] theorem atWidth_mk {n : Nat} (v : Word n) : atWidth n ⟨n,v⟩ = v := by
  simp [atWidth]

def unary (w : Nat → Nat) (d x : Nat) (f : Word (w x) → Word (w d)) : Instruction w :=
  .pureOp d [x] fun _ _ vs =>
    match vs with
    | [v] => f (atWidth _ v)
    | _ => ⟨0,0⟩

def binary (w : Nat → Nat) (d x y : Nat)
    (f : Word (w x) → Word (w y) → Word (w d)) : Instruction w :=
  .pureOp d [x,y] fun _ _ vs =>
    match vs with
    | [v,u] => f (atWidth _ v) (atWidth _ u)
    | _ => ⟨0,0⟩

@[simp] theorem unary_value (s : Frame w) (f : Word (w x) → Word (w d)) :
    execute four sg (unary w d x f) s = ([], write id s d (f (s.regs x)), none) := by
  simp only [unary, execute, operands, List.map_cons, List.map_nil, atWidth_mk]

@[simp] theorem binary_value (s : Frame w) (f : Word (w x) → Word (w y) → Word (w d)) :
    execute four sg (binary w d x y f) s = ([], write id s d (f (s.regs x) (s.regs y)), none) := by
  simp only [binary, execute, operands, List.map_cons, List.map_nil, atWidth_mk]

def toTwoState {n : Nat} (k : Nat) (v : Word n) : Word k :=
  ⟨(v.payload &&& ~~~v.mask).setWidth k, 0⟩

def logicNot {n : Nat} (k : Nat) (v : Word n) : Word k :=
  if v.payload &&& ~~~v.mask ≠ 0 then ⟨0,0⟩
  else if v.mask ≠ 0 then ⟨1,1⟩ else ⟨1,0⟩

theorem clear_two (four : Bool) (sg : Nat → Bool) (w : Nat → Nat) (d x : Nat) :
    Plane.feeds sg four (unary w d x (toTwoState (w d))) d (some []) := by
  intro _ s _ _
  simp [Plane.Clear, write, toTwoState]

theorem clear_not (four : Bool) (sg : Nat → Bool) (w : Nat → Nat) (d x : Nat) :
    Plane.feeds sg four (unary w d x (logicNot (w d))) d (some [x]) := by
  intro a s args hit
  have eq : (s.regs x).mask = 0 := args x List.mem_cons_self (by simpa [Plane.supported] using hit)
  simp [Plane.Clear, write, logicNot, eq]
  split <;> rfl

#print axioms unary_value
#print axioms binary_value
#print axioms clear_two
#print axioms clear_not
end Optimizer.Sir.Execution.Alu

namespace Optimizer.Sir.Execution.Sccp
open Projected Alu

namespace Fact
variable {α β γ : Type}

def both (f : α → β → γ) : Fact α → Fact β → Fact γ
  | .unknown, _ | _, .unknown => .unknown
  | .constant x, .constant y => .constant (f x y)
  | _, _ => .over

theorem combined {x : α} {y : β} {a : Fact α} {b : Fact β}
    (ha : holds x a) (hb : holds y b) (f : α → β → γ) :
    holds (f x y) (both f a b) := by
  cases a <;> cases b <;> simp_all [holds, both]

end Fact

variable {u v n : Nat} {x : Word u} {y : Word v} {l r : Algebraic}
variable {a : Fact (Word u)} {b : Fact (Word v)}

theorem fact_zero (h : Fact.holds x a) (c : sccpTruth a = some false) :
    x.payload = 0 ∧ x.mask = 0 := by
  have e := truth_value h c
  simpa [and_comm] using e

theorem fact_one (h : Fact.holds x a) (c : sccpTruth a = some true) :
    x.payload ≠ 0 ∧ x.mask = 0 := by
  have e := truth_value h c
  simpa [and_comm] using e

theorem zeroProduct_value (sg : Bool) (ha : Fact.holds x a) (hb : Fact.holds y b)
    (hl : Accurate n x l) (hr : Accurate n y r)
    (h : zeroProduct l r (sccpTruth a == some false) (sccpTruth b == some false)) :
    eval (.arith .mul) sg n x y = ⟨0,0⟩ := by
  simp only [zero_product, Bool.or_eq_true, Bool.and_eq_true, beq_iff_eq] at h
  rcases h with ⟨zx,cy⟩ | ⟨zy,cx⟩
  · obtain ⟨zero,clear⟩ := fact_zero ha zx
    exact mul_lhs _ _ _ zero clear (cy.elim hr.clear hr.exact)
  · obtain ⟨zero,clear⟩ := fact_zero hb zy
    exact mul_rhs _ _ _ zero (cx.elim hl.clear hl.exact) clear

theorem zeroAnd_value (sg : Bool) (ha : Fact.holds x a) (hb : Fact.holds y b)
    (h : controls false (sccpTruth a) (sccpTruth b)) :
    eval .band sg n x y = ⟨0,0⟩ := by
  simp only [controls_iff, Bool.or_eq_true, beq_iff_eq] at h
  rcases h with zx | zy
  · exact and_lhs _ _ _ (fact_zero ha zx).1 (fact_zero ha zx).2
  · exact and_rhs _ _ _ (fact_zero hb zy).1 (fact_zero hb zy).2

theorem control_value (isOr : Bool) (ha : Fact.holds x a) (hb : Fact.holds y b)
    (h : controls isOr (sccpTruth a) (sccpTruth b)) :
    Logic.eval isOr x y = ⟨BitVec.ofBool isOr,0⟩ := by
  rw [Logic.interp]
  simp only [controls_iff, Bool.or_eq_true, beq_iff_eq] at h
  cases isOr
  · rcases h with h | h
    · simp [SV.logical, fact_zero ha h]
    · simp [SV.logical, fact_zero hb h]
  · rcases h with h | h
    · simp [SV.logical, (fact_one ha h).2]
      intro z
      exact False.elim ((fact_one ha h).1 z)
    · simp [SV.logical, (fact_one hb h).2]
      intro _ z
      exact False.elim ((fact_one hb h).1 z)

def equality (op : SV.Equality) (neg : Bool) (x : Word u) (y : Word v) : Word 1 :=
  let n := max u v
  ((SV.eqWord op (trim n x) (trim n y)).negative neg).word

theorem equality_conforms (op : SV.Equality) (neg : Bool) (x y : Word u) :
    SV.decode (equality op neg x y) =
      fun _ => SV.comparison op neg (SV.decode x) (SV.decode y) := by
  unfold equality
  rw [Nat.max_self]
  simp only [Alu.same]
  exact SV.comparison_word ..

theorem self_value (neg : Bool) (hx : x.mask = 0) :
    equality .logical neg x x = selfCmp neg := by
  unfold equality
  rw [Nat.max_self]
  simp only [Alu.same, self_cmp]
  simp [SV.eqWord, SV.mismatches, SV.ambiguous, hx]
  cases neg <;> rfl

#print axioms Fact.combined
#print axioms fact_zero
#print axioms fact_one
#print axioms zeroProduct_value
#print axioms zeroAnd_value
#print axioms control_value
#print axioms equality_conforms
#print axioms self_value
end Optimizer.Sir.Execution.Sccp

namespace Optimizer.Sir.Execution.Sccp
open Dce SSA Projected Alu
variable {w : Nat → Nat} {m : Mode} {d x y : Nat}

inductive Replacement where
  | keep
  | zero
  | ident (right : Bool)
  | reduce (right : Bool)
  deriving DecidableEq

def Replacement.use (f : Bool → Replacement) (side : Option Bool) :=
  (side.map f).getD .keep

abbrev Function2 (w : Nat → Nat) (d x y : Nat) :=
  Word (w x) → Word (w y) → Word (w d)

abbrev Facts2 (w : Nat → Nat) (d x y : Nat) :=
  Fact (Word (w x)) → Fact (Word (w y)) → Fact (Word (w d))

def Replacement.code (w : Nat → Nat) (d x y : Nat) (f : Function2 w d x y) :
    Replacement → Instruction w
  | .keep => binary w d x y f
  | .zero => .imm d ⟨0,0⟩
  | .ident right => .localOp (.ident d (if right then y else x))
  | .reduce right => unary w d (if right then y else x) (trim _ ∘ Logic.reduction)

def Replacement.value (m : Mode) (d x y : Nat) (f : Function2 w d x y)
    (s : Frame w) : Replacement → Word (w d)
  | .keep => f (s.regs x) (s.regs y)
  | .zero => ⟨0,0⟩
  | .ident right => copied (w d) (m.signed x) (m.signed y) right (s.regs x) (s.regs y)
  | .reduce right =>
    trim _ (if right then Logic.reduction (s.regs y) else Logic.reduction (s.regs x))

theorem Replacement.exec (m : Mode) (f : Function2 w d x y) (s : Frame w) (r : Replacement) :
    execute m.four m.signed (r.code w d x y f) s =
    ([], write id s d (r.value m d x y f s), none) := by
  cases r with
  | keep => exact binary_value ..
  | zero => simp [code, execute, value]
  | ident b => cases b <;> rfl
  | reduce b => cases b <;> simp [code, value]

structure Rule (w : Nat → Nat) (m : Mode) (d x y : Nat) where
  apply : Function2 w d x y
  infer : Facts2 w d x y
  simplify : Fact (Word (w x)) → Fact (Word (w y)) → Replacement
  correct : ∀ s : Frame w, ∀ a b, Fact.holds (s.regs x) a → Fact.holds (s.regs y) b →
    Accurate (w d) (s.regs x) (describe w m d x a) →
    Accurate (w d) (s.regs y) (describe w m d y b) →
    Fact.holds (apply (s.regs x) (s.regs y)) (infer a b) ∧
    (simplify a b).value m d x y apply s = apply (s.regs x) (s.regs y)

namespace Rule
variable (p : Rule w m d x y)

theorem sound (s : Frame w) (a : Table w) (h : Inputs m (binary w d x y p.apply) a s) :
    Fact.holds (p.apply (s.regs x) (s.regs y)) (p.infer (a x) (a y)) ∧
    (p.simplify (a x) (a y)).value m d x y p.apply s = p.apply (s.regs x) (s.regs y) := by
  have lx : x ∈ required (binary w d x y p.apply) := List.mem_cons_self
  have ry : y ∈ required (binary w d x y p.apply) := List.mem_cons_of_mem _ List.mem_cons_self
  exact p.correct s _ _ (h.fact x lx) (h.fact y ry)
    (accurate (h.fact x lx) (h.clear x lx)) (accurate (h.fact y ry) (h.clear y ry))

def pureOp : Row.Pure w m d where
  inst := binary w d x y p.apply
  dst := rfl
  value := fun s => p.apply (s.regs x) (s.regs y)
  sem := fun s => binary_value s _
  eval := fun a => p.infer (a x) (a y)
  depends := by
    intro a b h
    change Same [x,y] a b at h
    rw [h x (by simp), h y (by simp)]
  sound := fun a s h => (p.sound s a h).1

def fallback : Row.Fallback p.pureOp where
  inst := fun a => (p.simplify (a x) (a y)).code w d x y p.apply
  dst := by
    intro a
    cases p.simplify (a x) (a y) <;> rfl
  uses := by
    intro a
    cases p.simplify (a x) (a y) with
    | keep => exact List.Subset.refl _
    | zero => exact List.nil_subset _
    | ident right | reduce right =>
      change [if right then y else x] ⊆ [x,y]
      split <;> simp
  same := by
    intro a s h
    rw [Replacement.exec, (p.sound s a h).2, p.pureOp.sem]
    rfl

def row : Row w m := .fold p.pureOp p.fallback

end Rule

#print axioms Replacement.exec
#print axioms Rule.sound
#print axioms Rule.row
end Optimizer.Sir.Execution.Sccp
