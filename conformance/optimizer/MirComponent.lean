import MirAlgebra
import MirAugment
import MirNativePass

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def eligible (p : Program E) (d : Reg) :=
  let xs := members p d
  componentTree (xs.any (fun v => !v.2.isMask)) (xs.filter (fun v => v.2.isMask)).length

def maskRoot (p : Program E) (d : Reg) :=
  ((Normalize.lookup d p.flatten).bind decode).any Node.isMask

/-- Binary roots that need an additional mask are first split into
    a raw result and an identity mask. -/
def active (p : Program E) (d : Reg) :=
  eligible p d && !componentSplit (maskRoot p d) (combine (members p d))

def planned (p : Program E) (x : Reg) :=
  (root p x).bind (fun d => if active p d then some (combine (members p d)) else none)

def demand (p : Program E) (x : Reg) :=
  if (parent p x).isSome then (planned p x).getD full else full

theorem same (h : parent p x = some d) : planned p x = planned p d := by
  rw [planned,planned,follows h]

theorem target (h : parent p d = none) (eq : planned p d = some m) :
    m = combine (members p d) ∧ (maskRoot p d ∨ m = full) := by
  rw [planned,terminal h,Option.bind_some] at eq
  split at eq
  next on =>
    cases eq
    exact ⟨rfl,by
      have h := (Bool.and_eq_true_iff.mp on).2
      cases v : maskRoot p d <;> simp [v,component_split,full] at h ⊢
      exact h⟩
  next => contradiction

theorem no_user (mem : i ∈ p.flatten) (read : x ∈ reads i.op) (skip : node i = none) :
    demand p x = full := by
  unfold demand
  cases h : parent p x with
  | none => rfl
  | some d =>
    obtain ⟨n,rfl⟩ := consumed h mem read
    rw [node_op] at skip; contradiction

theorem edge {n : Node} (mem : n.op d ∈ p.flatten) (arg : x ∈ n.expr.inputs) :
    demand p x = full ∨ demand p x = (planned p d).getD full := by
  cases h : parent p x with
  | none => left; rw [demand,h]; rfl
  | some z =>
    obtain ⟨k,eq⟩ := consumed h mem (by rw [Node.reads_op]; exact arg)
    have de := congrArg node eq
    rw [node_op,node_op] at de
    cases (Prod.mk.inj (Option.some.inj de)).1
    right
    rw [demand,h,same h]
    rfl

theorem covers_node {n : Node} (mem : n.op d ∈ p.flatten) (eq : planned p d = some m) :
    m &&& n.bits = m := by
  obtain ⟨z,owned,on⟩ := Option.bind_eq_some_iff.mp eq
  obtain ⟨_,rfl⟩ := (Option.ite_none_right_eq_some.mp on).imp_right Option.some.inj
  exact below (member.mpr ⟨mem,owned⟩)

theorem root_mask {n : Node} {g : Graph} (ok : SSA g (source p)) (mem : n.op d ∈ p.flatten)
    (root : parent p d = none) (hit : planned p d = some m) (ne : m ≠ full) : n.isMask := by
  have h := ((target root hit).2.resolve_right ne)
  unfold maskRoot at h
  cases lookup : Normalize.lookup d p.flatten with
  | none => rw [lookup] at h; contradiction
  | some e =>
    have eo := origin ok mem (Normalize.found lookup) (calc_dst ..)
    have ex : e = n.expr := (Inst.calc.inj eo).2
    rw [lookup,ex,Option.bind_some] at h
    have eq : decode n.expr = some n := by
      cases n with
      | both small => cases small <;> rfl
      | mask _ a => cases a <;> rfl
    rw [eq] at h
    exact h

#print axioms same
#print axioms target
#print axioms no_user
#print axioms edge
#print axioms covers_node
#print axioms root_mask
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def cut (x : Reg) (m : Word) :=
  if componentMove m then Expr.immediate .x86 x .mov
  else if componentShort m then .immediate .x86 x (.andImm32 (m.setWidth 32))
  else .immediate .x86 x (.andImm m)

def emit (root : Bool) (m : Word) : Node → Expr
  | .both _ x y => .binary (if componentShort m then .narrow .and else .wide .and) x y
  | .mask x _ => if root then cut x m else .immediate .x86 x .mov

def edited (p : Program E) (d : Reg) (n : Node) :=
  match planned p d with
  | none => n.expr
  | some m => emit (parent p d).isNone m n

theorem short (x : Reg) (m : Word) (r : File) :
    (cut x m).value r = r x &&& m := by
  unfold cut
  split
  · rename_i eq; change m = full at eq; subst m; exact BitVec.and_allOnes.symm
  split
  · rename_i le
    have e : (m.setWidth 32).setWidth 64 = m := by
      rw [Algebra.trunc]
      exact low_bits (m := low) (by decide +kernel) le
    change r x &&& (m.setWidth 32).setWidth 64 = _
    rw [e]
  · rfl

theorem emit_args (atRoot : Bool) (m : Word) (n : Node) :
    (emit atRoot m n).inputs = n.expr.inputs := by
  cases n with
  | both b => cases b <;> rfl
  | mask x k =>
    rw [emit]
    unfold cut
    cases k <;> repeat' split
    all_goals rfl

theorem edited_args (p : Program E) (d : Reg) (n : Node) :
    (edited p d n).inputs = n.expr.inputs := by
  rw [edited]; split
  · rfl
  · exact emit_args ..

theorem emit_raw (atRoot : Bool) (m : Word) (n : Node) (q : File) :
    (emit atRoot m n).value q &&& m = n.raw q &&& m := by
  cases n with
  | both b x y =>
    rw [emit]; split
    next le =>
      have eq : m &&& low = m := low_bits (m := low) (by decide +kernel) le
      change (Node.both true x y).expr.value q &&& m = q x &&& q y &&& m
      rw [Node.form,Node.raw,Node.bits,BitVec.and_assoc,BitVec.and_comm low,eq]
    next => rfl
  | mask x k =>
    rw [emit]; split
    · rw [short,BitVec.and_assoc,BitVec.and_self]; rfl
    · rfl

theorem emit_end (n : Node) (q : File) (h : n.isMask ∨ m = full) :
    (emit true m n).value q = n.raw q &&& m := by
  rcases h with mask | rfl
  · cases n with
    | both => contradiction
    | mask => exact short ..
  · rw [← emit_raw true,BitVec.and_allOnes]

#print axioms short
#print axioms emit_args
#print axioms edited_args
#print axioms emit_raw
#print axioms emit_end
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def Agree (p : Program E) (r q : File) :=
  ∀ d, r d &&& demand p d = q d &&& demand p d

variable {n : Node} {g : Graph}

theorem ordinary (same : Agree p r q) (mem : i ∈ p.flatten) (miss : node i = none) :
    (reads i.op).map r = (reads i.op).map q := by
  apply List.map_congr_left
  intro x m
  have eq := same x
  rw [no_user mem m miss,BitVec.and_allOnes,BitVec.and_allOnes] at eq
  exact eq

theorem arg (same : Agree p r q) (mem : n.op d ∈ p.flatten)
    (m : x ∈ n.expr.inputs) :
    let h := (planned p d).getD full
    r x &&& h = q x &&& h := by
  have eq := same x
  rcases edge mem m with a|a
  · rw [a,BitVec.and_allOnes,BitVec.and_allOnes] at eq
    rw [eq]
  · rw [a] at eq; exact eq

theorem shared (same : Agree p r q) (mem : n.op d ∈ p.flatten) :
    let h := (planned p d).getD full
    n.raw r &&& h = n.raw q &&& h := by
  have ok := fun x m => arg (x := x) same mem m
  cases n with
  | mask x k =>
    cases k <;> exact ok x List.mem_cons_self
  | both b x y =>
    have vx := ok x (by cases b <;> exact List.mem_cons_self)
    have vy := ok y (by cases b <;> exact List.mem_cons_of_mem _ List.mem_cons_self)
    have dup (a b c : Word) : a &&& b &&& c = (a &&& c) &&& (b &&& c) := by
      ext; simp; grind
    dsimp only at *
    rw [Node.raw,Node.raw,dup,vx,vy,←dup]

theorem observables (ok : SSA g (source p)) (same : Agree p r q)
    (mem : n.op d ∈ p.flatten) (out : File) (deps : Ready p s) (act : Actual p s out)
    (live : s d) (eq : out d = n.expr.value r) :
    n.expr.value r &&& demand p d = (edited p d n).value q &&& demand p d := by
  have raw := shared same mem
  dsimp only at raw
  cases h : planned p d with
  | none =>
    rw [h,Option.getD_none,BitVec.and_allOnes,BitVec.and_allOnes] at raw
    rw [edited,h,n.form,n.form,raw]
  | some k =>
    rw [h,Option.getD_some] at raw
    have bit : n.expr.value r &&& k = n.raw q &&& k := by
      rw [n.form,BitVec.and_assoc,BitVec.and_comm n.bits,covers_node mem h,raw]
    rw [edited,h,demand]
    cases root : parent p d with
    | some x =>
      rw [h]; exact bit.trans (emit_raw _ _ _ _).symm
    | none =>
      have final : n.isMask ∨ k = full := by
        by_cases a : k = full
        · exact .inr a
        · exact .inl (root_mask ok mem root h a)
      have val := masked deps act live
      rw [eq,← (target root h).1] at val
      change n.expr.value r &&& full = (emit true k n).value q &&& full
      rw [BitVec.and_allOnes,BitVec.and_allOnes,emit_end _ _ final,← bit,val]

#print axioms ordinary
#print axioms arg
#print axioms shared
#print axioms observables
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def adjust (p : Program E) (i : Inst E) :=
  match node i with
  | none => i
  | some (d,n) => .calc d (edited p d n)

theorem dst (p : Program E) (i : Inst E) :
    destination (adjust p i).op = destination i.op := by
  rw [adjust]; split
  · rfl
  next h => rw [found h,Node.op,calc_dst,calc_dst]

theorem uses (p : Program E) (i : Inst E) :
    Uses.ordinary (adjust p i).op = Uses.ordinary i.op := by
  rw [adjust]; split
  · rfl
  next h => rw [found h,Node.op,calc_args,calc_args,edited_args]

theorem set (same : Agree p r q) {v w : Word} {d : Option Reg}
    (h : ∀ x, d = some x → v &&& demand p x = w &&& demand p x) :
    Agree p (MirDce.write r d v) (MirDce.write q d w) := by
  intro x
  by_cases y : d = some x
  · simpa [MirDce.write,y] using h x y
  · simpa [MirDce.write,Ne.symm y] using same x

theorem unchanged (same : Agree p r q) {a b : File} (snap : Agree p a b)
    (mem : i ∈ p.flatten) (miss : node i = none) (e : E) :
    let l := MirDce.step a i.op (e,r)
    let t := MirDce.step b i.op (e,q)
    l.1 = t.1 ∧ Agree p l.2 t.2 := by
  have vals := ordinary same mem miss
  have args := ordinary snap mem miss
  generalize i.op = j at vals args ⊢
  cases j with
  | defn _ prior =>
    cases prior
    · simp only [reads] at vals
      simp only [MirDce.step,exec,Bool.false_eq_true,↓reduceIte,vals]
      exact ⟨trivial,set same (fun _ _ => rfl)⟩
    · simp only [reads] at args
      simp only [MirDce.step,exec,↓reduceIte,args]
      exact ⟨trivial,set same (fun _ _ => rfl)⟩
  | effect =>
    simp only [reads] at vals
    simp only [MirDce.step,exec,vals]
    exact ⟨trivial,set same (fun _ _ => rfl)⟩

theorem step {g : Graph} (ok : SSA g (source p)) (mem : i ∈ p.flatten)
    (same : Agree p r q) {a b : File} (snap : Agree p a b) (e : E)
    (deps : Ready p (add s i.op)) (act : Actual p (add s i.op) (MirDce.step a i.op (e,r)).2) :
    let l := MirDce.step a i.op (e,r)
    let t := MirDce.step b (adjust p i).op (e,q)
    l.1 = t.1 ∧ Agree p l.2 t.2 := by
  rw [adjust]
  split
  next miss => exact unchanged same snap mem miss e
  next d n hit =>
    subst_vars
    rw [found hit] at mem deps act ⊢
    have live : add s (n.op (E := E) d).op d := .inr (calc_dst ..)
    have value := observables ok same mem _ deps act live (by
      change (MirDce.step a (code d n.expr) (e,r)).2 d = _
      rw [evaluates]; exact if_pos rfl)
    change let l := MirDce.step a (code d n.expr) (e,r)
           let t := MirDce.step b (code d (edited p d n)) (e,q)
           l.1 = t.1 ∧ Agree p l.2 t.2
    rw [evaluates,evaluates]
    exact ⟨rfl,set same (fun x h => by cases h; exact value)⟩

#print axioms dst
#print axioms uses
#print axioms set
#print axioms unchanged
#print axioms step
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

def run (p : Program E) := p.map (List.map (adjust p))

theorem row (p : Program E) (i : Nat) :
    block (source (run p)) i = (body p i).map (Inst.op ∘ adjust p) := by
  simp only [block_eq,body,run,List.getElem?_map]
  cases p[i]? <;> simp

theorem writes_eq (p : Program E) : SameWrites (source p) (source (run p)) := by
  constructor
  · simp [run]
  · intro b
    rw [row,block_eq]
    simp [writes,List.filterMap_map,Function.comp_def,dst]

theorem local_ssa (p : Program E) {xs : List (Inst E)} (ok : Defined s (xs.map Inst.op)) :
    Defined s (xs.map (Inst.op ∘ adjust p)) := by
  induction xs generalizing s with
  | nil => trivial
  | cons i xs ih =>
    have eq : add s (adjust p i).op = add s i.op := by funext; simp only [add,dst]
    exact ⟨by rw [Function.comp_apply,uses]; exact ok.1, eq.symm ▸ ih ok.2⟩

theorem ssa {g : Graph} (h : SSA g (source p)) : SSA g (source (run p)) := by
  apply (writes_eq p).ssa h
  intro b
  rw [row]
  exact local_ssa _ (by rw [← block_eq]; exact h.uses b)

#print axioms row
#print axioms writes_eq
#print axioms local_ssa
#print axioms ssa
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Arithmetic.Component
open MirDce Projected Flow Uses Aliases
variable {E : Type} {p : Program E} {s : Scope} {i : Inst E} {r q : File}
  {x y d a : Reg} {m : Word}

variable {g : Graph} {c : Control E} {xs : List (Inst E)} {e : E}

theorem execute (h : SSA g (source p)) (deps : Ready p s) (act : Actual p s r)
    (nd : (writes (xs.map Inst.op)).Nodup) (fresh : ∀ d ∈ writes (xs.map Inst.op), ¬s d)
    (mem : xs ⊆ p.flatten) (ok : Defined s (xs.map Inst.op)) (same : Agree p r q)
    {a b : File} (snap : Agree p a b) (z : E) :
    let l := exec a (xs.map Inst.op) (z,r)
    let t := exec b (xs.map (Inst.op ∘ adjust p)) (z,q)
    l.1 = t.1 ∧ Agree p l.2 t.2 := by
  induction xs generalizing s z r q with
  | nil => exact ⟨rfl,same⟩
  | cons i tail ih =>
    obtain ⟨new,unique,later⟩ := fresh_cons nd fresh
    have deps' := deps.extend h (mem List.mem_cons_self) ok.1
    have act' := act.extend deps h (mem List.mem_cons_self) ok.1 new z a
    obtain ⟨world,after⟩ := step h (mem List.mem_cons_self) same snap z deps' act'
    simp only [List.map_cons,Function.comp_apply,exec_cons]
    rw [← Prod.eta (MirDce.step a i.op (z,r)),
      ← Prod.eta (MirDce.step b (adjust p i).op (z,q)),← world]
    exact ih deps' act' unique later (fun _ m => mem (List.mem_cons_of_mem _ m)) ok.2 after _

abbrev top : Facts := fun _ _ => True

theorem prefixes (h : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (init : Good top g p c (e,r)) (same : Agree p r q) (n : Nat) :
    trace c.pc (source (run p)) n (e,q) = trace c.pc (source p) n (e,r) := by
  induction n generalizing e r q with
  | zero => rfl
  | succ n ih =>
    have inv : Invariant g p top := ⟨fun _ _ _ => trivial,fun _ _ _ _ _ _ _ _ => trivial⟩
    have noop : Correct top id := ⟨fun _ => List.Subset.refl _,fun _ _ _ => rfl⟩
    have next := (simulate h ctrl inv (noop.rewrites _) init).2
    have eq : let l := exec r (block (source p) (c.pc e)) (e,r)
              let t := exec q (block (source (run p)) (c.pc e)) (e,q)
              l.1 = t.1 ∧ Agree p l.2 t.2 := by
      by_cases lt : c.pc e < (source p).length
      · rw [row,block_eq]
        apply execute h (ready h _) (init lt).2.2 _ _ global _ same same
        · rw [← block_eq]; exact h.distinct _
        · rw [← block_eq]; exact fun _ m => h.fresh m
        · rw [← block_eq]; exact h.uses _
      · rw [block,block,List.getElem?_eq_none (Nat.le_of_not_gt lt),
          List.getElem?_eq_none (show (source (run p)).length ≤ c.pc e by rw [(writes_eq p).size]; omega)]
        exact ⟨rfl,same⟩
    rw [trace,trace]
    unfold block at eq next
    rw [← Prod.eta (exec q _ (e,q)),← eq.1]
    exact congrArg (List.cons _) (ih next eq.2)

theorem all_inputs (h : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (entry : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (run p)) n (e,r) = trace c.pc (source p) n (e,r) := by
  apply prefixes h ctrl _ (fun _ => rfl)
  intro _
  simp only [Control.legal,entry.2,entry.1]
  exact ⟨trivial,fun _ _ => trivial,
    fun d m _ defn => False.elim (h.inputs _ (defined_in defn) (m _ .first))⟩

#print axioms execute
#print axioms prefixes
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Component

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Scan
variable {A S : Type} {xs : List A} {step : S → A → S × A} {state : S}
  {P : A → Prop} {Inv : S → Prop} {R : A → A → Prop}

def walk (step : S → A → S × A) : S → List A → S × List A
  | state, [] => (state,[])
  | state, i::tail =>
    let (next,j) := step state i
    let (last,ys) := walk step next tail
    (last,j::ys)

theorem length (step : S → A → S × A) (state : S) (xs : List A) :
    (walk step state xs).2.length = xs.length := by
  induction xs generalizing state with
  | nil => rfl
  | cons _ _ ih => simp [walk,ih]

theorem invariant (init : Inv state) (all : ∀ x ∈ xs, P x)
    (one : ∀ s i, Inv s → P i → Inv (step s i).1 ∧ R i (step s i).2) :
    let out := walk step state xs
    Inv out.1 ∧ ∀ v ∈ xs.zip out.2, R v.1 v.2 := by
  induction xs generalizing state with
  | nil => exact ⟨init,by simp⟩
  | cons i tail ih =>
    obtain ⟨next,pair⟩ := one _ _ init (all _ List.mem_cons_self)
    obtain ⟨post,rest⟩ := ih next (fun x m => all _ (List.mem_cons_of_mem _ m))
    refine ⟨post,?_⟩
    intro v m
    rcases List.mem_cons.mp m with rfl | m
    · exact pair
    · exact rest _ m

variable {ys : Input E} {t : Flow.Facts}

def block (step : S → Inst E → S × Inst E) (s : S) (b : Block E) :=
  let out := walk step s b.body
  (out.1,{b with body := out.2})

theorem rows {b : Block E} {P' : Inst E → Prop} {act : S → Inst E → S × Inst E}
    (h : Inv state) (all : ∀ i ∈ b.body, P' i)
    (one : ∀ s i, Inv s → P' i → Inv (act s i).1 ∧
      Typed.Local p t i.lower (act s i).2.lower) :
    Inv (block act state b).1 ∧
      Typed.Rows p t b.lower (block act state b).2.lower := by
  obtain ⟨post,mem⟩ := invariant (step := act)
    (R := fun i j => Typed.Local p t i.lower j.lower) h all one
  refine ⟨post,?_⟩
  let out := (walk act state b.body).2
  have size : out.length = b.body.length := length ..
  have eq := Typed.rows b.id b.phis b.exit (b.body.zip out)
    (Inst.lower ∘ Prod.fst) (Inst.lower ∘ Prod.snd) mem
  rw [← List.map_map,← List.map_map,List.map_fst_zip (Nat.le_of_eq size.symm),List.map_snd_zip (Nat.le_of_eq size)] at eq
  exact eq

def run (step : S → Inst E → S × Inst E) (s : S) (xs : Input E) :=
  (walk (block step) s xs).2

theorem rewrite {act : S → Inst E → S × Inst E} (h : Inv state)
    (one : ∀ s i, Inv s → (∃ b ∈ ys, i ∈ b.body) → Inv (act s i).1 ∧
      Typed.Local (lower ys) t i.lower (act s i).2.lower) :
    Typed.Rewrite (lower ys) (lower (run act state ys)) t := by
  have post := invariant (step := block act) h (xs := ys) (P := fun b => b ∈ ys)
    (R := fun a b => Typed.Rows (lower ys) t a.lower b.lower)
    (fun _ m => m) (fun s b e m => rows e (fun _ mi => ⟨b,m,mi⟩) one)
  let out := run act state ys
  have size : out.length = ys.length := length ..
  have eq := Typed.mapped (facts := t) (ys.zip out)
    (Block.lower ∘ Prod.fst) (Block.lower ∘ Prod.snd)
  rw [← List.map_map,← List.map_map,List.map_fst_zip (Nat.le_of_eq size.symm),List.map_snd_zip (Nat.le_of_eq size)] at eq
  exact eq post.2

end Scan

#print axioms Scan.length
#print axioms Scan.invariant
#print axioms Scan.rows
#print axioms Scan.rewrite
end Optimizer.Mir.Native

namespace Optimizer.Mir.Native
open MirDce Projected Named
open Arithmetic.Constants (Table facts stores)
variable {E : Type} {p : Typed.Input E} {u : Table} {x : Reg} {f : File} {v : Word} {off : Int}

namespace Bypass
open Arithmetic.Algebra (old original)
variable {n : Nat} {write : E → Word → BitVec n → E} {a : Address}

def src (p : Typed.Input E) (x : Reg) (n : Nat) :=
  algStore x (old (Typed.lower p) x) n

def store (x : Reg) (write : E → Word → BitVec n → E) (a : Address) :=
  (Access.store x false n write).lower a

theorem inputs (x : Reg) (write : E → Word → BitVec n → E) (a : Address) :
    Uses.ordinary (Typed.raise (store x write a)).op = a.args ++ [x] :=
  Access.ordinary ..

theorem same (x y : Reg) (eq : (f x).setWidth n = (f y).setWidth n) (z : Frame E) (snap : File) :
    MirDce.step snap (Typed.raise (store x write a)).op (z,f) =
      MirDce.step snap (Typed.raise (store y write a)).op (z,f) := by
  rw [Typed.raise_eq,Typed.raise_eq]
  change MirDce.step snap (record ((Access.store x false n write).eval a)) (z,f) =
    MirDce.step snap (record ((Access.store y false n write).eval a)) (z,f)
  simp only [Access.eval, Access.kind, record,MirDce.step,MirDce.exec,Access.uses,Access.args,
    Address.unpacked,List.map_singleton,List.headD_cons,eq]

theorem valid (x : Reg) (write : E → Word → BitVec n → E) (a : Address) (p : Typed.Input E) :
    Typed.Local p (original (Typed.lower p)) (store x write a) (store (src p x n) write a) := by
  refine ⟨fun _ => rfl,rfl,?_,?_⟩
  · intro s deps h v m
    rw [inputs] at h m
    rcases List.mem_append.mp m with left | right
    · exact h v (List.mem_append_left _ left)
    · cases List.mem_singleton.mp right
      exact Arithmetic.Algebra.store_uses deps (h x (by simp)) _
  · intro s e snap r _ h _ act _
    rw [inputs] at h
    exact same _ _ (Arithmetic.Algebra.store act (h x (by simp)) _) e snap

def bypass (p : Typed.Input E) (a : Address) : Access E → Access E
  | .store x false n write => .store (if a.ptr.isSome then x else src p x n) false n write
  | i => i

theorem memory (p : Typed.Input E) (a : Address) (i : Access E) :
    Typed.Local p (original (Typed.lower p)) (i.lower a) ((bypass p a i).lower a) := by
  cases i with
  | load => exact .refl ..
  | store x release n write =>
    cases release
    · simp only [bypass]; split
      · exact .refl ..
      · exact valid ..
    · exact .refl ..

end Bypass

#print axioms Bypass.inputs
#print axioms Bypass.same
#print axioms Bypass.valid
#print axioms Bypass.memory
end Optimizer.Mir.Native
