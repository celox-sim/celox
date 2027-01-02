import SirSparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {u : FiniteUnit} {b : Block u.code.width} {pc : Nat} {g : List FiniteUnit}
    {l : Layout} {p : Marker} {ps : List Marker} {op : Instruction w}

/-- In a fused event a sparse commit declares an object that must
    be drained after evaluation. The writes, including their guards
    and dynamic addresses, still execute only on their original path. -/
def request (l : Layout) : Instruction w → Option Marker
  | .commit x y k n tr => if l.sparse x && l.stable y then some ⟨x,y,k,n,tr⟩ else none
  | _ => none

def scan (l : Layout) : Instruction w → Option Marker
  | .commit x y k n tr => if selected (l.sparse x) (l.stable y) then some ⟨x,y,k,n,tr⟩ else none
  | _ => none

theorem scan_eq (l : Layout) (op : Instruction w) : scan l op = request l op := by
  cases op <;> simp [scan,request,selected,sparse_src,sparse_dst]

def keep (l : Layout) (op : Instruction w) := retain (scan l op).isSome

theorem keep_eq (l : Layout) (op : Instruction w) :
    keep l op = !(request l op).isSome := by
  rw [keep,scan_eq]
  cases request l op <;> simp [sparse_remove,sparse_keep]

def buffer (l : Layout) (u : FiniteUnit) :=
  u.rows (fun _ b => b.instructions.filterMap (scan l))

def declarations (l : Layout) (g : List FiniteUnit) := g.flatMap (buffer l)

def Declares (l : Layout) (u : FiniteUnit) (p : Marker) :=
  ∃ pc b, u.code.blocks pc = some b ∧ ∃ op ∈ b.instructions, request l op = some p

theorem found : p ∈ buffer l u ↔ Declares l u p := by
  constructor
  · intro mem
    obtain ⟨pc,_,row⟩ := List.mem_flatMap.mp mem
    cases eq : u.code.blocks pc with
    | none => simp [eq] at row
    | some b =>
      simp only [eq,Option.map_some,Option.getD_some,List.mem_filterMap] at row
      obtain ⟨op,h,hit⟩ := row
      exact ⟨pc,b,eq,op,h,(scan_eq l op).symm.trans hit⟩
  rintro ⟨pc,b,hb,op,mem,hit⟩
  apply FiniteUnit.rows_subset hb (fun _ b => b.instructions.filterMap (scan l))
  exact List.mem_filterMap.mpr ⟨op,mem,(scan_eq l op).trans hit⟩

def Scheduled (l : Layout) (g : List FiniteUnit) :=
  ∀ u ∈ g, ∀ p, Declares l u p → Full l p

theorem legal (h : Scheduled l g) : Legal l (declarations l g) := by
  intro p mem
  obtain ⟨u,hu,seen⟩ := List.mem_flatMap.mp mem
  exact h u hu p (found.mp seen)

def collect (l : Layout) (g : List FiniteUnit) (a : Nat) :=
  g.any fun u => u.keys.any fun pc => (u.code.blocks pc).any fun b =>
    b.instructions.any fun op => (request l op).any fun p => p.dst == a

theorem covers (l : Layout) (g : List FiniteUnit) (a : Nat) :
    marked (declarations l g) a = collect l g a := by
  apply Bool.eq_iff_iff.mpr
  simp only [marked,List.any_eq_true,declarations,List.mem_flatMap,found,Declares,
    collect,Option.any_eq_true,beq_iff_eq]
  constructor
  · rintro ⟨p,⟨u,hu,pc,b,hb,op,h,seen⟩,eq⟩
    exact ⟨u,hu,pc,u.covers pc b hb,b,hb,op,h,p,seen,eq⟩
  rintro ⟨u,hu,pc,_,b,hb,op,h,p,seen,eq⟩
  exact ⟨p,⟨u,hu,pc,b,hb,op,h,seen⟩,eq⟩
#print axioms scan_eq
#print axioms keep_eq
#print axioms found
#print axioms legal
#print axioms covers
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {u : FiniteUnit} {b : Block u.code.width} {pc : Nat} {g : List FiniteUnit}
    {l : Layout} {p : Marker} {ps : List Marker} {op : Instruction w}

def evaluator (l : Layout) (u : FiniteUnit) :=
  Visibility.apply u fun _ xs => xs.filter (keep l)

theorem discarded (drop : keep l op ≠ true) : (Dce.info op).dst = none := by
  rw [keep_eq] at drop
  cases op <;> first | rfl | simp [request] at drop

theorem edit (l : Layout) (xs : List (Instruction w)) :
    SSA.Edit (fun _ => true) xs (xs.filter (keep l)) := by
  induction xs with
  | nil => exact .nil
  | cons i xs ih =>
    rw [List.filter_cons]
    split
    · exact .keep rfl (fun _ h => ⟨h,rfl⟩) ih
    · rename_i drop
      exact .drop (fun _ eq => by rw [discarded drop] at eq; contradiction) ih

theorem valid (l : Layout) (h : SSA.Valid u) : SSA.Valid (evaluator l u) :=
  Publication.preserves h (fun _ b _ => edit l b.instructions)

/-- Reference evaluation of a fused unit. A declaration schedules no
    local operation. All other instructions have their ordinary effects. -/
def evaluate (l : Layout) (four : Bool) (sg : Nat → Bool) :
    List (Instruction w) → Frame w → Outcome w
  | [], s => ([],s,none)
  | i :: is, s =>
    if (request l i).isSome then evaluate l four sg is s
    else
      let (events,t,stop) := execute four sg i s
      match stop with
      | some code => (events,t,some code)
      | none =>
        let (more,r,result) := evaluate l four sg is t
        (events ++ more,r,result)

theorem body_eq (l : Layout) (four : Bool) (sg : Nat → Bool)
    (xs : List (Instruction w)) (s : Frame w) :
    body four sg (xs.filter (keep l)) s = evaluate l four sg xs s := by
  induction xs generalizing s with
  | nil => rfl
  | cons i is ih =>
    rw [List.filter_cons,keep_eq,evaluate]
    cases (request l i).isSome <;> simp [body,ih]
    cases (execute four sg i s).2.2 <;> rfl

def reference (l : Layout) (four : Bool) (u : ExecutionUnit) : Executable where
  width := u.width
  entry := u.entry
  params := signature u
  runBlock pc s :=
    match u.blocks pc with
    | none => ([],.exit .invalid s.world)
    | some b =>
      let (events,t,stop) := evaluate l four u.signed b.instructions s
      (events,match stop with
        | some code => .exit code t.world
        | none => finish u b.term t)

theorem same_edges (l : Layout) (u : FiniteUnit) (term : Terminator) (s : Frame u.code.width) :
    finish (evaluator l u).code term s = finish u.code term s := by
  simp only [finish,evaluator,Visibility.apply,Visibility.rewrite]
  cases choose term s with
  | inr => rfl
  | inl e =>
    simp only
    cases u.code.blocks e.target <;> simp
    rename_i b
    cases transfer s b.params e.args s <;> rfl

theorem evaluator_eq (l : Layout) (four : Bool) (u : FiniteUnit) :
    lower four (evaluator l u).code = reference l four u.code := by
  have start : signature (evaluator l u).code = signature u.code := by
    simp [signature,evaluator,Visibility.apply,Visibility.rewrite,Option.map_map,Function.comp_def]
  unfold lower reference
  rw [start]
  congr 1
  funext pc s
  simp only [show (evaluator l u).code.blocks pc = (u.code.blocks pc).map (fun b =>
      {b with instructions := b.instructions.filter (keep l)}) from rfl]
  cases u.code.blocks pc with
  | none => rfl
  | some b =>
    simp only [Option.map_some,body_eq,same_edges]
    rfl
#print axioms discarded
#print axioms edit
#print axioms valid
#print axioms body_eq
#print axioms same_edges
#print axioms evaluator_eq
end Optimizer.Sir.Execution.Sparse

namespace Optimizer.Sir.Execution.Sparse
open Projected.Sparse
variable {w : Nat → Nat} {four : Bool}
variable {u : FiniteUnit} {b : Block u.code.width} {pc : Nat} {g : List FiniteUnit}
    {l : Layout} {p : Marker} {ps : List Marker} {op : Instruction w}

/-- A new unit with no parameters and no register declarations. The
    block ID is redundant with the map key in well-formed SIR. -/
def tailCode (ps : List Marker) : ExecutionUnit where
  width := fun _ => 0
  signed := fun _ => false
  entry := Projected.Sparse.start
  blocks := fun pc =>
    if pc = blockKey ∧ blockKey = blockId then some ⟨[],ps.map Marker.emit,.ret⟩ else none

def tailUnit (ps : List Marker) : FiniteUnit :=
  straightLine (w := fun _ => 0) [] (ps.map Marker.emit)

theorem emitted_tail (ps : List Marker) : tailCode ps = (tailUnit ps).code := by
  simp only [tailCode,sparse_entry,sparse_name,sparse_block,and_true]
  rfl

theorem tail_valid (ps : List Marker) : SSA.Valid (tailUnit ps) := by
  have written : SSA.written (ps.map (Marker.emit (w := fun _ => 0))) = [] := by
    induction ps with
    | nil => rfl
    | cons p rest ih => exact ih
  refine ⟨?_,?_,?_⟩
  · intro pc h
    rw [List.mem_singleton.mp h]
    exact ⟨[],.start⟩
  · change ([] ++ (SSA.written (ps.map (Marker.emit (w := fun _ => 0))) ++ [])).Nodup
    rw [written]
    exact List.nodup_nil
  intro pc b hb
  simp [tailUnit,straightLine] at hb
  obtain ⟨_,rfl⟩ := hb
  suffices ∀ a : SSA.Set, SSA.defined .ret (ps.map (Marker.emit (w := fun _ => 0))) a by
    exact this _
  clear written
  induction ps with
  | nil => exact fun _ _ h => by contradiction
  | cons p ps ih => exact fun _ => ⟨fun _ h => by contradiction,ih _⟩

/-- The reference has one parameterless scheduler step at the NBA
    boundary. No intermediate stable image or trigger is visible. -/
def drain (l : Layout) (requested : Nat → Bool) : Executable where
  width := fun _ => 0
  entry := 0
  params := []
  runBlock pc s :=
    if pc = 0 then ([],.exit .returned (publish l requested s.world))
    else ([],.exit .invalid s.world)

theorem tail_eq (h : Legal l ps) (four : Bool) :
    lower four (tailUnit ps).code = drain l (marked ps) := by
  unfold lower drain
  congr 1
  funext pc s
  by_cases zero : pc = 0
  · subst pc
    simp only [tailUnit,straightLine,↓reduceIte,posted h]
    rfl
  simp only [tailUnit,straightLine,zero,↓reduceIte]
#print axioms emitted_tail
#print axioms tail_valid
#print axioms tail_eq
end Optimizer.Sir.Execution.Sparse
