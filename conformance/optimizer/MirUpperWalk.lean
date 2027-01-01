import MirImmediate
import MirUpper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

variable {t : Table} {jobs : List (Job p)} {j : Job p}

def unseen (t : Table) : List Reg → Nat
  | [] => 0
  | x :: xs => (if t x = none then 1 else 0) + unseen t xs

theorem monotone (t : Table) (d : Reg) (b : Option Nat) (xs : List Reg) :
    unseen (mark t d b) xs ≤ unseen t xs := by
  induction xs with
  | nil => exact Nat.le_refl _
  | cons x xs ih =>
    rw [unseen,unseen]
    apply Nat.add_le_add _ ih
    unfold mark
    split <;> simp

theorem marked (xs : List Reg) (mem : d ∈ xs) (fresh : t d = none) :
    unseen (mark t d none) xs < unseen t xs := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    rw [unseen,unseen]
    by_cases eq : d = x
    · subst x
      have le := monotone t d none xs
      rw [if_pos fresh,if_neg (by simp [mark])]
      omega
    · have lt := ih ((List.mem_cons.mp mem).resolve_left eq)
      rw [show mark t d none x = t x by simp [mark,eq]]
      exact Nat.add_lt_add_left lt _

def keys (p : Program E) := p.flatten.filterMap fun i => destination i.op

/-- Each new definition can enqueue at most two reads and one finish.
    All other iterations just remove the current job. -/
def cost (t : Table) (jobs : List (Job p)) :=
  3 * unseen t (keys p) + jobs.length

theorem single (b : Option Nat) (d : Reg) :
    cost (mark t d b) jobs < cost t (j :: jobs) := by
  have le := monotone t d b (keys p)
  simp only [cost,List.length_cons]
  omega

theorem scheduled (s : Site p) (fresh : t s.dst = none) :
    cost (schedule t s jobs).table (schedule t s jobs).work < cost t (j :: jobs) := by
  unfold schedule
  split
  · exact single _ _
  · have len : s.op.reads.length ≤ 2 := by cases s.op <;> simp [Term.reads]
    have mem : s.dst ∈ keys p := List.mem_filterMap.mpr ⟨_,s.mem,s.dest⟩
    have lt := marked (keys p) mem fresh
    simp only [cost,List.length_append,List.length_map,List.length_cons]
    omega

theorem decrease (t : Table) (j : Job p) (jobs : List (Job p)) :
    cost (step p t j jobs).table (step p t j jobs).work < cost t (j :: jobs) := by
  unfold step
  split
  · exact single _ _
  · split
    · simp [cost]
    · rename_i miss
      split
      · exact single _ _
      · rename_i s eq
        apply scheduled
        rw [lookup_dst eq]
        simpa using miss

#print axioms monotone
#print axioms marked
#print axioms single
#print axioms scheduled
#print axioms decrease
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

variable {t : Table} {jobs : List (Job p)} {j : Job p}

def run (p : Program E) : Nat → State p → State p
  | 0, s => s
  | _+1, ⟨t,[]⟩ => ⟨t,[]⟩
  | n+1, ⟨t,j::todo⟩ => run p n (step p t j todo)

/-- No truncation at a user-specified depth. The work count also
    bounds visits to absent definitions and repeated visits in a DAG. -/
theorem drained (n : Nat) (s : State p) (enough : cost s.table s.work ≤ n) :
    (run p n s).work = [] := by
  induction n generalizing s with
  | zero =>
    simp only [cost] at enough
    rw [run]
    exact List.length_eq_zero_iff.mp (by omega)
  | succ n ih =>
    obtain ⟨t,_|⟨j,todo⟩⟩ := s
    · rfl
    · exact ih _ (Nat.le_of_lt_succ (Nat.lt_of_lt_of_le (decrease t j todo) enough))

theorem run_ok (ssa : SSA g (source p)) (n : Nat) (s : State p)
    (ok : Safe g s.table s.work) :
    Safe g (run p n s).table (run p n s).work := by
  induction n generalizing s with
  | zero => exact ok
  | succ n ih =>
    obtain ⟨t,_|⟨j,todo⟩⟩ := s
    · exact ok
    · exact ih _ (step_ok ssa ok)

theorem step_seen (r : Reg) (t : Table) (j : Job p) (jobs : List (Job p))
    (haveKey : j = .read r ∨ seen t r) : seen (step p t j jobs).table r := by
  cases j with
  | finish s =>
    have old := haveKey.resolve_left (by intro eq; cases eq)
    exact (seen_mark ..).mpr (Or.inr old)
  | read d =>
    have h : d = r ∨ seen t r := Or.imp_left Job.read.inj haveKey
    rw [step]
    split
    · rename_i hit
      rcases h with rfl | h
      · exact Option.isSome_iff_ne_none.mp hit
      · exact h
    · split
      · exact (seen_mark ..).mpr h
      · rename_i s eq
        rw [← lookup_dst eq] at h
        unfold schedule
        split <;> exact (seen_mark ..).mpr h

theorem run_seen (n : Nat) (s : State p) (old : seen s.table d) :
    seen (run p n s).table d := by
  induction n generalizing s with
  | zero => exact old
  | succ n ih =>
    obtain ⟨t,_|⟨j,todo⟩⟩ := s
    · exact old
    · exact ih _ (step_seen d t j todo (Or.inr old))

def ask (p : Program E) (t : Table) (d : Reg) :=
  (run p (cost t ([.read d] : List (Job p))) ⟨t,[.read d]⟩).table

theorem present (p : Program E) (t : Table) (d : Reg) : seen (ask p t d) d := by
  apply run_seen (3 * unseen t (keys p)) (step p t (.read d) [])
  exact step_seen _ _ _ _ (Or.inl rfl)

theorem ask_ok (ssa : SSA g (source p)) (h : Correct g p t) (d : Reg) :
    Correct g p (ask p t d) := by
  have ok : Safe g t ([.read d] : List (Job p)) :=
    ⟨h,⟨by simp [pending],by simp [pending]⟩,by trivial⟩
  exact (run_ok ssa _ ⟨_,_⟩ ok).correct

#print axioms drained
#print axioms run_ok
#print axioms step_seen
#print axioms run_seen
#print axioms present
#print axioms ask_ok
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

/-- A query can inspect one register, or inspect the left operand only
    after proving that the right operand is zero. -/
inductive Query where
  | skip
  | one (x : Reg)
  | whenZero (rhs lhs : Reg)

def execute (p : Program E) (t : Table) : Query → Table
  | .skip => t
  | .one x => ask p t x
  | .whenZero y x =>
    let t' := ask p t y
    if values t' y == some 0 then ask p t' x else t'

theorem execute_ok {t : Table} (ssa : SSA g (source p)) (h : Correct g p t)
    (q : Query) : Correct g p (execute p t q) := by
  cases q with
  | skip => exact h
  | one r => exact ask_ok ssa h r
  | whenZero y x =>
    simp only [execute]
    have first := ask_ok ssa h y
    split
    · exact ask_ok ssa first x
    · exact first

def seek (p : Program E) (queries : Inst E → Query) :=
  p.flatten.foldl (fun t i => execute p t (queries i)) (fun _ => none)

theorem table_ok (ssa : SSA g (source p)) (queries : Inst E → Query) :
    Correct g p (seek p queries) := by
  unfold seek
  apply List.foldlRecOn (motive := Correct g p)
  · exact ⟨fun r _ v => Unsigned.fit v,fun _ _ _ _ _ _ _ _ => Unsigned.fit _⟩
  · intros; apply execute_ok ssa; assumption

def analyze (p : Program E) (queries : Inst E → Query) : Info Nat :=
  high (values (seek p queries))

theorem valid (ssa : SSA g (source p)) (queries : Inst E → Query) :
    Invariant g p (Unsigned.facts (analyze p queries)) :=
  table_ok ssa queries

def comparisons (known : Constants.Table) : Inst E → Query
  | .calc _ (.cmpSelect .ltU x y _ _) =>
    if (known y).any (fun v => v.toNat > 0) then .one x else .skip
  | .calc _ (.cmpImmSelect .ltU x k _ _) => if k.toInt > 0 then .one x else .skip
  | _ => .skip

def booleans : Inst E → Query
  | .calc _ (.cmpImm .ne x k) => if k == 0 then .one x else .skip
  | .calc _ (.cmp .ne x y) => .whenZero y x
  | _ => .skip

def copies : Inst E → Query
  | .calc _ (.immediate .x86 x .mov32) => .one x
  | _ => .skip

def proven (p : Program E) := analyze p (comparisons (Constants.seeds .x86 p))

#print axioms execute_ok
#print axioms table_ok
#print axioms valid
end Optimizer.Mir.Arithmetic.Upper

namespace Optimizer.Mir.Arithmetic.Upper
open MirDce Flow Uses Projected.Upper
open Unsigned (top limit)
variable {E : Type} {g : Graph} {p : Program E} {d x y : Reg} {op : Term}

/-- Exact copies use inclusive machine-word bounds. Capping a natural
    bound at the width of the result is valid even on unknown inputs. -/
def bounds (p : Program E) : Copies.Info :=
  fun d => BitVec.ofNat 64 (Unsigned.cap (analyze p copies d))

theorem fits (p : Program E) (d : Reg) (v : Word) :
    Copies.fits .x86 (bounds p) d v ↔ Unsigned.facts (analyze p copies) d v := by
  change v.toNat ≤ (BitVec.ofNat 64 (Unsigned.cap (analyze p copies d))).toNat ↔
    v.toNat ≤ analyze p copies d
  have lt : Unsigned.cap (analyze p copies d) < 2^64 := by
    have le := Nat.min_le_right (analyze p copies d) top
    exact Nat.lt_of_le_of_lt le (by decide)
  rw [BitVec.toNat_ofNat,Nat.mod_eq_of_lt lt]
  exact ⟨fun le => (Nat.le_min.mp le).1, Unsigned.capped⟩

theorem copy_bounds (ssa : SSA g (source p)) :
    Copies.Bounds .x86 g (lower p) (bounds p) := by
  have inv := valid ssa copies
  constructor
  · intro d live w
    exact (fits p d w).mpr (inv.inputs d live w)
  · intro i mem d dest e snap r args
    rw [lower,← List.map_flatten] at mem
    obtain ⟨j,m,rfl⟩ := List.mem_map.mp mem
    apply (fits ..).mpr
    exact inv.inst j m d dest e snap r (fun x a => (fits ..).mp (args x a))

theorem copy_correct (ssa : SSA g (source p)) {ctrl : Control E} (cfg : Realizes g (source p) ctrl) :
    let q := Copies.run .x86 (definitions (source p)) (bounds p) (lower p)
    SSA g q ∧ ∀ e, ctrl.entry g e → ∀ r n,
      trace ctrl.pc q n (e,r) = trace ctrl.pc (source p) n (e,r) := by
  have eq := Copies.sound ssa cfg (copy_bounds ssa) (List.Subset.refl _)
  exact ⟨eq.1,eq.2.2⟩

#print axioms fits
#print axioms copy_bounds
#print axioms copy_correct
end Optimizer.Mir.Arithmetic.Upper
