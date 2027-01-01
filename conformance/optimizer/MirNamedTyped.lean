import MirCopy
import MirCse
import MirRewrite
import MirSimplify

/- Map sparse block labels to positions. Removing blocks changes these
   positions. The phi selectors continue to use the original labels. -/
namespace Optimizer.Mir.Named
open MirDce
open Flow (Scope Visit after incoming outgoing)

variable {E : Type} {p : Graph E} {i d k : Nat} {b : Block E} {ins : Scope}

def index (p : Graph E) (d : Nat) := (labels p).idxOf d

def cfg (p : Graph E) (ins : Scope) : Flow.Graph where
  entry := 0
  inputs := ins
  edge k j := ∃ i d, Edge p i d ∧ index p i = k ∧ index p d = j

def ctrl (p : Graph E) : Flow.Control (Frame E) :=
  ⟨pc (labels p), fun z => z.prev.map (index p)⟩

abbrev row (p : Graph E) (i : Nat) := Flow.block (program p) (index p i)
abbrev before (p : Graph E) (ins : Scope) (i : Nat) :=
  incoming (cfg p ins) (program p) (index p i)
abbrev afterAt (p : Graph E) (ins : Scope) (i : Nat) :=
  outgoing (cfg p ins) (program p) (index p i)

theorem row_eq (h : lookup p i = some b) : row p i = b.code := by
  simp [row, program, index, Flow.block, List.getElem?_map, slot, h]

theorem index_unique (m : i ∈ labels p) (same : index p i = index p d) : i = d := by
  obtain ⟨b, h⟩ := (exists_iff _ _).mp m
  have hd : lookup p d = some b := by
    rw [← slot] at h ⊢
    unfold index at same
    rw [← same, h]
  exact (found h).1.symm.trans (found hd).1

theorem at_index (ok : Valid p) (lt : k < (program p).length) :
    ∃ d ∈ labels p, index p d = k := by
  have total (xs : List Nat) (nd : xs.Nodup) {j : Nat} (bound : j < xs.length) :
      ∃ d ∈ xs, xs.idxOf d = j := by
    induction xs generalizing j with
    | nil => contradiction
    | cons x xs ih =>
      obtain ⟨fresh, unique⟩ := List.nodup_cons.mp nd
      cases j with
      | zero => exact ⟨x, List.mem_cons_self, List.idxOf_cons_self⟩
      | succ j =>
        obtain ⟨d, m, eq⟩ := ih unique (Nat.lt_of_succ_lt_succ bound)
        have ne : x ≠ d := by rintro rfl; contradiction
        exact ⟨d, List.mem_cons_of_mem _ m, by rw [List.idxOf_cons, eq, beq_eq_false_iff_ne.mpr ne]; rfl⟩
  exact total _ ok.unique (by simpa [labels, program] using lt)

theorem zero (e : entry p = some i) : index p i = 0 := by
  obtain ⟨xs, h⟩ := List.head?_eq_some_iff.mp e
  rw [index, h, List.idxOf_cons_self]

theorem of_zero (m : i ∈ labels p) (z : index p i = 0) : entry p = some i := by
  cases e : entry p with
  | none => simp [entry] at e; simp [e] at m
  | some d => rw [index_unique m (z.trans (zero e).symm)]

theorem Edge.src_mem (h : Edge p i d) : i ∈ labels p := by
  obtain ⟨b, m, _⟩ := h
  exact (exists_iff p _).mpr ⟨_, m⟩

theorem indexed_edge (ok : Valid p) :
    (cfg p ins).edge (index p i) (index p d) ↔ Edge p i d := by
  refine ⟨?_, fun e => ⟨_, _, e, rfl, rfl⟩⟩
  rintro ⟨s, t, e, hs, ht⟩
  rw [← index_unique e.src_mem hs, ← index_unique (ok.closed e) ht]
  exact e

theorem Reach.visited (h : Reach p i) (ins : Scope) :
    ∃ a, Visit (cfg p ins) (program p) (index p i) a := by
  induction h with
  | start first => rw [zero first]; exact ⟨_, .first⟩
  | step _ edge ih =>
    obtain ⟨a, v⟩ := ih
    exact ⟨_, .step v ⟨_, _, edge, rfl, rfl⟩⟩

#print axioms row_eq
#print axioms index_unique
#print axioms at_index
#print axioms indexed_edge
#print axioms Reach.visited
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce Uses Threading
open Flow (Scope Visit after)

variable {E : Type} {p : Graph E} {i d k : Nat} {a ins : Scope}

theorem written (p : Graph E) (b : Block E) :
    writes (update p b).code = writes b.code := by
  simp [update, Block.code, writes, transfer, destination]

theorem row_writes (k : keep p i = true) :
    writes (row (simplify p) i) = writes (row p i) := by
  simp only [row, Flow.block, index, program, List.getElem?_map, slot, lookup_eq k]
  cases lookup p i with
  | none => rfl
  | some b => exact written _ _

theorem after_eq (k : keep p i = true) (a : Scope) :
    after a (row (simplify p) i) = after a (row p i) := by
  unfold after; rw [row_writes k]

theorem jump_scope (h : jump p i = some d) (a : Scope) :
    after a (row p i) = a := by
  rw [row_eq (jumps h).2.2]
  funext r
  simp [after, Block.code, writes, transfer, destination]

theorem visits_chain {xs : List Nat} (path : Chain (jump p) i xs d)
    (visit : Visit (cfg p ins) (program p) (index p i) a) :
    Visit (cfg p ins) (program p) (index p d) a := by
  induction path with
  | nil => exact visit
  | @step i x _ _ edge _ ih =>
    apply ih
    have go : (cfg p ins).edge (index p i) (index p x) :=
      ⟨_, _, (only_edge edge _).mpr rfl, rfl, rfl⟩
    rw [← jump_scope edge a]
    exact .step visit go

/-- Every predecessor path in the shortened program expands to a source
    path with exactly the same set of available definitions. -/
theorem visit_old (ok : Valid p)
    (v : Visit (cfg (simplify p) ins) (program (simplify p)) k a)
    (m : i ∈ labels (simplify p)) (eq : index (simplify p) i = k) :
    Visit (cfg p ins) (program p) (index p i) a := by
  induction v generalizing i with
  | first =>
    have e : entry p = some i := (entry_eq p).symm.trans (of_zero m eq)
    rw [zero e]; exact .first
  | @step s t a _ edge ih =>
    obtain ⟨x, y, step, rfl, rfl⟩ := edge
    obtain rfl := index_unique (ok.preserved.closed step) eq.symm
    have visit := ih step.src_mem rfl
    obtain ⟨kept, z, prior, rfl⟩ := edge_eq.mp step
    obtain ⟨_, path, _⟩ := Threading.resolved (complete p) z
    rw [after_eq kept a]
    exact visits_chain path (.step visit ⟨_, _, prior, rfl, rfl⟩)

theorem ready (ok : Valid p) (m : i ∈ labels (simplify p)) {r : Reg} :
    before p ins i r → before (simplify p) ins i r :=
  fun h a visit => h a (visit_old ok visit m rfl)

theorem outgoing (ok : Valid p) (m : i ∈ labels (simplify p)) {r : Reg} :
    afterAt p ins i r → afterAt (simplify p) ins i r := by
  have k := (List.mem_filter.mp (ids p ▸ m)).2
  change after _ (row p i) r → after _ (row (simplify p) i) r
  unfold after; rw [row_writes k]
  exact Or.imp_left (ready ok m)

#print axioms written
#print axioms visits_chain
#print axioms visit_old
#print axioms ready
#print axioms outgoing
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce Uses
open Flow (Scope Defined)

variable {E : Type} {p : Graph E} {i d : Nat} {ins : Scope} {b : Block E}

theorem definitions_sub (p : Graph E) :
    (definitions (program (simplify p))).Sublist (definitions (program p)) := by
  suffices sub : ∀ xs : Graph E,
      (definitions (program ((xs.filter (keep p ∘ Block.id)).map (update p)))).Sublist
        (definitions (program xs)) from sub p
  intro xs
  induction xs with
  | nil => exact .refl _
  | cons b xs ih =>
    have push (a : Block E) (as : Graph E) :
        definitions (program (a :: as)) = writes a.code ++ definitions (program as) := by
      simp only [definitions, program, List.map_cons, List.flatten_cons, writes, List.filterMap_append]
    rw [List.filter_cons, push b]
    split
    · rw [List.map_cons, push, written]; exact ih.append_left _
    · exact ih.trans (List.sublist_append_right ..)

theorem exit_args (t : Exit E) (f : Nat → Nat) :
    (t.redirect f).simplify.args ⊆ t.args := by
  unfold Exit.simplify
  split
  · exact List.nil_subset _
  · cases t <;> exact List.Subset.refl _

theorem edit_defined (p : Graph E) (b : Block E) {a : Scope} (h : Defined a b.code) :
    Defined a (update p b).code := by
  suffices aux : ∀ (xs : List (Op (Frame E))) (a : Scope),
      Defined a (xs ++ [transfer b.id b.exit]) →
      Defined a (xs ++ [transfer b.id (update p b).exit]) from aux _ _ h
  intro xs
  induction xs with
  | nil =>
    intro a endOk
    exact ⟨fun r m => endOk.1 _ (exit_args _ (rewrite p) m), trivial⟩
  | cons i xs ih => exact fun _ h => ⟨h.1, ih _ h.2⟩

theorem ssa (ok : Valid p) (h : Flow.SSA (cfg p ins) (program p)) :
    Flow.SSA (cfg (simplify p) ins) (program (simplify p)) where
  inputs := fun r m => h.inputs _ ((definitions_sub p).subset m)
  unique := h.unique.sublist (definitions_sub p)
  reachable := by
    intro k bound
    obtain ⟨d, m, rfl⟩ := at_index ok.preserved bound
    exact (ok.preserved.reachable d m).visited _
  uses := by
    intro k
    by_cases lt : k < (program (simplify p)).length
    · obtain ⟨d, m, rfl⟩ := at_index ok.preserved lt
      obtain ⟨b, look⟩ := (exists_iff _ _).mp m
      obtain ⟨_, old, prior, rfl⟩ := src look
      change Defined _ (row (simplify p) d)
      rw [row_eq look]
      apply edit_defined
      rw [← row_eq prior]
      exact (h.uses _).mono (fun _ => ready ok m)
    · simp [Flow.block, List.getElem?_eq_none (Nat.le_of_not_gt lt), Defined]

/-- Explicit phi inputs belong to the outgoing scope of their own
    predecessor. No availability of other predecessors is assumed. -/
def PhiReady (p : Graph E) (ins : Scope) := ∀ {d b}, lookup p d = some b → ∀ phi ∈ b.phis,
  ∀ i r, (i,r) ∈ phi.sources → afterAt p ins i r

def Body (p : Graph E) := ∀ b ∈ p, ∀ i ∈ b.body, match i with
  | .defn _ entry .. => entry = false
  | .effect d .. => d = none

structure Legal (p : Graph E) (ins : Scope) extends Valid p where
  ssa : Flow.SSA (cfg p ins) (program p)
  phi : PhiReady p ins
  ordinary : Body p

theorem Legal.preserved (h : Legal p ins) : Legal (simplify p) ins where
  toValid := h.toValid.preserved
  ssa := Named.ssa h.toValid h.ssa
  phi := by
    intro d b look phi m i r pair
    obtain ⟨_, a, prior, rfl⟩ := src look
    have edge := ((h.toValid.preserved.sources look _ m).2 i).mp (List.mem_map.mpr ⟨_, pair, rfl⟩)
    exact outgoing h.toValid edge.src_mem (h.phi prior _ m i r pair)
  ordinary := by
    intro b m
    obtain ⟨a, ma, rfl⟩ := List.mem_map.mp m
    exact h.ordinary a (List.mem_filter.mp ma).1

#print axioms definitions_sub
#print axioms edit_defined
#print axioms ssa
#print axioms Legal.preserved
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce
open Flow (Scope PhiReads Phis)

variable {E : Type} {p : Graph E} {i d : Nat} {ins : Scope} {z : Frame E}

theorem locate (z : Frame E) (lt : (ctrl p).pc z < (program p).length) :
    ∃ d b, lookup p d = some b ∧ (ctrl p).pc z = index p d := by
  have size : (program p).length = (labels p).length := by simp [program, labels]
  rw [size] at lt
  unfold ctrl pc at lt ⊢
  cases e : z.dest with
  | stop =>
    simp [e] at lt
  | go d =>
    have m : d ∈ labels p := List.idxOf_lt_length_iff.mp (by simpa [e] using lt)
    obtain ⟨b, h⟩ := (exists_iff _ _).mp m
    exact ⟨_, _, h, by simp [e, index]⟩

theorem phi_reads (phi : Phi) (s : Scope) (z : Frame E)
    (avail : ∀ i r, z.prev = some i → (i,r) ∈ phi.sources → s r) :
    PhiReads s z phi.op := by
  intro r q same
  simp only [Phi.select, List.getElem?_map]
  cases h : phi.sources[phi.sources.findIdx (fun x => some x.1 == z.prev)]? with
  | none => rfl
  | some pair =>
    have found : some pair.1 = z.prev := by
      simpa using List.findIdx_of_getElem?_eq_some h
    have a := avail _ _ found.symm (List.mem_of_getElem? h)
    simp [same pair.2 a]

theorem body_phis (b : Block E) (s : Scope) (z : Frame E)
    (uses : ∀ phi ∈ b.phis, ∀ i r, z.prev = some i → (i,r) ∈ phi.sources → s r)
    (ordinary : ∀ i ∈ b.body, match i with
      | .defn _ entry .. => entry = false
      | .effect d .. => d = none) :
    Phis s z b.code := by
  have tail (e : Frame E) :
      Phis s e (b.body.map record ++ [transfer b.id b.exit]) := by
    generalize b.body = ops at ordinary ⊢
    induction ops generalizing e with
    | nil => exact ⟨trivial, fun _ _ => trivial⟩
    | cons i xs ih =>
      have rest (e) := ih e (fun j m => ordinary j (List.mem_cons_of_mem _ m))
      have here := ordinary _ List.mem_cons_self
      cases i with
      | defn _ entry =>
        change entry = false at here
        subst entry
        exact ⟨trivial, fun _ _ => rest _⟩
      | effect => exact ⟨trivial, fun _ _ => rest _⟩
  rw [Block.code, List.append_assoc]
  generalize b.phis = xs at uses ⊢
  induction xs with
  | nil => exact tail _
  | cons phi phis ih =>
    exact ⟨phi_reads _ _ _ (uses phi List.mem_cons_self),
      fun _ _ => ih (fun a m => uses _ (List.mem_cons_of_mem _ m))⟩

theorem select (ok : Legal p ins) (z : Frame E) :
    Phis ((ctrl p).snapshot (cfg p ins) (program p) z) z (Flow.block (program p) ((ctrl p).pc z)) := by
  by_cases lt : (ctrl p).pc z < (program p).length
  · obtain ⟨d, b, m, pcEq⟩ := locate _ lt
    rw [pcEq]
    change Phis _ _ (row p d)
    rw [row_eq m]
    apply body_phis b _ z _ (ok.ordinary _ (found m).2)
    intro phi hp i r prev pair
    unfold Flow.Control.snapshot
    have prior : (ctrl p).previous z = some (index p i) := by simp [ctrl, prev]
    rw [prior]
    exact ok.phi m _ hp _ _ pair
  · simp [Flow.block, List.getElem?_eq_none (Nat.le_of_not_gt lt), Phis]

#print axioms locate
#print axioms phi_reads
#print axioms body_phis
#print axioms select
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce
open Flow (Scope Paths Routes)
variable {E : Type} {p : Graph E} {ins : Scope}

theorem paths (xs : List (Op (Frame E))) (i : Nat) (t : Exit E)
    (done : Frame E → Prop) (last : ∀ z : Frame E, ∀ r : File,
      done ⟨t.eval z.world (t.args.map r), some i, z.world, z.log⟩) (e : Frame E) :
    Paths (xs ++ [transfer i t]) e done := by
  induction xs generalizing e with
  | nil => exact last e
  | cons x xs ih =>
    cases x with
    | defn => exact ih _
    | effect => exact fun _ => ih _

theorem routes (ok : Legal p ins) : Routes (cfg p ins) (program p) (ctrl p) where
  select := fun z _ => select ok z
  jump := by
    intro z _ lt
    obtain ⟨d, b, m, pcEq⟩ := locate _ lt
    rw [pcEq]
    change Paths (row p d) _ _
    rw [row_eq m, Block.code]
    apply paths
    intro e r
    cases h : b.exit.eval e.world (b.exit.args.map r) with
    | stop => simp [ctrl, pc, program, labels]
    | go i =>
      have edge : Edge p d i := ⟨_, m, Exit.follows _ _ _ _ h⟩
      exact fun _ => ⟨by simp [ctrl, (found m).1], d, i, edge, rfl, rfl⟩

theorem scalar (ok : Body p) : TargetPass.ScalarEffects (program p) := by
  intro d args f m
  obtain ⟨_, mb, member⟩ := List.mem_flatten.mp m
  obtain ⟨b, hb, rfl⟩ := List.mem_map.mp mb
  simp only [Block.code, List.mem_append, List.mem_map, List.mem_singleton] at member
  rcases member with ((⟨phi, _, h⟩ | ⟨i, hi, h⟩) | h)
  · contradiction
  · have eq := ok b hb i hi
    cases i <;> cases h
    exact eq
  · cases h
    rfl

theorem start_entry (p : Graph E) (ins : Scope) (e : E) (r : File) :
    (ctrl p).entry (cfg p ins) (start p e r).1 := by
  refine ⟨?_, rfl⟩
  cases p with
  | nil => rfl
  | cons b bs => exact List.idxOf_cons_self

#print axioms paths
#print axioms routes
#print axioms scalar
#print axioms start_entry
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce

structure TypedBlock (E : Type) where
  id : Nat
  phis : List Phi
  body : List (Arithmetic.Inst E)
  exit : Exit E

namespace Typed
variable {E : Type}

abbrev Input (E : Type) := List (TypedBlock E)

def erase (b : TypedBlock E) : Block E :=
  ⟨b.id, b.phis, b.body.map Arithmetic.Inst.op, b.exit⟩

def graph (p : Input E) := p.map erase

def short (p : Input E) : Input E :=
  let g := graph p
  (p.filter (keep g ∘ TypedBlock.id)).map (fun b =>
    { b with exit := (b.exit.redirect (rewrite g)).simplify })

theorem short_eq (p : Input E) : graph (short p) = simplify (graph p) := by
  simp only [graph, short, simplify, List.filter_map, List.map_map]
  rfl

def wrap : Branch.Rhs E → Branch.Rhs (Frame E)
  | .load f => .load (fun e => f e.world)
  | .compare a b op => .compare a b op
  | .immediate a op => .immediate a op
  | .zero a ne => .zero a ne

def branch : Branch.Inst E → Branch.Inst (Frame E)
  | .producer d rhs => .producer d (wrap rhs)
  | .assign t d x rhs => .assign t d x rhs
  | .select d c y n => .select d c y n
  | i => .other (record (Branch.lower i))

theorem branch_eq (i : Branch.Inst E) :
    Branch.lower (branch i) = record (Branch.lower i) := by
  cases i with
  | producer d rhs =>
    cases rhs <;> simp only [branch, Branch.lower, record, wrap, Branch.Rhs.inputs]
    all_goals congr 1
    all_goals funext e vs; cases vs with
      | nil => rfl
      | cons _ tail => cases tail <;> rfl
  | _ => rfl

def raise : Arithmetic.Inst E → Arithmetic.Inst (Frame E)
  | .calc d expr => .calc d expr
  | .load d size read => .load d size (fun e => read e.world)
  | .other i => .other (branch i)

theorem raise_eq (i : Arithmetic.Inst E) :
    (raise i).op = record i.op := by
  cases i with
  | «calc» d expr =>
    have eq := branch_eq (Arithmetic.emit (E := E) d expr)
    cases expr <;> first | rfl | exact eq
  | load => rfl
  | other j => exact branch_eq j

def term (i : Nat) : Exit E → Arithmetic.Inst (Frame E)
  | .branch (.reg c) y n => .other (.branch c .branch y n (fun e d => ⟨.go d, some i, e.world, e.log⟩))
  | t => .other (.other (transfer i t))

theorem term_eq (i : Nat) (t : Exit E) : (term i t).op = transfer i t := by
  cases t with
  | branch c => cases c <;> rfl
  | _ => rfl

def code (b : TypedBlock E) : List (Arithmetic.Inst (Frame E)) :=
  b.phis.map (fun phi => .other (.other phi.op)) ++ b.body.map raise ++ [term b.id b.exit]

def lower (p : Input E) := p.map code

theorem lower_eq (p : Input E) : Arithmetic.source (lower p) = program (graph p) := by
  rw [Arithmetic.source_eq]
  simp [lower, graph, code, program, Block.code, erase, List.map_map, Function.comp_def,
    raise_eq, term_eq]
  intros; rfl

#print axioms short_eq
#print axioms branch_eq
#print axioms raise_eq
#print axioms term_eq
#print axioms lower_eq
end Typed
end Optimizer.Mir.Named
