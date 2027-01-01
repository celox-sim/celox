import MirUnsigned
import Projected

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

abbrev Values := Reg → Option Nat

def high (u : Values) : Info Nat := fun r => (u r).getD top

def term : Inst E → Option Term
  | .calc _ e => expression e
  | .load _ size _ => Projected.Upper.load size
  | .other _ => none

def infer (u : Values) (i : Inst E) : Option Nat :=
  (term i).bind (Term.evaluate u)

theorem and_lower (u : Values) (x y : Reg) :
    min (high u x) (high u y) ≤ ((Term.both x y).evaluate u).getD top := by
  unfold high
  cases l : u x <;> cases r : u y <;> simp [Term.evaluate,l,r] <;> omega

theorem boolean_lower (u : Values) (x y : Reg) :
    (if high u x ≤ 1 ∧ high u y ≤ 1 then 1 else top) ≤
      ((Term.boolean x y).evaluate u).getD top := by
  unfold high
  cases l : u x <;> cases r : u y <;>
    simp only [Term.evaluate,l,r,Option.bind,Option.getD] <;>
    split <;> first | decide | simp_all

theorem binary_estimate (u : Values) (b : Binary) (x y : Reg) (n : Nat)
    (h : (expression (.binary b x y)).bind (Term.evaluate u) = some n) :
    Unsigned.pairBound .x86 (high u x) (high u y) b ≤ n := by
  cases b with
  | wide a =>
    cases a with
    | and =>
      have k := and_lower u x y
      change (Term.both x y).evaluate u = some n at h
      rw [h] at k
      exact k
    | or | xor =>
      have k := boolean_lower u x y
      change (Term.boolean x y).evaluate u = some n at h
      rw [h] at k
      exact k
    | _ => contradiction
  | narrow a =>
    have k : 2^32-1 = n := Option.some.inj h
    subst n
    cases a <;> exact Nat.le_refl _
  | _ => contradiction

theorem immediate_estimate (u : Values) (mode : Target) (x : Reg) (rhs : Mir.Rhs) (n : Nat)
    (h : (expression (.immediate mode x rhs)).bind (Term.evaluate u) = some n) :
    Unsigned.unary .x86 mode (high u x) rhs ≤ n := by
  cases mode with
  | arm64 => cases rhs <;> contradiction
  | x86 =>
    cases rhs with
    | mov =>
      change u x = some n at h
      simp [Unsigned.unary,high,h]
    | mov32 | andImm | andImm32 =>
      have eq := Option.some.inj h
      rw [← eq]
      exact Nat.le_refl _
    | shrImm k =>
      change (Term.shift x k.toNat).evaluate u = some n at h
      rw [bound_shift] at h
      split at h
      · rename_i lt
        obtain ⟨a,l,rfl⟩ := Option.map_eq_some_iff.mp h
        simp [Unsigned.unary,high,l,Mir.count,Nat.mod_eq_of_lt lt]
      · contradiction
    | _ => contradiction

#print axioms and_lower
#print axioms boolean_lower
#print axioms binary_estimate
#print axioms immediate_estimate
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

theorem estimate (u : Values) (i : Inst E) (n : Nat)
    (h : infer u i = some n) : (Unsigned.analysis E .x86).infer (high u) i ≤ n := by
  cases i with
  | other => contradiction
  | load d size read =>
    simp [infer,term,Projected.Upper.load] at h
    split at h
    · rename_i member
      simp only [Option.bind,Term.evaluate,Option.some.injEq] at h
      subst n
      simp only [Unsigned.analysis]
      rw [Nat.min_eq_left (by omega : size ≤ 64)]
      exact Nat.le_refl _
    · contradiction
  | «calc» d e =>
    change (expression e).bind (Term.evaluate u) = some n at h
    change Unsigned.bound .x86 (high u) e ≤ n
    cases e with
    | unary | query | bsrOr => contradiction
    | mulImm small =>
      cases small
      · contradiction
      · have k : 2^32-1 = n := Option.some.inj h
        subst n; exact Nat.le_refl _
    | binary b x y => exact binary_estimate u b x y n h
    | immediate t x rhs => exact immediate_estimate u t x rhs n h
    | cmp | cmpImm | literal => rw [← Option.some.inj h]; exact Nat.le_refl _
    | select _ x y | cmpSelect _ _ _ x y | cmpImmSelect _ _ _ x y =>
      change (Term.select x y).evaluate u = some n at h
      simp only [Term.evaluate] at h
      obtain ⟨a,ha,h⟩ := Option.bind_eq_some_iff.mp h
      obtain ⟨b,hb,rfl⟩ := Option.map_eq_some_iff.mp h
      simp [Unsigned.bound,high,ha,hb]

/-- Install only the first result assigned to each register. Absent
    operand bounds describe the entire unsigned range. -/
def analysis (E : Type) : Analysis E (Option Nat) where
  top := none
  put old new := old.or new
  holds n v := v.toNat ≤ n.getD top
  infer := infer
  free := Unsigned.fit
  weaker := by
    intro x y v h
    cases x
    · exact Unsigned.fit _
    · exact h
  tighten := by
    intro x y v a b
    cases x
    · exact b
    · exact a
  estimate := by
    intro u i d dest e snap r args
    change _ ≤ (infer u i).getD top
    cases h : infer u i with
    | none => exact Unsigned.fit _
    | some n =>
      exact Nat.le_trans ((Unsigned.analysis E .x86).estimate (high u) i d dest e snap r args)
        (estimate u i n h)

#print axioms estimate
#print axioms analysis
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

structure Site (p : Program E) where
  dst : Reg
  inst : Inst E
  op : Term
  mem : inst ∈ p.flatten
  dest : destination inst.op = some dst
  rule : term inst = some op

/-- A successful lookup retains the actual definition site. The SSA
    invariant guarantees that finding it in a different block order
    cannot yield a second defining instruction. -/
def lookup (p : Program E) (r : Reg) : Option (Site p) := do
  let i ← p.flatten.attach.find? (fun i => destination i.val.op == some r)
  if h : destination i.val.op = some r then
    match he : term i.val with
    | some op => return ⟨r,i.val,op,i.property,h,he⟩
    | none => none
  else none

theorem lookup_dst {s : Site p} (h : lookup p d = some s) : s.dst = d := by
  unfold lookup at h
  obtain ⟨i,_,e⟩ := Option.bind_eq_some_iff.mp h
  split at e
  · split at e
    · cases e; rfl
    · contradiction
  · contradiction

abbrev Table := Reg → Option (Option Nat)

def values (t : Table) : Values := fun d => (t d).join
def mark (t : Table) (d : Reg) (n : Option Nat) : Table :=
  fun x => if d = x then some n else t x

inductive Job (p : Program E) where
  | read (r : Reg)
  | finish (s : Site p)

structure State (p : Program E) where
  table : Table
  work : List (Job p)

def commit (t : Table) (s : Site p) :=
  mark t s.dst (s.op.evaluate (values t))

def schedule (t : Table) (s : Site p) (rest : List (Job p)) : State p :=
  match s.op with
  | .known _ => ⟨commit t s,rest⟩
  | _ => ⟨mark t s.dst none, s.op.reads.map Job.read ++ .finish s :: rest⟩

def step (p : Program E) (t : Table) (job : Job p) (rest : List (Job p)) : State p :=
  match job with
  | .finish s => ⟨commit t s,rest⟩
  | .read r =>
    if (t r).isSome then ⟨t,rest⟩
    else match lookup p r with
    | none => ⟨mark t r none,rest⟩
    | some s => schedule t s rest

def Correct (g : Graph) (p : Program E) (t : Table) :=
  Invariant g p ((analysis E).facts (values t))

variable {t : Table}

theorem correct_mark (h : Correct g p t) (absent : t d = none) :
    Correct g p (mark t d none) := by
  have same : values (mark t d none) = values t := by
    funext r
    by_cases eq : d = r
    · subst r; simp [values,mark,absent]
    · simp [values,mark,eq]
  unfold Correct; rw [same]; exact h

theorem correct_commit (ssa : SSA g (source p)) (h : Correct g p t)
    (s : Site p) (empty : values t s.dst = none) : Correct g p (commit t s) := by
  have eq : values (commit t s) = (analysis E).visit (values t) s.inst := by
    funext r
    simp only [values,commit,mark,Analysis.visit,analysis,s.dest,Option.some.injEq]
    split
    · rename_i hr
      subst r
      simp [infer,s.rule,← show values t s.dst = (t s.dst).join from rfl,empty]
    · rfl
  unfold Correct
  rw [eq]
  exact (analysis E).visit_ok ssa h s.mem

#print axioms lookup_dst
#print axioms correct_mark
#print axioms correct_commit
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

variable {t : Table} {jobs : List (Job p)} {known more : Reg → Prop}

def seen (t : Table) (d : Reg) := t d ≠ none

def Ordered (known : Reg → Prop) : List (Job p) → Prop
  | [] => True
  | .read r :: tail => Ordered (fun x => r = x ∨ known x) tail
  | .finish s :: tail => (∀ r ∈ s.op.reads, known r) ∧ Ordered known tail

theorem Ordered.weaken (h : Ordered known jobs) (inc : ∀ x, known x → more x) :
    Ordered more jobs := by
  induction jobs generalizing known more with
  | nil => trivial
  | cons j tail ih =>
    cases j with
    | read d => exact ih h (fun x => Or.imp_right (inc x))
    | finish s =>
      rw [Ordered] at h ⊢
      exact ⟨fun x m => inc x (h.1 x m), ih h.2 inc⟩

theorem Ordered.prefix (xs : List Reg)
    (h : Ordered (fun x => x ∈ xs ∨ known x) jobs) :
    Ordered known (xs.map Job.read ++ jobs) := by
  induction xs generalizing known with
  | nil => exact h.weaken (by simp)
  | cons a xs ih =>
    simp only [List.map_cons,List.cons_append,Ordered]
    exact ih (h.weaken (by intro x; simp only [List.mem_cons]; grind))

theorem seen_mark (t : Table) (d x : Reg) (v : Option Nat) :
    seen (mark t d v) x ↔ d = x ∨ seen t x := by
  unfold seen mark
  split <;> simp_all

def pending (jobs : List (Job p)) : List Reg :=
  jobs.filterMap fun j => match j with
  | .read _ => none
  | .finish s => some s.dst

structure Clean (t : Table) (jobs : List (Job p)) : Prop where
  unique : (pending jobs).Nodup
  openSlot : ∀ r ∈ pending jobs, t r = some none

theorem Clean.mark (c : Clean t jobs) (absent : d ∉ pending jobs) (n : Option Nat) :
    Clean (Upper.mark t d n) jobs :=
  ⟨c.unique,fun r m => by
    rw [Upper.mark,if_neg (show d ≠ r by rintro rfl; contradiction)]
    exact c.openSlot r m⟩

theorem Clean.fresh (c : Clean t jobs) (miss : t d = none) : d ∉ pending jobs := by
  intro m
  have eq := c.openSlot d m
  rw [miss] at eq; contradiction

theorem pending_read (d : Reg) : pending (.read d :: jobs) = pending jobs := rfl

theorem pending_finish (s : Site p) : pending (.finish s :: jobs) = s.dst :: pending jobs := rfl

theorem Clean.enqueued (c : Clean t jobs) (s : Site p) (miss : t s.dst = none) :
    Clean (Upper.mark t s.dst none) (s.op.reads.map Job.read ++ .finish s :: jobs) := by
  have fresh := c.fresh miss
  have rest := c.mark fresh none
  have eq : pending (s.op.reads.map Job.read ++ .finish s :: jobs) = s.dst :: pending jobs := by
    generalize s.op.reads = ls
    induction ls with
    | nil => rfl
    | cons a ls ih => exact ih
  constructor
  · rw [eq,List.nodup_cons]; exact ⟨fresh,c.unique⟩
  · rw [eq]
    intro r m
    rcases List.mem_cons.mp m with rfl | m
    · simp [Upper.mark]
    · exact rest.openSlot r m

structure Safe (g : Graph) (t : Table) (jobs : List (Job p)) : Prop where
  correct : Correct g p t
  clean : Clean t jobs
  ready : Ordered (seen t) jobs

#print axioms Ordered.weaken
#print axioms Ordered.prefix
#print axioms seen_mark
#print axioms Clean.mark
#print axioms Clean.fresh
#print axioms Clean.enqueued
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

variable {t : Table} {jobs : List (Job p)} {j : Job p}

/-- The two reads used by a completed binary node both have table
    entries. This includes a shared child, or an unknown definition. -/
theorem indexed (s : Site p) (h : Safe g t (.finish s :: jobs))
    (x : Reg) (m : x ∈ s.op.reads) : ∃ n, t x = some n := by
  have ready := h.ready
  rw [Ordered] at ready
  exact Option.ne_none_iff_exists'.mp (ready.1 x m)

theorem schedule_ok (ssa : SSA g (source p)) (s : Site p)
    (c : Correct g p t) (slots : Clean t jobs) (miss : t s.dst = none)
    (ready : Ordered (fun x => s.dst = x ∨ seen t x) jobs) :
    Safe g (schedule t s jobs).table (schedule t s jobs).work := by
  unfold schedule
  split
  · refine ⟨correct_commit ssa c s (by simp [values,miss]),
      slots.mark (slots.fresh miss) _, ready.weaken ?_⟩
    exact fun x => (seen_mark ..).mpr
  · refine ⟨correct_mark c miss,slots.enqueued s miss, Ordered.prefix _ ?_⟩
    rw [Ordered]
    exact ⟨fun x m => Or.inl m,ready.weaken fun x h => Or.inr ((seen_mark ..).mpr h)⟩

theorem step_ok (ssa : SSA g (source p)) (h : Safe g t (j :: jobs)) :
    Safe g (step p t j jobs).table (step p t j jobs).work := by
  obtain ⟨c,slots,ready⟩ := h
  cases j with
  | finish s =>
    rw [Ordered] at ready
    have pendingSlot := slots.openSlot s.dst (by rw [pending_finish]; exact List.mem_cons_self)
    have distinct := List.nodup_cons.mp (show (s.dst :: pending jobs).Nodup from slots.unique)
    have clean : Clean t jobs := ⟨distinct.2,
      fun x m => slots.openSlot x (List.mem_cons_of_mem _ m)⟩
    rw [step]
    refine ⟨correct_commit ssa c s (by simp [values,pendingSlot]),
      clean.mark distinct.1 _,ready.2.weaken fun x m => (seen_mark ..).mpr (Or.inr m)⟩
  | read d =>
    rw [Ordered] at ready
    have clean : Clean t jobs := ⟨slots.unique,slots.openSlot⟩
    rw [step]
    split
    · rename_i hit
      refine ⟨c,clean,ready.weaken ?_⟩
      rintro x (rfl | ok)
      · exact Option.isSome_iff_ne_none.mp hit
      · exact ok
    · rename_i miss
      have absent : t d = none := by simpa using miss
      split
      · exact ⟨correct_mark c absent,clean.mark (clean.fresh absent) _,
          ready.weaken fun x => (seen_mark ..).mpr⟩
      · rename_i s eq
        have same := lookup_dst eq
        rw [← same] at absent ready
        exact schedule_ok ssa s c clean absent ready

#print axioms indexed
#print axioms schedule_ok
#print axioms step_ok
end Optimizer.Mir.Arithmetic.Upper
