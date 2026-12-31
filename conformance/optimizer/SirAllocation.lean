import SirCoalesce
import SirPartial
import SirSSA
import SirVisibility

namespace Optimizer.Sir.Execution.Fresh
open SSA

/-- Reserve all intermediate widths before the expansion is interpreted.
    As in the Rust map, old entries retain both their name and their width. -/
def reserve (limit : Nat) : List Nat → Nat → (Nat → Nat) → List Nat →
    Option ((Nat → Nat) × List Nat)
  | _, _, w, [] => some (w, [])
  | used, last, w, n :: ns => do
    let d ← allocate limit used last
    let (v, rest) ← reserve limit (d::used) d (fun r => if r = d then n else w r) ns
    return (v, d::rest)

inductive Slots (w : Nat → Nat) : SSA.Set → List Nat → List Nat → Prop where
  | nil (a) : Slots w a [] []
  | cons {a : SSA.Set} {n ns d ds} (fresh : ¬a d) (size : w d = n)
      (rest : Slots w (fun r => a r ∨ r = d) ns ds) : Slots w a (n::ns) (d::ds)

variable {w : Nat → Nat} {a b : SSA.Set} {ns ds : List Nat}

theorem Slots.restrict (h : Slots w a ns ds) (sub : ∀ r, b r → a r) :
    Slots w b ns ds := by
  induction h generalizing b with
  | nil => exact .nil _
  | cons fresh size _ ih =>
    exact .cons (mt (sub _) fresh) size (ih (fun r hr => hr.imp_left (sub r)))

theorem total (limit last : Nat) (used ns : List Nat) (w : Nat → Nat)
    (small : last < limit) (room : used.length + ns.length ≤ limit) :
    ∃ v ds, reserve limit used last w ns = some (v, ds) ∧
      (∀ r ∈ used, v r = w r) ∧ Slots v (fun r => r ∈ used) ns ds := by
  induction ns generalizing w used last with
  | nil => exact ⟨w, [], rfl, fun _ _ => rfl, .nil _⟩
  | cons n ns ih =>
    rw [List.length_cons] at room
    obtain ⟨r, id, _, bound, free⟩ := correct small (used := used) (by omega)
    obtain ⟨v, ds, eq, same, tail⟩ := ih r (r::used) (fun i => if i = r then n else w i)
      bound (by rw [List.length_cons]; omega)
    refine ⟨v, r::ds, by simp [reserve, id, eq], ?_, .cons free ?_ ?_⟩
    · intro i old
      have ne : i ≠ r := fun e => free (e ▸ old)
      simpa [ne] using same i (List.mem_cons_of_mem _ old)
    · simpa using same r List.mem_cons_self
    · exact tail.restrict (fun _ m => List.mem_cons.mpr m.symm)

theorem Slots.disjoint (h : Slots w a ns ds) :
    ds.Nodup ∧ ∀ r ∈ ds, ¬a r := by
  induction h with
  | nil => simp
  | @cons a _ _ d ds fresh _ _ ih =>
    obtain ⟨unique, free⟩ := ih
    refine ⟨List.nodup_cons.mpr ⟨fun m => free _ m (.inr rfl), unique⟩, ?_⟩
    intro r m
    rcases List.mem_cons.mp m with rfl | old
    · exact fresh
    · exact fun live => free _ old (.inl live)

#print axioms Slots.restrict
#print axioms total
#print axioms Slots.disjoint
end Optimizer.Sir.Execution.Fresh

namespace Optimizer.Sir.Execution.Coalesce
open Fresh
variable {w v : Nat → Nat} {a : SSA.Set} {xs : List (Lane w)} {ds : List Nat}

def widths (xs : List (Lane w)) :=
  xs.filterMap fun x => if w x.src = x.bits then none else some x.bits

def fields (xs : List (Lane w)) := xs.map (fun x => (x.src,x.bits))

theorem retype (xs : List (Lane w)) (same : ∀ x ∈ xs, v x.src = w x.src) :
    ∃ ys : List (Lane v), fields ys = fields xs ∧ widths ys = widths xs ∧ total ys = total xs := by
  induction xs with
  | nil => exact ⟨[],rfl,rfl,rfl⟩
  | cons x xs ih =>
    have head := same x List.mem_cons_self
    obtain ⟨ys, old, size, sum⟩ := ih (fun y m => same y (List.mem_cons_of_mem _ m))
    let y : Lane v := ⟨x.src, x.bits, by rw [head]; exact x.fits, x.active⟩
    refine ⟨y::ys, ?_, ?_, ?_⟩
    · exact congrArg ((x.src,x.bits) :: ·) old
    · unfold widths at size ⊢
      simp only [List.filterMap_cons, y, head, size]
    · simp only [total, List.map_cons, List.sum_cons, y] at sum ⊢
      rw [sum]

def slices : List (Lane w) → List Nat → Option (Code w × List Nat)
  | [], [] => some ([], [])
  | [], _::_ => none
  | x::xs, ids =>
    if w x.src = x.bits then do
      let (code, args) ← slices xs ids
      return (code, x.src::args)
    else match ids with
      | [] => none
      | d::ds => do
        let (code, args) ← slices xs ds
        return (slice d x.src :: code, d::args)

theorem assembled (h : Slots w a (widths xs) ds) (old : ∀ x ∈ xs, a x.src) :
    ∃ code args, slices xs ds = some (code,args) ∧ Slices a xs code args := by
  induction xs generalizing a ds with
  | nil => cases h; exact ⟨[],[],rfl,.nil _⟩
  | cons x xs ih =>
    have src := old x List.mem_cons_self
    by_cases same : w x.src = x.bits
    · rw [show widths (x::xs) = widths xs by simp [widths,same]] at h
      obtain ⟨_,_,hit,rest⟩ := ih h (fun _ m => old _ (List.mem_cons_of_mem _ m))
      exact ⟨_,_,by simp [slices,same,hit],.full src same rest⟩
    · rw [show widths (x::xs) = x.bits :: widths xs by simp [widths,same]] at h
      cases h with
      | cons fresh size tail =>
        obtain ⟨_,_,hit,rest⟩ := ih tail (fun _ m => .inl (old _ (List.mem_cons_of_mem _ m)))
        exact ⟨_,_,by simp [slices,same,hit],.part src fresh size rest⟩

/-- pass_coalesce_stores allocates the Concat destination before its
    input slices. The block optimizer emits the slices first. -/
def needed (first : Bool) (xs : List (Lane w)) :=
  if first then total xs :: widths xs.reverse else widths xs.reverse ++ [total xs]

theorem split_last {n : Nat} {ns : List Nat} (h : Slots w a (ns ++ [n]) ds) :
    ∃ ids tmp, ds = ids ++ [tmp] ∧ Slots w a ns ids ∧ ¬a tmp ∧ w tmp = n := by
  induction ns generalizing a ds with
  | nil =>
    cases h with
    | cons fresh size tail =>
      cases tail
      exact ⟨[], _, rfl, .nil _, fresh, size⟩
  | cons n ns ih =>
    cases h with
    | @cons a _ _ d _ fresh size tail =>
      obtain ⟨ids, tmp, rfl, earlier, new, width⟩ := ih tail
      exact ⟨d::ids, tmp, rfl, .cons fresh size earlier, fun m => new (.inl m), width⟩

theorem unpack_ids {first : Bool} (h : Slots v a (needed first xs) ds) :
    ∃ ids tmp, ds = (if first then tmp::ids else ids ++ [tmp]) ∧
      Slots v a (widths xs.reverse) ids ∧ ¬a tmp ∧ v tmp = total xs := by
  cases first with
  | false => exact split_last h
  | true =>
    simp only [needed, ↓reduceIte] at h
    cases h with
    | cons fresh size tail => exact ⟨_, _, rfl, tail.restrict (fun _ m => .inl m), fresh, size⟩

#print axioms retype
#print axioms assembled
#print axioms split_last
#print axioms unpack_ids
end Optimizer.Sir.Execution.Coalesce

namespace Optimizer.Sir.Execution.Partial
open Fresh
variable {w v : Nat → Nat} {a : SSA.Set} {xs : List Piece} {ds : List Nat}

def widths (w : Nat → Nat) (xs : List Piece) :=
  xs.filterMap fun p => if Projected.wholePiece p (w p.src) then none else some p.bits

def slices (w : Nat → Nat) : List Piece → List Nat → Option (Code w × List Nat)
  | [], [] => some ([], [])
  | [], _::_ => none
  | p::ps, ids =>
    if Projected.wholePiece p (w p.src) then do
      let (code, args) ← slices w ps ids
      return (code, p.src::args)
    else match ids with
      | [] => none
      | d::ds => do
        let (code, args) ← slices w ps ds
        return (slice d p.src p.low :: code, d::args)

theorem widths_eq (same : ∀ p ∈ xs, v p.src = w p.src) : widths v xs = widths w xs := by
  induction xs with
  | nil => rfl
  | cons p ps ih =>
    specialize ih (fun q m => same q (List.mem_cons_of_mem _ m))
    unfold widths at ih ⊢
    simp only [List.filterMap_cons, same p List.mem_cons_self, ih]

theorem assembled (h : Slots w a (widths w xs) ds) :
    ∃ code args, slices w xs ds = some (code, args) ∧ Emit w a xs code args := by
  induction xs generalizing a ds with
  | nil => cases h; exact ⟨[], [], rfl, .nil _⟩
  | cons p ps ih =>
    by_cases full : Projected.wholePiece p (w p.src)
    · rw [show widths w (p::ps) = widths w ps by simp [widths,full]] at h
      obtain ⟨code, args, hit, out⟩ := ih h
      exact ⟨_, _, by simp [slices, full, hit], .whole full out⟩
    · rw [show widths w (p::ps) = p.bits :: widths w ps by simp [widths,full]] at h
      cases h with
      | cons fresh size rest =>
        obtain ⟨code, args, hit, out⟩ := ih rest
        exact ⟨_, _, by simp [slices, full, hit], .slice full fresh size out⟩

/-- Every source width is taken from the original map. Only temporary
    widths are added, even for multiple disjoint pieces of one source. -/
theorem allocate (xs : List Piece) (used : List Nat) (w : Nat → Nat) (limit last : Nat)
    (old : ∀ p ∈ xs, p.src ∈ used) (small : last < limit)
    (room : used.length + (widths w xs).length ≤ limit) :
    ∃ v ds code args, reserve limit used last w (widths w xs) = some (v, ds) ∧
      (∀ r ∈ used, v r = w r) ∧ slices v xs ds = some (code, args) ∧
      Emit v (fun r => r ∈ used) xs code args := by
  obtain ⟨v, ds, alloc, same, slots⟩ := Fresh.total limit last used _ w small room
  rw [← widths_eq (v := v) (w := w) (xs := xs) (fun p m => same _ (old p m))] at slots
  obtain ⟨_, _, ok, emitted⟩ := assembled slots
  exact ⟨_, _, _, _, alloc, same, ok, emitted⟩

theorem generated (xs : List Piece) (used : List Nat) (w : Nat → Nat) (limit last : Nat)
    (old : ∀ p ∈ xs, p.src ∈ used) (small : last < limit)
    (room : used.length + (widths w xs).length ≤ limit) :
    ∃ v ds code args, reserve limit used last w (widths w xs) = some (v, ds) ∧
      (∀ r ∈ used, v r = w r) ∧ slices v xs ds = some (code, args) ∧
      ∀ (four : Bool) sg (s : Frame v) k d addr,
        Partition v k (k+v d) xs → (∀ p ∈ xs, Represents four (v d) addr s p) →
        Mode four (v d) s xs →
        ∃ t, body four sg (code ++ [finishLoad d args]) s = ([], t, none) ∧
          t.world = s.world ∧ t.regs d = loaded four (load s.world addr k (v d)) ∧
          ∀ r ∈ used, d ≠ r → t.regs r = s.regs r := by
  obtain ⟨_, _, _, _, alloc, same, ok, out⟩ := allocate xs used w limit last old small room
  exact ⟨_, _, _, _, alloc, same, ok, fun _ _ _ _ _ _ => emit out old⟩

#print axioms widths_eq
#print axioms assembled
#print axioms allocate
#print axioms generated
end Optimizer.Sir.Execution.Partial

namespace Optimizer.Sir.Execution.Coalesce
open Fresh
variable {w v : Nat → Nat} {xs : List (Lane w)} {ys : List (Lane v)}

theorem reverse_sizes (xs : List (Lane w)) : total xs.reverse = total xs := by
  simp [total, List.map_reverse, List.sum_reverse]

theorem fields_available {used : List Nat} (same : fields ys = fields xs)
    (old : ∀ x ∈ xs, x.src ∈ used) : ∀ y ∈ ys, y.src ∈ used := by
  intro y m
  have hit : (y.src,y.bits) ∈ fields ys := List.mem_map.mpr ⟨_,m,rfl⟩
  rw [same] at hit
  obtain ⟨x, mem, eq⟩ := List.mem_map.mp hit
  rw [← (Prod.mk.inj eq).1]
  exact old _ mem

theorem allocate (first : Bool) (xs : List (Lane w)) (used : List Nat) (limit last : Nat)
    (old : ∀ x ∈ xs, x.src ∈ used) (small : last < limit)
    (room : used.length + (needed first xs).length ≤ limit) :
    ∃ (v : Nat → Nat) (ys : List (Lane v)) (ids : List Nat) (tmp : Nat)
      (code : Code v) (args : List Nat),
      reserve limit used last w (needed first xs) =
        some (v, if first then tmp::ids else ids ++ [tmp]) ∧
      (∀ r ∈ used, v r = w r) ∧ fields ys = fields xs ∧
      slices ys.reverse ids = some (code, args) ∧
      Slices (fun r => r ∈ used) ys.reverse code args ∧ tmp ∉ used ∧ v tmp = total ys := by
  obtain ⟨v, ds, alloc, same, slots⟩ := Fresh.total limit last used _ w small room
  obtain ⟨ids, tmp, rfl, inputs, free, size⟩ := unpack_ids slots
  obtain ⟨zs, eq, sizes, sum⟩ := retype (v := v) xs.reverse
    (fun x m => same _ (old x (List.mem_reverse.mp m)))
  have fields' : fields zs.reverse = fields xs := by
    simpa [fields, List.map_reverse] using congrArg List.reverse eq
  have original := fields_available fields' old
  rw [← sizes] at inputs
  obtain ⟨code, args, hit, out⟩ := assembled inputs
    (fun x m => original x (List.mem_reverse.mpr m))
  refine ⟨v, zs.reverse, ids, tmp, code, args, alloc, same, fields', ?_⟩
  rw [List.reverse_reverse, reverse_sizes, sum, reverse_sizes]
  exact ⟨hit, out, free, size⟩

theorem generated (first : Bool) (xs : List (Lane w)) (used : List Nat) (limit last : Nat)
    (old : ∀ x ∈ xs, x.src ∈ used) (small : last < limit)
    (room : used.length + (needed first xs).length ≤ limit) :
    ∃ (v : Nat → Nat) (ys : List (Lane v)) (ids : List Nat) (tmp : Nat)
      (code : Code v) (args : List Nat) (size : v tmp = total ys),
      reserve limit used last w (needed first xs) =
        some (v, if first then tmp::ids else ids ++ [tmp]) ∧
      (∀ r ∈ used, v r = w r) ∧ fields ys = fields xs ∧
      slices ys.reverse ids = some (code, args) ∧
      ∀ (four : Bool) sg (s : Frame v) a k, ∃ t,
        body four sg (code ++ [packReg tmp args, .store a k (total ys) tmp (by omega)]) s =
          ([], t, none) ∧ (∀ r ∈ used, t.regs r = s.regs r) ∧
        body four sg (stores a k ys) s = ([], {s with world := t.world}, none) := by
  obtain ⟨v,ys,ids,tmp,code,args,alloc,same,eq,hit,out,free,size⟩ :=
    allocate first xs used limit last old small room
  exact ⟨v,ys,ids,tmp,code,args,size,alloc,same,eq,hit,
    fun _ _ s a k => emit out (fields_available eq old) free size s a k⟩

#print axioms fields_available
#print axioms allocate
#print axioms generated
end Optimizer.Sir.Execution.Coalesce
