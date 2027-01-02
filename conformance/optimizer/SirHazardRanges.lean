import SirObservations

namespace Optimizer.Sir.Execution.HazardRanges
open Hazards Projected.Coalesce
variable {a k i : Nat}

abbrev Span := Nat × Nat

def Includes (x : Span) (i : Nat) := x.1 ≤ i ∧ i < x.2

def Covers (xs : List Span) (i : Nat) := ∃ x ∈ xs, Includes x i

def Valid (xs : List Span) := ∀ x ∈ xs, x.1 < x.2

def Order (x y : Span) := x.1 ≤ y.1

def join (x y : Span) := (x.1,combine x.2 y.2)

def scan (x : Span) : List Span → List Span
  | [] => [x]
  | y :: ys =>
    if touch y.1 x.2 then scan (join x y) ys
    else x :: scan y ys

theorem cons (x : Span) (xs : List Span) :
    Covers (x :: xs) i ↔ Includes x i ∨ Covers xs i := by
  simp [Covers]

theorem join_iff {x y : Span} (order : Order x y) (hit : touch y.1 x.2) :
    Includes (join x y) i ↔ Includes x i ∨ Includes y i := by
  simp only [coalesce_touch,decide_eq_true_eq] at hit
  simp only [Order] at order
  simp only [Includes,join,coalesce_combine]
  omega

theorem scan_iff (x : Span) (xs : List Span) (order : (x :: xs).Pairwise Order) :
    Covers (scan x xs) i ↔ Covers (x :: xs) i := by
  induction xs generalizing x with
  | nil => rfl
  | cons y ys ih =>
    obtain ⟨low,rest⟩ := List.pairwise_cons.mp order
    rw [scan]
    split
    · rename_i touch
      have good : (join x y :: ys).Pairwise Order :=
        List.pairwise_cons.mpr ⟨fun z m => low z (List.mem_cons_of_mem y m),
          (List.pairwise_cons.mp rest).2⟩
      rw [ih _ good,cons,join_iff (low y List.mem_cons_self) touch,cons x,cons y,or_assoc]
    · rw [cons,ih _ rest,cons x]

theorem scan_valid (x : Span) (xs : List Span) (proper : Valid (x :: xs)) : Valid (scan x xs) := by
  induction xs generalizing x with
  | nil => exact proper
  | cons y ys ih =>
    have h := proper x List.mem_cons_self
    rw [scan]
    split
    · apply ih
      intro z m
      rcases List.mem_cons.mp m with rfl | m
      · simp only [join,coalesce_combine]
        omega
      · exact proper _ (by simp [m])
    · intro z m
      rcases List.mem_cons.mp m with rfl | m
      · exact h
      · exact ih y (fun _ mem => proper _ (List.mem_cons_of_mem x mem)) _ m
#print axioms cons
#print axioms join_iff
#print axioms scan_iff
#print axioms scan_valid
end Optimizer.Sir.Execution.HazardRanges

namespace Optimizer.Sir.Execution.HazardRanges
open Hazards Projected.Coalesce
variable {a k i : Nat}

def le (x y : Span) := decide (key x ≤ key y)

def normalize : List Span → List Span
  | [] => []
  | x :: xs => scan x xs

/-- Rust may reorder equal keys. The proof permits any permutation
    sorted by the projected key, including ties with different ends. -/
theorem sorted {xs ys : List Span} (order : ys.Pairwise Order) (permutation : ys.Perm xs) :
    (Covers (normalize ys) i ↔ Covers xs i) ∧ (Valid xs → Valid (normalize ys)) := by
  have same : Covers ys i ↔ Covers xs i := by
    simp only [Covers,permutation.mem_iff]
  have valid : Valid xs → Valid ys :=
    fun h x m => h x (permutation.mem_iff.mp m)
  cases ys with
  | nil => exact ⟨same,valid⟩
  | cons x ys => exact ⟨(scan_iff x _ order).trans same,fun h => scan_valid x _ (valid h)⟩

def insert (xs : List Span) (x : Span) :=
  if discard x.1 x.2 then xs else normalize ((xs ++ [x]).mergeSort le)

theorem inserted (xs : List Span) (x : Span) :
    (Covers (insert xs x) i ↔ Covers xs i ∨ Includes x i) ∧
    (Valid xs → Valid (insert xs x)) := by
  rw [insert,coalesce_discard]
  split
  · rename_i h
    simp only [decide_eq_true_eq] at h
    have no : ¬Includes x i := by unfold Includes; omega
    simp [no]
  · rename_i h
    have lt : x.1 < x.2 := by simp at h; exact h
    have order : ((xs ++ [x]).mergeSort le).Pairwise Order := by
      have h := List.pairwise_mergeSort (le := le)
        (by intro u v w; simp [le]; omega) (by intro u v; simp [le]; omega) (xs ++ [x])
      exact h.imp (by intro a b; simp [le,Order,coalesce_key])
    obtain ⟨covers,proper⟩ := sorted (i := i) order (List.mergeSort_perm _ _)
    refine ⟨covers.trans ?_,fun h => proper ?_⟩
    · simp [Covers]
    · intro y m
      rcases List.mem_append.mp m with old | last
      · exact h _ old
      · cases List.mem_singleton.mp last
        exact lt
#print axioms sorted
#print axioms inserted
end Optimizer.Sir.Execution.HazardRanges

namespace Optimizer.Sir.Execution.HazardRanges
open Hazards Projected.Coalesce
variable {a k i : Nat}

def add (addr : Nat) (xs : List Span) (r : Interval) :=
  if r.object = addr then insert xs (r.lo,r.hi) else xs

def ranges (rs : List Interval) (addr : Nat) := rs.foldl (add addr) []

theorem aggregate (rs : List Interval) (xs : List Span) :
    (Covers (rs.foldl (add a) xs) i ↔ Covers xs i ∨ ∃ r ∈ rs, r.atBit a i) ∧
    (Valid xs → Valid (rs.foldl (add a) xs)) := by
  induction rs generalizing xs with
  | nil => simp
  | cons r rs ih =>
    obtain ⟨eq,valid⟩ := ih (add a xs r)
    rw [List.foldl_cons]
    refine ⟨eq.trans ?_,fun h => valid ?_⟩
    · have hit : Covers (add a xs r) i ↔ Covers xs i ∨ r.atBit a i := by
        by_cases same : r.object = a
        · simpa [add,same,Interval.atBit,Includes] using (inserted (i := i) xs (r.lo,r.hi)).1
        · simp [add,Interval.atBit,same]
      rw [hit]
      simp [or_assoc]
    · unfold add
      split
      · exact (inserted (i := i) xs _).2 h
      · exact h

theorem coverage (rs : List Interval) :
    Covers (ranges rs a) k ↔ ∃ r ∈ rs, r.atBit a k := by
  simpa [ranges,Covers] using (aggregate (a := a) (i := k) rs []).1

theorem valid (rs : List Interval) (a : Nat) : Valid (ranges rs a) :=
  (aggregate (a := a) (i := 0) rs []).2 (by simp [Valid])

def overlaps (rs : List Interval) (limit addr lo bits : Nat) :=
  (ranges rs addr).any fun r => left lo r.2 && right r.1 (stop limit lo bits)

theorem query (rs : List Interval) (limit addr lo bits : Nat)
    (start : lo < limit) (positive : 0 < bits) :
    overlaps rs limit addr lo bits ↔
      ∃ i, lo ≤ i ∧ i < lo + bits ∧ i < limit ∧ ∃ r ∈ rs, r.atBit addr i := by
  simp only [overlaps,List.any_eq_true,Bool.and_eq_true_iff,
    coalesce_left,coalesce_right,coalesce_stop,decide_eq_true_eq]
  constructor
  · rintro ⟨x,m,p,q⟩
    have := valid rs addr x m
    exact ⟨max lo x.1,by omega,by omega,by omega,
      (coverage rs).mp ⟨x,m,by unfold Includes; omega⟩⟩
  · rintro ⟨i,p,q,h,m⟩
    obtain ⟨x,m,lower,upper⟩ := (coverage rs).mpr m
    exact ⟨x,m,by omega,by omega⟩
#print axioms aggregate
#print axioms coverage
#print axioms valid
#print axioms query
end Optimizer.Sir.Execution.HazardRanges

namespace Optimizer.Sir.Execution.HazardRanges
open Hazards Projected.Coalesce
variable {a k i : Nat}

variable {α : Type} [DecidableEq α] (p : Endpoints.Program α)

def accepted (limit : Nat) (r : Interval) :=
  !overlaps p.model.hazards limit r.object r.lo (r.hi - r.lo)

theorem safe_iff (limit : Nat) (r : Interval) (bound : r.hi ≤ limit) (lt : r.lo < r.hi) :
    accepted p limit r ↔ Endpoints.Safe p r := by
  unfold accepted Endpoints.Safe Endpoints.hazard
  rw [Bool.not_eq_true',← Bool.not_eq_true,query _ _ _ _ _ (by omega) (by omega)]
  constructor
  · intro no i low high m
    exact no ⟨i,low,by omega,by omega,m⟩
  · rintro h ⟨i,low,high,_,m⟩
    exact h i low (by omega) m

theorem arbitrary_order (limit start count addr : Nat) (startOk : start < limit) (n : 0 < count)
    {rs ss : List Interval} (perm : rs.Perm ss) :
    overlaps rs limit addr start count = overlaps ss limit addr start count := by
  apply Bool.eq_iff_iff.mpr
  rw [query _ _ _ _ _ startOk n,query _ _ _ _ _ startOk n]
  simp only [perm.mem_iff]

private def examples : List Interval :=
  [⟨3,10,16⟩,⟨3,1,5⟩,⟨9,70,100⟩,⟨3,3,8⟩,⟨3,8,10⟩,⟨3,12,12⟩]

theorem combined : ranges examples 3 = [(1,16)] := by cbv

theorem boundary :
    overlaps examples 99 3 16 16 = false ∧
    overlaps examples 99 3 15 1 = true ∧
    overlaps examples 99 9 98 24 = true ∧
    overlaps examples 99 3 70 24 = false := by cbv
#print axioms safe_iff
#print axioms arbitrary_order
#print axioms combined
#print axioms boundary
end Optimizer.Sir.Execution.HazardRanges
