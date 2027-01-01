import SirCircularAge

namespace Optimizer.Sir.Execution.Circular
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat}

structure Target (p : Site u k) where
  doubled : Slot u.code.width (lanes k + lanes k)
  shifted : Slot u.code.width (lanes k + lanes k)
  rotated : Slot u.code.width (lanes k)
  test : Slot u.code.width 1
  count : Slot u.code.width (k+1)
  yes : Pair u.code.width k
  no : Pair u.code.width k
  retain : test.reg ≠ rotated.reg
  hidden : ∀ i ∈ [doubled.reg,shifted.reg,rotated.reg,test.reg,count.reg,
    yes.found.reg,yes.best.reg,no.found.reg,no.best.reg], ¬Unused.marked u i

namespace Target
variable {p : Site u k} (q : Target p)

def start : Code u.code.width :=
  [unary q.doubled p.src.mask (fun x => known (bits x ++ bits x)),
   pair q.shifted q.doubled p.src.head (fun x h => known (Projected.Circular.shift x.payload (bits h).toNat)),
   unary q.rotated q.shifted (fun x => known (Projected.Circular.extract x.payload (lanes k))),
   unary q.test q.rotated reduce]

def select : Block u.code.width :=
  ⟨[],[unary q.count q.rotated (fun x => number (k+1) (Projected.Circular.first x.payload)),
    unary q.yes.best q.count (fun x => known (Projected.Circular.narrow x.payload k)),
    constant q.yes.found (Projected.Circular.found true)],.jump ⟨p.join,q.yes.ids⟩⟩

def miss : Block u.code.width :=
  ⟨[],[constant q.no.found (Projected.Circular.found false),constant q.no.best Projected.Circular.noAge],.jump ⟨p.join,q.no.ids⟩⟩

def graph := p.graph q.start (branch q.test (p.join+1) (p.join+2)) [q.select,q.miss]

theorem select_block : q.graph.change.blocks (p.join+1) = some q.select :=
  q.graph.at_offset (i := 0) rfl
theorem miss_block : q.graph.change.blocks (p.join+2) = some q.miss :=
  q.graph.at_offset (i := 1) rfl

def rotatedMask (p : Site u k) (s : Frame u.code.width) :=
  rotate (p.src.predicate s) (p.src.start s)

theorem prepare (s : Frame u.code.width) :
    ∃ t, body false u.code.signed q.start s = ([],t,none) ∧
      q.rotated.read t = known (rotatedMask p s) ∧ q.test.read t = flag (nz (rotatedMask p s)) ∧
      Agree (Unused.marked u) t s := by
  let double := p.src.predicate s ++ p.src.predicate s
  let shifted := double >>> (p.src.start s).toNat
  let d := q.doubled.set s (known double)
  let a := q.shifted.set d (known shifted)
  let b := q.rotated.set a (known (rotatedMask p s))
  let ok := flag (nz (rotatedMask p s))
  have init : Agree (Unused.marked u) s s := ⟨rfl,fun _ _ => rfl⟩
  have hd : Agree (Unused.marked u) d s :=
    touch (r := q.doubled) init (q.hidden _ (by simp))
  have ha : Agree (Unused.marked u) a s :=
    touch (r := q.shifted) hd (q.hidden _ (by simp))
  have hb : Agree (Unused.marked u) b s :=
    touch (r := q.rotated) ha (q.hidden _ (by simp))
  refine ⟨q.test.set b ok,?_,(read_keep _ _ _ _ q.retain).trans (q.rotated.get _ _),
    q.test.get _ _,touch (r := q.test) hb (q.hidden _ (by simp))⟩
  simp only [start,body,one,binary,Slot.get,reduce_ok,List.nil_append,
    Projected.Circular.circular_shift,Projected.Circular.circular_extract]
  have eq := p.head hd
  unfold d double Source.predicate at eq
  rw [eq]
  rfl

theorem exit {a : Pair u.code.width k} {s : Frame u.code.width} {v : Winner k}
    (ready : a.Has s v) :
    finish q.graph.change (.jump ⟨p.join,a.ids⟩) s = .go p.join (p.src.out.set s v) :=
  q.graph.transfer_to (op := .jump _) rfl q.graph.merge (p.src.out.send ready _)

theorem empty_run {s t : Frame u.code.width} (h : Agree (Unused.marked u) t s) :
    ∃ z, RunBlocks (lower false q.graph.change) (p.join+2) t [] (.go p.join z) ∧
      Agree (Unused.marked u) z (p.src.out.set s empty) := by
  have keep := q.no.private_set h empty (q.hidden _ (by simp)) (q.hidden _ (by simp))
  exact ⟨_,.last (q.graph.run q.miss_block (q.no.init t _) (q.exit (q.no.has t empty))),
    p.src.out.keep keep empty⟩

#print axioms select_block
#print axioms miss_block
#print axioms prepare
#print axioms exit
#print axioms empty_run
end Target
end Optimizer.Sir.Execution.Circular

namespace Optimizer.Sir.Execution.Circular.Target
open ArraySearch Count Dce
open Dispatch (Slot)
variable {u : FiniteUnit} {k : Nat} {p : Site u k} (q : Target p)

def selected (s : Frame u.code.width) : Winner k :=
  ⟨true,BitVec.ofNat k (first (rotatedMask p s))⟩

theorem selected_run {s t : Frame u.code.width} (h : Agree (Unused.marked u) t s)
    (input : q.rotated.read t = known (rotatedMask p s)) :
    ∃ z, RunBlocks (lower false q.graph.change) (p.join+1) t [] (.go p.join z) ∧
      Agree (Unused.marked u) z (p.src.out.set s (selected (p := p) s)) := by
  let choice := selected (p := p) s
  let c := q.count.set t (number (k+1) (first (rotatedMask p s)))
  let a := q.yes.best.set c (known choice.best)
  let y := q.yes.found.set a (flag true)
  have hc : Agree (Unused.marked u) c s :=
    touch (r := q.count) h (q.hidden _ (by simp))
  have ha : Agree (Unused.marked u) a s :=
    touch (r := q.yes.best) hc (q.hidden _ (by simp))
  have hy : Agree (Unused.marked u) y s :=
    touch (r := q.yes.found) ha (q.hidden _ (by simp))
  have ready : q.yes.Has y choice :=
    ⟨q.yes.found.get _ _,(read_keep _ _ _ _ (Ne.symm q.yes.diff)).trans (q.yes.best.get _ _)⟩
  refine ⟨_,.last (q.graph.run q.select_block ?_ (q.exit ready)),p.src.out.keep hy choice⟩
  simp only [select,body,one,input,Slot.get,known,number,imm,List.nil_append,
    Projected.Circular.circular_narrow,BitVec.setWidth_ofNat_of_le (Nat.le_succ k)]
  rfl

theorem routes : q.graph.Routes false := by
  intro s
  obtain ⟨t,start,input,ready,saved⟩ := q.prepare s
  have pick := branch_if ready (p.join+1) (p.join+2)
  have final : p.src.target s = p.src.out.set s (if nz (rotatedMask p s) then
      selected (p := p) s else empty) := by
    unfold Source.target Source.state
    rw [complete]
    rfl
  cases h : nz (rotatedMask p s) with
  | false =>
    simp only [h,Bool.false_eq_true,↓reduceIte] at pick final
    obtain ⟨z,run,out⟩ := q.empty_run saved
    exact ⟨_,z,_,_,_,p.src.computes s _,start,q.graph.arrive pick q.miss_block rfl,
      run,by rw [final];exact out⟩
  | true =>
    simp only [h,↓reduceIte] at pick final
    obtain ⟨z,run,out⟩ := q.selected_run saved input
    exact ⟨_,z,_,_,_,p.src.computes s _,start,q.graph.arrive pick q.select_block rfl,
      run,by rw [final];exact out⟩

#print axioms selected_run
#print axioms routes
end Optimizer.Sir.Execution.Circular.Target
