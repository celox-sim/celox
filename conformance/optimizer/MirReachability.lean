import MirNarrow
import MirNativeAddress

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

/-- Finite visits include arbitrarily many trips around a loop. Keep
    the predecessor frame for simultaneous phi reads. -/
inductive Reached (g : Graph) (p : MirDce.Program E) (c : Control E) : E → File → Prop
  | first {e : E} (entry : c.entry g e) (r : File) : Reached g p c e r
  | next {e z : E} {r q : File} (prev : Reached g p c e r) (here : c.pc e < p.length)
      (eq : exec r (block p (c.pc e)) (e,r) = (z,q)) : Reached g p c z q

def Occurs (g : Graph) (p : MirDce.Program E) (c : Control E) (i : Op E) (snap : File)
    (e : E) (r : File) :=
  ∃ z, Reached g p c z snap ∧ ∃ xs ys, block p (c.pc z) = xs ++ i :: ys ∧
    exec snap xs (z,snap) = (e,r)

structure Stable (g : Graph) (p : MirDce.Program E) (c : Control E) (f : Facts) : Prop where
  inputs : ∀ d, g.inputs d → ∀ v, f d v
  result : ∀ {i snap e r}, Occurs g p c i snap e r → ∀ d, destination i = some d →
    f d ((MirDce.step snap i (e,r)).2 d)

theorem occurs_lt {b : Nat} (h : block p b = xs ++ i :: ys) : b < p.length := by
  apply Nat.lt_of_not_ge
  intro le
  simp [block,List.getElem?_eq_none le] at h

theorem Occurs.mem (hit : Occurs g p c i snap e r) : i ∈ p.flatten := by
  obtain ⟨z,_,xs,ys,eq,_⟩ := hit
  exact List.mem_flatten.mpr ⟨_,block_mem (occurs_lt eq),by rw [eq]; simp⟩

theorem Reached.legal (path : Reached g p c e r) (ctrl : Realizes g p c) (lt : c.pc e < p.length) :
    c.legal g e := by
  induction path with
  | first entry => simp only [Control.legal,entry.2,entry.1]
  | @next e z r q _ here eq ih =>
    have last := ctrl.jump _ (ih here) here r
    rw [eq] at last
    obtain ⟨prev,edge⟩ := last lt
    simp only [Control.legal,prev,edge]

#print axioms occurs_lt
#print axioms Occurs.mem
#print axioms Reached.legal
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

theorem after_end (s : Scope) (xs : List (Op E)) (i : Op E) :
    after s (xs ++ [i]) = add (after s xs) i := by
  funext d; apply propext
  simp only [after,add,writes,List.filterMap_append,List.mem_append]
  simp [List.mem_filterMap,or_assoc]

theorem fromEnd {α : Type} {motive : List α → Prop}
    (nil : motive []) (append_singleton : ∀ xs i, motive xs → motive (xs ++ [i]))
    (xs : List α) : motive xs := by
  rw [← List.reverse_reverse xs]
  generalize xs.reverse = l
  induction l with
  | nil => exact nil
  | cons i l ih => rw [List.reverse_cons]; exact append_singleton _ _ ih

def RowFacts (f : Facts) (xs : List (Op E)) (e : E) (r : File) :=
  ∀ {pre post : List (Op E)} {i z q}, xs = pre ++ i :: post → exec r pre (e,r) = (z,q) →
    ∀ d, destination i = some d → f d ((MirDce.step r i (z,q)).2 d)

theorem prefix_facts (ok : RowFacts f (block p (c.pc e)) e r)
    (start : Have f s r) (part : block p (c.pc e) = xs ++ ys) :
    Have f (after s xs) (exec r xs (e,r)).2 := by
  induction xs using fromEnd generalizing ys with
  | nil =>
    have eq : after s ([] : List (Op E)) = s := by funext; simp [after,writes]
    rw [eq]
    exact start
  | append_singleton xs i ih =>
    rw [List.append_assoc,List.singleton_append] at part
    have earlier := ih part
    rw [after_end,exec_append]
    generalize prev : exec r xs (e,r) = z at earlier ⊢
    obtain ⟨v,q⟩ := z
    intro d m
    by_cases eq : destination i = some d
    · exact ok part prev d eq
    · change f d ((MirDce.step r i (v,q)).2 d)
      rw [unchanged eq]
      exact earlier d (m.resolve_right eq)

theorem Stable.prefix (ok : Stable g p c f) (path : Reached g p c e r)
    (start : Have f s r) (part : block p (c.pc e) = xs ++ ys) :
    Have f (after s xs) (exec r xs (e,r)).2 := by
  refine prefix_facts ?_ start part
  intro pre post i z q shape eq
  exact ok.result ⟨_,path,_,_,shape,eq⟩

theorem Stable.before (ok : Stable g p c f) (ctrl : Realizes g p c)
    (path : Reached g p c e r) (lt : c.pc e < p.length) :
    Have f (incoming g p (c.pc e)) r ∧ Have f (c.snapshot g p e) r := by
  induction path with
  | first entry =>
    simp only [Control.snapshot,entry.2,entry.1]
    exact ⟨fun d m => ok.inputs d (m _ .first) _,fun d m => ok.inputs d m _⟩
  | @next e z r q prev here eq ih =>
    have last := ctrl.jump _ (prev.legal ctrl here) here r
    rw [eq] at last
    obtain ⟨fromEdge,edge⟩ := last lt
    have post := ok.prefix prev (ih here).1 (List.append_nil _).symm
    rw [eq] at post
    rw [Control.snapshot,fromEdge]
    exact ⟨fun d m => post d (flow edge m),post⟩

theorem Stable.args (ok : Stable g p c f) (ssa : SSA g p) (ctrl : Realizes g p c)
    (hit : Occurs g p c i snap e r) : Available f (ordinary i) r := by
  obtain ⟨z,path,xs,ys,part,eq⟩ := hit
  have now := (ok.before ctrl path (occurs_lt part)).1
  have haveFacts := ok.prefix path now part
  have yes := ssa.uses (c.pc z)
  rw [part,Defined.append_iff] at yes
  rw [eq] at haveFacts
  exact fun d m => haveFacts d (yes.2.1 d m)

#print axioms fromEnd
#print axioms after_end
#print axioms prefix_facts
#print axioms Stable.prefix
#print axioms Stable.before
#print axioms Stable.args
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

theorem SSA.one (ok : SSA g p) {j : Op E} (hi : i ∈ p.flatten) (hj : j ∈ p.flatten)
    (di : destination i = some d) (dj : destination j = some d) : i = j := by
  have unique : (p.flatten.filterMap destination).Nodup := ok.unique
  clear ok
  generalize p.flatten = ops at *
  induction ops with
  | nil => contradiction
  | cons k ops ih =>
    have first {j : Op E} (dx : destination k = some d)
        (m : j ∈ ops) (eq : destination j = some d) : False := by
      rw [List.filterMap_cons,dx] at unique
      exact (List.nodup_cons.mp unique).1 (List.mem_filterMap.mpr ⟨_,m,eq⟩)
    rcases List.mem_cons.mp hi with rfl | mi <;> rcases List.mem_cons.mp hj with rfl | mj
    · rfl
    · exact False.elim (first di mj dj)
    · exact False.elim (first dj mi di)
    · exact ih mi mj (unique.sublist ((List.Sublist.cons _ (.refl ops)).filterMap _))

/-- A query reads the current table and improves a single SSA fact.
    Its dependencies determine when to revisit it. -/
structure Query (α : Type) where
  dst : Reg
  dependencies : List Reg
  infer : (Reg → α) → α

structure Domain (α : Type) where
  top : α
  test : α → Word → Prop
  put : α → α → α
  empty : ∀ v, test top v
  combine : ∀ a b x, test a x → test b x → test (put a b) x

namespace Domain
variable {α : Type} (a : Domain α) {u : Reg → α} {t : Query α}

def Valid (g : Graph) (p : MirDce.Program E) (c : Control E) (u : Reg → α) :=
  Stable g p c (fun d => a.test (u d))

def Sound (g : Graph) (p : MirDce.Program E) (c : Control E) (t : Query α) :=
  t.dst ∈ definitions p ∧
  ∀ u, a.Valid g p c u → ∀ i snap e r, Occurs g p c i snap e r →
    destination i = some t.dst → a.test (t.infer u) ((MirDce.step snap i (e,r)).2 t.dst)

theorem initial (g : Graph) (p : MirDce.Program E) (c : Control E) :
    a.Valid g p c (fun _ => a.top) :=
  ⟨fun _ _ _ => a.empty _,fun _ _ _ => a.empty _⟩

theorem rule (h : SSA g p) (mem : i ∈ p.flatten) (dest : destination i = some t.dst)
    (safe : ∀ u, a.Valid g p c u → ∀ snap e r, Occurs g p c i snap e r →
      a.test (t.infer u) ((MirDce.step snap i (e,r)).2 t.dst)) : a.Sound g p c t := by
  refine ⟨List.mem_filterMap.mpr ⟨_,mem,dest⟩,?_⟩
  intro u good j snap e r hit eq
  have same := h.one mem hit.mem dest eq
  subst j
  exact safe u good _ _ _ hit

def update (u : Reg → α) (t : Query α) :=
  fun d => if d = t.dst then a.put (u d) (t.infer u) else u d

theorem learn (h : SSA g p) (old : a.Valid g p c u) (good : a.Sound g p c t) :
    a.Valid g p c (a.update u t) := by
  constructor
  · intro d input v
    have ne : d ≠ t.dst := fun eq => h.inputs _ good.1 (eq ▸ input)
    simp only [update,if_neg ne]
    exact old.inputs _ input _
  · intro i snap e r hit d eq
    have prev := old.result hit d eq
    unfold update
    split
    next same =>
      subst d
      exact a.combine _ _ _ prev (good.2 _ old _ _ _ _ hit eq)
    next => exact prev

end Domain

#print axioms SSA.one
#print axioms Domain.initial
#print axioms Domain.rule
#print axioms Domain.learn
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

namespace Domain
variable {α : Type} {a : Domain α} {t : Query α} {ts : List (Query α)} {u : Reg → α}

structure Rank (a : Domain α) where
  size : α → Nat
  improve : ∀ x y, a.put x y ≠ x → size (a.put x y) < size x

def weight (rank : Rank a) (u : Reg → α) (ts : List (Query α)) :=
  (ts.map (fun q => rank.size (u q.dst))).sum

theorem no_increase (rank : Rank a) (u : Reg → α) (t : Query α) (ts : List (Query α)) :
    weight rank (a.update u t) ts ≤ weight rank u ts := by
  induction ts with
  | nil => exact Nat.le_refl _
  | cons q ts ih =>
    rw [weight,weight,List.map_cons,List.map_cons,List.sum_cons,List.sum_cons]
    refine Nat.add_le_add ?_ ih
    unfold update
    split
    next =>
      by_cases eq : a.put (u q.dst) (t.infer u) = u q.dst
      · rw [eq]; exact Nat.le_refl _
      · exact Nat.le_of_lt (rank.improve _ _ eq)
    next => exact Nat.le_refl _

theorem decrease (rank : Rank a) (hit : t ∈ ts)
    (change : a.put (u t.dst) (t.infer u) ≠ u t.dst) :
    weight rank (a.update u t) ts < weight rank u ts := by
  induction ts with
  | nil => contradiction
  | cons q ts ih =>
    rw [weight,weight,List.map_cons,List.map_cons,List.sum_cons,List.sum_cons]
    rcases List.mem_cons.mp hit with rfl | mem
    · refine Nat.add_lt_add_of_lt_of_le ?_ (no_increase ..)
      simp only [update,if_true]
      exact rank.improve _ _ change
    · refine Nat.add_lt_add_of_le_of_lt ?_ (ih mem)
      simpa [weight] using no_increase rank u t [q]

end Domain

#print axioms Domain.no_increase
#print axioms Domain.decrease
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

namespace Domain
variable {α : Type} [DecidableEq α] {a : Domain α} {t : Query α}
  {ts : List (Query α)} {u : Reg → α} {rank : Rank a}

def notify (ts : List (Query α)) (q : List Reg) (d : Reg) :=
  ts.foldl (fun qs t => if d ∈ t.dependencies ∧ t.dst ∉ qs then qs ++ [t.dst] else qs) q

def process (rank : Rank a) (ts : List (Query α)) (u : Reg → α) (jobs : List Reg) :
    Reg → α :=
  match jobs with
  | [] => u
  | d :: rest =>
    match _hit : ts.find? (fun t => t.dst == d) with
    | none => process rank ts u rest
    | some t =>
      if _edit : a.put (u t.dst) (t.infer u) ≠ u t.dst then
        process rank ts (a.update u t) (notify ts rest d)
      else process rank ts u rest
termination_by (weight rank u ts,jobs.length)
decreasing_by
  · exact Prod.Lex.right _ (Nat.lt_succ_self _)
  · exact Prod.Lex.left _ _ (decrease rank (List.mem_of_find?_eq_some _hit) _edit)
  · exact Prod.Lex.right _ (Nat.lt_succ_self _)

theorem processed (rank : Rank a) (h : SSA g p)
    (all : ∀ t ∈ ts, a.Sound g p c t) (init : a.Valid g p c u) (jobs : List Reg) :
    a.Valid g p c (process rank ts u jobs) := by
  fun_induction process rank ts u jobs
  all_goals first
    | assumption
    | solve | apply_assumption; assumption
    | solve
      | apply_assumption
        exact a.learn h init (all _ (List.mem_of_find?_eq_some (by assumption)))

end Domain

#print axioms Domain.processed
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses
open Arithmetic (Have Available)
variable {E : Type} {p : MirDce.Program E} {g : Graph} {c : Control E}
  {e z : E} {r snap q : File} {i : Op E} {d : Reg} {f : Facts}
  {xs ys : List (Op E)} {s : Scope}

namespace Domain
variable {α : Type} [DecidableEq α] {a : Domain α} {t : Query α}
  {ts : List (Query α)} {u : Reg → α} {rank : Rank a}

/-- During the first two walks remember which values were refined
    after a use was seen. Rust stores the read set as an indexed bitmap. -/
def pass (a : Domain α) (u : Reg → α) (read late : List Reg) :
    List (Query α) → (Reg → α) × List Reg
  | [] => (u,late)
  | t :: tail =>
    let seen := t.dependencies ++ read
    let dirty := if a.put (u t.dst) (t.infer u) ≠ u t.dst ∧ t.dst ∈ seen then
        late ++ [t.dst] else late
    pass a (a.update u t) seen dirty tail

def solve (rank : Rank a) (ts : List (Query α)) (u : Reg → α) :=
  let first := pass a u [] [] ts
  if first.2.isEmpty then first.1
  else
    let second := pass a first.1 [] [] ts
    if second.2.isEmpty then second.1
    else process rank ts second.1 (second.2.foldl (notify ts) [])

theorem walked (h : SSA g p) (all : ∀ t ∈ ts, a.Sound g p c t)
    (init : a.Valid g p c u) (read late : List Reg) :
    a.Valid g p c (pass a u read late ts).1 := by
  induction ts generalizing u read late with
  | nil => exact init
  | cons t ts ih =>
    rw [pass]
    exact ih (fun _ m => all _ (List.mem_cons_of_mem _ m))
      (a.learn h init (all t List.mem_cons_self)) _ _

theorem solved (rank : Rank a) (h : SSA g p)
    (all : ∀ t ∈ ts, a.Sound g p c t) (init : a.Valid g p c u) :
    a.Valid g p c (solve rank ts u) := by
  have first := walked h all init [] []
  have second := walked h all first [] []
  dsimp only [solve]
  split
  · exact first
  split
  · exact second
  · exact processed rank h all second _

end Domain

#print axioms Domain.walked
#print axioms Domain.solved
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow
variable {E : Type} {p q : Program E} {g : Graph} {c : Control E} {s : Scope}
  {xs ys : List (Inst E)} {facts : Facts} {i j : Inst E}
  {e z : E} {r snap : File}

theorem actual_on_path (h : SSA g (source p)) (ctrl : Realizes g (source p) c)
    (path : Reached g (source p) c e r) (lt : c.pc e < (source p).length) :
    Actual p (incoming g (source p) (c.pc e)) r := by
  let top : Facts := fun _ _ => True
  have ok : Invariant g p top := ⟨fun _ _ _ => trivial,fun _ _ _ _ _ _ _ _ => trivial⟩
  have noop : Correct top id := ⟨fun _ => List.Subset.refl _,fun _ _ _ => rfl⟩
  induction path with
  | first entry =>
    rw [entry.1]
    exact fun d m _ defn => False.elim (h.inputs _ (defined_in defn) (m _ .first))
  | @next e z r q prev here eq ih =>
    have init : Good top g p c (e,r) :=
      fun _ => ⟨prev.legal ctrl here,fun _ _ => trivial,ih here⟩
    have after := (simulate h ctrl ok (noop.rewrites _) init).2
    rw [eq] at after
    exact (after lt).2.2

theorem Lines.reached (m : Lines p facts xs ys) (h : SSA g (source p))
    (inv : Stable g (source p) c facts) (deps : Ready p s)
    (nd : (writes (xs.map Inst.op)).Nodup) (fresh : ∀ d ∈ writes (xs.map Inst.op), ¬s d)
    (mem : xs ⊆ p.flatten) (ok : Defined s (xs.map Inst.op))
    (haveFacts : Have facts s r) (actual : Actual p s r)
    (path : Reached g (source p) c z snap)
    {pre : List (Op E)} (part : block (source p) (c.pc z) = pre ++ xs.map Inst.op)
    (eq : exec snap pre (z,snap) = (e,r)) :
    exec snap (ys.map Inst.op) (e,r) = exec snap (xs.map Inst.op) (e,r) := by
  induction m generalizing s r e pre with
  | nil => rfl
  | @cons i j xs ys pair _ ih =>
    obtain ⟨new,unique,later⟩ := fresh_cons nd fresh
    have hit : Occurs g (source p) c i.op snap e r := ⟨_,path,_,_,part,eq⟩
    have post : Have facts (add s i.op) (MirDce.step snap i.op (e,r)).2 := by
      intro d m
      by_cases writes : destination i.op = some d
      · exact inv.result hit d writes
      · rw [unchanged writes]
        exact haveFacts d (m.resolve_right writes)
    simp only [List.map_cons,exec_cons,pair.same s e snap r deps ok.1 haveFacts actual post]
    refine ih (deps.extend h (mem List.mem_cons_self) ok.1) unique later
      (fun _ m => mem (List.mem_cons_of_mem _ m)) ok.2 post
      (actual.extend deps h (mem List.mem_cons_self) ok.1 new e snap)
      (pre := pre ++ [i.op]) ?_ ?_
    · rw [part,List.append_assoc,List.singleton_append,List.map_cons]
    · rw [exec_append,eq]

#print axioms actual_on_path
#print axioms Lines.reached
end Optimizer.Mir.Arithmetic

namespace Optimizer.Mir.Arithmetic
open MirDce Uses Flow
variable {E : Type} {p q : Program E} {g : Graph} {c : Control E} {s : Scope}
  {xs ys : List (Inst E)} {facts : Facts} {i j : Inst E}
  {e z : E} {r snap : File}

theorem Changes.at_visit (a : Changes p q facts) (h : SSA g (source p))
    (ctrl : Realizes g (source p) c) (inv : Stable g (source p) c facts)
    (path : Reached g (source p) c e r) :
    exec r (block (source q) (c.pc e)) (e,r) =
    exec r (block (source p) (c.pc e)) (e,r) := by
  by_cases lt : c.pc e < (source p).length
  · rw [block_eq,block_eq]
    refine (a.rows _).reached h inv (ready h _) ?_ ?_ global ?_
      (inv.before ctrl path lt).1 (actual_on_path h ctrl path lt)
      path (pre := []) ?_ rfl
    · rw [← block_eq]; exact h.distinct _
    · rw [← block_eq]; exact fun _ m => h.fresh m
    · rw [← block_eq]; exact h.uses _
    · rw [block_eq]; rfl
  · rw [block,block,List.getElem?_eq_none (Nat.le_of_not_gt lt),
      List.getElem?_eq_none (show (source q).length ≤ c.pc e by rw [a.same.size]; omega)]

theorem Changes.with_stable (a : Changes p q facts) (h : SSA g (source p))
    (ctrl : Realizes g (source p) c) (inv : Stable g (source p) c facts)
    (path : Reached g (source p) c e r) (n : Nat) :
    trace c.pc (source q) n (e,r) = trace c.pc (source p) n (e,r) := by
  induction n generalizing e r with
  | zero => rfl
  | succ n ih =>
    have eq := a.at_visit h ctrl inv path
    have next : let out := exec r (block (source p) (c.pc e)) (e,r)
                Reached g (source p) c out.1 out.2 := by
      by_cases lt : c.pc e < (source p).length
      · exact .next path lt rfl
      · rw [block,List.getElem?_eq_none (Nat.le_of_not_gt lt)]
        exact path
    unfold block at eq
    simp only [trace,eq]
    exact congrArg (List.cons _) (ih next)

#print axioms Changes.at_visit
#print axioms Changes.with_stable
end Optimizer.Mir.Arithmetic
