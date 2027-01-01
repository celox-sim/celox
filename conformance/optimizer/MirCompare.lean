import MirAliasesFlow

/- Lift instruction rewrites to the typed blocks used by the branch matcher.
   Validity and the x86 effect convention are preserved along with traces. -/
namespace Optimizer.Mir.Scalar
open MirDce Uses
open Branch (CFG source)

variable {E : Type}

def identityFold : Branch.Inst E → Branch.Inst E
  | .assign t d x rhs =>
    .assign t d x (match t with
      | .arm64 => arm64Rules rhs
      | .x86 => x86Rules rhs)
  | i => i

def selectFold : Branch.Inst E → Branch.Inst E
  | .select d c y n =>
    match selectRule d y n c.kind with
    | some (dst, src) => .assign .x86 dst src .mov
    | none => .select d c y n
  | i => i

structure Preserves (p q : CFG E) : Prop where
  valid : Valid (source p) → Valid (source q)
  effects : TargetPass.ScalarEffects (source p) → TargetPass.ScalarEffects (source q)
  defs : (definitions (source q)).Sublist (definitions (source p))
  sound : ∀ pc : E → Nat, trace pc (source q) = trace pc (source p)

theorem Preserves.trans {p q r : CFG E} (a : Preserves p q) (b : Preserves q r) :
    Preserves p r :=
  ⟨b.valid ∘ a.valid, b.effects ∘ a.effects, b.defs.trans a.defs,
    fun pc => (b.sound pc).trans (a.sound pc)⟩

theorem identity_eq (i : Branch.Inst E) :
    Branch.lower (identityFold i) = Branch.lower i := by
  cases i with
  | assign t d x rhs =>
    cases t <;> simp [identityFold, Branch.lower, Mir.lower, arm64_eq, x86_eq, fold_sound]
  | _ => rfl

theorem immediate (p : CFG E) : Preserves p (p.map (List.map identityFold)) := by
  have same : source (p.map (List.map identityFold)) = source p := by
    simp [source, List.map_map, Function.comp_def, identity_eq]
  constructor <;> simp [same]

theorem select_step (i : Branch.Inst E) (snap : File) (s : State E) :
    MirDce.step snap (Branch.lower (selectFold i)) s = MirDce.step snap (Branch.lower i) s := by
  cases i with
  | select d c y n =>
    have same : Branch.lower (selectFold (.select d c y n : Branch.Inst E)) =
        Mir.lower .x86 (Select.simplify (.select d c y n)) := by
      simp only [selectFold, Select.simplify]
      cases selectRule d y n c.kind with
      | some p => cases p; rfl
      | none => rfl
    rw [same]
    exact Select.step_sound _ _ _
  | _ => rfl

theorem select_dst (i : Branch.Inst E) :
    destination (Branch.lower (selectFold i)) = destination (Branch.lower i) := by
  cases i with
  | select d c y n => by_cases h : y = n <;> simp [selectFold, select_eq, h] <;> rfl
  | _ => rfl

theorem select_uses (i : Branch.Inst E) :
    ordinary (Branch.lower (selectFold i)) ⊆ ordinary (Branch.lower i) := by
  cases i with
  | select d c y n =>
    by_cases h : y = n <;> simp [selectFold, select_eq, h, Branch.lower,
      Select.original, Mir.lower, ordinary, reads]
  | _ => exact List.Subset.refl _

theorem select (p : CFG E) : Preserves p (p.map (List.map selectFold)) := by
  constructor
  · intro h b mem
    simp only [source, List.map_map, Function.comp_def, List.mem_map] at mem
    obtain ⟨xs, hx, rfl⟩ := mem
    exact map_ssa xs select_dst select_uses (h _ (List.mem_map_of_mem hx))
  · intro h d src f mem
    simp only [source, List.map_map, Function.comp_def, List.mem_flatten, List.mem_map] at mem
    obtain ⟨_, ⟨b, hb, rfl⟩, mem⟩ := mem
    obtain ⟨i, hi, eq⟩ := List.mem_map.mp mem
    have same : Branch.lower i = Op.effect d src f := by
      cases i with
      | select => simp only [selectFold, select_eq] at eq; split at eq <;> contradiction
      | _ => exact eq
    exact h d src f (List.mem_flatten.mpr ⟨_, List.mem_map_of_mem hb, List.mem_map.mpr ⟨i, hi, same⟩⟩)
  · simp only [source, List.map_map, Function.comp_def]
    apply definitions_map
    intro b _
    simp [writes, List.filterMap_map, Function.comp_def, select_dst]
  · intro pc
    simp only [source, List.map_map, Function.comp_def]
    exact trace_map_steps _ _ _ _ (fun i _ => select_step i)

#print axioms identity_eq
#print axioms immediate
#print axioms select_step
#print axioms select
end Optimizer.Mir.Scalar

/- Run scalar elimination without losing instruction constructors. This
   lets later passes match and transform the resulting program again. -/
namespace Optimizer.Mir.Removal
open MirDce Uses TargetPass
open Branch (CFG source)

variable {E : Type}

def filter (keep : Op E → Bool) (p : CFG E) : CFG E :=
  p.map (List.filter (keep ∘ Branch.lower))

theorem filter_eq (keep : Op E → Bool) (p : CFG E) :
    source (filter keep p) = (source p).map (List.filter keep) := by
  simp [source, filter, List.map_map, Function.comp_def, List.filter_map]

theorem sublist {P : List (Op E) → Prop} {ops : MirDce.Program E} (keep : Op E → Bool)
    (mono : ∀ {xs ys}, P ys → List.Sublist xs ys → P xs)
    (h : ∀ b ∈ ops, P b) : ∀ b ∈ ops.map (List.filter keep), P b := by
  intro b mem
  obtain ⟨xs, hx, rfl⟩ := List.mem_map.mp mem
  exact mono (h xs hx) List.filter_sublist

theorem valid (keep : Op E → Bool) (p : CFG E) (h : Valid (source p)) :
    Valid (source (filter keep p)) := by
  rw [filter_eq]
  exact sublist (P := LocalSSA) keep LocalSSA.sublist h

theorem effects (keep : Op E → Bool) (p : CFG E) (h : ScalarEffects (source p)) :
    ScalarEffects (source (filter keep p)) := by
  rw [filter_eq, effects_iff]
  exact sublist (P := NoResult) keep (fun hy sub d src f mem => hy d src f (sub.subset mem))
    ((effects_iff _).mp h)

theorem defs (keep : Op E → Bool) (p : CFG E) :
    (definitions (source (filter keep p))).Sublist (definitions (source p)) := by
  rw [filter_eq]
  simp only [source, List.map_map]
  exact definitions_map _ _ _ fun _ _ => List.filter_sublist.filterMap destination

def x86 (allocated : Bool) (p : CFG E) : CFG E :=
  let remove := Projected.removePhis allocated
  filter (x86Keep remove (live remove (source p).flatten).contains) p

theorem x86_eq (allocated : Bool) (p : CFG E) (h : (definitions (source p)).Nodup)
    (bits : Bitmap.Bits) (done : Index.Marks (Projected.removePhis allocated) (source p) bits) :
    source (x86 allocated p) = x86Sweep (Projected.removePhis allocated) bits (source p) := by
  rw [(Index.exact_marks _ h _ _).mp done]
  exact filter_eq _ _

theorem x86_sound (allocated : Bool) (p : CFG E) :
    Scalar.Preserves p (x86 allocated p) := by
  refine ⟨valid _ _, effects _ _, defs _ _, ?_⟩
  intro pc
  simp only [x86, filter_eq]
  exact (TargetPass.x86_sound allocated _).2 _ (Bitmap.terminates _ _) pc

def sweep (p : CFG E) : CFG E := filter (armKeep (used (source p))) p

theorem sweep_eq (p : CFG E) : source (sweep p) = armSweep (source p) :=
  filter_eq _ _

def arm (p : CFG E) : CFG E :=
  if (source (sweep p)).flatten.length < (source p).flatten.length then arm (sweep p) else p
termination_by (source p).flatten.length
decreasing_by assumption

theorem arm_eq (p : CFG E) : source (arm p) = armEliminate (source p) := by
  rw [arm, armEliminate, ← sweep_eq]
  split
  · exact arm_eq (sweep p)
  · rfl
termination_by (source p).flatten.length
decreasing_by assumption

theorem arm_sound (p : CFG E) : Scalar.Preserves p (arm p) := by
  have one : Scalar.Preserves p (sweep p) := by
    refine ⟨valid _ _, effects _ _, defs _ _, ?_⟩
    intro pc
    rw [sweep_eq, arm_sweep]
    funext n s
    have closed : Closed (source p).flatten (used (source p)) :=
      fun i hi _ _ hk => List.mem_flatMap.mpr ⟨i, hi, hk⟩
    exact prune_sound pc _ _ closed n s.1 s.2 s.2 (fun _ _ => rfl)
  rw [arm]
  split
  · exact one.trans (arm_sound (sweep p))
  · exact ⟨id, id, .refl _, fun _ => rfl⟩
termination_by (source p).flatten.length
decreasing_by assumption

#print axioms filter_eq
#print axioms valid
#print axioms effects
#print axioms defs
#print axioms x86_eq
#print axioms x86_sound
#print axioms arm_eq
#print axioms arm_sound
end Optimizer.Mir.Removal

/- AArch64 fuse_compare_selects. The definition table and use counts
   refer to the input even when a block contains several replacements. -/
namespace Optimizer.Mir.Compare
open MirDce Uses

variable {E : Type}
abbrev Code (E : Type) := List (Branch.Inst E)

inductive Pred where
  | reg (lhs rhs : Reg) (cmp : Word → Word → Bool)
  | imm (lhs : Reg) (cmp : Word → Bool)
  | zero (lhs : Reg) (ne : Bool)

def Pred.rhs : Pred → Branch.Rhs E
  | .reg l r f => .compare l r f
  | .imm l f => .immediate l f
  | .zero l ne => .zero l ne

def Pred.condition : Pred → Select.Condition
  | .reg l r f => .cmp l r f
  | .imm l f => .imm l f
  | .zero l ne => .imm l (Branch.zeroTest ne)

def Pred.value (p : Pred) (r : File) :=
  (p.rhs : Branch.Rhs Unit).value () (p.condition.inputs.map r)

theorem Pred.inputs (p : Pred) :
    (p.rhs : Branch.Rhs E).inputs = p.condition.inputs := by cases p <;> rfl

theorem Pred.eval (p : Pred) (e : E) (r : File) :
    (p.rhs : Branch.Rhs E).value e ((p.rhs : Branch.Rhs E).inputs.map r) = p.value r := by
  cases p <;> rfl

def extract : Branch.Rhs E → Option Pred
  | .compare l r f => some (.reg l r f)
  | .immediate l f => some (.imm l f)
  | .zero l ne => some (.zero l ne)
  | .load _ => none

def last (xs : Code E) (d : Reg) :=
  xs.reverse.find? fun i => destination (Branch.lower i) == some d

theorem last_eq (xs : Code E) (d : Reg) :
    last xs d = xs.foldl
      (fun a i => if destination (Branch.lower i) = some d then some i else a) none := by
  have aux (xs : Code E) (init : Option (Branch.Inst E)) :
      (last xs d).or init = xs.foldl
        (fun a i => if destination (Branch.lower i) = some d then some i else a) init := by
    induction xs generalizing init with
    | nil => rfl
    | cons i xs ih =>
      rw [List.foldl_cons, ← ih]
      by_cases h : destination (Branch.lower i) = some d <;>
        cases he : last xs d <;> unfold last at he <;> simp [last, he, h]
  simpa using aux xs none

def lookup (xs : Code E) (d : Reg) : Option Pred :=
  match last xs d with
  | some (.producer _ rhs) => extract rhs
  | _ => none

theorem lookup_mem {xs : Code E} {d : Reg} {p : Pred} (h : lookup xs d = some p) :
    Branch.Inst.producer d p.rhs ∈ xs := by
  unfold lookup at h
  split at h
  · rename_i k rhs hit
    have mem := List.mem_reverse.mp (List.mem_of_find?_eq_some hit)
    have eq := List.find?_some hit
    simp [Branch.lower, destination] at eq
    subst k
    cases rhs <;> simp [extract] at h <;> subst p <;> exact mem
  · contradiction

abbrev Table := Reg → Option Pred

def choose (uses : List Reg) (xs : Code E) : Table := fun k =>
  if Projected.fuseUses (Uses.count .arm64 k 0 uses) then lookup xs k else none

def Pred.isImm : Pred → Bool
  | .reg .. => false
  | _ => true

def update (table : Table) : Branch.Inst E → Branch.Inst E
  | .select d (.plain k) y n =>
    match table k with
    | some p =>
      let values := Projected.fuseValues p.isImm y n
      .select d p.condition values.1 values.2
    | none => .select d (.plain k) y n
  | i => i

def replaced (table : Table) : Branch.Inst E → List Reg
  | .select _ (.plain k) _ _ => if (table k).isSome then [k] else []
  | _ => []

def retained (table : Table) : Branch.Inst E → List Reg
  | .select _ (.plain k) y n => if (table k).isSome then [y,n] else [k,y,n]
  | i => reads (Branch.lower i)

def keep (removed : List Reg) : Branch.Inst E → Bool
  | .producer k _ => !removed.contains k
  | _ => true

def optimize (uses : List Reg) (xs : Code E) : Code E :=
  let t := choose uses xs
  (xs.map (update t)).filter (keep (xs.flatMap (replaced t)))

theorem choose_mem {uses : List Reg} {xs : Code E} {k : Reg} {p : Pred}
    (hit : choose uses xs k = some p) : Branch.Inst.producer k p.rhs ∈ xs ∧ uses.count k = 1 := by
  simp only [choose, Projected.fuse_uses, decide_eq_true_eq, count_eq, cap, Nat.zero_add] at hit
  split at hit
  · exact ⟨lookup_mem hit, by assumption⟩
  · contradiction

theorem destination_eq (t : Table) (i : Branch.Inst E) :
    destination (Branch.lower (update t i)) = destination (Branch.lower i) := by
  cases i with
  | select d c y n =>
    cases c with
    | plain k => cases h : t k <;> simp only [update, h] <;> rfl
    | _ => rfl
  | _ => rfl

theorem writes_eq (t : Table) (xs : Code E) :
    writes ((xs.map (update t)).map Branch.lower) = writes (xs.map Branch.lower) := by
  simp [writes, List.filterMap_map, Function.comp_def, destination_eq]

#print axioms Pred.eval
#print axioms last_eq
#print axioms lookup_mem
#print axioms choose_mem
#print axioms writes_eq
end Optimizer.Mir.Compare

namespace Optimizer.Mir.Compare
open MirDce Uses

variable {E : Type} {xs : Code E} {i : Branch.Inst E} {r : State E → File} {t : Table}

def Ready (k : Reg) (p : Pred) (xs : Code E) (r : State E → File) :=
  k ∉ writes (xs.map Branch.lower) ∧
  (∀ j ∈ p.condition.inputs, j ∉ writes (xs.map Branch.lower)) ∧ ∀ seed, r seed k = p.value (r seed)

/-- Each selected comparison is either still in the suffix or has already
    established a stable result and stable inputs. Other effects may freely
    change memory and every unmentioned register. -/
def Inv (t : Table) (xs : Code E) (r : State E → File) :=
  ∀ k p, t k = some p → Branch.Inst.producer k p.rhs ∈ xs ∨ Ready k p xs r

theorem initial (uses : List Reg) (xs : Code E) (r : State E → File) : Inv (choose uses xs) xs r :=
  fun _ _ hit => .inl (choose_mem hit).1

theorem ready (inv : Inv t xs r) {k : Reg} {p : Pred}
    (hit : t k = some p) (h : k ∉ writes (xs.map Branch.lower)) : Ready k p xs r := by
  rcases inv k p hit with mem | ok
  · exact False.elim (h (List.mem_filterMap.mpr ⟨_, List.mem_map_of_mem mem, rfl⟩))
  · exact ok

theorem stable_pred (p : Pred) (r r' : File) (same : ∀ j ∈ p.condition.inputs, r' j = r j) :
    p.value r' = p.value r := by
  simp only [Pred.value, List.map_congr_left same]

-- Quantify over initial states inside the invariant. Validity of the
-- transformed code then holds even for an empty external state space.
theorem advance (snap : File) (s : State E → State E)
    (inv : Inv t (i :: xs) (fun seed => (s seed).2))
    (ssa : LocalSSA ((i :: xs).map Branch.lower)) :
    Inv t xs (fun seed => (MirDce.step snap (Branch.lower i) (s seed)).2) := by
  intro k p hit
  let s' := MirDce.step snap (Branch.lower i) ∘ s
  have next (d : Reg) (fresh : d ∉ writes ((i :: xs).map Branch.lower)) :
      d ∉ writes (xs.map Branch.lower) ∧ ∀ seed, (s' seed).2 d = (s seed).2 d := by
    have sub : [Branch.lower i].Sublist ((i :: xs).map Branch.lower) :=
      List.singleton_sublist.mpr List.mem_cons_self
    exact ⟨fun h => fresh (writes_mono (List.subset_cons_of_subset _ (List.Subset.refl _)) h),
      fun seed => stable snap (s seed) _ d (fun h => fresh ((sub.filterMap destination).subset h))⟩
  rcases inv k p hit with mem | ⟨fresh, inputs, eq⟩
  · rcases List.mem_cons.mp mem with eq | tail
    · right
      subst i
      obtain ⟨dst, reads, _⟩ := local_cons.mp ssa
      have safe (j : Reg) (hj : j ∈ p.condition.inputs) :=
        next j (reads j (by simpa only [Branch.lower, ordinary, MirDce.reads, Pred.inputs] using hj))
      refine ⟨dst k rfl, fun j hj => (safe j hj).1, ?_⟩
      intro seed
      refine Eq.trans ?_ (stable_pred p (s seed).2 _ (fun j hj => (safe j hj).2 seed)).symm
      simp [Branch.lower, MirDce.step, exec, MirDce.write, Pred.eval]
    · exact Or.inl tail
  · right
    refine ⟨(next k fresh).1, fun j hj => (next j (inputs j hj)).1, ?_⟩
    intro seed
    exact ((next k fresh).2 seed).trans
      ((eq seed).trans (stable_pred p (s seed).2 _ (fun j hj => (next j (inputs j hj)).2 seed)).symm)

theorem select_step (p : Pred) (snap : File) (s : State E) (d k y n : Reg)
    (value : s.2 k = p.value s.2) :
    MirDce.step snap (Branch.lower (.select d (.plain k) y n)) s =
    MirDce.step snap (Branch.lower (.select d p.condition y n)) s := by
  simp only [Branch.lower, Select.original, Mir.lower, MirDce.step, exec,
    List.map_append, List.map_cons, List.map_nil, Select.Condition.inputs, Bool.false_eq_true, ↓reduceIte, value]
  cases p with
  | reg l r f =>
    cases h : f (s.2 l) (s.2 r) <;> simp [Pred.value, Pred.rhs, Pred.condition,
      Branch.Rhs.value, Select.Condition.eval, Select.Condition.inputs, h]
  | imm l f =>
    cases h : f (s.2 l) <;> simp [Pred.value, Pred.rhs, Pred.condition,
      Branch.Rhs.value, Select.Condition.eval, Select.Condition.inputs, h]
  | zero l ne =>
    cases h : Branch.zeroTest ne (s.2 l) <;> simp [Pred.value, Pred.rhs, Pred.condition,
      Branch.Rhs.value, Select.Condition.eval, Select.Condition.inputs, h]

theorem at_use (snap : File) (s : State E → State E)
    (inv : Inv t (i :: xs) (fun seed => (s seed).2))
    (ssa : LocalSSA ((i :: xs).map Branch.lower)) :
    (∀ seed, MirDce.step snap (Branch.lower i) (s seed) =
      MirDce.step snap (Branch.lower (update t i)) (s seed)) ∧
    ∀ j ∈ ordinary (Branch.lower (update t i)), j ∉ writes ((i :: xs).map Branch.lower) := by
  have safe := (local_cons.mp ssa).2.1
  cases i with
  | select d c y n =>
    cases c with
    | plain k =>
      cases h : t k with
      | none => simp only [update, h]; exact ⟨fun _ => trivial, safe⟩
      | some p =>
        have ok := ready inv h (safe k List.mem_cons_self)
        simp only [update, h, Projected.fuse_values]
        refine ⟨fun seed => select_step p snap (s seed) d k y n (ok.2.2 seed), ?_⟩
        intro j hj
        rcases List.mem_append.mp hj with input | choice
        · exact ok.2.1 j input
        · exact safe _ (List.mem_cons_of_mem _ choice)
    | _ => exact ⟨fun _ => rfl, safe⟩
  | _ => exact ⟨fun _ => rfl, safe⟩

theorem evaluate (snap : File) (s : State E → State E)
    (inv : Inv t xs (fun seed => (s seed).2))
    (ssa : LocalSSA (xs.map Branch.lower)) :
    let q := (xs.map (update t)).map Branch.lower
    (∀ seed, exec snap (xs.map Branch.lower) (s seed) = exec snap q (s seed)) ∧ LocalSSA q := by
  induction xs generalizing s with
  | nil => exact ⟨fun _ => rfl, ssa⟩
  | cons i xs ih =>
    obtain ⟨dst, _, later⟩ := local_cons.mp ssa
    obtain ⟨step, read⟩ := at_use snap s inv ssa
    obtain ⟨eq, rest⟩ := ih (MirDce.step snap (Branch.lower i) ∘ s) (advance snap s inv ssa) later
    constructor
    · intro seed
      simp only [List.map_cons, exec_cons, ← step]
      exact eq seed
    · apply local_cons.mpr
      refine ⟨?_, ?_, rest⟩
      · rw [destination_eq, writes_eq]
        exact dst
      · intro j hj
        change j ∉ writes (((i :: xs).map (update t)).map Branch.lower)
        rw [writes_eq]
        exact read j hj

#print axioms initial
#print axioms ready
#print axioms advance
#print axioms select_step
#print axioms evaluate
end Optimizer.Mir.Compare

namespace Optimizer.Mir.Compare
open MirDce Uses MirDce.Fusion

variable {E : Type} {xs : Code E} {regs : List Reg}

theorem single (d : Reg) (mem : d ∈ xs.flatMap (replaced (choose regs xs))) :
    regs.count d = 1 := by
  obtain ⟨i, _, hi⟩ := List.mem_flatMap.mp mem
  cases i with
  | select _ c =>
    cases c with
    | plain k =>
      cases h : choose regs xs k with
      | none => simp [replaced, h] at hi
      | some p =>
        simp [replaced, h] at hi
        exact hi.symm ▸ (choose_mem h).2
    | _ => contradiction
  | _ => contradiction

theorem count_one (t : Table) (d : Reg) (i : Branch.Inst E) :
    (reads (Branch.lower i)).count d =
      (retained t i).count d + (replaced t i).count d := by
  cases i with
  | select dst c y n =>
    cases c with
    | plain k =>
      cases h : t k with
      | none => simp only [retained, replaced, h]; rfl
      | some p =>
        change [k,y,n].count d = (retained t (.select dst (.plain k) y n : Branch.Inst E)).count d +
          (replaced t (.select dst (.plain k) y n : Branch.Inst E)).count d
        simp [retained, replaced, h, List.count_cons]
    | _ => rfl
  | _ => rfl

theorem counts (t : Table) (d : Reg) (xs : Code E) :
    (uses (xs.map Branch.lower)).count d =
      (xs.flatMap (retained t)).count d + (xs.flatMap (replaced t)).count d := by
  induction xs with
  | nil => rfl
  | cons i xs ih =>
    have head := count_one t d i
    simp only [uses, List.map_cons, List.flatMap_cons, List.count_append] at ih ⊢
    omega

theorem input (i : Branch.Inst E) (mem : i ∈ xs) (regs : List Reg) :
    reads (Branch.lower (update (choose regs xs) i)) ⊆ xs.flatMap (retained (choose regs xs)) := by
  intro k hk
  have here (m : k ∈ retained (choose regs xs) i) :=
    List.mem_flatMap.mpr ⟨i, mem, m⟩
  cases i with
  | select dst c y n =>
    cases c with
    | plain d =>
      cases h : choose regs xs d with
      | none =>
        apply here
        simp only [retained, h]
        simp only [update, h] at hk
        exact hk
      | some p =>
        simp only [update, h, Projected.fuse_values] at hk
        rcases List.mem_append.mp hk with arg | val
        · apply List.mem_flatMap.mpr
          refine ⟨_, (choose_mem h).1, ?_⟩
          simpa only [retained, Branch.lower, reads, Pred.inputs] using arg
        · apply here
          simpa [retained, h] using val
    | _ => exact here hk
  | _ => exact here hk

theorem inputs (xs : Code E) (regs : List Reg) :
    uses ((xs.map (update (choose regs xs))).map Branch.lower) ⊆ xs.flatMap (retained (choose regs xs)) := by
  intro k hk
  obtain ⟨_, hi, arg⟩ := List.mem_flatMap.mp hk
  obtain ⟨_, mem, rfl⟩ := List.mem_map.mp hi
  obtain ⟨i, orig, rfl⟩ := List.mem_map.mp mem
  exact input i orig regs arg

theorem outputs (xs : Code E) (regs : List Reg) :
    uses ((optimize regs xs).map Branch.lower) ⊆ xs.flatMap (retained (choose regs xs)) := by
  intro k hk
  obtain ⟨_, hi, arg⟩ := List.mem_flatMap.mp hk
  obtain ⟨_, mem, rfl⟩ := List.mem_map.mp hi
  obtain ⟨i, orig, rfl⟩ := List.mem_map.mp (List.mem_filter.mp mem).1
  exact input i orig regs arg

theorem delete (xs : Code E) (removed u : List Reg) (h : ∀ d ∈ removed, d ∉ u) :
    (xs.map Branch.lower).filter (MirDce.keep u) =
      ((xs.filter (keep removed)).map Branch.lower).filter (MirDce.keep u) := by
  induction xs with
  | nil => rfl
  | cons i xs ih =>
    by_cases active : keep removed i
    · simp only [List.filter_cons, active, ↓reduceIte, List.map_cons, ih]
    · cases i with
      | producer k rhs =>
        simp only [List.filter_cons, if_neg active, List.map_cons]
        simp [keep] at active
        simp [Branch.lower, MirDce.keep, h k active, ih]
      | _ => contradiction

#print axioms single
#print axioms counts
#print axioms inputs
#print axioms outputs
#print axioms delete
end Optimizer.Mir.Compare
