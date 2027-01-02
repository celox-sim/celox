import SirPacking
import SirPlane
import SirScatterSlice
import SirScatterStore

namespace Optimizer.Sir.Execution.Scatter.Recognize
open Typed Source Match Projected.Scatter.Plan
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {r i x y n count limit start k width : Nat} {m : Choice}

abbrev Element := Nat → Index.Shape

structure Span where
  start : Nat
  width : Nat
  packed : Nat

structure Sink extends Span where
  addr : Nat
  triggers : List Trigger
  sites : List Nat

variable {w : Nat → Nat} {t : Group.Destination} {targets : List Group.Destination}
  {line : Instruction w} {lines : List (Instruction w)} {span : Span} {shape : Element}

def store? : Instruction w → Option Sink
  | .store addr k n r _ => some ⟨⟨k,n,r⟩,addr,[],[]⟩
  | .observedStore addr k n r _ ts cs => some ⟨⟨k,n,r⟩,addr,ts,cs⟩
  | _ => none

def candidate (shape : Element) (p : Span) (row : Instruction w) : Option Group.Destination := do
  let q ← store? row
  if differentStart q.start p.start || differentWidth q.width p.width ||
     differentPacked q.packed p.packed || notifyNext q.triggers.isEmpty || captureNext q.sites.isEmpty
  then none else some ⟨q.addr,shape q.addr⟩

theorem candidate_ok (hit : candidate shape span line = some t) :
    span.width ≤ w span.packed ∧ t.shape = shape t.a ∧
    ∀ (s : Frame w) (four : Bool) (sign : Nat → Bool), execute four sign line s =
      ([],{s with world := store s.world t.a span.start span.width (unpack (s.regs span.packed))},none) := by
  cases line <;>
    simp [candidate,store?,differentStart,differentWidth,differentPacked,notifyNext,captureNext] at hit
  · obtain ⟨⟨⟨rfl,rfl⟩,rfl⟩,rfl⟩ := hit
    exact ⟨by assumption,rfl,fun _ _ _ => rfl⟩
  · obtain ⟨⟨⟨⟨⟨rfl,rfl⟩,rfl⟩,rfl⟩,rfl⟩,rfl⟩ := hit
    exact ⟨by assumption,rfl,by simp [execute,storeEvents]⟩

def collect (shape : Element) (span : Span) : List (Instruction w) → Option (List Group.Destination)
  | [] => some []
  | row::rows => do
    let t ← candidate shape span row
    let ts ← collect shape span rows
    some (t::ts)

theorem collect_ok (hit : collect shape span lines = some targets) :
    targets.length = lines.length ∧
    (lines ≠ [] → span.width ≤ w span.packed) ∧
    (∀ t ∈ targets, t.shape = shape t.a) ∧
    ∀ (s : Frame w) (four : Bool) (sign : Nat → Bool), body four sign lines s =
      ([],{s with world := Group.write targets s.world span.start span.width (unpack (s.regs span.packed))}, none) := by
  induction lines generalizing targets with
  | nil =>
    simp [collect] at hit
    subst targets
    simp [body,Group.write]
  | cons row rows ih =>
    obtain ⟨t,found,ts,tail,rfl⟩ :
        ∃ t, candidate shape span row = some t ∧ ∃ ts, collect shape span rows = some ts ∧ t::ts = targets := by
      simpa [collect,Option.bind_eq_some_iff] using hit
    obtain ⟨len,_,ok,exec⟩ := ih tail
    obtain ⟨fit,sh,step⟩ := candidate_ok found
    refine ⟨by simp [len],fun _ => fit,by simpa [sh] using ok,?_⟩
    intro s four sign
    rw [body,step]
    simp only [exec,List.nil_append]
    rfl
#print axioms candidate_ok
#print axioms collect_ok
end Optimizer.Sir.Execution.Scatter.Recognize

namespace Optimizer.Sir.Execution.Scatter.Recognize
open Typed Source Match Projected.Scatter.Plan
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {r i x y n count limit start k width : Nat} {m : Choice}

structure Writes where
  region : Span
  targets : List Group.Destination

variable {w : Nat → Nat} {shape : Element} {rows : List (Instruction w)} {group : Writes}

/-- The use count picks the length. The proof is independent of that
    analysis, since every removed row is checked again. -/
def sinks (limit : Nat) (shape : Element) (uses : Nat → Nat) (rows : List (Instruction w))
    (index : Nat) : Option Writes := do
  let line ← rows[index]?
  let q ← store? line
  if notify q.triggers.isEmpty || capture q.sites.isEmpty || empty q.width then none else
  let count := uses q.packed
  let stop := afterGroup index count
  if q.start + q.width > limit ∨ stop > limit ∨ stop > rows.length then none else
  let ts ← collect shape q.toSpan ((rows.drop index).take count)
  some ⟨q.toSpan,ts⟩

def runGroup (p : Writes) (s : Frame w) :=
  let b := p.region
  Group.write p.targets s.world b.start b.width (unpack (s.regs b.packed))

structure Stores (rows : List (Instruction w)) (shape : Element) (index : Nat)
    (p : Writes) : Prop where
  fits : p.region.width ≤ w p.region.packed
  inBounds : index + p.targets.length ≤ rows.length
  elements : ∀ t ∈ p.targets, t.shape = shape t.a
  effect : ∀ (s : Frame w) four sign,
    body four sign ((rows.drop index).take p.targets.length) s =
      ([],{s with world := runGroup p s},none)

theorem sinks_ok {uses : Nat → Nat} (hit : sinks limit shape uses rows i = some group) :
    Stores rows shape i group ∧ group.targets.length = uses group.region.packed ∧
      0 < group.region.width ∧ group.region.start + group.region.width ≤ limit := by
  unfold sinks at hit
  obtain ⟨row,_,tail⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨q,first,eligible⟩ := Option.bind_eq_some_iff.mp tail
  split at eligible <;> try contradiction
  next silent =>
    dsimp only at eligible
    split at eligible <;> try contradiction
    next bounds =>
      obtain ⟨ts,found,res⟩ := Option.bind_eq_some_iff.mp eligible
      injection res with eq
      subst group
      have fits : q.width ≤ w q.packed := by
        cases row <;> simp [store?] at first <;> subst q <;> assumption
      simp [notify,capture,empty] at silent
      simp [afterGroup] at bounds
      have count : ts.length = uses q.packed := by
        have len := (collect_ok found).1
        rw [len,List.length_take,List.length_drop]
        omega
      refine ⟨⟨fits,?_,?_,?_⟩,count,?_,bounds.1⟩
      · change i+ts.length ≤ _
        omega
      · exact (collect_ok found).2.2.1
      · intro s four sign
        simpa only [count,runGroup] using (collect_ok found).2.2.2 s four sign
      · exact Nat.pos_of_ne_zero silent.2

def elements (shape : List Index.Shape) (n start : Nat) :=
  match shape.findSome? id with
  | none => true
  | some e => !(wrongElement e n || misaligned start e ||
      shape.any (fun t => t.any (fun k => wrongArray k e)))

theorem arrays {shapes : List Index.Shape} (hit : elements shapes n start = true) :
    ∀ t ∈ shapes, Index.legal n start t := by
  intro t mem
  cases t with
  | none => trivial
  | some k =>
    unfold elements at hit
    split at hit
    · next no =>
        have bad := List.findSome?_eq_none_iff.mp no _ mem
        contradiction
    · simp [wrongElement,misaligned,wrongArray] at hit
      rcases hit with ⟨⟨rfl,h⟩,all⟩
      have eq := all _ mem
      simp at eq
      exact ⟨eq,eq.symm ▸ Nat.dvd_of_mod_eq_zero h⟩
#print axioms sinks_ok
#print axioms arrays
end Optimizer.Sir.Execution.Scatter.Recognize

namespace Optimizer.Sir.Execution.Scatter.Recognize
open Typed Source Match Projected.Scatter.Plan
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {r i x y n count limit start k width : Nat} {m : Choice}

abbrev Facts := Option (Nat → Bool)

def mark (facts : Facts) := facts.getD (fun _ => true)

def unclear (facts : Facts) (m : Choice) :=
  let known := mark facts
  rejectUnclear facts (!known m.test.selector || !known m.base.1 ||
    missingGate m.gate (!known (m.gate.getD m.test.selector)))

variable {facts : Facts}

theorem inputs_clear (safe : Plane.Safe (mark facts) s a)
    (correct : Correct (u := u) a s n r m) (ok : unclear facts m = false) :
    Source.Clear (u := u) s m := by
  obtain ⟨g,sel,_,root,_⟩ := correct
  refine ⟨safe _ sel ?_,safe _ root ?_,fun i h => safe _ (g _ h) ?_⟩
  · cases facts <;> simp [unclear,mark,rejectUnclear] at ok ⊢
    exact ok.1.1
  · cases facts <;> simp [unclear,mark,rejectUnclear] at ok ⊢
    exact ok.1.2
  · cases facts <;> simp [unclear,mark,rejectUnclear,missingGate,show m.gate = some i from h] at ok ⊢
    exact ok.2

def outOfLine (limit n i : Nat) (first other : Choice) : Bool :=
  let offset := laneOffset n i
  decide (limit < offset) || mismatchGate other.gate first.gate ||
  mismatchSelector other.test.selector first.test.selector || mismatchValue other.value first.value ||
  decide (2^64 ≤ first.test.literal+i) || mismatchKey other.test.literal (first.test.literal+i) ||
  mismatchRoot other.base.1 first.base.1 || decide (limit < baseBit first.base.2 offset) ||
  mismatchOffset other.base.2 (baseBit first.base.2 offset)

def atIndex (m : Choice) (n i : Nat) : Choice :=
  ⟨m.gate,⟨m.test.selector,m.test.literal+i⟩,m.value,(m.base.1,m.base.2+n*i)⟩

theorem at_lane {other : Choice} (same : outOfLine limit n i m other = false) :
    other = atIndex m n i := by
  rcases other with ⟨gate,⟨sel,key⟩,val,⟨root,off⟩⟩
  simp [outOfLine,laneOffset,mismatchGate,mismatchSelector,mismatchValue,
    mismatchKey,mismatchRoot,baseBit,mismatchOffset,atIndex] at same ⊢
  grind

def checkLanes (limit : Nat) (l : Typed.Layout u false) (n : Nat) (first : Choice) :
    Nat → List Nat → Bool
  | _,[] => true
  | i,r::rs =>
    if wrongSize (some (u.code.width r)) n then false else
    match lane? limit l n r with
    | none => false
    | some other => !outOfLine limit n i first other && checkLanes limit l n first (i+1) rs

def part (s : Frame u.code.width) (n : Nat) (m : Choice) :=
  Group.piece (gateBit (u := u) s m.gate) (s.regs m.test.selector).payload
    m.test.literal m.base.2 (s.regs m.base.1) (Alu.trim n (s.regs m.value))

theorem pack_one {w : Nat → Nat} {state : Frame w} {v : Word n}
    (size : w r = n) (eq : Alu.trim n (state.regs r) = v) :
    (⟨w r,state.regs r⟩ : Value) = ⟨n,v⟩ := by
  subst n
  rw [Alu.same] at eq
  rw [eq]

theorem lanes_ok {lanes : List Nat} (env : l.Available a s) (used : ∀ r ∈ lanes, a r)
    (clear : Source.Clear (u := u) s m)
    (hit : checkLanes limit l n m i lanes = true) :
    operands s lanes = (List.range' i lanes.length).map (part (u := u) s n m) := by
  induction lanes generalizing i with
  | nil => rfl
  | cons r rs ih =>
    cases row : lane? limit l n r with
    | none => simp [checkLanes,row] at hit
    | some other =>
      simp [checkLanes,row,wrongSize] at hit
      obtain ⟨width,same,tail⟩ := hit
      obtain rfl := at_lane same
      have spec := (all_lanes env (used _ List.mem_cons_self) width row).2
      have value := spec.2.2.2.2.2.2.2 clear
      rw [List.length_cons,List.range'_succ,List.map_cons,← ih (fun x h => used _ (List.mem_cons_of_mem _ h)) tail]
      exact congrArg (· :: operands s rs) (pack_one (state := s) width value)
#print axioms inputs_clear
#print axioms at_lane
#print axioms pack_one
#print axioms lanes_ok
end Optimizer.Sir.Execution.Scatter.Recognize

namespace Optimizer.Sir.Execution.Scatter.Recognize
open Typed Source Match Projected.Scatter.Plan
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {r i x y n count limit start k width : Nat} {m : Choice}

structure Ladder where
  laneWidth : Nat
  first : Choice
  count : Nat

def ladder? (l : Typed.Layout u false) (facts : Facts) (limit width : Nat)
    (parts : List Nat) : Option Ladder := do
  let msb ← parts.head?
  let lsb ← parts.reverse.head?
  let n := u.code.width msb
  if few parts.length || zeroLane n || decide (limit < groupWidth n parts.length) ||
      widthMismatch (groupWidth n parts.length) width then none else
  let first ← lane? limit l n lsb
  if unclear facts first || !checkLanes limit l n first 0 parts.reverse then none else
  some ⟨n,first,parts.length⟩

variable {facts : Facts} {q : Ladder} {parts : List Nat}

def packed (s : Frame u.code.width) (q : Ladder) :=
  let m := q.first
  Group.packed (gateBit (u := u) s m.gate) (s.regs m.test.selector).payload
    m.test.literal m.base.2 (s.regs m.base.1) (Alu.trim q.laneWidth (s.regs m.value)) q.count

structure Matches (a : SSA.Set) (s : Frame u.code.width) (width : Nat)
    (parts : List Nat) (q : Ladder) : Prop where
  positive : 0 < q.laneWidth
  many : 2 ≤ q.count
  total : q.laneWidth*q.count = width
  source : Source.Clear (u := u) s q.first
  gate : ∀ r ∈ q.first.gate, a r
  selector : a q.first.test.selector
  value : a q.first.value
  root : a q.first.base.1
  equal : Coalesce.concat (operands s parts) = packed (u := u) s q

theorem packed_parts (env : l.Available a s) (used : ∀ r ∈ parts, a r)
    (clear : Source.Clear (u := u) s m)
    (ok : checkLanes limit l n m 0 parts.reverse = true) :
    Coalesce.concat (operands s parts) =
      packed (u := u) s ⟨n,m,parts.length⟩ := by
  have inputs : ∀ r ∈ parts.reverse, a r := fun x h => used x (List.mem_reverse.mp h)
  have lanes := lanes_ok env inputs clear ok
  rw [List.length_reverse,← List.range_eq_range'] at lanes
  have backwards := congrArg List.reverse lanes
  simp only [operands,List.map_reverse,List.reverse_reverse] at backwards
  unfold packed Group.packed
  exact congrArg Coalesce.concat backwards

theorem direct_ok (env : l.Available a s) (safe : Plane.Safe (mark facts) s a)
    (used : ∀ r ∈ parts, a r)
    (hit : ladder? l facts limit width parts = some q) : Matches (u := u) a s width parts q := by
  unfold ladder? at hit
  obtain ⟨msb,_,tail⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨lsb,low,rest⟩ := Option.bind_eq_some_iff.mp tail
  dsimp only at rest
  split at rest <;> try contradiction
  next sized =>
    obtain ⟨first,recognized,ok⟩ := Option.bind_eq_some_iff.mp rest
    split at ok <;> try contradiction
    next guards =>
      injection ok with eq
      subst q
      simp [few,zeroLane,widthMismatch,groupWidth] at sized
      simp at guards
      obtain ⟨usable,all⟩ := guards
      have w : u.code.width lsb = u.code.width msb := by
        obtain ⟨tail,eq⟩ := List.head?_eq_some_iff.mp low
        rw [eq] at all
        simp [checkLanes,wrongSize,recognized] at all
        exact all.1
      have firstUse := used _ (List.mem_reverse.mp (List.mem_of_mem_head? low))
      have valid := (all_lanes env firstUse w recognized).2
      have clear := inputs_clear safe valid usable
      exact ⟨Nat.pos_of_ne_zero sized.1.1.2,sized.1.1.1,sized.2,clear,
        valid.1,valid.2.1,valid.2.2.1,valid.2.2.2.1,packed_parts env used clear all⟩
#print axioms packed_parts
#print axioms direct_ok
end Optimizer.Sir.Execution.Scatter.Recognize

namespace Optimizer.Sir.Execution.Scatter.Recognize
open Typed Source Match Projected.Scatter.Plan
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {r i x y n count limit start k width : Nat} {m : Choice}

variable {facts : Facts} {q : Ladder} {parts : List Nat} {g : Writes} {split : Split}

theorem maximum_eq (n : Nat) : maximum n = 2^n-1 := by
  by_cases full : n = 64
  · subst n; rfl
  · simp [maximum,full,Nat.shiftLeft_eq]

def gateOK (l : Typed.Layout u false) : Option Nat → Bool
  | none => true
  | some r => l.bit r && u.code.width r == gateBits && u.code.signed r == gateSigned

def dimensions (l : Typed.Layout u false) (g : Writes) (q : Ladder) :=
  let f := q.first
  let bits := u.code.width f.test.selector
  let last := f.test.literal + lastIndex q.count
  !(zeroKey bits || wideKey bits || u.code.signed f.test.selector ||
    outside last (maximum bits) || wrongValue (u.code.width f.value) q.laneWidth ||
    pastRoot (f.base.2 + g.region.width) (u.code.width f.base.1)) &&
  elements (g.targets.map Group.Destination.shape) q.laneWidth g.region.start && gateOK l f.gate

structure Dimensions (l : Typed.Layout u false) (g : Writes) (q : Ladder) : Prop where
  nonzero : 0 < u.code.width q.first.test.selector
  narrow : u.code.width q.first.test.selector ≤ 64
  unsigned : u.code.signed q.first.test.selector = false
  fits : q.first.test.literal + q.count ≤ 2^u.code.width q.first.test.selector
  value : u.code.width q.first.value = q.laneWidth
  root : q.first.base.2 + g.region.width ≤ u.code.width q.first.base.1
  shapes : ∀ t ∈ g.targets.map Group.Destination.shape, Index.legal q.laneWidth g.region.start t
  gate : ∀ r ∈ q.first.gate, l.bit r ∧ u.code.width r = 1 ∧ u.code.signed r = false

theorem dimensions_ok (many : 2 ≤ q.count) (ok : dimensions l g q) :
    Dimensions l g q := by
  simp [dimensions,zeroKey,wideKey,outside,lastIndex,maximum_eq,wrongValue,pastRoot] at ok
  obtain ⟨⟨⟨⟨⟨⟨⟨nz,small⟩,unsigned⟩,last⟩,value⟩,root⟩,shape⟩,gate⟩ := ok
  refine ⟨Nat.pos_of_ne_zero nz,small,unsigned,by omega,value,root,arrays shape,?_⟩
  intro r mem
  simp [gateOK,show q.first.gate = some r from mem,gateBits,gateSigned] at gate
  exact ⟨gate.1.1,gate.1.2,gate.2⟩

structure Plan where
  stores : Writes
  ladder : Ladder
  partition : Split

/-- Use counts and candidate sites guide the search. A successful
    match must still read the packed register's actual definition.
    The dead-code and benefit filters may decline any such result. -/
structure Tables where
  shape : Element
  facts : Facts
  uses : Nat → Nat
  site : Nat → Option (Nat × Nat)

def recover (limit pc i : Nat) (l : Typed.Layout u false) (t : Tables)
    (rows : List (Instruction u.code.width)) : Option Plan := do
  let g ← sinks limit t.shape t.uses rows i
  let (block,index) ← t.site g.region.packed
  if wrongBlock block pc || notBefore index i then none else
  let .concat parts ← expr l g.region.packed | none
  let q ← ladder? l t.facts limit g.region.width parts
  if dimensions l g q then
    let f := q.first.test
    let r ← plan? limit (maximum (u.code.width f.selector)) f.literal
      g.region.start q.laneWidth q.count
    some ⟨g,q,r⟩
  else none

variable {rows : List (Instruction u.code.width)} {pc : Nat} {t : Tables} {p : Plan}

structure Found (limit : Nat) (l : Typed.Layout u false) (t : Tables)
    (rows : List (Instruction u.code.width)) (pc i : Nat) (p : Plan) : Prop where
  stores : Stores rows t.shape i p.stores
  extent : p.stores.region.start + p.stores.region.width ≤ limit
  placed : ∃ j < i, t.site p.stores.region.packed = some (pc,j)
  source : ∃ parts, expr l p.stores.region.packed = some (.concat parts) ∧
    ladder? l t.facts limit p.stores.region.width parts = some p.ladder
  sized : dimensions l p.stores p.ladder = true
  access : plan? limit (2^u.code.width p.ladder.first.test.selector-1)
    p.ladder.first.test.literal p.stores.region.start p.ladder.laneWidth p.ladder.count = some p.partition

theorem recover_ok (hit : recover limit pc i l t rows = some p) :
    Found limit l t rows pc i p := by
  unfold recover at hit
  obtain ⟨g,sites,rest⟩ := Option.bind_eq_some_iff.mp hit
  obtain ⟨⟨block,index⟩,loc,check⟩ := Option.bind_eq_some_iff.mp rest
  simp only at check
  split at check <;> try contradiction
  next inBlock =>
    simp [wrongBlock,notBefore] at inBlock
    obtain ⟨rfl,before⟩ := inBlock
    obtain ⟨e,row,out⟩ := Option.bind_eq_some_iff.mp check
    cases e <;> try contradiction
    case concat parts =>
      obtain ⟨q,ladder,res⟩ := Option.bind_eq_some_iff.mp out
      split at res <;> try contradiction
      next good =>
        obtain ⟨r,access,eq⟩ := Option.bind_eq_some_iff.mp res
        injection eq with h; subst p
        obtain ⟨ok,_,_,extent⟩ := sinks_ok sites
        rw [maximum_eq] at access
        exact ⟨ok,extent,⟨index,before,loc⟩,⟨parts,row,ladder⟩,good,access⟩
#print axioms maximum_eq
#print axioms dimensions_ok
#print axioms recover_ok
end Optimizer.Sir.Execution.Scatter.Recognize

namespace Optimizer.Sir.Execution.Scatter.Recognize
open Typed Source Match Projected.Scatter.Plan
variable {u : FiniteUnit} {l : Typed.Layout u false} {a : SSA.Set} {s : Frame u.code.width}
  {r i x y n count limit start k width : Nat} {m : Choice}

variable {rows : List (Instruction u.code.width)} {pc : Nat} {t : Tables} {p : Plan}

def Plan.effect (p : Plan) {w : Nat → Nat} (s : Frame w) :=
  let q := p.ladder
  let f := q.first
  Group.rewritten p.stores.targets s.world (f.gate.map (fun d => (s.regs d).payload != 0))
    (s.regs f.test.selector).payload f.test.literal p.stores.region.start f.base.2 q.count
    (s.regs f.base.1) (Alu.trim q.laneWidth (s.regs f.value)) p.partition

theorem stored (env : l.Available a s) (safe : Plane.Safe (mark t.facts) s a)
    (use : a p.stores.region.packed) (hit : Found limit l t rows pc i p) :
    Dimensions l p.stores p.ladder ∧ 0 < p.ladder.laneWidth ∧
    p.ladder.laneWidth * p.ladder.count = p.stores.region.width ∧
    Source.Clear (u := u) s p.ladder.first ∧
    ∀ j < p.stores.region.width,
      unpack (s.regs p.stores.region.packed) j =
        unpack (packed (u := u) s p.ladder).word j := by
  obtain ⟨parts,row,ladder⟩ := hit.source
  obtain ⟨eq,used⟩ := active env use row
  have valid := direct_ok (parts := parts) env safe used ladder
  refine ⟨dimensions_ok valid.many hit.sized,valid.positive,valid.total,valid.source,?_⟩
  intro j small
  rw [eq,Expr.eval,Packing.pack_bit _ (Nat.lt_of_lt_of_le small hit.stores.fits),valid.equal]

theorem write_same {ts : List Group.Destination} {data other : Nat → Cell} (mem : Memory)
    (eq : ∀ j < width, data j = other j) :
    Group.write ts mem start width data = Group.write ts mem start width other := by
  funext addr j
  rw [Group.write_cells,Group.write_cells]
  split
  · apply eq; omega
  · rfl

/-- All frames at the first store, all alias multiplicities and both
    payload and mask planes. Available and Safe are SSA invariants at
    that point, so unrelated registers and memory are unrestricted. -/
theorem all_inputs (env : l.Available a s) (safe : Plane.Safe (mark t.facts) s a)
    (use : a p.stores.region.packed) (bounded : limit < 2^64)
    (hit : recover limit pc i l t rows = some p) :
    body false u.code.signed ((rows.drop i).take p.stores.targets.length) s =
      ([],{s with world := p.effect s},none) := by
  have ok := recover_ok hit
  obtain ⟨dim,pos,total,_,bits⟩ := stored env safe use ok
  rw [ok.stores.effect,runGroup]
  have same := write_same (ts := p.stores.targets) (start := p.stores.region.start) s.world bits
  rw [same,← total]
  let f := p.ladder.first
  have eq := Group.all_inputs dim.shapes pos bounded dim.fits ok.access s.world
    (gateBit (u := u) s f.gate) (s.regs f.test.selector).payload f.base.2 (s.regs f.base.1)
    (Alu.trim p.ladder.laneWidth (s.regs f.value))
  exact congrArg (fun mem => ([],{s with world := mem},none)) eq
#print axioms stored
#print axioms write_same
#print axioms all_inputs
end Optimizer.Sir.Execution.Scatter.Recognize
