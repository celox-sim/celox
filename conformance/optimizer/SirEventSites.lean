import SirEventMerge

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}

/-- Keep every occurrence. Two copies of one EU contribute two
    distinct reads, even when their block inventories compare equal. -/
def accesses (u : FiniteUnit) : List Visibility.Access :=
  (allocated u).flatMap fun pc =>
    ((u.code.blocks pc).map fun b => b.instructions.map Visibility.reads).getD []

def unknown : Visibility.Access → Bool
  | .all => true
  | _ => false

variable (l : Layout)

def footprint (object : Nat) : Visibility.Access → Option ReadRanges.Range
  | .range addr lo n =>
    if l.working addr && l.object addr == object then some (lo,min l.limit (lo + n)) else none
  | .object addr =>
    if l.working addr && l.object addr == object then some (0,l.limit) else none
  | _ => none

def readers (xs : List Visibility.Access) (object : Nat) :=
  xs.filterMap (footprint l object)

def exclusive (xs : List Visibility.Access) (object : Nat) (q : ReadRanges.Range) :=
  !(xs.any unknown) && decide (q ∈ ReadRanges.exclusive (readers l xs object))

theorem full_read (xs : List Visibility.Access) (m : Visibility.Access.all ∈ xs)
    (object : Nat) (q : ReadRanges.Range) : exclusive l xs object q = false := by
  have all : xs.any unknown := List.any_eq_true.mpr ⟨_,m,rfl⟩
  simp [exclusive,all]

theorem unique_reader {xs : List Visibility.Access} {q : ReadRanges.Range}
    (accept : exclusive l xs a q) (inside : ReadRanges.has k q) :
    (readers l xs a).countP (ReadRanges.has k) = 1 :=
  ReadRanges.one_reader (of_decide_eq_true (Bool.and_eq_true_iff.mp accept).2) inside

theorem contributes {pc : Nat} {b : Block u.code.width} (hit : u.code.blocks pc = some b)
    {i : Instruction u.code.width} (m : i ∈ b.instructions) :
    Visibility.reads i ∈ accesses u := by
  refine List.mem_flatMap.mpr ⟨pc,(allocated_iff _).mpr ⟨_,hit⟩,?_⟩
  rw [hit,Option.map_some,Option.getD_some]
  exact List.mem_map_of_mem m

theorem rejects_second {pre post : List Visibility.Access} {q : ReadRanges.Range}
    (accept : exclusive l (pre ++ post) a q) (inside : ReadRanges.has k q)
    (x : ReadRanges.Range) (hx : x ∈ readers l pre a) (read : ReadRanges.has k x)
    (y : ReadRanges.Range) (hy : y ∈ readers l post a) : ¬ ReadRanges.has k y := by
  intro second
  have eq := unique_reader l accept inside
  have first := List.countP_pos_iff.mpr ⟨x,hx,read⟩
  have last := List.countP_pos_iff.mpr ⟨y,hy,second⟩
  simp only [readers,List.filterMap_append,List.countP_append] at eq first last
  omega
#print axioms full_read
#print axioms unique_reader
#print axioms contributes
#print axioms rejects_second
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}

variable (l : Layout)

theorem plain {src dst off bits : Nat} {tr : List Trigger} :
    Pending.plain l.toLayout src dst off bits tr ↔
    l.working src ∧ l.stable dst ∧ l.object src = l.object dst ∧ tr = [] ∧
      off + bits ≤ l.limit := by
  simp [Pending.plain,Projected.publication_guard,and_assoc]

def plainRange {src dst off bits : Nat} {tr : List Trigger}
    (ok : Pending.plain l.toLayout src dst off bits tr) : Publication.Range :=
  ⟨src,dst,off,bits,fun same => by
    obtain ⟨hw,hs,_⟩ := (plain l).mp ok
    exact l.distinct dst (same ▸ hw) hs⟩

def publication : Instruction w → Option Publication.Range
  | .commit src dst off bits tr =>
    if ok : Pending.plain l.toLayout src dst off bits tr then some (plainRange l ok) else none
  | _ => none

structure Candidate where
  pc : Nat
  index : Nat
  slot : Publication.Range

def sitesIn (pc : Nat) (xs : List (Instruction w)) :=
  xs.zipIdx.reverse.filterMap fun p =>
    (publication l p.1).map fun r => Candidate.mk pc p.2 r

def candidates (u : FiniteUnit) :=
  (allocated u).flatMap fun pc =>
    ((u.code.blocks pc).map fun b => sitesIn l pc b.instructions).getD []

theorem present {c : Candidate} :
    c ∈ candidates l u ↔ ∃ b, u.code.blocks c.pc = some b ∧
      ∃ i, b.instructions[c.index]? = some i ∧ publication l i = some c.slot := by
  constructor
  · intro h
    obtain ⟨pc,_,m⟩ := List.mem_flatMap.mp h
    cases e : u.code.blocks pc with
    | none => simp [e] at m
    | some b =>
      rw [e,Option.map_some,Option.getD_some] at m
      obtain ⟨⟨i,j⟩,mem,pub⟩ := List.mem_filterMap.mp m
      obtain ⟨r,hit,rfl⟩ := Option.map_eq_some_iff.mp pub
      exact ⟨b,e,i,List.mk_mem_zipIdx_iff_getElem?.mp (List.mem_reverse.mp mem),hit⟩
  · rintro ⟨b,e,i,m,hit⟩
    refine List.mem_flatMap.mpr ⟨c.pc,(allocated_iff _).mpr ⟨_,e⟩,?_⟩
    rw [e,Option.map_some,Option.getD_some]
    refine List.mem_filterMap.mpr ⟨(i,c.index),List.mem_reverse.mpr
      (List.mk_mem_zipIdx_iff_getElem?.mpr m),?_⟩
    exact Option.map_eq_some_iff.mpr ⟨c.slot,hit,rfl⟩

theorem actual {c : Candidate} (h : c ∈ candidates l u) :
    let r := c.slot
    (∃ b, u.code.blocks c.pc = some b ∧
      b.instructions[c.index]? = some (.commit r.src r.dst r.off r.bits [])) ∧
      l.working r.src ∧ l.stable r.dst ∧ l.object r.src = l.object r.dst ∧
        r.off + r.bits ≤ l.limit := by
  obtain ⟨b,e,i,m,hit⟩ := (present l).mp h
  cases i <;> try contradiction
  rw [publication] at hit
  split at hit
  · rename_i ok
    obtain ⟨hw,hs,eq,rfl,limit⟩ := (plain l).mp ok
    dsimp only
    rw [← Option.some.inj hit]
    exact ⟨⟨b,e,m⟩,hw,hs,eq,limit⟩
  · contradiction
#print axioms plain
#print axioms present
#print axioms actual
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}

variable (l : Layout) (us : List FiniteUnit)

structure Snapshot where
  graph : Option Flow
  reads : List Visibility.Access

def inspect (scope : Projected.Unified.Scope) (us : List FiniteUnit) : Snapshot :=
  let graph := match scope with
    | .single => us.head?.map (unit l)
    | .merged => remaining l us
  ⟨graph,us.flatMap accesses⟩

def snapshot := inspect l (Projected.Unified.analyze us.length) us

theorem graph_eq : (snapshot l us).graph = remaining l us := by
  cases us with
  | nil => rfl
  | cons head us =>
    cases us with
    | nil => rfl
    | cons => simp [snapshot,inspect,Projected.Unified.unified_count]

theorem reads_eq : (snapshot l us).reads = us.flatMap accesses := rfl

def publicationSpan (r : Publication.Range) := span l r.src r.off r.bits

def clear (s : Snapshot) (r : Publication.Range) :=
  match s.graph with
  | none => false
  | some g => r.bits != 0 && HazardRanges.accepted g.program l.limit (publicationSpan l r)

def sole (s : Snapshot) (r : Publication.Range) :=
  match s.graph with
  | none => false
  | some g =>
    !g.program.model.table.isEmpty &&
      exclusive l s.reads (l.object r.src) (Publication.Inline.region r)

theorem span_eq {r : Publication.Range} (fits : r.off + r.bits ≤ l.limit) :
    publicationSpan l r = ⟨l.object r.src,r.off,r.off+r.bits⟩ := by
  simp [publicationSpan,span,Projected.Coalesce.coalesce_stop,Nat.min_eq_right fits]

theorem guard {g : Flow} (eq : remaining l us = some g)
    {r : Publication.Range} (fits : r.off + r.bits ≤ l.limit) (permit : clear l (snapshot l us) r) :
    Endpoints.Safe g.program (publicationSpan l r) := by
  rw [clear,graph_eq,eq] at permit
  obtain ⟨nonempty,ok⟩ := Bool.and_eq_true_iff.mp permit
  rw [bne_iff_ne] at nonempty
  exact (HazardRanges.safe_iff _ _ _ (by rw [span_eq l fits]; exact fits)
    (by rw [span_eq l fits]; exact Nat.lt_add_of_pos_right (Nat.pos_of_ne_zero nonempty))).mp ok

theorem one_access {g : Flow} (eq : remaining l us = some g)
    {r : Publication.Range} (permit : sole l (snapshot l us) r) (inside : r.inside k) :
    (readers l (us.flatMap accesses) (l.object r.src)).countP (ReadRanges.has k) = 1 := by
  rw [sole,graph_eq,eq] at permit
  exact unique_reader l (Bool.and_eq_true_iff.mp permit).2 (decide_eq_true inside)
#print axioms graph_eq
#print axioms reads_eq
#print axioms span_eq
#print axioms guard
#print axioms one_access
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}

variable (l : Layout) (pre post : List FiniteUnit) {g : Flow} {c : Candidate}

theorem tracked (hit : c ∈ candidates l u)
    (eq : remaining l (pre ++ u :: post) = some g) :
    (⟨.committed,publicationSpan l c.slot⟩ : Endpoints.Request) ∈ g.program.requests := by
  obtain ⟨⟨b,blockHit,inst⟩,hw,hs,same,_⟩ := actual l hit
  obtain ⟨key,ops,_⟩ := original l u pre post blockHit eq
  let x : g.Node := ⟨_,key⟩
  apply g.program.contains x
  apply List.mem_filterMap.mpr
  refine ⟨.publish (publicationSpan l c.slot),?_,rfl⟩
  change _ ∈ g.ops (c.pc + offset l pre)
  rw [ops]
  refine List.mem_flatMap.mpr ⟨_,List.mem_of_getElem? inst,?_⟩
  rw [clean_commit l hw hs same]
  exact List.mem_cons_of_mem _ List.mem_cons_self

/-- Every selected bit is clean before all old-state observations,
    including faults, and on both kinds of terminal path. -/
theorem cleared (hit : c ∈ candidates l u) (eq : remaining l (pre ++ u :: post) = some g)
    (permit : clear l (snapshot l (pre ++ u :: post)) c.slot) (inside : c.slot.inside k)
    {x : g.Node} {b : Bool} (walk : Walk g.program (l.object c.slot.src) k x b) :
    let a := l.object c.slot.src
    (∀ before after e, g.ops x.val = before ++ e :: after →
      Reads a k e → before.foldl (fire a k) b = false) ∧
    (g.program.successors x = [] → (g.ops x.val).foldl (fire a k) b = false) := by
  have fits := (actual l hit).2.2.2.2
  have m := tracked l pre post hit eq
  have safe := guard l _ eq fits permit
  rw [span_eq l fits] at m safe
  exact ⟨fun _ _ _ h r => clean_read g.program m (by simp) safe inside.1 inside.2 walk h r,
    clean_exit g.program m (by simp) safe inside.1 inside.2 walk⟩

theorem event_read (hit : c ∈ candidates l u)
    (eq : remaining l (pre ++ u :: post) = some g)
    (permit : sole l (snapshot l (pre ++ u :: post)) c.slot) (inside : c.slot.inside k) :
    let r := c.slot
    (Publication.Inline.region r ∈ readers l (accesses u) (l.object r.src)) ∧
    (readers l ((pre ++ u :: post).flatMap accesses) (l.object r.src)).countP
      (ReadRanges.has k) = 1 := by
  obtain ⟨⟨b,hb,inst⟩,hw,_,_,fits⟩ := actual l hit
  refine ⟨List.mem_filterMap.mpr ⟨_,contributes hb (List.mem_of_getElem? inst),?_⟩,
    one_access l _ eq permit inside⟩
  simp [Visibility.reads,footprint,hw,Nat.min_eq_right fits,Publication.Inline.region]
#print axioms tracked
#print axioms cleared
#print axioms event_read
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}

variable (l : Layout)

def sinks (s : Snapshot) (u : FiniteUnit) :=
  (candidates l u).filter fun c => clear l s c.slot

def forwards (s : Snapshot) (u : FiniteUnit) :=
  (sinks l s u).filter fun c => sole l s c.slot

/-- Scan the prefix of this block. The other block choices ask the
    local checker to leave the block in place. -/
def chooseSite (c : Candidate) : Publication.Inline.Choice :=
  fun _ pc => if pc = c.pc then ⟨0,c.index,l.limit⟩ else ⟨0,0,l.limit⟩

def sites : Unified.Sites Snapshot where
  inspect := inspect l
  sink s v := (sinks l s v).map fun c => (c.pc,c.index)
  forward s v := (forwards l s v).map fun c => (c.slot,chooseSite l c)

theorem forward_gate {s : Snapshot} {c : Candidate} :
    c ∈ forwards l s u ↔ c ∈ candidates l u ∧ clear l s c.slot ∧ sole l s c.slot := by
  simp [forwards,sinks,and_comm]

theorem sink_gate {s : Snapshot} {pc index : Nat} :
    (pc,index) ∈ (sites l).sink s u ↔ ∃ c ∈ candidates l u,
      c.pc = pc ∧ c.index = index ∧ clear l s c.slot := by
  simp [sites,sinks,and_assoc,and_left_comm,and_comm]

theorem forward_index {s : Snapshot} {r : Publication.Range} {f : Publication.Inline.Choice}
    (m : (r,f) ∈ (sites l).forward s u) :
    ∃ c ∈ candidates l u, r = c.slot ∧ clear l s r ∧ sole l s r ∧
      f u c.pc = ⟨0,c.index,l.limit⟩ := by
  obtain ⟨c,mem,eq⟩ := List.mem_map.mp m
  obtain ⟨candidate,ok,reader⟩ := (forward_gate l).mp mem
  obtain ⟨rfl,rfl⟩ := Prod.mk.inj eq
  exact ⟨c,candidate,rfl,ok,reader,by simp [chooseSite]⟩
#print axioms forward_gate
#print axioms sink_gate
#print axioms forward_index
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}

open Dispatching Optimization

structure Settings (s : Slots.Source) (four : Bool) where
  main : Dispatching.Options s four
  filters : Dispatching.Kind → Manager → Optimization.Program (Slots.Id s) → Grouping.Filters Nat
  layout : Layout

variable (s : Slots.Source) (i : Slots.Interface s) (config : Settings s four)
variable [DecidableEq ExecutionUnit]

def options : Unified.Options s four Snapshot where
  main := config.main
  filters := config.filters
  layout := config.layout.toLayout
  sites := sites config.layout

def optimize := Unified.result s i (options s config)

theorem no_optimization (off : config.main.enabled = false) :
    optimize s i config = s.original :=
  Unified.required_only _ _ _ off

theorem all_roots (roots : Roots (Slots.Id s)) :
    Builder.Preserves (Slots.replay (s.context i) roots) four s.original (optimize s i config) :=
  Unified.any_roots _ _ _ roots

/-- Select the two complete-event passes from the post-schedule SIR.
    Both run their checked local plans on the current unit. Neither
    the publication sites nor the analysis results are inputs. -/
theorem all_inputs {V : Type} (l : Sparse.Layout) (ok : Sparse.EventOk l s.event.roots)
    (info : Slots.Interface (s.prepare l)) (settings : Settings (s.prepare l) four)
    (view : List (Nat → Cell) → V) (m : Memory) (inputs : List Input) :
    let r := s.prepare l
    let c := r.context info
    Sparse.before l four (c.view view) s.event.roots m inputs =
      observe four (c.view view) (c.program (optimize r info settings).units) m inputs :=
  Unified.all_inputs s l ok info (options _ settings) view m inputs
#print axioms no_optimization
#print axioms all_roots
#print axioms all_inputs
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {u : FiniteUnit} {four : Bool} {a k : Nat}


private def regions : Layout where
  working x := x == 2
  stable x := x == 1
  sparse x := x == 3
  object _ := 8
  limit := 255
  distinct := by intro x; simp_all
  separate := by intro x; simp_all

private def width (_ : Nat) := 8

/-- Repeated keys and a vacancy do not duplicate instructions. -/
private def small (pc : Nat) (xs : List (Instruction width)) (fail : Bool := false) : FiniteUnit where
  code := ⟨width,fun _ => false,pc,fun i =>
    if i = pc then some ⟨[],xs,if fail then .error 1 else .ret⟩ else none⟩
  keys := [pc,pc+100,pc]
  covers := by
    intro i b hit
    simp only at hit
    split at hit <;> simp_all
  valid := by
    apply FiniteUnit.valid_of_blocks
    · exact ⟨⟨[],xs,if fail then .error 1 else .ret⟩,by simp⟩
    intro i b hit e edge
    simp only at hit
    split at hit
    · cases hit
      cases fail <;> contradiction
    · contradiction

private def writeLow : Instruction width := .store 2 0 8 0 (by decide)
private def publish : Instruction width := .commit 2 1 0 8 []
private def origin := small 4 [writeLow]
private def dest := small 8 [publish]
private def oldRead := small 0 [.load 1 1 7]
private def lateRead (k : Nat) := small 6 [.load 1 2 k]
private def approved (us : List FiniteUnit) :=
  !(forwards regions (snapshot regions us) dest).isEmpty

theorem local_keys : allocated origin = [4] := by decide +kernel

#guard approved [origin,dest]
#guard approved [origin,dest,oldRead]
#guard !(approved [origin,oldRead,dest])
#guard !(approved [origin,small 2 [] true,dest])
#guard !(approved [origin,small 7 [.observedStore 1 0 0 0 (by decide) [(1,0)] []],dest])
#guard !(approved [origin,dest,lateRead 7])
#guard approved [origin,dest,lateRead 8]
#guard !(approved [origin,dest,dest])

private def here := small 4 [writeLow,publish]
#guard ((sites regions).forward (snapshot regions [here]) here).length == 1
#guard ((sites regions).sink (snapshot regions [origin,oldRead,dest]) dest).isEmpty

private def redirected :=
  match (sites regions).forward (snapshot regions [here]) here with
  | [(r,f)] =>
    match Publication.Inline.apply r (f here 4) [writeLow,publish] with
    | [.store 1 0 8 0 _] => true
    | _ => false
  | _ => false

#guard redirected
#print axioms local_keys
end Optimizer.Sir.Execution.EventGraph
