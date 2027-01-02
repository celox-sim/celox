import SirHazardRanges

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {x k n : Nat}

/-- The relative regions are distinct. Different regioned addresses
    can denote one absolute object. The limit is usize::MAX. -/
structure Layout extends Pending.Layout where
  sparse : Nat → Bool
  separate : ∀ a, sparse a → working a = false ∧ stable a = false

variable (l : Layout)

def staged (a : Nat) := l.working a || l.sparse a

def span (a k n : Nat) : Interval := ⟨l.object a,k,Projected.Coalesce.stop l.limit k n⟩

def whole (a : Nat) : Interval := ⟨l.object a,0,l.limit⟩

def read (a k n : Nat) : List Endpoints.Event :=
  if l.stable a then [.observe (some (span l a k n))]
  else if l.working a then [.input (span l a k n)] else []

def write (a k n : Nat) : List Endpoints.Event :=
  if staged l a then [.stage (span l a k n)]
  else if l.stable a then [.observe (some (span l a k n))] else []

def transfer (a b k n : Nat) : List Endpoints.Event :=
  if l.stable b then
    if staged l a && l.object a == l.object b then
      if l.sparse a && k == 0 then [.flush (span l a k n)]
      else [.publish (span l a k n)]
    else [.observe (some (span l b k n))]
  else []

/-- Static operands use the same read-before-write order as the
    analysis. Opaque effects can both observe and dirty every object.
    A trigger-only store observes the entire alias at this abstraction. -/
def events : Instruction w → List Endpoints.Event
  | .load d a k => read l a k (w d)
  | .store a k n .. => write l a k n
  | .observedStore a k n _ _ tr sites =>
    let trigger := n == 0 && l.stable a && Projected.storeReads n tr.isEmpty sites.isEmpty
    (if trigger then [.observe (some (whole l a))] else []) ++ write l a k n
  | .commit a b k n _ => read l a k n ++ transfer l a b k n
  | .localOp (.other (.region _)) | .effect .. | .pureOp .. => [.opaqueAccess]
  | _ => []

theorem exclusive_region (h : l.stable x) : staged l x = false := by
  have hw := Bool.eq_false_iff.mpr fun g => l.distinct x g h
  have hs := Bool.eq_false_iff.mpr fun g => Bool.false_ne_true ((l.separate x g).2.symm.trans h)
  simp [staged,hw,hs]

theorem trigger_only (h : l.stable x) (r : Nat) (fit : 0 ≤ w r) (t : Trigger)
    (ts : List Trigger) (sites : List Nat) :
    events l (.observedStore x k 0 r fit (t::ts) sites) =
      [.observe (some (whole l x)),.observe (some (span l x k 0))] := by
  simp [events,Projected.storeReads,write,exclusive_region l h,h]

theorem clean_commit {b : Nat} (hw : l.working x) (hs : l.stable b)
    (eq : l.object x = l.object b) (tr : List Trigger) :
    events (w := w) l (.commit x b k n tr) = [.input (span l x k n),.publish (span l x k n)] := by
  have ht := Bool.eq_false_iff.mpr (l.distinct x hw)
  have ha := Bool.eq_false_iff.mpr fun g => Bool.false_ne_true ((l.separate x g).1.symm.trans hw)
  simp [events,read,transfer,staged,hw,hs,ht,ha,eq]

theorem sparse_commit {b : Nat} (sp : l.sparse x) (hs : l.stable b)
    (eq : l.object x = l.object b) (tr : List Trigger) :
    events (w := w) l (.commit x b 0 n tr) = [.flush (span l x 0 n)] := by
  obtain ⟨hw,ht⟩ := l.separate x sp
  simp [events,read,transfer,staged,hw,hs,ht,sp,eq]
#print axioms exclusive_region
#print axioms trigger_only
#print axioms clean_commit
#print axioms sparse_commit
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {x k n : Nat}

/-- None identifies a normal return, which can be connected to the
    next unit. An error is terminal even inside a merged event. -/
def route : Terminator → Option (List Nat)
  | .ret => none
  | .error _ => some []
  | .jump j => some [j.target]
  | .branch _ left right => some [left.target,right.target]
  | .switch _ cs fallback => some (cs.map Prod.snd ++ [fallback])

theorem edge_iff (term : Terminator) (x : Nat) :
    x ∈ (route term).getD [] ↔ ∃ e ∈ successors term, e.target = x := by
  rw [← List.mem_map (f := Edge.target)]
  cases term <;> simp [route,successors,List.map_map,Function.comp_def,or_comm]

theorem chosen {term : Terminator} {s : Frame w} {e : Edge} (h : choose term s = .inl e) :
    e.target ∈ (route term).getD [] :=
  (edge_iff _ _).mpr ⟨e,choose_mem h,rfl⟩

theorem stops (t : Terminator) :
    route t = none ↔ t = .ret := by cases t <;> simp [route]

theorem faults (t : Terminator) :
    route t = some [] ↔ ∃ c, t = .error c := by cases t <;> simp [route]

structure Flow where
  keys : List Nat
  entry : Nat
  next : Nat → Option (List Nat)
  ops : Nat → List Endpoints.Event
  distinct : keys.Nodup
  start : entry ∈ keys
  closed : ∀ p ∈ keys, (next p).getD [] ⊆ keys

variable (g : Flow)

abbrev Flow.Node := {p // p ∈ g.keys}

def Flow.program : Endpoints.Program g.Node where
  nodes := g.keys.attach
  all _ := List.mem_attach _ _
  entry := ⟨g.entry,g.start⟩
  successors p :=
    ((g.next p.val).getD []).attach.map fun y => ⟨y.val,g.closed p.val p.property y.property⟩
  events p := g.ops p.val

theorem follows (p q : g.Node) :
    q ∈ g.program.successors p ↔ q.val ∈ (g.next p.val).getD [] := by
  simp [Flow.program,Subtype.ext_iff]
#print axioms edge_iff
#print axioms chosen
#print axioms stops
#print axioms faults
#print axioms follows
end Optimizer.Sir.Execution.EventGraph

namespace Optimizer.Sir.Execution.EventGraph
open Hazards Endpoints
variable {w : Nat → Nat} {x k n : Nat}

variable (l : Layout) (u : FiniteUnit)

/-- FiniteUnit.keys is a covering list. Filter vacant slots and erase
    repeated keys before counting physical instructions. -/
def allocated := (u.keys.filter fun i => (u.code.blocks i).isSome).eraseDups

theorem allocated_iff {i : Nat} :
    i ∈ allocated u ↔ ∃ b, u.code.blocks i = some b := by
  simp only [allocated,List.mem_eraseDups,List.mem_filter,Option.isSome_iff_exists]
  exact ⟨And.right,fun ⟨b,hit⟩ => ⟨u.covers i b hit,b,hit⟩⟩

def unit : Flow where
  keys := allocated u
  entry := u.code.entry
  next pc := (u.code.blocks pc).bind fun b => route b.term
  ops pc := ((u.code.blocks pc).map fun b => b.instructions.flatMap (events l)).getD []
  distinct := GroupCache.unique _
  start := (allocated_iff _).mpr u.entry_block
  closed := by
    intro pc mem y next
    obtain ⟨b,hb⟩ := (allocated_iff _).mp mem
    rw [hb,Option.bind_some,edge_iff] at next
    obtain ⟨e,edge,rfl⟩ := next
    obtain ⟨_,hit,_⟩ := FiniteUnit.target_block hb edge
    exact (allocated_iff _).mpr ⟨_,hit⟩

theorem block {pc : Nat} {b : Block u.code.width} (hit : u.code.blocks pc = some b) :
    pc ∈ (unit l u).keys ∧ (unit l u).next pc = route b.term ∧
      (unit l u).ops pc = b.instructions.flatMap (events l) :=
  ⟨(allocated_iff _).mpr ⟨_,hit⟩,by simp [unit,hit]⟩

theorem position {pc : Nat} {b : Block u.code.width} (hit : u.code.blocks pc = some b)
    {pre post : List (Instruction u.code.width)} {i : Instruction u.code.width}
    (occurs : b.instructions = pre ++ i :: post) :
    (unit l u).ops pc =
      pre.flatMap (events l) ++ events l i ++ post.flatMap (events l) := by
  rw [(block l u hit).2.2,occurs,List.flatMap_append,List.flatMap_cons,List.append_assoc]
#print axioms allocated_iff
#print axioms block
#print axioms position
end Optimizer.Sir.Execution.EventGraph
