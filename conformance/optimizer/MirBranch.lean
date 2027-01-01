import MirDce
import Projected
import Worklist

/- Compositionality of the MIR interpreter. A block's phi snapshot is
   fixed across all of its instructions, including after a rewrite. -/
namespace Optimizer.MirDce

variable {E α : Type}

def step (snap : File) (i : Op E) (s : State E) := exec snap [i] s

theorem exec_cons (snap : File) (i : Op E) (xs : List (Op E)) (s : State E) :
    exec snap (i :: xs) s = exec snap xs (step snap i s) := by
  cases i <;> rfl

theorem exec_append (snap : File) (xs ys : List (Op E)) (s : State E) :
    exec snap (xs ++ ys) s = exec snap ys (exec snap xs s) := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih => rw [List.cons_append, exec_cons, ih, exec_cons]

theorem exec_map (snap : File) (xs : List α) (f g : α → Op E)
    (same : ∀ i ∈ xs, ∀ s, step snap (f i) s = step snap (g i) s) (s : State E) :
    exec snap (xs.map f) s = exec snap (xs.map g) s := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    rw [List.map_cons, List.map_cons, exec_cons, exec_cons snap (g i),
      same _ List.mem_cons_self]
    exact ih (fun j h => same j (List.mem_cons_of_mem _ h)) _

theorem trace_map (p : List α) (f g : α → List (Op E)) (pc : E → Nat)
    (same : ∀ b ∈ p, ∀ s : State E, exec s.2 (f b) s = exec s.2 (g b) s) :
    trace pc (p.map f) = trace pc (p.map g) := by
  funext n s
  induction n generalizing s with
  | zero => rfl
  | succ n ih =>
    have eq : exec s.2 ((p.map f)[pc s.1]?.getD []) s =
        exec s.2 ((p.map g)[pc s.1]?.getD []) s := by
      simp only [List.getElem?_map]
      cases h : p[pc s.1]? with
      | none => rfl
      | some b => exact same b (List.mem_of_getElem? h) s
    simp only [trace, eq, ih]

theorem trace_map_steps (p : List (List α)) (f g : α → Op E) (pc : E → Nat)
    (same : ∀ i ∈ p.flatten, ∀ snap s, step snap (f i) s = step snap (g i) s) :
    trace pc (p.map (List.map f)) = trace pc (p.map (List.map g)) := by
  apply trace_map
  intro b hb s
  exact exec_map _ _ _ _ (fun i hi => same i (List.mem_flatten.mpr ⟨b, hb, hi⟩) _) s

#print axioms trace_map_steps
end Optimizer.MirDce

/- Fuse a pure definition into its unique use. First keep the temporary
   and evaluate the new consumer in place. Then delete the temporary.
   This proof works for any number of simultaneous fusions. -/
namespace Optimizer.MirDce.Fusion
variable {E α : Type}

def uses (b : List (Op E)) := b.flatMap reads

structure Plan (α E : Type) where
  before : α → List (Op E)
  remat : α → List (Op E)
  after : α → List (Op E)
  /-- All original operands except the uses replaced by this plan. The
      new consumers can duplicate operands of the original producers. -/
  retained : α → List Reg
  erased : α → List Reg

variable (f : Plan α E) (p : List α)

structure Checked : Prop where
  single : ∀ b ∈ p, ∀ d ∈ f.erased b, (used (p.map f.before)).count d = 1
  counts : ∀ b ∈ p, ∀ d, (uses (f.before b)).count d =
    (f.retained b).count d + (f.erased b).count d
  inputs : ∀ b ∈ p, uses (f.remat b) ⊆ f.retained b
  outputs : ∀ b ∈ p, uses (f.after b) ⊆ f.retained b
  delete : ∀ b ∈ p, ∀ u : List Reg, (∀ d ∈ f.erased b, d ∉ u) →
    (f.remat b).filter (keep u) = (f.after b).filter (keep u)
  evaluate : ∀ b ∈ p, ∀ s : State E, exec s.2 (f.before b) s = exec s.2 (f.remat b) s

theorem counts (checked : Checked f p) (d : Reg) :
    (used (p.map f.before)).count d =
    (p.flatMap f.retained).count d + (p.flatMap f.erased).count d := by
  have helper (l : List α) (h : l ⊆ p) :
      (used (l.map f.before)).count d =
      (l.flatMap f.retained).count d + (l.flatMap f.erased).count d := by
    induction l with
    | nil => simp [used]
    | cons b bs ih =>
      have ih' := ih (fun _ hb => h (List.mem_cons_of_mem _ hb))
      have hb := checked.counts b (h List.mem_cons_self) d
      simp only [uses, used, List.map_cons, List.flatten_cons, List.flatMap_cons,
        List.flatMap_append, List.count_append] at hb ih' ⊢
      omega
  exact helper p (List.Subset.refl _)

theorem dead (checked : Checked f p) (b : α) (hb : b ∈ p) (d : Reg) (hd : d ∈ f.erased b) :
    d ∉ p.flatMap f.retained := by
  have h := counts f p checked d
  have once := checked.single b hb d hd
  have pos := List.count_pos_iff.mpr (List.mem_flatMap.mpr ⟨b, hb, hd⟩ : d ∈ p.flatMap f.erased)
  intro used'
  have := List.count_pos_iff.mpr used'
  omega

private theorem closed (g : α → List (Op E)) (h : ∀ b ∈ p, uses (g b) ⊆ f.retained b) :
    Closed (p.map g).flatten (p.flatMap f.retained) := by
  intro i hi _ d hd
  obtain ⟨_, mem, hi⟩ := List.mem_flatten.mp hi
  obtain ⟨b, hb, rfl⟩ := List.mem_map.mp mem
  have known := h b hb (List.mem_flatMap.mpr ⟨i, hi, hd⟩ : d ∈ uses (g b))
  exact List.mem_flatMap.mpr ⟨b, hb, known⟩

theorem sound (pc : E → Nat) (checked : Checked f p) :
    trace pc (p.map f.after) = trace pc (p.map f.before) := by
  rw [trace_map p f.before f.remat pc checked.evaluate]
  let u := p.flatMap f.retained
  have eq : prune (p.map f.remat) u = prune (p.map f.after) u := by
    simp only [prune, List.map_map, Function.comp_def]
    exact List.map_congr_left fun b hb => checked.delete b hb u (dead f p checked b hb)
  have a := closed f p f.after checked.outputs
  have b := closed f p f.remat checked.inputs
  funext n s
  rw [← prune_sound pc _ u a n s.1 s.2 s.2 (fun _ _ => rfl),
      ← prune_sound pc _ u b n s.1 s.2 s.2 (fun _ _ => rfl), eq]

#print axioms counts
#print axioms dead
#print axioms sound
end Optimizer.MirDce.Fusion

namespace Optimizer.Mir.Uses
open MirDce
variable {E : Type}

-- An unbounded count models the successful usize updates on AArch64.
-- x86-64 increments a saturating byte for each phi and body operand.
def cap : Target → Nat → Nat
  | .arm64, n => n
  | .x86, n => min 255 n

def count (t : Target) (d : Reg) (init : Nat) (xs : List Reg) :=
  xs.foldl (fun n r => if r = d then cap t (n+1) else n) (cap t init)

theorem count_eq (t : Target) (d : Reg) (init : Nat) (xs : List Reg) :
    count t d init xs = cap t (init + xs.count d) := by
  induction xs generalizing init with
  | nil => simp [count]
  | cons r rs ih =>
    by_cases h : r = d
    · subst r
      simp only [count, List.foldl_cons, ↓reduceIte, List.count_cons_self]
      have eq : cap t (cap t init + 1) = cap t (init + 1) := by
        cases t <;> simp [cap] <;> omega
      rw [eq, Nat.add_comm (rs.count d), ← Nat.add_assoc]
      exact ih _
    · simp only [count, List.foldl_cons, if_neg h, List.count_cons_of_ne h]
      exact ih _

theorem branch_single (t : Target) (z : Bool) (d : Reg) (xs : List Reg) :
    Projected.branchUses t z (count t d 0 xs) = true ↔ xs.count d = 1 := by
  rw [Projected.branch_uses, count_eq, decide_eq_true_eq]
  cases t <;> simp [cap] <;> omega

def destination : Op E → Option Reg
  | .defn d .. => some d
  | .effect d .. => d

def writes (xs : List (Op E)) := xs.filterMap destination

-- A minimal intra-block consequence of SSA dominance. Phi operands
-- belong to the predecessor snapshot, so the second check excludes them.
def ordinary : Op E → List Reg
  | .defn _ true .. => []
  | i => reads i

def LocalSSA (xs : List (Op E)) :=
  ∀ pre i rest, xs = pre ++ i :: rest →
    (∀ d, destination i = some d → d ∉ writes rest) ∧
    (∀ k ∈ ordinary i, k ∉ writes (i :: rest))

theorem stable (snap : File) (s : State E) (xs : List (Op E)) (r : Reg)
    (fresh : r ∉ writes xs) : (exec snap xs s).2 r = s.2 r := by
  induction xs generalizing s with
  | nil => rfl
  | cons i xs ih =>
    have now : destination i ≠ some r := by
      intro eq
      exact fresh (List.mem_filterMap.mpr ⟨i, List.mem_cons_self, eq⟩)
    have tail : r ∉ writes xs := by
      intro h
      obtain ⟨j, hj, eq⟩ := List.mem_filterMap.mp h
      exact fresh (List.mem_filterMap.mpr ⟨j, List.mem_cons_of_mem _ hj, eq⟩)
    rw [exec_cons, ih _ tail]
    cases i <;> simp only [destination] at now <;>
      simp [MirDce.step, exec, MirDce.write, Ne.symm now]

#print axioms count_eq
#print axioms branch_single
#print axioms stable
end Optimizer.Mir.Uses

/- fold_branch_predicates. Matching may nominate arbitrary blocks.
   The use counts are computed once over the entire original CFG. -/
namespace Optimizer.Mir.Branch
open MirDce MirDce.Fusion Uses

inductive Stage where
  | arm64
  | x86Register
  | x86Memory
  deriving DecidableEq

def Stage.target : Stage → Target
  | .arm64 => .arm64
  | _ => .x86

/-- CmpKind and immediate interpretation are shared by a comparison
    and its BranchPredicate. A load reads the current external state. -/
inductive Rhs (E : Type) where
  | compare (lhs rhs : Reg) (op : Word → Word → Bool)
  | immediate (lhs : Reg) (op : Word → Bool)
  | zero (lhs : Reg) (ne : Bool)
  | load (read : E → Word)

variable {E : Type}

def zeroTest (ne : Bool) (x : Word) := if ne then x != 0 else x == 0

def Rhs.inputs : Rhs E → List Reg
  | .compare x y _ => [x, y]
  | .immediate x _ | .zero x _ => [x]
  | .load .. => []

def Rhs.value : Rhs E → E → List Word → Word
  | .compare _ _ f, _, x :: y :: _ => if f x y then 1 else 0
  | .immediate _ f, _, x :: _ => if f x then 1 else 0
  | .zero _ ne, _, xs => if zeroTest ne (xs.headD 0) then 1 else 0
  | .load read, e, _ => read e
  | _, _, _ => 0

def Rhs.test : Rhs E → E → List Word → Bool
  | .compare _ _ f, _, x :: y :: _ => f x y
  | .immediate _ f, _, x :: _ => f x
  | .zero _ ne, _, xs => zeroTest ne (xs.headD 0)
  | .load read, e, _ => read e != 0
  | _, _, _ => false

theorem test_value (rhs : Rhs E) (e : E) (r : File) :
    rhs.test e (rhs.inputs.map r) = (rhs.value e (rhs.inputs.map r) != 0) := by
  cases rhs with
  | compare x y f => cases h : f (r x) (r y) <;> simp [Rhs.test, Rhs.inputs, Rhs.value, h]
  | immediate x f => cases h : f (r x) <;> simp [Rhs.test, Rhs.inputs, Rhs.value, h]
  | zero x ne => cases h : zeroTest ne (r x) <;> simp [Rhs.test, Rhs.inputs, Rhs.value, h]
  | load => rfl

inductive Consumer where
  | branch
  | zeroTest (ne : Bool)

def Consumer.isZero : Consumer → Bool
  | .branch => false
  | .zeroTest _ => true

def Consumer.test : Consumer → Word → Bool
  | .branch, x => x != 0
  | .zeroTest ne, x => Branch.zeroTest ne x

def Consumer.targets (yes no : Nat) : Consumer → Nat × Nat
  | .branch => (yes, no)
  | .zeroTest ne => Projected.memoryTargets ne yes no

theorem targets_sound (c : Consumer) (yes no : Nat) (x : Word) :
    (if c.test x then yes else no) =
    (if x != 0 then (c.targets yes no).1 else (c.targets yes no).2) := by
  cases c with
  | branch => rfl
  | zeroTest ne =>
    cases ne <;> by_cases h : x = 0 <;>
      simp [Consumer.test, zeroTest, Consumer.targets, Projected.memory_targets, h]

structure Candidate (E : Type) where
  pre : List (Op E)
  dst : Reg
  rhs : Rhs E
  gap : List (Op E)
  consumer : Consumer
  yes : Nat
  no : Nat
  jump : E → Nat → E

namespace Candidate

def allowed (a : Candidate E) (stage : Stage) : Bool :=
  match stage, a.rhs, a.consumer with
  | .arm64, _, .branch => a.gap.isEmpty
  | .x86Register, .compare .., .branch => a.gap.isEmpty
  | .x86Register, .immediate .., .branch | .x86Register, .zero .., .branch => true
  | .x86Memory, .load .., _ => a.gap.isEmpty
  | _, _, _ => false

def enabled (a : Candidate E) (stage : Stage) (regs : List Reg) :=
  a.allowed stage && Projected.branchUses stage.target a.consumer.isZero
    (Uses.count stage.target a.dst 0 regs)

def producer (a : Candidate E) : Op E := .defn a.dst false a.rhs.inputs a.rhs.value

def original (a : Candidate E) : Op E :=
  .effect none [a.dst] fun e args =>
    (a.jump e (if a.consumer.test (args.headD 0) then a.yes else a.no), 0)

def fused (a : Candidate E) : Op E :=
  .effect none a.rhs.inputs fun e args =>
    let targets := a.consumer.targets a.yes a.no
    (a.jump e (if a.rhs.test e args then targets.1 else targets.2), 0)

def before (a : Candidate E) := a.pre ++ a.producer :: (a.gap ++ [a.original])
def remat (a : Candidate E) := a.pre ++ a.producer :: (a.gap ++ [a.fused])
def after (a : Candidate E) := a.pre ++ (a.gap ++ [a.fused])

private theorem stable_value {a : Candidate E} {stage : Stage} (h : a.allowed stage)
    (e e' : E) (adjacent : a.gap = [] → e = e') (r : File) :
    a.rhs.value e (a.rhs.inputs.map r) = a.rhs.value e' (a.rhs.inputs.map r) := by
  cases eq : a.rhs with
  | compare | immediate | zero => rfl
  | load =>
    have empty : a.gap = [] := by
      cases stage <;> cases hc : a.consumer <;> simp [allowed, eq, hc] at h <;> exact h
    rw [adjacent empty]

theorem evaluate (a : Candidate E) {stage : Stage} (active : a.allowed stage)
    (ssa : LocalSSA a.before) (s : State E) :
    exec s.2 a.before s = exec s.2 a.remat s := by
  let t := exec s.2 a.pre s
  let m := MirDce.step s.2 a.producer t
  let u := exec s.2 a.gap m
  obtain ⟨dst, inputs⟩ := ssa a.pre a.producer (a.gap ++ [a.original]) rfl
  have keepD : a.dst ∉ writes a.gap := by
    intro h
    apply dst a.dst rfl
    simp only [writes, List.filterMap_append]
    exact List.mem_append_left _ h
  have saved : u.2 a.dst = a.rhs.value t.1 (a.rhs.inputs.map t.2) := by
    rw [show u.2 a.dst = m.2 a.dst from stable _ _ _ _ keepD]
    simp [m, MirDce.step, producer, exec, MirDce.write]
  have args : a.rhs.inputs.map u.2 = a.rhs.inputs.map t.2 := by
    apply List.map_congr_left
    intro r hr
    have keepR : r ∉ writes (a.producer :: a.gap) := by
      intro h
      apply inputs r hr
      rw [← List.cons_append]
      simp only [writes, List.filterMap_append]
      exact List.mem_append_left _ h
    have eq := stable s.2 t _ r keepR
    rw [exec_cons] at eq
    exact eq
  have eq : a.rhs.test u.1 (a.rhs.inputs.map u.2) = (u.2 a.dst != 0) := by
    rw [args, test_value, saved, stable_value active t.1 u.1]
    intro gap
    simp [u, gap, exec, m, MirDce.step, producer]
  unfold before remat
  rw [exec_append, exec_append s.2 a.pre, exec_cons, exec_cons, exec_append, exec_append]
  change exec s.2 [a.original] u = exec s.2 [a.fused] u
  simp only [original, fused, exec, List.map_cons, List.map_nil, List.headD_cons, eq, targets_sound]
  rfl

theorem counts (a : Candidate E) (k : Reg) :
    (uses a.before).count k = (uses a.after).count k + [a.dst].count k := by
  simp only [uses, before, after, List.flatMap_append, List.flatMap_cons, List.flatMap_nil,
    producer, reads, original, fused, List.count_append]
  omega

theorem inputs (a : Candidate E) : uses a.remat ⊆ uses a.after := by
  intro k h
  simp only [uses, after, remat, List.flatMap_append, List.flatMap_cons, List.flatMap_nil,
    producer, reads, fused, List.mem_append, List.not_mem_nil] at h ⊢
  grind only

theorem delete (a : Candidate E) (u : List Reg) (h : a.dst ∉ u) :
    a.remat.filter (keep u) = a.after.filter (keep u) := by
  simp [remat, after, producer, keep, h]

end Candidate

inductive Block (E : Type) where
  | candidate (a : Candidate E)
  | unchanged (xs : List (Op E))

def before : Block E → List (Op E)
  | .candidate a => a.before
  | .unchanged xs => xs

def rewrite (stage : Stage) (regs : List Reg) (f : Candidate E → List (Op E)) :
    Block E → List (Op E)
  | .candidate a => if a.enabled stage regs then f a else a.before
  | .unchanged xs => xs

def erase (stage : Stage) (regs : List Reg) : Block E → List Reg
  | .candidate a => if a.enabled stage regs then [a.dst] else []
  | .unchanged _ => []

def plan (stage : Stage) (p : List (Block E)) : Plan (Block E) E where
  before := before
  remat := rewrite stage (used (p.map before)) Candidate.remat
  after := rewrite stage (used (p.map before)) Candidate.after
  retained := uses ∘ rewrite stage (used (p.map before)) Candidate.after
  erased := erase stage (used (p.map before))

def optimize (stage : Stage) (p : List (Block E)) := p.map (plan stage p).after

theorem checked (stage : Stage) (p : List (Block E))
    (ssa : ∀ b ∈ p, LocalSSA (before b)) : Checked (plan stage p) p := by
  constructor
  · intro b _ d hd
    cases b with
    | unchanged => contradiction
    | candidate a =>
      simp only [plan, erase, Candidate.enabled, Bool.and_eq_true_iff, branch_single] at hd
      split at hd
      · rename_i h
        rw [List.mem_singleton.mp hd]
        exact h.2
      · contradiction
  · intro b _ d
    cases b with
    | unchanged => simp [plan, before, rewrite, erase]
    | candidate a =>
      simp only [plan, before, rewrite, erase, Function.comp_apply]
      split
      · exact a.counts d
      · simp
  · intro b _
    cases b with
    | unchanged => exact List.Subset.refl _
    | candidate a =>
      simp only [plan, rewrite, Function.comp_apply]
      split
      · exact a.inputs
      · exact List.Subset.refl _
  · exact fun _ _ => List.Subset.refl _
  · intro b _ u h
    cases b with
    | unchanged => rfl
    | candidate a =>
      simp only [plan, rewrite, erase] at h ⊢
      split
      · rename_i eq
        rw [if_pos eq] at h
        exact a.delete _ (h _ List.mem_cons_self)
      · rfl
  · intro b hb s
    cases b with
    | unchanged => rfl
    | candidate a =>
      simp only [plan, before, rewrite]
      split
      · rename_i eq
        exact a.evaluate (stage := stage) (Bool.and_eq_true_iff.mp eq).1 (ssa _ hb) s
      · rfl

/-- All finite CFGs, arbitrary initial state, any number of visits to any
    candidate, and simultaneous selection at an arbitrary set of sites. -/
theorem sound (stage : Stage) (pc : E → Nat) (p : List (Block E))
    (ssa : ∀ b ∈ p, LocalSSA (before b)) :
    trace pc (optimize stage p) = trace pc (p.map before) :=
  Fusion.sound _ _ _ (checked _ _ ssa)

#print axioms test_value
#print axioms targets_sound
#print axioms Candidate.evaluate
#print axioms checked
#print axioms sound
end Optimizer.Mir.Branch

/- The scalar x86-64 worklist. Post-allocation elimination must retain
   every phi row and the producers used by its parallel copies. -/
namespace Optimizer.MirDce
variable {E : Type}

def phiRoots (remove : Bool) (ops : List (Op E)) : List Reg :=
  ops.flatMap fun i => match i with
    | .defn d true .. => if Projected.seedPhi remove then [d] else []
    | _ => []

def effects (ops : List (Op E)) : List Reg :=
  ops.flatMap fun i => match i with
    | .effect _ src _ => src
    | _ => []

def graph (ops : List (Op E)) : Worklist.Graph Reg :=
  ops.flatMap fun i => match i with
    | .defn d _ src _ => [(d, src)]
    | _ => []

def live (remove : Bool) (ops : List (Op E)) : List Reg :=
  Worklist.mark .onPush (graph ops) (phiRoots remove ops ++ effects ops)

theorem live_spec (remove : Bool) (ops : List (Op E)) :
    phiRoots remove ops ⊆ live remove ops ∧ Closed ops (live remove ops) := by
  obtain ⟨roots, closed, _⟩ := Worklist.mark_spec .onPush (graph ops)
    (phiRoots remove ops ++ effects ops)
  refine ⟨fun _ h => roots (List.mem_append_left _ h), ?_⟩
  intro i hi kept k hk
  cases i with
  | effect =>
    exact roots (List.mem_append_right _ (List.mem_flatMap.mpr ⟨_, hi, hk⟩))
  | defn d entry src f =>
    have row : (d, src) ∈ graph ops := List.mem_flatMap.mpr ⟨_, hi, List.mem_cons_self⟩
    exact closed.row row (List.contains_iff_mem.mp kept) hk

theorem live_least (remove : Bool) (ops : List (Op E)) (u : List Reg)
    (roots : phiRoots remove ops ⊆ u) (cl : Closed ops u) :
    live remove ops ⊆ u := by
  apply (Worklist.mark_spec .onPush (graph ops) (phiRoots remove ops ++ effects ops)).2.2
  · intro d hd k hk
    obtain ⟨src, row, hk⟩ := Worklist.mem_inputs.mp hk
    obtain ⟨i, hi, row⟩ := List.mem_flatMap.mp row
    cases i with
    | effect => contradiction
    | defn =>
      simp only [List.mem_singleton, Prod.mk.injEq] at row
      obtain ⟨rfl, rfl⟩ := row
      exact cl _ hi (List.contains_iff_mem.mpr hd) _ hk
  · intro k hk
    rcases List.mem_append.mp hk with phi | eff
    · exact roots phi
    obtain ⟨i, hi, h⟩ := List.mem_flatMap.mp eff
    cases i with
    | defn => contradiction
    | effect => exact cl _ hi rfl k h

/-- Compare the actual push-once worklist with the independent batched
    model. Equality is by membership, independent of processing order. -/
theorem live_eq_mark (remove : Bool) (ops : List (Op E)) (k : Reg) :
    k ∈ live remove ops ↔ k ∈ mark ops (phiRoots remove ops) := by
  obtain ⟨a, ca⟩ := live_spec remove ops
  obtain ⟨b, cb⟩ := mark_closed ops (phiRoots remove ops)
  exact ⟨fun h => live_least remove ops _ b cb h, fun h => mark_least ops _ _ a ca h⟩

theorem retained_phi {ops : List (Op E)} {d src f}
    (h : Op.defn d true src f ∈ ops) :
    d ∈ live false ops ∧ src ⊆ live false ops := by
  obtain ⟨roots, cl⟩ := live_spec false ops
  have hd : d ∈ live false ops := roots (List.mem_flatMap.mpr ⟨_, h, List.mem_cons_self⟩)
  exact ⟨hd, fun _ hk => cl _ h (List.contains_iff_mem.mpr hd) _ hk⟩

def eliminate (remove : Bool) (p : Program E) : Program E :=
  prune p (live remove p.flatten)

theorem worklist_sound (remove : Bool) (pc : E → Nat) (p : Program E) :
    trace pc (eliminate remove p) = trace pc p := by
  funext n s
  exact prune_sound pc p _ (live_spec remove p.flatten).2 n s.1 s.2 s.2 (fun _ _ => rfl)

#print axioms live_eq_mark
#print axioms retained_phi
#print axioms worklist_sound
end Optimizer.MirDce
