import MirCompare
import MirRangeAnalysis

/- Simultaneous substitution and deletion, including arbitrarily
   interleaved comparisons, selects, unrelated effects and phi uses. -/
namespace Optimizer.Mir.Compare
open MirDce Uses MirDce.Fusion
open Branch (source CFG)

variable {E : Type}

def plan (p : CFG E) : Plan (Code E) E :=
  let regs := used (source p)
  { before := List.map Branch.lower
    remat := fun xs => (xs.map (update (choose regs xs))).map Branch.lower
    after := fun xs => (optimize regs xs).map Branch.lower
    retained := fun xs => xs.flatMap (retained (choose regs xs))
    erased := fun xs => xs.flatMap (replaced (choose regs xs)) }

theorem checked (p : CFG E) (h : Valid (source p)) : Checked (plan p) p := by
  exact
    { single := fun _ _ d hd => single d hd
      counts := fun xs _ d => counts _ d xs
      inputs := fun xs _ => inputs xs _
      outputs := fun xs _ => outputs xs _
      delete := fun _ _ u absent => delete _ _ u absent
      evaluate := fun xs hx s =>
        (evaluate s.2 id (initial _ xs _) (h _ (List.mem_map_of_mem hx))).1 s }

def run (p : CFG E) := p.map (optimize (used (source p)))

theorem valid (p : CFG E) (h : Valid (source p)) : Valid (source (run p)) := by
  intro b mem
  obtain ⟨_, m, rfl⟩ := List.mem_map.mp mem
  obtain ⟨xs, hx, rfl⟩ := List.mem_map.mp m
  let regs := used (source p)
  have ok := h _ (List.mem_map_of_mem hx)
  exact ((evaluate (fun _ => 0) id (initial regs xs _) ok).2).sublist (List.filter_sublist.map _)

theorem no_result (xs : Code E) (t : Table) (h : NoResult (xs.map Branch.lower)) :
    NoResult ((xs.map (update t)).map Branch.lower) := by
  intro d src f mem
  obtain ⟨_, hi, eq⟩ := List.mem_map.mp mem
  obtain ⟨i, orig, rfl⟩ := List.mem_map.mp hi
  have same : Branch.lower i = Op.effect d src f := by
    cases i with
    | select dst c y n =>
      cases c with
      | plain k => cases he : t k <;> simp only [update, he] at eq <;> contradiction
      | _ => contradiction
    | _ => exact eq
  exact h _ _ _ (List.mem_map.mpr ⟨_, orig, same⟩)

theorem effects (p : CFG E) (h : TargetPass.ScalarEffects (source p)) :
    TargetPass.ScalarEffects (source (run p)) := by
  apply (effects_iff _).mpr
  intro b mem d src f hit
  obtain ⟨_, m, rfl⟩ := List.mem_map.mp mem
  obtain ⟨xs, hx, rfl⟩ := List.mem_map.mp m
  have ok := (effects_iff _).mp h _ (List.mem_map_of_mem hx)
  exact no_result xs (choose (used (source p)) xs) ok _ _ _
    ((List.filter_sublist.map _).subset hit)

theorem defs (p : CFG E) :
    (definitions (source (run p))).Sublist (definitions (source p)) := by
  simp only [source, run, List.map_map, Function.comp_def]
  apply definitions_map
  intro xs _
  let t := choose (used (source p)) xs
  rw [← writes_eq t xs]
  exact (List.filter_sublist.map _).filterMap destination

theorem sound (p : CFG E) (h : Valid (source p)) : Scalar.Preserves p (run p) := by
  refine ⟨valid _, effects _, defs _, ?_⟩
  intro pc
  have eq : source (run p) = p.map (plan p).after := by
    simp only [source, run, plan, List.map_map, Function.comp_def]
  rw [eq]
  exact Fusion.sound _ _ _ (checked p h)

#print axioms checked
#print axioms valid
#print axioms effects
#print axioms defs
#print axioms sound
end Optimizer.Mir.Compare

namespace Optimizer.Mir.Optimization
open MirDce Uses
open Branch (CFG source)

variable {E : Type} {t : Target}

structure Legal (t : Target) (p : CFG E) : Prop where
  localSSA : Valid (source p)
  unique : (definitions (source p)).Nodup
  effects : t = .x86 → TargetPass.ScalarEffects (source p)

inductive Phase : Target → Type where
  | immediate {t : Target} : Phase t
  | simplifySelect : Phase .x86
  | fuseCompareSelect : Phase .arm64
  | eliminate {t : Target} (allocated : Bool) : Phase t
  | branch (stage : Branch.Stage) : Phase stage.target

def step (p : CFG E) : {t : Target} → Phase t → CFG E
  | _, .immediate => p.map (List.map Scalar.identityFold)
  | _, .fuseCompareSelect => Compare.run p
  | _, .simplifySelect => p.map (List.map Scalar.selectFold)
  | .arm64, .eliminate _ => Removal.arm p
  | .x86, .eliminate a => Removal.x86 a p
  | _, .branch stage => Branch.run stage p

def run (p : CFG E) (phases : List (Phase t)) := phases.foldl (fun p phase => step p phase) p

theorem step_sound (p : CFG E) (phase : Phase t) (h : Legal t p) :
    Scalar.Preserves p (step p phase) := by
  cases phase with
  | immediate => exact Scalar.immediate p
  | fuseCompareSelect => exact Compare.sound _ h.localSSA
  | simplifySelect => exact Scalar.select p
  | eliminate a =>
    cases t with
    | arm64 => exact Removal.arm_sound p
    | x86 => exact Removal.x86_sound a p
  | branch stage =>
    exact ⟨Branch.run_valid _ _, Branch.run_effects _ _, Branch.run_defs _ _,
      fun pc => Branch.run_sound stage pc p h.localSSA⟩

theorem valid {p q : CFG E} (h : Legal t p) (pres : Scalar.Preserves p q) :
    Legal t q :=
  ⟨pres.valid h.localSSA, h.unique.sublist pres.defs, fun eq => pres.effects (h.effects eq)⟩

/-- All initial states, including arbitrary memory and predecessor snapshots,
    for every finite prefix of every execution. No conditions on intermediate
    programs are needed from the caller. -/
theorem sound (p : CFG E) (phases : List (Phase t)) (h : Legal t p) :
    Legal t (run p phases) ∧
    ∀ pc : E → Nat, trace pc (source (run p phases)) = trace pc (source p) := by
  induction phases generalizing p with
  | nil => exact ⟨h, fun _ => rfl⟩
  | cons phase phases ih =>
    have one := step_sound p phase h
    obtain ⟨ok, eq⟩ := ih _ (valid h one)
    exact ⟨ok, fun pc => (eq pc).trans (one.sound pc)⟩

theorem indexed (p : CFG E) (phases : List (Phase .x86)) (h : Legal .x86 p) (a : Bool) :
    let q := run p phases
    let remove := Projected.removePhis a
    (∃ bits, Index.Marks remove (source q) bits) ∧
    ∀ bits, Index.Marks remove (source q) bits →
      source (step q (.eliminate (t := .x86) a)) = TargetPass.x86Sweep remove bits (source q) ∧
      ∀ pc : E → Nat, trace pc (TargetPass.x86Sweep remove bits (source q)) = trace pc (source p) := by
  obtain ⟨ok, same⟩ := sound p phases h
  obtain ⟨terminates, eq⟩ := Index.sound _ ok.unique a
  exact ⟨terminates, fun bits done => ⟨Removal.x86_eq _ _ ok.unique _ done,
    fun pc => (eq bits done pc).trans (same pc)⟩⟩

#print axioms step_sound
#print axioms valid
#print axioms sound
#print axioms indexed
end Optimizer.Mir.Optimization

/- Reconstruct typed blocks for downstream optimizations. Changing
   a use never changes the evaluator, destinations, targets or roles. -/
namespace Optimizer.Mir.Copies
open MirDce Uses Flow Aliases
open Branch (CFG source)

variable {E : Type} {g : Graph} {p : CFG E} {t : Target}

def operand (f : Reg → Reg) : Branch.Rhs E → Branch.Rhs E
  | .compare l r cmp => .compare (f l) (f r) cmp
  | .immediate l cmp => .immediate (f l) cmp
  | .zero l ne => .zero (f l) ne
  | .load read => .load read

def condition (f : Reg → Reg) : Select.Condition → Select.Condition
  | .plain c => .plain (f c)
  | .cmp x y cmp => .cmp (f x) (f y) cmp
  | .imm x cmp => .imm (f x) cmp
  | .guarded g x y cmp => .guarded (f g) (f x) (f y) cmp

def changeUses (f : Reg → Reg) : Branch.Inst E → Branch.Inst E
  | .assign mode d x rhs => .assign mode d (f x) rhs
  | .select d c y n => .select d (condition f c) (f y) (f n)
  | .producer d rhs => .producer d (operand f rhs)
  | .branch x c y n jump => .branch (f x) c y n jump
  | .other i => .other (rename f i)

theorem lower_change (f : Reg → Reg) (i : Branch.Inst E) :
    Branch.lower (changeUses f i) = rename f (Branch.lower i) := by
  cases i with
  | producer d rhs =>
    cases rhs <;> simp only [changeUses, Branch.lower, operand, rename, Branch.Rhs.inputs,
      List.map_cons, List.map_nil]
    all_goals congr 1
    all_goals funext e xs; cases xs with
      | nil => rfl
      | cons _ tail => cases tail <;> rfl
  | select d c =>
    cases c <;> simp only [changeUses, Branch.lower, condition, Select.original, Mir.lower, rename,
      Select.Condition.inputs, List.cons_append, List.nil_append, List.map_cons, List.map_nil]
    all_goals congr 1
    all_goals
      funext e xs
      match xs with
      | [] | [_] | [_,_] | [_,_,_] | [_,_,_,_] | _::_::_::_::_::_ => rfl
  | _ => rfl

def typed (t : Target) (rounds : Nat) (p : CFG E) :=
  let a := table t (analyze t p rounds) p
  let ids := definitions (source p)
  let rep := match t with
    | .arm64 => resolve a ids
    | .x86 => fun d => (collapse ids a d).getD d
  let keys := match t with
    | .arm64 => a
    | .x86 => collapse ids a
  (p.map (List.map (changeUses rep))).map (List.filter (retain keys ∘ Branch.lower))

theorem typed_eq (t : Target) (rounds : Nat) (p : CFG E) :
    source (typed t rounds p) = optimize t rounds p := by
  cases t <;>
    simp [typed, source, optimize, run, Flow.x86, propagate, Flow.sweep, renamed, List.map_map,
      Function.comp_def, List.filter_map, lower_change]

theorem local_ok {s : Scope} {xs : List (Op E)} (valid : Defined s xs)
    (unique : (writes xs).Nodup) (fresh : ∀ r ∈ writes xs, ¬s r) : LocalSSA xs := by
  induction xs generalizing s with
  | nil => intro pre i rest h; simp at h
  | cons i xs ih =>
    obtain ⟨_, nd, after⟩ := fresh_cons unique fresh
    apply local_cons.mpr
    exact ⟨fun d eq mem => after d mem (.inr eq), fun d use mem => fresh d mem (valid.1 d use),
      ih valid.2 nd after⟩

theorem local_ssa {q : MirDce.Program E} (h : SSA g q) : Valid q := by
  intro xs m
  obtain ⟨b, hb, rfl⟩ := List.mem_iff_getElem.mp m
  have ok := local_ok (h.uses b) (h.distinct b) (fun r mem => h.fresh mem)
  simpa only [block, List.getElem?_eq_getElem hb, Option.getD_some] using ok

theorem preserve_effects {q : MirDce.Program E} (eff : TargetPass.ScalarEffects q)
    (f : Reg → Reg) (a : Table) : TargetPass.ScalarEffects (propagate a f q) := by
  intro d args fn mem
  obtain ⟨_, blockMem, here⟩ := List.mem_flatten.mp mem
  obtain ⟨_, before, rfl⟩ := List.mem_map.mp blockMem
  obtain ⟨xs, valid, rfl⟩ := List.mem_map.mp before
  obtain ⟨i, hi, eq⟩ := List.mem_map.mp (List.mem_filter.mp here).1
  cases i with
  | defn => contradiction
  | effect k ys act =>
    cases eq
    exact eff _ _ _ (List.mem_flatten.mpr ⟨_, valid, hi⟩)

theorem legal (h : SSA g (source p)) {c : Control E} (cfg : Realizes g (source p) c)
    (eff : t = .x86 → TargetPass.ScalarEffects (source p)) (rounds : Nat) :
    Optimization.Legal t (typed t rounds p) := by
  have ok := (all_inputs t rounds h cfg).1
  constructor
  · rw [typed_eq]; exact local_ssa ok
  · rw [typed_eq]; exact ok.unique
  · intro eq
    subst t
    rw [typed_eq]
    exact preserve_effects (eff rfl) _ _

theorem pipeline (h : SSA g (source p)) {c : Control E} (cfg : Realizes g (source p) c)
    (eff : t = .x86 → TargetPass.ScalarEffects (source p))
    (rounds : Nat) (phases : List (Optimization.Phase t)) :
    let q := Optimization.run (typed t rounds p) phases
    Optimization.Legal t q ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  obtain ⟨valid, same⟩ := Optimization.sound _ phases (legal h cfg eff rounds)
  refine ⟨valid, fun e start r n => ?_⟩
  rw [same c.pc, typed_eq]
  exact (all_inputs t rounds h cfg).2.2 e start r n

#print axioms lower_change
#print axioms typed_eq
#print axioms local_ssa
#print axioms preserve_effects
#print axioms legal
#print axioms pipeline
end Optimizer.Mir.Copies

/- The x86 regression has layout 0,1,2,3,4 and executes 0,3,2,1,4.
   A single lookup in the old table would leave a use of deleted v2.
   Observe both a store in block 1 and a phi input at block 4. -/
namespace Optimizer.Mir.Copies.Examples
open MirDce Uses Flow
open Branch (CFG source)

structure Env where
  pc : Nat
  prev : Option Nat
  input : Word
  log : List Word

def c : Control Env := ⟨Env.pc, Env.prev⟩
def g : Graph :=
  ⟨0, fun _ => False, fun x y => (x,y) ∈ [(0,3), (3,2), (2,1), (1,4)]⟩

def go (here next : Nat) : Branch.Inst Env :=
  .other (.effect none [] fun e _ => ({e with pc := next, prev := some here}, 0))

def store (d : Reg) : Branch.Inst Env :=
  .other (.effect none [d] fun e vs => ({e with log := e.log ++ vs}, 0))

def code : CFG Env :=
  [[.producer 0 (.load Env.input), go 0 3],
   [.assign .x86 3 2 .mov, store 3, go 1 4],
   [.assign .x86 2 1 .mov, go 2 1],
   [.assign .x86 1 0 .mov, go 3 2],
   [.other (.defn 4 true [3] fun _ vs => vs[0]?.getD 0), store 4, go 4 5]]

def p := source code

private theorem prev {q b : Nat} (ne : q ≠ 0) (unique : ∀ j, g.edge j q → j = b)
    {r : Reg} (ready : r ∈ writes (block p b)) : incoming g p q r := by
  intro a v
  cases v with
  | first => exact False.elim (ne rfl)
  | step _ edge => exact .inr (by rw [unique _ edge]; exact ready)

private theorem visits (v : Nat) (h : v < 5) : ∃ s, Visit g p v s := by
  have start : Visit g p 0 g.inputs := .first
  have b3 := Visit.step (q := 3) start (by simp [g])
  have b2 := Visit.step (q := 2) b3 (by simp [g])
  have b1 := Visit.step (q := 1) b2 (by simp [g])
  have b4 := Visit.step (q := 4) b1 (by simp [g])
  match v with
  | 0 => exact ⟨_, start⟩
  | 1 => exact ⟨_, b1⟩
  | 2 => exact ⟨_, b2⟩
  | 3 => exact ⟨_, b3⟩
  | 4 => exact ⟨_, b4⟩
  | _+5 => omega

theorem valid : SSA g p := by
  constructor
  · exact fun _ _ => id
  · change ([0, 3, 2, 1, 4] : List Reg).Nodup
    decide
  · exact visits
  · intro b
    match b with
    | 0 => exact ⟨by simp [p, source, code, Branch.lower, ordinary, reads, Branch.Rhs.inputs],
        by simp [Defined, go, Branch.lower, ordinary, reads]⟩
    | 1 =>
      have live : incoming g p 1 2 := prev (b := 2) (by decide) (by simp [g]) (by
        change (2 : Reg) ∈ [2]; simp)
      simp [Defined, p, source, code, block, go, store, ordinary, reads, Branch.lower, Mir.lower, add,
        destination] at live ⊢
      exact live
    | 2 =>
      have live : incoming g p 2 1 := prev (b := 3) (by decide) (by simp [g]) (by
        change (1 : Reg) ∈ [1]; simp)
      simp [Defined, p, source, code, block, go, ordinary, reads, Branch.lower, Mir.lower] at live ⊢
      exact live
    | 3 =>
      have live : incoming g p 3 0 := prev (b := 0) (by decide) (by simp [g]) (by
        change (0 : Reg) ∈ [0]; simp)
      simp [Defined, p, source, code, block, go, ordinary, reads, Branch.lower, Mir.lower] at live ⊢
      exact live
    | 4 =>
      simp [Defined, p, source, code, block, go, store, ordinary, reads, Branch.lower, add, destination]
    | k+5 =>
      have stop : p.length ≤ k+5 := by change 5 ≤ _; omega
      simp [Defined, block, List.getElem?_eq_none stop]

theorem realizes : Realizes g p c := by
  constructor
  · rintro ⟨b, prior, input, log⟩ legal
    change Phis _ _ (block p b)
    match b with
    | 0 | 1 | 2 | 3 =>
      simp [Phis, PhiReads, p, source, code, block, go, store, Branch.lower, Mir.lower]
    | 4 =>
      have edge : prior = some 1 := by
        cases prior <;> simp [c, Control.legal, g] at legal ⊢
        exact legal
      subst prior
      refine ⟨?_, ?_⟩
      · apply selected (k := 0) (v := 3) rfl
        exact Or.inr (show (3 : Reg) ∈ [3] from List.mem_cons_self)
      · simp [Phis, PhiReads, store, go, Branch.lower]
    | k+5 =>
      have stop : p.length ≤ k+5 := by change 5 ≤ _; omega
      simp [Phis, block, List.getElem?_eq_none stop]
  · rintro ⟨b, prior, input, log⟩ _ hb r
    change b < 5 at hb
    match b with
    | 0 | 1 | 2 | 3 | 4 =>
      simp [p, source, code, block, go, store, Branch.lower, Mir.lower, c, g, exec]
    | _+5 => omega

def once :=
  let a := table .x86 (analyze .x86 code 0) code
  propagate a (fun x => (a x).getD x) p

def result (q : MirDce.Program Env) (v : Word) :=
  ((trace c.pc q 5 (⟨0, none, v, []⟩, fun _ => 0))[4]?).map Env.log

theorem dangling : result once 1 = some [0, 0] ∧ result p 1 = some [1, 1] :=
  ⟨rfl, rfl⟩

theorem fixed (v : Word) :
    result (optimize .x86 0 code) v = some [v, v] := by
  unfold result
  rw [(all_inputs .x86 0 valid realizes).2.2 _ ⟨rfl, rfl⟩]
  rfl

theorem rewritten :
    reads ((block (optimize .x86 0 code) 1)[0]?.getD (Branch.lower (store 9))) = [0] ∧
    reads ((block (optimize .x86 0 code) 4)[0]?.getD (Branch.lower (store 9))) = [0] :=
  ⟨rfl, rfl⟩

def narrow (t : Target) : CFG Env :=
  [[.producer 0 (.load Env.input), .assign t 1 0 .mov32, .assign t 2 1 .mov32, store 2]]

-- The first truncation must remain, and the second becomes redundant.
#guard ((optimize .x86 1 (narrow .x86)).map List.length) == [3]
#guard ((optimize .arm64 1 (narrow .arm64)).map List.length) == [3]

#print axioms dangling
#print axioms fixed
#print axioms rewritten
#print axioms valid
#print axioms realizes
end Optimizer.Mir.Copies.Examples

/- Regression cases check the shape of the optimized code. The general
   trace theorem is independent of these examples. -/
namespace Optimizer.Mir.Optimization.Examples
open MirDce
open Branch (CFG)

private def jump (_ target : Nat) := target
private def loadTest (ne : Bool) : CFG Nat :=
  [[.producer 1 (.load (BitVec.ofNat 64)), .producer 2 (.zero 1 ne),
    .branch 2 .branch 17 29 jump]]

private def stages : List (Phase .x86) := [.branch .x86Register, .branch .x86Memory]

theorem zero_load :
    run (loadTest false) stages =
      [[.other (.effect none [] (fun e _ => (if (BitVec.ofNat 64) e != 0 then 29 else 17, 0)))]] ∧
    run (loadTest true) stages =
      [[.other (.effect none [] (fun e _ => (if (BitVec.ofNat 64) e != 0 then 17 else 29, 0)))]] :=
  ⟨rfl, rfl⟩

private def observe (args : List Reg) : Branch.Inst Nat :=
  .other (.effect none args fun e values => (e + (values.headD 0).toNat, 0))

private def shared : CFG Nat :=
  loadTest false ++ [[.other (.defn 3 true [1] (fun _ args => args.headD 0)), observe [3]]]

/-- The first fold is legal, the phi prevents the second fold. -/
theorem phi_use :
    run shared stages =
      [[.producer 1 (.load (BitVec.ofNat 64)), .branch 1 (.zeroTest false) 17 29 jump],
       [.other (.defn 3 true [1] (fun _ args => args.headD 0)), observe [3]]] := rfl

private def cmp (x y : Word) := decide (x < y)
private def crossing : CFG Nat :=
  [[.producer 3 (.compare 0 1 cmp),
    .producer 4 (.zero 2 false), observe [1],
    .select 5 (.plain 3) 1 2, .select 6 (.plain 4) 5 2, observe [6]]]

theorem overlapping :
    run crossing [.fuseCompareSelect] =
      [[observe [1], .select 5 (.cmp 0 1 cmp) 1 2,
        .select 6 (.imm 2 (Branch.zeroTest false)) 5 2, observe [6]]] := rfl

private def equal : CFG Nat :=
  [[.producer 2 (.zero 1 true), .select 3 (.plain 2) 1 1, observe [3]]]

-- Simplification makes the comparison dead. Neither stage alone reaches
-- the same two-instruction block.
#guard (run equal [.simplifySelect] |>.map List.length) == [3]
#guard (run equal [.eliminate (t := .x86) false] |>.map List.length) == [3]
#guard (run equal [.simplifySelect, .eliminate false] |>.map List.length) == [2]
#guard (run crossing [.fuseCompareSelect, .eliminate false] |>.map List.length) == [4]

#print axioms zero_load
#print axioms phi_use
#print axioms overlapping
end Optimizer.Mir.Optimization.Examples
