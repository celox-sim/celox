import SirScratchPublish
import SirSparse

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}


/-- Attach a world update to invocation, not to a block label. The first
    machine step still executes a complete block. Label zero is private
    to dispatch and no edge can jump to it, including an edge to entry. -/
def liftControl : Control w → Control w
  | .go k s => .go (k+1) s
  | .exit code m => .exit code m

def atEntry (init : Memory → Memory) (u : Executable) :
    Nat → Frame u.width → Nat × Frame u.width
  | 0, s => (u.entry,{s with world := init s.world})
  | k+1, s => (k,s)

def enter (init : Memory → Memory) (u : Executable) : Executable where
  width := u.width
  entry := 0
  params := u.params
  runBlock pc s :=
    let (k,t) := atEntry init u pc s
    let (es,next) := u.runBlock k t
    (es,liftControl next)

theorem first (init : Memory → Memory) (u : Executable) (s : Frame u.width) :
    (enter init u).runBlock (enter init u).entry s =
      Prod.map id liftControl (u.runBlock u.entry {s with world := init s.world}) := rfl

theorem later (init : Memory → Memory) (u : Executable) (s : Frame u.width) :
    (enter init u).runBlock (pc+1) s = Prod.map id liftControl (u.runBlock pc s) := rfl

variable {P Q R T : WorldRel} {u z : Executable}
open Sequence

theorem prepare (init : Memory → Memory) (seed : ∀ m n, T m n → P (init m) n)
    (piece : Piece R P Q u z) : Piece R T Q (enter init u) z := by
  obtain ⟨rel,sim⟩ := piece
  let link : FrameRel (enter init u) z := fun i s j t =>
    rel (atEntry init u i s).1 (atEntry init u i s).2 j t
  refine ⟨link,sim.params,fun m n h args => sim.start _ _ (seed m n h) args,?_⟩
  intro i s j t h
  obtain ⟨events,next⟩ := sim.block (atEntry init u i s).1 (atEntry init u i s).2 j t h
  refine ⟨events,?_⟩
  change Next R Q link (liftControl (u.runBlock (atEntry init u i s).1
    (atEntry init u i s).2).2) (z.runBlock j t).2
  generalize (u.runBlock (atEntry init u i s).1 (atEntry init u i s).2).2 = a,
    (z.runBlock j t).2 = b at *
  cases next with
  | go h => exact .go h
  | exit status h => exact .exit status h

#print axioms first
#print axioms later
#print axioms prepare
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}


/-- The clean logical value is an overlay on STABLE. No copy to a
    physical sparse allocation is implied by this specification. -/
def snapshot (p : Range) (m : Memory) := SplitCommit.copy m p.dst p.src p.off p.bits

def seeded (p : Range) : WorldRel := fun m n =>
  Dense.visible p m n ∧ ∀ i, p.inside i → m p.src i = n p.dst i

theorem read_snapshot (p : Range) (m : Memory) (a i : Nat) :
    snapshot p m a i = if a = p.src ∧ p.off ≤ i ∧ i < p.off+p.bits then m p.dst i else m a i :=
  SplitCommit.cell ..

theorem seeded_of_visible (p : Range) (m n : Memory) (same : Dense.visible p m n) :
    seeded p (snapshot p m) n := by
  constructor
  · intro a i exposed
    unfold Publication.Range.publicCell Publication.Range.inside at exposed
    rw [read_snapshot,if_neg exposed]
    exact same _ _ exposed
  · intro i hit
    rw [read_snapshot,if_pos ⟨rfl,hit⟩]
    exact same _ _ (fun hx => p.distinct hx.1.symm)

theorem agrees (p : Range) (m n : Memory) (h : seeded p m n) (args : Seed) :
    Agree p (fun _ => .clean) (preload w m args) (preload w n args) := by
  have start := Agree.start (s := preload w m args) (t := preload w n args) (p := p) ⟨rfl,h.1⟩
  exact ⟨start.outside,fun i hit _ => start.old i hit (by decide),fun i hit _ => h.2 i hit⟩

theorem eval {P Q : WorldRel} {u z : Executable}
    (h : Sequence.Piece P (seeded p) Q u z) :
    Sequence.Piece P (Dense.visible p) Q (enter (snapshot p) u) z :=
  prepare _ (seeded_of_visible p) h

#print axioms read_snapshot
#print axioms seeded_of_visible
#print axioms agrees
#print axioms eval
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}


open Sparse (Buffer overlay deposit clear)
variable {b : Buffer} {m : Memory}

/-- At the two regioned SIR addresses, represent the sparse object
    by its logical data. At the bitmap interface, index it by the
    corresponding stable address, as in the sparse NBA semantics. -/
def Represents (p : Range) (m : Memory) (b : Buffer) :=
  ∀ i, p.inside i → m p.src i = overlay m b p.dst i

theorem clean (p : Range) (m backing : Memory) :
    Represents p (snapshot p m) (clear backing) := by
  intro i hit
  simp only [overlay,clear,Bool.false_eq_true,if_false,read_snapshot]
  rw [if_pos ⟨trivial,hit⟩,if_neg (fun h => p.distinct h.1.symm)]

theorem store (h : Represents p m b) (k n : Nat) (value : Nat → Cell) :
    Represents p (Execution.store m p.src k n value) (deposit b ⟨p.dst,k,n,value⟩) := by
  intro i hi
  rw [Sparse.deposited]
  simp only [Sparse.apply,Execution.store,overlay,Ne.symm p.distinct,false_and,
    if_false,true_and]
  split
  · rfl
  · exact h i hi

def flush (p : Range) (m : Memory) := SplitCommit.copy m p.src p.dst p.off p.bits

theorem published (h : Represents p m b) (hi : p.inside i) :
    flush p m p.dst i = overlay m b p.dst i := by
  rw [flush,SplitCommit.cell,if_pos ⟨rfl,hi⟩,h i hi]

/-- Even a second full marker with no intervening store is correct.
    Only the dirty map is reset at the boundary. -/
theorem reset (p : Range) (m backing : Memory) :
    Represents p (flush p m) (clear backing) := by
  intro i hit
  simp only [overlay,clear,Bool.false_eq_true,if_false,flush,SplitCommit.cell]
  rw [if_neg (fun h => p.distinct h.1),if_pos ⟨trivial,hit⟩]

#print axioms clean
#print axioms store
#print axioms published
#print axioms reset
end Optimizer.Sir.Execution.Parallel.Lazy

namespace Optimizer.Sir.Execution.Parallel.Lazy
open Optimization RoundTrip
open Publication (Range)
variable {p : Range} {w : Nat → Nat} {pc i j : Nat} {four : Bool}


/-- The interpreter's commit_sparse_object ignores the marker width.
    Decode a flush of this object to the logical copy of its complete
    range. Leave every other operand and the original trial unchanged. -/
def full (p : Range) : Action p w → Action p w
  | .publish 0 _ => .publish p.off p.bits
  | a => a

def marker (p : Range) : Instruction w → Instruction w
  | .commit a b 0 n [] =>
    if a = p.src ∧ b = p.dst then .commit a b p.off p.bits [] else .commit a b 0 n []
  | ins => ins

def decode (p : Range) (xs : List (Instruction w)) := xs.map (marker p)

theorem decode_marker (p : Range) (ins : Instruction w) :
    Action.decode p (marker p ins) = full p (Action.decode p ins) := by
  cases ins with
  | commit a b k n tr =>
    cases tr with
    | nil =>
      by_cases hit : a = p.src ∧ b = p.dst
      · cases k <;> simp [marker,hit,Action.decode,full]
      · cases k <;> simp only [marker,hit,if_false,Action.decode] <;> split <;> rfl
    | cons => cases k <;> rfl
  | store => simp only [marker,Action.decode]; split <;> rfl
  | load => simp only [marker,Action.decode]; split <;> first | rfl | split <;> rfl
  | _ => rfl

theorem decoding (p : Range) (xs : List (Instruction w)) :
    script p (decode p xs) = (script p xs).map (full p) := by
  simp [script,decode,List.map_map,Function.comp_def,decode_marker]

theorem erase (p : Range) (xs : List (Instruction w)) :
    target (script p (decode p xs)) = target (script p xs) := by
  rw [decoding,target,target,List.flatMap_map]
  have eq : (fun a => Action.target (w := w) (full p a)) = Action.target := by
    funext a
    cases a with
    | publish k => cases k <;> rfl
    | _ => rfl
  rw [eq]

theorem opening (p : Range) (m n : Memory) (h : seeded p m n) :
    Dense.Snapshot p (fun _ => .clean) m n :=
  ⟨fun a i outside => h.1 a i (fun hit => outside ⟨.inl hit.1,hit.2⟩),
   fun _ _ _ => h.1 _ _ (fun eq => p.distinct eq.1.symm),
   fun i hit _ => h.2 i hit⟩

theorem flush_marker (p : Range) (sg : Nat → Bool) (s : Frame w) (n : Nat) :
    execute four sg (marker p (.commit p.src p.dst 0 n [])) s =
      ([],{s with world := flush p s.world},none) := by
  simp only [marker,if_true,and_self,execute,flush]
  rfl

#print axioms decode_marker
#print axioms decoding
#print axioms erase
#print axioms opening
#print axioms flush_marker
end Optimizer.Sir.Execution.Parallel.Lazy
