import SirHoistTrace

namespace Optimizer.Sir.Execution.Hoist
open SSA Dce

structure Policy where
  bit : Nat → Bool
  reserve : FiniteUnit → Nat → Nat

variable (policy : Policy) (u : FiniteUnit)

def compatible (a k d b l e : Nat) :=
  Projected.hoistPair (a == b) (k == l) (u.code.width d == u.code.width e)
    (Site.fits u d e && policy.bit d == policy.bit e)

def host {w : Nat → Nat} : Instruction w → Bool
  | .runtimeEvent .. | .effect .. => true
  | _ => false

/-- Reverse scan as in the predecessor lookup. The final check also
    validates the suffix with a forward fold, independently of scan order. -/
def reuse (a k d : Nat) : Code u.code.width → Option Nat
  | [] => none
  | i::xs =>
    let key : Key := ⟨a,k,d⟩
    if Projected.hoistBarrier (host i) (!(key.safe (u.code.width d) i)) then none
    else match i with
      | .load e b l => if compatible policy u a k d b l e then some e else reuse a k d xs
      | _ => reuse a k d xs

def propose (j : Nat) : Option Site := do
  let b ← u.code.blocks j
  let .branch _ yes no := b.term | none
  let (d,a,k) ← (u.code.blocks yes.target).bind leading
  let (e,o,l) ← (u.code.blocks no.target).bind leading
  guard (compatible policy u a k d o l e)
  let saved := reuse policy u a k d b.instructions.reverse
  let reg := saved.getD (policy.reserve u d)
  guard (policy.bit reg == policy.bit d)
  return ⟨⟨a,k,reg⟩,j,yes.target,no.target,d,e,saved.isNone⟩

structure Move (u : FiniteUnit) where
  site : Site
  ready : site.Ready u
  explicit : Copies.Explicit u

def attempt (read : Copies.Explicit u) (j : Nat) : Option (Move u) := do
  let p ← propose policy u j
  if ok : p.check u then some ⟨p,p.ready u ok,read⟩ else none

end Optimizer.Sir.Execution.Hoist

namespace Optimizer.Sir.Execution.Hoist
open SSA Dce

variable {w : Nat → Nat} {sg : Nat → Bool} (f g : Subst w sg)

def compose : Subst w sg where
  name := g.name ∘ f.name
  width := fun x => (g.width _).trans (f.width x)
  sign := fun x => (g.sign _).trans (f.sign x)

def identity : Subst w sg := ⟨id, fun _ => rfl, fun _ => rfl⟩

@[simp] theorem identity_inst (i : Instruction w) : (identity (sg := sg)).inst i = i := by
  cases i with
  | localOp op =>
    cases op with
    | other ext => cases ext <;> rfl
    | _ => rfl
  | store _ _ n | observedStore _ _ n => cases n <;> rfl
  | _ => simp [identity,Subst.inst]

private theorem casts {a b c : Nat} (p : a = b) (q : b = c) (x : Parity.Tree a) :
    (p.trans q ▸ x : Parity.Tree c) = (q ▸ (p ▸ x : Parity.Tree b) : Parity.Tree c) := by
  cases p; cases q; rfl

theorem compose_inst (i : Instruction w) :
    (compose f g).inst i = g.inst (f.inst i) := by
  cases i with
  | localOp op =>
    cases op with
    | other ext =>
      cases ext with
      | chain d x h l r =>
        simp only [Subst.inst,compose,Function.comp_apply]
        rw [casts (f.width x).symm (g.width (f.name x)).symm l,
          casts (f.width x).symm (g.width (f.name x)).symm r]
      | _ => rfl
    | _ => rfl
  | store _ _ n | observedStore _ _ n => cases n <;> rfl
  | _ => simp [Subst.inst,compose,List.map_map]

theorem compose_block (b : Block w) :
    (compose f g).block b = g.block (f.block b) := by
  have eq : (compose f g).inst = g.inst ∘ f.inst := funext fun i => compose_inst f g i
  simp only [Subst.block,List.map_map,eq]
  cases b.term <;> simp [Subst.term,Subst.edge,compose,List.map_map,Function.comp_def]

theorem identity_block (b : Block w) : (identity (sg := sg)).block b = b := by
  have eq : (identity (sg := sg) (w := w)).inst = id := funext fun i => identity_inst i
  simp only [Subst.block,eq,List.map_id]
  obtain ⟨ps,xs,k⟩ := b
  cases k with
  | jump e => cases e; simp [Subst.term,Subst.edge,identity]
  | branch _ y n => cases y; cases n; simp [Subst.term,Subst.edge,identity]
  | _ => rfl

def remove (p : Site) (i : Nat) (xs : Code w) :=
  if p.arm i then
    xs.eraseIdx (if i = p.yes then Projected.hoistRemove.1 else Projected.hoistRemove.2)
  else xs

theorem removal (p : Site) (i : Nat) (xs : Code w) : remove p i xs = p.rest i xs := by
  cases xs <;> simp [remove,Projected.hoist_remove,Site.rest]

/-- Perform insertions and removals without editing uses yet. -/
def patch (p : Site) (j : Nat) (b : Block w) : Block w :=
  {b with instructions := remove p j b.instructions ++ p.extra j}

theorem commutes (p : Site) (j : Nat) (b : Block w) :
    patch p j (f.block b) = f.block (patch p j b) := by
  simp only [patch,removal,Subst.block,Site.rest,Site.extra,List.map_append]
  split <;> split <;> simp [Subst.inst]

theorem edited {u : FiniteUnit} {p : Site} (g : Site.Ready u p) (j : Nat)
    (b : Block u.code.width) : g.block j b = g.rename.block (patch p j b) := by
  simp only [Site.Ready.block,Subst.block,patch,removal,List.map_append,Site.extra]
  split <;> rfl

#print axioms compose_inst
#print axioms compose_block
#print axioms removal
#print axioms commutes
end Optimizer.Sir.Execution.Hoist

namespace Optimizer.Sir.Execution.Hoist

/-- Revalidated in order. Each following choice may see a load appended
    or removed by a previous edit, including in its own predecessor. -/
inductive Batch : FiniteUnit → Type where
  | done {u} : Batch u
  | cons {u} (m : Move u) (rest : Batch m.ready.unit) : Batch u

namespace Batch
open SSA
variable {u : FiniteUnit}

def finish {u : FiniteUnit} : Batch u → FiniteUnit
  | .done => u
  | .cons _ rest => rest.finish

def rows {u : FiniteUnit} : Batch u → List Site
  | .done => []
  | .cons m rest => m.site :: rest.rows

def subst {u : FiniteUnit} : Batch u → Subst u.code.width u.code.signed
  | .done => identity
  | .cons m rest => compose m.ready.rename rest.subst

def deferred {w : Nat → Nat} (ps : List Site) (i : Nat) (b : Block w) :=
  ps.foldl (fun block p => patch p i block) b

theorem postpone {w : Nat → Nat} {sg : Nat → Bool} (f : Subst w sg)
    (ps : List Site) (i : Nat) (b : Block w) :
    deferred ps i (f.block b) = f.block (deferred ps i b) := by
  induction ps generalizing b with
  | nil => rfl
  | cons p ps ih => exact (congrArg (deferred ps i) (commutes f p i b)).trans (ih _)

/-- One global rewrite of instruction arguments and terminators has the
    same result as renaming the whole graph after each pair of removals. -/
theorem once (batch : Batch u) :
    batch.finish.code = { u.code with
      blocks := fun i => (u.code.blocks i).map (fun b => batch.subst.block (deferred batch.rows i b)) } := by
  induction batch with
  | @done u =>
    simp only [finish,subst,rows,identity_block]
    have h : (fun i => (u.code.blocks i).map (fun b => deferred [] i b)) = u.code.blocks := by
      funext i
      cases u.code.blocks i <;> rfl
    rw [h]
  | @cons u m rest ih =>
    rw [finish,ih,subst,rows]
    have h : ∀ i, (m.ready.unit.code.blocks i).map
        (fun b => rest.subst.block (deferred rest.rows i b)) =
        (u.code.blocks i).map fun b =>
          (compose m.ready.rename rest.subst).block (deferred (m.site :: rest.rows) i b) := by
      intro i
      change ((u.code.blocks i).map (m.ready.block i)).map _ = _
      cases u.code.blocks i with
      | none => rfl
      | some b =>
        simp only [Option.map_some,edited,compose_block]
        exact congrArg (fun c => some (rest.subst.block c))
          (postpone m.ready.rename rest.rows i (patch m.site i b))
    exact congrArg (fun f => {u.code with blocks := f}) (funext h)

theorem sound (batch : Batch u) (h : Valid u) (four : Bool) :
    Valid batch.finish ∧ Related (lower four u.code) (lower four batch.finish.code) := by
  induction batch with
  | done => exact ⟨h,Related.refl _⟩
  | cons m rest ih =>
    obtain ⟨ok,rel⟩ := ih (m.ready.valid h)
    exact ⟨ok,(m.ready.sound h m.explicit four).trans rel⟩

#print axioms postpone
#print axioms once
#print axioms sound
end Batch
end Optimizer.Sir.Execution.Hoist

namespace Optimizer.Sir.Execution.Hoist.Batch
open SSA

/-- Allocation never reuses a retired name. The target of a replacement
    may itself be retired by a *later* edit. -/
def apart (p q : Site) := !(p.replaced q.left || p.replaced q.right || p.replaced q.reg)

def clean : List Site → Bool
  | [] => true
  | p :: ps => !p.replaced p.reg && ps.all (apart p) && clean ps

def bindings (ps : List Site) := ps.flatMap fun p => [(p.left,p.reg),(p.right,p.reg)]

def lookup (ps : List Site) (x : Nat) := (bindings ps).lookup x

theorem lookup_cons (p : Site) (ps : List Site) (x : Nat) :
    lookup (p :: ps) x = if p.replaced x then some p.reg else lookup ps x := by
  simp only [lookup,bindings,List.flatMap_cons,List.cons_append,List.nil_append,
    List.lookup,Site.replaced]
  cases (x == p.left) <;> cases (x == p.right) <;> rfl

def chase (table : Nat → Option Nat) : Nat → Nat → Nat
  | 0, x => x
  | n+1, x =>
    match table x with
    | none => x
    | some y => if x == y then x else chase table n y

def sequence (ps : List Site) (r : Nat) := ps.foldl (fun x p => p.name x) r

theorem transitive (ps : List Site) (table : Nat → Option Nat)
    (ok : clean ps) (n r : Nat) (size : ps.length ≤ n)
    (start : table r = lookup ps r) (later : ∀ q ∈ ps, table q.reg = lookup ps q.reg) :
    chase table n r = sequence ps r := by
  induction ps generalizing r n with
  | nil => cases n <;> simp [chase,start,lookup,bindings,sequence]
  | cons p ps ih =>
    simp only [clean,Bool.and_eq_true,Bool.not_eq_true',List.all_eq_true] at ok
    have rest (q : Site) (m : q ∈ ps) : table q.reg = lookup ps q.reg := by
      have miss : p.replaced q.reg = false := by
        have := ok.1.2 q m
        simp [apart] at this
        exact this.2
      rw [later q (List.mem_cons_of_mem _ m), lookup_cons,miss]
      rfl
    rw [lookup_cons] at start
    change chase table n r = sequence ps (p.name r)
    cases hit : p.replaced r with
    | false =>
      simp only [hit,Bool.false_eq_true,↓reduceIte] at start
      simp only [Site.name,hit,Bool.false_eq_true,↓reduceIte]
      exact ih ok.2 n r (by simp at size; omega) start rest
    | true =>
      have ne : r ≠ p.reg := by rintro rfl; simp [ok.1.1] at hit
      have next := later p List.mem_cons_self
      rw [lookup_cons,ok.1.1] at next
      simp only [hit,↓reduceIte] at start
      cases n with
      | zero => simp at size
      | succ n =>
        simp only [chase,start,beq_eq_false_iff_ne.mpr ne,Bool.false_eq_true,↓reduceIte,Site.name,hit]
        exact ih ok.2 n p.reg (by simpa using size) next rest

variable {u : FiniteUnit}

theorem sequential (b : Batch u) (r : Nat) :
    b.subst.name r = sequence b.rows r := by
  induction b generalizing r with
  | done => rfl
  | cons m rest ih => exact ih (m.site.name r)

theorem enough_slots (ps : List Site) : ps.length ≤ (bindings ps).length := by
  induction ps with
  | nil => exact Nat.le_refl _
  | cons p ps ih =>
    simp only [bindings,List.flatMap_cons,List.cons_append,List.nil_append,List.length_cons] at *
    omega

theorem resolved (b : Batch u) (h : clean b.rows) (x : Nat) :
    chase (lookup b.rows) (bindings b.rows).length x = b.subst.name x := by
  rw [sequential]
  refine transitive _ _ h _ _ ?_ rfl (fun _ _ => rfl)
  exact enough_slots _

#print axioms transitive
#print axioms resolved
end Optimizer.Sir.Execution.Hoist.Batch

namespace Optimizer.Sir.Execution.Hoist.Batch
open SSA Dce

variable {u : FiniteUnit} (b : Batch u)

def finalMap (ok : clean b.rows) : Subst u.code.width u.code.signed where
  name := chase (lookup b.rows) (bindings b.rows).length
  width := by intro x; rw [b.resolved ok x, b.subst.width x]
  sign := by intro x; rw [b.resolved ok x, b.subst.sign x]

theorem names (ok : clean b.rows) : b.finalMap ok = b.subst := by
  have ext {w sg} (f g : Subst w sg) (eq : f.name = g.name) : f = g := by
    cases f; cases g; simp_all
  exact ext _ _ (funext (b.resolved ok))

def flushCode (ok : clean b.rows) : ExecutionUnit :=
  {u.code with blocks := fun j =>
    (u.code.blocks j).map (fun block => (b.finalMap ok).block (deferred b.rows j block))}

theorem flushed (ok : clean b.rows) : b.flushCode ok = b.finish.code := by
  unfold flushCode
  rw [b.names ok]
  exact b.once.symm

theorem finish_keys : b.finish.keys = u.keys := by
  induction b with
  | done => rfl
  | cons _ _ ih => exact ih

/-- Apply the transitive table once at the end of the batch. -/
def flush (ok : clean b.rows) : FiniteUnit where
  code := b.flushCode ok
  keys := u.keys
  covers := by rw [b.flushed ok,← b.finish_keys]; exact b.finish.covers
  valid := by rw [b.flushed ok]; exact b.finish.valid

theorem flush_eq (ok : clean b.rows) : b.flush ok = b.finish := by
  have ext (x y : FiniteUnit) (a : x.code = y.code) (k : x.keys = y.keys) : x = y := by
    cases x; cases y; simp_all
  exact ext _ _ (b.flushed ok) b.finish_keys.symm

theorem smaller : (instructions b.finish).length + b.rows.length ≤ (instructions u).length := by
  induction b with
  | done => exact Nat.le_refl _
  | cons m rest ih =>
    have h := m.ready.decreases
    rw [finish,rows,List.length_cons]
    omega

theorem correct (ok : clean b.rows) (h : Valid u) (four : Bool) :
    Valid (b.flush ok) ∧ Related (lower four u.code) (lower four (b.flush ok).code) := by
  rw [b.flush_eq ok]
  exact b.sound h four

#print axioms flushed
#print axioms flush_eq
#print axioms smaller
#print axioms correct
end Optimizer.Sir.Execution.Hoist.Batch

namespace Optimizer.Sir.Execution.Hoist.Batch
open SSA

variable {u : FiniteUnit} {p : Site}

theorem separate (g : p.Ready u) (h : Valid u) : p.left ≠ p.right := by
  have l : p.left ∈ owned u p.yes := by
    simpa [Site.out] using (g.owned_head (i := p.yes) (by simp [Site.arm]))
  have r : p.right ∈ owned u p.no := by
    simpa [Site.out,Ne.symm g.separate] using (g.owned_head (i := p.no) (by simp [Site.arm]))
  intro eq
  rw [eq] at l
  exact g.separate (h.owner l r)

theorem retired {ps : List Site} {r : Nat} (ok : ps.all (apart p))
    (m : r ∈ (bindings ps).map Prod.fst) : p.replaced r = false := by
  obtain ⟨⟨k,v⟩,mem,rfl⟩ := List.mem_map.mp m
  obtain ⟨q,mq,here⟩ := List.mem_flatMap.mp mem
  have a := List.all_eq_true.mp ok q mq
  simp [apart] at a
  simp at here
  rcases here with ⟨rfl,_⟩|⟨rfl,_⟩
  · exact a.1.1
  · exact a.1.2

/-- A map insertion never overwrites an earlier key. Thus two bindings
    per edit really do contribute to the map size used as a chase limit. -/
theorem unique (b : Batch u) (h : Valid u) (ok : clean b.rows) :
    ((bindings b.rows).map Prod.fst).Nodup := by
  induction b with
  | done => exact List.nodup_nil
  | cons m rest ih =>
    simp only [rows,clean,Bool.and_eq_true] at ok
    have seen {r} (hr : m.site.replaced r) : r ∉ (bindings rest.rows).map Prod.fst := by
      intro mem
      exact Bool.eq_false_iff.mp (retired ok.1.2 mem) hr
    have left := seen (r := m.site.left) (by simp [Site.replaced])
    have right := seen (r := m.site.right) (by simp [Site.replaced])
    change (m.site.left :: m.site.right :: (bindings rest.rows).map Prod.fst).Nodup
    simp [left,right,separate m.ready h,ih (m.ready.valid h) ok.2]

theorem budget (b : Batch u) (ok : clean b.rows) (x n : Nat)
    (enough : (bindings b.rows).length ≤ n) :
    chase (lookup b.rows) n x = (b.finalMap ok).name x := by
  rw [names,sequential]
  apply transitive _ _ ok _ _ _ rfl (fun _ _ => rfl)
  exact Nat.le_trans (enough_slots _) enough

#print axioms unique
#print axioms budget
end Optimizer.Sir.Execution.Hoist.Batch

namespace Optimizer.Sir.Execution.Hoist
open SSA Dce

namespace Batch

def unchanged (old new : Site) :=
  old.yes == new.yes && old.no == new.no && old.addr == new.addr && old.offset == new.offset &&
    old.left == new.left && old.right == new.right

/-- Recheck a candidate against the latest two heads. Recompute the
    destination since an earlier move may have removed the cached load. -/
def recheck (policy : Policy) (u : FiniteUnit) (old : Site) : Option (Move u) := do
  let m ← if h : (instructions u).all (fun i => !(info i).readsAll) then
      attempt policy u (by simpa [List.all_eq_true,Copies.Explicit] using h) old.pred
    else none
  guard (unchanged old m.site)
  return m

def collect (policy : Policy) (u : FiniteUnit) : List Site → Batch u
  | [] => .done
  | p::ps =>
    match recheck policy u p with
    | none => collect policy u ps
    | some m => .cons m (collect policy m.ready.unit ps)

def snapshot (policy : Policy) (u : FiniteUnit) :=
  (u.keys.filterMap (propose policy u)).filter fun p => p.check u

structure Round (u : FiniteUnit) where
  batch : Batch u
  ok : clean batch.rows
  progress : batch.rows ≠ []

def next (policy : Policy) (u : FiniteUnit) : Option (Round u) :=
  let b := collect policy u (snapshot policy u)
  if h : clean b.rows ∧ b.rows.isEmpty = false then
    some ⟨b,h.1,by simpa using h.2⟩
  else none

def Round.apply {u : FiniteUnit} (r : Round u) := r.batch.flush r.ok

theorem Round.decreases {u : FiniteUnit} (r : Round u) :
    (instructions r.apply).length < (instructions u).length := by
  rw [apply,flush_eq]
  have bound := r.batch.smaller
  have pos := List.length_pos_iff.mpr r.progress
  omega

def optimize (policy : Policy) (u : FiniteUnit) : FiniteUnit :=
  match next policy u with
  | none => u
  | some r => optimize policy r.apply
termination_by (instructions u).length
decreasing_by exact r.decreases

theorem result (policy : Policy) (u : FiniteUnit) (h : Valid u) (four : Bool) :
    let v := optimize policy u
    Valid v ∧ Related (lower four u.code) (lower four v.code) ∧ next policy v = none := by
  induction u using optimize.induct policy with
  | case1 u done =>
    rw [optimize,done]
    exact ⟨h,Related.refl _,done⟩
  | case2 u r step ih =>
    rw [optimize,step]
    obtain ⟨ok,rel⟩ := r.batch.correct r.ok h four
    obtain ⟨valid,tail,final⟩ := ih ok
    exact ⟨valid,rel.trans tail,final⟩

theorem all_inputs {α V : Type} (roots : Roots α) (units : α → FiniteUnit)
    (valid : ∀ a, Valid (units a)) (policies : α → Policy) (four : Bool) (view : Memory → V) :
    Equivalent four view (roots.map fun a => (units a).code)
      (roots.map fun a => (optimize (policies a) (units a)).code) :=
  equivalent_of_units roots _ _ four view (fun a => (result _ _ (valid a) four).2.1)

#print axioms Round.decreases
#print axioms result
#print axioms all_inputs
end Batch
end Optimizer.Sir.Execution.Hoist

namespace Optimizer.Sir.Execution.Hoist.Examples
open SSA Batch

private def policy : Policy := ⟨fun _ => false,fun _ _ => 7⟩

/-- Scan the inner branch first. Both names in its successors will
    refer to a load which the next candidate removes. -/
private def src (change : Bool) : FiniteUnit where
  code := ⟨fun _ => 1, fun _ => false, 0, fun j => match j with
    | 0 => some ⟨[0,1],.load 2 9 0 ::
        (if change then [.store 9 0 1 0 (by decide)] else []),
        .branch 0 ⟨1,[]⟩ ⟨2,[]⟩⟩
    | 1 => some ⟨[],[.load 3 9 0],.branch 1 ⟨3,[]⟩ ⟨4,[]⟩⟩
    | 2 => some ⟨[],[.load 4 9 0,.runtimeEvent 20 [4]],.ret⟩
    | 3 => some ⟨[],[.load 5 9 0,.runtimeEvent 30 [5]],.ret⟩
    | 4 => some ⟨[],[.load 6 9 0,.runtimeEvent 40 [6]],.error 9⟩
    | _ => none⟩
  keys := [1,0,2,3,4]
  covers := by intro i b h; dsimp only at h; split at h <;> simp_all
  valid := by
    refine ⟨⟨_,_,rfl⟩,?_⟩
    intro pc ps k h e m
    simp only [layout] at h
    split at h <;> simp at h
    all_goals rcases h with ⟨rfl,rfl⟩
    all_goals simp [successors] at m
    all_goals rcases m with rfl|rfl <;> exact ⟨_,_,rfl,rfl⟩

private def scan (change : Bool) := collect policy (src change) (snapshot policy (src change))

theorem chain : bindings (scan false).rows = [(5,3),(6,3),(3,2),(4,2)] := by decide

theorem invalidated : bindings (scan true).rows = [(5,3),(6,3),(3,7),(4,7)] := by decide

private theorem cleanScan (change : Bool) : clean (scan change).rows := by cases change <;> decide

theorem argument (change : Bool) :
    let out := (scan change).flush (cleanScan change)
    ((out.code.blocks 3).map fun b => b.instructions.map (fun i => (Dce.info i).uses)) =
      some [[if change then 7 else 2]] := by
  cases change <;> decide

theorem preserved (four change : Bool) :
    let out := (scan change).flush (cleanScan change)
    Valid out ∧ Related (lower four (src change).code) (lower four out.code) := by
  exact (scan change).correct (cleanScan change) (check_iff.mp (by cases change <;> decide)) four

theorem collision :
    let bad := {policy with reserve := fun _ _ => 1}
    (snapshot bad (src true)).map Site.pred = [1] := by decide

theorem host_effect : reuse policy (src false) 9 0 3 [.runtimeEvent 80 [],.load 2 9 0] = none := by
  decide

theorem adjacent : reuse policy (src false) 9 0 3 [.store 9 1 1 0 (by decide), .load 2 9 0] = some 2 := by
  decide

#print axioms chain
#print axioms invalidated
#print axioms argument
#print axioms preserved
#print axioms collision
#print axioms host_effect
#print axioms adjacent
end Optimizer.Sir.Execution.Hoist.Examples
