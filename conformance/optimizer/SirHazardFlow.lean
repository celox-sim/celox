import SirHazards
import SirSegments

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

open RoundTrip

def size (count : Nat) := (count + Projected.Hazard.span - 1) / Projected.Hazard.span

theorem capacity (count i : Nat) (inside : i < count) : i / 64 < size count := by
  rw [size,Projected.Hazard.hazard_span]
  omega

def expand (x : Words n) : Segments.Words := fun i => if h : i < n then x ⟨i,h⟩ else 0

def pack (n : Nat) (x : Segments.Words) : Words n := fun i => x i

def read (x : Words n) (i : Nat) := Segments.value (expand x) i

theorem access (x : Words n) (i : Fin n) (k : Fin 64) :
    read x (i.val*64+k.val) = test x i k := by
  have div : (i.val*64+k.val) / 64 = i.val := by omega
  have rem : (i.val*64+k.val) % 64 = k.val := by omega
  simp only [read,Segments.value,div,rem,expand,i.isLt,↓reduceDIte,test]

theorem subset {x y : Words n} (h : Covers (some x) (some y)) (i : Nat)
    (on : read x i) : read y i := by
  by_cases valid : i / 64 < n
  · let j : Fin n := ⟨i/64,valid⟩
    let k : Fin 64 := ⟨i%64,by omega⟩
    have eq : i = j.val*64+k.val := by simp only [j,k]; omega
    rw [eq,access] at on ⊢
    exact h (some (j,k)) on
  · simp [read,Segments.value,expand,valid] at on

theorem of_subset {x y : Words n} (inc : ∀ i, i/64 < n → read x i → read y i) :
    Covers (some x) (some y) := by
  rintro (_ | ⟨j,k⟩) h
  · rfl
  · change test x j k at h
    change test y j k
    rw [← access] at h ⊢
    exact inc _ (by omega) h

def fill (x : Words n) (lo hi : Nat) (b : Bool) :=
  pack n (Segments.fill (expand x) lo hi b)

theorem update_read (x : Words n) (lo hi : Nat) (b : Bool) {i : Nat} (present : i/64 < n) :
    read (fill x lo hi b) i = if lo ≤ i ∧ i < hi then b else read x i := by
  have hit : read (fill x lo hi b) i = Segments.value (Segments.fill (expand x) lo hi b) i := by
    simp only [read,Segments.value,expand,fill,pack,present,↓reduceDIte]
  rw [hit,Segments.marked]
  rfl

theorem fill_mono {x y : Words n} (inc : Covers (some x) (some y)) (lo hi : Nat) (b : Bool) :
    Covers (some (fill x lo hi b)) (some (fill y lo hi b)) := by
  apply of_subset
  intro i valid
  rw [update_read _ _ _ _ valid,update_read _ _ _ _ valid]
  split
  · exact id
  · exact subset inc i
#print axioms capacity
#print axioms access
#print axioms subset
#print axioms of_subset
#print axioms update_read
#print axioms fill_mono
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

open RoundTrip

structure Interval where
  object : Nat
  lo : Nat
  hi : Nat
  deriving DecidableEq

def Interval.atBit (r : Interval) (a k : Nat) := r.object = a ∧ r.lo ≤ k ∧ k < r.hi

abbrev SegmentsByBit := List Interval

def clip (s : Interval) (observation : Option Interval) : Option Interval :=
  match observation with
  | none => some s
  | some r =>
    if r.object = s.object then
      (Projected.segmentClip r.lo r.hi s.lo s.hi).map fun q => ⟨s.object,q.1,q.2⟩
    else none

theorem clipped (s : Interval) (q : Option Interval) (a k : Nat) :
    (∃ r, clip s q = some r ∧ r.atBit a k) ↔
      s.atBit a k ∧ ∀ t, q = some t → t.atBit a k := by
  cases q with
  | none => simp [clip]
  | some t =>
    rw [clip]
    split
    · rename_i eq
      rw [Projected.segment_clip]
      split
      · simp [Interval.atBit,eq]
        omega
      · simp [Interval.atBit,eq]
        grind
    · rename_i ne
      simp [Interval.atBit]
      grind

def sample (q : Option Interval) (x : Words n) (s : Interval × Nat) :=
  if Projected.segmentRead q.isNone (expand x (s.2 / 64)) s.2 then clip s.1 q else none

def record (t : SegmentsByBit) (q : Option Interval) (x : Words n) :=
  t.zipIdx.filterMap (sample q x)

theorem sample_iff (q : Option Interval) (x : Words n) (s : Interval × Nat) (r : Interval) :
    sample q x s = some r ↔ read x s.2 ∧ clip s.1 q = some r := by
  rw [sample,Segments.test]
  unfold read
  split <;> simp_all

theorem recorded (t : SegmentsByBit) (q : Option Interval) (x : Words n) (a k : Nat) :
    (∃ r ∈ record t q x, r.atBit a k) ↔
      ∃ s ∈ t.zipIdx, read x s.2 ∧ s.1.atBit a k ∧ ∀ v, q = some v → v.atBit a k := by
  constructor
  · rintro ⟨r,m,h⟩
    obtain ⟨s,mem,found⟩ := List.mem_filterMap.mp m
    obtain ⟨on,cap⟩ := (sample_iff _ _ _ _).mp found
    exact ⟨s,mem,on,(clipped _ _ _ _).mp ⟨r,cap,h⟩⟩
  · rintro ⟨s,m,on,hit⟩
    obtain ⟨r,cap,h⟩ := (clipped _ _ _ _).mpr hit
    exact ⟨r,List.mem_filterMap.mpr ⟨s,m,(sample_iff _ _ _ _).mpr ⟨on,cap⟩⟩,h⟩

theorem record_mono {x y : Words n} (inc : Covers (some x) (some y)) (t : SegmentsByBit)
    (q : Option Interval) : record t q x ⊆ record t q y := by
  intro r h
  obtain ⟨s,mem,found⟩ := List.mem_filterMap.mp h
  obtain ⟨on,cap⟩ := (sample_iff _ _ _ _).mp found
  exact List.mem_filterMap.mpr ⟨s,mem,(sample_iff _ _ _ _).mpr ⟨subset inc _ on,cap⟩⟩
#print axioms clipped
#print axioms sample_iff
#print axioms recorded
#print axioms record_mono
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

inductive Update where
  | store
  | publish
  | sparse
  | call

def Update.flag : Update → Bool
  | .store => Projected.Hazard.staged
  | .publish => Projected.Hazard.published
  | .sparse => Projected.Hazard.sparse
  | .call => Projected.Hazard.called

inductive Action where
  | observe (q : Option Interval)
  | assign (kind : Update) (lo hi : Nat)
  | opaqueAccess

def Action.apply (t : SegmentsByBit) (x : Words n) : Action → Words n × List Interval
  | .observe q => (x,record t q x)
  | .assign kind lo hi => (fill x lo hi kind.flag,[])
  | .opaqueAccess => (fun _ => Projected.Hazard.unknown,record t none x)

def Related (a b : Words n × List Interval) :=
  Covers (some a.1) (some b.1) ∧ a.2 ⊆ b.2

theorem Action.mono (op : Action) (t : SegmentsByBit) {x y : Words n}
    (inc : Covers (some x) (some y)) : Related (op.apply t x) (op.apply t y) := by
  cases op with
  | observe => exact ⟨inc,record_mono inc _ _⟩
  | assign => exact ⟨fill_mono inc _ _ _,fun _ => id⟩
  | opaqueAccess => exact ⟨.refl _,record_mono inc _ _⟩

def transfer (t : SegmentsByBit) : List Action → Words n → Words n × List Interval
  | [], x => (x,[])
  | op :: ops, x =>
    let (y,rs) := op.apply t x
    let (z,ss) := transfer t ops y
    (z,rs ++ ss)

theorem transfer_mono (t : SegmentsByBit) (ops : List Action) {x y : Words n}
    (inc : Covers (some x) (some y)) : Related (transfer t ops x) (transfer t ops y) := by
  induction ops generalizing x y with
  | nil => exact ⟨inc,fun _ => id⟩
  | cons op ops ih =>
    obtain ⟨more,first⟩ := op.mono t inc
    obtain ⟨out,rest⟩ := ih more
    refine ⟨out,?_⟩
    intro v m
    exact List.mem_append.mpr ((List.mem_append.mp m).imp (fun h => first h) fun h => rest h)

theorem transfer_append (t : SegmentsByBit) (xs ys : List Action) (x : Words n) :
    transfer t (xs ++ ys) x =
      let (y,r) := transfer t xs x
      let (z,s) := transfer t ys y
      (z,r ++ s) := by
  induction xs generalizing x with
  | nil => simp [transfer]
  | cons op ops ih => simp only [List.cons_append,transfer,ih,List.append_assoc]
#print axioms Action.mono
#print axioms transfer_mono
#print axioms transfer_append
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

/-- The solver tracks program points on the finite CFG, including
    backedges. Each terminal block also checks pending segments. -/
structure Model (α : Type) where
  nodes : List α
  all : ∀ a, a ∈ nodes
  entry : α
  successors : α → List α
  table : SegmentsByBit
  actions : α → List Action

variable (p : Model α)

def Model.code (a : α) :=
  p.actions a ++ if (p.successors a).isEmpty then [.observe none] else []

def Model.graph : Graph α Interval (size p.table.length) where
  nodes := p.nodes
  all := p.all
  entry := p.entry
  successors := p.successors
  transfer a := transfer p.table (p.code a)

theorem Model.monotone : Monotone p.graph := fun _ _ _ inc => transfer_mono _ _ inc

variable [DecidableEq α]

def Model.hazards := (solve p.graph).reported

theorem Model.coverage {a x} (atBlock : Arrival p.graph a x) :
    (transfer p.table (p.code a) x).2 ⊆ p.hazards :=
  reports_all p.graph p.monotone atBlock

theorem Model.observed {a x} (atBlock : Arrival p.graph a x) {xs ys : List Action}
    {op : Action} (atOp : p.code a = xs ++ op :: ys) {q : Option Interval}
    (watch : op = .observe q ∨ (op = .opaqueAccess ∧ q = none))
    {s : Interval × Nat} (row : s ∈ p.table.zipIdx) {obj k : Nat} (bit : s.1.atBit obj k)
    (pending : read (transfer p.table xs x).1 s.2)
    (overlap : ∀ v, q = some v → v.atBit obj k) :
    ∃ r ∈ p.hazards, r.atBit obj k := by
  obtain ⟨r,m,h⟩ := (recorded p.table q (transfer p.table xs x).1 obj k).mpr
    ⟨s,row,pending,bit,overlap⟩
  refine ⟨r,Model.coverage p atBlock ?_,h⟩
  rw [atOp,transfer_append]
  apply List.mem_append_right
  rw [transfer]
  apply List.mem_append_left
  rcases watch with rfl | ⟨rfl,rfl⟩ <;> exact m

theorem Model.on_exit {a x} (atBlock : Arrival p.graph a x) (endHere : p.successors a = [])
    {s : Interval × Nat} (row : s ∈ p.table.zipIdx) {obj k : Nat} (bit : s.1.atBit obj k)
    (pending : read (transfer p.table (p.actions a) x).1 s.2) :
    ∃ r ∈ p.hazards, r.atBit obj k :=
  Model.observed p atBlock (xs := p.actions a) (ys := []) (op := .observe none)
    (by simp [Model.code,endHere]) (.inl rfl) row bit pending (by simp)
#print axioms Model.monotone
#print axioms Model.coverage
#print axioms Model.observed
#print axioms Model.on_exit
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable (t : SegmentsByBit) (x : Words n)

def Update.marks : Update → Bool
  | .store | .call => true
  | .publish | .sparse => false

theorem classified (kind : Update) : kind.flag = kind.marks := by
  cases kind <;> rfl

theorem assigned (kind : Update) (lo hi : Nat) {i : Nat} (valid : i / 64 < n) :
    read ((Action.assign kind lo hi).apply t x).1 i =
      if lo ≤ i ∧ i < hi then kind.marks else read x i := by
  rw [Action.apply]
  exact (update_read _ _ _ _ valid).trans (by rw [classified])

theorem full {i : Nat} (valid : i / 64 < n) :
    read (Action.opaqueAccess.apply t x).1 i := by
  simp only [read,RoundTrip.Segments.value,expand,valid,Action.apply,↓reduceDIte]
  rw [Projected.Hazard.hazard_unknown,BitVec.getLsbD_not]
  simp [show i%64 < 64 by omega]

/-- Reference behaviour for one segment, independent of word packing. -/
def advance (i : Nat) (on : Bool) : Action → Bool
  | .assign kind lo hi => if lo ≤ i ∧ i < hi then kind.marks else on
  | .observe _ => on
  | .opaqueAccess => true

theorem precise {i : Nat} (valid : i / 64 < n) (ops : List Action) :
    read (transfer t ops x).1 i = ops.foldl (advance i) (read x i) := by
  induction ops generalizing x with
  | nil => rfl
  | cons op ops ih =>
    rw [List.foldl_cons]
    change read (transfer t ops (op.apply t x).1).1 i = _
    rw [ih]
    apply congrArg (List.foldl (advance i) · ops)
    cases op with
    | assign => exact assigned t x _ _ _ valid
    | observe => rfl
    | opaqueAccess => exact full t x valid

theorem allocated {s : Interval × Nat} (row : s ∈ t.zipIdx) :
    s.2 / 64 < size t.length :=
  capacity _ _ (by simpa using List.snd_lt_of_mem_zipIdx row)

theorem initial (i : Nat) : read (zeros (n := n)) i = false := by
  unfold read RoundTrip.Segments.value expand
  split <;> simp [zeros,Projected.Hazard.hazard_initial]
#print axioms classified
#print axioms assigned
#print axioms full
#print axioms precise
#print axioms allocated
#print axioms initial
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable (p : Model α)

/-- One unpacked flag along an arbitrary finite control-flow path.
    This specification makes no reference to a queue, a packed word,
    a join or the result returned by the solver. -/
inductive Path (p : Model α) (i : Nat) : α → Bool → Prop where
  | entry : Path p i p.entry false
  | edge {a z b} : Path p i a b → z ∈ p.successors a →
      Path p i z ((p.code a).foldl (advance i) b)

theorem path_bit {s : Interval × Nat} (row : s ∈ p.table.zipIdx)
    {a b} (path : Path p s.2 a b) :
    ∃ x, Arrival p.graph a x ∧ read x s.2 = b := by
  induction path with
  | entry => exact ⟨_,.start,initial _⟩
  | @edge a z b path step ih =>
    obtain ⟨x,seen,rfl⟩ := ih
    exact ⟨_,.edge seen step,precise p.table x (allocated p.table row) _⟩

variable [DecidableEq α]

theorem all_paths {s : Interval × Nat} (row : s ∈ p.table.zipIdx)
    {obj k : Nat} (bit : s.1.atBit obj k) {a b} (path : Path p s.2 a b)
    {xs ys : List Action} {op : Action} (atOp : p.code a = xs ++ op :: ys)
    (pending : xs.foldl (advance s.2) b = true) {q : Option Interval}
    (watch : op = .observe q ∨ (op = .opaqueAccess ∧ q = none))
    (overlap : ∀ v, q = some v → v.atBit obj k) :
    ∃ r ∈ p.hazards, r.atBit obj k := by
  obtain ⟨x,h,rfl⟩ := path_bit p row path
  apply p.observed h atOp watch row bit _ overlap
  rw [precise p.table x (allocated p.table row)]
  exact pending

theorem terminal {s : Interval × Nat} (row : s ∈ p.table.zipIdx)
    {obj k : Nat} (bit : s.1.atBit obj k) {a b} (path : Path p s.2 a b)
    (exit : p.successors a = []) (pending : (p.actions a).foldl (advance s.2) b = true) :
    ∃ r ∈ p.hazards, r.atBit obj k :=
  all_paths p row bit path (ys := []) (op := .observe none)
    (by simp [Model.code,exit]) pending (.inl rfl) (by simp)
#print axioms path_bit
#print axioms all_paths
#print axioms terminal
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

private def cycle : Model Bool where
  nodes := [false,true]
  all := by intro b; cases b <;> simp
  entry := false
  successors := fun a => if a then [false,false] else [true]
  table := (List.range 63).map (fun i => ⟨4,i,i+1⟩) ++ [⟨7,8,16⟩,⟨7,16,24⟩]
  actions := fun a =>
    if a then [.assign .store 63 65]
    else [.observe (some ⟨7,19,32⟩),.assign .publish 64 65]

theorem above_word : read (transfer cycle.table (cycle.actions true)
    (zeros (n := size cycle.table.length))).1 64 := by
  rw [precise _ _ (by decide),initial]
  rfl

/-- The first visit reads an unmarked value. The backedge from the
    second node exposes an overlapping read on the very next visit. -/
theorem backedge : ∃ r ∈ cycle.hazards, r.atBit 7 19 := by
  have first : Path cycle 64 false false := .entry
  have second : Path cycle 64 true false := .edge first (by decide)
  have again : Path cycle 64 false true := .edge second (by decide)
  have row : (⟨7,16,24⟩,64) ∈ cycle.table.zipIdx :=
    List.mk_mem_zipIdx_iff_getElem?.mpr (by decide)
  exact all_paths cycle row ⟨rfl,by decide,by decide⟩ again (xs := []) (ys := [.assign .publish 64 65])
    (op := .observe (some ⟨7,19,32⟩)) rfl rfl (.inl rfl)
    (by intro v e; cases e; exact ⟨rfl,by decide,by decide⟩)

theorem sparse_flush (flag : Bool) :
    [Action.assign .store 63 65,.assign .sparse 64 65].foldl (advance 64) flag = false := by rfl

theorem in_flight (flag : Bool) :
    [Action.assign .call 63 65,.assign .publish 64 65].foldl (advance 63) flag = true := by rfl
#print axioms above_word
#print axioms backedge
#print axioms sparse_flush
#print axioms in_flight
end Optimizer.Sir.Execution.Hazards
