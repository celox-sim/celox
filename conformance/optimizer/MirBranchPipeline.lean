import MirBranch
import MirPipeline

/- Operational version of the x86-64 work loop. The only persistent data
   are its stack and one bit per scalar VReg. "done" is proof state. -/
namespace Optimizer.MirDce.Bitmap
open Worklist

abbrev Bits := Reg → Bool

structure State where
  bits : Bits
  stack : List Reg

def push (s : State) (x : Reg) : State :=
  let (bit, add) := Projected.x86Mark (s.bits x)
  ⟨fun k => if k = x then bit else s.bits k, if add then x :: s.stack else s.stack⟩

def pushAll (s : State) (xs : List Reg) := xs.foldl push s

def start (roots : List Reg) := pushAll ⟨fun _ => false, []⟩ roots

inductive Drains (g : Graph Reg) : State → Bits → Prop where
  | empty (b : Bits) : Drains g ⟨b, []⟩ b
  | pop {bits x tail result}
      (next : Drains g (pushAll ⟨bits, tail⟩ (inputs x g)) result) :
      Drains g ⟨bits, x :: tail⟩ result

theorem Drains.unique {g s b c} (h : Drains g s b) (k : Drains g s c) : b = c := by
  induction h with
  | empty => cases k; rfl
  | pop _ ih => cases k with | pop step => exact ih step

private structure Invariant (done : List Reg) (s : State) : Prop where
  bitmap : ∀ r, s.bits r ↔ r ∈ done ∨ r ∈ s.stack
  unique : s.stack.Nodup
  fresh : ∀ r ∈ s.stack, r ∉ done

private theorem push_spec {s done} (h : Invariant done s) (x : Reg) :
    (push s x).stack = Worklist.push .onPush done s.stack x ∧ Invariant done (push s x) := by
  have spec := h.bitmap x
  by_cases seen : s.bits x
  · have dup := spec.mp seen
    have unchanged : push s x = s := by
      cases s with
      | mk b xs =>
        change b x = true at seen
        simp [push, Projected.mark_policy, seen]
        funext r
        by_cases eq : r = x <;> simp [eq, seen]
    rw [unchanged, Worklist.push, if_pos dup]
    exact ⟨rfl, h⟩
  · have absent := mt spec.mpr seen
    obtain ⟨hd, ht⟩ := not_or.mp absent
    simp only [push, Projected.mark_policy, seen, Bool.not_false, ↓reduceIte,
      Worklist.push, if_neg absent]
    refine ⟨trivial, ?_, List.nodup_cons.mpr ⟨ht, h.unique⟩, ?_⟩
    · intro r
      by_cases e : r = x
      · subst r; simp
      · simpa [e] using h.bitmap r
    · intro r hr
      rcases List.mem_cons.mp hr with rfl | mem
      · exact hd
      · exact h.fresh r mem

private theorem push_all_spec {s done} (h : Invariant done s) (xs : List Reg) :
    (pushAll s xs).stack = enqueue .onPush done s.stack xs ∧ Invariant done (pushAll s xs) := by
  induction xs generalizing s with
  | nil => exact ⟨rfl, h⟩
  | cons x xs ih =>
    obtain ⟨head, step⟩ := push_spec h x
    obtain ⟨tail, done⟩ := ih step
    rw [head] at tail
    exact ⟨tail, done⟩

private theorem drains_run (g : Graph Reg) (done todo : List Reg) (bits : Bits)
    (h : Invariant done ⟨bits, todo⟩) :
    Drains g ⟨bits, todo⟩ (Worklist.run .onPush g done todo).contains := by
  fun_induction Worklist.run .onPush g done todo generalizing bits
  case case1 done =>
    have eq : done.contains = bits := by
      funext r
      apply Bool.eq_iff_iff.mpr
      simpa using (h.bitmap r).symm
    rw [eq]
    exact .empty _
  case case2 done x tail seen _ =>
    exact False.elim (h.fresh x List.mem_cons_self seen)
  case case3 done x tail _ ih =>
    have inv : Invariant (x :: done) ⟨bits, tail⟩ := by
      obtain ⟨new, uniq⟩ := List.nodup_cons.mp h.unique
      refine ⟨?_, uniq, ?_⟩
      · intro r
        have eq := h.bitmap r
        simp only [List.mem_cons] at eq ⊢
        grind only
      · intro r hr
        have ne : r ≠ x := fun e => new (e ▸ hr)
        exact fun mem => (List.mem_cons.mp mem).elim ne
          (h.fresh r (List.mem_cons_of_mem _ hr))
    obtain ⟨stack, inv⟩ := push_all_spec inv (inputs x g)
    apply Drains.pop
    rw [← stack] at ih ⊢
    exact ih _ inv

/-- Existence of a finite derivation rules out nontermination of the
    actual stack loop, including on disconnected, cyclic phi graphs. -/
theorem terminates (g : Graph Reg) (roots : List Reg) :
    Drains g (start roots) (Worklist.mark .onPush g roots).contains := by
  have inv : Invariant [] ⟨fun _ => false, []⟩ := by constructor <;> simp
  obtain ⟨stack, h⟩ := push_all_spec inv roots
  rw [Worklist.mark_eq_run]
  unfold start
  rw [← stack]
  exact drains_run _ _ _ _ h

#print axioms terminates
#print axioms Drains.unique
end Optimizer.MirDce.Bitmap

/- Compose the rules generated from rustc with the two different MIR
   elimination algorithms. The source can contain arbitrary other operations. -/
namespace Optimizer.Mir.TargetPass
open MirDce
variable {E : Type}

def immediate (t : Target) : Inst (Op E) → Inst (Op E)
  | .assign d x e => .assign d x (match t with
    | .arm64 => arm64Rules e
    | .x86 => x86Rules e)
  | .other op => .other op

def foldBlocks (t : Target) (p : Blocks E) := p.map (List.map (immediate t))

theorem fold_sound (t : Target) (p : Blocks E) :
    interpret t (foldBlocks t p) = interpret t p := by
  have eq : (immediate t : Inst (Op E) → _) = rewrite t := by
    funext i
    cases i <;> cases t <;> simp [immediate, arm64_eq, x86_eq, rewrite]
  rw [foldBlocks, eq, interpret_rewrite]

def armKeep (used : List Reg) : Op E → Bool
  | .defn d true .. => used.contains d
  | .defn d false .. => Projected.armKeep false (some (used.contains d))
  | .effect dst .. => Projected.armKeep true (dst.map used.contains)

def armSweep (p : MirDce.Program E) := p.map (List.filter (armKeep (used p)))

theorem arm_sweep (p : MirDce.Program E) : armSweep p = sweep p := by
  have eq : (armKeep (used p) : Op E → _) = keep (used p) := by
    funext i
    cases i with
    | defn _ phi => cases phi <;> rfl
    | effect => simp [armKeep, Projected.armKeep_eq, keep]
  rw [armSweep, eq]
  rfl

def armEliminate (p : MirDce.Program E) : MirDce.Program E :=
  let q := armSweep p
  if q.flatten.length < p.flatten.length then armEliminate q else p
termination_by p.flatten.length
decreasing_by assumption

theorem arm_eq (p : MirDce.Program E) : armEliminate p = dce p := by
  rw [armEliminate, dce, arm_sweep]
  split
  · exact arm_eq (sweep p)
  · rfl
termination_by p.flatten.length
decreasing_by assumption

/-- The arithmetic pipeline also uses a narrower representation in which
    effects have no scalar destination. Scalar DCE itself accepts both forms. -/
def ScalarEffects (p : MirDce.Program E) :=
  ∀ d src f, Op.effect d src f ∈ p.flatten → d = none

/-- On x86 the only observable instruction defining a scalar is a flag
    publication. Its scratch still counts for allocation and SSA uniqueness. -/
def removable : Op E → Option Reg
  | .defn d true .. => some d
  | .defn d false .. => Projected.x86Candidate false (some d)
  | .effect dst .. => Projected.x86Candidate dst.isSome dst

def edges (ops : List (Op E)) : Worklist.Graph Reg :=
  ops.flatMap fun i => ((removable i).map fun d => (d, reads i)).toList

def roots (ops : List (Op E)) : List Reg :=
  ops.flatMap fun i => if (removable i).isNone then reads i else []

/-- Seeding from every operand of a retained effect keeps the condition
    live even when no subsequent instruction reads the scratch. -/
theorem classify (ops : List (Op E)) :
    edges ops = graph ops ∧ roots ops = effects ops := by
  induction ops with
  | nil => exact ⟨rfl, rfl⟩
  | cons i ops ih =>
    simp only [edges, graph, roots, effects, List.flatMap_cons] at ih ⊢
    rw [ih.1, ih.2]
    cases i with
    | defn _ phi => cases phi <;> exact ⟨rfl, rfl⟩
    | effect dst => cases dst <;> exact ⟨rfl, rfl⟩

def x86Keep (remove : Bool) (bits : Bitmap.Bits) : Op E → Bool
  | .defn d true .. => Projected.keepPhi remove (bits d)
  | i => Projected.x86Keep ((removable i).map bits)

def x86Sweep (remove : Bool) (bits : Bitmap.Bits) (p : MirDce.Program E) :=
  p.map (List.filter (x86Keep remove bits))

def Marks (remove : Bool) (p : MirDce.Program E) (bits : Bitmap.Bits) :=
  Bitmap.Drains (graph p.flatten)
    (Bitmap.start (phiRoots remove p.flatten ++ effects p.flatten)) bits

theorem x86_sweep (remove : Bool) (p : MirDce.Program E)
    {bits} (done : Marks remove p bits) :
    x86Sweep remove bits p = eliminate remove p := by
  have eq : bits = (live remove p.flatten).contains := Bitmap.Drains.unique done
    (Bitmap.terminates _ _)
  subst bits
  apply List.map_congr_left
  intro b hb
  apply List.filter_congr
  intro i hi
  have mem := List.mem_flatten.mpr ⟨b, hb, hi⟩
  cases i with
  | effect dst => cases dst <;> rfl
  | defn d phi src f =>
    cases phi with
    | false => rfl
    | true =>
      cases remove with
      | true => rfl
      | false =>
        have marked := (retained_phi mem).1
        exact (List.contains_iff_mem.mpr marked).symm

theorem x86_sound (allocated : Bool) (p : MirDce.Program E) :
    let remove := Projected.removePhis allocated
    (∃ bits, Marks remove p bits) ∧
    ∀ bits, Marks remove p bits → ∀ pc : E → Nat, trace pc (x86Sweep remove bits p) = trace pc p := by
  refine ⟨⟨_, Bitmap.terminates _ _⟩, ?_⟩
  intro bits done pc
  rw [x86_sweep _ _ done, worklist_sound]

/-- Both pre- and post-allocation scalar elimination on x86. Post-allocation
    refers to the phi policy only. The interpreter still uses virtual registers. -/
def optimize (t : Target) (allocated : Bool) (p : Blocks E) : MirDce.Program E :=
  let q := interpret t (foldBlocks t p)
  match t with
  | .arm64 => armEliminate q
  | .x86 =>
    let remove := Projected.removePhis allocated
    x86Sweep remove (live remove q.flatten).contains q

theorem sound (t : Target) (allocated : Bool) (pc : E → Nat) (p : Blocks E) :
    trace pc (optimize t allocated p) = trace pc (interpret t p) := by
  simp only [optimize, fold_sound]
  cases t with
  | arm64 => rw [arm_eq, dce_sound]
  | x86 => exact (x86_sound allocated _).2 _ (Bitmap.terminates _ _) pc

#print axioms fold_sound
#print axioms arm_eq
#print axioms classify
#print axioms x86_sound
#print axioms sound

end Optimizer.Mir.TargetPass

namespace Optimizer.Mir.Select
open MirDce

/-- The condition includes all of its input registers in Rust operand
    order. An arbitrary pure comparison covers every CmpKind, immediate
    and guard, with no constraints on its truth value. -/
inductive Condition where
  | plain (cond : Reg)
  | cmp (lhs rhs : Reg) (test : Word → Word → Bool)
  | imm (lhs : Reg) (test : Word → Bool)
  | guarded (guard lhs rhs : Reg) (test : Word → Word → Bool)

def Condition.kind : Condition → SelectKind
  | .plain .. => .Select
  | .cmp .. => .CmpSelect
  | .imm .. => .CmpImmSelect
  | .guarded .. => .GuardedCmpSelect

def Condition.inputs : Condition → List Reg
  | .plain x | .imm x _ => [x]
  | .cmp x y _ => [x,y]
  | .guarded g x y _ => [g,x,y]

def Condition.eval : Condition → List Word → Word
  | .plain _, c :: y :: n :: _ => if c != 0 then y else n
  | .cmp _ _ f, a :: b :: y :: n :: _ => if f a b then y else n
  | .imm _ f, a :: y :: n :: _ => if f a then y else n
  | .guarded _ _ _ f, g :: a :: b :: y :: n :: _ => if g != 0 && f a b then y else n
  | _, _ => 0

inductive Instr (E : Type) where
  | select (dst : Reg) (c : Condition) (yes no : Reg)
  | other (i : Inst (Op E))

variable {E : Type}

def original : Instr E → Inst (Op E)
  | .select d c y n => .other (.defn d false (c.inputs ++ [y,n]) (fun _ args => c.eval args))
  | .other i => i

def simplify : Instr E → Inst (Op E)
  | .select d c y n =>
    match selectRule d y n c.kind with
    | some (dst, src) => .assign dst src .mov
    | none => original (.select d c y n)
  | .other i => i

theorem step_sound (i : Instr E) (snap : File) (s : State E) :
    MirDce.step snap (Mir.lower .x86 (simplify i)) s =
    MirDce.step snap (Mir.lower .x86 (original i)) s := by
  cases i with
  | other => rfl
  | select d c y n =>
    by_cases same : y = n
    · subst n
      cases c <;> simp [simplify, select_eq, MirDce.step, Mir.lower, original, exec, Condition.inputs, Condition.eval,
        Mir.eval]
    · simp [simplify, select_eq, same]

def blocks (f : Instr E → Inst (Op E)) (p : List (List (Instr E))) := p.map (List.map f)

theorem sound (pc : E → Nat) (p : List (List (Instr E))) :
    trace pc (interpret .x86 (blocks simplify p)) =
      trace pc (interpret .x86 (blocks original p)) := by
  simp only [blocks, interpret, List.map_map, Function.comp_def]
  exact trace_map_steps _ _ _ _ (fun i _ => step_sound i)

/-- Eliminating a select can make its entire predicate cone dead. The
    worklist runs on the new read sets, not on counts from the input. -/
theorem pipeline (allocated : Bool) (pc : E → Nat) (p : List (List (Instr E))) :
    trace pc (TargetPass.optimize .x86 allocated (blocks simplify p)) =
      trace pc (interpret .x86 (blocks original p)) :=
  (TargetPass.sound .x86 allocated pc _).trans (sound pc p)

#print axioms sound
#print axioms pipeline
end Optimizer.Mir.Select

/- Scan complete input blocks. Every other operation (including a phi)
   is preserved and participates in the global use count. -/
namespace Optimizer.Mir.Branch
open MirDce Uses

inductive Inst (E : Type) where
  | producer (dst : Reg) (rhs : Rhs E)
  | branch (cond : Reg) (consumer : Consumer) (yes no : Nat) (jump : E → Nat → E)
  | assign (t : Target) (dst src : Reg) (rhs : Mir.Rhs)
  | select (dst : Reg) (c : Select.Condition) (yes no : Reg)
  | other (i : Op E)

variable {E : Type}

def lower : Inst E → Op E
  | .producer dst rhs => .defn dst false rhs.inputs rhs.value
  | .branch cond c yes no jump =>
    .effect none [cond] fun e args => (jump e (if c.test (args.headD 0) then yes else no), 0)
  | .assign t d x e => Mir.lower t (.assign d x e)
  | .select d c y n => Mir.lower .x86 (Select.original (.select d c y n))
  | .other i => i

structure Found (E : Type) where
  pre : List (Inst E)
  rhs : Rhs E
  gap : List (Inst E)

-- Equivalent to rposition(def == cond) on the forward input. The gap
-- check in Candidate.allowed restricts adjacent-only cases.
def search (d : Reg) : List (Inst E) → List (Inst E) → Option (Found E)
  | [], _ => none
  | .producer k rhs :: rest, gap =>
    if k = d then some ⟨rest.reverse, rhs, gap⟩
    else search d rest (.producer k rhs :: gap)
  | i :: rest, gap =>
    if destination (lower i) = some d then none else search d rest (i :: gap)

theorem found {d : Reg} {xs : List (Inst E)} {gap : List (Inst E)} {a : Found E}
    (hit : search d xs gap = some a) :
    xs.reverse ++ gap = a.pre ++ .producer d a.rhs :: a.gap ∧
      (d ∉ writes (gap.map lower) → d ∉ writes (a.gap.map lower)) := by
  induction xs generalizing gap with
  | nil => contradiction
  | cons i xs ih =>
    have later (miss : destination (lower i) ≠ some d)
        (h : search d xs (i :: gap) = some a) :
        (i :: xs).reverse ++ gap = a.pre ++ .producer d a.rhs :: a.gap ∧
          (d ∉ writes (gap.map lower) → d ∉ writes (a.gap.map lower)) := by
      refine ⟨by simpa using (ih h).1, fun m => (ih h).2 ?_⟩
      intro mem
      obtain ⟨j, hj, eq⟩ := List.mem_filterMap.mp mem
      rcases List.mem_cons.mp hj with rfl | hj
      · contradiction
      · exact m (List.mem_filterMap.mpr ⟨_, hj, eq⟩)
    cases i with
    | producer k rhs =>
      simp only [search] at hit
      split at hit
      · rename_i hk
        subst k
        cases hit
        exact ⟨by simp, id⟩
      · rename_i hk
        exact later (by simp [lower, destination, hk]) hit
    | branch => exact later (by simp [lower, destination]) hit
    | other | assign | select =>
      simp only [search] at hit
      split at hit
      · contradiction
      · exact later (by assumption) hit

def Found.toCandidate (a : Found E) (d : Reg) (c : Consumer) (yes no : Nat)
    (jump : E → Nat → E) : Candidate E :=
  ⟨a.pre.map lower, d, a.rhs, a.gap.map lower, c, yes, no, jump⟩

def markRev (xs : List (Inst E)) : Block E :=
  match xs with
  | .branch d c yes no jump :: rest =>
    match search d rest [] with
    | some a => .candidate (a.toCandidate d c yes no jump)
    | none => .unchanged (xs.reverse.map lower)
  | _ => .unchanged (xs.reverse.map lower)

def mark (xs : List (Inst E)) := markRev xs.reverse

theorem markRev_eq (ys : List (Inst E)) : before (markRev ys) = ys.reverse.map lower := by
  unfold markRev
  split
  · rename_i d c yes no jump rest
    split
    · rename_i a hit
      have h := (found hit).1
      simp only [List.append_nil] at h
      simp only [List.reverse_cons, List.map_append, h, List.map_cons, List.map_nil,
        List.append_assoc, List.cons_append, before, Candidate.before, Found.toCandidate]
      rfl
    · rfl
  · rfl

theorem mark_eq (xs : List (Inst E)) : before (mark xs) = xs.map lower := by
  simp [mark, markRev_eq]

def source (p : List (List (Inst E))) := p.map (List.map lower)

theorem all_inputs (stage : Stage) (pc : E → Nat) (p : List (List (Inst E)))
    (ssa : ∀ b ∈ source p, LocalSSA b) :
    trace pc (optimize stage (p.map mark)) = trace pc (source p) := by
  have same : (p.map mark).map before = source p := by
    simp [List.map_map, Function.comp_def, mark_eq, source]
  rw [sound stage pc (p.map mark), same]
  intro b hb
  apply ssa
  rw [← same]
  exact List.mem_map.mpr ⟨_, hb, rfl⟩

#print axioms found
#print axioms mark_eq
#print axioms all_inputs
end Optimizer.Mir.Branch

namespace Optimizer.Mir
open MirDce
namespace Uses
variable {E : Type} {i : Op E} {xs ys : List (Op E)}

theorem writes_mono (sub : xs ⊆ ys) : writes xs ⊆ writes ys := by
  intro d h
  obtain ⟨op, mem, eq⟩ := List.mem_filterMap.mp h
  exact List.mem_filterMap.mpr ⟨_, sub mem, eq⟩

theorem local_cons :
    LocalSSA (i :: xs) ↔
      (∀ d, destination i = some d → d ∉ writes xs) ∧
      (∀ k ∈ ordinary i, k ∉ writes (i :: xs)) ∧ LocalSSA xs := by
  constructor
  · intro h
    exact ⟨(h [] i xs rfl).1, (h [] i xs rfl).2,
      fun pre op rest eq => h (i :: pre) op rest (by rw [eq]; rfl)⟩
  · rintro ⟨fresh, reads, rest⟩ pre op tail eq
    cases pre with
    | nil => cases eq; exact ⟨fresh, reads⟩
    | cons j pre => exact rest pre op tail (List.cons.inj eq).2

theorem LocalSSA.sublist (h : LocalSSA ys) (sub : xs.Sublist ys) : LocalSSA xs := by
  induction sub with
  | slnil => exact h
  | cons _ _ ih => exact ih (local_cons.mp h).2.2
  | cons_cons a sub ih =>
    obtain ⟨fresh, read, tail⟩ := local_cons.mp h
    exact local_cons.mpr ⟨fun d eq mem => fresh d eq (writes_mono sub.subset mem),
      fun k hk mem => read k hk (writes_mono (sub.cons_cons a).subset mem), ih tail⟩

theorem LocalSSA.append_effect (h : LocalSSA xs) (args : List Reg)
    (eval : E → List Word → E × Word) :
    LocalSSA (xs ++ [.effect none args eval]) := by
  induction xs with
  | nil =>
    apply local_cons.mpr
    refine ⟨by simp [destination], by simp [writes, destination], ?_⟩
    intro a i b eq
    simp at eq
  | cons a xs ih =>
    obtain ⟨dst, read, rest⟩ := local_cons.mp h
    apply local_cons.mpr
    refine ⟨?_, ?_, ih rest⟩
    · simpa [writes, destination] using dst
    · simpa [writes, destination] using read

/-- A new definition with the same name may discard inputs. -/
theorem map_ssa {α : Type} {a b : α → Op E} (items : List α)
    (dest : ∀ i, destination (b i) = destination (a i))
    (sub : ∀ i, ordinary (b i) ⊆ ordinary (a i))
    (h : LocalSSA (items.map a)) : LocalSSA (items.map b) := by
  have same (xs : List α) : writes (xs.map b) = writes (xs.map a) := by
    simp [writes, List.filterMap_map, Function.comp_def, dest]
  induction items with
  | nil => exact h
  | cons i xs ih =>
    obtain ⟨fresh, read, tail⟩ := local_cons.mp h
    apply local_cons.mpr
    refine ⟨?_, ?_, ih tail⟩
    · rw [dest, same]; exact fresh
    · intro k hk
      change k ∉ writes ((i :: xs).map b)
      rw [same]; exact read k (sub i hk)

def Valid (p : MirDce.Program E) := ∀ xs ∈ p, LocalSSA xs

def NoResult (b : List (Op E)) :=
  ∀ d src f, Op.effect d src f ∈ b → d = none

theorem effects_iff (p : MirDce.Program E) :
    TargetPass.ScalarEffects p ↔ ∀ b ∈ p, NoResult b := by
  constructor
  · exact fun h b hb d src f mem => h d src f (List.mem_flatten.mpr ⟨_, hb, mem⟩)
  · intro h d src f mem
    obtain ⟨b, hb, m⟩ := List.mem_flatten.mp mem
    exact h b hb d src f m

end Uses

namespace Branch
open Uses
variable {E : Type}

theorem Candidate.ssa (a : Candidate E) (h : LocalSSA a.before) : LocalSSA a.after := by
  have sub : (a.pre ++ a.gap).Sublist a.before :=
    List.Sublist.append (.refl _) ((List.sublist_append_left a.gap [a.original]).cons _)
  rw [after, ← List.append_assoc]
  exact (h.sublist sub).append_effect _ _

theorem Candidate.effects (a : Candidate E) (h : NoResult a.before) : NoResult a.after := by
  intro d src f mem
  simp only [after, List.mem_append, List.mem_singleton] at mem
  rcases mem with l | r | eq
  · exact h _ _ _ (List.mem_append_left _ l)
  · exact h _ _ _ (List.mem_append_right _ (List.mem_cons_of_mem _ (List.mem_append_left _ r)))
  · exact (Op.effect.inj eq).1

theorem preserved (stage : Stage) (p : List (Block E)) (P : List (Op E) → Prop)
    (change : ∀ a : Candidate E, P a.before → P a.after)
    (h : ∀ b ∈ p.map before, P b) : ∀ b ∈ optimize stage p, P b := by
  intro b hb
  obtain ⟨a, mem, rfl⟩ := List.mem_map.mp hb
  have old := h (before a) (List.mem_map_of_mem mem)
  cases a with
  | unchanged => exact old
  | candidate a =>
    simp only [plan, rewrite]
    split
    · exact change _ old
    · exact old

#print axioms Uses.LocalSSA.sublist
#print axioms Uses.map_ssa
#print axioms Candidate.ssa
#print axioms Candidate.effects
#print axioms preserved
end Branch
end Optimizer.Mir

/- Preserve the CompareImm zero predicate as a typed instruction. The
   later memory pass must see the *new* branch and the new use counts. -/
namespace Optimizer.Mir.Branch
open MirDce Uses

variable {E : Type}

def emit (a : Candidate E) : Inst E :=
  match a.rhs, a.consumer with
  | .zero lhs ne, .branch => .branch lhs (.zeroTest ne) a.yes a.no a.jump
  | _, _ => .other a.fused

theorem emit_eq (a : Candidate E) : lower (emit a) = a.fused := by
  obtain ⟨pre,d,rhs,gap,c,yes,no,jump⟩ := a
  cases rhs <;> cases c <;> rfl

def rewriteRev (stage : Stage) (regs : List Reg) (xs : List (Inst E)) : List (Inst E) :=
  match xs with
  | .branch d c yes no jump :: rest =>
    match search d rest [] with
    | some a =>
      let cand := a.toCandidate d c yes no jump
      if cand.enabled stage regs then a.pre ++ (a.gap ++ [emit cand]) else xs.reverse
    | none => xs.reverse
  | _ => xs.reverse

theorem rewriteRev_eq (stage : Stage) (regs : List Reg) (xs : List (Inst E)) :
    (rewriteRev stage regs xs).map lower =
      rewrite stage regs Candidate.after (markRev xs) := by
  have same := (markRev_eq xs).symm
  cases xs with
  | nil => rfl
  | cons i rest =>
    cases i with
    | producer | other | assign | select => rfl
    | branch d c yes no jump =>
      cases h : search d rest [] with
      | none => simp [rewriteRev, markRev, h, rewrite]
      | some a =>
        simp only [rewriteRev, markRev, h, rewrite, before] at same ⊢
        split
        · simp only [List.map_append, List.map_cons, List.map_nil, emit_eq, Candidate.after,
            Found.toCandidate]
        · exact same

abbrev CFG (E : Type) := List (List (Inst E))

def run (stage : Stage) (p : CFG E) : CFG E :=
  p.map fun xs => rewriteRev stage (used (source p)) xs.reverse

theorem run_eq (stage : Stage) (p : CFG E) :
    source (run stage p) = optimize stage (p.map mark) := by
  have same : (p.map mark).map before = source p := by
    simp [List.map_map, Function.comp_def, mark_eq, source]
  simp only [optimize, plan, same]
  simp only [run, source, List.map_map, Function.comp_def, rewriteRev_eq, mark]

theorem run_sound (stage : Stage) (pc : E → Nat) (p : CFG E) (h : Valid (source p)) :
    trace pc (source (run stage p)) = trace pc (source p) := by
  rw [run_eq, all_inputs stage pc p h]

theorem run_preserves (stage : Stage) (p : CFG E) (P : List (Op E) → Prop)
    (change : ∀ a : Candidate E, P a.before → P a.after)
    (h : ∀ b ∈ source p, P b) : ∀ b ∈ source (run stage p), P b := by
  rw [run_eq]
  apply preserved _ _ _ change
  simpa [source, List.map_map, Function.comp_def, mark_eq] using h

theorem run_valid (stage : Stage) (p : CFG E) (h : Valid (source p)) :
    Valid (source (run stage p)) :=
  run_preserves _ _ LocalSSA Candidate.ssa h

theorem run_effects (stage : Stage) (p : CFG E) (h : TargetPass.ScalarEffects (source p)) :
    TargetPass.ScalarEffects (source (run stage p)) :=
  (effects_iff _).mpr (run_preserves _ _ NoResult Candidate.effects ((effects_iff _).mp h))

def passes (p : CFG E) (stages : List Stage) := stages.foldl (fun q stage => run stage q) p

theorem pipeline (pc : E → Nat) (p : CFG E) (stages : List Stage) (h : Valid (source p)) :
    let q := source (passes p stages)
    Valid q ∧ (TargetPass.ScalarEffects (source p) → TargetPass.ScalarEffects q) ∧
    trace pc q = trace pc (source p) := by
  induction stages generalizing p with
  | nil => exact ⟨h, id, rfl⟩
  | cons stage stages ih =>
    obtain ⟨valid, effects, sound⟩ := ih _ (run_valid stage p h)
    exact ⟨valid, fun old => effects (run_effects _ _ old), sound.trans (run_sound _ _ p h)⟩

#print axioms emit_eq
#print axioms rewriteRev_eq
#print axioms run_eq
#print axioms run_sound
#print axioms run_valid
#print axioms run_effects
#print axioms pipeline
end Optimizer.Mir.Branch
