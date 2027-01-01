import SirCircularAge
import SvNumeric

namespace Optimizer.Sir.Execution.Circular
open ArraySearch Count Dce
open Dispatch (Slot)
variable {w : Nat → Nat} {k n : Nat}

structure Data (w : Nat → Nat) (k : Nat) where
  count : Slot w (k+1)
  index : Slot w k
  pair : Pair w k
  separate : count.reg ≠ index.reg
  flags : pair.found.reg ≠ count.reg ∧ pair.found.reg ≠ index.reg
  ages : pair.best.reg ≠ count.reg ∧ pair.best.reg ≠ index.reg

namespace Data
variable (r : Data w k) {j : Nat} {s t : Frame w} {v : Winner k}

def ids := r.count.reg :: r.index.reg :: r.pair.ids

def set (s : Frame w) (j : Nat) (v : Winner k) :=
  r.pair.set (r.index.set (r.count.set s (number (k+1) (lanes k - j))) (number k j)) v

structure Has (s : Frame w) (j : Nat) (v : Winner k) : Prop where
  counter : r.count.read s = number (k+1) (lanes k - j)
  lane : r.index.read s = number k j
  winner : r.pair.Has s v

theorem get (s : Frame w) (j : Nat) (v : Winner k) : r.Has (r.set s j v) j v := by
  refine ⟨?_,?_,r.pair.has _ _⟩
  · rw [set,Pair.set,read_keep _ _ _ _ r.ages.1,read_keep _ _ _ _ r.flags.1,
      read_keep _ _ _ _ (Ne.symm r.separate),Slot.get]
  · rw [set,Pair.set,read_keep _ _ _ _ r.ages.2,read_keep _ _ _ _ r.flags.2,Slot.get]

theorem quiet {live : Live} (h : Agree live t s) (j : Nat) (v : Winner k)
    (secret : ∀ i ∈ r.ids, ¬live i) : Agree live (r.set t j v) s := by
  exact r.pair.private_set
    (touch (r := r.index) (touch (r := r.count) h (secret _ (by simp [ids])))
      (secret _ (by simp [ids]))) _ (secret _ (by simp [ids,Pair.ids]))
      (secret _ (by simp [ids,Pair.ids]))

theorem intact (h : r.Has t j v) {a : Slot w n} (z : Word n) (sep : a.reg ∉ r.ids) :
    r.Has (a.set t z) j v := by
  simp [ids,Pair.ids] at sep
  exact ⟨(read_keep _ _ _ _ sep.1).trans h.counter,
    (read_keep _ _ _ _ sep.2.1).trans h.lane,
    (read_keep _ _ _ _ sep.2.2.1).trans h.winner.1,
    (read_keep _ _ _ _ sep.2.2.2).trans h.winner.2⟩

theorem send {src : Data w k} (h : src.Has t j v) :
    transfer t r.ids src.ids t = some (r.set t j v) := by
  rw [ids,ids,send_cons,send_cons,h.counter,h.lane,r.pair.send h.winner]
  rfl

def initial : Code w :=
  [constant r.count (lanes k),constant r.index 0,constant r.pair.found 0,constant r.pair.best 0]

theorem init (s : Frame w) (sg : Nat → Bool) :
    body false sg r.initial s = ([],r.set s 0 empty,none) := by
  simp only [initial,body,imm,List.nil_append]
  rfl

#print axioms get
#print axioms quiet
#print axioms intact
#print axioms send
#print axioms init
end Data

def less (x y : Word k) := SV.relationWord .lt false x y
def possible (found cmp : Word 1) := SV.logical true (Alu.logicNot 1 found) cmp

theorem better (v : Winner k) (d : BitVec k) :
    possible (flag v.found) (less (known d) (known v.best)) = flag (prefer v d) := by
  have lt : less (known d) (known v.best) = flag (decide (d.toNat < v.best.toNat)) := by
    simp [less,SV.relationWord,SV.Relation.test,SV.intOf,known,flag]
  rw [lt,prefer]
  cases v.found <;> cases decide (d.toNat < v.best.toNat) <;> rfl

theorem down {c : Nat} (pos : 0 < c) (size : c ≤ lanes k) :
    SV.arithmeticWord .sub (number (k+1) c) (number (k+1) 1) = number (k+1) (c-1) := by
  have fit : c < 2^(k+1) := by unfold lanes at size;rw [Nat.pow_succ];omega
  simp [SV.arithmeticWord,number]
  apply BitVec.eq_of_toNat_eq
  have le : BitVec.ofNat (k+1) 1 ≤ BitVec.ofNat (k+1) c := by
    rw [BitVec.le_def,BitVec.toNat_ofNat,BitVec.toNat_ofNat,Nat.mod_eq_of_lt fit,
      Nat.mod_eq_of_lt (show 1 < 2^(k+1) by omega)]
    exact pos
  rw [BitVec.toNat_sub_of_le le]
  simp [Nat.mod_eq_of_lt fit,Nat.mod_eq_of_lt (show c-1 < 2^(k+1) by omega)]

theorem up (i : Nat) :
    SV.arithmeticWord .add (number k i) (number k 1) = number k (i+1) := by
  simp [SV.arithmeticWord,number,BitVec.ofNat_add]

#print axioms better
#print axioms down
#print axioms up
end Optimizer.Sir.Execution.Circular

namespace Optimizer.Sir.Execution.Circular
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat}

structure Loop (p : Site u k) where
  entry : Data u.code.width k
  current : Data u.code.width k
  next : Data u.code.width k
  flagBit : Slot u.code.width 1
  diff : Slot u.code.width k
  proposal : Pair u.code.width k
  smaller : Slot u.code.width 1
  take : Slot u.code.width 1
  again : Slot u.code.width 1
  carry : ∀ i ∈ [flagBit.reg,diff.reg,proposal.best.reg,proposal.found.reg,smaller.reg,take.reg,
    next.pair.found.reg,next.pair.best.reg,next.count.reg], i ∉ current.ids
  safe : smaller.reg ≠ proposal.best.reg ∧ take.reg ≠ proposal.best.reg ∧
    proposal.found.reg ≠ take.reg
  preserve : again.reg ∉ next.ids
  hidden : ∀ i ∈ entry.ids ++ current.ids ++ next.ids ++ [flagBit.reg,diff.reg,
    proposal.best.reg,proposal.found.reg,smaller.reg,take.reg,again.reg], ¬Unused.marked u i

namespace Loop
variable {p : Site u k} (q : Loop p)

def launch := Terminator.jump ⟨p.join+1,q.entry.ids⟩

/-- Each header tests the predicate of the current index. The
    candidate has its own update test, with a common skip arm. -/
def header : Block u.code.width :=
  ⟨q.current.ids,[pair q.flagBit p.src.mask q.current.index (fun m i =>
    flag ((bits m).getLsbD i.payload.toNat))],branch q.flagBit (p.join+2) (p.join+3)⟩

def candidate : Block u.code.width :=
  ⟨[],[pair q.diff q.current.index p.src.head (fun i h =>
          SV.arithmeticWord .sub i (known (bits h))),
        unary q.proposal.best q.diff (fun v => SV.andWord v (number k (Projected.Circular.mask (lanes k)))),
        pair q.smaller q.proposal.best q.current.pair.best less,
        pair q.take q.current.pair.found q.smaller possible,constant q.proposal.found 1],
    branch q.take (p.join+4) (p.join+3)⟩

def skip : Block u.code.width := ⟨[],[],.jump ⟨p.join+5,q.current.pair.ids⟩⟩
def update : Block u.code.width := ⟨[],[],.jump ⟨p.join+5,q.proposal.ids⟩⟩

def back : Edge := ⟨p.join+1,q.next.ids⟩
def done : Edge := ⟨p.join,q.next.pair.ids⟩

def latch : Block u.code.width :=
  ⟨q.next.pair.ids,
   [unary q.next.count q.current.count (fun c => SV.arithmeticWord .sub c (number (k+1) 1)),
    unary q.next.index q.current.index (fun i => SV.arithmeticWord .add i (number k 1)),
    unary q.again q.next.count (fun c => Alu.logicNot 1 (compare c 0))],
   .branch q.again.reg q.back q.done⟩

def graph := p.graph q.entry.initial q.launch [q.header,q.candidate,q.skip,q.update,q.latch]
theorem at_head : q.graph.change.blocks (p.join+1) = some q.header :=
  q.graph.at_offset (i := 0) rfl
theorem at_test : q.graph.change.blocks (p.join+2) = some q.candidate :=
  q.graph.at_offset (i := 1) rfl
theorem at_skip : q.graph.change.blocks (p.join+3) = some q.skip :=
  q.graph.at_offset (i := 2) rfl
theorem at_update : q.graph.change.blocks (p.join+4) = some q.update :=
  q.graph.at_offset (i := 3) rfl
theorem at_latch : q.graph.change.blocks (p.join+5) = some q.latch :=
  q.graph.at_offset (i := 4) rfl

structure Ready (s t : Frame u.code.width) (j : Nat) : Prop where
  keep : Agree (Unused.marked u) t s
  state : q.current.Has t j (p.src.state s j)

variable {j : Nat} {s t : Frame u.code.width}
theorem save (h : q.Ready s t j) {n : Nat} {r : Slot u.code.width n} (v : Word n)
    (tmp : r.reg ∈ [q.flagBit.reg,q.diff.reg,q.proposal.best.reg,q.proposal.found.reg,
      q.smaller.reg,q.take.reg,q.next.pair.found.reg,q.next.pair.best.reg,q.next.count.reg]) :
    q.Ready s (r.set t v) j := by
  refine ⟨touch (r := r) h.keep (q.hidden _ ?_),q.current.intact h.state _ (q.carry _ tmp)⟩
  simp only [Data.ids,Pair.ids,List.mem_append,List.mem_cons,List.not_mem_nil,or_false] at tmp ⊢
  grind

theorem start (s : Frame u.code.width) :
    ∃ a t, body false u.code.signed q.graph.start s = ([],a,none) ∧
      finish q.graph.change q.graph.route a = .go (p.join+1) t ∧ q.Ready s t 0 := by
  have init : Agree (Unused.marked u) s s := ⟨rfl,fun _ _ => rfl⟩
  have keep := q.entry.quiet init 0 empty (fun _ m => q.hidden _ (by simp [m]))
  have enter := q.current.quiet keep 0 empty (fun _ m => q.hidden _ (by simp [m]))
  exact ⟨_,_,q.entry.init s _,q.graph.transfer_to (op := q.launch) rfl q.at_head
    (q.current.send (q.entry.get s 0 empty)),⟨enter,q.current.get _ _ _⟩⟩

#print axioms at_head
#print axioms at_test
#print axioms at_skip
#print axioms at_update
#print axioms at_latch
#print axioms save
#print axioms start
end Loop
end Optimizer.Sir.Execution.Circular

namespace Optimizer.Sir.Execution.Circular.Loop
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat} {p : Site u k} (q : Loop p)
  {j : Nat} {s t : Frame u.code.width}

theorem header_run (ok : q.Ready s t j) (lt : j < lanes k) :
    ∃ z, (lower false q.graph.change).runBlock (p.join+1) t =
      ([],.go (if (p.src.predicate s).getLsbD j then p.join+2 else p.join+3) z) ∧
      q.Ready s z j := by
  let b := (p.src.predicate s).getLsbD j
  let z := q.flagBit.set t (flag b)
  have input := q.save ok (r := q.flagBit) (flag b) (by simp)
  refine ⟨z,q.graph.run q.at_head (t := z) ?_ ?_,input⟩
  · simp only [header,body,binary,p.mask ok.keep,ok.state.lane,number,
      BitVec.toNat_ofNat,Nat.mod_eq_of_lt lt,List.nil_append]
    rfl
  · have pick := branch_if (q.flagBit.get t (flag b)) (p.join+2) (p.join+3)
    have good : ∃ dst, q.graph.change.blocks (if b then p.join+2 else p.join+3) =
        some dst ∧ dst.params = [] := by
      split
      · exact ⟨_,q.at_test,rfl⟩
      · exact ⟨_,q.at_skip,rfl⟩
    obtain ⟨_,there,empty⟩ := good
    exact q.graph.arrive pick there empty

theorem candidate_body (ok : q.Ready s t j) :
    ∃ z, body false u.code.signed q.candidate.instructions t = ([],z,none) ∧
      q.Ready s z j ∧ q.proposal.Has z ⟨true,age (p.src.start s) j⟩ ∧
      q.take.read z = flag (prefer (p.src.state s j) (age (p.src.start s) j)) := by
  let d := SV.arithmeticWord .sub (number k j) (known (p.src.start s))
  let a := age (p.src.start s) j
  let v := p.src.state s j
  let f := less (known a) (known v.best)
  let x := q.diff.set t d
  let y := q.proposal.best.set x (known a)
  let c := q.smaller.set y f
  let r := q.take.set c (flag (prefer v a))
  let z := q.proposal.found.set r (number 1 1)
  have hx : q.Ready s x j := q.save ok _ (r := q.diff) (by simp)
  have hy : q.Ready s y j := q.save hx _ (r := q.proposal.best) (by simp)
  have hc : q.Ready s c j := q.save hy _ (r := q.smaller) (by simp)
  have hr : q.Ready s r j := q.save hc _ (r := q.take) (by simp)
  have hz : q.Ready s z j := q.save hr _ (r := q.proposal.found) (by simp)
  have diff : execute false u.code.signed (pair q.diff q.current.index p.src.head
        (fun i h => SV.arithmeticWord .sub i (known (bits h)))) t = ([],x,none) := by
    rw [binary,ok.state.lane,p.head ok.keep];rfl
  have elapsed : SV.andWord d (number k (lanes k - 1)) = known a := by
    change SV.andWord (known (BitVec.ofNat k j - p.src.start s))
      (known (BitVec.ofNat k (lanes k - 1))) = _
    exact and_ok _ _
  have masked : execute false u.code.signed (unary q.proposal.best q.diff
        (fun v => SV.andWord v (number k (lanes k-1)))) x = ([],y,none) := by
    rw [one,show q.diff.read x = d from q.diff.get _ _,elapsed]
  have cmp : execute false u.code.signed
      (pair q.smaller q.proposal.best q.current.pair.best less) y = ([],c,none) := by
    rw [binary,hy.state.winner.2,show q.proposal.best.read y = known a from q.proposal.best.get _ _]
  have possibleNow : execute false u.code.signed
      (pair q.take q.current.pair.found q.smaller possible) c = ([],r,none) := by
    rw [binary,hc.state.winner.1,show q.smaller.read c = f from q.smaller.get _ _]
    exact congrArg (fun w => (([] : List RuntimeEvent),q.take.set c w,(none : Option Status)))
      (better v a)
  refine ⟨z,?_,hz,⟨q.proposal.found.get _ _,?_⟩,?_⟩
  · simp only [candidate,Projected.Circular.circular_mask,body,diff,masked,cmp,possibleNow,imm,List.nil_append,z]
  · unfold z r c
    rw [read_keep _ _ _ _ (Ne.symm q.proposal.diff),read_keep _ _ _ _ q.safe.2.1,
      read_keep _ _ _ _ q.safe.1]
    exact q.proposal.best.get _ _
  · exact (read_keep _ _ _ _ q.safe.2.2).trans (q.take.get _ _)

#print axioms header_run
#print axioms candidate_body
end Optimizer.Sir.Execution.Circular.Loop
