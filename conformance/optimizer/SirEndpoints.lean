import SirHazardFlow
import SirSegments

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

def sorted (xs : List Nat) := xs.eraseDups.mergeSort

theorem nodup (xs : List Nat) : (sorted xs).Nodup :=
  (List.mergeSort_perm _ _).nodup_iff.mpr (GroupCache.unique xs)

theorem ordered (xs : List Nat) : (sorted xs).Pairwise (· < ·) := by
  have weak : (sorted xs).Pairwise (· ≤ ·) := by
    apply List.Pairwise.imp (R := fun a b => decide (a ≤ b) = true)
      (by intro a b h; exact of_decide_eq_true h)
    exact List.pairwise_mergeSort (by simp; omega) (by simp; omega) _
  have ne : (sorted xs).Pairwise (· ≠ ·) := nodup xs
  exact (weak.and ne).imp (fun h => Nat.lt_of_le_of_ne h.1 h.2)

theorem present : a ∈ sorted xs ↔ a ∈ xs := by simp [sorted,List.mem_eraseDups]

inductive Kind where
  | staged
  | committed
  | input

structure Request where
  kind : Kind
  span : Interval

def selected (q : Request) :=
  match q.kind with
  | .staged => Projected.Endpoint.staged q.span.lo q.span.hi
  | .committed => Projected.Endpoint.committed q.span.lo q.span.hi
  | .input => Projected.Endpoint.inputs

def collect (req : List Request) := (req.filter selected).map Request.span

theorem selected_iff (q : Request) :
    selected q ↔ q.kind ≠ .input ∧ q.span.lo < q.span.hi := by
  cases q with
  | mk t s => cases t <;> simp [selected,Projected.Endpoint.endpoint_inputs,
      Projected.Endpoint.endpoint_staged,Projected.Endpoint.endpoint_committed]

def bounds (rs : List Interval) (addr : Nat) := sorted (rs.flatMap fun q =>
  if q.object = addr then [q.lo,q.hi] else [])

theorem included {rs : List Interval} (m : r ∈ rs) :
    r.lo ∈ bounds rs r.object ∧ r.hi ∈ bounds rs r.object := by
  simp only [bounds,present,List.mem_flatMap]
  exact ⟨⟨r,m,by simp⟩,⟨r,m,by simp⟩⟩
#print axioms nodup
#print axioms ordered
#print axioms present
#print axioms selected_iff
#print axioms included
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

def adjacent (a : Nat) : List Nat → List Interval
  | x :: y :: rest => ⟨a,x,y⟩ :: adjacent a (y :: rest)
  | _ => []

theorem width (a : Nat) (xs : List Nat) :
    (adjacent a xs).length = Projected.Endpoint.intervals xs.length := by
  rw [Projected.Endpoint.endpoint_count]
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    cases xs with
    | nil => rfl
    | cons y rest => simp [adjacent,ih]

structure Pair (a : Nat) (xs : List Nat) (i : Nat) (s : Interval) : Prop where
  obj : s.object = a
  begin_mem : s.lo ∈ xs
  end_mem : s.hi ∈ xs
  lt : s.lo < s.hi
  index : (xs.filter (· < s.lo)).length = i
  next : ∀ x ∈ xs, x ≤ s.lo ∨ s.hi ≤ x

theorem pair (order : xs.Pairwise (· < ·)) (hit : (adjacent a xs)[i]? = some s) :
    Pair a xs i s := by
  induction xs generalizing i with
  | nil => simp [adjacent] at hit
  | cons x xs ih =>
    cases xs with
    | nil => simp [adjacent] at hit
    | cons y rest =>
      obtain ⟨early,tail⟩ := List.pairwise_cons.mp order
      cases i with
      | zero =>
        have h : ⟨a,x,y⟩ = s := by simpa [adjacent] using hit
        subst s
        refine ⟨rfl,by simp,by simp,early y (by simp),?_,?_⟩
        · have empty : ((y :: rest).filter (· < x)) = [] :=
            List.filter_eq_nil_iff.mpr fun z m => by
              have := early z m
              simp only [decide_eq_true_eq]
              omega
          simp [empty]
        · intro z m
          rcases List.mem_cons.mp m with rfl | m
          · exact .inl (Nat.le_refl _)
          rcases List.mem_cons.mp m with rfl | m
          · exact .inr (Nat.le_refl _)
          · exact .inr (Nat.le_of_lt ((List.pairwise_cons.mp tail).1 z m))
      | succ j =>
        have h := ih tail (i := j) (by simpa [adjacent] using hit)
        have lt := early _ h.begin_mem
        refine ⟨h.obj,List.mem_cons_of_mem _ h.begin_mem,List.mem_cons_of_mem _ h.end_mem,h.lt,?_,?_⟩
        · rw [List.filter_cons,if_pos (decide_eq_true lt),List.length_cons,h.index]
        · intro z m
          exact (List.mem_cons.mp m).elim (fun e => .inl (e.symm ▸ Nat.le_of_lt lt)) (h.next z)
#print axioms width
#print axioms pair
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

theorem about (a : Nat) (order : xs.Pairwise (· < ·)) {lo hi : Nat}
    (low : lo ∈ xs) (high : hi ∈ xs) (left : lo ≤ k) (right : k < hi) :
    ∃ s ∈ adjacent a xs, s.atBit a k := by
  induction xs generalizing lo with
  | nil => contradiction
  | cons x xs ih =>
    obtain ⟨before,tail⟩ := List.pairwise_cons.mp order
    have le : x ≤ k := by
      rcases List.mem_cons.mp low with h | m
      · omega
      · have := before lo m
        omega
    have h := (List.mem_cons.mp high).resolve_left (by omega)
    cases xs with
    | nil => contradiction
    | cons y rest =>
      rw [adjacent]
      by_cases lt : k < y
      · exact ⟨_,List.mem_cons_self,⟨rfl,le,lt⟩⟩
      · obtain ⟨s,m,on⟩ := ih tail List.mem_cons_self h (Nat.le_of_not_lt lt)
        exact ⟨s,List.mem_cons_of_mem _ m,on⟩

abbrev Entry := Segments.Table

def search (row : Entry) (lo hi : Nat) : Option (Nat × Nat) :=
  let x := Projected.Endpoint.first lo hi
  let y := Projected.Endpoint.last lo hi
  if Projected.Endpoint.empty lo hi then none
  else if x ∈ row.cuts ∧ y ∈ row.cuts then some (row.rank x,row.rank y)
  else none

theorem found (row : Entry) {lo hi : Nat} (lt : lo < hi)
    (first : lo ∈ row.cuts) (last : hi ∈ row.cuts) :
    search row lo hi = some (row.rank lo,row.rank hi) := by
  simp [search,Projected.Endpoint.endpoint_first,Projected.Endpoint.endpoint_last,
    Projected.Endpoint.endpoint_empty,Nat.not_le_of_gt lt,first,last]

theorem membership (base : Nat) (h : Pair a xs i s) (bit : s.atBit a k) {lo hi : Nat}
    (first : lo ∈ xs) (last : hi ∈ xs) :
    let row : Entry := ⟨base,xs⟩
    row.rank lo ≤ base + i ∧ base + i < row.rank hi ↔ lo ≤ k ∧ k < hi := by
  let row : Entry := ⟨base,xs⟩
  have eq : row.rank s.lo = base + i := by simp [row,Segments.Table.rank,h.index]
  have low : row.rank lo ≤ row.rank s.lo ↔ lo ≤ s.lo := Segments.Table.le h.begin_mem
  have high : row.rank s.lo < row.rank hi ↔ s.lo < hi := by
    rw [← Nat.not_le,Segments.Table.le h.begin_mem,Nat.not_le]
  change row.rank lo ≤ base + i ∧ base + i < row.rank hi ↔ _
  rw [← eq,low,high]
  obtain ⟨_,m,n⟩ := bit
  have := h.next lo first
  have := h.next hi last
  omega
#print axioms about
#print axioms found
#print axioms membership
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

variable (rs : List Interval)

def addresses := (sorted (rs.map Interval.object)).filter fun a =>
  !Projected.Endpoint.skip (bounds rs a).length

def cells (a : Nat) := adjacent a (bounds rs a)

def table := (addresses rs).flatMap (cells rs)

def base (a : Nat) :=
  (((addresses rs).takeWhile (· != a)).flatMap (cells rs)).length

def row (a : Nat) : Entry := ⟨base rs a,bounds rs a⟩

def lookup (r : Interval) :=
  if r.object ∈ addresses rs then search (row rs r.object) r.lo r.hi else none

theorem allocated (m : r ∈ rs) (lt : r.lo < r.hi) : r.object ∈ addresses rs := by
  obtain ⟨first,last⟩ := included m
  have pos := Segments.Table.strict first lt
  have two : 2 ≤ (bounds rs r.object).length := by
    have bound := Segments.Table.strict last (Nat.lt_succ_self r.hi)
    have := List.length_filter_le (fun x => decide (x < r.hi.succ)) (bounds rs r.object)
    omega
  exact List.mem_filter.mpr ⟨present.mpr (List.mem_map_of_mem m),
    by simp [Projected.Endpoint.endpoint_omit,Nat.not_lt_of_le two]⟩

theorem cell_object {a : Nat} (m : s ∈ cells rs a) : s.object = a := by
  obtain ⟨j,h⟩ := List.mem_iff_getElem?.mp m
  exact (pair (ordered _) h).obj

theorem separated {addrs : List Nat} (no : a ∉ addrs) (m : s ∈ addrs.flatMap (cells rs)) :
    s.object ≠ a := by
  obtain ⟨z,mz,hit⟩ := List.mem_flatMap.mp m
  rw [cell_object rs hit]
  exact fun h => no (h ▸ mz)

theorem split_at (m : a ∈ addresses rs) :
    ∃ pre post, table rs = pre ++ (cells rs a ++ post) ∧ base rs a = pre.length ∧
      ∀ t ∈ pre ++ post, t.object ≠ a := by
  obtain ⟨left,right,eq⟩ := List.append_of_mem m
  have nd : (addresses rs).Nodup := (nodup _).filter _
  rw [eq,List.nodup_append,List.nodup_cons] at nd
  have absent : a ∉ left := fun h => nd.2.2 a h a List.mem_cons_self rfl
  refine ⟨left.flatMap (cells rs),right.flatMap (cells rs),?_,?_,?_⟩
  · simp [table,eq]
  · have pass : ∀ k ∈ left, (k != a) = true := fun k mk =>
      bne_iff_ne.mpr fun h => absent (h ▸ mk)
    simp [base,eq,List.takeWhile_append_of_pos pass]
  · intro t h
    exact (List.mem_append.mp h).elim (separated rs absent) (separated rs nd.2.1.1)
#print axioms allocated
#print axioms cell_object
#print axioms separated
#print axioms split_at
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

variable (rs : List Interval)

theorem limit (a : Nat) {j : Nat} (cut : j ∈ bounds rs a) :
    (row rs a).rank j ≤ base rs a + (cells rs a).length := by
  have h := Segments.Table.fits (t := row rs a) cut
  simp only [row] at h ⊢
  simp only [cells,width,Projected.Endpoint.endpoint_count]
  omega

theorem span (m : r ∈ rs) (lt : r.lo < r.hi) :
    ∃ lo hi, lookup rs r = some (lo,hi) ∧ lo < hi ∧ hi ≤ (table rs).length := by
  have addr := allocated rs m lt
  obtain ⟨first,last⟩ := included m
  refine ⟨(row rs r.object).rank r.lo,(row rs r.object).rank r.hi,?_,?_,?_⟩
  · rw [lookup,if_pos addr]
    exact found _ lt first last
  · rw [← Nat.not_le,Segments.Table.le first,Nat.not_le]
    exact lt
  · obtain ⟨pre,post,eq,offset,_⟩ := split_at rs addr
    apply Nat.le_trans (limit rs _ last)
    simp [eq,offset]

theorem covers (m : r ∈ rs) (lo : r.lo ≤ k) (hi : k < r.hi) :
    ∃ s ∈ table rs, s.atBit r.object k := by
  obtain ⟨first,last⟩ := included m
  obtain ⟨s,slot,bit⟩ := about r.object (ordered _) first last lo hi
  exact ⟨s,List.mem_flatMap.mpr ⟨_,allocated rs m (by omega),slot⟩,bit⟩

theorem exact_range (m : r ∈ rs) (lt : r.lo < r.hi) {lo hi : Nat}
    (result : lookup rs r = some (lo,hi))
    (slot : (table rs)[i]? = some s) (bit : s.atBit a k) :
    lo ≤ i ∧ i < hi ↔ r.atBit a k := by
  have addr := allocated rs m lt
  obtain ⟨first,last⟩ := included m
  rw [lookup,if_pos addr,found _ lt first last] at result
  cases result
  obtain ⟨pre,post,eq,offset,other⟩ := split_at rs addr
  rw [eq] at slot
  by_cases before : i < pre.length
  · rw [List.getElem?_append_left before] at slot
    have ne := other s (List.mem_append_left _ (List.mem_of_getElem? slot))
    have low : pre.length ≤ (row rs r.object).rank r.lo := by
      simp [row,Segments.Table.rank,offset]
    simp [Nat.not_le_of_gt (Nat.lt_of_lt_of_le before low),Interval.atBit,← bit.1,Ne.symm ne]
  rw [List.getElem?_append_right (Nat.le_of_not_lt before)] at slot
  by_cases within : i - pre.length < (cells rs r.object).length
  · rw [List.getElem?_append_left within] at slot
    have h := pair (ordered _) slot
    have obj := h.obj.symm.trans bit.1
    have hit := membership (base rs r.object) h (a := r.object) (k := k)
      (by rw [obj]; exact bit) first last
    have align : base rs r.object + (i - pre.length) = i := by omega
    simp only [align] at hit
    exact hit.trans (by simp [Interval.atBit,obj])
  · rw [List.getElem?_append_right (Nat.le_of_not_lt within)] at slot
    have ne := other s (List.mem_append_right _ (List.mem_of_getElem? slot))
    have high := limit rs r.object last
    have after : ¬ i < (row rs r.object).rank r.hi := by omega
    simp [after,Interval.atBit,← bit.1,Ne.symm ne]
#print axioms limit
#print axioms span
#print axioms covers
#print axioms exact_range
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

variable (qs : List Request)

def set (qs : List Request) (q : Request) : List Action :=
  match lookup (collect qs) q.span with
  | none => []
  | some (lo,hi) =>
    match q.kind with
    | .staged => [.assign .store lo hi]
    | .committed => [.assign .publish lo hi]
    | .input => []

theorem proper {q : Request} (m : q ∈ qs) (real : q.kind ≠ .input)
    (lt : q.span.lo < q.span.hi) : q.span ∈ collect qs :=
  List.mem_map_of_mem (List.mem_filter.mpr ⟨m,(selected_iff q).mpr ⟨real,lt⟩⟩)

theorem exact_change {q : Request} (m : q ∈ qs) (real : q.kind ≠ .input)
    (slot : (s,i) ∈ (table (collect qs)).zipIdx) (bit : s.atBit a k) (prior : Bool) :
    (set qs q).foldl (advance i) prior =
      if q.span.object = a ∧ q.span.lo ≤ k ∧ k < q.span.hi then
        match q.kind with
        | .staged => true
        | _ => false
      else prior := by
  by_cases lt : q.span.lo < q.span.hi
  · have tracked := proper qs m real lt
    obtain ⟨lo,hi,hit,_,_⟩ := span _ tracked lt
    have eq := exact_range _ tracked lt hit (List.mk_mem_zipIdx_iff_getElem?.mp slot) bit
    unfold Interval.atBit at eq
    cases h : q.kind <;> simp [set,hit,h,advance,Update.marks,eq] at real ⊢
  · have empty : lookup (collect qs) q.span = none := by
      simp [lookup,search,Projected.Endpoint.endpoint_empty,Nat.le_of_not_lt lt]
    have no : ¬ (q.span.object = a ∧ q.span.lo ≤ k ∧ k < q.span.hi) := by omega
    simp [set,empty,no]

theorem covered {q : Request} (m : q ∈ qs) (real : q.kind ≠ .input) (bit : q.span.atBit a k) :
    ∃ row ∈ (table (collect qs)).zipIdx, row.1.atBit a k := by
  obtain ⟨rfl,lo,hi⟩ := bit
  obtain ⟨z,mem,inside⟩ := covers _ (proper qs m real (by omega)) lo hi
  obtain ⟨j,h⟩ := List.mem_iff_getElem?.mp mem
  exact ⟨(z,j),List.mk_mem_zipIdx_iff_getElem?.mpr h,inside⟩
#print axioms proper
#print axioms exact_change
#print axioms covered
end Optimizer.Sir.Execution.Endpoints

namespace Optimizer.Sir.Execution.Endpoints
open Hazards RoundTrip
variable {a b k i : Nat} {xs : List Nat} {s r : Interval}

variable (rs : List Interval)

def entire (obj : Nat) (change : Update) : List Action :=
  if obj ∈ addresses rs then
    [.assign change (base rs obj) (base rs obj + (cells rs obj).length)]
  else []

theorem all_cells (m : a ∈ addresses rs) (slot : (table rs)[i]? = some s) :
    base rs a ≤ i ∧ i < base rs a + (cells rs a).length ↔ s.object = a := by
  obtain ⟨pre,post,eq,offset,other⟩ := split_at rs m
  rw [eq] at slot
  rw [offset]
  by_cases before : i < pre.length
  · rw [List.getElem?_append_left before] at slot
    have ne := other s (List.mem_append_left _ (List.mem_of_getElem? slot))
    simp [Nat.not_le_of_gt before,ne]
  rw [List.getElem?_append_right (Nat.le_of_not_lt before)] at slot
  by_cases within : i - pre.length < (cells rs a).length
  · rw [List.getElem?_append_left within] at slot
    have eq := cell_object rs (List.mem_of_getElem? slot)
    rw [eq]
    omega
  · rw [List.getElem?_append_right (Nat.le_of_not_lt within)] at slot
    have ne := other s (List.mem_append_right _ (List.mem_of_getElem? slot))
    exact iff_of_false (by omega) ne

theorem exact_object (obj : Nat) (op : Update)
    (slot : (s,i) ∈ (table rs).zipIdx) (bit : s.atBit a k) (prior : Bool) :
    (entire rs obj op).foldl (advance i) prior = if obj = a then op.marks else prior := by
  by_cases h : obj ∈ addresses rs
  · have eq := all_cells rs h (List.mk_mem_zipIdx_iff_getElem?.mp slot)
    simp only [entire,h,↓reduceIte,List.foldl_cons,List.foldl_nil,advance,eq,bit.1]
    simp only [eq_comm (a := a) (b := obj)]
  · have ne : obj ≠ a := by
      intro same
      obtain ⟨z,hz,m⟩ := List.mem_flatMap.mp (List.fst_mem_of_mem_zipIdx slot)
      have eq := cell_object rs m
      exact h ((same.trans (bit.1.symm.trans eq)).symm ▸ hz)
    simp [entire,h,ne]
#print axioms all_cells
#print axioms exact_object
end Optimizer.Sir.Execution.Endpoints
