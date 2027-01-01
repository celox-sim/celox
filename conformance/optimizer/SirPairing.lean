import SirReadDiamond

/- Zip the two argument lists. A merged join provides the destinations,
   otherwise consume one free register precisely for unequal sources. -/
namespace Optimizer.Sir.Execution.Diamond
open SSA Dce
variable {w : Nat → Nat} {ds xs ys names : List Nat} {f : Bool} {c : Nat}

def makeChoice (w : Nat → Nat) (store : Bool) (x y d : Nat) : Option (Choice w) :=
  let l := (Projected.ifOperands store x y).1
  let r := (Projected.ifOperands store x y).2
  if size : w l = w d ∧ w r = w d then some ⟨l,r,d,size.1,size.2⟩ else none

def resultName (merge : Bool) (d x y : Nat) (names : List Nat) :=
  if merge then some (d,names)
  else if x = y then some (x,names)
  else names.head?.map fun v => (v,names.tail)

def choosePairs (w : Nat → Nat) (store merge : Bool) :
    List Nat → List Nat → List Nat → List Nat → Option (List (Choice w))
  | [], [], [], [] => some []
  | d::ds, x::xs, y::ys, names => do
    let (out, rest) ← resultName merge d x y names
    let a ← makeChoice w store x y out
    let b ← choosePairs w store merge ds xs ys rest
    return a::b
  | _, _, _, _ => none

structure Pairing (merge : Bool) (ds xs ys names : List Nat) (a : List (Choice w)) : Prop where
  left : srcs true a = xs
  right : srcs false a = ys
  merged : merge → outs a = ds
  fresh : ¬merge → ∀ c, written (selectAll c a) = names
  extra : merge → names = []

private theorem choice_eq {x y d : Nat} {b : Choice w} (store : Bool)
    (hit : makeChoice w store x y d = some b) :
    b.yes = x ∧ b.no = y ∧ b.out = d := by
  have eq : Projected.ifOperands store x y = (x,y) := by
    cases store
    · exact Projected.if_arguments ..
    · exact Projected.if_values ..
  unfold makeChoice at hit
  simp only [eq] at hit
  split at hit
  · cases hit; exact ⟨rfl,rfl,rfl⟩
  · contradiction

theorem pairing {store merge : Bool} {a : List (Choice w)}
    (hit : choosePairs w store merge ds xs ys names = some a) :
    Pairing merge ds xs ys names a := by
  induction ds generalizing xs ys names a with
  | nil =>
    cases xs <;> cases ys <;> cases names <;> cases hit
    exact ⟨rfl,rfl,fun _ => rfl,fun _ _ => rfl,fun _ => rfl⟩
  | cons d ds ih =>
    cases xs with
    | nil => contradiction
    | cons x xs =>
      cases ys with
      | nil => contradiction
      | cons y ys =>
        rw [choosePairs] at hit
        simp only [Option.bind_eq_bind,Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at hit
        obtain ⟨⟨out,rest⟩, dst, b, first, tail, later, rfl⟩ := hit
        unfold resultName at dst
        have ok := ih later
        obtain ⟨l,r,v⟩ := choice_eq store first
        refine ⟨congr (congrArg List.cons l) ok.left, congr (congrArg List.cons r) ok.right,
          ?_, ?_, ?_⟩
        · intro m
          rw [if_pos m] at dst
          cases dst
          exact congr (congrArg List.cons v) (ok.merged m)
        · intro m c
          rw [if_neg m] at dst
          change written (b.emit c ++ selectAll c tail) = _
          rw [written_append,ok.fresh m]
          split at dst
          · rename_i same
            cases dst
            have eq : b.yes = b.no := l.trans (same.trans r.symm)
            rw [Choice.emit,if_pos eq,if_pos (v.trans l.symm)]
            rfl
          · rename_i ne
            cases names with
            | nil => contradiction
            | cons n ns =>
              cases dst
              rw [Choice.emit,if_neg (show b.yes ≠ b.no by rw [l,r]; exact ne)]
              exact congrArg (fun i => i::ns) v
        · intro m
          rw [if_pos m] at dst
          cases dst
          exact ok.extra m

#print axioms pairing
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open Schedule Projected
variable {w : Nat → Nat}

structure WriteRow (w : Nat → Nat) where
  addr : Nat
  offset : Nat
  bits : Nat
  src : Nat
  fit : bits ≤ w src

namespace WriteRow
def key (x : WriteRow w) := (x.addr,x.offset,x.bits)
def code (x : WriteRow w) : Instruction w := .store x.addr x.offset x.bits x.src x.fit

/-- A plain constant-offset store has empty trigger and capture lists.
    Other forms have separate constructors or opaque effects. -/
def get : Instruction w → Option (WriteRow w)
  | .store a k n x h => if ifPlain false true true then some ⟨a,k,n,x,h⟩ else none
  | _ => none

def rows (xs : Code w) := xs.filterMap get

theorem render (xs : Code w) : (rows xs).map code = stores xs := by
  induction xs with
  | nil => rfl
  | cons i xs ih =>
    unfold rows stores at *
    rw [List.filterMap_cons, List.filter_cons]
    cases i <;> first | exact ih | exact congrArg (_ :: ·) ih

def reject (xs ys : List (WriteRow w)) (alias : Bool) :=
  ifReject xs.length ys.length
    ((xs.zip ys).any fun (x,y) => ifConflict x.key y.key (w x.src) (w y.src)) alias

theorem compatible {xs ys : List (WriteRow w)} {alias : Bool} (ok : reject xs ys alias = false) :
    alias = false ∧ xs.map key = ys.map key ∧
      xs.map (fun x => w x.src) = ys.map (fun y => w y.src) := by
  simp only [reject, if_reject, Bool.or_eq_false_iff, bne_eq_false_iff_eq] at ok
  refine ⟨ok.2, ?_⟩
  obtain ⟨⟨len,each⟩,_⟩ := ok
  induction xs generalizing ys with
  | nil => cases ys <;> first | exact ⟨rfl,rfl⟩ | contradiction
  | cons x xs ih =>
    cases ys with
    | nil => contradiction
    | cons y ys =>
      simp only [List.zip_cons_cons,List.any_cons,if_conflict,Bool.or_eq_false_iff,
        bne_eq_false_iff_eq] at each
      obtain ⟨same,rest⟩ := each
      obtain ⟨addr,size⟩ := ih (Nat.succ.inj len) rest
      simp [same.1,same.2,addr,size]

#print axioms render
#print axioms compatible
end WriteRow
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA Schedule
variable {w : Nat → Nat} {xs ys : List (WriteRow w)} {cs : List (Choice w)}
  {ds : List (Deposit w)} {l r : Code w} {temps : List Nat}

def assemble : List (WriteRow w) → List (Choice w) → Option (List (Deposit w))
  | [], [] => some []
  | x::xs, c::cs => if fit : x.bits ≤ w c.out then
      (assemble xs cs).map (⟨x.addr,x.offset,x.bits,c,fit⟩ :: ·)
    else none
  | _,_ => none

theorem assembled (ok : assemble xs cs = some ds)
    (left : srcs true cs = xs.map WriteRow.src) (right : srcs false cs = ys.map WriteRow.src)
    (same : xs.map WriteRow.key = ys.map WriteRow.key) :
    ds.map Deposit.pair = cs ∧ before true ds = xs.map WriteRow.code ∧
      before false ds = ys.map WriteRow.code := by
  induction xs generalizing ys cs ds with
  | nil =>
    cases ys <;> cases cs <;> cases ok <;> first | contradiction | exact ⟨rfl,rfl,rfl⟩
  | cons x xs ih =>
    cases cs with
    | nil => contradiction
    | cons c cs =>
      cases ys with
      | nil => contradiction
      | cons y ys =>
        rw [assemble] at ok
        split at ok
        · obtain ⟨tail,hit,rfl⟩ := Option.map_eq_some_iff.mp ok
          obtain ⟨l,ls⟩ := List.cons.inj left
          obtain ⟨r,rs⟩ := List.cons.inj right
          obtain ⟨eq,keys⟩ := List.cons.inj same
          obtain ⟨ps,a,b⟩ := ih hit ls rs keys
          obtain ⟨addr,k,n⟩ := Prod.mk.inj eq |>.imp_right Prod.mk.inj
          refine ⟨congrArg (_ :: ·) ps, congr (congrArg List.cons ?_) a, congr (congrArg List.cons ?_) b⟩
          · simp only [Deposit.src, WriteRow.code, l]
          · simp only [Deposit.src, WriteRow.code, r, addr,k,n]
        · contradiction

def overlap (l r : Code w) :=
  [l,r].any fun xs => (stores xs).any fun i => (compute xs).any fun j => !memory i j

def buildStores (l r : Code w) (temps : List Nat) : Option (List (Deposit w)) := do
  let xs := WriteRow.rows l
  let ys := WriteRow.rows r
  if WriteRow.reject xs ys (overlap l r) then none
  else
    let left := xs.map WriteRow.src
    let cs ← choosePairs w true false left left (ys.map WriteRow.src) temps
    assemble xs cs

theorem publish_defs (c : Nat) (ds : List (Deposit w)) :
    written (publish c ds) = written (selectAll c (ds.map Deposit.pair)) := by
  induction ds with
  | nil => rfl
  | cons d ds ih =>
    change written ((d.pair.emit c ++ [_]) ++ publish c ds) =
      written (d.pair.emit c ++ selectAll c (ds.map Deposit.pair))
    rw [written_append, written_append, written_append, ih]
    simp [written, Dce.info, Dce.effect]

theorem build_stores (hit : buildStores l r temps = some ds) :
    overlap l r = false ∧ stores l = before true ds ∧ stores r = before false ds ∧
      ∀ c, written (publish c ds) = temps := by
  unfold buildStores at hit
  dsimp only at hit
  split at hit
  · contradiction
  rename_i ok
  obtain ⟨clear,keys,_⟩ := WriteRow.compatible (Bool.eq_false_iff.mpr ok)
  obtain ⟨cs,chosen,done⟩ := Option.bind_eq_some_iff.mp hit
  have values := pairing chosen
  obtain ⟨ps,a,b⟩ := assembled done values.left values.right keys
  exact ⟨clear, ((a.trans (WriteRow.render _))).symm, (b.trans (WriteRow.render _)).symm,
    fun c => by rw [publish_defs,ps,values.fresh (by decide)]⟩

#print axioms assembled
#print axioms publish_defs
#print axioms build_stores
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond.Fork
open SSA Dce Schedule
variable {u : FiniteUnit} (p : Fork u) {r : Nat}

def base := scope u p.pc p.head

theorem control (h : Valid u) : p.base p.cond := by
  apply (h.uses _ _ p.found).terminal
  rw [p.branch]
  exact List.mem_append_left _ List.mem_cons_self

theorem origin (f : Bool) (m : r ∈ written (p.arm f)) :
    (p.edge f).target ≠ p.join ∧ r ∈ owned u (p.edge f).target := by
  have rule : ∀ {e xs args}, Arm u p.join e xs args → r ∈ written xs →
      e.target ≠ p.join ∧ r ∈ owned u e.target := by
    rintro e xs args arm mem
    cases arm with
    | direct => contradiction
    | via ne found => exact ⟨ne, by rw [at_block found]; exact mem⟩
  exact rule (p.shapes f) m

theorem old (f : Bool) (m : after p.base (p.arm f) r) : r ∈ sites u := by
  rcases m with ((arg | prev) | row) | tmp
  · apply Site.owned_mem (i := p.pc)
    rw [at_block p.found]; exact List.mem_append_left _ arg
  · obtain ⟨_,_,_,mem⟩ := prior_iff.mp prev
    exact Site.owned_mem mem
  · apply Site.owned_mem (i := p.pc)
    rw [at_block p.found]; exact List.mem_append_right _ row
  · exact Site.owned_mem (p.origin f tmp).2

theorem leads {i j : Nat} (notEntry : j ≠ u.code.entry)
    (each : ∀ q, j ∈ edges u q → q = i ∨ dominates u i q) : dominates u i j := by
  intro xs path
  cases path with
  | start => exact (notEntry rfl).elim
  | step pre e => exact List.mem_cons.mpr ((each _ e).imp Eq.symm (fun d => d _ pre))

theorem dom (f : Bool) (ne : (p.edge f).target ≠ p.join) :
    dominates u p.pc (p.edge f).target :=
  leads (p.away f).2 fun _ e => .inl (p.enters f ne e)

theorem outside (h : Valid u) (f : Bool) (m : r ∈ written (p.arm f)) : ¬p.base r := by
  obtain ⟨ne,own⟩ := p.origin f m
  have dom := p.dom f ne
  have earlier : ∀ b, u.code.blocks (p.edge f).target = some b → ¬p.base r := by
    intro b found use
    have prev := h.earlier p.found found dom use
    obtain ⟨_,other,_,mem⟩ := prior_iff.mp prev
    exact other (h.owner mem own)
  obtain ⟨_,found⟩ := (located (edge_in p.found (p.hits f))).2
  exact earlier _ found

theorem join_fresh (h : Valid u) (merge : p.merge) (arg : r ∈ p.tail.params) (f : Bool) :
    ¬after p.base (p.arm f) r := by
  have mem : r ∈ owned u p.join := by rw [at_block p.joined]; exact List.mem_append_left _ arg
  have dom : dominates u p.pc p.join := by
    apply leads p.notEntry.symm
    intro i e
    rcases p.only merge e with eq | ⟨ne,g,rfl⟩
    · exact .inl eq
    · exact .inr (p.dom g ne)
  rintro (old | tmp)
  · exact h.fresh_params p.joined (h.earlier p.found p.joined dom old) arg
  · obtain ⟨ne,hit⟩ := p.origin f tmp
    exact ne (h.owner hit mem)

theorem pair (h : Valid u) (moves : ∀ f i, i ∈ p.arm f → movable i)
    (dis : overlap (p.arm true) (p.arm false) = false) :
    Pair p.base (p.arm true) (p.arm false) := by
  have ok (f : Bool) : Simple (p.arm f) := by
    refine ⟨moves f, ?_⟩
    intro i mi j mj
    apply Classical.byContradiction
    intro bad
    have member : p.arm f ∈ [p.arm true,p.arm false] := by cases f <;> simp
    have hit : overlap (p.arm true) (p.arm false) := List.any_eq_true.mpr
      ⟨_,member,List.any_eq_true.mpr ⟨_,mi,List.any_eq_true.mpr ⟨_,mj, by simp [bad]⟩⟩⟩
    rw [dis] at hit; contradiction
  exact ⟨ok _,ok _,fun _ => p.outside h true,fun _ => p.outside h false,
    fun _ l r => p.diff (h.owner (p.origin true l).2 (p.origin false r).2)⟩

#print axioms control
#print axioms outside
#print axioms join_fresh
#print axioms pair
end Optimizer.Sir.Execution.Diamond.Fork

namespace Optimizer.Sir.Execution.Diamond
open SSA
variable {w : Nat → Nat} {c r : Nat} {xs : List (Choice w)} {ds : List (Deposit w)}

theorem Choice.sub (x : Choice w) (m : r ∈ written (x.emit c)) : r = x.out := by
  unfold emit at m
  split at m
  · split at m
    · contradiction
    · exact List.mem_singleton.mp m
  · exact List.mem_singleton.mp m

theorem Choice.name (x : Choice w) (c : Nat) :
    x.out = x.yes ∨ x.out ∈ written (x.emit c) := by
  by_cases eq : x.out = x.yes
  · exact .inl eq
  · right
    unfold emit
    split <;> exact List.mem_cons_self

theorem chosen_mem {x : Choice w} (m : x ∈ xs) (hit : r ∈ written (x.emit c)) :
    r ∈ written (selectAll c xs) := by
  rw [selectAll,written,List.filterMap_flatMap]
  exact List.mem_flatMap.mpr ⟨_,m,hit⟩

theorem select_sub : written (selectAll c xs) ⊆ outs xs := by
  intro r m
  rw [selectAll,written,List.filterMap_flatMap] at m
  obtain ⟨x,mem,hit⟩ := List.mem_flatMap.mp m
  rw [x.sub hit]
  exact List.mem_map_of_mem mem

theorem emitted_names : written (publish c ds) =
    ds.flatMap (fun d => written (d.pair.emit c)) := by
  rw [publish_defs,selectAll,written,List.filterMap_flatMap,List.flatMap_map]
  rfl

theorem later (good : (outs xs).Nodup ∨
    ((written (selectAll c xs)).Nodup ∧
      ∀ x ∈ xs, x.yes ∉ written (selectAll c xs))) :
    xs.Pairwise fun x y => x.out ∉ written (y.emit c) := by
  induction xs with
  | nil => exact .nil
  | cons x xs ih =>
    have names : outs (x::xs) = x.out :: outs xs := rfl
    have code : written (selectAll c (x::xs)) =
        written (x.emit c) ++ written (selectAll c xs) := written_append _ _
    rw [names, code, List.nodup_cons, List.nodup_append] at good
    apply List.pairwise_cons.mpr
    rcases good with ⟨first,rest⟩ | ⟨⟨_,rest,ne⟩,off⟩
    · exact ⟨fun _ m hit => first (select_sub (chosen_mem m hit)), ih (.inl rest)⟩
    · refine ⟨?_,ih (.inr ⟨rest, fun y my hit =>
        off _ (List.mem_cons_of_mem _ my) (List.mem_append_right _ hit)⟩)⟩
      intro y my hit
      have last := chosen_mem my hit
      rcases x.name c with eq | mem
      · rw [eq] at last
        exact off x List.mem_cons_self (List.mem_append_right _ last)
      · exact ne _ mem _ last rfl

#print axioms Choice.name
#print axioms select_sub
#print axioms emitted_names
#print axioms later
end Optimizer.Sir.Execution.Diamond
