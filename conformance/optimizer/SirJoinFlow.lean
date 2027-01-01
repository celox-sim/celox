import SirJoinPredicate
import VectorQueue

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

inductive Rhs where
  | reg (r : Nat)
  | imm (payload mask : Nat)
  deriving DecidableEq

def Rhs.uses : Rhs → List Nat
  | .reg r => [r]
  | .imm .. => []

def Rhs.value {w : Nat → Nat} (s : Frame w) : Rhs → Nat
  | .reg r => bits (s.regs r)
  | .imm p _ => p

inductive Key where
  | reg (x : Nat)
  | cmp (x : Nat) (neg : Bool) (rhs : Rhs)
  deriving DecidableEq

def Key.uses : Key → List Nat
  | .reg x => [x]
  | .cmp x _ rhs => x :: rhs.uses

def Key.holds {w : Nat → Nat} (s : Frame w) (f : Bool) : Key → Prop
  | .reg x => Matches f (s.regs x)
  | .cmp x neg rhs => test neg (bits (s.regs x)) (rhs.value s) = f

theorem Key.unique {w : Nat → Nat} {s : Frame w} {k : Key} {p q : Bool}
    (h : k.holds s p) (g : k.holds s q) : p = q := by
  cases k with
  | reg => exact unique_flag h g
  | cmp => exact Eq.trans (Eq.symm h) g

theorem Key.keep {w : Nat → Nat} {s t : Frame w} {k : Key} (h : k.holds s f)
    (same : ∀ i ∈ k.uses, val t i = val s i) : k.holds t f := by
  have eq := fun i m => Typed.Layout.same_reg (same i m)
  cases k with
  | reg r =>
    rw [holds,eq r (List.mem_singleton_self _)]
    exact h
  | cmp x p rhs =>
    rw [holds,eq x List.mem_cons_self]
    have he : rhs.value t = rhs.value s := by
      cases rhs with
      | imm => rfl
      | reg r => rw [Rhs.value,eq r (by simp [uses,Rhs.uses])]; rfl
    rw [he]
    exact h

def operand (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) :=
  canonical l m l.all.length r

def rhs (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) : Rhs :=
  let j := operand l m r
  match lookup l j with
  | some (.imm p k) =>
    if p < 2 ^ u.code.width j then .imm p k else .reg j
  | _ => .reg j

theorem operand_value (snap : l.Snapshot m a s) (ready : a r) :
    a (operand l m r) ∧ bits (s.regs (operand l m r)) = bits (s.regs r) := by
  obtain ⟨use,eq⟩ := canonical_value snap ready l.all.length
  exact ⟨use,Subst.value_congr bits eq.symm⟩

theorem rhs_value (snap : l.Snapshot m a s) (ready : a r) :
    (rhs l m r).value s = bits (s.regs r) := by
  obtain ⟨can,eq⟩ := operand_value snap ready
  rw [← eq,rhs]
  split
  · rename_i p k find
    split
    · rename_i fit
      rw [(evaluated snap can find).2.2]
      simp [Rhs.value, Expr.eval, bits, Expr.word, Sccp.effective]
      split <;> simp [Nat.mod_eq_of_lt fit]
    · rfl
  · rfl

#print axioms Key.unique
#print axioms Key.keep
#print axioms operand_value
#print axioms rhs_value
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {k t : Key}

def predicate (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) : Option Key :=
  match lookup l r with
  | some (.binary op x y) =>
    if m.mark x && m.mark y && u.code.width r == 1 && u.code.width x == u.code.width y then
      (pathKind op.val).map fun neg => .cmp (operand l m x) neg (rhs l m y)
    else none
  | _ => none

theorem predicate_value (snap : l.Snapshot m a s) (ready : a r)
    (h : predicate l m r = some k) :
    Matches f (s.regs r) ↔ k.holds s f := by
  unfold predicate at h
  split at h
  · rename_i op x y found
    simp [-Bool.exists_bool] at h
    obtain ⟨⟨⟨⟨mx,my⟩,one⟩,same⟩,neg,kind,rfl⟩ := h
    obtain ⟨hx,hy,ok⟩ := comparison snap ready found kind same one mx my
    rw [Key.holds, (operand_value snap hx).2, rhs_value snap hy]
    exact ⟨fun h => unique_flag ok h,fun e => e ▸ ok⟩
  · contradiction

def distinct : Rhs → Rhs → Bool
  | .imm p 0, .imm q 0 => pathDiff p q
  | _, _ => false

def deduce (k : Key) (v : Bool) (query : Key) : Option Bool :=
  if query == k then some v else
  match k, query with
  | .cmp x b p, .cmp y c q =>
    if x != y then none
    else if !b && !c && distinct p q && v then some false
    else if p == q && b != c then some (!v)
    else none
  | _, _ => none

theorem different {w : Nat → Nat} {s : Frame w} {p q : Rhs} (h : distinct p q) :
    p.value s ≠ q.value s := by
  unfold distinct at h
  split at h
  · simpa [path_diff,Rhs.value] using h
  · contradiction

theorem deduced {w : Nat → Nat} {s : Frame w} {v : Bool}
    (fact : k.holds s v) (h : deduce k v t = some f) : t.holds s f := by
  unfold deduce at h
  split at h
  · rename_i e
    cases beq_iff_eq.mp e
    cases h
    exact fact
  rename_i unlike
  split at h
  · rename_i x b p y c q
    rw [Key.holds] at fact ⊢
    split at h
    · contradiction
    rename_i e
    simp at e
    subst y
    split at h
    · rename_i rule
      simp at rule
      obtain ⟨⟨⟨rfl,rfl⟩,diff⟩,rfl⟩ := rule
      cases h
      simp [test] at fact
      simp [test,fact,different (s := s) diff]
    split at h
    · rename_i rule
      simp at rule
      obtain ⟨rfl,ne⟩ := rule
      cases h
      rw [← fact]
      cases b <;> cases c <;> simp_all [test]
    · contradiction
  · contradiction

#print axioms predicate_value
#print axioms different
#print axioms deduced
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

abbrev Table := List (Key × Bool)

def Holds {w : Nat → Nat} (t : Table) (s : Frame w) := ∀ p ∈ t, p.1.holds s p.2

variable {k : Key} {t : Table} {v : Bool} {w : Nat → Nat}

def insert (t : Table) (k : Key) (v : Bool) : Option Table :=
  if (k,!v) ∈ t then none
  else if (k,v) ∈ t then some t
  else some ((k,v)::t)

theorem Holds.inserted {s : Frame w} (prior : Holds t s) (hit : k.holds s v) :
    ∃ z, insert t k v = some z ∧ Holds z s := by
  have ok : (k,!v) ∉ t := by
    intro bad
    have e : (!v) = v := Key.unique (prior _ bad) hit
    cases v <;> contradiction
  rw [insert, if_neg ok]
  split
  · exact ⟨_,rfl,prior⟩
  · refine ⟨_,rfl,?_⟩
    rintro p hp
    rcases List.mem_cons.mp hp with rfl | hp
    · exact hit
    · exact prior _ hp

def record (l : Typed.Layout u four) (m : Certificate u four) (t : Table) (cond : Nat) (truth : Bool) :
    Option Table := do
  if !m.mark cond then return t
  let (r,flip) := root l m cond
  let next ← insert t (.reg r) (pathRecord truth flip)
  if four then return next
  match predicate l m r with
  | some k => insert next k (pathPredicate truth flip)
  | none => return next

theorem recorded (snap : l.Snapshot m a s) (ready : a r) (prior : Holds t s)
    (taken : decide ((s.regs r).payload ≠ 0) = v) :
    ∃ z, record l m t r v = some z ∧ Holds z s := by
  by_cases mark : m.mark r
  · have h : Matches v (s.regs r) := ⟨snap.planes _ ready mark,taken⟩
    obtain ⟨use,eq⟩ := resolved (f := v) snap ready
    have matchRoot := eq.mp h
    obtain ⟨next,hit,ok⟩ := prior.inserted (k := .reg (root l m r).1) (v := v ^^ (root l m r).2) matchRoot
    simp only [record,mark,Bool.not_true,Bool.false_eq_true,↓reduceIte,path_record,hit,path_predicate]
    split
    · exact ⟨_,rfl,ok⟩
    split
    · rename_i k found
      exact ok.inserted ((predicate_value snap use found).mp matchRoot)
    · exact ⟨_,rfl,ok⟩
  · exact ⟨_,by simp [record,mark],prior⟩

/- An interned identifier names a position in an append-only list of keys.
The proofs below permit arbitrary allocation order and arbitrary ordering of the
rows. A successful lookup only needs to return a row with the requested id. -/
namespace Compact

abbrev Id := Fin (2^32)
abbrev Rows := List (Id × Bool)

def identify (pool : List Key) (key : Key) : Option Id := do
  let i ← pool.idxOf? key
  if h : i < 2^32 then some ⟨i,h⟩ else none

def pack (pool : List Key) (t : Table) : Rows :=
  t.filterMap fun p => (identify pool p.1).map (·,p.2)

def ValidRows (pool : List Key) (rows : Rows) (s : Frame w) :=
  ∀ p ∈ rows, ∃ k, pool[p.1.val]? = some k ∧ k.holds s p.2

variable {pool : List Key} {rows added : Rows} {s : Frame w} {i : Id}

theorem located (hit : identify pool k = some i) : pool[i.val]? = some k := by
  obtain ⟨j,found,eq⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨bound,atKey,_⟩ := List.idxOf?_eq_some_iff.mp found
  split at eq
  · cases eq
    exact (List.getElem?_eq_getElem bound).trans (congrArg some atKey)
  · contradiction

theorem packed (pool : List Key) (h : Holds t s) : ValidRows pool (pack pool t) s := by
  intro p hp
  obtain ⟨q,inTable,stored⟩ := List.mem_filterMap.mp hp
  obtain ⟨n,hit,rfl⟩ := Option.map_eq_some_iff.mp stored
  exact ⟨q.1,located hit,h q inTable⟩

theorem ValidRows.extend (h : ValidRows pool rows s) (more : List Key) :
    ValidRows (pool ++ more) rows s := by
  intro p hp
  obtain ⟨key,found,ok⟩ := h p hp
  obtain ⟨bound,_⟩ := List.getElem?_eq_some_iff.mp found
  exact ⟨key,by rw [List.getElem?_append_left bound,found],ok⟩

def lookup (rows : Rows) (key : Id) :=
  rows.findSome? fun p => if pathId p.1.val key.val then some p.2 else none

theorem member (hit : lookup rows i = some v) : (i,v) ∈ rows := by
  obtain ⟨⟨j,b⟩,mem,eq⟩ := Typed.Layout.found_some hit
  simp [path_id] at eq
  obtain ⟨same,rfl⟩ := eq
  exact (Fin.ext same : j = i) ▸ mem

/-- Contradictions can discard an unreachable edge only. On a concrete
execution, both the inherited and the new rows hold for the same frame. -/
def clashes (rows added : Rows) :=
  added.any fun p => (lookup rows p.1).any (pathConflict · p.2)

theorem compatible (base : ValidRows pool rows s) (next : ValidRows pool added s) :
    clashes rows added = false := by
  apply Bool.eq_false_iff.mpr
  intro bad
  obtain ⟨p,hp,h⟩ := List.any_eq_true.mp bad
  obtain ⟨key,current,ok⟩ := next p hp
  cases hit : lookup rows p.1 with
  | none => rw [hit] at h; contradiction
  | some b =>
    obtain ⟨prev,prior,old⟩ := base _ (member hit)
    have same : prev = key := Option.some.inj (prior.symm.trans current)
    subst prev
    have eq : b = p.2 := Key.unique old ok
    simp [hit,path_conflict,eq] at h

def search (pool : List Key) (rows added : Rows) (k : Key) : Option Bool :=
  let allRows := added ++ rows
  let direct := (identify pool k).bind (lookup allRows)
  direct.or (allRows.findSome? fun p =>
    pool[p.1.val]?.bind fun key => deduce key p.2 k)

theorem answer (base : ValidRows pool rows s) (next : ValidRows pool added s)
    (h : search pool rows added k = some v) : k.holds s v := by
  have both : ValidRows pool (added ++ rows) s := by
    intro p hp
    exact (List.mem_append.mp hp).elim (next p) (base p)
  change ((identify pool k).bind (lookup (added ++ rows))).or _ = _ at h
  cases hit : (identify pool k).bind (lookup (added ++ rows)) with
  | some b =>
    rw [hit] at h
    cases h
    obtain ⟨n,id,read⟩ := Option.bind_eq_some_iff.mp hit
    obtain ⟨key,found,ok⟩ := both _ (member read)
    have same : key = k := Option.some.inj (found.symm.trans (located id))
    exact same ▸ ok
  | none =>
    rw [hit] at h
    obtain ⟨p,hp,d⟩ := Typed.Layout.found_some h
    obtain ⟨key,found,ok⟩ := both p hp
    rw [found] at d
    exact deduced ok d

end Compact

def find (t : Table) (k : Key) :=
  let keys := t.map Prod.fst
  Compact.search keys (Compact.pack keys t) [] k

theorem Holds.found {s : Frame w} (prior : Holds t s) (h : find t k = some v) : k.holds s v :=
  Compact.answer (Compact.packed _ prior) (by simp [Compact.ValidRows]) h

def query (l : Typed.Layout u four) (m : Certificate u four) (t : Table) (cond : Nat) : Option Bool :=
  let (r,flip) := root l m cond
  match find t (.reg r) with
  | some v => some (pathRead v flip)
  | none =>
    if four then none else do
      let k ← predicate l m r
      let v ← find t k
      return pathQuery v flip

theorem queried (snap : l.Snapshot m a s) (ready : a r) (prior : Holds t s)
    (hit : query l m t r = some v) : Matches v (s.regs r) := by
  obtain ⟨use,eq⟩ := resolved (f := v) snap ready
  apply eq.mpr
  simp only [query,path_read,path_query] at hit
  split at hit
  · rename_i p found
    cases hit
    rw [Bool.xor_assoc,Bool.xor_self,Bool.xor_false]
    exact prior.found found
  · split at hit
    · contradiction
    simp only [Option.bind_eq_bind,Option.bind_eq_some_iff,Option.pure_def,Option.some.injEq] at hit
    obtain ⟨k,hk,p,found,rfl⟩ := hit
    rw [Bool.xor_assoc,Bool.xor_self,Bool.xor_false]
    exact (predicate_value snap use hk).mpr (prior.found found)

#print axioms Holds.inserted
#print axioms recorded
#print axioms Compact.located
#print axioms Compact.packed
#print axioms Compact.ValidRows.extend
#print axioms Compact.member
#print axioms Compact.compatible
#print axioms Compact.answer
#print axioms Holds.found
#print axioms queried
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {i j : Nat} {b : Block u.code.width} {e : Edge} {t : Frame u.code.width}

inductive Trigger where
  | jump
  | branch (cond : Nat) (truth : Bool)
  | unsupported
  deriving DecidableEq

abbrev Arc := Nat × Trigger

def routes (i : Nat) : Terminator → List (Edge × Arc)
  | .jump e => [(e,i,.jump)]
  | .branch c yes no => [(yes,i,.branch c true), (no,i,.branch c false)]
  | k => (successors k).map fun e => (e,i,.unsupported)

def incoming (u : FiniteUnit) (j : Nat) : List Arc :=
  u.rows fun i b => (((routes i b.term).filter fun p => p.1.target == j).map Prod.snd)

theorem route_list (i : Nat) (k : Terminator) :
    (routes i k).map Prod.fst = successors k := by
  cases k <;> simp [routes, successors, Function.comp_def]

theorem incoming_mem {p : Arc} (hb : u.code.blocks i = some b)
    (hr : (e,p) ∈ routes i b.term) : p ∈ incoming u e.target := by
  exact FiniteUnit.mem_rows.mpr ⟨i,b,hb,List.mem_map.mpr
    ⟨(e,p), List.mem_filter.mpr ⟨hr, beq_self_eq_true _⟩, rfl⟩⟩

theorem incoming_source {p : Arc} (h : p ∈ incoming u j) :
    ∃ b e, u.code.blocks p.1 = some b ∧ e.target = j ∧ (e,p) ∈ routes p.1 b.term := by
  obtain ⟨pc,b,hb,mem⟩ := FiniteUnit.mem_rows.mp h
  obtain ⟨⟨e,z⟩,m,rfl⟩ := List.mem_map.mp mem
  obtain ⟨r,t⟩ := List.mem_filter.mp m
  have i : z.1 = pc := by
    generalize b.term = k at r
    cases k <;> simp [routes, Prod.mk.injEq] at r <;> grind
  exact ⟨b,e, by simpa only [i] using hb, beq_iff_eq.mp t, by rw [i]; exact r⟩

def Satisfied {w : Nat → Nat} (s : Frame w) (k : Terminator) : Trigger → Prop
  | .branch c v => c ∈ termUses k ∧ decide ((s.regs c).payload ≠ 0) = v
  | _ => True

theorem chosen {w : Nat → Nat} {s : Frame w} {k : Terminator} (i : Nat)
    (hit : choose k s = .inl e) :
    ∃ f, (e,i,f) ∈ routes i k ∧ Satisfied s k f := by
  have h := choose_mem hit
  cases k with
  | jump z => cases hit; exact ⟨.jump,List.mem_cons_self,trivial⟩
  | branch c yes no =>
    simp only [choose, Sum.inl.injEq] at hit
    subst e
    have use : c ∈ termUses (.branch c yes no) := List.mem_append_left _ List.mem_cons_self
    split
    · rename_i empty
      exact ⟨.branch c false, List.mem_cons_of_mem _ List.mem_cons_self, use, by simp [empty]⟩
    · rename_i full
      exact ⟨.branch c true, List.mem_cons_self, use, decide_eq_true full⟩
  | _ => exact ⟨.unsupported,List.mem_map.mpr ⟨_,h,rfl⟩,trivial⟩

#print axioms route_list
#print axioms incoming_mem
#print axioms incoming_source
#print axioms chosen
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {i j : Nat} {b : Block u.code.width} {e : Edge} {t : Frame u.code.width}
variable {data : Nat → Table} {p : Arc} {xs : Code u.code.width} {z : Table}

def prune (u : FiniteUnit) (j : Nat) (t : Table) :=
  t.filter fun a => a.1.uses.all (fun r => pathSurvives (decide (r ∈ owned u j)))

def At (u : FiniteUnit) (four : Bool) (i : Nat) (z : Table) (s : Frame u.code.width) :=
  ∀ b, u.code.blocks i = some b → ∀ xs, xs <+: b.instructions →
    Holds z (body four u.code.signed xs s).2.1

def Sound (u : FiniteUnit) (four : Bool) (data : Nat → Table) :=
  ∀ i s, Entered u four i s → At u four i (data i) s

theorem At.subset (atBlock : At u four i z s) {z' : Table} (sub : z' ⊆ z) :
    At u four i z' s :=
  fun b hb xs pre a mem => atBlock b hb xs pre a (sub mem)

theorem arrive (read : Copies.Explicit u) (hb : u.code.blocks i = some b)
    {args : List Nat} (tr : transfer s b.params args s = some t) (prior : Holds z s) :
    At u four i (prune u i z) t := by
  intro b' hb' xs pre p hit
  cases hb'.symm.trans hb
  simp only [prune, List.mem_filter, List.all_eq_true, path_survives, Bool.not_eq_true',
    decide_eq_false_iff_not, at_block hb, decls, List.mem_append, not_or] at hit
  apply Key.keep (prior p hit.1)
  intro r hr
  obtain ⟨left,right⟩ := hit.2 r hr
  have sub := pre.subset.trans (FiniteUnit.rows_subset hb (fun _ b => b.instructions))
  have keep : r ∉ written xs := fun mem => right ((pre.sublist.filterMap _).subset mem)
  refine Eq.trans ?_ (Subst.transfer_keeps left tr)
  exact congrArg (Value.mk _) (preserves_reg (fun a ma => read a (sub ma)) keep)

def extend (l : Typed.Layout u four) (m : Certificate u four) (d : Nat → Table) (p : Arc) :=
  match p.2 with
  | .jump => some (d p.1)
  | .branch c v => record l m (d p.1) c v
  | .unsupported => some []

def onEdge (l : Typed.Layout u four) (m : Certificate u four) (d : Nat → Table) (j : Nat) (p : Arc) :=
  (extend l m d p).map (prune u j)

theorem along (l : Typed.Layout u four) (m : Certificate u four) (h : Valid u) (read : Copies.Explicit u)
    (ok : Sound u four data) (visit : Entered u four i s) (step : Took u four i s e t) :
    ∃ p ∈ incoming u e.target, p.1 = i ∧
      ∃ z, onEdge l m data e.target p = some z ∧ At u four e.target z t := by
  obtain ⟨f,route,taken⟩ := chosen i step.choice
  refine ⟨(i,f),incoming_mem step.found route,rfl,?_⟩
  have pre : step.src.instructions <+: step.src.instructions := ⟨[],List.append_nil _⟩
  have prior := ok i s visit _ step.found _ pre
  have post : ∃ z, extend l m data (i,f) = some z ∧
      Holds z (body four u.code.signed step.src.instructions s).2.1 := by
    cases f with
    | jump => exact ⟨_,rfl,prior⟩
    | unsupported => exact ⟨[],rfl,by simp [Holds]⟩
    | branch c v =>
      have snap := l.snapshot m h read visit step.found pre step.done
      exact recorded snap ((h.uses _ _ step.found).terminal c taken.1) prior taken.2
  obtain ⟨z,he,known⟩ := post
  exact ⟨_,by rw [onEdge,he]; rfl,arrive read step.target step.move known⟩

#print axioms At.subset
#print axioms arrive
#print axioms along
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {i j : Nat} {b : Block u.code.width} {e : Edge} {t : Frame u.code.width}
variable {data : Nat → Table} {p : Arc} {xs : Code u.code.width} {z : Table}

abbrev Data := Nat → Table
abbrev Fact := Key × Bool

def meet : Option Table → Option Table → Option Table
  | none, b => b
  | a, none => a
  | some x, some y => some (x.filter fun p => decide (p ∈ y))

def intersect (incoming : List (Option Table)) := incoming.foldr meet none

def offer (l : Typed.Layout u four) (m : Certificate u four) (d : Data) (j : Nat) :=
  if pathEntry j u.code.entry then some []
  else intersect ((incoming u j).map (onEdge l m d j))

def update (l : Typed.Layout u four) (m : Certificate u four) (d : Data) (j : Nat) : Table :=
  (offer l m d j).getD (d j)

def Allows (x : Option Table) (p : Fact) := ∀ z, x = some z → p ∈ z

theorem meet_allows (x y : Option Table) (p : Fact) :
    Allows (meet x y) p ↔ Allows x p ∧ Allows y p := by
  cases x <;> cases y <;> simp [Allows,meet]

theorem intersect_allows (xs : List (Option Table)) (p : Fact) :
    Allows (intersect xs) p ↔ ∀ x ∈ xs, Allows x p := by
  induction xs with
  | nil => simp [intersect,Allows]
  | cons x xs ih =>
    change Allows (meet x (intersect xs)) p ↔ _
    rw [meet_allows,ih,List.forall_mem_cons]

theorem includes {v : Fact} (h : Allows (offer l m data j) v) (mem : p ∈ incoming u j)
    (hit : onEdge l m data j p = some z) : v ∈ z := by
  unfold offer at h
  split at h
  · exact (List.not_mem_nil (h _ rfl)).elim
  · exact (intersect_allows _ _).mp h _ (List.mem_map_of_mem mem) z hit

theorem updated (l : Typed.Layout u four) (m : Certificate u four) (h : Valid u) (read : Copies.Explicit u)
    (ok : Sound u four data) : Sound u four (update l m data) := by
  intro i s visit
  unfold update
  cases he : offer l m data i with
  | none => exact ok i s visit
  | some z =>
    change At u four i z s
    cases visit with
    | start =>
      simp [offer,path_entry] at he
      subst z
      simp [At,Holds]
    | step before step =>
      obtain ⟨p,mem,_,facts,hit,result⟩ := along l m h read ok before step
      exact result.subset fun _ m => includes (by rw [he]; simpa [Allows]) mem hit

theorem put_sound (l : Typed.Layout u four) (m : Certificate u four) (h : Valid u) (read : Copies.Explicit u)
    (ok : Sound u four data) (j : Nat) : Sound u four (VectorQueue.put (update l m) data j) := by
  intro i s visit
  rw [VectorQueue.put]
  split
  · subst j; exact updated l m h read ok i s visit
  · exact ok i s visit

def run (l : Typed.Layout u four) (m : Certificate u four) (visits : List Nat) : Data :=
  visits.foldl (VectorQueue.put (update l m)) (fun _ => [])

theorem safe (l : Typed.Layout u four) (m : Certificate u four) (h : Valid u) (read : Copies.Explicit u)
    (visits : List Nat) : Sound u four (run l m visits) := by
  have ok : Sound u four (fun _ => []) := by simp [Sound,At,Holds]
  unfold run
  generalize (fun _ : Nat => ([] : Table)) = d at ok ⊢
  induction visits generalizing d with
  | nil => exact ok
  | cons j vs ih => exact ih _ (put_sound l m h read ok j)

#print axioms meet_allows
#print axioms intersect_allows
#print axioms includes
#print axioms updated
#print axioms put_sound
#print axioms safe
end Optimizer.Sir.Execution.Join

namespace Optimizer.Sir.Execution.Join
open SSA Dce Typed Plane Projected Predicate
variable {u : FiniteUnit} {four : Bool} {s : Frame u.code.width} {a : SSA.Set}
    {l : Typed.Layout u four} {m : Certificate u four} {r x y n : Nat} {f inv : Bool}

variable {x y extra : Table} {α β : Option Table} {k : Key} {v : Bool}

/-- A stronger input can expose a contradiction. On a remaining edge,
    its new facts come from the edge itself or from the stronger input. -/
def Growth (extra : Table) (α β : Option Table) : Prop :=
  ∀ y, β = some y → ∃ x, α = some x ∧ x ⊆ y ∧ y ⊆ x ++ extra

theorem simple (sub : x ⊆ y) (upper : y ⊆ x ++ extra) :
    Growth extra (some x) (some y) := by
  rintro _ h
  cases h
  exact ⟨_,rfl,sub,upper⟩

theorem monotone_insert (sub : x ⊆ y) (upper : y ⊆ x ++ extra) (k : Key) (v : Bool) :
    Growth extra (insert x k v) (insert y k v) := by
  by_cases bad : (k,!v) ∈ y
  · simp [Growth,insert,bad]
  have good : (k,!v) ∉ x := fun m => bad (sub m)
  rw [insert,insert,if_neg bad,if_neg good]
  by_cases yes : (k,v) ∈ x
  · rw [if_pos yes,if_pos (sub yes)]
    exact simple sub upper
  rw [if_neg yes]
  have fresh : x ++ extra ⊆ ((k,v)::x) ++ extra :=
    fun _ m => List.mem_cons_of_mem _ m
  split
  · rename_i hit
    exact simple (List.cons_subset.mpr ⟨hit,sub⟩) (upper.trans fresh)
  · exact simple (List.cons_subset_cons _ sub)
      (List.cons_subset_cons _ upper)

theorem Growth.add (h : Growth extra α β) (k : Key) (v : Bool) :
    Growth extra (α.bind (fun t => insert t k v)) (β.bind (fun t => insert t k v)) := by
  intro y hit
  obtain ⟨z,hz,e⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨x,hx,sub,upper⟩ := h z hz
  rw [hx]
  exact monotone_insert sub upper k v y e

theorem monotone_record (l : Typed.Layout u four) (m : Certificate u four) (r : Nat) (v : Bool)
    (sub : x ⊆ y) (upper : y ⊆ x ++ extra) : Growth extra (record l m x r v) (record l m y r v) := by
  simp only [record,Option.bind_eq_bind,Option.pure_def]
  split
  · exact simple sub upper
  have h := monotone_insert sub upper (.reg (root l m r).1) (pathRecord v (root l m r).2)
  by_cases mode : four
  · simpa [mode] using h
  simp [mode]
  cases hp : predicate l m (root l m r).1 with
  | none => simpa using h
  | some k => exact h.add k _

theorem Growth.pruned (h : Growth extra α β) (u : FiniteUnit) (j : Nat) :
    Growth extra (α.map (prune u j)) (β.map (prune u j)) := by
  intro y hit
  obtain ⟨z,hz,rfl⟩ := Option.map_eq_some_iff.mp hit
  obtain ⟨x,hx,sub,upper⟩ := h z hz
  refine ⟨_,by rw [hx]; rfl,?_,?_⟩
  · intro p mem
    obtain ⟨m,keep⟩ := List.mem_filter.mp mem
    exact List.mem_filter.mpr ⟨sub m,keep⟩
  · intro p mem
    obtain ⟨m,keep⟩ := List.mem_filter.mp mem
    exact List.mem_append.mpr ((List.mem_append.mp (upper m)).imp_left
      (fun e => List.mem_filter.mpr ⟨e,keep⟩))

theorem monotone_edge (l : Typed.Layout u four) (m : Certificate u four) {a b : Data} (j : Nat) (p : Arc)
    (sub : a p.1 ⊆ b p.1) :
    Growth (b p.1) (onEdge l m a j p) (onEdge l m b j p) := by
  apply Growth.pruned
  have upper : b p.1 ⊆ a p.1 ++ b p.1 := fun _ h => List.mem_append_right _ h
  unfold extend
  cases p.2 with
  | jump => exact simple sub upper
  | branch c v => exact monotone_record l m c v sub upper
  | unsupported => exact simple (List.Subset.refl _) (List.nil_subset _)

#print axioms monotone_insert
#print axioms Growth.add
#print axioms monotone_record
#print axioms Growth.pruned
#print axioms monotone_edge
end Optimizer.Sir.Execution.Join
