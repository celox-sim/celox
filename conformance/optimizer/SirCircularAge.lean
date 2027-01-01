import SirArrayLoop
import SirArraySearch

namespace Optimizer.Sir.Execution.Circular
open Count
variable {k : Nat}

abbrev lanes (k : Nat) := 2^k

/-- Scalar age is computed by subtracting the head and masking with
    N-1. The head has exactly the log2 N low bits. -/
def age (h : BitVec k) (i : Nat) :=
  (BitVec.ofNat k i - h) &&& BitVec.ofNat k (lanes k - 1)

def rotate (x : BitVec (lanes k)) (h : BitVec k) :=
  ((x ++ x) >>> h.toNat).setWidth (lanes k)

def index (h : BitVec k) (a : Nat) :=
  if h.toNat + a < lanes k then h.toNat + a else h.toNat + a - lanes k

theorem age_eq (h : BitVec k) {i : Nat} (hi : i < lanes k) :
    (age h i).toNat = if i < h.toNat then lanes k - h.toNat + i else i - h.toNat := by
  have all : BitVec.ofNat k (lanes k - 1) = BitVec.allOnes k := by
    apply BitVec.eq_of_toNat_eq
    rw [BitVec.toNat_ofNat,BitVec.toNat_allOnes,Nat.mod_eq_of_lt]
    have pos : 0 < 2^k := Nat.two_pow_pos _
    unfold lanes;omega
  rw [age,all,BitVec.and_allOnes,BitVec.toNat_sub,BitVec.toNat_ofNat,Nat.mod_eq_of_lt hi]
  have bound : h.toNat < lanes k := h.isLt
  change (lanes k - h.toNat + i) % lanes k = _
  split
  · exact Nat.mod_eq_of_lt (by omega)
  · rw [Nat.mod_eq_sub_mod (by omega)]
    rw [Nat.mod_eq_of_lt (by omega)]
    omega

theorem index_lt (h : BitVec k) {a : Nat} (ha : a < lanes k) : index h a < lanes k := by
  have le : h.toNat < lanes k := h.isLt
  unfold index; split <;> omega

theorem index_age (h : BitVec k) {i : Nat} (hi : i < lanes k) :
    index h (age h i).toNat = i := by
  have le : h.toNat < lanes k := h.isLt
  unfold index
  rw [age_eq _ hi]
  split <;> split <;> omega

theorem age_index (h : BitVec k) {a : Nat} (ha : a < lanes k) :
    (age h (index h a)).toNat = a := by
  rw [age_eq _ (index_lt h ha)]
  unfold index
  have le : h.toNat < lanes k := h.isLt
  split <;> split <;> omega

theorem rotated (x : BitVec (lanes k)) (h : BitVec k) {a : Nat} (ha : a < lanes k) :
    (rotate x h).getLsbD a = x.getLsbD (index h a) := by
  rw [rotate,BitVec.getLsbD_setWidth,BitVec.getLsbD_ushiftRight,BitVec.getLsbD_append]
  rw [decide_eq_true ha,Bool.true_and]
  unfold index
  split <;> rfl

theorem tagged (x : BitVec (lanes k)) (h : BitVec k) {i : Nat} (hi : i < lanes k) :
    (rotate x h).getLsbD (age h i).toNat = x.getLsbD i := by
  rw [rotated x h (age h i).isLt,index_age h hi]

#print axioms age_eq
#print axioms index_lt
#print axioms index_age
#print axioms age_index
#print axioms rotated
#print axioms tagged
end Optimizer.Sir.Execution.Circular

namespace Optimizer.Sir.Execution.Circular
open Count ArraySearch
variable {k : Nat}

structure Winner (k : Nat) where
  found : Bool
  best : BitVec k

def empty : Winner k := ⟨false,0⟩

def prefer (v : Winner k) (d : BitVec k) := !v.found || decide (d.toNat < v.best.toNat)

def offer (v : Winner k) (bit : Bool) (d : BitVec k) :=
  if bit && prefer v d then Winner.mk true d else v

def scan (x : BitVec (lanes k)) (h : BitVec k) : Nat → Winner k
  | 0 => empty
  | i+1 => offer (scan x h i) (x.getLsbD i) (age h i)

structure Minimum (x : BitVec (lanes k)) (h : BitVec k) (j : Nat) (v : Winner k) : Prop where
  miss : v.found = false → v.best = 0
  seen : v.found → ∃ i < j, x.getLsbD i ∧ v.best = age h i
  least : ∀ i < j, x.getLsbD i → v.found ∧ v.best.toNat ≤ (age h i).toNat

theorem scanned (x : BitVec (lanes k)) (h : BitVec k) (j : Nat) :
    Minimum x h j (scan x h j) := by
  induction j with
  | zero => exact ⟨fun _ => rfl,by simp [scan,empty],by simp⟩
  | succ j ih =>
    rw [scan,offer]
    split
    · next take =>
      obtain ⟨yes,better⟩ := Bool.and_eq_true_iff.mp take
      refine ⟨by simp,fun _ => ⟨j,by omega,yes,rfl⟩,?_⟩
      intro i lt appears
      refine ⟨rfl,?_⟩
      by_cases e : i = j
      · subst i; exact Nat.le_refl _
      obtain ⟨havePrev,prev⟩ := ih.least _ (show i < j by omega) appears
      simp [prefer,havePrev] at better
      exact Nat.le_trans (Nat.le_of_lt better) prev
    · next keep =>
      refine ⟨ih.miss,?_,?_⟩
      · intro ok
        obtain ⟨i,lt,yes,v⟩ := ih.seen ok
        exact ⟨i,by omega,yes,v⟩
      intro i lt yes
      by_cases e : i = j
      · subst i;simpa [prefer,yes] using keep
      · exact ih.least i (by omega) yes

def packed (x : BitVec (lanes k)) (h : BitVec k) : Winner k :=
  let y := rotate x h
  if nz y then ⟨true,BitVec.ofNat k (first y)⟩ else empty

theorem complete (x : BitVec (lanes k)) (h : BitVec k) :
    scan x h (lanes k) = packed x h := by
  let y := rotate x h
  have ok := scanned x h (lanes k)
  generalize scan x h (lanes k) = v at ok ⊢
  obtain ⟨b,d⟩ := v
  unfold packed
  by_cases none : y = 0
  · have miss : b = false := by
      apply Classical.byContradiction
      intro bad
      obtain ⟨i,lt,active,_⟩ := ok.seen (by simpa using bad)
      have present := (tagged x h lt).trans active
      rw [show rotate x h = 0 from none] at present
      simp at present
    have init : d = 0 := ok.miss miss
    subst b d
    simp [show rotate x h = 0 from none,nz,empty]
  · have lt : first y < lanes k := valid _ none
    have active : x.getLsbD (index h (first y)) := (rotated x h lt).symm.trans (hit _ lt)
    obtain ⟨found,upper⟩ := ok.least _ (index_lt _ lt) active
    rw [age_index _ lt] at upper
    obtain ⟨i,lt',yes,e⟩ := ok.seen found
    have lower : first y ≤ d.toNat := by
      apply Classical.byContradiction
      intro bad
      have p := before y (i := d.toNat) (by omega)
      have eq : d = age h i := e
      rw [eq,show y = rotate x h from rfl,tagged _ _ lt',yes] at p
      contradiction
    have use : nz (rotate x h) = true := decide_eq_true none
    simp only [use,↓reduceIte,Winner.mk.injEq]
    refine ⟨found,BitVec.eq_of_toNat_eq ?_⟩
    rw [BitVec.toNat_ofNat,Nat.mod_eq_of_lt lt]
    exact Nat.le_antisymm upper lower

#print axioms scanned
#print axioms complete
end Optimizer.Sir.Execution.Circular

namespace Optimizer.Sir.Execution.Circular
open ArraySearch Count Dce
open Dispatch (Slot)
open CaseSplit (resize)
variable {k n : Nat} {w : Nat → Nat} {s t : Frame w} {v : Winner k}

theorem send_cons (d a : Slot w n) (ps xs : List Nat) (s t : Frame w) :
    transfer s (d.reg :: ps) (a.reg :: xs) t =
      transfer s ps xs (d.set t (a.read s)) := by
  have same {a b c : Nat} (ab : a = b) (cb : c = b) (v : Word a) :
      resize (ab.trans cb.symm) v = resize cb.symm (resize ab v) := by cases ab; cases cb; rfl
  rw [transfer,dif_pos (a.fit.trans d.fit.symm)]
  exact congrArg (fun v => transfer s ps xs (write id t d.reg v)) (same a.fit d.fit _)

structure Pair (w : Nat → Nat) (k : Nat) where
  found : Slot w 1
  best : Slot w k
  diff : best.reg ≠ found.reg

namespace Pair
variable (d : Pair w k) {live : Live}

def ids := [d.found.reg,d.best.reg]
def set (s : Frame w) (v : Winner k) :=
  d.best.set (d.found.set s (flag v.found)) (known v.best)
def Has (s : Frame w) (v : Winner k) :=
  d.found.read s = flag v.found ∧ d.best.read s = known v.best

theorem has (s : Frame w) (v : Winner k) : d.Has (d.set s v) v := by
  rw [Has,set,read_keep _ _ _ _ d.diff,Slot.get,Slot.get]
  exact ⟨rfl,rfl⟩

theorem keep (hs : Agree live s t) (v : Winner k) : Agree live (d.set s v) (d.set t v) :=
  (hs.write _ _).write _ _

theorem private_set (hs : Agree live s t) (v : Winner k) (hf : ¬live d.found.reg)
    (hb : ¬live d.best.reg) : Agree live (d.set s v) t :=
  touch (r := d.best) (touch (r := d.found) hs hf) hb

theorem send {a : Pair w k} (h : a.Has s v) (acc : Frame w) :
    transfer s d.ids a.ids acc = some (d.set acc v) := by
  rw [ids,ids,send_cons,send_cons,h.1,h.2];rfl

theorem init (s : Frame w) (sg : Nat → Bool) :
    body false sg [constant d.found 0,constant d.best 0] s = ([],d.set s empty,none) := by
  simp only [body,imm,List.nil_append]
  rfl

#print axioms has
#print axioms keep
#print axioms private_set
#print axioms send
#print axioms init
end Pair
#print axioms send_cons
end Optimizer.Sir.Execution.Circular

namespace Optimizer.Sir.Execution.Circular
open ArraySearch Count Dce
open Dispatch (Slot)
variable {k : Nat} {w : Nat → Nat}

structure Source (w : Nat → Nat) (k : Nat) where
  mask : Slot w (lanes k)
  head : Slot w k
  out : Pair w k
  maskFree : out.found.reg ≠ mask.reg
  headFree : out.found.reg ≠ head.reg

namespace Source
variable (a : Source w k)

/-- A common specification at the split. Both the five-block loop
    and the selected/empty graph refine this computation. -/
def expression : Code w :=
  [pair a.out.found a.mask a.head (fun x h => flag (scan (bits x) (bits h) (lanes k)).found),
   pair a.out.best a.mask a.head (fun x h => known (scan (bits x) (bits h) (lanes k)).best)]

def predicate (s : Frame w) := bits (a.mask.read s)
def start (s : Frame w) := bits (a.head.read s)
def state (s : Frame w) (i : Nat) := scan (a.predicate s) (a.start s) i
def target (s : Frame w) := a.out.set s (a.state s (lanes k))

theorem computes (s : Frame w) (sg : Nat → Bool) :
    body false sg a.expression s = ([],a.target s,none) := by
  simp only [expression,body,binary,read_keep _ _ _ _ a.maskFree,
    read_keep _ _ _ _ a.headFree,List.nil_append]
  rfl

#print axioms computes
end Source

structure Site (u : FiniteUnit) (k : Nat) where
  src : Source u.code.width k
  site : Segment u src.expression
  join : Nat
  fresh : ∀ i ∈ u.keys, i < join

namespace Site
variable {u : FiniteUnit} (p : Site u k)

def graph (pre : Code u.code.width) (route : Terminator) (inside : List (Block u.code.width)) :
    Subgraph u := ⟨_,p.site,p.join,p.fresh,p.src.out.ids,pre,route,inside⟩

theorem visible : Unused.marked u p.src.mask.reg ∧ Unused.marked u p.src.head.reg := by
  let use := pair p.src.out.found p.src.mask p.src.head (fun x h =>
    flag (scan (bits x) (bits h) (lanes k)).found)
  have ins : use ∈ instructions u :=
    FiniteUnit.rows_subset p.site.found (fun _ b => b.instructions) (by simp [Source.expression,use])
  have mem : ∀ r ∈ [p.src.mask.reg,p.src.head.reg], Unused.marked u r := by
    intro r hr
    have m : r ∈ (instructions u).flatMap fun i => (info i).uses :=
      List.mem_flatMap.mpr ⟨_,ins,hr⟩
    simp [Unused.marked,m]
  exact ⟨mem _ (by simp),mem _ (by simp)⟩

theorem mask {s t : Frame u.code.width} (h : Agree (Unused.marked u) s t) :
    p.src.mask.read s = p.src.mask.read t := by simp only [Slot.read,h.regs _ p.visible.1]

theorem head {s t : Frame u.code.width} (h : Agree (Unused.marked u) s t) :
    p.src.head.read s = p.src.head.read t := by simp only [Slot.read,h.regs _ p.visible.2]

#print axioms visible
#print axioms mask
#print axioms head
end Site
end Optimizer.Sir.Execution.Circular
