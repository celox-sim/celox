import MirShiftLaws

namespace Optimizer.Mir.Arithmetic.Shift.Exchange
open MirDce Flow Uses Projected Projected.Shifts
variable {E : Type} {p : Program E} {g : Graph} {s : Scope} {x y d a : Reg}
    {r q : File} {i : Inst E} {k : BitVec 8} {m : Word}

/-- The original result register is reused by the shifted source. Only
    the sole consumer is entitled to see its new representation. -/
structure Swap where
  orig : Reg
  amount : BitVec 8
  consumer : Rhs

def plan (p : Program E) (x : Reg) : Option Swap := do
  let (a,m) ← large p x
  let rows := Component.users p x
  let [.calc _ (.immediate .x86 y (.shrImm n))] := rows | none
  if y = x ∧ 0 < n.toNat ∧ n.toNat < 64 then
    let (some _, .immediate .x86 _ rhs) ← wide a x n m rows.length | none
    some ⟨a,n,rhs⟩
  else none

variable {z : Swap}

theorem planned (h : plan p x = some z) :
    (∃ d, Component.users p x = [.calc d (op true x z.amount)]) ∧
    (∃ m, large p x = some (z.orig,m) ∧
      ∀ w : Word, eval .x86 (w >>> count .x86 z.amount) z.consumer =
        (w &&& m) >>> count .x86 z.amount) := by
  obtain ⟨⟨a,m⟩,src,rest⟩ := Option.bind_eq_some_iff.mp h
  dsimp only at rest
  split at rest <;> try contradiction
  rename_i dst y n rows
  split at rest <;> try contradiction
  rename_i legal
  obtain ⟨rfl,_,lt⟩ := legal
  obtain ⟨⟨previous,final⟩,wide_hit,hit⟩ := Option.bind_eq_some_iff.mp rest
  rcases moved _ _ lt _ wide_hit with ⟨rfl,_,_⟩ | ⟨_,rfl,rhs,rfl,law⟩
  · contradiction
  · cases hit
    exact ⟨⟨dst,rows⟩,m,src,law⟩

theorem sole (h : plan p x = some z) (mem : i ∈ p.flatten) (read : x ∈ reads i.op) :
    ∃ d, i = .calc d (op true x z.amount) := by
  obtain ⟨d,eq⟩ := (planned h).1
  have member := Component.user.mpr ⟨mem,read⟩
  rw [eq] at member
  exact ⟨d, List.mem_singleton.mp member⟩

theorem producer (h : plan p x = some z) :
    ∃ l t, Inst.calc x (.binary (.wide .and) l t) ∈ p.flatten ∧ z.orig ∈ [l,t] ∧
    ∀ s r, (∀ y ∈ [l,t], s y) → Actual p s r →
      eval .x86 (r z.orig >>> count .x86 z.amount) z.consumer =
        (r l &&& r t) >>> count .x86 z.amount := by
  obtain ⟨m,old,eq⟩ := (planned h).2
  obtain ⟨l,t,here,input,law⟩ := large_ok old
  exact ⟨l,t,here,input,fun s r live act => by rw [eq,law s r live act]⟩

theorem defined (h : plan p x = some z) :
    x ∈ definitions (source p) := by
  obtain ⟨_,_,m,_⟩ := producer h
  exact defined_in m

def update (p : Program E) (d : Reg) : Expr → Expr
  | .binary (.wide .and) x y =>
    match plan p d with
    | none => .binary (.wide .and) x y
    | some z => op true z.orig z.amount
  | .immediate .x86 x (.shrImm k) =>
    match plan p x with
    | none => op true x k
    | some z => .immediate .x86 x z.consumer
  | e => e

def adjust (p : Program E) : Inst E → Inst E
  | .calc d e => .calc d (update p d e)
  | i => i

theorem dst (p : Program E) (i : Inst E) :
    destination (adjust p i).op = destination i.op := by
  cases i <;> simp [adjust]

theorem args (ok : SSA g (source p)) (mem : i ∈ p.flatten) :
    ordinary (adjust p i).op ⊆ ordinary i.op := by
  cases i with
  | «calc» d e =>
    rw [adjust,calc_args,calc_args]
    unfold update
    split
    · cases h : plan p d with
      | none => exact List.Subset.refl _
      | some z =>
        obtain ⟨l,t,m,use,_⟩ := producer h
        have eq := origin ok m mem (calc_dst ..)
        cases eq
        intro x h
        exact List.mem_singleton.mp h ▸ use
    · cases plan p _ <;> exact List.Subset.refl _
    · exact List.Subset.refl _
  | _ => exact List.Subset.refl _

/-- At block entry the scratch register can be uninitialized. Only
    require the shifted representation when its definition dominates.
    Untouched registers agree even in a phi snapshot. -/
def Agree (p : Program E) (s : Scope) (r q : File) :=
  ∀ x, match plan p x with
  | none => r x = q x
  | some z => s x → r x >>> count .x86 z.amount = eval .x86 (q x) z.consumer

theorem restrict {t : Scope} (sub : ∀ x, t x → s x) (same : Agree p s r q) : Agree p t r q := by
  intro x
  have eq := same x
  cases h : plan p x <;> rw [h] at eq <;> first | exact eq | exact fun m => eq (sub _ m)

theorem unaffected (same : Agree p s r q) (h : plan p x = none) : r x = q x := by
  have eq := same x
  rw [h] at eq
  exact eq

#print axioms planned
#print axioms sole
#print axioms producer
#print axioms defined
#print axioms dst
#print axioms args
#print axioms restrict
#print axioms unaffected
end Optimizer.Mir.Arithmetic.Shift.Exchange

namespace Optimizer.Mir.Arithmetic.Shift.Exchange
open MirDce Flow Uses Projected Projected.Shifts
variable {E : Type} {p : Program E} {g : Graph} {s : Scope} {x y d a : Reg}
    {r q : File} {i : Inst E} {k : BitVec 8} {m : Word}

variable {z : Swap} {before after : File} {t : Scope}

def Pair (p : Program E) (d : Reg) (v w : Word) :=
  match plan p d with
  | none => v = w
  | some z => v >>> count .x86 z.amount = eval .x86 w z.consumer

theorem set (same : Agree p s r q) {v w : Word} {d : Option Reg}
    (h : ∀ x, d = some x → Pair p x v w) :
    Agree p (fun x => s x ∨ d = some x) (MirDce.write r d v) (MirDce.write q d w) := by
  intro x
  by_cases dst : d = some x
  · have pair := h x dst
    unfold Pair at pair
    simp only [MirDce.write, dst, ↓reduceIte]
    split <;> (rename_i eq; rw [eq] at pair; first | exact pair | exact fun _ => pair)
  · simp only [MirDce.write, if_neg (Ne.symm dst),dst,or_false]
    exact same x

theorem kept (same : Agree p s r q)
    (no : ∀ x ∈ reads i.op, plan p x = none) :
    (reads i.op).map r = (reads i.op).map q := by
  exact List.map_congr_left fun x use => unaffected same (no x use)

theorem retained (out : ∀ d, destination i.op = some d → plan p d = none)
    (ins : ∀ x ∈ reads i.op, plan p x = none) : adjust p i = i := by
  cases i with
  | «calc» d e =>
    rw [adjust]
    unfold update
    split
    · rw [out _ (calc_dst ..)]
    · rw [ins _ List.mem_cons_self]; rfl
    · rfl
  | _ => rfl

theorem ordinary_step (same : Agree p s r q) (snap : Agree p t before after)
    (out : ∀ d, destination i.op = some d → plan p d = none)
    (ins : ∀ x ∈ reads i.op, plan p x = none) (e : E) :
    let l := MirDce.step before i.op (e,r)
    let u := MirDce.step after (adjust p i).op (e,q)
    l.1 = u.1 ∧ Agree p (add s i.op) l.2 u.2 := by
  rw [retained out ins]
  have vals := kept same ins
  have args := kept snap ins
  have equal (x) (d : destination i.op = some x) (v : Word) : Pair p x v v := by
    rw [Pair,out x d]
  generalize i.op = j at vals args equal ⊢
  cases j with
  | defn d prior =>
    cases prior
    · simp only [reads] at vals
      simp only [MirDce.step,exec,Bool.false_eq_true,↓reduceIte,vals]
      exact ⟨trivial,set same (fun _ h => equal _ h _)⟩
    · simp only [reads] at args
      simp only [MirDce.step,exec,↓reduceIte,args]
      exact ⟨trivial,set same (fun _ h => equal _ h _)⟩
  | effect =>
    simp only [reads] at vals
    simp only [MirDce.step,exec,vals]
    exact ⟨trivial,set same (fun _ h => equal _ h _)⟩

theorem same_source (same : Agree p s r q)
    {l u : Reg} (h : Inst.calc d (.binary (.wide .and) l u) ∈ p.flatten)
    (use : a ∈ [l,u]) : r a = q a := by
  apply unaffected same
  cases eq : plan p a with
  | none => rfl
  | some z =>
    obtain ⟨_,bad⟩ := sole eq h use
    cases bad

theorem step (ok : SSA g (source p)) (mem : i ∈ p.flatten)
    (same : Agree p s r q) (snap : Agree p t before after) (e : E)
    (live : ∀ d ∈ ordinary i.op, s d) (act : Actual p s r) :
    let l := MirDce.step before i.op (e,r)
    let u := MirDce.step after (adjust p i).op (e,q)
    l.1 = u.1 ∧ Agree p (add s i.op) l.2 u.2 := by
  by_cases dest : ∀ d, destination i.op = some d → plan p d = none
  · by_cases use : ∀ x ∈ reads i.op, plan p x = none
    · exact ordinary_step same snap dest use e
    simp only [Classical.not_forall] at use
    obtain ⟨x,m,nz⟩ := use
    obtain ⟨z,rev⟩ := Option.ne_none_iff_exists.mp nz
    have hit := rev.symm
    obtain ⟨d,rfl⟩ := sole hit mem m
    have eq := same x
    rw [hit] at eq
    have result := eq (live x List.mem_cons_self)
    have change : adjust p (.calc d (op true x z.amount)) =
        .calc d (.immediate .x86 x z.consumer) := by simp [adjust,op,update,hit]
    rw [change]
    change let l := MirDce.step before (code d (op true x z.amount)) (e,r)
           let u := MirDce.step after (code d (.immediate .x86 x z.consumer)) (e,q)
           l.1 = u.1 ∧ Agree p (add s _) l.2 u.2
    rw [evaluates,evaluates]
    have target := dest _ (calc_dst ..)
    refine ⟨rfl, set same ?_⟩
    intro v h
    cases h
    rw [Pair,target]
    exact result
  · simp only [Classical.not_forall] at dest
    obtain ⟨d,defn,nz⟩ := dest
    obtain ⟨z,rev⟩ := Option.ne_none_iff_exists.mp nz
    have hit := rev.symm
    obtain ⟨l,u,src,use,eq⟩ := producer hit
    have orig := same_source same src use
    have id := origin ok src mem defn
    subst i
    have result := eq s r live act
    have change : adjust p (.calc d (.binary (.wide .and) l u)) =
        .calc d (op true z.orig z.amount) := by simp [adjust,update,hit]
    rw [change]
    change let a := MirDce.step before (code d (.binary (.wide .and) l u)) (e,r)
           let b := MirDce.step after (code d (op true z.orig z.amount)) (e,q)
           a.1 = b.1 ∧ Agree p (add s _) a.2 b.2
    rw [evaluates,evaluates]
    refine ⟨rfl,set same ?_⟩
    intro v h
    cases h
    rw [Pair,hit]
    rw [orig] at result
    exact result.symm

#print axioms set
#print axioms kept
#print axioms retained
#print axioms ordinary_step
#print axioms same_source
#print axioms step
end Optimizer.Mir.Arithmetic.Shift.Exchange

namespace Optimizer.Mir.Arithmetic.Shift.Exchange
open MirDce Flow Uses Projected Projected.Shifts
variable {E : Type} {p : Program E} {g : Graph} {s : Scope} {x y d a : Reg}
    {r q : File} {i : Inst E} {k : BitVec 8} {m : Word}

variable {t : Scope} {c : Control E} {xs : List (Inst E)} {e : E}

def run (p : Program E) := p.map (List.map (adjust p))

theorem row (p : Program E) (b : Nat) :
    block (source (run p)) b = (body p b).map (Inst.op ∘ adjust p) := by
  simp only [block_eq,body,run,List.getElem?_map]
  cases p[b]? <;> simp

theorem writes_eq (p : Program E) : SameWrites (source p) (source (run p)) := by
  constructor
  · simp [run]
  · intro b
    rw [row,block_eq]
    simp [writes,List.filterMap_map,Function.comp_def,dst]

theorem local_ssa (h : SSA g (source p)) (mem : xs ⊆ p.flatten)
    (ok : Defined s (xs.map Inst.op)) :
    Defined s (xs.map (Inst.op ∘ adjust p)) := by
  induction xs generalizing s with
  | nil => trivial
  | cons i xs ih =>
    have eq : add s (adjust p i).op = add s i.op := by funext; simp only [add,dst]
    exact ⟨fun x m => ok.1 _ (args h (mem List.mem_cons_self) m),
      eq.symm ▸ ih (fun _ m => mem (List.mem_cons_of_mem _ m)) ok.2⟩

theorem ssa (h : SSA g (source p)) : SSA g (source (run p)) := by
  apply (writes_eq p).ssa h
  intro b
  rw [row]
  exact local_ssa h global (by rw [← block_eq]; exact h.uses b)

theorem execute (h : SSA g (source p)) (deps : Ready p s) (act : Actual p s r)
    (nd : (writes (xs.map Inst.op)).Nodup) (fresh : ∀ d ∈ writes (xs.map Inst.op), ¬s d)
    (mem : xs ⊆ p.flatten) (ok : Defined s (xs.map Inst.op)) (same : Agree p s r q)
    {a b : File} (snap : Agree p t a b) (z : E) :
    let l := exec a (xs.map Inst.op) (z,r)
    let u := exec b (xs.map (Inst.op ∘ adjust p)) (z,q)
    l.1 = u.1 ∧ Agree p (after s (xs.map Inst.op)) l.2 u.2 := by
  induction xs generalizing s z r q with
  | nil =>
    have eq : after s ([] : List (Op E)) = s := by funext; simp [after,writes]
    exact ⟨rfl,eq.symm ▸ same⟩
  | cons i tail ih =>
    obtain ⟨new,unique,later⟩ := fresh_cons nd fresh
    have deps' := deps.extend h (mem List.mem_cons_self) ok.1
    have act' := act.extend deps h (mem List.mem_cons_self) ok.1 new z a
    obtain ⟨world,post⟩ := step h (mem List.mem_cons_self) same snap z ok.1 act
    simp only [List.map_cons,Function.comp_apply,exec_cons,after_cons]
    rw [← Prod.eta (MirDce.step a i.op (z,r)),
      ← Prod.eta (MirDce.step b (adjust p i).op (z,q)),← world]
    exact ih deps' act' unique later (fun _ m => mem (List.mem_cons_of_mem _ m)) ok.2 post _

/-- At the next header only the facts available along every incoming
    edge survive. The execution prefix may contain arbitrarily many
    visits to a loop. No acyclicity or termination assumption is used. -/
theorem prefixes (h : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (init : Good Component.top g p c (e,r))
    (pre : c.pc e < (source p).length → Agree p (incoming g (source p) (c.pc e)) r q) (n : Nat) :
    trace c.pc (source (run p)) n (e,q) = trace c.pc (source p) n (e,r) := by
  induction n generalizing e r q with
  | zero => rfl
  | succ n ih =>
    have inv : Invariant g p Component.top := ⟨fun _ _ _ => trivial,fun _ _ _ _ _ _ _ _ => trivial⟩
    have noop : Correct Component.top id := ⟨fun _ => List.Subset.refl _,fun _ _ _ => rfl⟩
    have next := (simulate h ctrl inv (noop.rewrites _) init).2
    have eq : let l := exec r (block (source p) (c.pc e)) (e,r)
              let u := exec q (block (source (run p)) (c.pc e)) (e,q)
              l.1 = u.1 ∧ (c.pc l.1 < (source p).length →
                Agree p (incoming g (source p) (c.pc l.1)) l.2 u.2) := by
      by_cases lt : c.pc e < (source p).length
      · have same : let l := exec r (block (source p) (c.pc e)) (e,r)
                    let u := exec q (block (source (run p)) (c.pc e)) (e,q)
                    l.1 = u.1 ∧ Agree p (outgoing g (source p) (c.pc e)) l.2 u.2 := by
          rw [row,outgoing,block_eq]
          apply execute h (ready h _) (init lt).2.2 _ _ global _ (pre lt) (pre lt)
          · rw [← block_eq]; exact h.distinct _
          · rw [← block_eq]; exact fun _ m => h.fresh m
          · rw [← block_eq]; exact h.uses _
        refine ⟨same.1,fun bound => ?_⟩
        have edge := (ctrl.jump e (init lt).1 lt r bound).2
        exact restrict (fun _ m => flow edge m) same.2
      · rw [block,block,List.getElem?_eq_none (Nat.le_of_not_gt lt),
          List.getElem?_eq_none (show (source (run p)).length ≤ c.pc e by rw [(writes_eq p).size]; omega)]
        exact ⟨rfl,pre⟩
    rw [trace,trace]
    unfold block at eq next
    rw [← Prod.eta (exec q _ (e,q)),← eq.1]
    exact congrArg (List.cons _) (ih next eq.2)

theorem all_inputs (h : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (entry : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (source (run p)) n (e,r) = trace c.pc (source p) n (e,r) := by
  apply prefixes h ctrl
  · intro _
    simp only [Control.legal,entry.2,entry.1]
    exact ⟨trivial,fun _ _ => trivial,
      fun d m _ defn => False.elim (h.inputs _ (defined_in defn) (m _ .first))⟩
  · intro _ x
    rw [entry.1]
    cases hit : plan p x with
    | none => rfl
    | some _ => exact fun live => False.elim (h.inputs _ (defined hit) (live _ .first))

#print axioms row
#print axioms writes_eq
#print axioms local_ssa
#print axioms ssa
#print axioms execute
#print axioms prefixes
#print axioms all_inputs
end Optimizer.Mir.Arithmetic.Shift.Exchange

namespace Optimizer.Mir.Native.Shifts
open MirDce Named
variable {E : Type} {xs : Input E} {ins : Flow.Scope}

def exchange (xs : Input E) : Inst E → Inst E
  | .scalar (.calc d e) => .scalar (.calc d (Arithmetic.Shift.Exchange.update (code xs) d e))
  | i => i

def delayed (xs : Input E) := change xs (exchange xs)

theorem lifted (xs : Input E) :
    code (delayed xs) = Arithmetic.Shift.Exchange.run (code xs) := by
  refine lower_change (exchange xs) (Arithmetic.Shift.Exchange.adjust (code xs)) ?_
    (fun _ => rfl) ?_ xs
  · intro i
    cases i with
    | mem | extra => rfl
    | scalar a => cases a <;> rfl
  · intro id ex
    cases ex with
    | branch c => cases c <;> rfl
    | _ => rfl

theorem delayed_ok (ok : Valid xs ins) :
    Valid (delayed xs) ins ∧ Equivalent xs (delayed xs) := by
  have row : Bodies (graph xs) (graph (delayed xs)) := by
    apply bodies
    intro i live
    cases i with
    | extra | mem => exact live
    | scalar a =>
      cases a with
      | «calc» => exact calc_valid ..
      | _ => exact live
  have eq : program (graph (delayed xs)) =
      Arithmetic.source (Arithmetic.Shift.Exchange.run (code xs)) := by
    rw [← lifted]; exact (Typed.lower_eq _).symm
  have pre := Typed.valid ok
  refine ⟨row.legal ok ?_ ?_, row.shape.all_inputs ?_⟩
  · rw [eq,← source_eq]; exact Arithmetic.Shift.Exchange.writes_eq _
  · rw [eq]; exact Arithmetic.Shift.Exchange.ssa pre.ssa
  · intro e r n
    rw [eq,← source_eq]
    exact Arithmetic.Shift.Exchange.all_inputs pre.ssa pre.ctrl.realizes (start_entry _ _ e r) r n

def run (xs : Input E) := delayed (single xs)

theorem all_inputs (ok : Valid xs ins) : Valid (run xs) ins ∧ Equivalent xs (run xs) := by
  obtain ⟨mid,first⟩ := single_ok ok
  obtain ⟨last,second⟩ := delayed_ok mid
  exact ⟨last,Typed.Equivalent.trans first second⟩

#print axioms lifted
#print axioms delayed_ok
#print axioms all_inputs
end Optimizer.Mir.Native.Shifts
