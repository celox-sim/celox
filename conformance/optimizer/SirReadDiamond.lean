import SirAllocation
import SirJumps

namespace Optimizer.Sir.Execution.Diamond.Site
open SSA
variable {u : FiniteUnit} {four : Bool} (p : Site u four)

def both := compute p.plan.yes ++ compute p.plan.no

theorem present {r : Nat} (f : Bool) (m : after (scope u p.pc p.head) (p.plan.arm f) r) :
    after (scope u p.pc p.head) p.both r := by
  unfold both
  simp only [after,written_append,filter_written,List.mem_append]
  cases f
  · exact m.imp_right Or.inr
  · exact m.imp_right Or.inl

theorem pair_inputs (h : Valid u) :
    let a := after (scope u p.pc p.head) p.both
    (∀ x ∈ p.plan.args, a x.yes ∧ a x.no) ∧
      ∀ d ∈ p.plan.writes, a d.pair.yes ∧ a d.pair.no := by
  have inputs (f : Bool) (x) (m : x ∈ p.plan.args) := p.present f
    ((p.mapping f).defined (p.arm_scope h f).uses (by
      intro x hx
      exact (p.arm_scope h f).uses.terminal x
        (by simpa [termUses,successors,Projected.controlUses] using hx))
      (Choice.src x f) (List.mem_map_of_mem m))
  have stores (f : Bool) (d) (m : d ∈ p.plan.writes) :
      after (scope u p.pc p.head) p.both (d.pair.src f) := by
    apply p.present f
    have ok : Simple (p.plan.arm f) := by
      cases f
      · exact p.ready.arms.right
      · exact p.ready.arms.left
    exact stored_input ok (p.arm_scope h f).uses (p.ready.dest f) d m
  exact ⟨fun x m => ⟨inputs true x m, inputs false x m⟩,
    fun d m => ⟨stores true d m, stores false d m⟩⟩

theorem emitted (h : Valid u) :
    let a := scope u p.pc p.head
    defined .ret p.plan.emit a ∧
    (∀ r ∈ outs p.plan.args, after a p.plan.emit r) ∧
    (∀ r, prior u p.join r → after a p.plan.emit r) := by
  let a := scope u p.pc p.head
  have both : defined (.jump ⟨p.join,p.inputs false⟩) p.both a :=
    (compute_defined (p.arm_scope h true).uses).append
      ((compute_defined (p.arm_scope h false).uses).extend (fun _ z => .inl z))
  obtain ⟨args, stores⟩ := p.pair_inputs h
  have c : after a p.both p.plan.cond := .inl p.ready.control
  obtain ⟨sel,out⟩ := selected c args
  have writes := published c stores
  have row := both.append sel
  refine ⟨row.append (writes.extend ?_), ?_, ?_⟩
  · rw [after_append]
    exact fun _ m => .inl m
  · intro r m
    unfold Body.emit
    rw [after_append,after_append]
    exact .inl (out r m)
  · intro r m
    unfold Body.emit
    rw [after_append,after_append]
    exact .inl (.inl (p.present true ((p.arms true).prior_at_join p.found (p.successor true) m)))

theorem defined_head (h : Valid u) :
    defined p.edit.term p.edit.code (available u p.pc p.head.params) := by
  obtain ⟨run,args,prior⟩ := p.emitted h
  apply (h.uses _ _ p.found).append
  apply run.append
  change defined p.term p.rest (after (scope u p.pc p.head) p.plan.emit)
  unfold term rest
  cases merge : p.merge with
  | false =>
    intro r m
    exact args _ (by simpa [termUses,successors,Projected.controlUses] using m)
  | true =>
    apply (h.uses _ _ p.joined).extend
    rintro r (arg | old)
    · exact args _ (by rw [p.merged merge]; exact arg)
    · exact prior _ old

#print axioms pair_inputs
#print axioms emitted
#print axioms defined_head
end Optimizer.Sir.Execution.Diamond.Site

namespace Optimizer.Sir.Execution.Diamond
open SSA Dce
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {r : Nat}

theorem writes_all {xs : List (Choice w)} (c : Nat)
    (new : ∀ x ∈ xs, x.out ≠ x.yes) : written (selectAll c xs) = outs xs := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    change written (x.emit c ++ selectAll c xs) = x.out :: outs xs
    rw [written_append, ih (fun _ m => new _ (List.mem_cons_of_mem _ m))]
    have ne := new x List.mem_cons_self
    unfold Choice.emit
    split <;> rfl

namespace Site
variable {p : Site u four}
theorem arm_owned (p : Site u four) (f : Bool) (m : r ∈ written (p.plan.arm f)) :
    (p.edge f).target ≠ p.join ∧ r ∈ owned u (p.edge f).target := by
  by_cases eq : (p.edge f).target = p.join
  · rw [p.straight f eq] at m; contradiction
  · exact ⟨eq,by rw [at_block (p.via f eq)]; exact m⟩

theorem scope_member (p : Site u four) (m : scope u p.pc p.head r) :
    r ∈ owned u p.pc ∨ prior u p.pc r := by
  rcases m with (arg | prev) | row
  · exact .inl (by rw [at_block p.found]; exact List.mem_append_left _ arg)
  · exact .inr prev
  · exact .inl (by rw [at_block p.found]; exact List.mem_append_right _ row)

namespace Exclusive
variable (ex : p.Exclusive)
include ex

theorem outside (h : Valid u) (merge : p.merge)
    (m : after (scope u p.pc p.head) p.both r) : r ∉ p.tail.params := by
  intro arg
  have owns : r ∈ owned u p.join := by rw [at_block p.joined]; exact List.mem_append_left _ arg
  have arm (f : Bool) (mem : r ∈ written (p.plan.arm f)) : False := by
    obtain ⟨ne,hit⟩ := p.arm_owned f mem
    exact ne (h.owner hit owns)
  rcases m with old | tmp
  · rcases p.scope_member old with same | prev
    · exact ex.head (h.owner same owns)
    obtain ⟨x,_,dom,mem⟩ := prior_iff.mp prev
    have eq := h.owner mem owns
    subst x
    have first := ex.region.single_entry (p.hide_iff.mpr (.inr ⟨merge,rfl⟩))
    exact h.strict p.found (first.trans dom)
  · rw [both, written_append, filter_written, filter_written] at tmp
    exact (List.mem_append.mp tmp).elim (arm true) (arm false)

theorem merged_names (h : Valid u) (merge : p.merge) :
    written (selectAll p.plan.cond p.plan.args) = p.tail.params := by
  rw [← p.merged merge]
  apply writes_all
  intro x m eq
  have used := ((p.pair_inputs h).1 x m).1
  exact ex.outside h merge used (by rw [← p.merged merge,← eq]; exact List.mem_map_of_mem m)

end Exclusive

def scratch (p : Site u four) :=
  (if p.merge then [] else written (selectAll p.plan.cond p.plan.args)) ++
    written (publish p.plan.cond p.plan.writes)

def taken (p : Site u four) :=
  owned u p.pc ++ written p.plan.yes ++ written p.plan.no ++
    if p.merge then owned u p.join else []

theorem Exclusive.names (ex : p.Exclusive) (h : Valid u) :
    (owned p.edit.unit p.pc).Perm (p.taken ++ p.scratch) := by
  have block : p.edit.unit.code.blocks p.pc =
      some ⟨p.head.params,p.edit.code,p.edit.term⟩ := by
    simp [Point.unit,Point.change,Point.block,edit,p.found]
  rw [at_block block, taken, scratch, at_block p.found,at_block p.joined]
  change (p.head.params ++ written (p.head.instructions ++ (p.plan.emit ++ p.rest))).Perm _
  rw [written_append,written_append,Body.emit,written_append,written_append,written_append,
    filter_written,filter_written]
  simp only [decls, rest]
  cases merge : p.merge with
  | false =>
    simp only [Bool.false_eq_true, ↓reduceIte, List.append_nil,
      show written (w := u.code.width) [] = [] from rfl,List.append_assoc]
    exact .refl _
  | true =>
    simp only [↓reduceIte, List.nil_append, ex.merged_names h merge, List.append_assoc]
    repeat' apply List.Perm.append_left
    exact List.perm_append_comm

#print axioms writes_all
#print axioms Exclusive.outside
#print axioms Exclusive.merged_names
#print axioms Exclusive.names
end Site
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond.Site
open SSA
variable {u : FiniteUnit} {four : Bool} {p : Site u four} {i r : Nat}

theorem arm_names (p : Site u four) (f : Bool) :
    r ∈ written (p.plan.arm f) ↔
      (p.edge f).target ≠ p.join ∧ r ∈ owned u (p.edge f).target := by
  refine ⟨p.arm_owned f, ?_⟩
  rintro ⟨ne,mem⟩
  rw [at_block (p.via f ne)] at mem
  exact mem

theorem arm_unique (p : Site u four) (h : Valid u) (f : Bool) :
    (written (p.plan.arm f)).Nodup := (p.arm_scope h f).unique

theorem taken_iff (p : Site u four) :
    r ∈ p.taken ↔ ∃ x, (x = p.pc ∨ p.hide x) ∧ r ∈ owned u x := by
  have shape : p.taken =
      owned u p.pc ++ written (p.plan.arm true) ++ written (p.plan.arm false) ++
        (if p.merge then owned u p.join else []) := rfl
  rw [shape]
  simp only [List.mem_append,arm_names]
  constructor
  · rintro (((a | b) | c) | d)
    · exact ⟨_,.inl rfl,a⟩
    · exact ⟨_,.inr (p.hide_iff.mpr (.inl ⟨b.1,true,rfl⟩)),b.2⟩
    · exact ⟨_,.inr (p.hide_iff.mpr (.inl ⟨c.1,false,rfl⟩)),c.2⟩
    · split at d
      · rename_i merge
        exact ⟨_,.inr (p.hide_iff.mpr (.inr ⟨merge,rfl⟩)),d⟩
      · contradiction
  · rintro ⟨x,rfl | hidden,m⟩
    · exact .inl (.inl (.inl m))
    rcases p.hide_iff.mp hidden with ⟨ne,f,rfl⟩ | ⟨merge,rfl⟩
    · cases f
      · exact .inl (.inr ⟨ne,m⟩)
      · exact .inl (.inl (.inr ⟨ne,m⟩))
    · exact .inr (by rw [if_pos merge]; exact m)

theorem Exclusive.taken_unique (ex : p.Exclusive) (h : Valid u) : p.taken.Nodup := by
  have away (f : Bool) (r : Nat) (hit : r ∈ written (p.plan.arm f)) (old : r ∈ owned u p.pc) :
      False := (ex.away f).1 (h.owner (p.arm_owned f hit).2 old)
  have unique : (owned u p.pc ++ written p.plan.yes ++ written p.plan.no).Nodup := by
    refine List.nodup_append.mpr
      ⟨List.nodup_append.mpr ⟨h.owned _, p.arm_unique h true, ?_⟩,p.arm_unique h false,?_⟩
    · rintro x m _ y rfl; exact away true _ y m
    · rintro x m _ z rfl
      rcases List.mem_append.mp m with old | y
      · exact away false _ z old
      exact ex.distinct (h.owner (p.arm_owned true y).2 (p.arm_owned false z).2)
  unfold taken
  split
  · refine List.nodup_append.mpr ⟨unique,h.owned _,?_⟩
    rintro x m _ tail rfl
    simp only [List.mem_append] at m
    rcases m with (old | y) | z
    · exact ex.head (h.owner old tail)
    · have hit := p.arm_owned true y
      exact hit.1 (h.owner hit.2 tail)
    · have hit := p.arm_owned false z
      exact hit.1 (h.owner hit.2 tail)
  · simpa using unique

def FreshNames (p : Site u four) :=
  p.scratch.Nodup ∧ ∀ r ∈ p.scratch, r ∉ sites u

theorem fresh_of_slots {widths} (slots : Fresh.Slots u.code.width (fun r => r ∈ sites u)
    widths p.scratch) : p.FreshNames := slots.disjoint

#print axioms arm_names
#print axioms taken_iff
#print axioms Exclusive.taken_unique
#print axioms fresh_of_slots
end Optimizer.Sir.Execution.Diamond.Site

namespace Optimizer.Sir.Execution.Diamond.Site
open SSA
variable {u : FiniteUnit} {four : Bool} {p : Site u four} {i r : Nat}

theorem owned_mem (m : r ∈ owned u i) : r ∈ sites u := by
  have key : i ∈ u.keys := by
    cases hb : u.code.blocks i with
    | none => simp [owned,hb] at m
    | some => exact u.covers _ _ hb
  exact (owned_perm u).mem_iff.mpr (List.mem_flatMap.mpr ⟨_,key,m⟩)

theorem Exclusive.owner (ex : p.Exclusive) :
    ex.region.owner i = p.edit.pc ↔ i = p.pc ∨ p.hide i := by
  change (if p.hide i then p.pc else i) = p.pc ↔ _
  split <;> simp_all

theorem Exclusive.layout (ex : p.Exclusive) (h : Valid u) (fresh : p.FreshNames) :
    ex.region.Layout := by
  have eq := ex.names h
  constructor
  · apply eq.nodup_iff.mpr
    refine List.nodup_append.mpr ⟨ex.taken_unique h,fresh.1,?_⟩
    rintro r m _ tmp rfl
    obtain ⟨_,_,old⟩ := p.taken_iff.mp m
    exact fresh.2 _ tmp (owned_mem old)
  · intro x m r hit
    exact eq.mem_iff.mpr (List.mem_append_left _ (p.taken_iff.mpr ⟨_,ex.owner.mp m,hit⟩))
  · intro x r m hit
    rcases List.mem_append.mp (eq.mem_iff.mp m) with old | tmp
    · obtain ⟨_,scope,own⟩ := p.taken_iff.mp old
      rw [h.owner hit own]
      exact ex.owner.mpr scope
    · exact (fresh.2 r tmp (owned_mem hit)).elim
  · intro b hb
    rw [show b = p.head from Option.some.inj (hb.symm.trans p.found)]
    exact p.defined_head h

theorem preserves (ex : p.Exclusive) (h : Valid u) (keys : u.keys.Nodup)
    (fresh : p.FreshNames) : Valid p.optimize :=
  (ex.layout h fresh).valid h keys

#print axioms owned_mem
#print axioms Exclusive.layout
#print axioms preserves
end Optimizer.Sir.Execution.Diamond.Site

namespace Optimizer.Sir.Execution.Diamond
open SSA

/-- The candidate arm can also be the direct edge to a shared join.
    Counts can be upper bounds during a scan. -/
structure Counts (u : FiniteUnit) where
  get : Nat → Nat
  covers : ∀ j, (predecessors u j).length ≤ get j

namespace Counts
variable {u : FiniteUnit}
def exactCounts (u : FiniteUnit) : Counts u :=
  ⟨fun j => (predecessors u j).length, fun _ => Nat.le_refl _⟩

theorem only (c : Counts u) {i j k : Nat} (n : c.get j = 1)
    (here : j ∈ edges u i) (other : j ∈ edges u k) : k = i := by
  have le := c.covers j
  rw [n] at le
  have a := mem_predecessors.mpr here
  have b := mem_predecessors.mpr other
  generalize predecessors u j = xs at *
  match xs with
  | [] => contradiction
  | [_] => exact (List.mem_singleton.mp b).trans (List.mem_singleton.mp a).symm
  | _::_::_ => simp at le

theorem two (c : Counts u) {i j l k : Nat} (n : c.get j = 2)
    (a : j ∈ edges u i) (b : j ∈ edges u l) (ne : i ≠ l)
    (other : j ∈ edges u k) : k = i ∨ k = l := by
  have le := c.covers j
  rw [n] at le
  have x := mem_predecessors.mpr a
  have y := mem_predecessors.mpr b
  have z := mem_predecessors.mpr other
  generalize predecessors u j = xs at *
  match xs with
  | [] => contradiction
  | [_] | [_,_] => simp at x y z; grind
  | _::_::_::_ => simp at le

end Counts

structure Side (u : FiniteUnit) (p : Nat) (e : Edge) where
  join : Nat
  rows : Code u.code.width
  args : List Nat
  arm : Arm u join e rows args
  privateBlock : e.target ≠ join →
    e.target ≠ p ∧ e.target ≠ u.code.entry ∧
      (e.target ∈ edges u p → ∀ i, e.target ∈ edges u i → i = p)

namespace Side
variable {u : FiniteUnit}

def direct (u : FiniteUnit) (p : Nat) (e : Edge) : Side u p e :=
  ⟨e.target, [], e.args, .direct _, fun ne => (ne rfl).elim⟩

def parse (counts : Counts u) (p : Nat) : (e : Edge) → Side u p e
  | ⟨q,[]⟩ =>
    match h : u.code.blocks q with
    | some ⟨[],xs,.jump ⟨j,args⟩⟩ =>
      if ok : q ≠ j ∧ q ≠ p ∧ q ≠ u.code.entry ∧ counts.get q = 1 then
        ⟨j, xs, args, .via ok.1 h, fun _ =>
          ⟨ok.2.1,ok.2.2.1,fun edge _ => counts.only ok.2.2.2 edge⟩⟩
      else direct u p _
    | _ => direct u p _
  | e => direct u p e

#print axioms Counts.only
#print axioms Counts.two
#print axioms parse
end Side
end Optimizer.Sir.Execution.Diamond

namespace Optimizer.Sir.Execution.Diamond
open SSA
variable {u : FiniteUnit} {pc j : Nat} {e : Edge} {b : Block u.code.width}

structure Fork (u : FiniteUnit) where
  pc : Nat
  join : Nat
  cond : Nat
  head : Block u.code.width
  tail : Block u.code.width
  edge : Bool → Edge
  side : ∀ f, Side u pc (edge f)
  counts : Counts u
  found : u.code.blocks pc = some head
  joined : u.code.blocks join = some tail
  branch : head.term = .branch cond (edge true) (edge false)
  meet : ∀ f, (side f).join = join
  diff : (edge true).target ≠ (edge false).target
  notHead : pc ≠ join
  notEntry : u.code.entry ≠ join

namespace Fork

def inspect (counts : Counts u) (pc : Nat) : Option (Fork u) :=
  match found : u.code.blocks pc with
  | none => none
  | some head =>
    match test : head.term with
    | .branch c y n =>
      let a := Side.parse counts pc y
      let d := Side.parse counts pc n
      if ok : y.target ≠ n.target ∧ pc ≠ a.join ∧ u.code.entry ≠ a.join ∧ d.join = a.join then
        match tail : u.code.blocks a.join with
        | some z => some {
            pc := pc, join := a.join, cond := c, head := head, tail := z, counts := counts
            edge := fun f => pick f y n
            side := fun f => Side.parse counts pc (pick f y n)
            found := found, joined := tail, branch := test
            meet := by intro f; cases f; exact ok.2.2.2; rfl
            diff := ok.1, notHead := ok.2.1, notEntry := ok.2.2.1 }
        | _ => none
      else none
    | _ => none

variable (p : Fork u)

def merge := decide (p.counts.get p.join = 2)
def arm (f : Bool) := (p.side f).rows
def args (f : Bool) := (p.side f).args

theorem hits (f : Bool) : p.edge f ∈ successors p.head.term := by
  rw [p.branch]
  cases f <;> simp [successors]

theorem shapes (f : Bool) : Arm u p.join (p.edge f) (p.arm f) (p.args f) :=
  p.meet f ▸ (p.side f).arm

theorem away (f : Bool) : (p.edge f).target ≠ p.pc ∧ (p.edge f).target ≠ u.code.entry := by
  by_cases eq : (p.edge f).target = p.join
  · rw [eq]; exact ⟨p.notHead.symm,p.notEntry.symm⟩
  have facts := (p.side f).privateBlock (by rw [p.meet]; exact eq)
  exact ⟨facts.1,facts.2.1⟩

theorem enters (f : Bool) (ne : (p.edge f).target ≠ p.join)
    (hit : (p.edge f).target ∈ edges u pc) : pc = p.pc :=
  ((p.side f).privateBlock (by rw [p.meet]; exact ne)).2.2
    (edge_in p.found (p.hits f)) _ hit

def source (f : Bool) := if (p.edge f).target = p.join then p.pc else (p.edge f).target

theorem crosses (f : Bool) : p.join ∈ edges u (p.source f) := by
  unfold source
  split
  · rename_i eq; exact eq ▸ edge_in p.found (p.hits f)
  · rename_i ne
    have via : ∀ {e xs args}, Arm u p.join e xs args → e.target ≠ p.join →
        p.join ∈ edges u e.target := by
      rintro e xs rs a diff
      cases a with
      | direct => exact (diff rfl).elim
      | via _ hit => exact edge_in hit (e := ⟨p.join,rs⟩) List.mem_cons_self
    exact via (p.shapes f) ne

theorem separate : p.source true ≠ p.source false := by
  have yes := (p.away true).1
  have no := (p.away false).1
  have ne := p.diff
  unfold source
  split <;> split <;> grind

theorem only (merge : p.merge) (hit : p.join ∈ edges u pc) :
    pc = p.pc ∨ (pc ≠ p.join ∧ ∃ f, (p.edge f).target = pc) := by
  have which := p.counts.two (of_decide_eq_true merge) (p.crosses true) (p.crosses false) p.separate hit
  obtain ⟨f,eq⟩ : ∃ f, pc = p.source f := which.elim (fun h => ⟨_,h⟩) (fun h => ⟨_,h⟩)
  unfold source at eq
  split at eq
  · exact .inl eq
  · subst pc; exact .inr ⟨by assumption,f,rfl⟩

#print axioms inspect
#print axioms shapes
#print axioms enters
#print axioms only
end Fork
end Optimizer.Sir.Execution.Diamond
