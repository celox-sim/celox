import SirLogic
import SirSubstitution

namespace Optimizer.Sir.Execution.Copies
open SSA Dce Mir.Aliases

variable {u : FiniteUnit} {d x pc : Nat} {b : Block u.code.width}
  {xs : Code u.code.width} {a : SSA.Set} {k : Terminator} {i : Instruction u.code.width}

def Ready (u : FiniteUnit) (a : SSA.Set) :=
  ∀ d, a d → ∃ path r, Route (aliases u) d path r ∧ a r

theorem Ready.next (ready : Ready u a) (h : Valid u) (m : i ∈ instructions u)
    (reads : ∀ r ∈ required i, a r) : Ready u (afterDef a i) := by
  rintro v (prev | dst)
  · obtain ⟨path, root, via, old⟩ := ready v prev
    exact ⟨_, _, via, .inl old⟩
  cases e : aliases u v with
  | none => exact ⟨_, _, .stop e, .inr dst⟩
  | some src =>
    have hit := (lookup h m dst).symm.trans e
    obtain ⟨_, _, tail, old⟩ := ready src (reads _ (candidate_use dst hit).1)
    exact ⟨_, _, .step e tail, .inl old⟩

theorem Ready.body (ready : Ready u a) (h : Valid u) (sub : xs ⊆ instructions u)
    (uses : defined k xs a) : Ready u (after a xs) := by
  induction xs generalizing a with
  | nil => rw [after_nil]; exact ready
  | cons i xs ih =>
    rw [after_cons]
    exact ih (ready.next h (sub List.mem_cons_self) uses.1)
      (fun _ m => sub (List.mem_cons_of_mem i m)) uses.2

theorem Ready.enter (ready : Ready u (prior u pc)) (h : Valid u)
    (hb : u.code.blocks pc = some b) : Ready u (available u pc b.params) := by
  rintro r (arg | before)
  · exact ⟨_, _, .stop (param h hb arg), .inl arg⟩
  obtain ⟨_, _, route, root⟩ := ready r before
  exact ⟨_, _, route, .inr root⟩

/-- Induct on a finite path to the use. Any definition in a strict
    dominator has an earlier visit on that path, even on a back edge. -/
theorem ready_prior (h : Valid u) {pc b} (hb : u.code.blocks pc = some b)
    {path} (p : Path u.code.entry (edges u) pc path) : Ready u (prior u pc) := by
  rintro v ⟨src, c, hc, _, dom, used⟩
  obtain ⟨earlier, visit, _, shorter⟩ := p.prefixPath (dom _ p)
  have pre := (ready_prior h hc visit).enter h hc
  have out := pre.body h (FiniteUnit.rows_subset hc (fun _ b => b.instructions)) (h.uses _ _ hc)
  obtain ⟨_, _, route, root⟩ := out v (used.imp_left Or.inl)
  exact ⟨_, _, route, h.earlier hc hb dom root⟩
termination_by path.length

theorem prior_ready (h : Valid u) (hb : u.code.blocks pc = some b) :
    Ready u (prior u pc) := by
  obtain ⟨_, visit⟩ := h.reachable _ (u.covers _ _ hb)
  exact ready_prior h hb visit

theorem forest (h : Valid u) : Forest (aliases u) := by
  intro v
  by_cases endAt : aliases u v = none
  · exact ⟨_, _, .stop endAt⟩
  have mem := covered u v endAt
  rw [written_unit] at mem
  obtain ⟨pc, _, m⟩ := List.mem_flatMap.mp mem
  cases hb : u.code.blocks pc with
  | none => simp [hb] at m
  | some b =>
    have atEnd := ((prior_ready h hb).enter h hb).body h
      (FiniteUnit.rows_subset hb (fun _ b => b.instructions)) (h.uses _ _ hb)
    obtain ⟨_, _, via, _⟩ := atEnd v (.inr (by simpa [hb] using m))
    exact ⟨_, _, via⟩

/-- A proof bound for the Rust loop. It cannot exhaust the number of
    definitions and then find another alias, or hit the self-edge guard. -/
theorem walk_eq {path fuel} (via : Route (aliases u) d path x) (size : path.length ≤ fuel) :
    Projected.aliasWalk (aliases u) fuel d = x := by
  induction via generalizing fuel with
  | stop endAt => cases fuel <;> simp [Projected.aliasWalk, endAt]
  | @step d v path r edge tail ih =>
    have ne : v ≠ d := by
      intro eq
      subst v
      have bad := ((Route.step edge tail).unique tail).1
      have lengths := congrArg List.length bad
      simp at lengths
    cases fuel with
    | zero => contradiction
    | succ n =>
      simp only [Projected.aliasWalk, edge, Projected.stop_alias, ne, ↓reduceIte]
      exact ih (Nat.le_of_succ_le_succ size)

def root (u : FiniteUnit) := Projected.aliasWalk (aliases u) (written (instructions u)).length

theorem resolves (h : Valid u) : Resolves (aliases u) (root u) := by
  intro r
  obtain ⟨path, x, via⟩ := forest h r
  refine ⟨path, ?_⟩
  rw [root, walk_eq via (route_fits (covered u) via)]
  exact via

theorem typed {path} (via : Route (aliases u) d path x) :
    u.code.width x = u.code.width d ∧ u.code.signed x = u.code.signed d := by
  induction via with
  | stop => exact ⟨rfl, rfl⟩
  | step edge _ ih =>
    obtain ⟨_, _, dst, eq⟩ := found edge
    have same := (candidate_use dst eq).2
    simp only [compatible, Bool.and_eq_true, beq_iff_eq] at same
    exact ⟨ih.1.trans same.1.symm, ih.2.trans same.2.symm⟩

def subst (h : Valid u) : Subst u.code.width u.code.signed where
  name := root u
  width r := by obtain ⟨_, route⟩ := resolves h r; exact (typed route).1
  sign r := by obtain ⟨_, route⟩ := resolves h r; exact (typed route).2

theorem Ready.ends (ready : Ready u a) (h : Valid u) (m : a d) : a ((subst h).name d) := by
  obtain ⟨_, via⟩ := resolves h d
  obtain ⟨_, _, alt, root⟩ := ready d m
  rw [(alt.unique via).2] at root
  exact root

#print axioms Ready.next
#print axioms prior_ready
#print axioms forest
#print axioms walk_eq
#print axioms resolves
#print axioms typed
#print axioms Ready.ends
end Optimizer.Sir.Execution.Copies

namespace Optimizer.Sir.Execution
open SSA Dce

namespace Copies
variable {u : FiniteUnit} {d pc : Nat} {b : Block u.code.width} {h : Valid u}
  {xs : Code u.code.width} {a : SSA.Set} {k : Terminator} {i : Instruction u.code.width}
  {s : Frame u.code.width} {four : Bool}

def Explicit (u : FiniteUnit) := ∀ i ∈ instructions u, (info i).readsAll = false

theorem advance (read : Explicit u) (scope : Scoped k (i::xs) a) (ready : Ready u a)
    (eq : (subst h).Same a s) (m : i ∈ instructions u) (four : Bool) :
    (subst h).Same (afterDef a i) (execute four u.code.signed i s).2.1 := by
  have prev (r : Nat) (mem : a r) := keeps four u.code.signed s i (read i m) (scope.fresh_head mem)
  rintro r (old | dst)
  · rw [prev _ (ready.ends h old), prev _ old, eq _ old]
  cases edge : aliases u r with
  | none =>
    have self : (subst h).name r = r := (resolves h).fixed edge
    rw [self]
  | some x =>
    have hit := (lookup h m dst).symm.trans edge
    have input := scope.uses.1 _ (candidate_use dst hit).1
    have link : (subst h).name r = (subst h).name x := (resolves h).edge edge
    rw [link, prev _ (ready.ends h input), eq _ input, candidate_value four s dst hit]

theorem same_body (read : Explicit u) (scope : Scoped k xs a) (ready : Ready u a)
    (eq : (subst h).Same a s) (sub : xs ⊆ instructions u) (four : Bool) :
    body four u.code.signed (xs.map (subst h).inst) s = body four u.code.signed xs s ∧
    (let out := body four u.code.signed xs s
     out.2.2 = none → (subst h).Same (after a xs) out.2.1) := by
  induction xs generalizing a s with
  | nil => rw [after_nil]; exact ⟨rfl, fun _ => eq⟩
  | cons i xs ih =>
    have m := sub List.mem_cons_self
    obtain ⟨same, final⟩ := ih scope.tail (ready.next h m scope.uses.1)
      (advance read scope ready eq m four) (fun _ x => sub (List.mem_cons_of_mem i x))
    simp only [List.map_cons, body, eq.execute i scope.uses.1, after_cons]
    generalize he : execute four u.code.signed i s = step at *
    obtain ⟨events, t, status⟩ := step
    cases status with
    | some => exact ⟨rfl, by simp⟩
    | none =>
      simp only at same final ⊢
      rw [same]
      exact ⟨rfl, final⟩

theorem enter (hb : u.code.blocks pc = some b) (eq : (subst h).Same (prior u pc) s) :
    (subst h).Same (available u pc b.params) s := by
  rintro r (arg | before)
  · have self : (subst h).name r = r := (resolves h).fixed (param h hb arg)
    rw [self]
  · exact eq _ before

theorem incoming (hb : u.code.blocks pc = some b) {e : Edge} {t : Block u.code.width}
    (ht : u.code.blocks e.target = some t) (he : e ∈ successors b.term)
    (eq : (subst h).Same (after (available u pc b.params) b.instructions) s)
    {out : Frame u.code.width} (tr : transfer s t.params e.args s = some out) :
    (subst h).Same (prior u e.target) out := by
  have step : e.target ∈ edges u pc := by
    simp only [edges, hb, Option.map_some, Option.getD_some]
    exact List.mem_map_of_mem he
  intro r m
  rw [Subst.transfer_keeps (h.fresh_params ht ((prior_ready h ht).ends h m)) tr,
      Subst.transfer_keeps (h.fresh_params ht m) tr, eq _ (across hb step m)]

#print axioms advance
#print axioms same_body
#print axioms incoming
end Copies
end Optimizer.Sir.Execution

namespace Optimizer.Sir.Execution.Copies
open SSA Dce

variable {u : FiniteUnit} {pc : Nat} {b : Block u.code.width} {a : SSA.Set}
  {xs : Code u.code.width} {k : Terminator} {h : Valid u}

def transform (h : Valid u) : ExecutionUnit :=
  { u.code with blocks := fun pc => (u.code.blocks pc).map (subst h).block }

theorem well_formed (h : Valid u) : validCFG (transform h) := by
  apply FiniteUnit.valid_of_blocks
  · obtain ⟨b, hb⟩ := u.entry_block
    exact ⟨(subst h).block b, by simp [transform, hb]⟩
  intro pc b hb e he
  simp only [transform, Option.map_eq_some_iff] at hb
  obtain ⟨orig, ho, rfl⟩ := hb
  change e ∈ successors ((subst h).term orig.term) at he
  rw [Subst.successors_term] at he
  obtain ⟨t, ht, rfl⟩ := List.mem_map.mp he
  obtain ⟨c, hc, fit⟩ := FiniteUnit.target_block ho ht
  refine ⟨(subst h).block c, ?_, ?_⟩
  · simp [Subst.edge, transform, hc]
  · change c.params.map u.code.width = (t.args.map (subst h).name).map u.code.width
    simp [fit, List.map_map, Function.comp_def, Subst.width]

def apply (h : Valid u) : FiniteUnit where
  code := transform h
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨_, ho, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers _ _ ho
  valid := well_formed h

theorem same_edges (h : Valid u) : edges (apply h) = edges u := by
  funext pc
  simp only [edges, apply, transform]
  cases u.code.blocks pc <;>
    simp [Subst.block, Subst.successors_term, List.map_map, Function.comp_def, Subst.edge]

theorem same_sites (h : Valid u) : sites (apply h) = sites u := by
  simp only [sites, FiniteUnit.rows, apply, transform]
  congr 1 <;> apply congrArg (fun f => u.keys.flatMap f) <;> funext pc <;>
    cases u.code.blocks pc <;> simp [Subst.block, Subst.written_map]

theorem same_available (h : Valid u) (pc : Nat) (ps : List Nat) :
    available (apply h) pc ps = available u pc ps := by
  funext r
  apply propext
  simp only [available, dominates, same_edges]
  simp only [apply, transform, Option.map_eq_some_iff]
  constructor
  · rintro (arg | ⟨src, _, ⟨b, hb, rfl⟩, ne, dom, mem⟩)
    · exact .inl arg
    · exact .inr ⟨_, _, hb, ne, dom, by simpa [Subst.block, Subst.written_map] using mem⟩
  · rintro (arg | ⟨src, b, hb, ne, dom, mem⟩)
    · exact .inl arg
    · exact .inr ⟨_, _, ⟨b, hb, rfl⟩, ne, dom, by simpa [Subst.block, Subst.written_map] using mem⟩

theorem all_uses (h : Valid u) (uses : defined k xs a) (ready : Ready u a)
    (sub : xs ⊆ instructions u) : defined ((subst h).term k) (xs.map (subst h).inst) a := by
  induction xs generalizing a with
  | nil =>
    intro r m
    rw [Subst.termUses_map] at m
    obtain ⟨x, hx, rfl⟩ := List.mem_map.mp m
    exact ready.ends h (uses x hx)
  | cons i xs ih =>
    constructor
    · intro r m
      rw [Subst.uses] at m
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp m
      exact ready.ends h (uses.1 _ hx)
    · rw [Subst.dst]
      exact ih uses.2 (ready.next h (sub List.mem_cons_self) uses.1)
        (fun _ m => sub (List.mem_cons_of_mem i m))

theorem valid (h : Valid u) : Valid (apply h) := by
  constructor
  · rw [same_edges]; exact h.reachable
  · rw [same_sites]; exact h.unique
  · intro pc b hb
    simp only [apply, transform, Option.map_eq_some_iff] at hb
    obtain ⟨orig, ho, rfl⟩ := hb
    rw [same_available]
    simpa only [Subst.block] using all_uses h (h.uses _ _ ho) ((prior_ready h ho).enter h ho)
      (FiniteUnit.rows_subset ho (fun _ b => b.instructions))

#print axioms well_formed
#print axioms same_edges
#print axioms same_sites
#print axioms valid
end Optimizer.Sir.Execution.Copies

/- Local constant facts. These describe the value a register actually
   receives, including narrow two-state loads and immediates. -/
namespace Optimizer.Sir.Execution.Known
open Dce
variable {w : Nat → Nat} {sg : Nat → Bool} {four : Bool} {r d : Nat} {s : Frame w}

inductive Fact where
  | unknown | unmasked | constant (n : Nat)
  deriving DecidableEq

abbrev Env := Nat → Fact

def Fact.holds (f : Fact) {n} (x : Word n) : Prop :=
  match f with
  | .unknown => True
  | .unmasked => x.mask = 0
  | .constant v => x.mask = 0 ∧ x.payload.toNat = v

def Holds (env : Env) (s : Frame w) := ∀ r, (env r).holds (s.regs r)

def Fact.known : Fact → Bool
  | .unknown => false
  | _ => true

theorem unmasked {env : Env} (h : Holds env s) (k : (env r).known) :
    (s.regs r).mask = 0 := by
  have v := h r
  cases he : env r <;> simp_all [Fact.known, Fact.holds]

def facts {env : Env} (h : Holds env s) (r : Nat) : Logic.Facts (s.regs r) where
  zero := decide (env r = .constant 0)
  one := decide (env r = .constant 1)
  zero_ok := by
    intro z
    have v := h r
    rw [of_decide_eq_true z] at v
    change _ = _ ∧ _ = _ at v
    have p : (s.regs r).payload = 0 := BitVec.eq_of_toNat_eq v.2
    simp [Logic.isZero, p, v.1]
  one_ok := by
    intro z
    have v := h r
    rw [of_decide_eq_true z] at v
    change _ = _ ∧ _ = _ at v
    simp [Logic.isOne, v.1, v.2]

def derive (four : Bool) (env : Env) : Instruction w → Fact
  | .imm _ x =>
    if four && x.mask != 0 then .unknown else .constant x.payload.toNat
  | .load d .. => if !four && w d ≤ 64 then .unmasked else .unknown
  | .localOp (.ident d x) => if w x == w d then env x else .unknown
  | .localOp (.mux _ c x y ..) =>
    if (env c).known && (env x).known && (env y).known then .unmasked else .unknown
  | _ => .unknown

def advance (four : Bool) (env : Env) (i : Instruction w) : Env := fun r =>
  if (info i).readsAll then .unknown
  else if (info i).dst == some r then derive four env i else env r

private theorem same {m n : Nat} {f : Fact} {x : Word m}
    (eq : m = n) (h : f.holds x) (sign : Bool) : f.holds (castWord n sign x) := by
  subst n; simpa [castWord] using h

private theorem cast_mask {m n : Nat} {x : Word m} (e : m = n) (h : x.mask = 0) :
    (e ▸ x : Word n).mask = 0 := by subst m; exact h

theorem produces {env : Env} (h : Holds env s) (i : Instruction w) (dst : (info i).dst = some d)
    (sg : Nat → Bool) (four : Bool) : (derive four env i).holds ((execute four sg i s).2.1.regs d) := by
  cases i with
  | imm a x =>
    simp [info, pureDef] at dst
    subst d
    cases four <;> simp [derive, execute, write, Fact.holds]
    split <;> first | trivial | grind only
  | load a obj k =>
    simp [info, pureDef] at dst
    subst d
    cases four <;> simp [derive, execute, write, Fact.holds]
    split <;> first | trivial | grind only
  | localOp op =>
    cases op with
    | ident a x =>
      simp [info, pureDef] at dst
      subst d
      simp only [derive, execute, step, write, ↓reduceDIte, beq_iff_eq]
      split
      · exact same (by assumption) (h x) _
      · trivial
    | mux a c x y hx hy =>
      simp [info, pureDef] at dst
      subst d
      simp only [derive, execute, step, write, ↓reduceDIte, Bool.and_eq_true]
      split
      · next guard =>
        have ex := cast_mask hx (unmasked h guard.1.2)
        have ey := cast_mask hy (unmasked h guard.2)
        simp [Fact.holds, mux, unmasked h guard.1.1]
        split <;> assumption
      · trivial
    | other => trivial
  | _ => trivial

theorem next {env : Env} (h : Holds env s) (i : Instruction w) (sg : Nat → Bool) (four : Bool) :
    Holds (advance four env i) (execute four sg i s).2.1 := by
  intro x
  simp only [advance, beq_iff_eq]
  split
  · trivial
  · rename_i clear
    split
    · exact produces h _ (by assumption) sg four
    · rename_i fresh
      have e := keeps four sg s i (Bool.eq_false_iff.mpr clear) fresh
      rw [Subst.value_congr (fun y => (env x).holds y) e]
      exact h x

#print axioms unmasked
#print axioms produces
#print axioms next
end Optimizer.Sir.Execution.Known
