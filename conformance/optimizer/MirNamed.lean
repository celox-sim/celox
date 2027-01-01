import MirAliases
import MirBranch
import Projected
import SirSimulation

/- Jump threading visits *targets*, including the first one. Consequently
   a self-loop stays a self-loop and all members of a longer cycle survive.
   Only the finite path leading to a cycle can disappear. -/
namespace Optimizer.Mir.Threading

abbrev Links := Aliases.Links Nat
variable {a : Links} {s t x n : Nat} {ids seen xs : List Nat}

inductive Chain (a : Links) : Nat → List Nat → Nat → Prop where
  | nil (s : Nat) : Chain a s [] s
  | step {s x : Nat} {xs : List Nat} {t : Nat} (edge : a s = some x) (tail : Chain a x xs t) :
      Chain a s (x :: xs) t

def Complete (a : Links) (ids : List Nat) :=
  ∀ s x, a s = some x → x ∈ ids

theorem Chain.covered (h : Chain a s xs t) (c : Complete a ids) : xs ⊆ ids := by
  induction h with
  | nil => exact List.nil_subset _
  | step edge tail ih => exact List.cons_subset.mpr ⟨c _ _ edge, ih⟩

theorem Chain.suffix (h : Chain a s xs t) (m : x ∈ xs) (nd : xs.Nodup) :
    ∃ ys, Chain a x ys t ∧ (x :: ys).Nodup := by
  induction h with
  | nil => contradiction
  | step _ tail ih =>
    rcases List.mem_cons.mp m with rfl | rest
    · exact ⟨_, tail, nd⟩
    · exact ih rest (List.nodup_cons.mp nd).2

def walk (a : Links) : Nat → List Nat → Nat → Nat
  | 0, _, s => s
  | n+1, seen, s => match a s with
    | none => s
    | some x => if Projected.cfgBreak (!seen.contains x) then s else walk a n (seen ++ [x]) x

def Stop (a : Links) (t : Nat) (visited : List Nat) :=
  ∀ x, a t = some x → x ∈ visited

/-- Exhausting the budget cannot truncate the Rust loop. Every successful
    insertion uses a new element of the finite set of redirect targets. -/
theorem completes (c : Complete a ids) (s : Nat) (nd : seen.Nodup)
    (sub : seen ⊆ ids) (fuel : ids.length ≤ seen.length + n) :
    let t := walk a n seen s
    ∃ xs, Chain a s xs t ∧ (seen ++ xs).Nodup ∧ Stop a t (seen ++ xs) := by
  induction n generalizing seen s with
  | zero =>
    refine ⟨[], .nil s, by simpa, fun x edge => ?_⟩
    simp only [List.append_nil]
    apply Classical.byContradiction
    intro missing
    have size := Aliases.length_of_subset (List.nodup_cons.mpr ⟨missing, nd⟩)
      (List.cons_subset.mpr ⟨c s x edge, sub⟩)
    simp only [List.length_cons] at size
    omega
  | succ n ih =>
    rw [walk]
    cases e : a s with
    | none => exact ⟨[], .nil _, by simpa, by simp [Stop, e]⟩
    | some x =>
      simp only [Projected.cfg_break, Bool.not_not, List.contains_iff_mem]
      split
      next old => exact ⟨[], .nil _, by simpa, by simp [Stop, e, old]⟩
      next fresh =>
        have new : (seen ++ [x]).Nodup := by
          simp only [List.nodup_append]
          exact ⟨nd, by simp, fun y m z mz eq => fresh (by simpa [eq, List.mem_singleton.mp mz] using m)⟩
        have inside : seen ++ [x] ⊆ ids := by
          intro y m
          rcases List.mem_append.mp m with pre | last
          · exact sub pre
          · exact List.mem_singleton.mp last ▸ c _ _ e
        obtain ⟨xs, path, unique, stop⟩ := ih x new inside (by simp; omega)
        simp only [List.append_assoc, List.singleton_append] at unique stop
        exact ⟨_, .step e path, unique, stop⟩

theorem replay (path : Chain a s xs t) (nd : (seen ++ xs).Nodup)
    (stop : Stop a t (seen ++ xs)) (fuel : xs.length ≤ n) : walk a n seen s = t := by
  induction path generalizing seen n with
  | nil =>
    cases n with
    | zero => rfl
    | succ n =>
      rw [walk]
      cases e : a _ with
      | none => rfl
      | some x => simp [Projected.cfg_break, show x ∈ seen by simpa using stop x e]
  | @step s x xs t edge tail ih =>
    cases n with
    | zero => simp at fuel
    | succ n =>
      have fresh : x ∉ seen :=
        fun m => (List.nodup_append.mp nd).2.2 _ m _ List.mem_cons_self rfl
      simp only [walk, edge, Projected.cfg_break, Bool.not_not, List.contains_iff_mem, if_neg fresh]
      exact ih (by simpa) (by simpa) (by simpa using fuel)

def resolve (a : Links) (ids : List Nat) (s : Nat) := walk a ids.length [] s

theorem resolved (c : Complete a ids) (s : Nat) :
    ∃ xs, Chain a s xs (resolve a ids s) ∧ xs.Nodup ∧ Stop a (resolve a ids s) xs := by
  exact completes c _ .nil (List.nil_subset _) (by simp)

theorem fixed (c : Complete a ids) (s : Nat) :
    resolve a ids (resolve a ids s) = resolve a ids s := by
  obtain ⟨xs, path, nd, last⟩ := resolved c s
  cases e : a (resolve a ids s) with
  | none => exact replay (.nil _) .nil (by simp [Stop, e]) (Nat.zero_le _)
  | some x =>
    obtain ⟨ys, back, simple⟩ := path.suffix (last x e) nd
    have cycle := Chain.step e back
    exact replay cycle simple (by simp [Stop, e]) (Aliases.length_of_subset simple (cycle.covered c))

theorem unchanged (ids : List Nat) (e : a s = none) : resolve a ids s = s :=
  replay (.nil _) .nil (by simp [Stop, e]) (Nat.zero_le _)

#print axioms completes
#print axioms replay
#print axioms fixed
#print axioms unchanged
end Optimizer.Mir.Threading

/- Both kinds of branch have a read-only predicate on the world and
   declared register operands. A dense jump table dispatches on the low
   bits of a normalized selector. Scratch registers are explicit uses. -/
namespace Optimizer.Mir.Named
open MirDce

inductive Predicate (E : Type)
  | reg (cond : Reg)
  | flags (args : List Reg) (test : E → List Word → Bool)

def Predicate.args {E : Type} : Predicate E → List Reg
  | .reg c => [c]
  | .flags xs _ => xs

def Predicate.test {E : Type} (e : E) (vs : List Word) : Predicate E → Bool
  | .reg _ => vs.headD 0 != 0
  | .flags _ f => f e vs

inductive Exit (E : Type)
  | jump (dst : Nat)
  | branch (cond : Predicate E) (yes no : Nat)
  | table (index base scratch : Reg) (targets : List Nat)
  | ret (code : Word)

inductive Decision
  | go (dst : Nat)
  | stop (result : Option Word)
  deriving DecidableEq

def Decision.map (f : Nat → Nat) : Decision → Decision
  | .go d => .go (f d)
  | .stop r => .stop r

namespace Exit
variable {E : Type}

def args : Exit E → List Reg
  | .branch c .. => c.args
  | .table i b t _ => [i, b, t]
  | _ => []

def edges : Exit E → List Nat
  | .jump d => [d]
  | .branch _ y n => [y,n]
  | .table _ _ _ ds => ds
  | .ret _ => []

def dispatch (xs : List Nat) (v : Word) :=
  match xs[v.toNat % xs.length]? with
  | none => Decision.stop none
  | some d => Decision.go d

theorem in_bounds (xs : List Nat) (v : Word) (h : v.toNat < xs.length) :
    dispatch xs v = .go xs[v.toNat] := by
  simp [dispatch, Nat.mod_eq_of_lt h, h]

/-- ISel masks the index to the selector width before dispatching. -/
theorem normalized (v : Word) (n : Nat) (xs : List Nat) (size : xs.length = 2^n) :
    dispatch xs (v &&& BitVec.ofNat 64 (2^n - 1)) =
      .go (xs[(v.toNat % 2^n)]'(by rw [size]; exact Nat.mod_lt _ (Nat.two_pow_pos n))) := by
  have mask : (v &&& BitVec.ofNat 64 (2^n - 1)).toNat = v.toNat % 2^n := by
    have h := Nat.and_mod_two_pow (a := v.toNat) (b := 2^n - 1) (n := 64)
    rw [Nat.mod_eq_of_lt v.isLt, Nat.and_two_pow_sub_one_eq_mod,
      Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.mod_le ..) v.isLt)] at h
    exact (by rw [BitVec.toNat_and, BitVec.toNat_ofNat, ← h])
  have lt : v.toNat % 2^n < xs.length := by rw [size]; exact Nat.mod_lt _ (Nat.two_pow_pos n)
  rw [in_bounds _ _ (mask.symm ▸ lt)]
  simp [mask]

def eval (e : E) (vs : List Word) : Exit E → Decision
  | .jump d => .go d
  | .branch c y n => .go (if c.test e vs then y else n)
  | .table _ _ _ xs => dispatch xs (vs.headD 0)
  | .ret code => .stop (some code)

theorem follows (e : E) (vs : List Word) (t : Exit E) (q : Nat) (h : eval e vs t = .go q) :
    q ∈ t.edges := by
  cases t with
  | jump => simp [eval] at h; simp [edges, h]
  | branch =>
    simp only [eval, Decision.go.injEq] at h
    rw [← h]; simp only [edges]; split <;> simp
  | table =>
    simp only [eval, dispatch] at h
    split at h
    · contradiction
    next m =>
      cases h
      exact List.mem_of_getElem? m
  | ret => contradiction

def redirect (f : Nat → Nat) : Exit E → Exit E
  | .jump d => .jump (f d)
  | .branch b y n => .branch b (f y) (f n)
  | .table i b t xs => .table i b t (xs.map f)
  | .ret code => .ret code

def common : Exit E → Option Nat
  | .branch _ y n => Projected.cfgPair y n
  | .table _ _ _ xs => Projected.cfgTable xs
  | _ => none

def simplify (t : Exit E) := match t.common with
  | some d => Exit.jump (E := E) d
  | none => t

theorem shared (t : Exit E) (d : Nat) (h : t.common = some d) :
    t.edges ≠ [] ∧ ∀ x ∈ t.edges, x = d := by
  cases t with
  | branch b y n =>
    simp only [common, Projected.cfg_pair] at h
    split at h
    next eq =>
      cases h
      simp [edges, beq_iff_eq.mp eq]
    next => contradiction
  | table i b v xs =>
    cases xs with
    | nil => contradiction
    | cons y ys =>
      simp only [common, Projected.cfg_table, List.head?_cons, Option.filter] at h
      split at h
      next eq =>
        cases h
        exact ⟨List.cons_ne_nil _ _, fun x m => beq_iff_eq.mp (List.all_eq_true.mp eq x m)⟩
      next => contradiction
  | _ => contradiction

theorem eval_simplify (t : Exit E) (e : E) (r : File) :
    eval e (t.simplify.args.map r) t.simplify = eval e (t.args.map r) t := by
  unfold simplify
  split
  next d h =>
    obtain ⟨nonempty, same⟩ := shared _ _ h
    cases t with
    | branch b y n =>
      have a := same y (by simp [edges])
      have z := same n (by simp [edges])
      simp [eval, a, z]
    | table i b v xs =>
      change xs ≠ [] at nonempty
      have bound := Nat.mod_lt (r i).toNat (List.length_pos_iff.mpr nonempty)
      simp [args, eval, List.headD, dispatch, List.getElem?_eq_getElem bound, same _ (List.getElem_mem bound)]
    | _ => contradiction
  next => rfl

theorem eval_redirect (t : Exit E) (f : Nat → Nat) (e : E) (r : File) :
    eval e ((t.redirect f).args.map r) (t.redirect f) =
      (eval e (t.args.map r) t).map f := by
  cases t with
  | branch => simp [args, redirect, eval, Decision.map, apply_ite f]
  | table i b v xs =>
    simp only [redirect, eval, args, dispatch, List.map_cons, List.headD_cons, List.getElem?_map, List.length_map]
    cases xs[(r i).toNat % xs.length]? <;> rfl
  | _ => rfl

theorem edge_edit (t : Exit E) (f : Nat → Nat) (d : Nat) :
    d ∈ (t.redirect f).simplify.edges ↔ ∃ x ∈ t.edges, f x = d := by
  have mapped : (t.redirect f).edges = t.edges.map f := by cases t <;> rfl
  rw [← List.mem_map, ← mapped]
  unfold simplify
  split
  next q h =>
    obtain ⟨ne, all⟩ := shared _ _ h
    obtain ⟨z, m⟩ := List.exists_mem_of_ne_nil _ ne
    simp only [edges, List.mem_singleton]
    exact ⟨fun e => (e.trans (all _ m).symm).symm ▸ m, all _⟩
  next => rfl

#print axioms in_bounds
#print axioms normalized
#print axioms follows
#print axioms eval_simplify
#print axioms eval_redirect
#print axioms edge_edit
end Exit
end Optimizer.Mir.Named

/- Named x86 blocks lower to the same instruction semantics as the scalar
   and memory passes. The block ID and the prior edge are private. Each
   effect emits the resulting world, even when several occur in a block.
   Arbitrary external events and call results can be recorded in E. -/
namespace Optimizer.Mir.Named
open MirDce Sir.Trace

structure Phi where
  dst : Reg
  sources : List (Nat × Reg)

structure Block (E : Type) where
  id : Nat
  phis : List Phi
  body : List (Op E)
  exit : Exit E

abbrev Graph (E : Type) := List (Block E)

structure Frame (E : Type) where
  dest : Decision
  prev : Option Nat
  world : E
  log : List E

abbrev MachineState (E : Type) := State (Frame E)
abbrev Result (E : Type) := E × Option Word
variable {E : Type}

def Phi.select (p : Phi) (prev : Option Nat) (values : List Word) :=
  values[p.sources.findIdx (fun x => some x.1 == prev)]?.getD 0

def Phi.op (p : Phi) : Op (Frame E) :=
  .defn p.dst true (p.sources.map Prod.snd) (fun e => p.select e.prev)

def record : Op E → Op (Frame E)
  | .defn d snap args f => .defn d snap args (fun e => f e.world)
  | .effect d args act => .effect d args fun e xs =>
    let (w, v) := act e.world xs
    ({ e with world := w, log := e.log ++ [w] }, v)

def transfer (id : Nat) (t : Exit E) : Op (Frame E) :=
  .effect none t.args (fun e vs =>
    (⟨t.eval e.world vs, some id, e.world, e.log⟩, 0))

def Block.code (b : Block E) :=
  b.phis.map Phi.op ++ b.body.map record ++ [transfer b.id b.exit]

def program (p : Graph E) := p.map Block.code
def labels (p : Graph E) := p.map Block.id
def entry (p : Graph E) := (labels p).head?
def lookup (p : Graph E) (d : Nat) := p.find? (fun b => b.id == d)

def start (p : Graph E) (e : E) (r : File) : MachineState E :=
  (⟨((entry p).map Decision.go).getD (.stop none), none, e, []⟩, r)

def pc (ids : List Nat) (z : Frame E) := match z.dest with
  | .go d => ids.idxOf d
  | .stop _ => ids.length

def emit (old : Frame E) (s : MachineState E) : Step (MachineState E) E (Result E) :=
  .more (s.1.log.drop old.log.length) s

def machine (ids : List Nat) (p : MirDce.Program (Frame E)) :
    Sir.Trace.Machine (MachineState E) E (Result E) := fun (z, r) =>
  match z.dest with
  | .stop result => .stop (z.world, result)
  | .go d =>
    if d ∈ ids then emit z (exec r (p[pc ids z]?.getD []) (z, r))
    else .stop (z.world, none)

def run (p : Graph E) := machine (labels p) (program p)

theorem slot (p : Graph E) (d : Nat) :
    p[(labels p).idxOf d]? = lookup p d := by
  induction p with
  | nil => rfl
  | cons b p ih =>
    by_cases eq : b.id = d
    · simp [labels, lookup, eq]
    · rw [show labels (b :: p) = b.id :: labels p by rfl, List.idxOf_cons]
      simp [lookup, beq_eq_false_iff_ne.mpr eq, ih]

theorem exists_iff (p : Graph E) (d : Nat) :
    d ∈ labels p ↔ ∃ b, lookup p d = some b := by
  simp only [labels, List.mem_map, lookup, ← Option.isSome_iff_exists, List.find?_isSome,
    beq_iff_eq]

theorem running (p : Graph E) (d : Nat) (a : Option Nat) (w : E) (log : List E) (r : File) :
    let z := Frame.mk (.go d) a w log
    run p (z, r) = match lookup p d with
      | some b => emit z (exec r b.code (z, r))
      | none => .stop (w, none) := by
  simp only [run, machine, pc, program, List.getElem?_map, slot, exists_iff]
  cases h : lookup p d with
  | none => simp [exists_iff, h]
  | some b => simp [exists_iff, h]

/-- Block-trace equality proved by the non-CFG passes implies equality of
    visible event prefixes, final worlds and return codes at this interface. -/
theorem lift_trace_from {ids : List Nat} {p q : MirDce.Program (Frame E)}
    {s t : MachineState E} (same : s.1 = t.1)
    (eq : ∀ n, trace (pc ids) p n s = trace (pc ids) q n t) :
    observe (machine ids p) s = observe (machine ids q) t := by
  let rel := fun (s t : MachineState E) => s.1 = t.1 ∧
    ∀ n, trace (pc ids) p n s = trace (pc ids) q n t
  refine lockstep_sound (rel := rel) ?_ (s := s) (t := t) ⟨same, eq⟩
  rintro ⟨z, r⟩ ⟨u, v⟩ ⟨same, rest⟩
  change z = u at same
  subst u
  simp only [machine]
  cases z.dest with
  | stop => exact .stop _
  | go d =>
    simp only
    split
    · have next (n) := List.cons.inj (rest (n+1))
      change InStep rel (emit _ _) (emit _ _)
      simp only [emit, (next 0).1]
      exact .more _ ⟨(next 0).1, fun n => (next n).2⟩
    · exact .stop _

#print axioms exists_iff
#print axioms running
#print axioms lift_trace_from
end Optimizer.Mir.Named
