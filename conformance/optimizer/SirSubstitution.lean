import MirAliases
import SirSchedule
import SirStoreTable

/- Availability at a block boundary. A loop can overwrite parameters, but
   a value carried from a strict dominator is never one of them. -/
namespace Optimizer.Sir.Execution.SSA
open Dce
variable {u : FiniteUnit} {w : Nat → Nat} {pc q r : Nat} {b t : Block u.code.width}

def prior (u : FiniteUnit) (pc : Nat) : Set := fun r =>
  ∃ src b, u.code.blocks src = some b ∧ src ≠ pc ∧ dominates u src pc ∧
    (r ∈ b.params ∨ r ∈ written b.instructions)

def after (a : Set) (xs : Code w) : Set := fun r => a r ∨ r ∈ written xs

theorem after_cons (a : Set) (i : Instruction w) (xs : Code w) :
    after a (i :: xs) = after (afterDef a i) xs := by
  funext x
  simp [after, afterDef, written, List.mem_filterMap, or_assoc]

theorem after_nil (a : Set) : after a ([] : Code w) = a := by
  funext x
  simp [after, written]

theorem entry_prior (u : FiniteUnit) (r : Nat) : ¬prior u u.code.entry r := by
  rintro ⟨_, _, _, _, h, _⟩
  exact List.not_mem_nil (h _ .start)

theorem across (hb : u.code.blocks pc = some b) (edge : q ∈ edges u pc)
    (m : prior u q r) : after (available u pc b.params) b.instructions r := by
  obtain ⟨src, c, hc, _, dom, atSrc⟩ := m
  by_cases eq : src = pc
  · subst src
    rw [hb] at hc
    cases hc
    exact atSrc.imp_left Or.inl
  · refine .inl (.inr ⟨src, c, hc, eq, ?_, atSrc⟩)
    intro path pre
    exact (List.mem_cons.mp (dom _ (.step pre edge))).resolve_left eq

theorem Path.prefixPath {path : List Nat} (p : Path u.code.entry (edges u) pc path)
    (m : q ∈ path) : ∃ ys, Path u.code.entry (edges u) q ys ∧ ys ⊆ path ∧ ys.length < path.length := by
  induction p with
  | start => contradiction
  | step pre _ ih =>
    rcases List.mem_cons.mp m with rfl | earlier
    · exact ⟨_, pre, List.subset_cons_of_subset _ (fun _ h => h), Nat.lt_succ_self _⟩
    obtain ⟨ys, visit, sub, lt⟩ := ih earlier
    exact ⟨_, visit, List.subset_cons_of_subset _ sub, Nat.lt_succ_of_lt lt⟩

theorem Valid.strict (h : Valid u) (hb : u.code.blocks pc = some b) : ¬dominates u pc pc := by
  intro dom
  have avoid {v path} (p : Path u.code.entry (edges u) v path) : pc ∉ path := by
    induction p with
    | start => simp
    | step pre _ ih =>
      intro m
      rcases List.mem_cons.mp m with rfl | earlier
      · exact ih (dom _ pre)
      · exact ih earlier
  obtain ⟨_, pre⟩ := h.reachable pc (u.covers _ _ hb)
  exact avoid pre (dom _ pre)

theorem dominates.trans {v : Nat} (first : dominates u v pc) (second : dominates u pc q) :
    dominates u v q := by
  intro path p
  obtain ⟨_, visit, sub, _⟩ := p.prefixPath (second _ p)
  exact sub (first _ visit)

theorem Valid.earlier (h : Valid u) (hb : u.code.blocks pc = some b)
    (ht : u.code.blocks q = some t) (dom : dominates u pc q)
    (m : after (available u pc b.params) b.instructions r) : prior u q r := by
  have ne : pc ≠ q := by rintro rfl; exact h.strict hb dom
  rcases m with (arg | ⟨s, c, hc, _, prev, src⟩) | defn
  · exact ⟨_, _, hb, ne, dom, .inl arg⟩
  · have next := prev.trans dom
    exact ⟨_, _, hc, by rintro rfl; exact h.strict ht next, next, src⟩
  · exact ⟨_, _, hb, ne, dom, .inr defn⟩

theorem Valid.fresh_params (h : Valid u) (hb : u.code.blocks pc = some b)
    (m : prior u pc r) : r ∉ b.params := by
  obtain ⟨src, c, hc, ne, _, use⟩ := m
  obtain ⟨distinct, _, dis⟩ := List.nodup_append.mp h.unique
  intro arg
  rcases use with param | defn
  · apply Schedule.rows_unique distinct (u.covers _ _ hb) (u.covers _ _ hc) ne (r := r)
    · simpa [hb] using arg
    · simpa [hc] using param
  · exact dis _ (FiniteUnit.rows_subset hb (fun _ y => y.params) arg) _
      (FiniteUnit.rows_subset hc (fun _ y => written y.instructions) defn) rfl

structure Scoped (k : Terminator) (xs : Code w) (a : Set) : Prop where
  uses : defined k xs a
  unique : (written xs).Nodup
  fresh : ∀ r ∈ written xs, ¬a r

theorem Valid.scope (h : Valid u) (hb : u.code.blocks pc = some b) :
    Scoped b.term b.instructions (available u pc b.params) := by
  refine ⟨h.uses _ _ hb, ?_, fun _ m => Schedule.available_fresh h hb m⟩
  have all := (List.nodup_append.mp h.unique).2.1
  have row := (List.pairwise_flatMap.mp all).1 pc (u.covers pc b hb)
  simpa [hb] using row

variable {k : Terminator} {xs : Code w} {a : Set} {i : Instruction w}

theorem Scoped.fresh_head (h : Scoped k (i::xs) a) (m : a r) :
    (info i).dst ≠ some r :=
  fun eq => h.fresh r (List.mem_filterMap.mpr ⟨i, List.mem_cons_self, eq⟩) m

theorem Scoped.tail (h : Scoped k (i::xs) a) : Scoped k xs (afterDef a i) := by
  refine ⟨h.uses.2, h.unique.sublist ((List.Sublist.cons i (.refl xs)).filterMap _), ?_⟩
  rintro d m (old | eq)
  · exact h.fresh d (((List.Sublist.cons i (.refl xs)).filterMap _).subset m) old
  · have nd := h.unique
    simp only [written, List.filterMap_cons, eq] at nd
    exact (List.nodup_cons.mp nd).1 m

#print axioms across
#print axioms Valid.earlier
#print axioms Valid.fresh_params
#print axioms Valid.scope
#print axioms Scoped.tail
end Optimizer.Sir.Execution.SSA

/- Register substitution preserves both the width and the signedness
   observed by a subsequent cast. Definitions and parameters keep their IDs. -/
namespace Optimizer.Sir.Execution
open SSA Dce

structure Subst (w : Nat → Nat) (sg : Nat → Bool) where
  name : Nat → Nat
  width : ∀ r, w (name r) = w r
  sign : ∀ r, sg (name r) = sg r

variable {w : Nat → Nat} {sg : Nat → Bool} {a : SSA.Set} {s : Frame w}

def val (s : Frame w) (r : Nat) : Value := ⟨w r, s.regs r⟩

variable {r : Nat}

/-- The only exception is a synthetic region with callbacks on the full
    frame. Calls and arbitrary effects can write their stated result. -/
theorem keeps (four : Bool) (sg : Nat → Bool) (s : Frame w) (i : Instruction w)
    (explicit : (info i).readsAll = false) (fresh : (info i).dst ≠ some r) :
    val (execute four sg i s).2.1 r = val s r := by
  cases i with
  | localOp op =>
    cases op with
    | other ext =>
      cases ext with
      | region => contradiction
      | _ =>
        simp only [info, pureDef, ne_eq, Option.some.injEq] at fresh
        simp [val, execute, step, extraStep, write, fresh]
    | _ =>
      simp only [info, pureDef, ne_eq, Option.some.injEq] at fresh
      simp [val, execute, step, write, fresh]
  | effect dst =>
    cases dst with
    | none => rfl
    | some d =>
      have ne : d ≠ r := fun h => fresh (congrArg some h)
      simp [execute, respond, write, val, ne]
  | imm | load | pureOp | normalizeConditional =>
    simp only [info, pureDef, ne_eq, Option.some.injEq] at fresh
    simp [val, execute, write, fresh]
  | _ => rfl

#print axioms keeps

namespace Subst
variable (f : Subst w sg)

def Same (a : SSA.Set) (s : Frame w) := ∀ r, a r → val s (f.name r) = val s r

def inst : Instruction w → Instruction w
  | .localOp (.ident d x) => .localOp (.ident d (f.name x))
  | .localOp (.mux d c x y hx hy) =>
    .localOp (.mux d (f.name c) (f.name x) (f.name y)
      ((f.width x).trans hx) ((f.width y).trans hy))
  | .localOp (.other (.masked d x h m)) => .localOp (.other (.masked d (f.name x) h m))
  | .localOp (.other (.chain d x h l r)) =>
    .localOp (.other (.chain d (f.name x) h ((f.width x).symm ▸ l) ((f.width x).symm ▸ r)))
  | .normalizeConditional d c x hx =>
    .normalizeConditional d (f.name c) (f.name x) ((f.width x).trans hx)
  | .store b k (n+1) x h => .store b k (n+1) (f.name x) (by rw [f.width]; exact h)
  | .observedStore b k (n+1) x h t sites =>
    .observedStore b k (n+1) (f.name x) (by rw [f.width]; exact h) t sites
  | .runtimeEvent site xs => .runtimeEvent site (xs.map f.name)
  | .pureOp d xs g => .pureOp d (xs.map f.name) g
  | .effect d xs g => .effect d (xs.map f.name) g
  | i => i

theorem dst (i : Instruction w) : (info (f.inst i)).dst = (info i).dst := by
  cases i with
  | localOp op =>
    cases op with
    | other j => cases j <;> rfl
    | _ => rfl
  | store _ _ n | observedStore _ _ n => cases n <;> rfl
  | _ => rfl

theorem uses (i : Instruction w) : required (f.inst i) = (required i).map f.name := by
  cases i with
  | localOp op =>
    cases op with
    | other j => cases j <;> rfl
    | _ => rfl
  | store _ _ n | observedStore _ _ n => cases n <;> rfl
  | _ => rfl

theorem written_map (xs : Code w) : written (xs.map f.inst) = written xs := by
  simp [written, List.filterMap_map, Function.comp_def, dst]

variable {f}

theorem Same.operands (eq : f.Same a s) {xs : List Nat} (h : ∀ x ∈ xs, a x) :
    operands s (xs.map f.name) = operands s xs := by
  rw [Execution.operands, Execution.operands, List.map_map]
  exact List.map_congr_left fun x hx => eq x (h x hx)

theorem value_congr {u v : Nat} {x : Word u} {y : Word v} {α : Sort _}
    (g : {n : Nat} → Word n → α) (h : Value.mk u x = Value.mk v y) : g x = g y := by
  cases h
  rfl

theorem cast_congr {u v d : Nat} {x : Word u} {y : Word v} (l : u = d) (r : v = d)
    (h : Value.mk u x = Value.mk v y) : (l ▸ x : Word d) = (r ▸ y : Word d) := by
  cases h
  rfl

private theorem parity {u v : Nat} {x : Word u} {y : Word v} (e : v = u)
    (h : Value.mk u x = Value.mk v y) (l r : Parity.Tree v) :
    Parity.eval (source x) (.xor (e ▸ l : Parity.Tree u) (e ▸ r : Parity.Tree u)) =
    Parity.eval (source y) (.xor l r) := by
  cases h
  rfl

theorem Same.execute (eq : f.Same a s) (i : Instruction w) (use : ∀ r ∈ required i, a r)
    (four : Bool) : Execution.execute four sg (f.inst i) s = Execution.execute four sg i s := by
  cases i with
  | localOp op =>
    cases op with
    | ident d x =>
      have he := value_congr (fun v => castWord (w d) (sg x) v) (eq x (use x List.mem_cons_self))
      simp only [inst, Execution.execute, step, f.sign, he]
    | mux d c x y hx hy =>
      simp only [required, info, pureDef, List.mem_cons, List.not_mem_nil, or_false,
        forall_eq_or_imp, forall_eq] at use
      have ex := cast_congr ((f.width x).trans hx) hx (eq x use.2.1)
      have ey := cast_congr ((f.width y).trans hy) hy (eq y use.2.2)
      simp only [inst, Execution.execute, step, ex, ey]
      rw [value_congr (fun z => mux z _ _) (eq c use.1)]
    | other op =>
      cases op with
      | chain d x one l r =>
        simp only [inst, Execution.execute, step, extraStep,
          parity (f.width x).symm (eq x (use x List.mem_cons_self)) l r]
      | masked d x one m =>
        have he := value_congr (fun {n} z => Parity.reduce (source z) m n)
          (eq x (use x List.mem_cons_self))
        simp only [inst, Execution.execute, step, extraStep, he]
      | region => rfl
  | normalizeConditional d c x hx =>
    have ex := cast_congr ((f.width x).trans hx) hx (eq x (use x List.mem_cons_self))
    have ec := eq c (use c (List.mem_cons_of_mem x List.mem_cons_self))
    simp only [inst, Execution.execute, ex]
    rw [value_congr (fun z => normalizeConditional z _) ec]
  | store b k n x | observedStore b k n x =>
    cases n with
    | zero => rfl
    | succ n =>
      have he := value_congr (fun z => unpack z) (eq x (use x List.mem_cons_self))
      simp only [inst, Execution.execute, he]
  | pureOp _ args | effect _ args | runtimeEvent _ args =>
    simp only [inst, Execution.execute, eq.operands (xs := args) use]
  | _ => rfl

#print axioms dst
#print axioms uses
#print axioms written_map
#print axioms Same.execute
end Subst
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Subst
open SSA
open Projected (controlUses)
variable {w : Nat → Nat} {sg : Nat → Bool} {a : SSA.Set} {s : Frame w} (f : Subst w sg)

def edge (e : Edge) : Edge := ⟨e.target, e.args.map f.name⟩

def term : Terminator → Terminator
  | .jump e => .jump (f.edge e)
  | .branch c yes no => .branch (f.name c) (f.edge yes) (f.edge no)
  | .switch c cases fallback => .switch (f.name c) cases fallback
  | other => other

def block (b : Block w) : Block w := ⟨b.params, b.instructions.map f.inst, f.term b.term⟩

theorem successors_term (k : Terminator) :
    successors (f.term k) = (successors k).map f.edge := by
  cases k <;> simp [successors, term, List.map_map, Function.comp_def, edge]

theorem termUses_map (k : Terminator) : termUses (f.term k) = (termUses k).map f.name := by
  have ctrl : controlUses (f.term k) = (controlUses k).map f.name := by cases k <;> rfl
  simp [termUses, ctrl, f.successors_term, List.map_flatMap, List.flatMap_map, edge]

variable {f}

theorem Same.choose (eq : f.Same a s) (k : Terminator) (use : ∀ r ∈ termUses k, a r) :
    Execution.choose (f.term k) s = Sum.map f.edge id (Execution.choose k s) := by
  have ctrl : ∀ r ∈ controlUses k, a r := fun r m => use r (List.mem_append_left _ m)
  cases k with
  | branch r =>
    have he := value_congr (fun z => z.payload = 0) (eq r (ctrl r List.mem_cons_self))
    simp only [Execution.choose, term, he, Sum.map_inl]
    split <;> rfl
  | switch r =>
    have he := value_congr (fun z => z.payload.toNat) (eq r (ctrl r List.mem_cons_self))
    simp [Execution.choose, term, he, edge]
  | _ => rfl

theorem Same.transfer (eq : f.Same a s) (ps args : List Nat) (acc : Frame w)
    (use : ∀ x ∈ args, a x) :
    Execution.transfer s ps (args.map f.name) acc = Execution.transfer s ps args acc := by
  induction ps generalizing args acc with
  | nil => cases args <;> rfl
  | cons p ps ih =>
    cases args with
    | nil => rfl
    | cons x xs =>
      simp only [List.map_cons, Execution.transfer]
      by_cases ok : w x = w p
      · have ok' := (f.width x).trans ok
        rw [dif_pos ok, dif_pos ok', cast_congr ok' ok (eq _ (use x List.mem_cons_self))]
        exact ih xs _ (fun r m => use r (List.mem_cons_of_mem x m))
      · rw [dif_neg ok, dif_neg (show w (f.name x) ≠ w p by rw [f.width]; exact ok)]

theorem transfer_keeps {ps args : List Nat} {acc t : Frame w} {r : Nat} (absent : r ∉ ps)
    (h : transfer s ps args acc = some t) : val t r = val acc r := by
  induction ps generalizing args acc with
  | nil => cases args <;> cases h; rfl
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons x xs =>
      simp only [transfer] at h
      split at h
      · obtain ⟨ne, no⟩ := not_or.mp (mt List.mem_cons.mpr absent)
        rw [ih no h]
        simp [val, write, Ne.symm ne]
      · contradiction

#print axioms successors_term
#print axioms termUses_map
#print axioms Same.choose
#print axioms Same.transfer
#print axioms transfer_keeps
end Optimizer.Sir.Execution.Subst

namespace Optimizer.Sir.Execution.Copies
open SSA Dce Mir.Aliases

variable {w : Nat → Nat} {sg : Nat → Bool} {u : FiniteUnit} {d x : Nat} {i : Instruction w}

/-- Signedness is observed by a widening use. A caller with additional
    register kinds can further restrict these edges. -/
def compatible (w : Nat → Nat) (sg : Nat → Bool) (d x : Nat) :=
  w d == w x && sg d == sg x

def candidate (sg : Nat → Bool) : Instruction w → Option Nat
  | .localOp (.ident d x) => if Projected.copyIdent (compatible w sg d x) then some x else none
  | .localOp (.mux d _ x y ..) =>
    if Projected.copyMux x y (compatible w sg d x) then some x else none
  | _ => none

def definition (xs : Code w) (d : Nat) :=
  xs.find? fun i => (info i).dst == some d

def aliases (u : FiniteUnit) : Links Nat :=
  fun d => (definition (instructions u) d).bind (candidate u.code.signed)

theorem candidate_use (dst : (info i).dst = some d) (hit : candidate sg i = some x) :
    x ∈ required i ∧ compatible w sg d x := by
  cases i with
  | localOp op =>
    cases op with
    | ident | mux =>
      simp [info, pureDef] at dst
      simp [candidate, Projected.copy_mux, Projected.copy_ident] at hit
      grind [required, info, pureDef]
    | other => contradiction
  | _ => contradiction

private theorem assigned {v m : Nat} (h : v = m) (sign : Bool) (word : Word v) :
    Value.mk m (castWord m sign word) = Value.mk v word := by
  subst v
  simp [castWord]

theorem candidate_value (four : Bool) (s : Frame w) (dst : (info i).dst = some d)
    (hit : candidate sg i = some x) :
    val (execute four sg i s).2.1 d = val s x := by
  cases i with
  | localOp op =>
    cases op with
    | ident r src =>
      simp [info, pureDef] at dst
      simp [candidate, Projected.copy_ident, compatible] at hit
      obtain ⟨⟨eq, _⟩, rfl⟩ := hit
      subst d
      simp only [val, execute, step, write, ↓reduceDIte]
      exact assigned eq.symm _ _
    | mux r c y n hy hn =>
      simp [info, pureDef] at dst
      simp [candidate, Projected.copy_mux] at hit
      obtain ⟨⟨rfl, _⟩, rfl⟩ := hit
      subst d
      simp only [val, execute, step, write, ↓reduceDIte, mux_same]
      generalize s.regs y = v
      exact (show ∀ {j k : Nat} (e : j = k) (v : Word j),
        Value.mk k (e ▸ v) = Value.mk j v by rintro _ _ rfl _; rfl) hy v
    | other => contradiction
  | _ => contradiction

theorem definition_lookup {xs : Code w} (nd : (written xs).Nodup)
    (m : i ∈ xs) (dst : (info i).dst = some d) : definition xs d = some i := by
  induction xs with
  | nil => contradiction
  | cons j xs ih =>
    simp only [definition, List.find?_cons]
    rcases List.mem_cons.mp m with rfl | tail
    · simp [dst]
    · have ne : (info j).dst ≠ some d := by
        intro eq
        simp only [written, List.filterMap_cons, eq] at nd
        exact (List.nodup_cons.mp nd).1 (List.mem_filterMap.mpr ⟨_, tail, dst⟩)
      simp only [beq_eq_false_iff_ne.mpr ne]
      exact ih (nd.sublist ((List.Sublist.cons j (.refl xs)).filterMap _)) tail

theorem written_unit (u : FiniteUnit) :
    written (instructions u) = u.rows (fun _ b => written b.instructions) := by
  simp only [instructions, written, FiniteUnit.rows, List.filterMap_flatMap]
  apply congrArg (fun f => u.keys.flatMap f)
  funext pc
  cases u.code.blocks pc <;> rfl

theorem lookup (h : Valid u) {i : Instruction u.code.width} (m : i ∈ instructions u)
    (dst : (info i).dst = some d) : aliases u d = candidate u.code.signed i := by
  have nd : (written (instructions u)).Nodup := by
    rw [written_unit]
    exact (List.nodup_append.mp h.unique).2.1
  simp only [aliases, definition_lookup nd m dst, Option.bind_some]

theorem found (edge : aliases u d = some x) :
    ∃ i ∈ instructions u, (info i).dst = some d ∧ candidate u.code.signed i = some x := by
  obtain ⟨i, defn, hit⟩ := Option.bind_eq_some_iff.mp edge
  have e := List.find?_some defn
  exact ⟨i, List.mem_of_find?_eq_some defn, beq_iff_eq.mp e, hit⟩

theorem covered (u : FiniteUnit) : Covers (written (instructions u)) (aliases u) := by
  intro k ne
  obtain ⟨x, h⟩ := Option.ne_none_iff_exists'.mp ne
  obtain ⟨_, mem, dst, _⟩ := found h
  exact List.mem_filterMap.mpr ⟨_, mem, dst⟩

theorem param (h : Valid u) {pc b} (hb : u.code.blocks pc = some b)
    (m : d ∈ b.params) : aliases u d = none := by
  apply Classical.byContradiction
  intro ne
  have inCode := covered u d ne
  rw [written_unit] at inCode
  exact (List.nodup_append.mp h.unique).2.2 _ (FiniteUnit.rows_subset hb
    (fun _ b => b.params) m) _ inCode rfl

#print axioms candidate_use
#print axioms candidate_value
#print axioms lookup
#print axioms covered
#print axioms param
end Optimizer.Sir.Execution.Copies
