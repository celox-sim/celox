import Projected
import SirSimulation
import Worklist

/- Removing unreachable blocks in the SIR control-flow pass. The domain
   lists every allocated block. No acyclicity or bound on execution. -/
namespace Optimizer.Sir.Execution

structure FiniteUnit where
  code : ExecutionUnit
  keys : List Nat
  covers : ∀ pc b, code.blocks pc = some b → pc ∈ keys
  valid : validCFG code

namespace FiniteUnit

def rows {α : Type} (u : FiniteUnit) (f : Nat → Block u.code.width → List α) : List α :=
  u.keys.flatMap fun pc => ((u.code.blocks pc).map (f pc)).getD []

theorem rows_subset {u : FiniteUnit} {pc b} (hb : u.code.blocks pc = some b)
    {α : Type} (f : Nat → Block u.code.width → List α) :
    f pc b ⊆ u.rows f := by
  intro a ha
  exact List.mem_flatMap.mpr ⟨pc, u.covers pc b hb, by simpa [hb]⟩

theorem entry_block (u : FiniteUnit) :
    ∃ b, u.code.blocks u.code.entry = some b := by
  obtain ⟨_, term, he⟩ := u.valid.1
  simp only [layout, Option.map_eq_some_iff, Prod.mk.injEq] at he
  obtain ⟨b, hb, _⟩ := he
  exact ⟨_, hb⟩

theorem target_block {u : FiniteUnit} {pc b} (hb : u.code.blocks pc = some b)
    {e : Edge} (he : e ∈ successors b.term) :
    ∃ t, u.code.blocks e.target = some t ∧ t.params.map u.code.width = e.args.map u.code.width := by
  obtain ⟨ps, term, ht, eq⟩ := u.valid.2 pc b.params b.term (by simp [layout, hb]) e he
  simp only [layout, Option.map_eq_some_iff, Prod.mk.injEq] at ht
  obtain ⟨t, ht, rfl, _⟩ := ht
  exact ⟨_, ht, eq⟩

theorem valid_of_blocks (u : ExecutionUnit)
    (entry : ∃ b, u.blocks u.entry = some b)
    (edges : ∀ pc b, u.blocks pc = some b → ∀ e ∈ successors b.term,
      ∃ t, u.blocks e.target = some t ∧ t.params.map u.width = e.args.map u.width) :
    validCFG u := by
  obtain ⟨b, hb⟩ := entry
  refine ⟨⟨b.params, b.term, by simp [layout, hb]⟩, ?_⟩
  intro pc ps term h
  simp only [layout, Option.map_eq_some_iff, Prod.mk.injEq] at h
  obtain ⟨b, hb, rfl, rfl⟩ := h
  intro e he
  obtain ⟨t, ht, eq⟩ := edges pc b hb e he
  exact ⟨t.params, t.term, by simp [layout, ht], eq⟩

end FiniteUnit

theorem choose_mem {width : Nat → Nat} {term : Terminator} {s : Frame width} {e : Edge}
    (h : choose term s = .inl e) : e ∈ successors term := by
  cases term with
  | ret | error => contradiction
  | jump => cases h; simp [successors]
  | branch =>
    simp only [choose, Sum.inl.injEq] at h
    subst e
    split <;> simp [successors]
  | switch r cases fallback =>
    simp only [choose, Sum.inl.injEq] at h
    subst e
    cases hx : cases.find? (fun c => c.1 == (s.regs r).payload.toNat) with
    | none => exact List.mem_cons_self
    | some x =>
      exact List.mem_cons_of_mem _ (List.mem_map.mpr ⟨x, List.mem_of_find?_eq_some hx, rfl⟩)

namespace Reachable
open Worklist

def targets : Terminator → List Nat
  | .jump e => [e.target]
  | .branch _ yes no => [yes.target, no.target]
  | .switch _ cases fallback => cases.map Prod.snd ++ [fallback]
  | .ret | .error _ => []

theorem targets_mem (term : Terminator) (pc : Nat) :
    pc ∈ targets term ↔ ∃ e ∈ successors term, e.target = pc := by
  cases term <;> simp [targets, successors, eq_comm, or_comm, or_and_right, exists_or]
  apply or_congr Iff.rfl
  constructor
  · rintro ⟨a, h⟩
    exact ⟨_, ⟨a, pc, h, rfl⟩, rfl⟩
  · rintro ⟨_, ⟨a, b, h, rfl⟩, rfl⟩
    exact ⟨a, h⟩

def graph (u : FiniteUnit) : Graph Nat := u.rows fun pc b => [(pc, targets b.term)]
def reachable (u : FiniteUnit) := mark .onPop (graph u) [u.code.entry]

theorem entry (u : FiniteUnit) : u.code.entry ∈ reachable u :=
  (mark_spec .onPop (graph u) [u.code.entry]).1 List.mem_cons_self

theorem successor {u : FiniteUnit} {pc b} (live : pc ∈ reachable u)
    (hb : u.code.blocks pc = some b) {e} (he : e ∈ successors b.term) :
    e.target ∈ reachable u := by
  have member : (pc, targets b.term) ∈ graph u :=
    FiniteUnit.rows_subset hb (fun pc b => [(pc, targets b.term)]) List.mem_cons_self
  exact (mark_spec .onPop (graph u) [u.code.entry]).2.1.row member live
    ((targets_mem _ _).mpr ⟨e, he, rfl⟩)

def retain (u : FiniteUnit) (pc : Nat) := !Projected.dropBlock (decide (pc ∈ reachable u))

@[simp] theorem retain_iff (u : FiniteUnit) (pc : Nat) : retain u pc ↔ pc ∈ reachable u := by
  simp [retain, Projected.dropBlock_eq]

def prune (u : FiniteUnit) : ExecutionUnit :=
  { u.code with blocks := fun pc => if retain u pc then u.code.blocks pc else none }

def apply (u : FiniteUnit) : FiniteUnit where
  code := prune u
  keys := u.keys.filter (retain u)
  covers := by
    intro pc b hb
    simp only [prune, retain_iff] at hb
    split at hb
    · simp [u.covers pc b hb, *]
    · contradiction
  valid := by
    apply FiniteUnit.valid_of_blocks
    · obtain ⟨b, hb⟩ := u.entry_block
      exact ⟨b, by simp [prune, entry, hb]⟩
    intro pc b hb e he
    simp only [prune, retain_iff] at hb
    split at hb
    · rename_i live
      obtain ⟨t, ht, eq⟩ := FiniteUnit.target_block hb he
      exact ⟨t, by simp [prune, successor live hb he, ht], eq⟩
    · contradiction

theorem unit_sound (u : FiniteUnit) (four : Bool) :
    Related (lower four u.code) (lower four (prune u)) := by
  refine ⟨fun pc s pc' t => pc = pc' ∧ pc ∈ reachable u ∧ s = t,
    by simp [lower, signature, prune, entry],
    by rintro _ _ rfl _; exact ⟨rfl, entry u, rfl⟩, ?_⟩
  rintro pc s _ _ ⟨rfl, live, rfl⟩
  simp only [lower, prune, retain_iff, if_pos live]
  cases hb : u.code.blocks pc with
  | none => exact ⟨rfl, .exit _ rfl⟩
  | some b =>
    refine ⟨rfl, ?_⟩
    simp only
    cases (body four u.code.signed b.instructions s).2.2
    case some => exact .exit _ rfl
    simp only [finish]
    cases hc : choose b.term (body four u.code.signed b.instructions s).2.1 with
    | inr => exact .exit _ rfl
    | inl e =>
      have next := successor live hb (choose_mem hc)
      simp only [retain_iff, if_pos next]
      split
      · exact .go ⟨rfl, next, rfl⟩
      · exact .exit _ rfl

theorem sound {View : Type} (four : Bool) (view : Memory → View) (p : Roots FiniteUnit) :
    Equivalent four view (p.map FiniteUnit.code) (p.map (fun u => (apply u).code)) :=
  equivalent_of_units p _ _ four view (fun u => unit_sound u four)

#print axioms apply
#print axioms sound

end Reachable

theorem FiniteUnit.mem_rows {u : FiniteUnit} {α : Type}
    {f : Nat → Block u.code.width → List α} {x : α} :
    x ∈ u.rows f ↔ ∃ i b, u.code.blocks i = some b ∧ x ∈ f i b := by
  constructor
  · intro m
    obtain ⟨i, _, hit⟩ := List.mem_flatMap.mp m
    cases hb : u.code.blocks i with
    | none => simp [hb] at hit
    | some b => exact ⟨_, _, hb, by simpa [hb] using hit⟩
  · rintro ⟨i,b,hb,m⟩
    exact FiniteUnit.rows_subset hb f m

#print axioms FiniteUnit.mem_rows
end Optimizer.Sir.Execution

/- The local contract of remove_dead_definitions. A deleted definition
   may change a private register, but cannot produce an event, stop a
   caller, or change memory. Effects are retained even with a dead result. -/
namespace Optimizer.Sir.Execution.Dce

abbrev Live := Nat → Bool

structure Info where
  dst : Option Nat
  uses : List Nat
  effects : Bool
  -- A synthetic extract region can contain a function of the entire frame.
  readsAll : Bool := false

def pureDef (dst : Nat) (uses : List Nat) : Info :=
  { dst := some dst, uses, effects := false }

def effect (dst : Option Nat) (uses : List Nat) : Info :=
  { dst, uses, effects := true }

variable {width : Nat → Nat}

def info : Instruction width → Info
  | .localOp (.mux d c y n _ _) => pureDef d [c, y, n]
  | .localOp (.ident d x) => pureDef d [x]
  | .localOp (.other (.chain d x ..)) | .localOp (.other (.masked d x ..)) => pureDef d [x]
  | .localOp (.other (.region _)) => { effect none [] with readsAll := true }
  | .normalizeConditional d c x _ => pureDef d [x, c]
  | .imm d _ | .load d .. => pureDef d []
  | .store _ _ _ x _ | .observedStore _ _ _ x .. => effect none [x]
  | .commit .. => effect none []
  | .runtimeEvent _ args => effect none args
  | .pureOp d args _ => pureDef d args
  | .effect dst args _ => effect dst args

def Info.keep (live : Live) (i : Info) : Bool :=
  Projected.sirKeep i.effects (i.dst.map live)

structure Covered (live : Live) (i : Info) : Prop where
  uses : i.keep live → ∀ r ∈ i.uses, live r
  all : i.readsAll → ∀ r, live r

structure Agree (live : Live) (s t : Frame width) : Prop where
  world : s.world = t.world
  regs : ∀ r, live r → s.regs r = t.regs r

variable {live : Live} {s t : Frame width}

theorem Agree.write (h : Agree live s t) (d : Nat) (x : Word (width d)) :
    Agree live (Sir.write id s d x) (Sir.write id t d x) := by
  exact ⟨h.world, fun r hr => by simp [Sir.write, h.regs r hr]⟩

theorem Agree.dead (h : Agree live s t) (d : Nat) (x : Word (width d)) (hd : ¬live d) :
    Agree live (Sir.write id s d x) t := by
  refine ⟨h.world, ?_⟩
  intro r hr
  have ne : d ≠ r := fun eq => hd (eq ▸ hr)
  simp [Sir.write, ne, h.regs r hr]

theorem Agree.full (h : Agree live s t) (all : ∀ r, live r) : s = t := by
  have e := funext (fun r => h.regs r (all r))
  have m := h.world
  cases s
  cases t
  simp_all only

def Match (live : Live) (a b : Outcome width) :=
  a.1 = b.1 ∧ Agree live a.2.1 b.2.1 ∧ a.2.2 = b.2.2

theorem Agree.respond (h : Agree live s t) {dst : Option Nat} (out : Response width dst) :
    Match live (Execution.respond s out) (Execution.respond t out) := by
  have hs : Agree live {s with world := out.world} {t with world := out.world} :=
    ⟨rfl, h.regs⟩
  cases dst with
  | none => exact ⟨rfl, hs, rfl⟩
  | some d => exact ⟨rfl, hs.write d _, rfl⟩

private theorem args_same {args : List Nat} (h : ∀ r ∈ args, s.regs r = t.regs r) :
    operands s args = operands t args :=
  List.map_congr_left fun r hr => by simp [h r hr]

theorem execute_kept (four : Bool) (signed : Nat → Bool) (i : Instruction width)
    (hs : Agree live s t) (cov : Covered live (info i)) (keep : (info i).keep live) :
    Match live (execute four signed i s) (execute four signed i t) := by
  have reads := fun r h => hs.regs r (cov.uses keep r h)
  cases i with
  | runtimeEvent _ args => simp only [execute, args_same (args := args) reads]; exact ⟨rfl, hs, rfl⟩
  | effect _ args =>
    simp only [execute, hs.world, args_same (args := args) reads]
    exact hs.respond _
  | pureOp _ args =>
    simp only [execute, hs.world, args_same (args := args) reads]
    exact ⟨rfl, hs.write _ _, rfl⟩
  | store _ _ _ src | observedStore _ _ _ src =>
    simp only [execute, hs.world, reads src List.mem_cons_self]
    exact ⟨rfl, ⟨rfl, hs.regs⟩, rfl⟩
  | commit =>
    simp only [execute, hs.world]
    exact ⟨rfl, ⟨rfl, hs.regs⟩, rfl⟩
  | imm => exact ⟨rfl, hs.write _ _, rfl⟩
  | load =>
    simp only [execute, hs.world]
    exact ⟨rfl, hs.write _ _, rfl⟩
  | normalizeConditional d c x =>
    simp only [execute, reads x List.mem_cons_self, reads c (by simp [info, pureDef])]
    exact ⟨rfl, hs.write _ _, rfl⟩
  | localOp op =>
    cases op with
    | mux d c y n =>
      simp only [execute, step, reads c List.mem_cons_self,
        reads y (by simp [info, pureDef]), reads n (by simp [info, pureDef])]
      exact ⟨rfl, hs.write _ _, rfl⟩
    | ident d x =>
      simp only [execute, step, reads x List.mem_cons_self]
      exact ⟨rfl, hs.write _ _, rfl⟩
    | other extra =>
      cases extra with
      | chain d x | masked d x =>
        simp only [execute, step, extraStep, reads x List.mem_cons_self]
        exact ⟨rfl, hs.write _ _, rfl⟩
      | region a =>
        rw [hs.full (cov.all rfl)]
        exact ⟨rfl, ⟨rfl, fun _ _ => rfl⟩, rfl⟩

theorem execute_removed (four : Bool) (signed : Nat → Bool) (i : Instruction width)
    (hs : Agree live s t) (drop : ¬(info i).keep live) :
    Match live (execute four signed i s) ([], t, none) := by
  cases i with
  | store | observedStore | commit | runtimeEvent => exact False.elim (drop rfl)
  | effect dst => cases dst <;> exact False.elim (drop rfl)
  | localOp op =>
    cases op with
    | other extra =>
      cases extra with
      | region => exact False.elim (drop rfl)
      | _ => exact ⟨rfl, hs.dead _ _ drop, rfl⟩
    | _ => exact ⟨rfl, hs.dead _ _ drop, rfl⟩
  | _ => exact ⟨rfl, hs.dead _ _ drop, rfl⟩

def sweep (live : Live) (code : List (Instruction width)) :=
  code.filter (fun i => (info i).keep live)

theorem body_sound (four : Bool) (signed : Nat → Bool) (code : List (Instruction width))
    (hs : Agree live s t) (cov : ∀ i ∈ code, Covered live (info i)) :
    Match live (body four signed code s) (body four signed (sweep live code) t) := by
  induction code generalizing s t with
  | nil => exact ⟨rfl, hs, rfl⟩
  | cons i code ih =>
    have tail := fun {s t} (h : Agree live s t) =>
      ih h (fun j hj => cov j (List.mem_cons_of_mem _ hj))
    by_cases keep : (info i).keep live
    · obtain ⟨events, next, stop⟩ := execute_kept four signed i hs (cov i List.mem_cons_self) keep
      obtain ⟨es, final, result⟩ := tail next
      simp only [sweep, List.filter_cons, keep, ↓reduceIte, body, events, stop]
      cases (execute four signed i t).2.2 with
      | some => exact ⟨rfl, next, rfl⟩
      | none => exact ⟨congrArg ((execute four signed i t).1 ++ ·) es, final, result⟩
    · obtain ⟨events, next, stop⟩ := execute_removed four signed i hs keep
      simp only [sweep, List.filter_cons, keep, body, events, stop, List.nil_append]
      exact tail next

#print axioms body_sound

end Optimizer.Sir.Execution.Dce

/- Remove the same positions in a parameter vector and each incoming
   argument vector. Rust visits recorded indices in reverse order. -/
namespace Optimizer.Sir.Execution.Dce

def dead (live : Live) : List Nat → List Nat
  | [] => []
  | p :: ps =>
    let rest := (dead live ps).map Nat.succ
    if live p then rest else 0 :: rest

def remove (positions : List Nat) (xs : List Nat) :=
  positions.foldr (fun i ys => ys.eraseIdx i) xs

def filterArgs (live : Live) : List Nat → List Nat → List Nat
  | p :: ps, a :: args =>
    if live p then a :: filterArgs live ps args else filterArgs live ps args
  | _, _ => []

private theorem remove_succ (indices : List Nat) (a : Nat) (args : List Nat) :
    remove (indices.map Nat.succ) (a :: args) = a :: remove indices args := by
  induction indices with
  | nil => rfl
  | cons i indices ih =>
    change (remove (indices.map Nat.succ) (a :: args)).eraseIdx (i+1) = _
    rw [ih]
    rfl

theorem remove_args (live : Live) (params args : List Nat)
    (len : params.length = args.length) :
    remove (dead live params) args = filterArgs live params args := by
  induction params generalizing args with
  | nil => cases args <;> simp_all [dead, remove, filterArgs]
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons a args =>
      have same := ih args (Nat.succ.inj len)
      cases h : live p
      · change remove (dead live (p :: ps)) (a :: args) = _
        simp only [dead, h, Bool.false_eq_true, ↓reduceIte, filterArgs]
        change (remove ((dead live ps).map Nat.succ) (a :: args)).eraseIdx 0 = _
        rw [remove_succ, same]
        rfl
      · simp only [dead, h, ↓reduceIte, filterArgs, remove_succ, same]

theorem remove_params (live : Live) (ps : List Nat) :
    remove (dead live ps) ps = ps.filter live := by
  rw [remove_args live ps ps rfl]
  induction ps with
  | nil => rfl
  | cons p ps ih => simp [filterArgs, List.filter_cons, ih]

variable {width : Nat → Nat} {live : Live} {ps args : List Nat}

theorem remove_widths (live : Live) (fit : ps.map width = args.map width) :
    (remove (dead live ps) ps).map width = (remove (dead live ps) args).map width := by
  have len : ps.length = args.length := by simpa using congrArg List.length fit
  rw [remove_params, remove_args live ps args len]
  induction ps generalizing args with
  | nil => cases args <;> simp_all [filterArgs]
  | cons p ps ih =>
    cases args with
    | nil => contradiction
    | cons a args =>
      obtain ⟨eq, rest⟩ := List.cons.inj fit
      cases h : live p <;>
        simp [filterArgs, h, eq, ih rest (Nat.succ.inj len)]

def Linked (live : Live) (ps args : List Nat) :=
  ∀ p a, (p, a) ∈ ps.zip args → live p → live a

/-- On a back edge, later arguments must read the original snapshot even
    if an earlier transfer has already written that register. -/
theorem transfer_sound {s t l r : Frame width} (hs : Agree live s t) (acc : Agree live l r)
    (fit : ps.map width = args.map width) (links : Linked live ps args) :
    ∃ x y, transfer s ps args l = some x ∧
      transfer t (remove (dead live ps) ps) (remove (dead live ps) args) r = some y ∧
      Agree live x y := by
  have len : ps.length = args.length := by simpa using congrArg List.length fit
  rw [remove_params, remove_args live ps args len]
  clear len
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
      have linked : Linked live ps args :=
        fun i j h => links i j (List.mem_cons_of_mem _ h)
      by_cases hp : live p
      · have ha := hs.regs a (links p a List.mem_cons_self hp)
        simp only [transfer, eq.symm, ↓reduceDIte, List.filter_cons, hp, ↓reduceIte,
          filterArgs, ha]
        exact ih (acc.write _ _) rest linked
      · simp only [transfer, eq.symm, ↓reduceDIte, List.filter_cons, hp, filterArgs]
        exact ih (acc.dead _ _ hp) rest linked

#print axioms remove_args
#print axioms remove_widths
#print axioms transfer_sound

end Optimizer.Sir.Execution.Dce

namespace Optimizer.Sir.Execution.Dce
open Worklist

open Projected (controlUses)

def instructions (u : FiniteUnit) := u.rows fun _ b => b.instructions

def seeds (u : FiniteUnit) :=
  ((instructions u).flatMap fun i => if (info i).effects then (info i).uses else []) ++
  u.rows (fun _ b => controlUses b.term) ++
  u.rows fun pc b => Projected.seedParams pc u.code.entry b.params

def params (u : FiniteUnit) (pc : Nat) : List Nat :=
  ((u.code.blocks pc).map Block.params).getD []

def definitions (u : FiniteUnit) : Graph Nat :=
  (instructions u).flatMap fun i => match (info i).dst with
    | some d => [(d, (info i).uses)]
    | none => []

def incoming (u : FiniteUnit) (e : Edge) : Graph Nat :=
  ((params u e.target).zip e.args).map (fun (p, a) => (p, [a]))

/-- Multiple rows for one parameter collect every incoming operand.
    Switch edges have no arguments, so their zip is empty. -/
def graph (u : FiniteUnit) : Graph Nat :=
  definitions u ++ u.rows fun _ b => (successors b.term).flatMap (incoming u)

def marked (u : FiniteUnit) := mark .onPop (graph u) (seeds u)

-- The extra whole-frame case is for an abstract matched region from
-- SirExtract. Ordinary SIR operations always have explicit finite operands.
def live (u : FiniteUnit) : Live := fun d =>
  (instructions u).any (fun i => (info i).readsAll) || (marked u).contains d

variable {u : FiniteUnit} {pc : Nat} {b : Block u.code.width} {e : Edge}

theorem seed_live {r : Nat} (h : r ∈ seeds u) : live u r := by
  have mem : r ∈ marked u := (mark_spec .onPop (graph u) (seeds u)).1 h
  simp [live, mem]

theorem dep_live {r d : Nat} {src : List Nat} (row : (d, src) ∈ graph u)
    (hd : live u d) (hr : r ∈ src) : live u r := by
  simp only [live, Bool.or_eq_true, List.contains_iff_mem] at hd ⊢
  exact hd.imp_right (fun h => (mark_spec .onPop (graph u) (seeds u)).2.1.row row h hr)

theorem covered (hb : u.code.blocks pc = some b) (i : Instruction u.code.width)
    (hi : i ∈ b.instructions) : Covered (live u) (info i) := by
  have here : i ∈ instructions u := FiniteUnit.rows_subset hb (fun _ b => b.instructions) hi
  constructor
  · intro keep r hr
    by_cases effect : (info i).effects
    · exact seed_live (List.mem_append_left _ (List.mem_append_left _ (List.mem_flatMap.mpr
        ⟨i, here, by simpa [effect]⟩)))
    · have dst : ∃ d, (info i).dst = some d := by
        cases i with
        | localOp op =>
          cases op with
          | other extra =>
            cases extra with
            | region => exact False.elim (effect rfl)
            | _ => exact ⟨_, rfl⟩
          | _ => exact ⟨_, rfl⟩
        | effect | store | observedStore | commit | runtimeEvent => exact False.elim (effect rfl)
        | _ => exact ⟨_, rfl⟩
      obtain ⟨d, defn⟩ := dst
      have row : (d, (info i).uses) ∈ definitions u :=
        List.mem_flatMap.mpr ⟨i, here, by simp [defn]⟩
      have hd : live u d := by simpa [Info.keep, Projected.sirKeep_eq, defn, effect] using keep
      exact dep_live (List.mem_append_left _ row) hd hr
  · intro all r
    simp only [live, Bool.or_eq_true]
    exact .inl (List.any_eq_true.mpr ⟨i, here, all⟩)

theorem controller (hb : u.code.blocks pc = some b) : ∀ r ∈ controlUses b.term, live u r :=
  fun _ h => seed_live (List.mem_append_left _ (List.mem_append_right _
    (FiniteUnit.rows_subset hb (fun _ b => controlUses b.term) h)))

theorem entry_live (hb : u.code.blocks u.code.entry = some b) :
    ∀ r ∈ b.params, live u r := by
  intro r hr
  apply seed_live
  exact List.mem_append_right _
    (FiniteUnit.rows_subset hb (fun pc b => Projected.seedParams pc u.code.entry b.params)
      (by simpa [Projected.seedParams_eq]))

theorem linked (hb : u.code.blocks pc = some b) (he : e ∈ successors b.term)
    {target} (ht : u.code.blocks e.target = some target) :
    Linked (live u) target.params e.args := by
  intro p a pair hp
  have part : (p, [a]) ∈ incoming u e := by
    apply List.mem_map.mpr
    exact ⟨(p, a), by simpa [params, ht], rfl⟩
  have row : (p, [a]) ∈ graph u := List.mem_append_right _
    (FiniteUnit.rows_subset hb (fun _ b => (successors b.term).flatMap (incoming u))
      (List.mem_flatMap.mpr ⟨e, he, part⟩))
  exact dep_live row hp List.mem_cons_self

#print axioms covered
#print axioms linked

end Optimizer.Sir.Execution.Dce

/- Observational correctness of the SIR mark/sweep pass, including its
   simultaneous changes to instructions, parameter lists and terminators. -/
namespace Optimizer.Sir.Execution.Dce
open Projected (controlUses)

def edge (u : FiniteUnit) (e : Edge) : Edge :=
  ⟨e.target, remove (dead (live u) (params u e.target)) e.args⟩

def term (u : FiniteUnit) : Terminator → Terminator
  | .jump e => .jump (edge u e)
  | .branch c yes no => .branch c (edge u yes) (edge u no)
  | other => other

def block (u : FiniteUnit) (b : Block u.code.width) : Block u.code.width :=
  ⟨remove (dead (live u) b.params) b.params, sweep (live u) b.instructions, term u b.term⟩

def prune (u : FiniteUnit) : ExecutionUnit :=
  { u.code with blocks := fun pc => (u.code.blocks pc).map (block u) }

private theorem empty_edge (u : FiniteUnit) (pc : Nat) : edge u ⟨pc, []⟩ = ⟨pc, []⟩ := by
  have empty (idx : List Nat) : remove idx [] = [] := by
    induction idx with
    | nil => rfl
    | cons i xs ih =>
      change (remove xs []).eraseIdx i = []
      rw [ih]
      cases i <;> rfl
  simp [edge, empty]

theorem successors_term (u : FiniteUnit) (t : Terminator) :
    successors (term u t) = (successors t).map (edge u) := by
  cases t <;> simp [successors, term, List.map_map, Function.comp_def, empty_edge]

theorem choose_term (u : FiniteUnit) (k : Terminator) {s t : Frame u.code.width}
    (hs : Agree (live u) s t) (reads : ∀ r ∈ controlUses k, live u r) :
    choose (term u k) t = Sum.map (edge u) id (choose k s) := by
  cases k with
  | branch r =>
    have eq := hs.regs r (reads r List.mem_cons_self)
    simp only [choose, term, eq, Sum.map_inl]
    split <;> rfl
  | switch r =>
    have eq := hs.regs r (reads r List.mem_cons_self)
    simp [choose, term, eq, empty_edge]
  | _ => rfl

variable {u : FiniteUnit} {pc : Nat} {b : Block u.code.width}

theorem valid (u : FiniteUnit) : validCFG (prune u) := by
  apply FiniteUnit.valid_of_blocks
  · obtain ⟨b, hb⟩ := u.entry_block
    exact ⟨block u b, by simp [prune, hb]⟩
  intro pc b hb e he
  simp only [prune, Option.map_eq_some_iff] at hb
  obtain ⟨b, hb, rfl⟩ := hb
  change e ∈ successors (term u b.term) at he
  rw [successors_term] at he
  obtain ⟨e, edgeMem, rfl⟩ := List.mem_map.mp he
  obtain ⟨target, ht, fit⟩ := FiniteUnit.target_block hb edgeMem
  refine ⟨block u target, by simp [prune, edge, ht], ?_⟩
  simpa only [block, prune, edge, params, ht, Option.map_some, Option.getD_some] using
    remove_widths (live u) fit

def apply (u : FiniteUnit) : FiniteUnit where
  code := prune u
  keys := u.keys
  covers := by
    intro pc b hb
    obtain ⟨t, ht, _⟩ := Option.map_eq_some_iff.mp hb
    exact u.covers pc t ht
  valid := valid u

def rel (u : FiniteUnit) (pc : Nat) (s : Frame u.code.width) (pc' : Nat)
    (t : Frame u.code.width) := pc = pc' ∧ Agree (live u) s t

theorem finish_sound (hb : u.code.blocks pc = some b)
    {s t : Frame u.code.width} (hs : Agree (live u) s t) :
    ControlRel (rel u) (finish u.code b.term s) (finish (prune u) (term u b.term) t) := by
  simp only [finish, prune, choose_term u b.term hs (controller hb)]
  cases h : choose b.term s with
  | inr =>
    rw [hs.world]
    exact .exit _ rfl
  | inl e =>
    have he := choose_mem h
    obtain ⟨target, ht, fit⟩ := FiniteUnit.target_block hb he
    obtain ⟨x, y, left, right, next⟩ := transfer_sound hs hs fit (linked hb he ht)
    simp only [Sum.map_inl, edge, params, ht, Option.map_some, Option.getD_some,
      Option.bind_some, block, left, right]
    exact .go ⟨rfl, next⟩

theorem signature_eq (u : FiniteUnit) : signature (prune u) = signature u.code := by
  obtain ⟨b, hb⟩ := u.entry_block
  simp [signature, prune, hb, block, remove_params, List.filter_eq_self.mpr (entry_live hb)]

theorem unit_sound (u : FiniteUnit) (four : Bool) :
    Related (lower four u.code) (lower four (prune u)) := by
  refine ⟨rel u, (signature_eq u).symm, by rintro _ _ rfl _; exact ⟨rfl, rfl, fun _ _ => rfl⟩, ?_⟩
  rintro pc s _ t ⟨rfl, hs⟩
  simp only [lower, prune]
  cases hb : u.code.blocks pc with
  | none =>
    simp only [Option.map_none, hs.world]
    exact ⟨trivial, .exit _ rfl⟩
  | some b =>
    obtain ⟨es, next, stop⟩ := body_sound four u.code.signed b.instructions hs (covered hb)
    refine ⟨es, ?_⟩
    simp only [Option.map_some, block, stop]
    cases (body four u.code.signed (sweep (live u) b.instructions) t).2.2 with
    | none => exact finish_sound hb next
    | some =>
      simp only [next.world]
      exact .exit _ rfl

/-- Every finite, well-shaped unit. The root set, dependency closure,
    liveness of controlling operands and agreement of parallel transfers
    are derived, including when a cycle of parameters is entirely dead. -/
theorem sound {View : Type} (four : Bool) (view : Memory → View) (p : Roots FiniteUnit) :
    Equivalent four view (p.map FiniteUnit.code) (p.map (fun u => (apply u).code)) :=
  equivalent_of_units p _ _ four view (fun u => unit_sound u four)

#print axioms valid
#print axioms sound

end Optimizer.Sir.Execution.Dce
