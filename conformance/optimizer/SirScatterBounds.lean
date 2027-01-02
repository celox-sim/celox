import Projected

namespace Optimizer.Sir.Execution.Scatter
open Projected.Scatter
variable {w start count lane last limit bytes : Nat}

theorem access_end_iff :
    accessEnd limit start w lane bytes = some last ↔
      w * lane ≤ limit ∧ start + w * lane ≤ limit ∧
        (start + w * lane) / 8 + bytes ≤ limit ∧ (start + w * lane) / 8 + bytes = last := by
  by_cases a : w * lane ≤ limit
  · by_cases b : start + w * lane ≤ limit
    · by_cases c : (start + w * lane) / 8 + bytes ≤ limit <;>
        simp [accessEnd, checked, a, b, c]
    · simp [accessEnd, checked, a, b]
  · simp [accessEnd, checked, a]

theorem contained_iff :
    contained limit start w lane bytes last = true ↔
      w * lane ≤ limit ∧ start + w * lane ≤ limit ∧
        (start + w * lane) / 8 + bytes ≤ limit ∧ (start + w * lane) / 8 + bytes ≤ last := by
  unfold contained
  cases e : accessEnd limit start w lane bytes with
  | none =>
    simp only [Option.any, Bool.false_eq_true, false_iff]
    rintro ⟨a,b,c,_⟩
    have := access_end_iff.mpr ⟨a,b,c,rfl⟩
    simp [e] at this
  | some n =>
    obtain ⟨a,b,c,rfl⟩ := access_end_iff.mp e
    simp [a,b,c]

theorem prefix_closed {i : Nat} (hi : i ≤ lane)
    (ok : contained limit start w lane bytes last) :
    contained limit start w i bytes last := by
  obtain ⟨u,v,r,s⟩ := contained_iff.mp ok
  have := Nat.mul_le_mul_left w hi
  rw [contained_iff]
  omega

theorem access_shape (ok : nativeBytes w = some bytes) :
    1 ≤ w ∧ w ≤ 64 ∧ w ≤ 8 * bytes ∧
      (bytes = 1 ∨ bytes = 2 ∨ bytes = 4 ∨ bytes = 8) := by
  unfold nativeBytes at ok
  split at ok
  · injection ok; omega
  split at ok
  · injection ok; omega
  split at ok
  · injection ok; omega
  split at ok
  · injection ok; omega
  · contradiction

theorem can_size (pos : 0 < w) (max : w ≤ 64) : ∃ n, nativeBytes w = some n := by
  unfold nativeBytes
  split
  · exact ⟨_,rfl⟩
  split
  · exact ⟨_,rfl⟩
  split
  · exact ⟨_,rfl⟩
  split
  · exact ⟨_,rfl⟩
  · omega

theorem worst_case {bit : Nat} (ok : nativeBytes (w + 7) = some bytes) :
    w ≤ 57 ∧ bit % 8 + w ≤ bytes * 8 := by
  have := access_shape ok
  omega

/-- The native access begins at or beyond the first store byte. It
    covers the requested bit interval and ends within the store bytes. -/
structure Footprint (start stop bit width bytes : Nat) : Prop where
  afterStart : start / 8 ≤ bit / 8
  covers : bit + width ≤ 8 * (bit / 8 + bytes)
  within : bit / 8 + bytes ≤ stop

theorem footprint (ok : nativeBytes (w + 7) = some bytes)
    (h : contained limit start w lane bytes last) :
    Footprint start last (start + w * lane) w bytes := by
  have := worst_case (bit := start + w * lane) ok
  have := contained_iff.mp h
  constructor <;> omega

#print axioms access_end_iff
#print axioms contained_iff
#print axioms prefix_closed
#print axioms access_shape
#print axioms can_size
#print axioms worst_case
#print axioms footprint
end Optimizer.Sir.Execution.Scatter

namespace Optimizer.Sir.Execution.Scatter
open Projected.Scatter
variable {w start count lane last limit bytes : Nat}

variable {ok : Nat → Bool}

theorem dynamic_size (count : Nat) (ok : Nat → Bool) : dynamicCount count ok ≤ count := by
  simpa [dynamicCount] using (List.takeWhile_prefix (l := List.range' 0 count) ok).length_le

theorem prefix_ok (i : lane < dynamicCount count ok) : ok lane = true := by
  let xs := List.range' 0 count
  have j : lane < (xs.takeWhile ok).length := by simpa [dynamicCount, xs] using i
  have t := List.all_eq_true.mp (List.all_takeWhile (l := xs) (p := ok)) _ (List.getElem_mem j)
  rw [(List.takeWhile_prefix ok).getElem j] at t
  simpa [xs] using t

theorem split_iff (h : invalidSplit (dynamicCount count ok) count ok = false) (inRange : lane < count) :
    ok lane = true ↔ lane < dynamicCount count ok := by
  refine ⟨fun e => ?_,prefix_ok⟩
  simp only [invalidSplit, Bool.or_eq_false_iff, List.any_eq_false] at h
  by_cases m : lane < dynamicCount count ok
  · exact m
  · have mem : lane ∈ List.range' (dynamicCount count ok) (count - dynamicCount count ok) := by
      rw [List.mem_range']
      exact ⟨lane - dynamicCount count ok,by omega,by omega⟩
    exact False.elim (h.2 lane mem e)

theorem split_positive (h : invalidSplit (dynamicCount count ok) count ok = false) :
    0 < dynamicCount count ok := by
  simp [invalidSplit] at h
  omega

theorem static_iff {bit : Nat} :
    rejectStatic last (staticEnd limit bit bytes) = false ↔
      bit / 8 + bytes ≤ limit ∧ bit / 8 + bytes ≤ last := by
  unfold staticEnd checked
  split <;> simp [rejectStatic] <;> omega

theorem static_footprint {first : Nat}
    (ok : nativeBytes (staticWidth (peeledBit start w (peeledIndex first (first + lane))) w) = some bytes)
    (h : rejectStatic last
      (staticEnd limit (peeledBit start w (peeledIndex first (first + lane))) bytes) = false) :
    Footprint start last (start + w * lane) w bytes := by
  have cover := access_shape ok
  have bounds := static_iff.mp h
  simp only [staticWidth,peeledBit,peeledIndex,Nat.add_sub_cancel_left] at cover bounds
  constructor <;> omega

def dynamicTest (limit start w count bytes : Nat) (i : Nat) : Bool :=
  contained limit start w i bytes (stopByte (start + w * count))

def prefixSize (limit start w count bytes : Nat) :=
  dynamicCount count (dynamicTest limit start w count bytes)

structure Layout (limit start w count bytes : Nat) : Prop where
  positive : 0 < w
  fits : start + w * count ≤ limit
  cap : tooWide w = false
  size : nativeBytes (worstWidth w) = some bytes
  split : invalidSplit (prefixSize limit start w count bytes) count
    (dynamicTest limit start w count bytes) = false

theorem Layout.dynamic (l : Layout limit start w count bytes)
    (i : lane < prefixSize limit start w count bytes) :
    Footprint start (stopByte (start + w * count)) (start + w * lane) w bytes :=
  footprint (limit := limit) l.size
    (prefix_ok (ok := dynamicTest limit start w count bytes) (count := count) i)

theorem Layout.partition (l : Layout limit start w count bytes) :
    0 < prefixSize limit start w count bytes ∧ prefixSize limit start w count bytes ≤ count ∧
    ∀ i, i < count → (dynamicTest limit start w count bytes i = true ↔
      i < prefixSize limit start w count bytes) :=
  ⟨split_positive l.split, dynamic_size _ _,fun _ h => split_iff l.split h⟩

#print axioms dynamic_size
#print axioms prefix_ok
#print axioms split_iff
#print axioms split_positive
#print axioms static_iff
#print axioms static_footprint
#print axioms Layout.dynamic
#print axioms Layout.partition
end Optimizer.Sir.Execution.Scatter

namespace Optimizer.Sir.Execution.Scatter
open Projected.Scatter
variable {w start count lane last limit bytes : Nat}

/-- Index in key order. The source matcher checks the key of every
    element, so taking the slice at d amounts to dropping d indices. -/
def keys (first count : Nat) := (List.range' 0 count).map (first + ·)

def tailKeys (first count d : Nat) := (keys first count).drop d

variable {first key d maxKey : Nat}

theorem tail_keys (first count d : Nat) :
    tailKeys first count d = (List.range' d (count - d)).map (first + ·) := by
  simp [tailKeys,keys,← List.map_drop,List.drop_range']

theorem in_tail : key ∈ tailKeys first count d ↔
    ∃ lane, d ≤ lane ∧ lane < count ∧ first + lane = key := by
  rw [tail_keys,List.mem_map]
  constructor
  · rintro ⟨i,hi,rfl⟩
    obtain ⟨j,r,e⟩ := List.mem_range'.mp hi
    exact ⟨i,by omega,by omega,rfl⟩
  · rintro ⟨i,a,b,rfl⟩
    exact ⟨i,List.mem_range'.mpr ⟨i-d,by omega,by omega⟩,rfl⟩

theorem unique_keys (first count d : Nat) : (tailKeys first count d).Nodup := by
  rw [tail_keys]
  rw [List.map_add_range']
  exact List.nodup_range'

def staticOK (limit first start w count key : Nat) : Bool :=
  let lane := peeledIndex first key
  let bit := peeledBit start w lane
  let shifted := staticWidth bit w
  first ≤ key && lane ≤ limit && w * lane ≤ limit && bit ≤ limit && shifted ≤ limit &&
    (nativeBytes shifted).any fun bytes =>
      !(rejectStatic (stopByte (start + w * count)) (staticEnd limit bit bytes))

theorem static_ok (ok : staticOK limit first start w count (first + lane) = true) :
    ∃ n, nativeBytes (staticWidth (start + w * lane) w) = some n ∧
      Footprint start (stopByte (start + w * count)) (start + w * lane) w n := by
  simp only [staticOK, Bool.and_eq_true, peeledBit, peeledIndex, Nat.add_sub_cancel_left] at ok
  cases h : nativeBytes (staticWidth (start + w * lane) w) with
  | none => simp [h] at ok
  | some n =>
    have e := ok.2
    simp [h] at e
    refine ⟨n,rfl,static_footprint (limit := limit) (first := first) ?_ ?_⟩
    · simpa only [peeledBit,peeledIndex,Nat.add_sub_cancel_left] using h
    · simpa only [peeledBit,peeledIndex,Nat.add_sub_cancel_left] using e

structure Split where
  upper : Nat
  peeled : List Nat
  deriving DecidableEq, Repr

/-- The part of plan_store between array checks and dead-code analysis.
    The preceding matcher has already rejected zero widths, key overflow
    and any element not keyed by first plus its low-to-high index. -/
def plan? (limit maxKey first start w count : Nat) : Option Split :=
  let total := start + w * count
  if tooWide w || limit < total || limit < worstWidth w then none else
    match nativeBytes (worstWidth w) with
    | none => none
    | some bytes =>
      let d := prefixSize limit start w count bytes
      if invalidSplit d count (dynamicTest limit start w count bytes) then none else
        let upper := first + spanFor d
        let tail := tailKeys first count d
        if maxKey < upper then none else
          if tail.all (staticOK limit first start w count) then some ⟨upper,tail⟩ else none

structure Accepted (limit maxKey first start w count bytes : Nat) (r : Split) : Prop
    extends Layout limit start w count bytes where
  upper : r.upper = first + spanFor (prefixSize limit start w count bytes)
  bound : r.upper ≤ maxKey
  peeled : r.peeled = tailKeys first count (prefixSize limit start w count bytes)
  checkedTail : ∀ k ∈ r.peeled, staticOK limit first start w count k

variable {r : Split}

theorem plan_accepted (pos : 0 < w) (h : plan? limit maxKey first start w count = some r) :
    ∃ n, Accepted limit maxKey first start w count n r := by
  unfold plan? at h
  dsimp only at h
  split at h
  · contradiction
  next guard =>
    simp only [Bool.or_eq_true, decide_eq_true_eq, not_or, Bool.not_eq_true, Nat.not_lt] at guard
    split at h
    · contradiction
    next n size =>
      split at h
      · contradiction
      next valid =>
        split at h
        · contradiction
        next le =>
          split at h
          next ok =>
            injection h with eq
            subst r
            exact ⟨n,⟨⟨pos,guard.1.2,guard.1.1,size,(Bool.not_eq_true _).mp valid⟩,
              rfl,Nat.le_of_not_lt le,rfl,List.all_eq_true.mp ok⟩⟩
          · contradiction

#print axioms tail_keys
#print axioms in_tail
#print axioms unique_keys
#print axioms static_ok
#print axioms plan_accepted
end Optimizer.Sir.Execution.Scatter

namespace Optimizer.Sir.Execution.Scatter
open Projected.Scatter
variable {w start count lane last limit bytes : Nat}

variable {first key maxKey : Nat} {r : Split}

def window (first : Nat) (r : Split) (key : Nat) := first ≤ key ∧ key ≤ r.upper

section

variable (a : Accepted limit maxKey first start w count bytes r)
include a

theorem Accepted.window_iff : window first r key ↔
    ∃ i, i < prefixSize limit start w count bytes ∧ first + i = key := by
  have := a.partition.1
  unfold window
  rw [a.upper,spanFor]
  constructor
  · rintro ⟨lo,hi⟩
    exact ⟨key - first,by omega,by omega⟩
  · rintro ⟨i,hi,rfl⟩
    omega

theorem Accepted.peeled_iff : key ∈ r.peeled ↔
    ∃ i, prefixSize limit start w count bytes ≤ i ∧ i < count ∧ first + i = key := by
  rw [a.peeled,in_tail]

theorem Accepted.disjoint (h : key ∈ r.peeled) : ¬ window first r key := by
  obtain ⟨i,l,_,rfl⟩ := a.peeled_iff.mp h
  intro e
  obtain ⟨j,s,t⟩ := a.window_iff.mp e
  omega

theorem Accepted.exact_keys : (window first r key ∨ key ∈ r.peeled) ↔
    ∃ i, i < count ∧ first + i = key := by
  rw [a.window_iff,a.peeled_iff]
  constructor
  · rintro (⟨i,hi,e⟩|⟨i,_,hi,e⟩)
    · exact ⟨i, Nat.lt_of_lt_of_le hi a.partition.2.1,e⟩
    · exact ⟨i,hi,e⟩
  · rintro ⟨i,hi,e⟩
    rcases Nat.lt_or_ge i (prefixSize limit start w count bytes) with lt|ge
    · exact Or.inl ⟨i,lt,e⟩
    · exact Or.inr ⟨i,ge,hi,e⟩

theorem Accepted.covers (inRange : lane < count) :
    start + w * lane + w ≤ start + w * count ∧
    ((window first r (first + lane) ∧
      Footprint start (stopByte (start + w * count)) (start + w * lane) w bytes) ∨
    (first + lane ∈ r.peeled ∧
      ∃ n, nativeBytes (staticWidth (start + w * lane) w) = some n ∧
        Footprint start (stopByte (start + w * count)) (start + w * lane) w n)) := by
  constructor
  · have := Nat.mul_le_mul_left w (Nat.succ_le_of_lt inRange)
    rw [Nat.mul_succ] at this
    omega
  · rcases Nat.lt_or_ge lane (prefixSize limit start w count bytes) with lt|ge
    · exact Or.inl ⟨a.window_iff.mpr ⟨lane,lt,rfl⟩,a.dynamic lt⟩
    · have mem := a.peeled_iff.mpr ⟨lane,ge,inRange,rfl⟩
      exact Or.inr ⟨mem,static_ok (limit := limit) (first := first) (a.checkedTail _ mem)⟩

end

/-- The split is computed, with no premise specifying a good prefix or
    a good partition. Every index has exactly one lowering, and its
    machine access stays within the bytes of the full store. -/
theorem plan_all (pos : 0 < w) (h : plan? limit maxKey first start w count = some r) :
    r.peeled.Nodup ∧
    (∀ k, k ∈ r.peeled → ¬window first r k) ∧
    (∀ k, (window first r k ∨ k ∈ r.peeled) ↔ ∃ i, i < count ∧ first + i = k) ∧
    ∀ i, i < count → ∃ n, Footprint start (stopByte (start + w * count)) (start + w * i) w n := by
  obtain ⟨n,a⟩ := plan_accepted pos h
  refine ⟨a.peeled.symm ▸ unique_keys _ _ _, fun _ => a.disjoint, fun _ => a.exact_keys,?_⟩
  intro i hi
  rcases (a.covers hi).2 with ⟨_,e⟩|⟨_,m,_,e⟩
  · exact ⟨n,e⟩
  · exact ⟨m,e⟩

-- A 24-bit lane needs four bytes in the dynamic form. Only the
-- first two fit, while the last static lane also needs four bytes.
theorem reject_uncovered : plan? 1000 255 0 0 24 3 = none := by decide

-- Eight-bit lanes need two dynamic bytes, but the aligned last
-- lane needs only one byte when emitted as a static access.
theorem peel_last : plan? 1000 255 15 0 8 4 = some ⟨17,[18]⟩ := by decide

#print axioms Accepted.window_iff
#print axioms Accepted.peeled_iff
#print axioms Accepted.disjoint
#print axioms Accepted.exact_keys
#print axioms Accepted.covers
#print axioms plan_all
#print axioms reject_uncovered
#print axioms peel_last
end Optimizer.Sir.Execution.Scatter
