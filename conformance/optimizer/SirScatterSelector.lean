import SirExactValue
import SirScatterStore

namespace Optimizer.Sir.Execution.Scatter.Match
open Typed Exact Projected.Scatter.Selector
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

def expr (l : Typed.Layout u false) : Nat → Option Expr := definition (graph l)

theorem active (env : l.Available a s) (use : a r) (found : expr l r = some e) :
    s.regs r = e.eval l.config r s ∧ ∀ d ∈ e.uses, a d :=
  realized env r e use found

def unseen (l : Typed.Layout u false) := (graph l).map Prod.fst

theorem possible (found : expr l r = some e) : r ∈ unseen l :=
  List.mem_map.mpr ⟨_,def_mem found,rfl⟩

def remove (xs : List Nat) (r : Nat) := xs.filter (· != r)

theorem shorter {xs : List Nat} (mem : r ∈ xs) : (remove xs r).length < xs.length :=
  List.length_filter_lt_length_iff_exists.mpr ⟨r,mem,by simp⟩

/-- The set is represented by the remaining definition ids. Lookup
    also stops on an input with no defining instruction. -/
def walk (next : Nat → Option Nat) (xs : List Nat) (r : Nat) : Nat :=
  if _mem : r ∈ xs then
    match next r with
    | none => r
    | some i => walk next (remove xs r) i
  else r
termination_by xs.length
decreasing_by exact shorter _mem

def Step (a : SSA.Set) (s : Frame u.code.width) (next : Nat → Option Nat) :=
  ∀ r i, a r → next r = some i → a i ∧ ∀ p, Known (s.regs i) p → Known (s.regs r) p

theorem walk_ok {next : Nat → Option Nat} (step : Step (u := u) a s next)
    (xs : List Nat) (r : Nat) (use : a r) :
    a (walk next xs r) ∧ ∀ p, Known (s.regs (walk next xs r)) p → Known (s.regs r) p := by
  generalize eq : walk next xs r = dst
  rw [walk.eq_def] at eq
  by_cases mem : r ∈ xs
  · rw [dif_pos mem] at eq
    cases action : next r with
    | none =>
      rw [action] at eq
      subst dst
      exact ⟨use,fun _ h => h⟩
    | some i =>
      rw [action] at eq
      subst dst
      obtain ⟨arg,lift⟩ := step r i use action
      obtain ⟨hit,pass⟩ := walk_ok step (remove xs r) i arg
      exact ⟨hit,fun v got => lift v (pass v got)⟩
  · rw [dif_neg mem] at eq
    subst dst
    exact ⟨use,fun _ h => h⟩
termination_by xs.length
decreasing_by apply shorter; assumption

theorem fits_iff : fitsWidth p n = true ↔ p < 2^n := by
  by_cases eq : p = 0
  · simp [fitsWidth,eq,Nat.two_pow_pos]
  · simp only [fitsWidth, enough, beq_iff_eq, Bool.or_eq_true, decide_eq_true_eq, eq,
      false_or, Nat.succ_le_iff]
    exact Nat.log2_lt eq

theorem ident_known {w : Nat} {v : Word w} (known : Known v p) (le : w ≤ n) :
    Known (castWord n false v) p := by
  simp [Known,castWord,known.1,known.2,
    Nat.mod_eq_of_lt (Nat.lt_of_lt_of_le known.bound (Nat.pow_le_pow_right (by decide) le))]

theorem cut_known {w : Nat} {v : Word w} (known : Known v p) (le : w ≤ n) :
    Known (Sccp.cut n 0 v) p := by
  have h := cut_ok known n 0
  have small := Nat.lt_of_lt_of_le known.bound (Nat.pow_le_pow_right (by decide) le)
  simpa [truncate_eq,Projected.Exact.slice,Nat.mod_eq_of_lt small] using h

#print axioms active
#print axioms possible
#print axioms shorter
#print axioms walk_ok
#print axioms fits_iff
#print axioms ident_known
#print axioms cut_known
end Optimizer.Sir.Execution.Scatter.Match

namespace Optimizer.Sir.Execution.Scatter.Match
open Typed Exact Projected.Scatter.Selector
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

def total (w : Nat → Nat) (n : Nat) (parts : List Nat) :=
  parts.foldl (fun t j => accumulate t (w j)) n

theorem start_le (w : Nat → Nat) (n : Nat) (parts : List Nat) : n ≤ total w n parts := by
  induction parts generalizing n with
  | nil => exact Nat.le_refl _
  | cons x xs ih => exact Nat.le_trans (Nat.le_add_right _ (w x)) (ih _)

def high (l : Typed.Layout u false) (xs : List Nat) :=
  rejectHigh (xs.map fun i => highNonzero (query l i))

theorem all_zero (env : l.Available a s) {xs : List Nat}
    (use : ∀ i ∈ xs, a i) (ok : high l xs = false) :
    ∀ i ∈ xs, Known (s.regs i) 0 := by
  intro i mem
  have pass := List.any_eq_false.mp ok (highNonzero (query l i))
    (List.mem_map.mpr ⟨i,mem,rfl⟩)
  apply Exact.available env (use _ mem)
  cases t : query l i with
  | none => simp [t,highNonzero] at pass
  | some v =>
    simp [t,highNonzero] at pass
    exact congrArg some pass

theorem zero_pack (s : Frame u.code.width) (xs : List Nat) (v : Value)
    (init : Known v.word 0) (high : ∀ i ∈ xs, Known (s.regs i) 0) :
    Known ((operands s xs).foldl Coalesce.cat v).word 0 := by
  induction xs generalizing v with
  | nil => exact init
  | cons x xs ih =>
    have one := cat_ok (a := v) (b := ⟨_,s.regs x⟩) init (high x List.mem_cons_self)
    exact ih (Coalesce.cat v ⟨_,s.regs x⟩)
      (by simpa [Projected.Exact.appendBits,Projected.Exact.raiseBits] using one)
      (fun i h => high i (List.mem_cons_of_mem _ h))

theorem padded {xs : List Nat} (z : ∀ i ∈ xs, Known (s.regs i) 0)
    (low : Known (s.regs x) p) (fits : u.code.width x ≤ n) :
    Known (Sccp.packWord n (operands s (xs ++ [x]))) p := by
  have top : Known (Coalesce.concat (operands s xs)).word 0 :=
    zero_pack s xs ⟨0,0,0⟩ ⟨rfl,rfl⟩ z
  have full := cat_ok top (b := ⟨_,s.regs x⟩) low
  have eq := low_ok full n
  have bound := Nat.lt_of_lt_of_le low.bound (Nat.pow_le_pow_right (by decide) fits)
  unfold Sccp.packWord
  have e : Coalesce.concat (operands s (xs ++ [x])) =
      Coalesce.cat (Coalesce.concat (operands s xs)) ⟨_,s.regs x⟩ := by
    simp [Coalesce.concat,operands,List.map_append,List.foldl_append]
  rw [e]
  simpa [Projected.Exact.appendBits,Projected.Exact.raiseBits,truncate_eq,Nat.mod_eq_of_lt bound] using eq

def paddedSource (limit : Nat) (l : Typed.Layout u false) (d : Nat)
    (parts : List Nat) : Option Nat :=
  match parts.reverse with
  | [] => none
  | x::rest =>
    let highParts := rest.reverse
    let size := total u.code.width (u.code.width x) highParts
    if limit < size || rejectTotal (u.code.width d) size || high l highParts then none else some x

theorem padded_step (env : l.Available a s) {xs : List Nat}
    (use : a r) (found : expr l r = some (.concat xs)) (ok : paddedSource limit l r xs = some i) :
    a i ∧ ∀ p, Known (s.regs i) p → Known (s.regs r) p := by
  obtain ⟨eq,args⟩ := active env use found
  cases rev : xs.reverse with
  | nil => simp [paddedSource,rev] at ok
  | cons x rest =>
    simp [paddedSource,rev,rejectTotal] at ok
    have parts : xs = rest.reverse ++ [x] := by simpa using List.reverse_eq_iff.mp rev
    obtain ⟨⟨⟨_,len⟩,zero⟩,rfl⟩ := ok
    rw [parts] at eq args
    refine ⟨args _ (by simp [Expr.uses]),fun p low => ?_⟩
    rw [eq]
    exact padded (all_zero env (fun i m => args i (by simp [Expr.uses,m])) zero) low
      (len.symm ▸ start_le _ _ _)

#print axioms start_le
#print axioms all_zero
#print axioms zero_pack
#print axioms padded
#print axioms padded_step
end Optimizer.Sir.Execution.Scatter.Match

namespace Optimizer.Sir.Execution.Scatter.Match
open Typed Exact Projected.Scatter.Selector
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

def widening (l : Typed.Layout u false) (r x : Nat) : Bool :=
  nonempty (u.code.width x) && preserves (u.code.width r) (u.code.width x) && !l.config.signed x

def nextSelector (limit : Nat) (l : Typed.Layout u false) (r : Nat) : Option Nat := do
  let e ← expr l r
  match e with
  | .unary .ident x => if widening l r x then some x else none
  | .concat parts => paddedSource limit l r parts
  | .slice x k =>
    if lowSlice k && whole (u.code.width r) (u.code.width x) && widening l r x then some x else none
  | _ => none

def canonical (limit : Nat) (l : Typed.Layout u false) (r : Nat) :=
  walk (nextSelector limit l) (unseen l) r

theorem selector_step (env : l.Available a s) : Step (u := u) a s (nextSelector limit l) := by
  intro r i use h
  cases hit : expr l r with
  | none => simp [nextSelector,hit] at h
  | some e =>
    obtain ⟨eval,args⟩ := active env use hit
    cases e with
    | unary op x =>
      cases op <;> simp [nextSelector,hit,widening,nonempty,preserves] at h
      obtain ⟨⟨⟨_,le⟩,sg⟩,rfl⟩ := h
      refine ⟨args _ List.mem_cons_self,fun p v => ?_⟩
      rw [eval,Expr.eval,Unary.apply,sg]
      exact ident_known v le
    | slice x k =>
      simp [nextSelector,hit,lowSlice,whole] at h
      obtain ⟨⟨⟨rfl,width⟩,_⟩,rfl⟩ := h
      refine ⟨args _ List.mem_cons_self,fun p v => ?_⟩
      rw [eval,Expr.eval]
      exact cut_known v (Nat.le_of_eq width.symm)
    | concat parts => exact padded_step env use hit (by simpa [nextSelector,hit] using h)
    | _ => simp [nextSelector,hit] at h

theorem canonical_ok (env : l.Available a s) (use : a r) :
    a (canonical limit l r) ∧
      ∀ p, Known (s.regs (canonical limit l r)) p → Known (s.regs r) p :=
  walk_ok (selector_step env) _ _ use

def alias (d n : Nat) : Unary → Bool
  | .ident | .twoState => aliasSize d n
  | .redOr => reduceSize d n
  | _ => false

def nextAlias (l : Typed.Layout u false) (r : Nat) : Option Nat := do
  let .unary op x ← expr l r | none
  if alias (u.code.width r) (u.code.width x) op then some x else none

def stripped (l : Typed.Layout u false) (r : Nat) :=
  walk (nextAlias l) (unseen l) r

theorem alias_value {op : Unary} {v : Word n} {sg : Bool} (h : alias k n op) (known : Known v p) :
    Known (op.apply k sg v) p := by
  cases op <;> simp [alias,aliasSize,reduceSize] at h
  all_goals
    obtain ⟨rfl,rfl⟩ := h
    rw [←known.word]
    have := known.bound
    have h : p = 0 ∨ p = 1 := by omega
    rcases h with rfl|rfl <;> cases sg <;> exact ⟨rfl,rfl⟩

theorem alias_step (env : l.Available a s) : Step (u := u) a s (nextAlias l) := by
  intro r i use h
  cases hit : expr l r with
  | none => simp [nextAlias,hit] at h
  | some e =>
    obtain ⟨eval,args⟩ := active env use hit
    cases e <;> simp [nextAlias,hit] at h
    obtain ⟨alias,rfl⟩ := h
    refine ⟨args _ List.mem_cons_self, fun p val => ?_⟩
    rw [eval,Expr.eval]
    exact alias_value alias val

theorem stripped_ok (env : l.Available a s) (use : a r) :
    a (stripped l r) ∧ ∀ p, Known (s.regs (stripped l r)) p → Known (s.regs r) p :=
  walk_ok (alias_step env) _ _ use

#print axioms selector_step
#print axioms canonical_ok
#print axioms alias_value
#print axioms alias_step
#print axioms stripped_ok
end Optimizer.Sir.Execution.Scatter.Match

namespace Optimizer.Sir.Execution.Scatter.Match
open Typed Exact Projected.Scatter.Selector
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

structure Key where
  selector : Nat
  literal : Nat
  deriving DecidableEq, Repr

def normalize (limit : Nat) (l : Typed.Layout u false) (sel key payload : Nat) : Option Key :=
  let n := u.code.width sel
  if rejectWidth n || rejectSize (u.code.width key) n then none else
  let base := canonical limit l sel
  let k := Projected.Exact.truncate payload n
  if rejectRoot (u.code.width base) || !(fitsWidth k (u.code.width base)) then none
  else some ⟨base,k⟩

variable {key : Key}

theorem normalize_ok (env : l.Available a s) (sx : a x) (sy : a y) (literal : query l y = some k)
    (ok : normalize limit l x y k = some key) :
    a key.selector ∧ key.literal < 2^u.code.width key.selector ∧ key.literal = k ∧
    Known (s.regs y) k ∧ ∀ p, Known (s.regs key.selector) p → Known (s.regs x) p := by
  have val := Exact.available env sy literal
  have := val.bound
  dsimp only [normalize] at ok
  split at ok
  · contradiction
  next sizes =>
    simp [rejectWidth,rejectSize] at sizes
    have eq : Projected.Exact.truncate k (u.code.width x) = k := by
      rw [truncate_eq,←sizes.2,Nat.mod_eq_of_lt this]
    simp only [eq] at ok
    split at ok
    · contradiction
    next bound =>
      simp [rejectRoot,fits_iff] at bound
      obtain rfl := Option.some.inj ok
      have canon := canonical_ok (limit := limit) env sx
      exact ⟨canon.1,bound.2,rfl,val,canon.2⟩

def truth (p k : Nat) := if p = k then 1 else 0

theorem equality_result {m d : Nat} {lhs : Word n} {rhs : Word m} (result : d = 1)
    (left : Known lhs p) (right : Known rhs k) :
    Known (Alu.trim d (Sccp.equality .logical false lhs rhs)) (truth p k) := by
  subst d
  have agree : (Alu.trim (max n m) lhs).payload = (Alu.trim (max n m) rhs).payload ↔ p = k := by
    have hl := Nat.lt_of_lt_of_le left.bound (Nat.pow_le_pow_right (by decide) (Nat.le_max_left n m))
    have hr := Nat.lt_of_lt_of_le right.bound (Nat.pow_le_pow_right (by decide) (Nat.le_max_right n m))
    rw [← BitVec.toNat_inj]
    simp [Alu.trim,left.2,right.2,Nat.mod_eq_of_lt hl,Nat.mod_eq_of_lt hr]
  have hl : (Alu.trim (max n m) lhs).mask = 0 := by simp [Alu.trim,left.1]
  have hr : (Alu.trim (max n m) rhs).mask = 0 := by simp [Alu.trim,right.1]
  rw [Sccp.equality,Alu.same]
  simp [SV.eqWord,SV.mismatches,SV.ambiguous,hl,hr,BitVec.xor_eq_zero_iff,agree,truth]
  split <;> exact ⟨rfl,rfl⟩

def equalityOp : IntegerOp := ⟨if eqTag then .Eq else .Ne,by decide⟩

def sides (limit : Nat) (l : Typed.Layout u false) (x y : Nat) : Option Key :=
  match query l x,query l y with
  | none,some v => normalize limit l x y v
  | some v,none => normalize limit l y x v
  | _,_ => none

theorem sides_ok (env : l.Available a s) (useX : a x) (useY : a y)
    (width : u.code.width r = 1) (ok : sides limit l x y = some key) :
    a key.selector ∧ key.literal < 2^u.code.width key.selector ∧
    ∀ p, Known (s.regs key.selector) p →
      Known ((Expr.binary equalityOp x y).eval l.config r s) (truth p key.literal) := by
  unfold sides at ok
  split at ok
  next v _ ky =>
    obtain ⟨sel,fit,lit,cy,lift⟩ := normalize_ok env useX useY ky ok
    refine ⟨sel,fit,fun p got => ?_⟩
    rw [lit]
    exact equality_result width (lift p got) cy
  next v kx _ =>
    obtain ⟨sel,fit,lit,cx,lift⟩ := normalize_ok env useY useX kx ok
    refine ⟨sel,fit,fun p got => ?_⟩
    rw [lit,show truth p v = truth v p by simp [truth,eq_comm]]
    exact equality_result width cx (lift p got)
  · contradiction

#print axioms normalize_ok
#print axioms equality_result
#print axioms sides_ok
end Optimizer.Sir.Execution.Scatter.Match

namespace Optimizer.Sir.Execution.Scatter.Match
open Typed Exact Projected.Scatter.Selector
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {i j r x y k p n limit : Nat} {e : Expr}

def equality? (limit : Nat) (l : Typed.Layout u false) (condition : Nat) : Option Key := do
  let r := stripped l condition
  let .binary op x y ← expr l r | none
  if op == equalityOp && resultSize (u.code.width r) then sides limit l x y else none

variable {key : Key}

theorem equality_ok (env : l.Available a s) (use : a r) (hit : equality? limit l r = some key) :
    a key.selector ∧ key.literal < 2^u.code.width key.selector ∧
    ∀ p, Known (s.regs key.selector) p → Known (s.regs r) (truth p key.literal) := by
  obtain ⟨ok,pass⟩ := stripped_ok env use
  cases e : expr l (stripped l r) with
  | none => simp [equality?,e] at hit
  | some row =>
    obtain ⟨eq,args⟩ := active env ok e
    cases row <;> simp [equality?,e,resultSize] at hit
    obtain ⟨⟨same,width⟩,res⟩ := hit
    obtain rfl := Subtype.ext same
    obtain ⟨sel,fit,correct⟩ := sides_ok env (args _ List.mem_cons_self)
      (args _ (by simp [Expr.uses])) width res
    refine ⟨sel,fit,fun p known => pass _ ?_⟩
    rw [eq]
    exact correct p known

theorem observed (env : l.Available a s) (use : a r) (hit : equality? limit l r = some key)
    (clear : (s.regs key.selector).mask = 0) :
    (s.regs r).mask = 0 ∧
      ((s.regs r).payload ≠ 0 ↔ (s.regs key.selector).payload.toNat = key.literal) := by
  have result := (equality_ok env use hit).2.2 _ ⟨clear,rfl⟩
  refine ⟨result.1,?_⟩
  rw [Ne,← BitVec.toNat_inj,result.2,truth]
  split <;> simp_all

#print axioms equality_ok
#print axioms observed
end Optimizer.Sir.Execution.Scatter.Match
