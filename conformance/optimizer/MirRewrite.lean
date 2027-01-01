import MirCopy
import MirOptimization
import Projected

namespace Optimizer.Mir.Arithmetic
open MirDce

theorem encoded_sound {v : Word} {imm : BitVec 32} (h : Projected.signed32 v = some imm) :
    imm.signExtend 64 = v := by
  rw [Projected.signed32_eq, encoded] at h
  split at h
  · cases h; assumption
  · contradiction

theorem low_bits {x m : Word} (mask : lowMask m) (le : x ≤ m) : x &&& m = x := by
  rcases Bool.or_eq_true_iff.mp (Bool.and_eq_true_iff.mp mask).2 with full | pow
  · rw [beq_iff_eq.mp full]
    exact BitVec.and_allOnes
  · have exactPow := of_decide_eq_true pow
    have id : m.toNat = 2 ^ (m.toNat + 1).log2 - 1 := by rw [← exactPow]; omega
    rw [BitVec.le_def] at le
    apply BitVec.eq_of_toNat_eq
    rw [BitVec.toNat_and, id]
    exact Nat.and_two_pow_sub_one_of_lt_two_pow (by omega)

theorem mask_ok (small : Bool) {x m bound : Word}
    (used : Projected.removeMask small bound m) (fits : x ≤ bound) : x &&& m = x := by
  rw [Projected.remove_mask, Projected.low_eq] at used
  obtain ⟨low, le⟩ := Bool.and_eq_true_iff.mp used
  exact low_bits low (BitVec.le_trans fits (of_decide_eq_true le))

theorem shift_count {v : Word} (pow : power v.toNat) (nz : v ≠ 0) :
    BitVec.twoPow 64 (v.ctz.setWidth 8).toNat = v := by
  let n := v.toNat.log2
  have eq : v.toNat = 2^n := of_decide_eq_true pow
  have lt : n < 64 := (Nat.log2_lt (fun h : v.toNat = 0 => nz (BitVec.eq_of_toNat_eq h))).mpr v.isLt
  have word : v = BitVec.twoPow 64 n := BitVec.eq_of_toNat_eq (eq.trans
    (BitVec.toNat_twoPow_of_lt lt).symm)
  have hit := BitVec.getLsbD_true_ctz_of_ne_zero nz
  have bit : (BitVec.twoPow 64 n).getLsbD v.ctz.toNat := by
    exact (congrArg (fun a : Word => a.getLsbD v.ctz.toNat) word).symm.trans hit
  rw [BitVec.getLsbD_twoPow, Bool.and_eq_true, decide_eq_true_eq, decide_eq_true_eq] at bit
  have sm : (v.ctz.setWidth 8).toNat = n := by
    simp only [BitVec.toNat_setWidth, ← bit.2]
    exact Nat.mod_eq_of_lt (by omega)
  rw [sm]
  exact word.symm

theorem strength_ok {x : Reg} {v : Word} {e : Expr}
    (h : Projected.multiply x v = some e) (r : File) :
    e.inputs ⊆ [x] ∧ Expr.value r e = r x * v := by
  rw [Projected.multiply_eq, strength] at h
  split at h
  · rename_i zero
    cases h; simp [Expr.inputs, Expr.value, zero]
  · rename_i nz
    split at h
    · rename_i one
      cases h; simp [Expr.inputs, Expr.value, Mir.eval, one]
    · split at h
      · rename_i power
        cases h
        refine ⟨List.Subset.refl _, ?_⟩
        simp only [Expr.value, Mir.eval, Mir.count, BitVec.shiftLeft_eq_mul_twoPow,
          shift_count power nz]
      · contradiction

theorem imm8 {v : Word} (small : v.toNat < 64) : (v.setWidth 8).toNat = v.toNat := by
  rw [BitVec.toNat_setWidth, Nat.mod_eq_of_lt (by omega)]

theorem narrow_and (x y : Word) :
    binary (.narrow .and) x y = Mir.eval .arm64 x (.andImm32 (y.setWidth 32)) := by
  change (x.setWidth 32 &&& y.setWidth 32).setWidth 64 = x &&& (y.setWidth 32).setWidth 64
  ext i hi
  simp only [BitVec.getElem_setWidth, BitVec.getLsbD_and, BitVec.getLsbD_setWidth,
    BitVec.getElem_and, BitVec.getLsbD_eq_getElem hi]
  grind

#print axioms encoded_sound
#print axioms low_bits
#print axioms mask_ok
#print axioms shift_count
#print axioms strength_ok
#print axioms imm8
#print axioms narrow_and
end Optimizer.Mir.Arithmetic

/- Keep the typed MIR consumers available to subsequent copy, branch,
   compare/select, identity and dead-code passes. -/
namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow

variable {E : Type}

def emit (d : Reg) : Expr → Branch.Inst E
  | .literal v => .other (.defn d false [] (fun _ _ => v))
  | .mulImm small x k => .other (.defn d false [x] fun _ args =>
    multiplyImmediate small (args.headD 0) k)
  | .bsrOr x z => .other (.defn d false [x] fun _ args => reverseScan (args.headD 0) z)
  | .query op x => .other (.defn d false [x] fun _ args => query op (args.headD 0))
  | .unary inv x => .other (.defn d false [x] fun _ args =>
    if inv then ~~~(args.headD 0) else -(args.headD 0))
  | .immediate t x rhs => .assign t d x rhs
  | .binary op x y => .other (.defn d false [x,y] fun _ args =>
    binary op (args.headD 0) (args[1]?.getD 0))
  | .cmp k x y => .producer d (.compare x y (test k))
  | .cmpImm k x imm => .producer d (.immediate x (fun a => test k a (imm.signExtend 64)))
  | .select x y n => .select d (.plain x) y n
  | .cmpSelect k x z y n => .select d (.cmp x z (test k)) y n
  | .cmpImmSelect k x imm y n => .select d (.imm x (fun a => test k a (imm.signExtend 64))) y n

def code (d : Reg) (e : Expr) : Op E := Branch.lower (emit d e)

theorem shape (d : Reg) (e : Expr) :
    ∃ f, code (E := E) d e = .defn d false e.inputs f := by cases e <;> exact ⟨_, rfl⟩

theorem evaluates (d : Reg) (expr : Expr) (e : E) (snap r : File) :
    MirDce.step snap (code d expr) (e,r) = (e, MirDce.write r (some d) (expr.value r)) := by
  cases expr <;> rfl

/-- The load form reads a zero-extended scalar from the current environment.
    A load using explicit address registers can also stay in the opaque case. -/
inductive Inst (E : Type) where
  | calc (dst : Reg) (expr : Expr)
  | load (dst : Reg) (size : Nat) (read : E → BitVec size)
  | other (i : Branch.Inst E)

def Inst.lower : Inst E → Branch.Inst E
  | .calc d expr => emit d expr
  | .load d _ read => .producer d (.load (fun e => (read e).setWidth 64))
  | .other i => i

abbrev Inst.op (i : Inst E) := Branch.lower i.lower

abbrev Program (E : Type) := List (List (Inst E))

def lower (p : Program E) := p.map (List.map Inst.lower)
def source (p : Program E) := Branch.source (lower p)

theorem source_eq (p : Program E) : source p = p.map (List.map Inst.op) := by
  simp [source, Branch.source, lower, List.map_map, Function.comp_def]

def body (p : Program E) (b : Nat) := p[b]?.getD []

theorem block_eq (p : Program E) (b : Nat) :
    block (source p) b = (body p b).map Inst.op := by
  rw [source_eq, block, List.getElem?_map, body]
  cases p[b]? <;> rfl

theorem global {p : Program E} {b : Nat} : body p b ⊆ p.flatten := by
  by_cases h : b < p.length
  · intro i m
    rw [body, List.getElem?_eq_getElem h] at m
    exact List.mem_flatten.mpr ⟨_, List.getElem_mem h, m⟩
  · simp [body, List.getElem?_eq_none (by omega : p.length ≤ b)]

theorem definitions_eq (p : Program E) :
    definitions (source p) = p.flatten.filterMap (destination ∘ Inst.op) := by
  rw [definitions, source_eq, ← List.map_flatten, writes, List.filterMap_map]

@[simp] theorem calc_dst (d : Reg) (expr : Expr) :
    destination (Inst.op (E := E) (.calc d expr)) = some d := by
  cases expr <;> rfl

@[simp] theorem calc_args (d : Reg) (expr : Expr) :
    ordinary (Inst.op (E := E) (.calc d expr)) = expr.inputs := by
  cases expr <;> rfl

#print axioms shape
#print axioms evaluates
#print axioms block_eq
#print axioms definitions_eq
end Optimizer.Mir.Arithmetic

/- Structural control-flow condition. A terminator must follow a declared
   edge for all of its possible arguments. Each intervening effect may see
   an arbitrary register file. This remains true when scalar values change. -/
namespace Optimizer.Mir.Flow
open MirDce

variable {E : Type} {g : Graph} {c : Control E} {p : MirDce.Program E}

def Paths : List (Op E) → E → (E → Prop) → Prop
  | [], e, done => done e
  | .defn .. :: xs, e, done => Paths xs e done
  | .effect _ args act :: xs, e, done =>
    ∀ r : File, Paths xs (act e (args.map r)).1 done

theorem Paths.executes {xs : List (Op E)} {e : E} {done : E → Prop}
    (paths : Paths xs e done) (snap r : File) : done (exec snap xs (e,r)).1 := by
  induction xs generalizing e r with
  | nil => exact paths
  | cons i xs ih =>
    cases i with
    | defn => exact ih paths _
    | effect => exact ih (paths r) _

structure Routes (g : Graph) (p : MirDce.Program E) (c : Control E) : Prop where
  select : ∀ e, c.legal g e → Phis (c.snapshot g p e) e (block p (c.pc e))
  jump : ∀ e, c.legal g e → c.pc e < p.length →
    Paths (block p (c.pc e)) e (fun z =>
      c.pc z < p.length → c.previous z = some (c.pc e) ∧ g.edge (c.pc e) (c.pc z))

theorem Routes.realizes (h : Routes g p c) : Realizes g p c :=
  ⟨h.select, fun e ok lt r => (h.jump e ok lt).executes r r⟩

#print axioms Paths.executes
#print axioms Routes.realizes
end Optimizer.Mir.Flow

/- Arithmetic rewrites can change pure definitions and the operands of
   effects. Keep the SSA definition table, the selected phi inputs and
   all permitted control transfers across such changes. -/
namespace Optimizer.Mir.Flow
open MirDce Uses

variable {E : Type} {s : Scope} {p q : MirDce.Program E} {g : Graph}
  {c : Control E} {e : E} {b : Nat} {xs ys : List (Op E)}

inductive Edit : Op E → Op E → Prop where
  | same (i : Op E) : Edit i i
  | pure (d xs ys f g) : Edit (.defn d false xs f) (.defn d false ys g)
  | effect (d xs act f) : Edit (.effect d xs act) (.effect d (xs.map f) act)

theorem Edit.dst {x y : Op E} (h : Edit x y) : destination y = destination x := by
  cases h <;> rfl

inductive Edits : List (Op E) → List (Op E) → Prop where
  | nil : Edits [] []
  | cons {x y xs ys} (head : Edit x y) (tail : Edits xs ys) : Edits (x :: xs) (y :: ys)
  | erase {args : List Reg} {act : E → List Word → E × Word} {xs ys}
      (silent : ∀ e : E, ∃ r : File, (act e (args.map r)).1 = e) (tail : Edits xs ys) :
      Edits (.effect none args act :: xs) ys

theorem Edits.writes_eq (h : Edits xs ys) : writes ys = writes xs := by
  induction h with
  | nil => rfl
  | cons step _ ih => unfold writes at *; rw [List.filterMap_cons, List.filterMap_cons, step.dst, ih]
  | erase _ _ ih => exact ih

theorem Edits.phis (h : Edits xs ys) (ok : Phis s e xs) : Phis s e ys := by
  induction h generalizing e with
  | nil => exact ok
  | cons step _ ih =>
    cases step with
    | same => exact ⟨ok.1, fun snap r => ih (ok.2 snap r)⟩
    | pure => exact ⟨trivial, fun snap r => ih (ok.2 snap r)⟩
    | effect d args act f =>
      refine ⟨trivial, fun snap r => ih ?_⟩
      simp only [MirDce.step, exec, List.map_map]
      exact ok.2 snap (r ∘ f)
  | erase silent _ ih =>
    obtain ⟨r, same⟩ := silent e
    have rest := ok.2 r r
    simp only [MirDce.step, exec, same] at rest
    exact ih rest

theorem Edits.paths {done : E → Prop} (h : Edits xs ys) (ok : Paths xs e done) :
    Paths ys e done := by
  induction h generalizing e with
  | nil => exact ok
  | @cons i _ _ _ step _ ih =>
    cases step with
    | same =>
      cases i with
      | defn => exact ih ok
      | effect => exact fun r => ih (ok r)
    | pure => exact ih ok
    | effect d args act f =>
      intro r; rw [List.map_map]; exact ih (ok (r ∘ f))
  | erase silent _ ih =>
    obtain ⟨r, same⟩ := silent e
    have rest := ok r
    rw [same] at rest
    exact ih rest

theorem Edits.effect {d args act} (h : Edits xs ys) (m : Op.effect d args act ∈ ys) :
    ∃ inputs, Op.effect d inputs act ∈ xs := by
  induction h with
  | nil => contradiction
  | cons step _ ih =>
    rcases List.mem_cons.mp m with eq | later
    · subst_vars
      cases step with
      | same => exact ⟨_, List.mem_cons_self⟩
      | effect => exact ⟨_, List.mem_cons_self⟩
    · obtain ⟨_, hit⟩ := ih later
      exact ⟨_, List.mem_cons_of_mem _ hit⟩
  | erase _ _ ih =>
    obtain ⟨_, prev⟩ := ih m
    exact ⟨_, List.mem_cons_of_mem _ prev⟩

structure SameWrites (p q : MirDce.Program E) : Prop where
  size : q.length = p.length
  written : ∀ b, writes (block q b) = writes (block p b)

namespace SameWrites

theorem definitions_eq (h : SameWrites p q) : definitions q = definitions p := by
  have same : q.map writes = p.map writes := by
    apply List.ext_getElem (by simp [h.size])
    intro i hq hp
    have eq := h.written i
    simpa only [List.getElem_map, block, List.getElem?_eq_getElem
      (show i < p.length by simpa only [List.length_map] using hp),
      List.getElem?_eq_getElem (show i < q.length by simpa only [List.length_map] using hq),
      Option.getD_some] using eq
  simpa only [definitions, writes, List.filterMap_flatten] using congrArg List.flatten same

theorem exit_eq (h : SameWrites p q) (s : Scope) (b : Nat) :
    after s (block q b) = after s (block p b) := by
  funext x; simp only [after, h.written b]

theorem visit_eq (h : SameWrites p q) : Visit g q b s ↔ Visit g p b s := by
  constructor
  · intro v
    induction v with
    | first => exact .first
    | step _ edge ih => rw [h.exit_eq]; exact .step ih edge
  · intro v
    induction v with
    | first => exact .first
    | step _ edge ih => rw [← h.exit_eq]; exact .step ih edge

theorem incoming_eq (h : SameWrites p q) (g : Graph) (b : Nat) :
    incoming g q b = incoming g p b := by
  funext r; simp only [incoming, h.visit_eq]

theorem snapshot_eq (h : SameWrites p q) (g : Graph) (c : Control E) (e : E) :
    c.snapshot g q e = c.snapshot g p e := by
  unfold Control.snapshot outgoing
  cases c.previous e <;> simp only [h.incoming_eq, h.exit_eq]

theorem ssa (h : SameWrites p q) (pre : SSA g p)
    (ok : ∀ b, Defined (incoming g p b) (block q b)) : SSA g q := by
  constructor
  · rw [h.definitions_eq]; exact pre.inputs
  · rw [h.definitions_eq]; exact pre.unique
  · intro b lt
    obtain ⟨s, hs⟩ := pre.reachable b (h.size ▸ lt)
    exact ⟨_, h.visit_eq.mpr hs⟩
  · intro b; rw [h.incoming_eq]; exact ok b

#print axioms definitions_eq
#print axioms visit_eq
#print axioms snapshot_eq
#print axioms ssa
end SameWrites

structure BlockEdits (p q : MirDce.Program E) : Prop where
  size : q.length = p.length
  edits : ∀ b, Edits (block p b) (block q b)

namespace BlockEdits

theorem same (h : BlockEdits p q) : SameWrites p q :=
  ⟨h.size,fun i => (h.edits i).writes_eq⟩

theorem definitions_eq (h : BlockEdits p q) : definitions q = definitions p := h.same.definitions_eq

theorem ssa (h : BlockEdits p q) (pre : SSA g p)
    (ok : ∀ b, Defined (incoming g p b) (block q b)) : SSA g q :=
  h.same.ssa pre ok

theorem routes (h : BlockEdits p q) (pre : Routes g p c) : Routes g q c := by
  constructor
  · intro e ok
    rw [h.same.snapshot_eq]
    exact (h.edits _).phis (pre.select e ok)
  · intro e ok lt
    rw [h.size] at lt ⊢
    exact (h.edits _).paths (pre.jump e ok lt)

theorem effects (h : BlockEdits p q) (pre : TargetPass.ScalarEffects p) :
    TargetPass.ScalarEffects q := by
  intro d args act mem
  obtain ⟨ys, my, hit⟩ := List.mem_flatten.mp mem
  obtain ⟨b, hb, rfl⟩ := List.getElem_of_mem my
  rw [← show block q b = q[b] by rw [block, List.getElem?_eq_getElem hb]; rfl] at hit
  obtain ⟨inputs, past⟩ := (h.edits b).effect hit
  exact pre _ _ _ (List.mem_flatten.mpr ⟨_, block_mem (h.size ▸ hb), past⟩)

#print axioms routes
#print axioms effects
end BlockEdits
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow
variable {E : Type} {g : Graph} {c : Control E} {p : Program E} {s : Scope}
  {xs : List (Inst E)} {b : Nat} {d : Reg}

abbrev Rule := Expr → Expr

def Shrinks (f : Rule) := ∀ expr, (f expr).inputs ⊆ expr.inputs

def applyRule (f : Rule) : Inst E → Inst E
  | .calc d expr => .calc d (f expr)
  | i => i

def change (f : Rule) (p : Program E) := p.map (List.map (applyRule f))

def edit (f : Rule) (xs : List (Inst E)) := xs.map (Inst.op ∘ applyRule f)

variable {f : Rule}

theorem block_edit (f : Rule) (p : Program E) (b : Nat) :
    block (source (change f p)) b = edit f (body p b) := by
  rw [block_eq, body, change, List.getElem?_map, body, edit]
  cases p[b]? <;> simp [List.map_map]

theorem changed_dst (f : Rule) (i : Inst E) :
    destination (applyRule f i).op = destination i.op := by
  cases i <;> simp [applyRule]

theorem defined (sub : Shrinks f) (h : Defined s (xs.map Inst.op)) : Defined s (edit f xs) := by
  induction xs generalizing s with
  | nil => trivial
  | cons i xs ih =>
    have input : ordinary (applyRule f i).op ⊆ ordinary i.op := by
      cases i with
      | «calc» d e => simp only [applyRule, calc_args]; exact sub e
      | _ => exact List.Subset.refl _
    have eq : add s (applyRule f i).op = add s i.op := by funext r; simp only [add, changed_dst]
    exact ⟨fun _ m => h.1 _ (input m), ih (eq.symm ▸ h.2)⟩

@[simp] theorem length (p : Program E) : (source p).length = p.length := by simp [source_eq]

theorem edits (f : Rule) (p : Program E) :
    BlockEdits (source p) (source (change f p)) := by
  refine ⟨by simp [change], fun b => ?_⟩
  rw [block_edit, block_eq]
  induction body p b with
  | nil => exact .nil
  | cons i xs ih =>
    refine .cons ?_ ih
    cases i with
    | «calc» d e =>
      change Edit (code d e) (code d (f e))
      obtain ⟨_, before⟩ := shape (E := E) d e
      obtain ⟨_, after⟩ := shape (E := E) d (f e)
      rw [before, after]; exact .pure ..
    | _ => exact .same _

theorem ssa (sub : Shrinks f) (h : SSA g (source p)) : SSA g (source (change f p)) := by
  apply (edits _ _).ssa h
  intro b
  rw [block_edit]
  apply defined sub
  rw [← block_eq]
  exact h.uses b

#print axioms edits
#print axioms ssa
end Optimizer.Mir.Arithmetic

/- A pure expression can be evaluated again where its destination is
   live. The operands dominate that point and have not been redefined,
   including when execution has followed back edges. -/
namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow
variable {E : Type} {g : Graph} {p : Program E} {i j : Inst E} {d : Reg}

theorem unique_op {xs : List (Inst E)}
    (unique : (xs.filterMap (destination ∘ Inst.op)).Nodup)
    (hi : i ∈ xs) (hj : j ∈ xs) (di : destination i.op = some d)
    (dj : destination j.op = some d) : i = j := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    have first {j : Inst E} (dx : destination x.op = some d)
        (mem : j ∈ xs) (eq : destination j.op = some d) : False := by
      simp only [List.filterMap_cons, Function.comp_apply, dx] at unique
      exact (List.nodup_cons.mp unique).1 (List.mem_filterMap.mpr ⟨_, mem, eq⟩)
    rcases List.mem_cons.mp hi with rfl | mi <;> rcases List.mem_cons.mp hj with rfl | mj
    · rfl
    · exact False.elim (first di mj dj)
    · exact False.elim (first dj mi di)
    · exact ih (unique.sublist ((List.Sublist.cons _ (.refl xs)).filterMap _)) mi mj

def Ready (p : Program E) (s : Scope) :=
  ∀ d, s d → ∀ e, Inst.calc d e ∈ p.flatten → ∀ x ∈ e.inputs, s x

def Actual (p : Program E) (s : Scope) (r : File) :=
  ∀ d, s d → ∀ e, Inst.calc d e ∈ p.flatten → r d = e.value r

variable {s : Scope} {r : File} {x : Expr} {b : Nat}

theorem defined_in (m : Inst.calc d x ∈ p.flatten) : d ∈ definitions (source p) := by
  rw [definitions_eq]
  exact List.mem_filterMap.mpr ⟨_, m, calc_dst ..⟩

theorem origin (h : SSA g (source p)) (m : Inst.calc d x ∈ p.flatten)
    (hi : i ∈ p.flatten) (dest : destination i.op = some d) : i = Inst.calc d x := by
  have u := h.unique
  rw [definitions_eq] at u
  exact unique_op u hi m dest (calc_dst ..)

theorem ready (h : SSA g (source p)) (b : Nat) : Ready p (incoming g (source p) b) := by
  intro d live e m x arg
  let table : Aliases.Table := fun v => if v = d then some x else none
  have tracks : Tracks (source p) table := by
    constructor
    · intro v notNone
      by_cases eq : v = d
      · exact eq.symm ▸ defined_in m
      · exact False.elim (notNone (if_neg eq))
    · intro op mem k y dest edge
      simp only [table, Option.ite_none_right_eq_some, Option.some.injEq] at edge
      obtain ⟨rfl, rfl⟩ := edge
      rw [source_eq, ← List.map_flatten] at mem
      obtain ⟨z, use, rfl⟩ := List.mem_map.mp mem
      rw [origin h m use dest, calc_args]
      exact arg
  exact (tracks.incoming h b).closed _ live x (if_pos rfl)

theorem Ready.extend (old : Ready p s) (h : SSA g (source p)) (m : i ∈ p.flatten)
    (args : ∀ d ∈ ordinary i.op, s d) : Ready p (add s i.op) := by
  rintro d (prev | eq) e mem x arg
  · exact .inl (old _ prev _ mem x arg)
  · rw [origin h mem m eq, calc_args] at args
    exact .inl (args x arg)

theorem Actual.extend (old : Actual p s r) (deps : Ready p s) (h : SSA g (source p))
    (m : i ∈ p.flatten) (args : ∀ d ∈ ordinary i.op, s d)
    (fresh : ∀ d, destination i.op = some d → ¬s d) (e : E) (snap : File) :
    Actual p (add s i.op) (MirDce.step snap i.op (e,r)).2 := by
  have stable (k : Reg) (live : s k) : (MirDce.step snap i.op (e,r)).2 k = r k :=
    unchanged (fun eq => fresh _ eq live)
  intro d member x hi
  have operands : ∀ k ∈ x.inputs, s k := by
    rcases member with prev | eq
    · exact deps d prev x hi
    · rw [origin h hi m eq, calc_args] at args; exact args
  rw [Expr.same (e := x) (r := (MirDce.step snap i.op (e,r)).2)
    (s := r) (fun k arg => stable _ (operands _ arg))]
  rcases member with prev | eq
  · exact (stable _ prev).trans (old d prev x hi)
  · rw [origin h hi m eq]
    change (MirDce.step snap (code d x) (e,r)).2 d = x.value r
    rw [evaluates]
    exact if_pos rfl

#print axioms unique_op
#print axioms origin
#print axioms ready
#print axioms Ready.extend
#print axioms Actual.extend
end Optimizer.Mir.Arithmetic
