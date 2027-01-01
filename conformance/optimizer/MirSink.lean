import MirCse
import MirNamedTyped
import MirSinkPlan

namespace Optimizer.Mir.Sink
open MirDce Order
variable {α : Type} {src : Classifier α} {n i t base : Nat} {a b : α}
  {xs left right : Items α} {d : Reg} {s : Plan}

theorem Good.splice (h : Good src base n s (left ++ (b,t) :: right))
    (kind : src a = .materialize d) (valid : i < n) (fresh : i ∉ ids (left ++ (b,t) :: right))
    (dist : t ∉ s.near) :
    Projected.sinkWindow ≤ left.length ∧
    Good src base n (Sink.splice s i t) (left ++ (a,i) :: (b,t) :: right) := by
  rw [h.recent] at dist
  have long : Projected.sinkWindow ≤ (ids left).length :=
    far (n := n) (t := t) (right := ids right) (by simpa [ids] using dist)
  have len : Projected.sinkWindow ≤ left.length := by simpa [ids] using long
  have bound : n ∉ ids (left ++ (b,t) :: right) := fun m => Nat.lt_irrefl _ (h.small n m)
  have nd := h.unique
  have links := h.links
  have perm : (ids (left ++ (a,i) :: (b,t) :: right)).Perm (i :: ids (left ++ (b,t) :: right)) :=
    List.perm_middle.map Prod.snd
  refine ⟨len, ?_, ?_, ?_, h.uses.inserted kind i, perm.nodup_iff.mpr
      (List.nodup_cons.mpr ⟨fresh, nd⟩), ?_⟩
  · simp only [ids, List.map_append, List.map_cons] at bound nd fresh links ⊢
    exact links.inserted bound nd fresh (Nat.ne_of_gt valid)
  · cases left with
    | nil => simp [Projected.sink_window] at len
    | cons => exact h.first
  · simp only [Sink.splice, h.recent, ids, List.map_append, List.map_cons]
    exact (unchanged long).symm
  · intro j m
    rcases List.mem_cons.mp (perm.mem_iff.mp m) with rfl | old
    · exact valid
    · exact h.small _ old

/-- An insertion is legal only if the target is the first reader and
    is strictly beyond the window in the already reordered suffix. -/
inductive Schedule (src : Classifier α) : Items α → Items α → Prop where
  | nil : Schedule src [] []
  | cons {xs ys : Items α} (x : α × Nat) (tail : Schedule src xs ys) :
      Schedule src (x :: xs) (x :: ys)
  | push {xs left right : Items α} {a b : α} {i t : Nat} {d : Reg}
      (tail : Schedule src xs (left ++ (b,t) :: right))
      (kind : src a = .materialize d) (use : d ∈ (src b).reads)
      (fresh : ∀ x ∈ left, d ∉ (src x.1).reads) (long : Projected.sinkWindow ≤ left.length) :
      Schedule src ((a,i) :: xs) (left ++ (a,i) :: (b,t) :: right)

theorem Schedule.perm {ys : Items α} (h : Schedule src xs ys) : ys.Perm xs := by
  induction h with
  | nil => exact .nil
  | cons x _ ih => exact .cons x ih
  | push _ _ _ _ _ ih => exact List.perm_middle.trans (.cons _ ih)

#print axioms Good.splice
#print axioms Schedule.perm
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Order

variable {α : Type} {src : Classifier α} {n i base : Nat} {a : α}
  {xs ys : Items α} {s : Plan} {v : Users} {p : ArrayMap}

structure Scheduled (src : Classifier α) (base n : Nat) (xs : Items α) (s : Plan) (ys : Items α)
    : Prop where
  good : Good src base n s ys
  order : Schedule src xs ys
  same : s.changed = false → ys = xs

theorem Scheduled.stay (h : Scheduled src base n xs s ys)
    (a : α) (lt : i < n) (fresh : i ∉ ids xs) :
    Scheduled src base n ((a,i) :: xs) (prepend s base i (src a)) ((a,i) :: ys) :=
  ⟨h.good.prepend a lt (fun m => fresh ((h.order.perm.map Prod.snd).mem_iff.mp m)),
    .cons _ h.order, fun disabled => congrArg (List.cons (a,i)) (h.same disabled)⟩

theorem Scheduled.next (h : Scheduled src base n xs s ys)
    (a : α) (lt : i < n) (fresh : i ∉ ids xs) :
    ∃ zs, Scheduled src base n ((a,i) :: xs) (step src base (a,i) s) zs := by
  rw [step]
  cases kind : src a with
  | other => exact ⟨_, by simpa [kind] using h.stay a lt fresh⟩
  | materialize d =>
    simp only
    split
    next moved =>
      rw [Projected.sink_move] at moved
      simp at moved
      obtain ⟨left, b, right, rfl, use, between⟩ := h.good.uses.found d moved.1
      have absent := fun m => fresh ((h.order.perm.map Prod.snd).mem_iff.mp m)
      obtain ⟨bound, ok⟩ := h.good.splice kind lt absent moved.2
      exact ⟨_, ok, .push h.order kind use between bound, by simp [splice, Projected.sink_changed]⟩
    next => exact ⟨_, by simpa [kind] using h.stay a lt fresh⟩

def plan (src : Classifier α) (base n : Nat) (v : Users) (p : ArrayMap) (xs : Items α) :=
  xs.foldr (step src base) (seed n v p)

theorem scan (src : Classifier α) (old : ∀ d, v d < base)
    (nd : (ids xs).Nodup) (lt : ∀ i ∈ ids xs, i < n) (p : ArrayMap) :
    ∃ ys, Scheduled src base n xs (plan src base n v p xs) ys := by
  induction xs with
  | nil => exact ⟨[], initial src n p old, .nil, fun _ => rfl⟩
  | cons a xs ih =>
    obtain ⟨a, i⟩ := a
    obtain ⟨fresh, unique⟩ := List.nodup_cons.mp nd
    obtain ⟨ys, h⟩ := ih unique (fun j m => lt j (List.mem_cons_of_mem _ m))
    exact h.next a (lt _ List.mem_cons_self) fresh

theorem block (src : Classifier α) (old : ∀ d, v d < base) (p : ArrayMap) (xs : List α) :
    ∃ ys, Scheduled src base xs.length xs.zipIdx (plan src base xs.length v p xs.zipIdx) ys := by
  apply scan src old _ _ p
  · simp [ids, List.zipIdx_map_snd, List.nodup_range']
  · simp [ids, List.zipIdx_map_snd]

#print axioms Scheduled.next
#print axioms scan
#print axioms block
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Order
variable {α : Type} {src : Classifier α} {n base : Nat} {xs : List α} {ys : Items α} {s : Plan}

def collect (n : Nat) (data : Nat → Option α) := (List.range n).filterMap data

theorem collected {data : Nat → Option α} (len : xs.length = n)
    (same : ∀ j, j < n → data j = xs[j]?) : collect n data = xs := by
  have eq : (List.range n).map data = xs.map some := by
    apply List.ext_getElem
    · simp [len]
    · intro i hi _
      have lt : i < n := by simpa using hi
      simp [same i lt, List.getElem?_eq_getElem (show i < xs.length by omega)]
  have f := congrArg (List.filterMap id) eq
  simpa [List.filterMap_map, collect] using f

def emit (xs : List α) (s : Plan) :=
  if s.changed then
    let result := place xs.length s.previous (fun i => xs[i]?)
    collect xs.length result.value
  else xs

theorem Scheduled.permutation (h : Scheduled src base xs.length xs.zipIdx s ys) :
    (ids ys).Perm (List.range xs.length) := by
  unfold ids
  rw [List.range_eq_range', ← List.zipIdx_map_snd]
  exact h.order.perm.map _

theorem Scheduled.output (h : Scheduled src base xs.length xs.zipIdx s ys) :
    emit xs s = ys.map Prod.fst := by
  have want : ∀ j i : Nat, (ids ys)[j]? = some i → (ys.map Prod.fst)[j]? = xs[i]? := by
    intro j i atIndex
    rw [ids, List.getElem?_map] at atIndex
    obtain ⟨⟨a,k⟩, item, rfl⟩ := Option.map_eq_some_iff.mp atIndex
    have m := h.order.perm.mem_iff.mp (List.mem_of_getElem? item)
    obtain ⟨_, lt, same⟩ := List.mem_zipIdx m
    rw [List.getElem?_map, item]
    simp only [Nat.zero_add, Nat.sub_zero] at same lt
    exact (congrArg some same).trans (List.getElem?_eq_getElem lt).symm
  unfold emit
  split
  · have eq := (Order.correct h.permutation h.good.links (fun i => xs[i]?)
        (fun j => (ys.map Prod.fst)[j]?) want).2.2
    exact collected (by simp [h.order.perm.length_eq]) eq
  next unchanged =>
    rw [h.same (by simpa using unchanged), List.zipIdx_map_fst]

#print axioms collected
#print axioms Scheduled.permutation
#print axioms Scheduled.output
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Order

structure Decode (α E : Type) where
  kind : Classifier α
  op : α → Op E
  inputs : ∀ x, reads (op x) ⊆ (kind x).reads
  fixed : ∀ x d, kind x = .materialize d → ∃ v, op x = literal d v

variable {α E : Type} {xs ys : Items α}

theorem Schedule.motion (dec : Decode α E) (h : Schedule dec.kind xs ys) :
    Motion ((xs.map Prod.fst).map dec.op) ((ys.map Prod.fst).map dec.op) := by
  induction h with
  | nil => exact .same _
  | cons x tail ih => exact .cons _ ih
  | @push xs left right a b i t d tail kind use fresh long ih =>
    have shift := Motion.cons (dec.op a) ih
    apply shift.trans
    obtain ⟨v, eq⟩ := dec.fixed a d kind
    simp only [List.map_append, List.map_cons, eq]
    apply Motion.cross
    intro j m
    obtain ⟨x, mx, rfl⟩ := List.mem_map.mp m
    obtain ⟨item, h, rfl⟩ := List.mem_map.mp mx
    exact fun hit => fresh item h (dec.inputs _ hit)

def Kind.movable : Kind → Bool
  | .materialize _ => true
  | _ => false

structure Cache where
  base : Nat
  users : Users
  previous : ArrayMap

def Cache.Valid (c : Cache) := ∀ r, c.users r < c.base

def start : Cache := ⟨Projected.sinkBase, fun _ => 0, fun _ => 0⟩
theorem started : start.Valid := by simp [Cache.Valid, start, Projected.sink_base]

/-- Instructions strictly before the first possible move are left in place.
    The final instruction cannot be moved beyond a terminator. -/
def offset (src : Classifier α) (xs : List α) :=
  (xs.take (xs.length - (Projected.sinkWindow + 1))).findIdx? (fun x => (src x).movable)

def suffix (src : Classifier α) (c : Cache) (xs : List α) : Cache × List α :=
  let plan := plan src c.base xs.length c.users c.previous xs.zipIdx
  (⟨c.base + xs.length, plan.users, plan.previous⟩, emit xs plan)

def row (src : Classifier α) (c : Cache) (xs : List α) : Cache × List α :=
  match offset src xs with
  | none => (c,xs)
  | some i =>
    let (next, ys) := suffix src c (xs.drop i)
    (next, xs.take i ++ ys)

variable {c : Cache}

theorem suffix_ok (dec : Decode α E) (xs : List α) (h : c.Valid) :
    let out := suffix dec.kind c xs
    out.1.Valid ∧ Motion (xs.map dec.op) (out.2.map dec.op) := by
  obtain ⟨ys, ordered⟩ := block dec.kind h c.previous xs
  have small : ∀ x ∈ ys, x.2 < xs.length :=
    fun x m => ordered.good.small _ (List.mem_map_of_mem m)
  refine ⟨fun d => ordered.good.uses.bounded small d, ?_⟩
  simp only [suffix, ordered.output]
  simpa only [List.zipIdx_map_fst] using ordered.order.motion dec

theorem row_ok (dec : Decode α E) (xs : List α) (h : c.Valid) :
    let out := row dec.kind c xs
    out.1.Valid ∧ out.1.base ≤ c.base + xs.length ∧ Motion (xs.map dec.op) (out.2.map dec.op) := by
  unfold row
  split
  · exact ⟨h, by simp, .same _⟩
  next i he =>
    obtain ⟨ok, motion⟩ := suffix_ok dec (xs.drop i) h
    refine ⟨ok, by simp [suffix], ?_⟩
    simpa only [List.map_append, ← List.map_append, List.take_append_drop] using
      (motion.skip ((xs.take i).map dec.op))

#print axioms Schedule.motion
#print axioms started
#print axioms suffix_ok
#print axioms row_ok
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Flow Uses
variable {α E : Type}

inductive Moved : MirDce.Program E → MirDce.Program E → Prop where
  | nil : Moved [] []
  | cons {xs ys : List (Op E)} {p q : MirDce.Program E} (row : Motion xs ys) (tail : Moved p q) :
      Moved (xs :: p) (ys :: q)

def lower (dec : Decode α E) (p : List (List α)) := p.map (List.map dec.op)

def scanRows (src : Classifier α) : Cache → List (List α) → Cache × List (List α)
  | c, [] => (c,[])
  | c, xs :: xss =>
    let (next, ys) := row src c xs
    let (last, yss) := scanRows src next xss
    (last, ys :: yss)

theorem rows {c : Cache} (dec : Decode α E) (p : List (List α)) (h : c.Valid) :
    let out := scanRows dec.kind c p
    out.1.Valid ∧ out.1.base ≤ c.base + p.flatten.length ∧ Moved (lower dec p) (lower dec out.2) := by
  induction p generalizing c with
  | nil => exact ⟨h, by simp [scanRows], .nil⟩
  | cons xs p ih =>
    obtain ⟨ok, bound, motion⟩ := row_ok dec xs h
    obtain ⟨last, finish, rest⟩ := ih ok
    refine ⟨last, ?_, .cons motion rest⟩
    simp only [scanRows, List.flatten_cons, List.length_append]; omega

def run (src : Classifier α) (p : List (List α)) := (scanRows src start p).2

theorem moved (dec : Decode α E) (p : List (List α)) :
    Moved (lower dec p) (lower dec (run dec.kind p)) := (rows dec p started).2.2

/-- A bound on the total number of instructions suffices for every base
    increment. The plan uses a sentinel at n and allocates n + 1 cells. -/
theorem fits {c : Cache} (dec : Decode α E) (p : List (List α)) (h : c.Valid)
    (limit : Nat) (fit : c.base + p.flatten.length < limit) :
    (scanRows dec.kind c p).1.base < limit ∧
    ∀ xs ∈ p, xs.length + 1 < limit := by
  refine ⟨Nat.lt_of_le_of_lt (rows dec p h).2.1 fit, ?_⟩
  intro xs m
  have bound : xs.length ≤ p.flatten.length := by
    induction p with
    | nil => contradiction
    | cons x p ih =>
      rw [List.flatten_cons, List.length_append]
      rcases List.mem_cons.mp m with rfl | old
      · omega
      · simp only [List.flatten_cons, List.length_append] at fit
        have e := ih (by omega) old
        omega
  have pos := h 0
  omega

variable {p q : MirDce.Program E} {g : Graph} {a : Scope} {b : Nat}

namespace Moved

theorem size (h : Moved p q) : q.length = p.length := by
  induction h <;> simp_all

theorem flat (h : Moved p q) : q.flatten.Perm p.flatten := by
  induction h with
  | nil => exact .nil
  | cons row _ ih => exact row.perm.append ih

theorem atBlock (h : Moved p q) (b : Nat) : Motion (Flow.block p b) (Flow.block q b) := by
  induction h generalizing b with
  | nil => exact .same _
  | cons row _ ih =>
    cases b with
    | zero => exact row
    | succ b => exact ih b

theorem exit (h : Moved p q) (a : Scope) (b : Nat) :
    after a (Flow.block q b) = after a (Flow.block p b) := by
  funext x
  simp only [after, (h.atBlock b).writes_perm.mem_iff]

theorem visit (h : Moved p q) : Visit g q b a ↔ Visit g p b a := by
  constructor
  · intro v
    induction v with
    | first => exact .first
    | step _ edge ih => rw [h.exit]; exact .step ih edge
  · intro v
    induction v with
    | first => exact .first
    | step _ edge ih => rw [← h.exit]; exact .step ih edge

theorem ssa (h : Moved p q) (ssa : SSA g p) : SSA g q := by
  have defs : (definitions q).Perm (definitions p) := h.flat.filterMap _
  refine ⟨fun _ m => ssa.inputs _ (defs.mem_iff.mp m), defs.nodup_iff.mpr ssa.unique, ?_, ?_⟩
  · intro b lt
    obtain ⟨a, v⟩ := ssa.reachable b (h.size ▸ lt)
    exact ⟨_, h.visit.mpr v⟩
  · intro b
    have eq : incoming g q b = incoming g p b := by funext x; simp only [incoming, h.visit]
    rw [eq]
    exact (h.atBlock _).defined (ssa.uses _)

theorem routes {c : Control E} (h : Moved p q) (pre : Routes g p c) : Routes g q c where
  select := by
    intro e allowed
    have eq : c.snapshot g q e = c.snapshot g p e := by
      have entry (i : Nat) : incoming g q i = incoming g p i := by funext x; simp only [incoming, h.visit]
      unfold Control.snapshot outgoing
      cases c.previous e <;> simp only [entry, h.exit]
    rw [eq]
    exact (h.atBlock _).phis (pre.select e allowed)
  jump := by
    intro e ok lt
    rw [h.size] at lt ⊢
    exact (h.atBlock _).paths (pre.jump e ok lt)

#print axioms rows
#print axioms fits
#print axioms atBlock
#print axioms visit
#print axioms ssa
#print axioms routes
end Moved
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Sink
open MirDce Flow Uses

variable {E : Type} {p q : MirDce.Program E} {g : Graph} {c : Control E}

theorem Moved.trace_eq (h : Moved p q) (nd : (definitions p).Nodup) (pc : E → Nat) :
    trace pc q = trace pc p := by
  have row (b : Nat) : (writes (Flow.block p b)).Nodup := by
    by_cases hb : b < p.length
    · have pw : (p.map writes).flatten.Nodup := by
        simpa only [definitions, writes, List.filterMap_flatten] using nd
      exact (List.pairwise_flatten.mp pw).1 _ (List.mem_map_of_mem (block_mem hb))
    · simp [Flow.block, List.getElem?_eq_none (by omega : p.length ≤ b), writes]
  funext n s
  induction n generalizing s with
  | zero => rfl
  | succ n ih =>
    have eq := (h.atBlock (pc s.1)).execute (row _) s.2 s
    unfold Flow.block at eq
    simp only [trace, eq, ih]

theorem Moved.effects (h : Moved p q) (ok : TargetPass.ScalarEffects p) :
    TargetPass.ScalarEffects q := fun d args act m => ok d args act (h.flat.mem_iff.mp m)

inductive Inst (E : Type)
  | loadImm (dst : Reg) (value : Word)
  | loadTableAddr (dst : Reg) (address : Word)
  | other (i : Op E)

def decode (E : Type) : Decode (Inst E) E where
  kind
    | .loadImm d _ | .loadTableAddr d _ => .materialize d
    | .other i => .other (reads i)
  op
    | .loadImm d v | .loadTableAddr d v => literal d v
    | .other i => i
  inputs x := by cases x <;> exact List.Subset.refl _
  fixed x d h := by cases x <;> cases h <;> exact ⟨_, rfl⟩

/-- No alignment, memory, branch, liveness or world assumptions.
    The uses and destinations must be those of the decoded operations. -/
theorem all_inputs (p : List (List (Inst E)))
    (nd : (definitions (lower (decode E) p)).Nodup) (pc : E → Nat) :
    trace pc (lower (decode E) (run (decode E).kind p)) = trace pc (lower (decode E) p) :=
  (moved (decode E) p).trace_eq nd pc

def scalar (E : Type) : Decode (Arithmetic.Inst E) E where
  kind
    | .calc d (.literal _) => .materialize d
    | i => .other (reads i.op)
  op := Arithmetic.Inst.op
  inputs i := by
    cases i with
    | «calc» d expr => cases expr <;> exact List.Subset.refl _
    | _ => exact List.Subset.refl _
  fixed i d h := by
    cases i with
    | «calc» x expr => cases expr <;> cases h; exact ⟨_, rfl⟩
    | _ => contradiction

def arithmetic (p : Arithmetic.Program E) := run (scalar E).kind p

theorem arithmetic_ok (p : Arithmetic.Program E) :
    Moved (Arithmetic.source p) (Arithmetic.source (arithmetic p)) := by
  rw [Arithmetic.source_eq, Arithmetic.source_eq]
  exact moved (scalar E) p

theorem scalar_ok {p : Arithmetic.Program E} (ok : Arithmetic.Legal .x86 p g c) :
    Arithmetic.Legal .x86 (arithmetic p) g c :=
  let motion := arithmetic_ok p
  ⟨motion.ssa ok.ssa, motion.routes ok.ctrl, fun _ => motion.effects (ok.effects rfl)⟩

#print axioms Moved.trace_eq
#print axioms all_inputs
#print axioms arithmetic_ok
#print axioms scalar_ok
end Optimizer.Mir.Sink

namespace Optimizer.Mir.Named.Typed
open MirDce Sir.Trace
open Flow (Scope)
variable {E : Type} {p : Input E} {ins : Scope}

def repeatCfg : Nat → Input E → Input E
  | 0, p => p
  | n+1, p => repeatCfg n (short p)

theorem cfg_preserves (ok : Legal (graph p) ins) (n : Nat) :
    Legal (graph (repeatCfg n p)) ins ∧ ∀ e r,
      observe (run (graph (repeatCfg n p))) (start (graph (repeatCfg n p)) e r) =
      observe (run (graph p)) (start (graph p) e r) := by
  induction n generalizing p with
  | zero => exact ⟨ok, fun _ _ => rfl⟩
  | succ n ih =>
    obtain ⟨post, next⟩ := ih (p := short p) (by rw [short_eq]; exact ok.preserved)
    rw [short_eq] at next
    exact ⟨post, fun e r => (next e r).trans ((all_inputs _ ok.toValid).2 e r)⟩

theorem valid (ok : Legal (graph p) ins) :
    Arithmetic.Legal .x86 (lower p) (cfg (graph p) ins) (ctrl (graph p)) := by
  constructor
  · rw [lower_eq]; exact ok.ssa
  · rw [lower_eq]; exact routes ok
  · rw [lower_eq]; exact fun _ => scalar ok.ordinary

def optimize (p : Input E) (arithmetic : List (Arithmetic.Phase .x86)) (rounds : Nat)
    (passes : List (Optimization.Phase .x86)) :=
  let q := Arithmetic.lower (Arithmetic.run (Sink.arithmetic (lower p)) arithmetic)
  Optimization.run (Copies.typed .x86 rounds q) passes

/-- Only the named input graph needs to be in SSA. Jump threading
    and reindexing construct all control and phi obligations for the
    load sinking, scalar, copy and DCE pipeline that follows. -/
theorem pipeline (ok : Legal (graph p) ins) (n : Nat) (arithmetic : List (Arithmetic.Phase .x86))
    (rounds : Nat) (passes : List (Optimization.Phase .x86)) :
    let q := repeatCfg n p
    let out := optimize q arithmetic rounds passes
    Optimization.Legal .x86 out ∧ ∀ e r,
      observe (machine (labels (graph q)) (Branch.source out)) (start (graph q) e r) =
      observe (run (graph p)) (start (graph p) e r) := by
  obtain ⟨post, same⟩ := cfg_preserves ok n
  obtain ⟨safe, preserve⟩ := Arithmetic.pipeline (Sink.scalar_ok (valid post)) arithmetic rounds passes
  refine ⟨safe, fun e r => Eq.trans ?_ (same e r)⟩
  apply lift_trace_from rfl
  intro depth
  rw [← lower_eq]
  refine (preserve _ (start_entry _ _ e r) r depth).trans ?_
  rw [(Sink.arithmetic_ok _).trace_eq (valid post).ssa.unique]
  rfl

#print axioms cfg_preserves
#print axioms valid
#print axioms pipeline
end Optimizer.Mir.Named.Typed

/- Executable counterparts of the simplify_cfg cases in mir_opt/tests/cfg.rs.
   Also observe the selected phi with a store on each control-flow path. -/
namespace Optimizer.Mir.Named.Examples
open MirDce Typed

def go (i d : Nat) : TypedBlock Word := ⟨i, [], [], .jump d⟩

def cycle : Input Word := [go 0 8, go 8 2, go 2 5, go 5 2]

def edges (p : Input Word) := p.map (fun b => (b.id, b.exit.edges))

theorem preserved_cycle : edges (short cycle) = [(0,[5]), (2,[5]), (5,[2])] := by
  decide +kernel

def table : Input Word :=
  [⟨0, [], [.calc 0 (.literal 7), .calc 1 (.literal 0), .calc 2 (.literal 0)],
    .table 0 1 2 [1,2,1,2,1,2,1,2]⟩,
   go 1 3, go 2 3, ⟨3, [], [], .ret 0⟩]

theorem folded : edges (short table) = [(0,[3]), (3,[])] := by decide +kernel

theorem pruned :
    ((Typed.optimize (short table) [] 0 [.eliminate false]).map List.length) = [1,1] := by
  decide +kernel

def diamond : Input Word :=
  [⟨0, [], [.load 0 64 id, .calc 1 (.literal 10), .calc 2 (.literal 20)],
    .branch (.reg 0) 1 2⟩,
   go 1 3, go 2 3,
   ⟨3, [⟨3, [(1,1), (2,2)]⟩],
      [.other (.other (.effect none [3] (fun _ vs => (vs.headD 0, 0))))], .ret 0⟩]

theorem kept_phi : edges (short diamond) = [(0,[1,2]), (1,[3]), (2,[3]), (3,[])] := by
  decide +kernel

def stores (w : Word) :=
  let p := graph (short diamond)
  ((trace (pc (labels p)) (program p) 3 (start p w (fun _ => 0))).map Frame.log).getLast?

theorem selects : stores 1 = some [10] ∧ stores 0 = some [20] := by decide +kernel

#print axioms preserved_cycle
#print axioms folded
#print axioms pruned
#print axioms kept_phi
#print axioms selects
end Optimizer.Mir.Named.Examples

namespace Optimizer.Mir.Sink.Examples
open MirDce

def imm : Inst Word := .loadImm 0 17
def addr : Inst Word := .loadTableAddr 1 4096
def action (reads : List Reg) : Inst Word :=
  .other (.effect none reads fun w vs => (w + vs.sum, 0))

def schedule (p : List (List (Inst Word))) :=
  (run (decode Word).kind p).map (fun xs => xs.map (fun i =>
    match (decode Word).kind i with
    | .materialize d => some d
    | .other _ => none))

def shared := [imm, addr] ++ List.replicate 4 (action []) ++ [action [0,1]]

theorem moved_both : schedule [shared] = [[none, none, none, none, some 1, some 0, none]] := by
  decide +kernel

theorem near_limit : schedule [[imm, action [], action [], action [], action [0], action [0]]] =
    [[some 0, none, none, none, none, none]] := by decide +kernel

theorem stale_position : (schedule [shared, imm :: List.replicate 7 (action [])])[1]? =
    some (some 0 :: List.replicate 7 none) := by decide +kernel

#print axioms moved_both
#print axioms near_limit
#print axioms stale_position
end Optimizer.Mir.Sink.Examples
