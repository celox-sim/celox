import MirConstants

namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable (mode : Target) {E : Type} {p : Program E} {g : Graph} {u v : Table} {d : Reg} {k : Word}
  {x : Expr} {i : Inst E}

def Justified (p : Program E) (u : Table) :=
  ∀ d k, u d = some k → ∃ x, Inst.calc d x ∈ p.flatten ∧ operand mode u x = some k

def literal : Inst E → Bool
  | .calc _ (.literal _) => true
  | _ => false

def seeds (p : Program E) := scan mode (p.flatten.filter literal) (fun _ => none)

def table (p : Program E) := solve mode p (seeds mode p)

theorem visit_calc (u : Table) (d : Reg) (x : Expr) :
    visit mode u (Inst.calc (E := E) d x) d = (u d).or (operand mode u x) := by
  rw [visit, Analysis.visit, calc_dst, if_pos rfl]
  rfl

theorem Justified.visit (h : Justified mode p u) (hi : i ∈ p.flatten) :
    Justified mode p (Constants.visit mode u i) := by
  intro d k mem
  have inc := visit_extend mode u i
  cases old : u d with
  | some a =>
    rw [inc _ _ old] at mem
    cases mem
    obtain ⟨x, m, known⟩ := h _ _ old
    exact ⟨x, m, persistent mode inc known⟩
  | none =>
    by_cases dst : destination i.op = some d
    · cases i with
      | «calc» r x =>
        rw [calc_dst] at dst
        cases dst
        rw [visit_calc, old] at mem
        exact ⟨x, hi, persistent mode inc mem⟩
      | _ => simp [Constants.visit, Analysis.visit, analysis, old] at mem
    · rw [visit_at mode _ _ dst, old] at mem
      contradiction

theorem Justified.scan (h : Justified mode p u) (xs : List (Inst E)) (sub : xs ⊆ p.flatten) :
    Justified mode p (Constants.scan mode xs u) := by
  induction xs generalizing u with
  | nil => exact h
  | cons i xs ih =>
    exact ih (h.visit mode (sub List.mem_cons_self)) (fun _ m => sub (List.mem_cons_of_mem _ m))

theorem Justified.solve (h : Justified mode p u) : Justified mode p (Constants.solve mode p u) := by
  induction u using Constants.solve.induct mode p with
  | case1 u v lt ih => rw [Constants.solve, if_pos lt]; exact ih (h.scan mode _ (List.Subset.refl _))
  | case2 u v done => rw [Constants.solve, if_neg done]; exact h

theorem empty (p : Program E) : Justified mode p (fun _ => none) := fun _ _ h => by contradiction

theorem seeded (p : Program E) : Justified mode p (seeds mode p) :=
  (empty mode p).scan mode _ (List.filter_sublist.subset)

theorem seed_facts (h : SSA g (source p)) : Invariant g p (facts (seeds mode p)) := by
  have free : Invariant g p (facts (fun _ => none)) :=
    ⟨fun _ _ _ _ m => by contradiction, fun _ _ _ _ _ _ _ _ _ m => by contradiction⟩
  exact (analysis mode E).scan_ok h free List.filter_sublist.subset

theorem valid (h : SSA g (source p)) : Invariant g p (facts (table mode p)) :=
  solved mode h (seed_facts mode h)

theorem agrees (h : SSA g (source p)) (just : Justified mode p u) (m : Inst.calc d x ∈ p.flatten)
    (hit : u d = some k) : operand mode u x = some k := by
  obtain ⟨y, belongs, value⟩ := just d k hit
  have unique := h.unique
  rw [definitions_eq] at unique
  have same := unique_op unique m belongs (calc_dst _ _) (calc_dst _ _)
  cases same
  exact value

theorem inside_scan {xs : List (Inst E)} (m : Inst.calc d x ∈ xs) (u : Table)
    (result : operand mode u x = some k) : (scan mode xs u d).isSome := by
  induction xs generalizing u with
  | nil => contradiction
  | cons i xs ih =>
    rcases List.mem_cons.mp m with rfl | later
    · have hit := visit_calc mode (E := E) u d x
      have use := scan_extend mode xs (visit mode u (Inst.calc (E := E) d x))
      cases prev : u d with
      | some a =>
        rw [prev] at hit
        exact Option.isSome_iff_exists.mpr ⟨_, use _ a hit⟩
      | none =>
        rw [prev, result] at hit
        exact Option.isSome_iff_exists.mpr ⟨_, use _ k hit⟩
    · exact ih later _ (persistent mode (visit_extend mode u i) result)

theorem complete (h : SSA g (source p)) (m : Inst.calc d x ∈ p.flatten) :
    table mode p d = operand mode (table mode p) x := by
  cases hit : table mode p d with
  | some k => exact (agrees mode h (seeded mode p).solve m hit).symm
  | none =>
    cases result : operand mode (table mode p) x with
    | none => rfl
    | some k =>
      have filled := inside_scan mode m (table mode p) result
      have stop : scan mode p.flatten (table mode p) = table mode p := fixed mode _ _
      simp [stop, hit] at filled

#print axioms Justified.solve
#print axioms seeded
#print axioms seed_facts
#print axioms valid
#print axioms agrees
#print axioms inside_scan
#print axioms complete
end Optimizer.Mir.Arithmetic.Constants

/- Each in-place round starts with the constants already materialized.
   Scanning one mutable instruction commutes with writing the corresponding
   destination into the table for the immutable input. -/
namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable (mode : Target) {E : Type} {p : Program E} {g : Graph} {u v : Table} {d : Reg} {k : Word}
  {x : Expr} {i : Inst E}

def materialize (u : Table) : Inst E → Inst E
  | .calc d x => match u d with
    | some k => .calc d (.literal k)
    | none => .calc d x
  | i => i

def writeback (u : Table) : Inst E → Table × Inst E × Bool
  | .calc d x =>
    match foldWith mode u x with
    | some v => (fun r => if r = d then some v else u r, .calc d (.literal v), true)
    | none => (u, .calc d x, false)
  | i => (u, i, false)

def sweep : List (Inst E) → Table → Table × List (Inst E) × Bool
  | [], u => (u, [], false)
  | i :: xs, u =>
    let (v,j,changed) := writeback mode u i
    let (z,ys,again) := sweep xs v
    (z, j :: ys, changed || again)

def Seeded (p : Program E) (u : Table) :=
  ∀ d k, Inst.calc d (.literal k) ∈ p.flatten → u d = some k

theorem initialized (h : SSA g (source p)) : Seeded p (seeds mode p) := by
  intro d k m
  have hit := inside_scan mode (List.mem_filter.mpr ⟨m, (rfl : literal _ = true)⟩)
    (fun _ => none) (k := k) rfl
  obtain ⟨v,hv⟩ := Option.isSome_iff_exists.mp hit
  exact hv.trans (agrees mode h (seeded mode p) m hv).symm

theorem Seeded.extend (seed : Seeded p u) (inc : Constants.extend u v) : Seeded p v :=
  fun _ _ m => inc _ _ (seed _ _ m)

theorem writeback_ok (seed : Seeded p u) (m : i ∈ p.flatten) :
    let step := writeback mode u (materialize u i)
    step.1 = visit mode u i ∧ step.2.1 = materialize (visit mode u i) i ∧
      (step.2.2 = false ↔ visit mode u i = u) := by
  cases i with
  | «calc» d x =>
    by_cases already : (u d).isSome
    · obtain ⟨k,hk⟩ := Option.isSome_iff_exists.mp already
      have same : visit mode u (Inst.calc (E := E) d x) = u := by
        funext r
        by_cases eq : r = d
        · subst r; rw [visit_calc, hk]; rfl
        · exact visit_at mode _ _ (by simp [Ne.symm eq])
      simp [same, materialize, hk, writeback]
    · have empty : u d = none := by simpa using already
      have operandEq : operand mode u x = foldWith mode u x := by
        cases x with
        | literal v => simp [seed _ _ m] at empty
        | _ => rfl
      have hit := visit_calc mode (E := E) u d x
      rw [empty, operandEq] at hit
      cases val : foldWith mode u x with
      | none =>
        have same : visit mode u (Inst.calc (E := E) d x) = u := by
          funext r
          by_cases eq : r = d
          · subst r; rw [hit, val, empty]; rfl
          · exact visit_at mode _ _ (by simp [Ne.symm eq])
        simp [same, materialize, empty, writeback, val]
      | some v =>
        have same : visit mode u (Inst.calc (E := E) d x) =
            (fun r => if r = d then some v else u r) := by
          funext r
          by_cases eq : r = d
          · subst r; rw [hit, val, if_pos rfl]; rfl
          · rw [if_neg eq]; exact visit_at mode _ _ (by simp [Ne.symm eq])
        have diff : visit mode u (Inst.calc (E := E) d x) ≠ u :=
          fun eq => by have bad := congrFun eq d; simp [same, empty] at bad
        simp only [materialize, empty, writeback, val, same, ↓reduceIte]
        rw [same] at diff
        simp [diff]
  | load d n read =>
    have same : visit mode u (.load (E := E) d n read) = u := by
      funext r; simp [visit, Analysis.visit, analysis]
    simp [same, materialize, writeback]
  | other inst =>
    have same : visit mode u (.other inst) = u := by
      funext r; simp [visit, Analysis.visit, analysis]
    simp [same, materialize, writeback]

#print axioms initialized
#print axioms writeback_ok
end Optimizer.Mir.Arithmetic.Constants

namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable (mode : Target) {E : Type} {p : Program E} {g : Graph} {u v z : Table} {d : Reg} {k : Word}
  {x : Expr} {i : Inst E} {xs : List (Inst E)}

theorem materialize_eq (i : Inst E)
    (same : ∀ d, destination i.op = some d → u d = v d) :
    materialize u i = materialize v i := by
  cases i with
  | «calc» d x => simp only [materialize, same d (calc_dst ..)]
  | _ => rfl

theorem stable_tail (uniq : ((i :: xs).filterMap (destination ∘ Inst.op)).Nodup) (u : Table) :
    xs.map (materialize u) = xs.map (materialize (visit mode u i)) ∧
    materialize (visit mode u i) i = materialize (scan mode xs (visit mode u i)) i := by
  have fresh (d : Reg) (eq : destination i.op = some d) :
      d ∉ xs.filterMap (destination ∘ Inst.op) := by
    simp only [List.filterMap_cons, Function.comp_apply, eq, List.nodup_cons] at uniq
    exact uniq.1
  constructor
  · apply List.map_congr_left
    intro j m
    apply materialize_eq
    intro d hd
    exact (visit_at mode _ _ (fun eq => fresh _ eq (List.mem_filterMap.mpr ⟨_,m,hd⟩))).symm
  · exact materialize_eq _ (fun _ eq => (unchanged mode (fresh _ eq) _).symm)

theorem extend.antisymm (uv : extend u v) (vu : extend v u) : u = v := by
  funext d
  cases a : u d with
  | some k => exact (uv _ _ a).symm
  | none =>
    cases b : v d with
    | some k => rw [vu _ _ b] at a; contradiction
    | none => rfl

theorem changes (uv : extend u v) (vz : extend v z) (a b : Bool)
    (left : a = false ↔ v = u) (right : b = false ↔ z = v) :
    (a || b) = false ↔ z = u := by
  rw [Bool.or_eq_false_iff, left, right]
  constructor
  · exact fun h => h.2.trans h.1
  · rintro rfl
    have same := uv.antisymm vz
    exact ⟨same.symm, same⟩

theorem sweep_ok (seed : Seeded p u) (mem : xs ⊆ p.flatten)
    (uniq : (xs.filterMap (destination ∘ Inst.op)).Nodup) :
    let result := sweep mode (xs.map (materialize u)) u
    let known := scan mode xs u
    result.1 = known ∧ result.2.1 = xs.map (materialize known) ∧
      (result.2.2 = false ↔ known = u) := by
  induction xs generalizing u with
  | nil => exact ⟨rfl, rfl, iff_of_true rfl rfl⟩
  | cons i xs ih =>
    have sub : xs ⊆ p.flatten := fun _ m => mem (List.mem_cons_of_mem _ m)
    have fresh := uniq.sublist ((List.Sublist.cons _ (.refl xs)).filterMap _)
    obtain ⟨a, b, c⟩ := writeback_ok mode seed (mem List.mem_cons_self)
    obtain ⟨left, right⟩ := stable_tail mode uniq u
    obtain ⟨s, t, diff⟩ := ih (seed.extend (visit_extend mode u i)) sub fresh
    simp only [List.map_cons, sweep, a, b, left, right]
    rw [s,t]
    exact ⟨rfl, rfl, changes (visit_extend mode u i) (scan_extend mode xs _) _ _ c diff⟩

def Closed (p : Program E) (u : Table) :=
  ∀ d x, Inst.calc d x ∈ p.flatten → u d = operand mode u x

theorem materialized (h : Closed mode p u) :
    p.flatten.map (materialize u) = (change (rewrite mode u) p).flatten := by
  rw [change, ← List.map_flatten]
  apply List.map_congr_left
  intro i m
  cases i with
  | «calc» d e =>
    simp only [materialize, h _ _ m, applyRule, rewrite]
    cases e <;> first | rfl | (simp only [operand]; split <;> simp_all)
  | _ => rfl

#print axioms stable_tail
#print axioms sweep_ok
#print axioms materialized
end Optimizer.Mir.Arithmetic.Constants

namespace Optimizer.Mir.Arithmetic.Constants
open MirDce Uses Flow
variable (mode : Target) {E : Type} {p : Program E} {g : Graph} {u : Table} {c : Control E}

theorem initial (h : SSA g (source p)) :
    p.flatten.map (materialize (seeds mode p)) = p.flatten := by
  let q : Program E := [p.flatten.filter literal]
  have seed : Justified mode q (seeds mode p) :=
    (empty mode q).scan mode _ (by simp [q])
  refine Eq.trans (b := p.flatten.map id) (List.map_congr_left ?_) (List.map_id ..)
  intro i m
  cases i with
  | «calc» d x =>
    rw [materialize]
    split
    · rename_i k hit
      obtain ⟨y, belongs, eq⟩ := seed d k hit
      simp only [q, List.flatten_cons, List.flatten_nil, List.append_nil, List.mem_filter] at belongs
      have unique := h.unique
      rw [definitions_eq] at unique
      have same := unique_op unique m belongs.1 (calc_dst _ _) (calc_dst _ _)
      cases same
      cases x with
      | literal => cases eq; rfl
      | _ => exact False.elim (Bool.false_ne_true belongs.2)
    · rfl
  | _ => rfl

/-- An actual scan of the mutable instruction sequence, including the
    changed flag and the final no-change visit. -/
inductive Runs (mode : Target) : List (Inst E) → Table → List (Inst E) → Table → Prop where
  | stop {xs ys : List (Inst E)} {u v : Table}
      (done : sweep mode xs u = (v,ys,false)) : Runs mode xs u ys v
  | again {xs ys zs : List (Inst E)} {u v t : Table}
      (step : sweep mode xs u = (v,ys,true)) (rest : Runs mode ys v zs t) : Runs mode xs u zs t

theorem runs (h : SSA g (source p)) (seed : Seeded p u) :
    Runs mode (p.flatten.map (materialize u)) u
      (p.flatten.map (materialize (solve mode p u))) (solve mode p u) := by
  have unique := h.unique
  rw [definitions_eq] at unique
  induction u using solve.induct mode p with
  | case1 u v lt ih =>
    have neq : scan mode p.flatten u ≠ u := fun eq => by
      change (holes p (scan mode p.flatten u)).length < _ at lt
      rw [eq] at lt
      exact Nat.lt_irrefl _ lt
    obtain ⟨same, rows, flag⟩ := sweep_ok mode seed (List.Subset.refl _) unique
    rw [solve, if_pos lt]
    refine .again ?_ (ih (seed.extend (scan_extend mode _ _)))
    exact Prod.ext same (Prod.ext rows (by simpa using mt flag.mp neq))
  | case2 u v done =>
    obtain ⟨same, rows, flag⟩ := sweep_ok mode seed (List.Subset.refl _) unique
    rw [solve, if_neg done]
    have eq := stable mode _ _ done
    apply Runs.stop
    exact Prod.ext (same.trans eq) (Prod.ext (rows.trans (by rw [eq])) (flag.mpr eq))

def optimize (p : Program E) := change (rewrite mode (table mode p)) p

theorem all_inputs (h : SSA g (source p)) (ctrl : Realizes g (source p) c) :
    let q := optimize mode p
    Runs mode p.flatten (seeds mode p) q.flatten (table mode p) ∧
    p.map List.length = q.map List.length ∧
    SSA g (source q) ∧
    ∀ e, c.entry g e → ∀ r n, trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  have actual := runs mode h (initialized mode h)
  rw [initial mode h] at actual
  have closed : Closed mode p (table mode p) := fun _ _ => complete mode h
  have endRows := materialized mode closed
  change p.flatten.map (materialize (solve mode p (seeds mode p))) = _ at endRows
  rw [endRows] at actual
  exact ⟨actual, by simp [optimize, change, List.map_map, Function.comp_def],
    ssa (correct mode _).inputs h, fun _ entry => Arithmetic.sound h ctrl (valid mode h) (correct mode _) entry⟩

#print axioms initial
#print axioms runs
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Constants

namespace Optimizer.Mir.Arithmetic.Immediate
open MirDce

variable {x y d : Reg} {v : Word} {op : Binary} {e z : Expr}

theorem right (r : File) (hit : Projected.rhsImmediate x v op = some z) :
    z.inputs ⊆ [x] ∧ z.value r = binary op (r x) v := by
  rw [Projected.rhs_immediate] at hit
  cases op with
  | wide kind =>
    cases kind with
    | add | sub =>
      obtain ⟨k, hk, rfl⟩ := Option.map_eq_some_iff.mp hit
      exact ⟨List.Subset.refl _, by simp only [Expr.value, Mir.eval, encoded_sound hk, binary, operate]⟩
    | mul => exact strength_ok hit r
    | and | or => cases hit; exact ⟨List.Subset.refl _, rfl⟩
    | xor => contradiction
  | narrow kind =>
    cases kind <;> first | contradiction | (cases hit; exact ⟨List.Subset.refl _, (narrow_and _ _).symm⟩)
  | shl | shr | sar =>
    simp only [Option.ite_none_right_eq_some, Option.some.injEq] at hit
    obtain ⟨small, rfl⟩ := hit
    exact ⟨List.Subset.refl _, by simp only [Expr.value, Mir.eval, Mir.count, imm8 small, binary]⟩

theorem commute (swap : Projected.swappable op) (a b : Word) :
    binary op a b = binary op b a := by
  cases op with
  | wide op | narrow op =>
    cases op <;> first | contradiction |
      simp only [binary, operate, BitVec.add_comm, BitVec.mul_comm, BitVec.and_comm, BitVec.or_comm]
  | _ => contradiction

theorem left (r : File) (hit : Projected.lhsImmediate y v op = some z) :
    z.inputs ⊆ [y] ∧ z.value r = binary op v (r y) := by
  rw [Projected.lhs_immediate] at hit
  split at hit
  · rename_i swap
    obtain ⟨sub, eq⟩ := right r hit
    exact ⟨sub, eq.trans (commute swap _ _)⟩
  · contradiction

theorem use (r : File) (hit : Projected.foldImmediate d (r d) e = some z) :
    z.inputs ⊆ e.inputs ∧ z.value r = e.value r := by
  cases e with
  | binary op x y =>
    rw [Projected.foldImmediate] at hit
    split at hit
    · subst y
      obtain ⟨sub, eq⟩ := right r hit
      exact ⟨List.Subset.trans sub (by simp [Expr.inputs]), eq⟩
    · split at hit
      · subst x
        obtain ⟨sub, eq⟩ := left r hit
        exact ⟨List.Subset.trans sub (by simp [Expr.inputs]), eq⟩
      · contradiction
  | cmp k x y | cmpSelect k x y _ _ =>
    rw [Projected.foldImmediate] at hit
    split at hit
    · subst y
      obtain ⟨imm, valid, rfl⟩ := Option.map_eq_some_iff.mp hit
      exact ⟨by simp [Expr.inputs], by simp [Expr.value, encoded_sound valid]⟩
    · contradiction
  | _ => contradiction

#print axioms right
#print axioms commute
#print axioms left
#print axioms use
end Optimizer.Mir.Arithmetic.Immediate

namespace Optimizer.Mir.Arithmetic.XImmediate
open MirDce Projected
variable {x y d : Reg} {v : Word} {op : Binary} {e z : Expr}

theorem short {k : BitVec 32} (hit : xShort v = some k) : k.signExtend 64 = v := by
  rw [xShort, x_sign32] at hit
  split at hit
  · cases hit; exact of_decide_eq_true (by assumption)
  · contradiction

theorem right (r : File) (hit : xRight x v op = some z) :
    z.inputs ⊆ [x] ∧ z.value r = binary op (r x) v := by
  cases op with
  | wide kind =>
    cases kind with
    | add | sub | mul | or | xor =>
      obtain ⟨k,hk,rfl⟩ := Option.map_eq_some_iff.mp hit
      exact ⟨List.Subset.refl _, by simp only [Expr.value, Mir.eval, multiplyImmediate, short hk,
        Bool.false_eq_true, ↓reduceIte, binary, operate]⟩
    | and =>
      rw [xRight] at hit
      split at hit
      · cases hit; exact ⟨List.Subset.refl _,rfl⟩
      · contradiction
  | narrow kind =>
    cases kind with
    | and => cases hit; exact ⟨List.Subset.refl _,(narrow_and _ _).symm⟩
    | mul | xor => cases hit; exact ⟨List.Subset.refl _,rfl⟩
    | _ => contradiction
  | shl | shr | sar =>
    simp only [xRight,xShiftFits,decide_eq_true_eq,Option.ite_none_right_eq_some,Option.some.injEq] at hit
    obtain ⟨lt,rfl⟩ := hit
    exact ⟨List.Subset.refl _,by simp only [Expr.value,Mir.eval,Mir.count,imm8 lt,Nat.mod_eq_of_lt lt,binary]⟩

theorem commute (h : xSwap op) (a b : Word) : binary op a b = binary op b a := by
  cases op with
  | wide k | narrow k =>
    cases k <;> first | contradiction |
      simp only [binary,operate,BitVec.mul_comm,BitVec.add_comm,BitVec.and_comm,BitVec.or_comm,BitVec.xor_comm]
  | _ => contradiction

theorem use (r : File) (hit : xImmediate d (r d) e = some z) :
    z.inputs ⊆ e.inputs ∧ z.value r = e.value r := by
  cases e with
  | binary op x y =>
    rw [xImmediate] at hit
    split at hit
    · subst y
      obtain ⟨sub, eq⟩ := right r hit
      exact ⟨List.Subset.trans sub (by simp [Expr.inputs]),eq⟩
    · split at hit
      · rename_i both
        obtain ⟨rfl,swap⟩ := both
        obtain ⟨sub,eq⟩ := right r hit
        exact ⟨List.Subset.trans sub (by simp [Expr.inputs]),eq.trans (commute swap _ _)⟩
      · contradiction
  | cmp k x y =>
    rw [xImmediate] at hit
    split at hit
    · subst y
      obtain ⟨imm,valid,rfl⟩ := Option.map_eq_some_iff.mp hit
      exact ⟨by simp [Expr.inputs], by simp [Expr.value,short valid]⟩
    · contradiction
  | _ => contradiction

#print axioms short
#print axioms right
#print axioms commute
#print axioms use
end Optimizer.Mir.Arithmetic.XImmediate

/- The first operand yielding a legal encoding wins. A known value
   outside the signed immediate range may allow a later operand to win. -/
namespace Optimizer.Mir.Arithmetic.Immediate
open MirDce Uses Flow Constants

variable (mode : Target)

def candidate : Reg → Word → Expr → Option Expr :=
  match mode with
  | .x86 => Projected.xImmediate
  | .arm64 => Projected.foldImmediate

theorem chosen {d : Reg} {e z : Expr} (r : File) (hit : candidate mode d (r d) e = some z) :
    z.inputs ⊆ e.inputs ∧ z.value r = e.value r := by
  cases mode
  · exact use r hit
  · exact XImmediate.use r hit

def first (known : Table) (e : Expr) : List Reg → Expr
  | [] => e
  | d :: rest =>
    match (known d).bind (fun v => candidate mode d v e) with
    | none => first known e rest
    | some z => z

def rewrite (known : Table) (e : Expr) := first mode known e e.inputs

theorem picked (u : Table) (e : Expr) (args : List Reg) :
    first mode u e args = e ∨ ∃ d ∈ args, ∃ v, u d = some v ∧
      candidate mode d v e = some (first mode u e args) := by
  induction args with
  | nil => exact .inl rfl
  | cons d xs ih =>
    rw [first]
    split
    · rcases ih with eq | ⟨i,m,k,a,b⟩
      · exact .inl eq
      · exact .inr ⟨_, List.mem_cons_of_mem _ m, _, a, b⟩
    · rename_i _ hit
      exact .inr ⟨d, List.mem_cons_self, Option.bind_eq_some_iff.mp hit⟩

theorem correct (u : Table) : Correct (facts u) (rewrite mode u) := by
  constructor
  · intro e
    unfold rewrite
    rcases picked mode u e e.inputs with eq | ⟨d, _, v, _, hit⟩
    · rw [eq]; exact List.Subset.refl _
    · exact (chosen mode (d := d) (fun _ => v) hit).1
  · intro e r args
    unfold rewrite
    rcases picked mode u e e.inputs with eq | ⟨d, m, v, val, hit⟩
    · rw [eq]
    · rw [← args d m v val] at hit
      exact (chosen mode r hit).2

def optimize {E : Type} (p : Program E) := change (rewrite mode (seeds mode p)) p

theorem all_inputs {E : Type} {g : Graph} {p : Program E} (h : SSA g (source p))
    {c : Control E} (ctrl : Realizes g (source p) c) :
    let q := optimize mode p
    SSA g (source q) ∧ ∀ e, c.entry g e → ∀ r n,
      trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) :=
  ⟨ssa (correct mode _).inputs h, fun _ entry => Arithmetic.sound h ctrl (seed_facts mode h) (correct mode _) entry⟩

#print axioms chosen
#print axioms picked
#print axioms correct
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Immediate
