import SirDeadStores
import SirSlots

/- The physical worklist states in commit_ops.rs are packed arrays of
   u64. The word function extends a finite allocation outside its bound.
   The range lemmas below also discharge every index into that allocation. -/
namespace Optimizer.Sir.Execution.RoundTrip.Segments
open Projected

abbrev Words := Nat → BitVec 64

def value (s : Words) (i : Nat) := (s (i / 64)).getLsbD (i % 64)

def put (s : Words) (i : Nat) (x : Bool) : Words := fun k =>
  if k = i / 64 then segmentWrite (s k) i x else s k

def fill (s : Words) (lo hi : Nat) (x : Bool) :=
  (List.range' lo (hi-lo)).foldl (fun t i => put t i x) s

theorem bit (i j : Nat) (lt : j < 64) :
    (((1 : BitVec 64) <<< (i % 64)).getLsbD j) = decide (j = i % 64) := by
  apply Bool.eq_iff_iff.mpr
  simp [lt]
  omega

theorem test (pending : Bool) (s : Words) (i : Nat) :
    segmentRead pending (s (i / 64)) i = value s i := by
  rw [segment_read]
  apply Bool.eq_iff_iff.mpr
  rw [bne_iff_ne]
  constructor
  · intro ne
    apply Classical.byContradiction
    intro h
    apply ne
    apply BitVec.eq_of_getLsbD_eq
    intro j lt
    rw [BitVec.getLsbD_and,bit i j lt]
    by_cases same : j = i % 64
    · simp [value] at h; simp [same,h]
    · simp [same]
  · intro h eq
    have eq' := congrArg (fun w : BitVec 64 => w.getLsbD (i % 64)) eq
    simp [value] at h
    simp [h] at eq'
    omega

theorem update (s : Words) (i j : Nat) (x : Bool) :
    value (put s i x) j = if j = i then x else value s j := by
  unfold value put
  have lt : j % 64 < 64 := by omega
  by_cases same : j / 64 = i / 64
  · have eq : j % 64 = i % 64 ↔ j = i := by omega
    rw [if_pos same,segment_write]
    cases x <;> by_cases h : j = i <;>
      simp only [Bool.false_eq_true, ↓reduceIte, BitVec.getLsbD_and,
        BitVec.getLsbD_not, BitVec.getLsbD_or, bit i _ lt, eq] <;> simp [lt,h]
  · simp [same,show j ≠ i by omega]

theorem marked (s : Words) (lo hi j : Nat) (x : Bool) :
    value (fill s lo hi x) j = if lo ≤ j ∧ j < hi then x else value s j := by
  unfold fill
  generalize eq : hi - lo = n
  induction n generalizing hi with
  | zero => simp [show ¬(lo ≤ j ∧ j < hi) by omega]
  | succ n ih =>
    rw [List.range'_1_concat, List.foldl_append, List.foldl_cons, List.foldl_nil,
      update, ih (lo+n) (by omega)]
    split <;> split <;> first | rfl | omega | split <;> first | rfl | omega

theorem bounded {lo hi count : Nat} (size : hi ≤ count)
    (i : Nat) (m : i ∈ List.range' lo (hi-lo)) :
    i / 64 < (count + 63) / 64 ∧ i % 64 < 64 := by
  obtain ⟨k,lt,rfl⟩ := List.mem_range'.mp m
  omega

theorem union (s t : Words) (i : Nat) :
    value (fun k => s k ||| t k) i = (value s i || value t i) := by
  simp [value]

/-- A word describes many adjacent intervals. Observing an arbitrary
    range only records the intersection with a marked interval. -/
def record (s : Words) (bit start stop a b : Nat) :=
  if segmentRead false (s (bit / 64)) bit then segmentClip start stop a b else none

theorem recorded (s : Words) (bit start stop a b j : Nat) :
    (∃ l r, record s bit start stop a b = some (l,r) ∧ l ≤ j ∧ j < r) ↔
      value s bit ∧ start ≤ j ∧ j < stop ∧ a ≤ j ∧ j < b := by
  rw [record,test,segment_clip]
  split
  · rename_i on
    split
    · simp [on]; omega
    · constructor
      · rintro ⟨l,r,eq,h,k⟩
        cases eq
        exact ⟨on,by omega⟩
      · intro h
        exact ⟨_,_,rfl,by omega⟩
  · simp_all

#print axioms recorded
#print axioms test
#print axioms update
#print axioms marked
#print axioms bounded
#print axioms union
end Optimizer.Sir.Execution.RoundTrip.Segments

/- For sorted, distinct endpoints a successful binary_search returns
   their rank. Only the number of smaller endpoints is used below. -/
namespace Optimizer.Sir.Execution.RoundTrip.Segments
open Projected

structure Table where
  base : Nat
  cuts : List Nat

namespace Table

def rank (t : Table) (k : Nat) := t.base + (t.cuts.filter (· < k)).length

theorem mono {xs : List Nat} {a b : Nat} (h : a ≤ b) :
    (xs.filter (· < a)).length ≤ (xs.filter (· < b)).length := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    simp only [List.filter_cons]
    split <;> split <;> simp_all only [List.length_cons,decide_eq_true_eq] <;> omega

theorem strict {xs : List Nat} {a b : Nat} (m : a ∈ xs) (h : a < b) :
    (xs.filter (· < a)).length < (xs.filter (· < b)).length := by
  induction xs with
  | nil => contradiction
  | cons x xs ih =>
    rcases List.mem_cons.mp m with rfl | mem
    · have := mono (xs := xs) (Nat.le_of_lt h)
      simp [h]; omega
    specialize ih mem
    simp only [List.filter_cons]
    split <;> split <;> simp_all only [List.length_cons,decide_eq_true_eq] <;> omega

variable {t : Table} {i j : Nat} {a : Op} {xs : List Op}

theorem le (m : j ∈ t.cuts) : t.rank i ≤ t.rank j ↔ i ≤ j := by
  rw [rank,rank,Nat.add_le_add_iff_left]
  constructor
  · intro h; exact Nat.le_of_not_lt (fun h' => Nat.not_lt.mpr h (strict m h'))
  · exact mono

theorem fits (m : i ∈ t.cuts) : t.rank i < t.base + t.cuts.length := by
  have bound := strict m (Nat.lt_succ_self i)
  exact Nat.add_lt_add_left (Nat.lt_of_lt_of_le bound (List.length_filter_le _ _)) _

def Tracks (t : Table) (a : Op) := a.off ∈ t.cuts ∧ a.off + a.bits ∈ t.cuts

def includes (t : Table) (xs : List Op) := ∀ a ∈ xs, t.Tracks a

theorem full (start : Nat) (xs : List Op) : (Table.mk start (RoundTrip.cuts xs)).includes xs := by
  intro a mem
  constructor
  · exact List.mem_flatMap.mpr ⟨a,mem,by simp⟩
  · exact List.mem_flatMap.mpr ⟨a,mem,by simp⟩

def assign (t : Table) (s : Words) (a : Op) (x : Bool) :=
  fill s (t.rank a.off) (t.rank (a.off + a.bits)) x

theorem at_slot (m : i ∈ t.cuts) (s : Words) (a : Op) (x : Bool) :
    value (t.assign s a x) (t.rank i) = if a.hit i then x else value s (t.rank i) := by
  have upper : t.rank i < t.rank (a.off + a.bits) ↔ i < a.off + a.bits := by
    rw [← Nat.not_le,le m,Nat.not_le]
  simp only [assign,marked,le m,upper,Op.hit,decide_eq_true_eq]

theorem safe (h : t.Tracks a) {bit : Nat}
    (mem : bit ∈ List.range' (t.rank a.off) (t.rank (a.off + a.bits) - t.rank a.off)) :
    bit / 64 < (t.base + (t.cuts.length - 1) + 63) / 64 ∧ bit % 64 < 64 :=
  bounded (by have := fits h.2; omega) bit mem

#print axioms le
#print axioms full
#print axioms at_slot
#print axioms safe
end Table
end Optimizer.Sir.Execution.RoundTrip.Segments

/- One word vector marks writes awaiting publication. A second marks
   fragments whose value still depends on the initial working slot.
   Joining the vectors separately may lose correlations. It cannot lose
   the flag of any concrete incoming path. -/
namespace Optimizer.Sir.Execution.RoundTrip.Segments
open Projected

structure Marks where
  pending : Words
  undefined : Words

namespace Marks

def start : Marks := ⟨fun _ => 0, fun _ => ~~~0⟩

def merge (s t : Marks) : Marks :=
  ⟨fun k => s.pending k ||| t.pending k,fun k => s.undefined k ||| t.undefined k⟩

def contains (s : Marks) (bit : Nat) : Flag → Bool
  | .pending => value s.pending bit
  | .uninitialized => value s.undefined bit
  | .clean => true

theorem initial (bit : Nat) : start.contains bit .uninitialized := by
  rw [contains,value,start,BitVec.getLsbD_not]
  simp [show bit % 64 < 64 by omega]

theorem joined (s t : Marks) (i : Nat) (x : Flag) :
    (s.merge t).contains i x = (s.contains i x || t.contains i x) := by
  cases x <;> simp [contains,merge,union]

end Marks

namespace Table

def advance (t : Table) (s : Marks) (a : Op) : Marks :=
  match a.kind with
  | .seed => {s with undefined := t.assign s.undefined a false}
  | .publish => {s with pending := t.assign s.pending a false}
  | .write => ⟨t.assign s.pending a true,t.assign s.undefined a false⟩
  | _ => s

def permit (t : Table) (i : Nat) (s : Marks) (a : Op) : Bool :=
  let j := t.rank i
  !a.hit i || match a.kind with
    | .seed | .old => !segmentRead false (s.pending (j / 64)) j
    | .publish | .staged => !segmentRead false (s.undefined (j / 64)) j
    | _ => true

def analyze (t : Table) (i : Nat) (s : Marks) : List Op → Bool
  | [] => true
  | a::xs => t.permit i s a && t.analyze i (t.advance s a) xs

def result (t : Table) (s : Marks) (xs : List Op) := xs.foldl t.advance s

def done (t : Table) (i : Nat) (s : Marks) :=
  let j := t.rank i
  !segmentRead true (s.pending (j / 64)) j

variable {t : Table} {i : Nat} {s : Marks} {x : Flag} {a : Op} {xs : List Op}

theorem step (m : i ∈ t.cuts) (a : Op) (covered : s.contains (t.rank i) x) :
    (t.advance s a).contains (t.rank i) (a.next i x) := by
  cases x <;> cases k : a.kind <;> cases h : a.hit i <;>
    simp [advance,k,Op.next,h,Marks.contains,at_slot m] at covered ⊢ <;> assumption

theorem valid (covered : s.contains (t.rank i) x) (pass : t.permit i s a) :
    a.ready i x := by
  rw [Op.ready_eq]
  cases x <;> cases k : a.kind <;>
    simp [permit,k,Marks.contains,test] at covered pass ⊢ <;> simp_all

theorem track (m : i ∈ t.cuts) (xs : List Op) (covered : s.contains (t.rank i) x) :
    (t.result s xs).contains (t.rank i) (walk i xs x) := by
  induction xs generalizing s x with
  | nil => exact covered
  | cons a xs ih => exact ih (step m a covered)

theorem ready_of_check (m : i ∈ t.cuts) (covered : s.contains (t.rank i) x)
    (ok : t.analyze i s xs) : ready i xs x := by
  induction xs generalizing s x with
  | nil => rfl
  | cons a xs ih =>
    obtain ⟨head,tail⟩ := Bool.and_eq_true_iff.mp ok
    exact Bool.and_eq_true_iff.mpr ⟨valid covered head,ih (step m a covered) tail⟩

theorem published (covered : s.contains (t.rank i) x) (ok : t.done i s) : x ≠ .pending := by
  rintro rfl
  simp [done,test] at ok
  exact Bool.noConfusion (ok.symm.trans covered)

#print axioms track
#print axioms ready_of_check
#print axioms published
end Table
#print axioms Marks.initial
#print axioms Marks.joined
end Optimizer.Sir.Execution.RoundTrip.Segments

/- Check the result of two packed may-analyses. Any iteration order
   and any conservative extra marks are allowed. Every backedge, edge
   into the entry, and terminal block has its own obligation. -/
namespace Optimizer.Sir.Execution.RoundTrip.Segments
open Projected
open Publication (Range Inventory)
open Worklist

abbrev Solution := Nat → Marks

def points (u : FiniteUnit) (p : Range) := p.off :: boundaries u p

def table (u : FiniteUnit) (p : Range) (base : Nat) : Table := ⟨base,points u p⟩

def subset (src dst : Marks) (bit : Nat) :=
  flags.all fun x => !src.contains bit x || dst.contains bit x

def checkPoint (t : Table) (sol : Solution) (p : Range) (pc : Nat)
    {w} (b : Block w) (i : Nat) :=
  let xs := ops (script p b.instructions)
  let exit := t.result (sol pc) xs
  t.analyze i (sol pc) xs &&
    (!(successors b.term).isEmpty || t.done i exit) &&
    (successors b.term).all fun e => subset exit (sol e.target) (t.rank i)

def check (u : FiniteUnit) (p : Range) (base : Nat) (sol : Solution) :=
  let t := table u p base
  (points u p).all (fun i => subset Marks.start (sol u.code.entry) (t.rank i)) &&
    (u.rows fun pc b => [(script p b.instructions).all Action.legal &&
      (points u p).all (checkPoint t sol p pc b)]).all id

variable {u : FiniteUnit} {p : Range} {base pc i : Nat} {sol : Solution}
  {b : Block u.code.width}

theorem sub {s t : Marks} {x : Flag} (check : subset s t i) (m : s.contains i x) :
    t.contains i x := by
  simpa [m] using List.all_eq_true.mp check x (enumerated x)

theorem row (h : check u p base sol) (hb : u.code.blocks pc = some b) :
    (script p b.instructions).all Action.legal ∧
    ∀ i ∈ points u p, checkPoint (table u p base) sol p pc b i := by
  obtain ⟨_,test⟩ := Bool.and_eq_true_iff.mp h
  have both := List.all_eq_true.mp test _ (FiniteUnit.mem_rows.mpr ⟨_,_,hb,List.mem_singleton_self _⟩)
  exact ⟨(Bool.and_eq_true_iff.mp both).1, List.all_eq_true.mp (Bool.and_eq_true_iff.mp both).2⟩

theorem included (h : check u p base sol) (m : i ∈ points u p)
    {x : Flag} (r : (pc,x) ∈ reachable u p i) :
    (sol pc).contains ((table u p base).rank i) x := by
  let t := table u p base
  let good := fun y : Nat × Flag => (sol y.1).contains (t.rank i) y.2
  let selected := (reachable u p i).filter good
  obtain ⟨seed,closed,least⟩ := mark_spec .onPush (u.rows (rows p i)) [(u.code.entry, Flag.uninitialized)]
  have init : [(u.code.entry, Flag.uninitialized)] ⊆ selected := by
    intro v hv
    refine List.mem_filter.mpr ⟨seed hv,?_⟩
    cases List.mem_singleton.mp hv
    exact sub (List.all_eq_true.mp (Bool.and_eq_true_iff.mp h).1 i m) (Marks.initial _)
  have stable : Closed (u.rows (rows p i)) selected := by
    rintro ⟨k,x⟩ seen y dep
    obtain ⟨mem,known⟩ := List.mem_filter.mp seen
    refine List.mem_filter.mpr ⟨closed _ mem dep,?_⟩
    obtain ⟨xs,found,here⟩ := mem_inputs.mp dep
    obtain ⟨q,block,hb,frm⟩ := FiniteUnit.mem_rows.mp found
    obtain ⟨z,_,eq⟩ := List.mem_map.mp frm
    cases eq
    obtain ⟨e,he,rfl⟩ := List.mem_map.mp here
    have pass := (row h hb).2 i m
    have allows := List.all_eq_true.mp (Bool.and_eq_true_iff.mp pass).2 e he
    exact sub allows (Table.track (t := t) m _ known)
  exact (List.mem_filter.mp (least selected stable init r)).2

theorem accepts_of_check (h : check u p base sol) : accepts u p := by
  apply List.all_eq_true.mpr
  intro _ mem
  obtain ⟨k,block,hb,inRow⟩ := FiniteUnit.mem_rows.mp mem
  cases List.mem_singleton.mp inRow
  obtain ⟨legal,tests⟩ := row h hb
  apply Bool.and_eq_true_iff.mpr
  refine ⟨legal,List.all_eq_true.mpr ?_⟩
  intro i hi
  let t := table u p base
  obtain ⟨both,_⟩ := Bool.and_eq_true_iff.mp (tests i hi)
  obtain ⟨ok,exit⟩ := Bool.and_eq_true_iff.mp both
  apply List.all_eq_true.mpr
  intro x _
  simp only
  split
  · rename_i seen
    have known := included h hi seen
    apply Bool.and_eq_true_iff.mpr
    refine ⟨Table.ready_of_check (t := t) hi known ok,?_⟩
    exact Bool.or_eq_true_iff.mpr ((Bool.or_eq_true_iff.mp exit).imp_right
      fun out => decide_eq_true (Table.published (Table.track (t := t) hi _ known) out))
  · rfl

def optimize (p : Range) (a : Inventory) (base : Nat) (solutions : FiniteUnit → Solution) :=
  a.checked (fun u => check u p base (solutions u)) (rewrite p)

theorem sound (four : Bool) (p : Range) (a : Inventory) (base : Nat) (solutions : FiniteUnit → Solution) :
    Equivalent four p.view (a.original.map FiniteUnit.code)
      ((optimize p a base solutions).map FiniteUnit.code) :=
  a.checked_sound four p _ _ (fun _ ok => unit_sound four (accepts_of_check ok))

#print axioms included
#print axioms accepts_of_check
#print axioms sound
end Optimizer.Sir.Execution.RoundTrip.Segments

namespace Optimizer.Sir.Execution.RoundTrip.Examples
open Publication (Range)

private def slot : Range := ⟨1, 2, 0, 8, by decide⟩
private def w (_ : Nat) := 8
private def seed : Instruction w := .commit 2 1 0 8 []
private def storeLow : Instruction w := .store 1 0 4 0 (by decide)
private def storeHigh : Instruction w := .store 1 4 4 0 (by decide)
private def publish : Instruction w := .commit 1 2 0 8 []

private def unit (code : List (Instruction w)) : FiniteUnit where
  code := ⟨w, fun _ => false, 0, fun pc => if pc = 0 then some ⟨[], code, .ret⟩ else none⟩
  keys := [0]
  covers := by
    intro pc b hb
    by_cases zero : pc = 0
    · simp [zero]
    · simp [zero] at hb
  valid := by
    refine ⟨⟨_, .ret, rfl⟩, ?_⟩
    intro pc ps t h
    by_cases zero : pc = 0
    · simp [layout, zero] at h
      rw [← h.2]; simp [successors]
    · simp [layout, zero] at h

/-- The high nibble was neither seeded nor defined. Its previous
    contents are observable after publication, even without a load. -/
theorem untouched :
    let s := initial w (fun a i => ⟨decide (a = 1 ∧ i = 7), false⟩)
    let before := body true (fun _ => false) [storeLow, publish] s
    let after := body true (fun _ => false) (target (script slot [storeLow, publish])) s
    (before.2.1.world 2 7).payload = true ∧ (after.2.1.world 2 7).payload = false := ⟨rfl, rfl⟩

-- Execute the worklist on both sides of each guard. These smoke checks
-- have no role in the proof of soundness.
#guard accepts (unit [seed, storeLow, publish]) slot
#guard accepts (unit [storeHigh, storeLow, publish]) slot
#guard !(accepts (unit [storeLow, publish]) slot)
#guard !(accepts (unit [seed, storeLow, .load 2 2 0, publish]) slot)
#guard !(accepts (unit [seed, storeLow]) slot)
#guard !(accepts (unit [seed, storeLow, .commit 1 2 0 8 [(1,0)]]) slot)

private def header : Terminator := .branch 0 ⟨0, []⟩ ⟨1, []⟩

private def loop (body exit : List (Instruction w)) : FiniteUnit where
  code := ⟨w, fun _ => false, 0, fun pc =>
    if pc = 0 then some ⟨[], body, header⟩
    else if pc = 1 then some ⟨[], exit, .ret⟩ else none⟩
  keys := [0, 1]
  covers := by
    intro pc b hb
    by_cases zero : pc = 0
    · simp [zero]
    · by_cases one : pc = 1
      · simp [one]
      · simp [zero, one] at hb
  valid := by
    refine ⟨⟨_, header, rfl⟩, ?_⟩
    intro pc ps t h
    by_cases zero : pc = 0
    · simp [layout, zero] at h
      rw [← h.2]
      intro e he
      simp [header, successors] at he
      rcases he with rfl | rfl <;> exact ⟨[], _, rfl, rfl⟩
    · by_cases one : pc = 1
      · simp [layout, one] at h
        rw [← h.2]; simp [successors]
      · simp [layout, zero, one] at h

-- The same old-value read is safe at the initial entry. A back edge
-- brings a pending write to that read unless the body publishes first.
#guard accepts (loop [.load 2 2 0, storeHigh, storeLow, publish] []) slot
#guard !(accepts (loop [.load 2 2 0, storeHigh, storeLow] [publish]) slot)
#guard !(accepts (loop [.load 2 1 0, storeHigh, storeLow, publish] []) slot)

-- Use offsets on opposite sides of a u64 boundary. Forgetting either
-- initial undefined fragments or incoming writes is rejected, even when
-- that would otherwise make all the observations look safe.
private def empty : Segments.Marks := ⟨fun _ => 0,fun _ => 0⟩
private def fresh : Segments.Solution := fun _ => .start

#guard Segments.check (unit [storeLow,storeHigh,publish]) slot 63 fresh
#guard !(Segments.check (unit [storeLow,publish]) slot 63 fresh)
#guard !(Segments.check (unit [storeLow,publish]) slot 63 (fun _ => empty))
#guard Segments.check (loop [storeHigh,storeLow,publish] []) slot 63 fresh
#guard !(Segments.check (loop [storeHigh,storeLow] [publish]) slot 63 fresh)
#guard !(Segments.check (unit [seed,storeLow,.load 2 2 0,publish]) slot 63 fresh)

#print axioms untouched
end Optimizer.Sir.Execution.RoundTrip.Examples

/- Counterexamples and a non-empty, successful filter. -/
namespace Optimizer.Sir.Execution.DeadStores.Examples
private def w (_ : Nat) := 1
private def zero : Memory := fun _ _ => ⟨false, false⟩
private def run (code : List (Instruction w)) :=
  body true (fun _ => false) code (initial w zero)
private def plain (a : Nat) : Instruction w := .store a 0 1 0 (by decide)
private def check : Instruction w := .observedStore 1 0 1 0 (by decide) [] [7]
private def trigger : Instruction w := .observedStore 3 0 0 0 (by decide) [(9, 1)] []

/-- The payload remains zero throughout. Losing the initial store causes
    a spurious activation on the change of mask alone. -/
theorem capture_before :
    let z : Instruction w := .imm 0 ⟨0, 1⟩
    (run [z, plain 1, check]).1 = [] ∧
    (run [z, check]).1 = [.capture [7]] := ⟨rfl, rfl⟩

/-- Even a zero-width store can see a publication that was moved earlier. -/
theorem early_trigger :
    let one : Instruction w := .imm 0 ⟨1, 0⟩
    (run [one, plain 2, trigger, .commit 2 3 0 1 []]).1 =
      [.triggerOnly 3 [(9, 1)] ⟨0, 0⟩] ∧
    (run [one, plain 3, trigger]).1 = [.triggerOnly 3 [(9, 1)] ⟨1, 0⟩] := ⟨rfl, rfl⟩

private def code : List (Instruction w) :=
  [.imm 0 ⟨1, 0⟩, plain 1, plain 2, plain 3, plain 4, plain 5, check, trigger]

private def unit : FiniteUnit where
  code := ⟨w, fun _ => false, 0, fun pc => if pc = 0 then some ⟨[], code, .ret⟩ else none⟩
  keys := [0]
  covers := by
    intro pc b hb
    by_cases zero : pc = 0
    · simp [zero]
    · simp [zero] at hb
  valid := by
    refine ⟨⟨_, .ret, rfl⟩, ?_⟩
    intro pc ps t h
    by_cases zero : pc = 0
    · simp [layout, zero] at h
      rw [← h.2]
      simp [successors]
    · simp [layout, zero] at h

private def image : Image where
  units := [unit]
  shared := fun a => if a = 4 then some 1 else none
  exposed := [5]

/-- Only 2 is dead. Address 4 shares 1's home, 5 is externally exposed.
    In an update root even the dead store stays. -/
theorem keeps_observers :
    code.filter (image.keep true) =
      [.imm 0 ⟨1, 0⟩, plain 1, plain 3, plain 4, plain 5, check, trigger] ∧
    code.filter (image.keep false) = code := ⟨rfl, rfl⟩

#print axioms capture_before
#print axioms early_trigger
#print axioms keeps_observers
end Optimizer.Sir.Execution.DeadStores.Examples
