import MirCopy

namespace Optimizer.Mir.Copies
open MirDce Uses Aliases Flow
open Branch (CFG source)

abbrev Info := Reg → Word

/-- The x86 estimator returns an inclusive unsigned bound. The AArch64
    estimator returns a mask of bits known to be zero. -/
def fits (t : Target) (info : Info) : Facts :=
  match t with
  | .x86 => fun d x => x ≤ info d
  | .arm64 => fun d x => x &&& info d = 0

def unknown : Target → Word
  | .arm64 => 0
  | .x86 => 0xffffffffffffffff

variable {E : Type} {p : CFG E} {g : Graph} {t : Target} {info : Info}
  {xs : List (Branch.Inst E)} {d x : Reg}

/-- A Mov32 remains a truncation unless the original operand fits. -/
theorem exact32 {v : Word} (t' : Target) (h : fits t info x v) (ok : Projected.copy32 t (info x)) :
    Mir.eval t' v .mov32 = v := by
  cases t with
  | x86 =>
    simp only [fits] at h
    rw [Projected.copy_bound, decide_eq_true_eq] at ok
    have bound := BitVec.le_trans h ok
    have lt : v.toNat < 2^32 := by
      change v.toNat ≤ 4294967295 at bound
      omega
    apply BitVec.eq_of_toNat_eq
    change ((v.setWidth 32).setWidth 64).toNat = v.toNat
    rw [BitVec.toNat_setWidth, BitVec.toNat_setWidth, Nat.mod_eq_of_lt lt,
      Nat.mod_eq_of_lt (by omega)]
  | arm64 =>
    simp only [fits] at h
    rw [Projected.copy_zero, decide_eq_true_eq] at ok
    have zeros : v &&& 0xffffffff00000000 = 0 := by
      rw [← ok, ← BitVec.and_assoc, h]; rfl
    have lo : Mir.eval t' v .mov32 = v &&& 0xffffffff :=
      Mir.fold_sound t' (.andImm32 0xffffffff) v
    rw [lo]
    calc
      v &&& 0xffffffff = (v &&& 0xffffffff) ||| (v &&& 0xffffffff00000000) := by rw [zeros]; simp
      _ = v := by rw [← BitVec.and_or_distrib_left]; exact BitVec.and_allOnes

def candidate (t : Target) (info : Info) : Branch.Inst E → Option Reg
  | .assign _ d x rhs =>
    if t = .x86 ∧ d = x then none else
    match rhs with
    | .mov => some x
    | .mov32 => if Projected.copy32 t (info x) then some x else none
    | _ => none
  | _ => none

def dst (i : Branch.Inst E) := destination (Branch.lower i)
def defs (xs : List (Branch.Inst E)) := xs.filterMap dst

def insert (t : Target) (info : Info) (a : Table) (i : Branch.Inst E) : Table :=
  fun r => if dst i = some r then (candidate t info i).or (a r) else a r

def table (t : Target) (info : Info) (p : CFG E) :=
  p.flatten.foldl (insert t info) (fun _ => none)

theorem input_defs (p : CFG E) : defs p.flatten = definitions (source p) := by
  simp [defs, definitions, source, writes, List.filterMap_flatten, List.map_map,
    Function.comp_def, List.filterMap_map]
  rfl

theorem outside (t : Target) (info : Info) (absent : d ∉ defs xs) (init : Table) :
    xs.foldl (insert t info) init d = init d := by
  induction xs generalizing init with
  | nil => rfl
  | cons i xs ih =>
    have first : dst i ≠ some d :=
      fun eq => absent (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, eq⟩)
    have rest : d ∉ defs xs := by
      intro h
      obtain ⟨j, m, eq⟩ := List.mem_filterMap.mp h
      exact absent (List.mem_filterMap.mpr ⟨_, List.mem_cons_of_mem _ m, eq⟩)
    rw [List.foldl_cons, ih rest]
    simp [insert, first]

theorem inside (t : Target) (info : Info) {i : Branch.Inst E} (mem : i ∈ xs)
    (dest : dst i = some d) (u : (defs xs).Nodup) (init : Table) (empty : init d = none) :
    xs.foldl (insert t info) init d = candidate t info i := by
  induction xs generalizing init with
  | nil => contradiction
  | cons j xs ih =>
    rw [List.foldl_cons]
    rcases List.mem_cons.mp mem with rfl | later
    · simp only [defs, List.filterMap_cons, dest] at u
      rw [outside _ _ (List.nodup_cons.mp u).1]
      simp [insert, dest, empty]
    · have fresh : dst j ≠ some d := by
        intro eq
        simp only [defs, List.filterMap_cons, eq] at u
        exact (List.nodup_cons.mp u).1 (List.mem_filterMap.mpr ⟨_, later, dest⟩)
      exact ih later (u.sublist ((List.Sublist.cons j (.refl xs)).filterMap _)) _
        (by simp [insert, fresh, empty])

theorem lookup (t : Target) (info : Info) (h : SSA g (source p))
    {i : Branch.Inst E} (mem : i ∈ p.flatten) (dest : dst i = some d) :
    table t info p d = candidate t info i :=
  inside t info mem dest (by rw [input_defs]; exact h.unique) _ rfl

theorem covered (t : Target) (info : Info) (p : CFG E) :
    Covers (definitions (source p)) (table t info p) := by
  rw [← input_defs]
  intro r ne
  by_cases member : r ∈ defs p.flatten
  · exact member
  · exact False.elim (ne (outside t info member _))

#print axioms exact32
#print axioms input_defs
#print axioms outside
#print axioms inside
#print axioms lookup
#print axioms covered
end Optimizer.Mir.Copies

/- The alias collector uses the actual destination and source of each
   matched operation. Analysis obligations are local to each definition. -/
namespace Optimizer.Mir.Copies
open MirDce Uses Aliases Flow
open Branch (CFG source)
variable {E : Type} {p : CFG E} {g : Graph} {t : Target} {info : Info}
  {i : Branch.Inst E} {d x : Reg}

def Estimate (t : Target) (info : Info) (i : Op E) :=
  ∀ d, destination i = some d → ∀ e snap r,
    (∀ x ∈ ordinary i, fits t info x (r x)) →
    fits t info d ((MirDce.step snap i (e,r)).2 d)

structure Bounds (t : Target) (g : Graph) (p : CFG E) (info : Info) : Prop where
  inputs : ∀ d, g.inputs d → ∀ w, fits t info d w
  inst : ∀ i ∈ p.flatten, Estimate t info (Branch.lower i)

theorem candidates (edge : candidate t info i = some x) (dstEq : dst i = some d) :
    x ∈ ordinary (Branch.lower i) ∧ ∀ e snap r, fits t info x (r x) →
    (MirDce.step snap (Branch.lower i) (e,r)).2 d = r x := by
  cases i with
  | assign target k src rhs =>
    change some k = some d at dstEq
    cases dstEq
    simp only [candidate] at edge
    split at edge
    · contradiction
    · cases rhs with
      | mov =>
        cases edge
        exact ⟨List.mem_cons_self, fun _ _ _ _ => by
          simp [MirDce.step, Branch.lower, Mir.lower, exec, MirDce.write, Mir.eval]⟩
      | mov32 =>
        change (if Projected.copy32 t (info src) then some src else none) = some x at edge
        split at edge
        · rename_i ok
          cases edge
          refine ⟨List.mem_cons_self, fun _ _ _ bound => ?_⟩
          simp [MirDce.step, Branch.lower, Mir.lower, exec, MirDce.write, exact32 target bound ok]
        · contradiction
      | _ => contradiction
  | _ => contradiction

theorem lower_mem {j : Op E} (m : j ∈ (source p).flatten) :
    ∃ i ∈ p.flatten, Branch.lower i = j := by
  obtain ⟨_, hb, hi⟩ := List.mem_flatten.mp m
  obtain ⟨xs, mem, rfl⟩ := List.mem_map.mp hb
  obtain ⟨i, localMem, rfl⟩ := List.mem_map.mp hi
  exact ⟨_, List.mem_flatten.mpr ⟨_, mem, localMem⟩, rfl⟩

theorem tracks (t : Target) (info : Info) (h : SSA g (source p)) :
    Tracks (source p) (table t info p) := by
  refine ⟨covered t info p, ?_⟩
  intro j hj d x dest edge
  obtain ⟨i, m, rfl⟩ := lower_mem hj
  rw [lookup t info h m dest] at edge
  exact (candidates edge dest).1

theorem proven (h : SSA g (source p)) (bounds : Bounds t g p info) :
    Proven g (source p) (fits t info) (table t info p) := by
  refine ⟨tracks t info h, bounds.inputs, ?_⟩
  intro j hj d dest e snap r valid
  obtain ⟨i, m, rfl⟩ := lower_mem hj
  refine ⟨bounds.inst i m d dest e snap r valid, fun x edge => ?_⟩
  rw [lookup t info h m dest] at edge
  obtain ⟨use, exactCopy⟩ := candidates edge dest
  exact exactCopy e snap r (valid x use)

def run (t : Target) (ids : List Reg) (info : Info) (p : CFG E) :=
  let a := table t info p
  match t with
  | .arm64 => propagate a (resolve a (definitions (source p))) (source p)
  | .x86 => Flow.x86 ids a (source p)

/-- On both targets the optimizer computes the aliases. The layout order
    need not respect dominance. The x86 slot list must include every
    definition, as it does for a complete dense virtual register file. -/
theorem sound (h : SSA g (source p)) {c : Control E} (cfg : Realizes g (source p) c)
    (bounds : Bounds t g p info) {ids : List Reg} (size : definitions (source p) ⊆ ids) :
    let q := run t ids info p
    SSA g q ∧
      (∀ e, c.legal g e → Phis (c.snapshot g q e) e (block q (c.pc e))) ∧
      ∀ e, c.entry g e → ∀ r n, trace c.pc q n (e,r) = trace c.pc (source p) n (e,r) := by
  have proof := proven h bounds
  have via := resolve_ok proof.covered (proof.toTracks.forest h)
  have cov : Covers ids (table t info p) := fun d ne => size (proof.covered d ne)
  have eq : run t ids info p = propagate (table t info p)
      (resolve (table t info p) (definitions (source p))) (source p) := by
    cases t with
    | arm64 => rfl
    | x86 => exact Flow.x86_eq _ cov via _
  rw [eq]
  exact ⟨ssa h proof.toTracks via, preserves_phi h proof.toTracks via cfg,
    fun _ start r n => Flow.sound h cfg proof via start r n⟩

#print axioms candidates
#print axioms tracks
#print axioms proven
#print axioms sound
end Optimizer.Mir.Copies

/- Sound transfer functions for the facts consumed by exact-copy
   propagation. On x86 a smaller unsigned upper bound is stronger.
   On AArch64 more known zero bits give a stronger fact. -/
namespace Optimizer.Mir.Copies
open MirDce

def Allows (t : Target) (u w : Word) :=
  match t with
  | .arm64 => w &&& u = 0
  | .x86 => w ≤ u

theorem fits_eq (t : Target) (info : Info) (r : Reg) (v : Word) :
    fits t info r v = Allows t (info r) v := by cases t <;> rfl

theorem unbounded (t : Target) (v : Word) : Allows t (unknown t) v := by
  cases t with
  | arm64 => simp [Allows, unknown]
  | x86 =>
    change v.toNat ≤ 18446744073709551615
    have h := v.isLt
    omega

def both (t : Target) (u v : Word) :=
  match t with
  | .arm64 => u ||| v
  | .x86 => if u ≤ v then u else v

def join (t : Target) (u v : Word) :=
  match t with
  | .arm64 => u &&& v
  | .x86 => if u ≤ v then v else u

def mask (t : Target) (u k : Word) :=
  match t with
  | .arm64 => u ||| ~~~k
  | .x86 => both t u k

def shr (t : Target) (u : Word) (n : Nat) :=
  match t with
  | .arm64 => ~~~((~~~u) >>> n)
  | .x86 => u >>> n

variable {u v x : Word} {t : Target}

theorem both_eq (t : Target) (u v x : Word) :
    Allows t (both t u v) x ↔ Allows t u x ∧ Allows t v x := by
  cases t with
  | x86 =>
    simp only [Allows, both, BitVec.le_def]
    split <;> omega
  | arm64 =>
    simp only [Allows, both, BitVec.and_or_distrib_left]
    constructor
    · intro h
      constructor <;> ext i hi
      all_goals
        have bit := congrArg (fun w : Word => w[i]) h
        simp at bit
        simp; first | exact bit.1 | exact bit.2
    · rintro ⟨h, k⟩; rw [h, k]; rfl

theorem join_ok (h : Allows t u x ∨ Allows t v x) : Allows t (join t u v) x := by
  cases t with
  | x86 =>
    simp only [Allows, join, BitVec.le_def] at *
    split <;> omega
  | arm64 =>
    simp only [Allows, join] at *
    rcases h with a | b
    · rw [← BitVec.and_assoc, a]; simp
    · rw [BitVec.and_comm u v, ← BitVec.and_assoc, b]; simp

theorem mask_ok (k : Word) (h : Allows t u x) : Allows t (mask t u k) (x &&& k) := by
  cases t with
  | x86 =>
    apply (both_eq .x86 u k _).mpr
    simp only [Allows, BitVec.le_def, BitVec.toNat_and] at *
    exact ⟨Nat.le_trans Nat.and_le_left h, Nat.and_le_right⟩
  | arm64 =>
    simp only [Allows, mask] at *
    rw [BitVec.and_or_distrib_left, BitVec.and_assoc x k (~~~k), BitVec.and_not_self,
      BitVec.and_comm x k, BitVec.and_assoc, h]
    simp

theorem shr_ok (n : Nat) (h : Allows t u x) : Allows t (shr t u n) (x >>> n) := by
  cases t with
  | x86 =>
    simp only [Allows, shr, BitVec.le_def, BitVec.toNat_ushiftRight, Nat.shiftRight_eq_div_pow] at *
    exact Nat.div_le_div_right h
  | arm64 =>
    simp only [Allows, shr] at *
    have sub : x &&& ~~~u = x := by
      have eq := @BitVec.and_or_distrib_left 64 x u (~~~u)
      rw [h] at eq
      exact (show x &&& ~~~u = x &&& 0xffffffffffffffff#64 by simpa using eq.symm).trans
        BitVec.and_allOnes
    have kept : (x >>> n) &&& ((~~~u) >>> n) = x >>> n := by
      rw [← BitVec.ushiftRight_and_distrib, sub]
    rw [← kept, BitVec.and_assoc, BitVec.and_not_self]
    simp

/-- The low-mask fact for a Boolean definition. -/
def boolean : Target → Word
  | .x86 => 1
  | .arm64 => 0xfffffffffffffffe

theorem flag_ok (t : Target) (b : Bool) : Allows t (boolean t) (if b then 1 else 0) := by
  cases t <;> cases b <;> simp only [Allows] <;> decide

#print axioms unbounded
#print axioms both_eq
#print axioms join_ok
#print axioms mask_ok
#print axioms shr_ok
#print axioms flag_ok
end Optimizer.Mir.Copies

namespace Optimizer.Mir.Copies
open MirDce Uses
variable {E : Type} {u x : Word} {t : Target}

def cut (t : Target) (u k : Word) : Word :=
  match t with
  | .arm64 => mask .arm64 u k
  | .x86 => k

theorem cut_ok (k : Word) (h : Allows t u x) : Allows t (cut t u k) (x &&& k) := by
  cases t with
  | arm64 => exact mask_ok _ h
  | x86 => exact (show (x &&& k).toNat ≤ k.toNat by rw [BitVec.toNat_and]; exact Nat.and_le_right)

def immediate (t mode : Target) (u : Word) : Mir.Rhs → Word
  | .mov => u
  | .mov32 => cut t u 0xffffffff
  | .andImm k => mask t u k
  | .andImm32 k => cut t u (k.zeroExtend 64)
  | .shrImm n => shr t u (Mir.count mode n)
  | _ => unknown t

theorem immediate_ok (h : Allows t u x) (mode : Target) (rhs : Mir.Rhs) :
    Allows t (immediate t mode u rhs) (Mir.eval mode x rhs) := by
  cases rhs with
  | mov => exact h
  | mov32 =>
    have eq : Mir.eval mode x .mov32 = x &&& 0xffffffff :=
      Mir.fold_sound mode (.andImm32 0xffffffff) x
    rw [eq]; exact cut_ok _ h
  | andImm => exact mask_ok _ h
  | andImm32 => exact cut_ok _ h
  | shrImm => exact shr_ok _ h
  | _ => exact unbounded _ _

def transfer (t : Target) (info : Info) : Branch.Inst E → Word
  | .producer _ (.load ..) => unknown t
  | .producer .. => boolean t
  | .assign mode _ src rhs => immediate t mode (info src) rhs
  | .select _ _ y n => join t (info y) (info n)
  | _ => unknown t

theorem producer (rhs : Branch.Rhs E) (t : Target) (info : Info) (d : Reg) (e : E) (r : File) :
    Allows t (transfer t info (.producer d rhs)) (rhs.value e (rhs.inputs.map r)) := by
  cases rhs with
  | load => exact unbounded _ _
  | compare x y test => exact flag_ok t (test (r x) (r y))
  | immediate x test => exact flag_ok t (test (r x))
  | zero x ne => exact flag_ok t (Branch.zeroTest ne (r x))

theorem select_ok (c : Select.Condition) (t : Target) (info : Info) (y n : Reg) (r : File)
    (yes : Allows t (info y) (r y)) (no : Allows t (info n) (r n)) :
    Allows t (join t (info y) (info n)) (c.eval ((c.inputs ++ [y,n]).map r)) := by
  cases c <;> simp only [Select.Condition.inputs, List.cons_append, List.nil_append, List.map_cons,
    List.map_nil, Select.Condition.eval] <;> split
  all_goals first | exact join_ok (.inl yes) | exact join_ok (.inr no)

theorem transfer_ok (t : Target) (info : Info) (i : Branch.Inst E) {d : Reg}
    (dest : dst i = some d) (e : E) (snap r : File)
    (ok : ∀ x ∈ ordinary (Branch.lower i), fits t info x (r x)) :
    Allows t (transfer t info i) ((MirDce.step snap (Branch.lower i) (e,r)).2 d) := by
  simp only [fits_eq] at ok
  cases i with
  | branch => contradiction
  | other => exact unbounded _ _
  | assign mode k x rhs =>
    change some k = some d at dest
    cases dest
    have hx := ok x List.mem_cons_self
    simp only [MirDce.step, Branch.lower, Mir.lower, exec, MirDce.write,
      List.map_cons, List.map_nil, List.headD_cons, ↓reduceIte, Bool.false_eq_true]
    exact immediate_ok hx mode rhs
  | producer k rhs =>
    change some k = some d at dest
    cases dest
    simp only [MirDce.step, Branch.lower, exec, MirDce.write, ↓reduceIte, Bool.false_eq_true]
    exact producer rhs t info _ _ _
  | select k c y n =>
    change some k = some d at dest
    cases dest
    have hy := ok y (by simp [ordinary, Branch.lower, Mir.lower, Select.original, reads])
    have hn := ok n (by simp [ordinary, Branch.lower, Mir.lower, Select.original, reads])
    simp only [MirDce.step, Branch.lower, Mir.lower, Select.original, exec, MirDce.write,
      ↓reduceIte, Bool.false_eq_true]
    exact select_ok _ _ _ _ _ _ hy hn

#print axioms immediate_ok
#print axioms producer
#print axioms select_ok
#print axioms transfer_ok
end Optimizer.Mir.Copies

/- A family of worklist iterations. Revisit any input definitions, in
   any order and any number of times. Soundness holds even at an early
   stop. A missed improvement only leaves more truncations in place. -/
namespace Optimizer.Mir.Copies
open MirDce Uses Flow
open Branch (CFG source)

variable {E : Type} {p : CFG E} {g : Graph} {t : Target} {info : Info}
  {i j : Branch.Inst E} {d : Reg}

theorem unique_site {xs : List (Branch.Inst E)} (u : (defs xs).Nodup)
    (mi : i ∈ xs) (mj : j ∈ xs) (di : dst i = some d) (dj : dst j = some d) : i = j := by
  induction xs with
  | nil => contradiction
  | cons k xs ih =>
    have first {x : Branch.Inst E} (dk : dst k = some d) (m : x ∈ xs) (dx : dst x = some d) :
        False := by
      simp only [defs, List.filterMap_cons, dk] at u
      exact (List.nodup_cons.mp u).1 (List.mem_filterMap.mpr ⟨_, m, dx⟩)
    rcases List.mem_cons.mp mi with rfl | hi <;> rcases List.mem_cons.mp mj with rfl | hj
    · rfl
    · exact False.elim (first di hj dj)
    · exact False.elim (first dj hi di)
    · exact ih (u.sublist ((List.Sublist.cons _ (.refl xs)).filterMap _)) hi hj

def learn (t : Target) (info : Info) (i : Branch.Inst E) : Info :=
  fun r => if dst i = some r then both t (info r) (transfer t info i) else info r

theorem learned (t : Target) (info : Info) (i : Branch.Inst E) (r : Reg) (x : Word) :
    fits t (learn t info i) r x ↔ fits t info r x ∧
      (dst i = some r → Allows t (transfer t info i) x) := by
  by_cases eq : dst i = some r <;> simp [fits_eq, learn, eq, both_eq]

theorem Bounds.learn (ok : Bounds t g p info) (h : SSA g (source p)) (mem : i ∈ p.flatten) :
    Bounds t g p (Copies.learn t info i) := by
  constructor
  · intro r live w
    apply (learned ..).mpr
    refine ⟨ok.inputs r live w, fun eq => False.elim (h.inputs r ?_ live)⟩
    rw [← input_defs]
    exact List.mem_filterMap.mpr ⟨_, mem, eq⟩
  · intro j mj r dj e snap regs args
    have old : ∀ x ∈ ordinary (Branch.lower j), fits t info x (regs x) :=
      fun x use => ((learned ..).mp (args x use)).1
    apply (learned ..).mpr
    refine ⟨ok.inst j mj r dj e snap regs old, fun di => ?_⟩
    have u : (defs p.flatten).Nodup := by rw [input_defs]; exact h.unique
    rw [unique_site u mem mj di dj]
    exact transfer_ok t info j dj e snap regs old

theorem Bounds.iterate (ok : Bounds t g p info) (h : SSA g (source p))
    (todo : List (Branch.Inst E)) (sub : todo ⊆ p.flatten) :
    Bounds t g p (todo.foldl (Copies.learn t) info) := by
  induction todo generalizing info with
  | nil => exact ok
  | cons i todo ih =>
    exact ih (ok.learn h (sub List.mem_cons_self)) (fun _ m => sub (List.mem_cons_of_mem _ m))

def analyze (t : Target) (p : CFG E) : Nat → Info
  | 0 => fun _ => unknown t
  | n+1 => p.flatten.foldl (learn t) (analyze t p n)

theorem inferred (t : Target) (h : SSA g (source p)) (n : Nat) :
    Bounds t g p (analyze t p n) := by
  induction n with
  | zero =>
    constructor
    · intro d _ v; rw [fits_eq]; exact unbounded ..
    · intro i _ d _ _ _ _ _; rw [fits_eq]; exact unbounded ..
  | succ n ih => exact ih.iterate h _ (List.Subset.refl _)

def optimize (t : Target) (n : Nat) (p : CFG E) :=
  run t (definitions (source p)) (analyze t p n) p

/-- End-to-end, with no assumptions about the computed ranges or intermediate
    aliases. Quantify over both targets, every initial file and every prefix. -/
theorem all_inputs (t : Target) (rounds : Nat) (h : SSA g (source p))
    {c : Control E} (cfg : Realizes g (source p) c) :
    let q := optimize t rounds p
    SSA g q ∧
      (∀ e, c.legal g e → Phis (c.snapshot g q e) e (block q (c.pc e))) ∧
      ∀ e, c.entry g e → ∀ r n, trace c.pc q n (e,r) = trace c.pc (source p) n (e,r) :=
  sound h cfg (inferred t h rounds) (List.Subset.refl _)

#print axioms unique_site
#print axioms learned
#print axioms Bounds.learn
#print axioms Bounds.iterate
#print axioms inferred
#print axioms all_inputs
end Optimizer.Mir.Copies
