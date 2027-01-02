import SirExpressions
import SirGvn

namespace Optimizer.Sir.Execution.Exact
open Typed Projected.Exact
variable {w : Nat → Nat} {s : Frame w} {m : Sccp.Mode} {r p n k : Nat}

theorem truncate_eq (value width : Nat) : truncate value width = value % 2^width := by
  by_cases z : value = 0
  · simp [truncate,z,fits]
  · simp only [truncate,fits,beq_iff_eq,z,↓reduceIte,decide_eq_true_eq]
    split
    next h => exact (Nat.mod_eq_of_lt ((Nat.log2_lt z).mp (by omega))).symm
    · simp [trimBits,makeMask,Nat.shiftLeft_eq]

def Known (x : Word n) (payload : Nat) : Prop :=
  x.mask = 0 ∧ x.payload.toNat = payload

def constant (n p : Nat) : Word n := ⟨BitVec.ofNat n p,0⟩

theorem Known.word {x : Word n} (h : Known x p) : constant n p = x := by
  rw [←h.2,constant,BitVec.ofNat_toNat,BitVec.setWidth_eq,←h.1]

theorem Known.bound {x : Word n} (h : Known x p) : p < 2^n := by
  rw [← h.2]
  exact x.payload.isLt

def result (x : Word n) :=
  if resultClear x.payload.toNat x.mask.toNat then
    some (outputValue x.payload.toNat x.mask.toNat)
  else none

theorem result_ok {x : Word n} (h : result x = some p) : Known x p := by
  simp [result,resultClear,outputValue] at h
  exact ⟨BitVec.toNat_inj.mp (by simpa using h.1), h.2⟩

theorem cut_ok {x : Word n} (h : Known x p) (d k : Nat) :
    Known (Sccp.cut d k x) (truncate (Projected.Exact.slice p k) d) := by
  simp [Known,Sccp.cut,truncate_eq,Projected.Exact.slice,h.1,h.2]

theorem low_ok {v : Value} (h : Known v.word p) (d : Nat) :
    Known (Coalesce.low d v).word (truncate p d) := by
  simp [Coalesce.low,Known,truncate_eq,h.1,h.2]

theorem cat_ok {a b : Value} (ha : Known a.word p) (hb : Known b.word k) :
    Known (Coalesce.cat a b).word (appendBits (raiseBits p b.width) k) := by
  simp [Known,Coalesce.cat,ha.1,hb.1,BitVec.toNat_append,ha.2,hb.2,appendBits,raiseBits]

/-- The outer option distinguishes an unvisited register from a
    pending or permanently unknown result. -/
abbrev Cache := Nat → Option (Option Nat)
def read (cache : Cache) (i : Nat) := (cache i).join

def Sound (s : Frame w) (scope : Nat → Prop) (cache : Cache) :=
  ∀ i, scope i → ∀ v, read cache i = some v → Known (s.regs i) v

variable {cache : Cache}

def gather (w : Nat → Nat) (cache : Cache) : List Nat → Nat → Option Nat
  | [], acc => some acc
  | x::xs, acc => do
    let v ← read cache x
    gather w cache xs (appendBits (raiseBits acc (w x)) v)

theorem gather_ok (xs : List Nat) (h : Sound s (· ∈ xs) cache) (a : Value) (b : Nat)
    (start : Known a.word b) (done : gather w cache xs b = some p) :
    Known ((operands s xs).foldl Coalesce.cat a).word p := by
  induction xs generalizing a b with
  | nil =>
    simp [gather] at done
    exact done ▸ start
  | cons x xs ih =>
    cases q : read cache x with
    | none => simp [gather,q] at done
    | some n =>
      exact ih (fun i mem => h i (List.mem_cons_of_mem _ mem))
        (Coalesce.cat a ⟨_,s.regs x⟩) _ (cat_ok start (h x List.mem_cons_self n q))
        (by simpa [gather,q] using done)

#print axioms truncate_eq
#print axioms Known.word
#print axioms Known.bound
#print axioms result_ok
#print axioms cut_ok
#print axioms low_ok
#print axioms cat_ok
#print axioms gather_ok
end Optimizer.Sir.Execution.Exact

namespace Optimizer.Sir.Execution.Exact
open Typed Projected.Exact
variable {w : Nat → Nat} {s : Frame w} {m : Sccp.Mode} {r p n k : Nat}

variable {cache : Cache}

/-- The unary and binary cases call the same ALU as execution. Only
    explicitly supported operators may reach it. Cached operands are
    rebuilt at their source widths with zero masks. -/
def compute (w : Nat → Nat) (m : Sccp.Mode) (cache : Cache) (d : Nat) (e : Expr) : Option Nat :=
  let width := w d
  if empty width then none else
  match e with
  | .imm raw mask =>
    if literalClear raw mask then some (truncate (literalValue raw mask) width) else none
  | .unary op x => do
    if op == .ident || op == .twoState then
      let a ← read cache x
      result (op.apply width (m.signed x) (constant (w x) a))
    else none
  | .binary op x y => do
    if allows op.val then
      let a ← read cache x
      let b ← read cache y
      let rule := Sccp.binaryRule w {m with four := four} d x y op.val op.property
      result (rule.apply (constant (w x) a) (constant (w y) b))
    else none
  | .slice x offset => do
    let a ← read cache x
    some (truncate (Projected.Exact.slice a offset) width)
  | .concat args => do
    let v ← gather w cache args 0
    some (truncate v width)
  | .mux .. => none

theorem compute_ok (two : m.four = false) (e : Expr) (sound : Sound s (· ∈ e.uses) cache)
    (ok : compute w m cache r e = some p) :
    Known (e.eval m r s) p := by
  have mode : {m with four := four} = m := by cases m; simp_all [four]
  unfold compute at ok
  dsimp only at ok
  split at ok
  · contradiction
  cases e with
  | imm x mask =>
    simp [literalClear,literalValue] at ok
    rw [←ok.2]
    simp [Expr.eval,Expr.word,Sccp.effective,two,Known,truncate_eq]
  | unary op x =>
    cases hx : read cache x with
    | none => simp [hx] at ok
    | some a =>
      have eq := (sound x List.mem_cons_self a hx).word
      simp [hx,eq] at ok
      exact result_ok ok.2
  | binary op x y =>
    cases hx : read cache x with
    | none => simp [hx] at ok
    | some a =>
      cases hy : read cache y with
      | none => simp [hx,hy] at ok
      | some b =>
        have eq := (sound x List.mem_cons_self a hx).word
        have ey := (sound y (by simp [Expr.uses]) b hy).word
        simp [hx,hy,eq,ey] at ok
        rw [mode] at ok
        exact result_ok ok.2
  | slice x off =>
    cases hx : read cache x with
    | none => simp [hx] at ok
    | some a =>
      simp [hx] at ok
      rw [←ok]
      exact cut_ok (sound x List.mem_cons_self a hx) _ _
  | concat xs =>
    cases h : gather w cache xs 0 with
    | none => simp [h] at ok
    | some n =>
      simp [h] at ok
      rw [←ok]
      exact low_ok (gather_ok xs sound ⟨0,0,0⟩ 0 ⟨rfl,rfl⟩ h) _
  | mux => contradiction

#print axioms compute_ok
end Optimizer.Sir.Execution.Exact

namespace Optimizer.Sir.Execution.Exact
open Typed Projected.Exact
variable {w : Nat → Nat} {s : Frame w} {m : Sccp.Mode} {r p n k : Nat}

/-- Each node is a register definition, with its typed operand list.
    A missing definition is an opaque input or block parameter. -/
abbrev Graph := List (Nat × Expr)

def definition (g : Graph) (i : Nat) : Option Expr :=
  (g.find? fun node => node.1 == i).map Prod.snd

variable {g : Graph} {e : Expr} {c : Cache}

theorem def_mem (found : definition g r = some e) : (r,e) ∈ g := by
  obtain ⟨⟨i,f⟩,hit,rfl⟩ := Option.map_eq_some_iff.mp found
  have same : i = r := by simpa using List.find?_some hit
  exact same ▸ List.mem_of_find?_eq_some hit

def insert (c : Cache) (r : Nat) (v : Option Nat) : Cache :=
  fun i => if i = r then some v else c i

def remaining (c : Cache) : Graph → Nat
  | [] => 0
  | (r,e)::xs =>
    (if (c r).isSome then 0 else e.uses.length + 1) + remaining c xs

theorem insert_le (c : Cache) (g : Graph) (i : Nat) (v : Option Nat) :
    remaining (insert c i v) g ≤ remaining c g := by
  induction g with
  | nil => exact Nat.le_refl _
  | cons node xs ih =>
    rcases node with ⟨r,e⟩
    rw [remaining,remaining]
    apply Nat.add_le_add _ ih
    by_cases h : r = i
    · simp [insert,h]
    · simp [insert,h]

theorem spend (present : (r,e) ∈ g) (unseen : c r = none) :
    remaining (insert c r none) g + (e.uses.length+1) ≤ remaining c g := by
  induction g with
  | nil => contradiction
  | cons node xs ih =>
    rcases node with ⟨i,x⟩
    rw [remaining,remaining]
    cases List.mem_cons.mp present with
    | inl eq =>
      injection eq with er ee
      subst i x
      simp only [insert,↓reduceIte,Option.isSome_some,unseen,Option.isSome_none,
        Bool.false_eq_true,Nat.zero_add]
      have := insert_le c xs r none
      omega
    | inr tail =>
      rw [Nat.add_assoc]
      apply Nat.add_le_add _ (ih tail)
      by_cases h : i = r
      · simp [insert,h]
      · simp [insert,h]

abbrev Job := Nat × Bool
abbrev Stack := List Job

def visit (w : Nat → Nat) (m : Sccp.Mode) (g : Graph) (c : Cache)
    (j : Job) (rest : Stack) : Option (Cache × Stack) :=
  if j.2 then do
    let expr ← definition g j.1
    some (insert c j.1 (compute w m c j.1 expr), rest)
  else if (c j.1).isSome then some (c,rest)
  else
    let mark := insert c j.1 none
    match definition g j.1 with
    | none => some (mark,rest)
    | some expr =>
      let next := expr.uses.reverse.map fun x => (x,readyChild)
      some (mark, next ++ (j.1,readyParent)::rest)

theorem progress {j : Job} {rest : Stack} {out : Cache × Stack}
    (step : visit w m g c j rest = some out) :
    remaining out.1 g + out.2.length < remaining c g + (j::rest).length := by
  rcases j with ⟨r,ready⟩
  cases ready
  · cases h : c r with
    | some v =>
      simp [visit,h] at step
      subst out
      simp
    | none =>
      cases found : definition g r with
      | none =>
        simp [visit,h,found] at step
        subst out
        have := insert_le c g r none
        simp only [List.length_cons]
        omega
      | some x =>
        simp [visit,h,found] at step
        subst out
        have := spend (def_mem found) h
        simp only [List.length_append,List.length_map,List.length_reverse,List.length_cons]
        omega
  · cases found : definition g r with
    | none => simp [visit,found] at step
    | some x =>
      simp [visit,found] at step
      subst out
      have := insert_le c g r (compute w m c r x)
      simp only [List.length_cons]
      omega

/-- Popping a job and reserving the jobs for every new definition
    strictly decreases a finite natural measure, even on cycles. -/
def drain (w : Nat → Nat) (m : Sccp.Mode) (g : Graph) (c : Cache) (jobs : Stack) : Option Cache :=
  match jobs with
  | [] => some c
  | j::rest =>
    match _step : visit w m g c j rest with
    | none => none
    | some out => drain w m g out.1 out.2
termination_by remaining c g + jobs.length
decreasing_by exact progress _step

#print axioms def_mem
#print axioms insert_le
#print axioms spend
#print axioms progress
end Optimizer.Sir.Execution.Exact

namespace Optimizer.Sir.Execution.Exact
open Typed Projected.Exact
variable {w : Nat → Nat} {s : Frame w} {m : Sccp.Mode} {r p n k : Nat}

variable {g : Graph} {c : Cache} {scope : Nat → Prop}

/-- Only the definitions in scope have to agree with this frame.
    The scope may be restricted to the ancestors of the queried key. -/
def Realized (m : Sccp.Mode) (s : Frame w) (scope : Nat → Prop) (g : Graph) :=
  ∀ i e, scope i → definition g i = some e →
    s.regs i = e.eval m i s ∧ ∀ a ∈ e.uses, scope a

theorem write_ok (old : Sound s scope c) (r : Nat) (v : Option Nat)
    (new : scope r → ∀ p, v = some p → Known (s.regs r) p) :
    Sound s scope (insert c r v) := by
  intro i use p hit
  by_cases same : i = r
  · subst i
    exact new use _ (by simpa [read,insert] using hit)
  · exact old i use p (by simpa [read,insert,same] using hit)

theorem visit_ok (two : m.four = false) (env : Realized m s scope g)
    (old : Sound s scope c) {j : Job} {rest : Stack} {out : Cache × Stack}
    (step : visit w m g c j rest = some out) :
    Sound s scope out.1 := by
  rcases j with ⟨r,ready⟩
  cases ready
  · have mark : Sound s scope (insert c r none) := write_ok old _ _ (by simp)
    cases h : c r with
    | some v =>
      simp [visit,h] at step
      subst out
      exact old
    | none =>
      cases found : definition g r <;> simp [visit,h,found] at step <;> subst out <;> exact mark
  · cases found : definition g r with
    | none => simp [visit,found] at step
    | some e =>
      simp [visit,found] at step
      subst out
      apply write_ok old
      intro active p got
      obtain ⟨eq,operands⟩ := env r e active found
      rw [eq]
      exact compute_ok two e (fun a ha => old a (operands a ha)) got

theorem drain_ok (two : m.four = false) (env : Realized m s scope g)
    (c : Cache) (jobs : Stack) (old : Sound s scope c)
    {out : Cache} (ok : drain w m g c jobs = some out) : Sound s scope out := by
  rw [drain.eq_def] at ok
  split at ok
  · exact Option.some.inj ok ▸ old
  · split at ok
    · contradiction
    next state action =>
      exact drain_ok two env state.1 state.2 (visit_ok two env old action) ok
termination_by remaining c g + jobs.length
decreasing_by subst jobs; apply progress; assumption

def evaluate (w : Nat → Nat) (m : Sccp.Mode) (g : Graph) (c : Cache) (r : Nat) : Option Nat :=
  match c r with
  | some result => result
  | none => do
    let done ← drain w m g c [(r,readyRoot)]
    read done r

theorem evaluate_ok (two : m.four = false) (env : Realized m s scope g)
    (old : Sound s scope c) (active : scope r)
    (got : evaluate w m g c r = some p) : Known (s.regs r) p := by
  cases hit : c r with
  | some v =>
    exact old r active _ (by simpa [evaluate,read,hit] using got)
  | none =>
    cases done : drain w m g c [(r,readyRoot)] with
    | none => simp [evaluate,hit,done] at got
    | some out =>
      exact drain_ok two env c _ old done r active _ (by simpa [evaluate,hit,done] using got)

def exact? (w : Nat → Nat) (m : Sccp.Mode) (g : Graph) (r : Nat) :=
  evaluate w m g (fun _ => none) r

theorem all_inputs (two : m.four = false) (env : Realized m s scope g) (active : scope r)
    (got : exact? w m g r = some p) : (s.regs r).mask = 0 ∧ (s.regs r).payload.toNat = p :=
  evaluate_ok two env (c := fun _ => none) (by simp [Sound,read]) active got

#print axioms write_ok
#print axioms visit_ok
#print axioms drain_ok
#print axioms evaluate_ok
#print axioms all_inputs
end Optimizer.Sir.Execution.Exact

namespace Optimizer.Sir.Execution.Exact
open Typed Projected.Exact
variable {w : Nat → Nat} {s : Frame w} {m : Sccp.Mode} {r p n k : Nat}

def node : Line w → Option (Nat × Expr)
  | .expr d e _ => some (d,e)
  | .other _ => none

variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {state : Frame u.code.width}

def graph (l : Typed.Layout u false) := l.all.filterMap node

theorem line_of_def {d : Nat} {e : Expr} (h : definition (graph l) d = some e) :
    ∃ fit, Line.expr d e fit ∈ l.all := by
  obtain ⟨line,mem,eq⟩ := List.mem_filterMap.mp (def_mem h)
  cases line with
  | other => contradiction
  | expr r f fit =>
    simp [node] at eq
    obtain ⟨rfl,rfl⟩ := eq
    exact ⟨fit,mem⟩

theorem realized (env : l.Available a state) :
    Realized l.config state a (graph l) := by
  intro d e active hit
  obtain ⟨fit,mem⟩ := line_of_def hit
  exact (env d active e fit mem).symm

def query (l : Typed.Layout u false) (r : Nat) := exact? u.code.width l.config (graph l) r

/-- Available is the existing invariant for entry, instruction steps
    and successor binding. No global assignment to skipped blocks is
    needed, and each invocation can have different input registers. -/
theorem available (env : l.Available a state) (use : a r) (value : query l r = some p) :
    Known (state.regs r) p :=
  all_inputs rfl (realized env) use value

theorem query_fits (env : l.Available a state) (use : a r) (value : query l r = some p) :
    p < 2 ^ u.code.width r :=
  (available env use value).bound

theorem state_independent {a' : SSA.Set} {other : Frame u.code.width}
    (env : l.Available a state) (use : a r)
    (env' : l.Available a' other) (use' : a' r)
    (value : query l r = some p) : state.regs r = other.regs r :=
  (available env use value).word.symm.trans (available env' use' value).word

#print axioms line_of_def
#print axioms realized
#print axioms available
#print axioms query_fits
#print axioms state_independent
end Optimizer.Sir.Execution.Exact
