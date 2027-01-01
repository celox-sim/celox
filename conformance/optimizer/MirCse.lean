import MirArithmeticSSA
import MirRewrite

/- The Rust hash table distinguishes opcodes even for immediate zero and
   unary expressions. Recovering the typed immediate from the u64 field
   loses no information. Only ten binary operations sort their arguments. -/
namespace Optimizer.Mir.Arithmetic.Cse
open MirDce Projected

theorem immediate_roundtrip (n : Nat) (h : n ≤ 64) (x : BitVec n) :
    (x.setWidth 64).setWidth n = x ∧ (x.signExtend 64).setWidth n = x := by
  constructor
  · rw [BitVec.setWidth_setWidth_of_le _ h, BitVec.setWidth_eq]
  · ext i hi
    simp [BitVec.getElem_setWidth, BitVec.getLsbD_signExtend, hi, BitVec.getLsbD_eq_getElem]
    omega

theorem swap (op : Binary) (comm : commutes op) (x y : Word) :
    binary op x y = binary op y x := by
  cases op with
  | wide op | narrow op =>
    cases op <;> first | contradiction | simp only [binary, operate,
      BitVec.add_comm, BitVec.mul_comm, BitVec.and_comm, BitVec.or_comm, BitVec.xor_comm]
  | _ => contradiction

theorem key {e k : Expr} (hit : cseKey e = some k) :
    k.inputs ⊆ e.inputs ∧ ∀ r, k.value r = e.value r := by
  cases e with
  | binary op x y =>
    simp only [cseKey, Option.some.injEq] at hit
    subst k
    rw [cse_key]
    split
    · rename_i comm
      split
      · exact ⟨List.Subset.refl _, fun _ => rfl⟩
      · exact ⟨by simp [Expr.inputs], fun r => swap op comm (r y) (r x)⟩
    · exact ⟨List.Subset.refl _, fun _ => rfl⟩
  | immediate t x rhs =>
    cases t <;> cases rhs <;> simp only [cseKey, reduceCtorEq, Option.some.injEq] at hit <;>
      first | contradiction | subst k; exact ⟨List.Subset.refl _, fun _ => rfl⟩
  | _ => cases hit <;> exact ⟨List.Subset.refl _, fun _ => rfl⟩

def substUses (f : Reg → Reg) : Expr → Expr
  | .literal v => .literal v
  | .mulImm small x k => .mulImm small (f x) k
  | .bsrOr x z => .bsrOr (f x) z
  | .query op x => .query op (f x)
  | .unary inv x => .unary inv (f x)
  | .immediate t x rhs => .immediate t (f x) rhs
  | .binary op x y => .binary op (f x) (f y)
  | .cmp kind x y => .cmp kind (f x) (f y)
  | .cmpImm kind x k => .cmpImm kind (f x) k
  | .select x y n => .select (f x) (f y) (f n)
  | .cmpSelect kind x z y n => .cmpSelect kind (f x) (f z) (f y) (f n)
  | .cmpImmSelect kind x k y n => .cmpImmSelect kind (f x) k (f y) (f n)

theorem subst_args (f : Reg → Reg) (expr : Expr) :
    (substUses f expr).inputs = expr.inputs.map f := by cases expr <;> rfl

theorem subst_value (f : Reg → Reg) (expr : Expr) (r : File) :
    (substUses f expr).value r = expr.value (r ∘ f) := by cases expr <;> rfl

#print axioms immediate_roundtrip
#print axioms swap
#print axioms key
#print axioms subst_args
#print axioms subst_value
end Optimizer.Mir.Arithmetic.Cse

/- Available expressions and local aliases have different lifetimes.
   A miss (including a stale entry) sets the next reuse window. A hit
   preserves the old window and binds a fresh destination to its root. -/
namespace Optimizer.Mir.Arithmetic.Cse
open MirDce Flow Aliases

structure Cache where
  index : Nat
  available : Expr → Option (Reg × Nat)
  aliases : Table

namespace Cache

def empty : Cache := ⟨0, fun _ => none, fun _ => none⟩
def next (c : Cache) : Cache := { c with index := c.index + 1 }
def record (c : Cache) (k : Expr) (d : Reg) : Cache :=
  { c.next with available := fun e => if e = k then some (d, c.index) else c.available e }
def bind (c : Cache) (d x : Reg) : Cache :=
  { c.next with aliases := fun v => if v = d then some x else c.aliases v }

def root (c : Cache) (x : Reg) : Reg := (c.aliases x).getD x

structure Valid (c : Cache) (s : Scope) (r : File) : Prop where
  links : ∀ d x, c.aliases d = some x → s d ∧ s x ∧ c.aliases x = none ∧ r d = r x
  values : ∀ k d i, c.available k = some (d,i) →
    s d ∧ c.aliases d = none ∧ i < c.index ∧ (∀ x ∈ k.inputs, s x) ∧ r d = k.value r

variable {c : Cache} {s t : Scope} {r q : File} {x d : Reg} {k : Expr} {i : Nat}

theorem start (s : Scope) (r : File) : empty.Valid s r :=
  ⟨by intros; contradiction, by intros; contradiction⟩

theorem Valid.absent (h : c.Valid s r) (fresh : ¬ s d) : c.aliases d = none := by
  cases hit : c.aliases d with
  | none => rfl
  | some x => exact False.elim (fresh (h.links _ _ hit).1)

theorem Valid.root_eq (h : c.Valid s r) (x : Reg) :
    c.aliases (c.root x) = none ∧ (s x → s (c.root x)) ∧ r (c.root x) = r x := by
  unfold root
  cases hit : c.aliases x with
  | none => exact ⟨hit, id, rfl⟩
  | some y =>
    obtain ⟨_, sy, base, eq⟩ := h.links _ _ hit
    exact ⟨base, fun _ => sy, eq.symm⟩

theorem Valid.flat (h : c.Valid s r) (x : Reg) : c.root (c.root x) = c.root x := by
  exact congrArg (fun a : Option Reg => a.getD (c.root x)) (h.root_eq x).1

/-- The visited-set walk stops after at most one edge, even in a block
    containing an arbitrary number of syntactically identical expressions. -/
theorem Valid.resolve (h : c.Valid s r) (x : Reg) :
    ∃ path, path.length ≤ 1 ∧ Route c.aliases x path (c.root x) ∧
      ∀ n : Nat, 1 ≤ n → follow c.aliases n [] x = (path, c.root x) := by
  suffices ∃ path, path.length ≤ 1 ∧ Route c.aliases x path (c.root x) by
    obtain ⟨path, bound, ok⟩ := this
    exact ⟨path, bound, ok, fun _ n => follow_eq ok (Nat.le_trans bound n) (by simp)⟩
  unfold root
  cases hit : c.aliases x with
  | none => exact ⟨[], Nat.zero_le _, .stop hit⟩
  | some y => exact ⟨[x], Nat.le_refl _, .step hit (.stop (h.links _ _ hit).2.2.1)⟩

/-- Apply each rewrite_use to a particular occurrence. The argument
    list traversed by Rust was collected before any replacements. -/
def rewrite (f : Reg → Reg) (x old : Reg) := if x = old then f old else x

theorem rewrite_eq {f : Reg → Reg} (flat : ∀ x, f (f x) = f x) (xs : List Reg) (x : Reg) :
    xs.foldl (rewrite f) x = if x ∈ xs then f x else x := by
  induction xs generalizing x with
  | nil => simp
  | cons a xs ih =>
    rw [List.foldl_cons, ih]
    by_cases h : x = a
    · subst a; simp [rewrite, flat]
    · simp [rewrite, h]

theorem Valid.rewritten (h : c.Valid s r) (xs : List Reg) :
    xs.map (fun x => xs.foldl (rewrite c.root) x) = xs.map c.root := by
  apply List.map_congr_left
  intro x hx
  rw [rewrite_eq h.flat, if_pos hx]

theorem Valid.extend (h : c.Valid s r) (more : ∀ v, s v → t v)
    (same : ∀ v, s v → q v = r v) : c.Valid t q := by
  constructor
  · intro a b hit
    obtain ⟨sa, sb, base, eq⟩ := h.links _ _ hit
    exact ⟨more _ sa, more _ sb, base, (same _ sa).trans (eq.trans (same _ sb).symm)⟩
  · intro e a j hit
    obtain ⟨sa, base, earlier, args, eq⟩ := h.values _ _ _ hit
    exact ⟨more _ sa, base, earlier, fun _ hx => more _ (args _ hx),
      (same _ sa).trans (eq.trans (Expr.same (fun _ hx => (same _ (args _ hx)).symm)))⟩

theorem Valid.advance (h : c.Valid s r) (more : ∀ v, s v → t v)
    (same : ∀ v, s v → q v = r v) : c.next.Valid t q := by
  have prev := h.extend more same
  refine ⟨prev.links, fun e a j hit => ?_⟩
  obtain ⟨sa, base, earlier, rest⟩ := prev.values _ _ _ hit
  exact ⟨sa, base, Nat.lt_succ_of_lt earlier, rest⟩

theorem Valid.record (h : c.Valid s r) (more : ∀ v, s v → t v)
    (same : ∀ v, s v → q v = r v) (fresh : ¬s d) (live : t d)
    (args : ∀ x ∈ k.inputs, s x) (eq : q d = k.value r) : (c.record k d).Valid t q := by
  have prev := h.advance more same
  refine ⟨prev.links, fun e x j hit => ?_⟩
  change (if e = k then some (d, c.index) else c.available e) = some (x,j) at hit
  split at hit
  · subst e; cases hit
    exact ⟨live, h.absent fresh, Nat.lt_succ_self _, fun _ hx => more _ (args _ hx),
      eq.trans (Expr.same (fun _ hx => (same _ (args _ hx)).symm))⟩
  · exact prev.values _ _ _ hit

theorem Valid.bind (h : c.Valid s r) (more : ∀ v, s v → t v)
    (same : ∀ v, s v → q v = r v) (fresh : ¬s d) (live : t d)
    (hit : c.available k = some (x,i)) (eq : q d = r x) : (c.bind d x).Valid t q := by
  have old {v} (sv : s v) : (c.bind d x).aliases v = c.aliases v :=
    by simp only [Cache.bind, if_neg (show v ≠ d from fun ev => fresh (ev ▸ sv))]
  constructor
  · intro a b link
    change (if a = d then some x else c.aliases a) = some b at link
    split at link
    · subst a; cases link
      obtain ⟨sx, base, _⟩ := h.values _ _ _ hit
      exact ⟨live, more _ sx, (old sx).trans base, eq.trans (same _ sx).symm⟩
    · obtain ⟨sa, sb, base, val⟩ := h.links _ _ link
      exact ⟨more _ sa, more _ sb, (old sb).trans base,
        (same _ sa).trans (val.trans (same _ sb).symm)⟩
  · intro e a j entry
    obtain ⟨sa, base, rest⟩ := (h.advance more same).values _ _ _ entry
    exact ⟨sa, (old (h.values _ _ _ entry).1).trans base, rest⟩

#print axioms Valid.resolve
#print axioms Valid.rewritten
#print axioms Valid.advance
#print axioms Valid.record
#print axioms Valid.bind
end Cache
end Optimizer.Mir.Arithmetic.Cse

namespace Optimizer.Mir.Arithmetic.Cse
open Flow MirDce Projected

variable {c : Cache} {s t : Scope} {r q : File} {d : Reg} {e : Expr}

def lookup (c : Cache) (k : Expr) : Option Reg :=
  (c.available k).bind fun (x,i) => if cseNearby c.index i then some x else none

theorem lookup_iff {k : Expr} {x : Reg} :
    lookup c k = some x ↔ ∃ i, c.available k = some (x,i) ∧ c.index - i ≤ 32 := by
  cases h : c.available k with
  | none => simp [lookup, h]
  | some entry =>
    obtain ⟨y,i⟩ := entry
    simp only [lookup, h, Option.bind_some, cse_distance, decide_eq_true_eq, Option.some.injEq,
      Prod.mk.injEq]
    split <;> grind

def choose (c : Cache) (d : Reg) (e : Expr) : Cache × Expr :=
  let renamed := substUses c.root e
  match cseKey renamed with
  | none => (c.next, renamed)
  | some k =>
    match lookup c k with
    | some x => (c.bind d x, cseMove x)
    | none => (c.record k d, renamed)

structure Correct (s t : Scope) (r q : File) (e : Expr) (result : Cache × Expr) : Prop where
  valid : result.1.Valid t q
  ready : ∀ x ∈ result.2.inputs, s x
  equal : result.2.value r = e.value r

theorem choose_ok (h : c.Valid s r) (args : ∀ x ∈ e.inputs, s x) (fresh : ¬ s d)
    (more : ∀ v, s v → t v) (live : t d) (same : ∀ v, s v → q v = r v)
    (dst : q d = e.value r) : Correct s t r q e (choose c d e) := by
  have ready : ∀ x ∈ (substUses c.root e).inputs, s x := by
    rw [subst_args]
    intro x hx
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
    exact (h.root_eq y).2.1 (args _ hy)
  have renamed : (substUses c.root e).value r = e.value r := by
    rw [subst_value]; exact Expr.same (fun x _ => (h.root_eq x).2.2)
  simp only [choose]
  cases selected : cseKey (substUses c.root e) with
  | none => exact ⟨h.advance more same, ready, renamed⟩
  | some k =>
    have keyed := key selected
    have val := (keyed.2 r).trans renamed
    simp only
    cases reuse : lookup c k with
    | none =>
      exact ⟨h.record more same fresh live (fun x hx => ready _ (keyed.1 hx)) (dst.trans val.symm),
        ready, renamed⟩
    | some x =>
      obtain ⟨i, hit, _⟩ := lookup_iff.mp reuse
      obtain ⟨sx, _, _, _, eq⟩ := h.values _ _ _ hit
      have old := eq.trans val
      refine ⟨h.bind more same fresh live hit (dst.trans old.symm), ?_, (cse_move x r).trans old⟩
      simpa only [cseMove, Expr.inputs, List.mem_singleton, forall_eq] using sx

#print axioms lookup_iff
#print axioms choose_ok
end Optimizer.Mir.Arithmetic.Cse

namespace Optimizer.Mir.Arithmetic.Cse
open MirDce Flow Uses

variable {E : Type} {c : Cache} {s : Scope} {r : File} {i : Inst E}

def phi : Op E → Bool
  | .defn _ true .. => true
  | _ => false

/-- Rust keeps phi operands separately from the enumerated instructions.
    The terminator is an effect in the instruction stream. -/
def visit (c : Cache) : Inst E → Cache × Inst E
  | .calc d expr =>
    let (next, result) := choose c d expr
    (next, .calc d result)
  | .load d n read => (c.next, .load d n read)
  | .other inst =>
    if phi (Branch.lower inst) then (c, .other inst)
    else (c.next, .other (Copies.changeUses c.root inst))

theorem renamed {op : Op E} (f : Reg → Reg) (no : phi op = false) :
    Edit op (rename f op) := by
  cases op with
  | defn d entry => cases entry; exact .pure ..; contradiction
  | effect => exact .effect ..

theorem edit (c : Cache) (i : Inst E) : Edit i.op (visit c i).2.op := by
  cases i with
  | «calc» d expr =>
    change Edit (code d expr) (code d (choose c d expr).2)
    obtain ⟨_, hx⟩ := shape (E := E) d expr
    obtain ⟨_, hy⟩ := shape (E := E) d (choose c d expr).2
    rw [hx, hy]
    exact .pure ..
  | load => exact .same _
  | other inst =>
    simp only [visit]
    split
    · exact .same _
    · change Edit (Branch.lower inst) (Branch.lower (Copies.changeUses c.root inst))
      rw [Copies.lower_change]
      exact renamed _ (by simp_all)

theorem other_ok {op : Op E} (h : c.Valid s r) (no : phi op = false)
    (args : ∀ x ∈ ordinary op, s x) :
    (∀ x ∈ ordinary (rename c.root op), s x) ∧
    ∀ e snap, MirDce.step snap (rename c.root op) (e,r) = MirDce.step snap op (e,r) := by
  have mapped : ordinary (rename c.root op) = (ordinary op).map c.root := by
    cases op with
    | defn d entry => cases entry <;> rfl
    | effect => rfl
  constructor
  · rw [mapped]
    intro x hx
    obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
    exact (h.root_eq y).2.1 (args _ hy)
  · intro e snap
    apply step_rename (s := fun _ => False)
    · cases op with
      | defn d entry => cases entry; trivial; contradiction
      | effect => trivial
    · exact fun _ hf => False.elim hf
    · exact fun x _ => (h.root_eq x).2.2.symm

/-- Non-arithmetic destinations may receive arbitrary values. This lets
    the static scoping proof proceed without assuming an initial environment. -/
def Update (i : Inst E) (r q : File) :=
  (∀ x, destination i.op ≠ some x → q x = r x) ∧
  ∀ d expr, i = .calc d expr → q d = expr.value r

theorem updated (i : Inst E) (r : File) (e : E) (snap : File) :
    Update i r (MirDce.step snap i.op (e,r)).2 := by
  refine ⟨fun _ => unchanged, fun d expr eq => ?_⟩
  subst i
  change (MirDce.step snap (code d expr) (e,r)).2 d = _
  rw [evaluates]; simp [MirDce.write]

theorem possible (i : Inst E) (r : File) : ∃ q, Update i r q := by
  cases i with
  | «calc» d expr =>
    refine ⟨MirDce.write r (some d) (expr.value r), ?_, ?_⟩
    · intro x hx; rw [calc_dst] at hx
      exact if_neg (Ne.symm hx)
    · rintro _ _ h; cases h; simp [MirDce.write]
  | _ => exact ⟨r, fun _ _ => rfl, by intros; contradiction⟩

theorem visit_ok (h : c.Valid s r) (args : ∀ x ∈ ordinary i.op, s x)
    (fresh : ∀ x, destination i.op = some x → ¬s x) {q : File} (set : Update i r q) :
    let result := visit c i
    (∀ x ∈ ordinary result.2.op, s x) ∧
    result.1.Valid (add s i.op) q ∧
    ∀ e snap, MirDce.step snap result.2.op (e,r) = MirDce.step snap i.op (e,r) := by
  have more : ∀ x, s x → add s i.op x := fun _ => Or.inl
  have same : ∀ x, s x → q x = r x := fun x sx => set.1 x (fun eq => fresh x eq sx)
  have cont := h.advance more same
  cases i with
  | «calc» d expr =>
    rw [calc_args] at args
    have dst := calc_dst (E := E) d expr
    have ok := choose_ok h args (fresh d dst) more (Or.inr dst) same (set.2 d expr rfl)
    dsimp only [visit]
    refine ⟨?_, ok.valid, fun e snap => ?_⟩
    · rw [calc_args]; exact ok.ready
    · change MirDce.step snap (code d (choose c d expr).2) (e,r) = MirDce.step snap (code d expr) (e,r)
      rw [evaluates, evaluates, ok.equal]
  | load => exact ⟨args, cont, fun _ _ => rfl⟩
  | other inst =>
    dsimp only [visit]
    split
    · exact ⟨args, h.extend more same, fun _ _ => rfl⟩
    · simp only [Inst.op, Inst.lower, Copies.lower_change]
      have ok := other_ok (op := Branch.lower inst) h (by simp_all) args
      exact ⟨ok.1, cont, ok.2⟩

#print axioms edit
#print axioms visit_ok
end Optimizer.Mir.Arithmetic.Cse

/- An entire local CSE scan preserves every register, including dead
   operands removed by subsequent copy and deletion passes. -/
namespace Optimizer.Mir.Arithmetic.Cse
open MirDce Flow Uses

variable {E : Type} {xs : List (Inst E)} {s : Scope} {c : Cache} {r : File}

def scan (c : Cache) : List (Inst E) → List (Inst E)
  | [] => []
  | i :: tail =>
    let (next, inst) := visit c i
    inst :: scan next tail

def ops (c : Cache) (xs : List (Inst E)) := (scan c xs).map Inst.op

theorem cons (i : Inst E) (c : Cache) (xs : List (Inst E)) :
    ops c (i :: xs) = (visit c i).2.op :: ops (visit c i).1 xs := by rfl

theorem scan_edits (c : Cache) (xs : List (Inst E)) :
    Edits (xs.map Inst.op) (ops c xs) := by
  induction xs generalizing c with
  | nil => exact .nil
  | cons i xs ih => exact .cons (edit _ _) (ih _)

structure Scoped (s : Scope) (xs : List (Inst E)) : Prop where
  uses : Defined s (xs.map Inst.op)
  unique : (writes (xs.map Inst.op)).Nodup
  fresh : ∀ d ∈ writes (xs.map Inst.op), ¬s d

theorem Scoped.split {i : Inst E} (h : Scoped s (i :: xs)) :
    (∀ x ∈ ordinary i.op, s x) ∧ (∀ d, destination i.op = some d → ¬s d) ∧
    Scoped (add s i.op) xs := by
  obtain ⟨one, uniq, later⟩ := fresh_cons (i := i.op) h.unique h.fresh
  exact ⟨h.uses.1, one, h.uses.2, uniq, later⟩

theorem defined (h : Scoped s xs) (ok : c.Valid s r) : Defined s (ops c xs) := by
  induction xs generalizing s c r with
  | nil => trivial
  | cons i xs ih =>
    obtain ⟨args, new, later⟩ := h.split
    obtain ⟨q, set⟩ := possible i r
    obtain ⟨ready, next, _⟩ := visit_ok ok args new set
    have eq : add s (visit c i).2.op = add s i.op := by
      funext x; simp only [add, (edit _ _).dst]
    rw [cons, Defined, eq]
    exact ⟨ready, ih later next⟩

theorem execute (h : Scoped s xs) (ok : c.Valid s r) (e : E) (snap : File) :
    exec snap (ops c xs) (e,r) = exec snap (xs.map Inst.op) (e,r) := by
  induction xs generalizing s c r e with
  | nil => rfl
  | cons i xs ih =>
    obtain ⟨args, new, later⟩ := h.split
    obtain ⟨_, next, same⟩ := visit_ok ok args new (updated _ r e snap)
    rw [cons, List.map_cons, exec_cons, exec_cons snap i.op, same]
    exact ih later next _

#print axioms scan_edits
#print axioms defined
#print axioms execute
end Optimizer.Mir.Arithmetic.Cse

namespace Optimizer.Mir.Arithmetic.Cse
open MirDce Flow Uses
variable {E : Type} {p : Program E} {g : Graph}

def eliminate (p : Program E) : Program E := p.map (scan .empty)

theorem block_scan (p : Program E) (b : Nat) :
    block (source (eliminate p)) b = ops .empty (body p b) := by
  rw [block_eq, body, eliminate, List.getElem?_map, body]
  cases p[b]? <;> rfl

theorem edits (p : Program E) : BlockEdits (source p) (source (eliminate p)) := by
  refine ⟨by simp [source_eq, eliminate], fun b => ?_⟩
  rw [block_scan, block_eq]
  exact scan_edits _ _

theorem scope_at (h : SSA g (source p)) (b : Nat) :
    Scoped (incoming g (source p) b) (body p b) := by
  constructor <;> rw [← block_eq]
  · exact h.uses b
  · exact h.distinct b
  · exact fun _ m => h.fresh m

theorem ssa (h : SSA g (source p)) : SSA g (source (eliminate p)) := by
  apply (edits _).ssa h
  intro b
  rw [block_scan]
  exact defined (scope_at h b) (Cache.start _ (fun _ => 0))

theorem block_sound (h : SSA g (source p)) (b : Nat) (e : E) (snap r : File) :
    exec snap (block (source (eliminate p)) b) (e,r) =
    exec snap (block (source p) b) (e,r) := by
  rw [block_scan, block_eq]
  exact execute (scope_at h b) (Cache.start _ _) e snap

/-- Reuse remains correct on repeated visits. Each block starts with
    fresh tables, a new incoming file and its own phi snapshot. -/
theorem all_inputs (h : SSA g (source p)) (pc : E → Nat) :
    trace pc (source (eliminate p)) = trace pc (source p) := by
  funext n state
  induction n generalizing state with
  | zero => rfl
  | succ n ih =>
    obtain ⟨e,r⟩ := state
    have same := block_sound h (pc e) e r r
    unfold block at same
    simp only [trace, same, ih]

#print axioms edits
#print axioms ssa
#print axioms block_sound
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Cse

namespace Optimizer.Mir.Arithmetic
open MirDce Flow

inductive Scalar : Target → Type where
  | foldConstants {t : Target} : Scalar t
  | lowerImmediate {t : Target} : Scalar t
  | removeMasks (rounds : Nat) : Scalar .arm64
  | foldProven : Scalar .x86
  | normalize : Scalar .x86

variable {E : Type} {p : Program E} {g : Graph} {c : Control E} {t : Target}

def rule (p : Program E) : {t : Target} → Scalar t → Rule
  | mode, .foldConstants => Constants.rewrite mode (Constants.table mode p)
  | mode, .lowerImmediate => Immediate.rewrite mode (Constants.seeds mode p)
  | _, .removeMasks n => Masks.rewrite ((Unsigned.analysis E .arm64).analyze p n)
  | _, .foldProven => Less.rewrite (Constants.seeds .x86 p) (Upper.proven p)
  | _, .normalize => Normalize.rewrite p (Upper.analyze p Upper.booleans)

inductive Phase : Target → Type where
  | scalar {t : Target} (pass : Scalar t) : Phase t
  | reuse : Phase .arm64

def stage (p : Program E) : {t : Target} → Phase t → Program E
  | _, .scalar step => change (rule p step) p
  | _, .reuse => Cse.eliminate p

def run (p : Program E) (passes : List (Phase t)) := passes.foldl (fun q pass => stage q pass) p

theorem justified (h : SSA g (source p)) (step : Scalar t) :
    ∃ facts, Invariant g p facts ∧ Rewrites p facts (rule p step) := by
  cases step with
  | foldConstants => exact ⟨_, Constants.valid t h, (Constants.correct t _).rewrites p⟩
  | lowerImmediate => exact ⟨_, Constants.seed_facts t h, (Immediate.correct t _).rewrites p⟩
  | removeMasks n => exact ⟨_, Unsigned.valid .arm64 h n, (Masks.correct _).rewrites p⟩
  | foldProven => exact ⟨_, Less.invariant h, (Less.correct _ _).rewrites p⟩
  | normalize => exact ⟨_, Upper.valid h Upper.booleans, Normalize.correct _ _⟩

structure Legal (t : Target) (p : Program E) (g : Graph) (c : Control E) : Prop where
  ssa : SSA g (source p)
  ctrl : Routes g (source p) c
  effects : t = .x86 → TargetPass.ScalarEffects (source p)

theorem one (legal : Legal t p g c) (pass : Phase t) :
    Legal t (stage p pass) g c ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source (stage p pass)) n (e,r) = trace c.pc (source p) n (e,r) := by
  cases pass with
  | scalar step =>
    obtain ⟨_, inv, safe⟩ := justified legal.ssa step
    have keep := edits (rule p step) p
    exact ⟨⟨safe.ssa legal.ssa, keep.routes legal.ctrl, fun eq => keep.effects (legal.effects eq)⟩,
      fun _ entry r n => safe.sound legal.ssa legal.ctrl.realizes inv entry r n⟩
  | reuse =>
    refine ⟨⟨Cse.ssa legal.ssa, (Cse.edits p).routes legal.ctrl, by simp⟩, ?_⟩
    intro e _ r n
    rw [stage, Cse.all_inputs legal.ssa]

theorem steps (legal : Legal t p g c) (passes : List (Phase t)) :
    let q := run p passes
    Legal t q g c ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  induction passes generalizing p with
  | nil => exact ⟨legal, fun _ _ _ _ => rfl⟩
  | cons pass passes ih =>
    obtain ⟨next, first⟩ := one legal pass
    obtain ⟨post, same⟩ := ih next
    exact ⟨post, fun e entry r n => (same e entry r n).trans (first e entry r n)⟩

/-- An arbitrary arithmetic prefix, copy propagation, then any sequence
    of target-specific CFG optimizations. Only the original program has
    obligations about legal control transfers, uses and definitions. -/
theorem pipeline (legal : Legal t p g c) (passes : List (Phase t))
    (rounds : Nat) (tail : List (Optimization.Phase t)) :
    let q := Optimization.run (Copies.typed t rounds (lower (run p passes))) tail
    Optimization.Legal t q ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (Branch.source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  obtain ⟨ok, same⟩ := steps legal passes
  obtain ⟨post, copy⟩ := Copies.pipeline (p := lower (run p passes)) ok.ssa ok.ctrl.realizes
    ok.effects rounds tail
  exact ⟨post, fun e entry r n => (copy e entry r n).trans (same e entry r n)⟩

#print axioms justified
#print axioms one
#print axioms steps
#print axioms pipeline
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Arithmetic.Examples
open MirDce

private def chain : Program Unit :=
  [[.calc 0 (.literal 0xffffffff), .calc 1 (.literal 2)],
   [.calc 3 (.binary (.wide .mul) 2 1), .calc 4 (.cmp .ltS 3 1)],
   [.calc 2 (.binary (.narrow .add) 0 1)]]

/-- The producer occurs after its consumer in layout order. Wrapping is
    specific to the narrow operation. -/
theorem transitive (mode : Target) :
    run (t := mode) chain [.scalar .foldConstants] =
      [[.calc 0 (.literal 0xffffffff), .calc 1 (.literal 2)],
       [.calc 3 (.literal 2), .calc 4 (.literal 0)], [.calc 2 (.literal 1)]] := by
  unfold run
  simp only [List.foldl_cons, List.foldl_nil, stage, rule, Constants.table]
  cases mode <;> rw [Constants.solve, if_pos (by decide), Constants.solve, if_pos (by decide),
    Constants.solve, if_neg (by decide)] <;> rfl

private def testInput : Program Unit :=
  [[.load 0 8 (fun _ => 42), .calc 1 (.literal 4),
    .calc 2 (.binary (.wide .mul) 0 1), .calc 3 (.immediate .arm64 0 (.andImm32 255))]]

set_option maxRecDepth 4096 in
theorem reduce :
    run testInput [.scalar .lowerImmediate, .scalar (.removeMasks 2)] =
      [[.load 0 8 (fun _ => 42), .calc 1 (.literal 4),
        .calc 2 (.immediate .arm64 0 (.shlImm 2)), .calc 3 (.immediate .arm64 0 .mov)]] := rfl

private def single : Program Unit :=
  [[.load 0 64 (fun _ => 8), .calc 1 (.cmpImm .geS 0 (-4))],
   [.calc 2 (.cmpImm .eq 1 0)]]

theorem negated :
    run single [.scalar .normalize] =
      [[.load 0 64 (fun _ => 8), .calc 1 (.cmpImm .geS 0 (-4))],
       [.calc 2 (.cmpImm .ltS 0 (-4))]] := rfl

private def shared := single ++ [[.calc 3 (.unary false 1)]]

theorem shared_unchanged : run shared [.scalar .normalize] = shared := rfl

#print axioms transitive
#print axioms reduce
#print axioms negated
#print axioms shared_unchanged
end Optimizer.Mir.Arithmetic.Examples

namespace Optimizer.Mir.Arithmetic.Examples
open MirDce

private def wide (d : Reg) (op : Alu) (x y : Reg) : Inst Unit :=
  .calc d (.binary (.wide op) x y)

private def move (d x : Reg) : Inst Unit := .calc d (.immediate .arm64 x .mov)

private def common : Program Unit :=
  [[wide 2 .add 1 0, wide 3 .add 0 1, wide 4 .sub 0 1, wide 5 .sub 1 0,
    .calc 6 (.binary (.narrow .add) 0 1), wide 7 .add 3 2, wide 8 .add 3 3],
   [wide 9 .add 1 0]]

set_option maxRecDepth 4096 in
theorem reuse :
    run common [.reuse] =
      [[wide 2 .add 1 0, move 3 2, wide 4 .sub 0 1, wide 5 .sub 1 0,
       .calc 6 (.binary (.narrow .add) 0 1), wide 7 .add 2 2, move 8 7],
       [wide 9 .add 1 0]] := rfl

private def select (d : Reg) (cond : Cmp) (x y : Reg) : Inst Unit :=
  .calc d (.cmpImmSelect cond 0 0xffffffff x y)

theorem conditions :
    Cse.scan .empty [select 3 .ltU 1 2, select 4 .ltS 1 2, select 5 .ltU 2 1, select 6 .ltU 1 2] =
      [select 3 .ltU 1 2, select 4 .ltS 1 2, select 5 .ltU 2 1, move 6 3] := rfl

/-- A successful reuse does not reset the distance. The following miss
    at position 33 replaces the available definition for the next hit. -/
private def filler : Inst Unit := .other (.other (.effect none [] (fun st _ => (st,0))))

set_option maxRecDepth 4096 in
theorem boundary :
    Cse.scan .empty ([wide 2 .add 0 1] ++ List.replicate 31 filler ++
      [wide 3 .add 0 1, wide 4 .add 1 0, wide 5 .add 0 1]) =
    [wide 2 .add 0 1] ++ List.replicate 31 filler ++ [move 3 2, wide 4 .add 1 0, move 5 4] := rfl

private def join : Inst Unit := .other (.other (.defn 4 true [3] (fun _ vs => vs.headD 0)))

theorem snapshot :
    Cse.eliminate [[wide 2 .add 1 0, wide 3 .add 0 1], [join, wide 5 .add 4 0]] =
      [[wide 2 .add 1 0, move 3 2], [join, wide 5 .add 4 0]] := rfl

#print axioms reuse
#print axioms conditions
#print axioms boundary
#print axioms snapshot
end Optimizer.Mir.Arithmetic.Examples

namespace Optimizer.Mir.Arithmetic.Upper.Examples
open MirDce

private def pair : Program Unit :=
  [[.load 0 8 (fun _ => 255), .calc 1 (.binary (.wide .and) 0 0),
    .calc 2 (.cmpImmSelect .ltU 1 256 0 1), .calc 3 (.cmpImmSelect .ltU 1 255 0 1)]]

theorem strict_limit :
    Less.optimize pair =
      [[.load 0 8 (fun _ => 255), .calc 1 (.binary (.wide .and) 0 0),
        .calc 2 (.immediate .x86 0 .mov), .calc 3 (.cmpImmSelect .ltU 1 255 0 1)]] := by
  rfl

private def mask : Program Unit :=
  [[.calc 1 (.immediate .x86 0 (.andImm 1)), .calc 2 (.cmpImm .ne 1 0)]]

theorem masked_input :
    Normalize.optimize mask =
      [[.calc 1 (.immediate .x86 0 (.andImm 1)), .calc 2 (.immediate .x86 1 .mov)]] := rfl

/-- Neither the physical block order nor a repeated operand impedes a
    proof of zero extension. The unmasked input still needs truncation. -/
private def backwards : Program Unit :=
  [[.calc 4 (.immediate .x86 3 .mov32), .calc 5 (.immediate .x86 0 .mov32)],
   [.calc 3 (.select 0 2 2), .calc 2 (.immediate .x86 1 (.shrImm 8))],
   [.calc 1 (.immediate .x86 0 (.andImm 0xffffffffff))]]

set_option maxRecDepth 4000 in
theorem copy_boundary :
    bounds backwards 3 = 0xffffffff ∧ bounds backwards 0 = 0xffffffffffffffff := by
  decide +kernel

theorem cycle :
    let p : Program Unit := [[.calc 0 (.immediate .x86 1 .mov),.calc 1 (.immediate .x86 0 .mov)]]
    let t := ask p (fun _ => none) 0
    t 0 = some none ∧ t 1 = some none ∧ t 2 = none := by
  decide +kernel

#print axioms strict_limit
#print axioms masked_input
#print axioms copy_boundary
#print axioms cycle
end Optimizer.Mir.Arithmetic.Upper.Examples
