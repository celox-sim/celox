import SirBlockCache

/- Store addresses increase from the least significant end. Each input of
   the original Concat must contribute its entire declared width. -/
namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Projected
variable {w : Nat → Nat}

def Full (xs : List (Lane w)) := ∀ x ∈ xs, w x.src = x.bits

def lanes (w : Nat → Nat) : List Nat → Option (List (Lane w))
  | [] => some []
  | r :: rs =>
    if h : splitSource (w r) then do
      let xs ← lanes w rs
      return ⟨r,w r,Nat.le_refl _,by
        simp [split_source] at h
        simp [coalescible_eq,h.1]⟩ :: xs
    else none

theorem decode {rs : List Nat} {xs : List (Lane w)} (ok : lanes w rs = some xs) :
    xs.map Lane.src = rs ∧ Full xs ∧ ∀ x ∈ xs, x.bits ≤ 64 := by
  induction rs generalizing xs with
  | nil => cases ok; exact ⟨rfl,by simp [Full],by simp⟩
  | cons r rs ih =>
    rw [lanes] at ok
    split at ok
    · rename_i good
      obtain ⟨ys,hit,eq⟩ := Option.bind_eq_some_iff.mp ok
      cases eq
      obtain ⟨e,f,b⟩ := ih hit
      simp [split_source] at good
      simp [Full,e,good.2]
      exact ⟨f,b⟩
    · contradiction

theorem unsliced (xs : List (Lane w)) (s : Frame w) (full : Full xs) :
    inputs xs s = operands s (xs.map Lane.src) := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    rw [inputs_cons, ← full x List.mem_cons_self, low_same ⟨w x.src, s.regs x.src⟩,
      ih (fun y m => full y (List.mem_cons_of_mem _ m))]
    rfl

theorem combined {rs : List Nat} {xs : List (Lane w)} {d : Nat} {s : Frame w}
    (args : xs.map Lane.src = rs.reverse) (full : Full xs) (size : total xs = w d)
    (value : s.regs d = Sccp.packWord (w d) (operands s rs)) :
    unpack (s.regs d) = unpack (merged xs s).word := by
  have eq : merged xs s = concat (operands s rs) := by
    unfold merged
    rw [show concatOrder xs = xs.reverse by rfl,
      unsliced _ _ (fun x m => full x (List.mem_reverse.mp m)),
      List.map_reverse,args,List.reverse_reverse]
  rw [value,Sccp.packWord,← eq]
  have same : low (w d) (merged xs s) = merged xs s := by
    rw [← size,← width xs s,low_same]
  exact congrArg (fun v : Value => unpack v.word) same

#print axioms decode
#print axioms unsliced
#print axioms combined
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Projected Typed
variable {w : Nat → Nat}

def group (cap : Nat) : List (Lane w) → List (Lane w) → List (List (Lane w))
  | current, [] => [current]
  | current, x::xs =>
    if splitNewChunk (total current) x.bits cap then current :: group cap [x] xs
    else group cap (current ++ [x]) xs

def chunks (cap : Nat) : List (Lane w) → List (List (Lane w))
  | [] => []
  | x::xs => group cap [x] xs

theorem together (cap : Nat) (xs : List (Lane w)) :
    (chunks cap xs).flatten = xs := by
  have acc (rest current : List (Lane w)) :
      (group cap current rest).flatten = current ++ rest := by
    induction rest generalizing current with
    | nil => rfl
    | cons x xs ih =>
      rw [group]
      split <;> simp [ih]
  cases xs with
  | nil => rfl
  | cons x xs => exact acc xs [x]

theorem bounded (cap : Nat) (xs : List (Lane w)) (small : ∀ x ∈ xs, x.bits ≤ 64) :
    ∀ ys ∈ chunks cap xs, ys ≠ [] ∧ total ys ≤ max cap 64 := by
  have acc (rest current : List (Lane w)) (present : current ≠ [])
      (fits : total current ≤ max cap 64) (bounds : ∀ x ∈ rest, x.bits ≤ 64) :
      ∀ ys ∈ group cap current rest, ys ≠ [] ∧ total ys ≤ max cap 64 := by
    induction rest generalizing current with
    | nil => simpa [group] using And.intro present fits
    | cons x xs ih =>
      have ok := bounds x List.mem_cons_self
      have next := fun z h => bounds z (List.mem_cons_of_mem x h)
      rw [group,split_new]
      split
      · simp only [List.forall_mem_cons]
        exact ⟨⟨present,fits⟩,ih _ (by simp) (by simp [total]; omega) next⟩
      · next h =>
        apply ih _ (by simp) _ next
        have sum : total (current ++ [x]) = total current + x.bits := by simp [total]
        simp at h
        omega
  cases xs with
  | nil => simp [chunks]
  | cons x xs =>
    exact acc xs [x] (by simp) (by simpa [total] using
      (Nat.le_trans (small x List.mem_cons_self) (Nat.le_max_right cap 64)))
      (fun _ m => small _ (List.mem_cons_of_mem _ m))

inductive Slot (w : Nat → Nat) where
  | original (line : Line w)
  | chunk (a k : Nat) (xs : List (Lane w))

def Slot.scalar (m : Sccp.Mode) : Slot w → Code w
  | .original line => [line.inst m]
  | .chunk a k xs => stores a k xs

def scalar (m : Sccp.Mode) (xs : List (Slot w)) : Code w := xs.flatMap (Slot.scalar m)

def pieces (a : Nat) : Nat → List (List (Lane w)) → List (Slot w)
  | _, [] => []
  | k, xs::rest => .chunk a k xs :: pieces a (splitNext k (total xs)) rest

theorem stores_append (a k : Nat) (xs ys : List (Lane w)) :
    stores a k (xs ++ ys) = stores a k xs ++ stores a (k + total xs) ys := by
  induction xs generalizing k with
  | nil => simp [stores,total]
  | cons x xs ih =>
    simp only [List.cons_append,stores,ih]
    rw [Nat.add_assoc]
    rfl

theorem offsets (m : Sccp.Mode) (a k : Nat) (gs : List (List (Lane w))) :
    scalar m (pieces a k gs) = stores a k gs.flatten := by
  induction gs generalizing k with
  | nil => rfl
  | cons x xs ih =>
    simp only [pieces,split_next,List.flatten_cons,stores_append]
    exact congrArg (stores a k x ++ ·) (ih _)

#print axioms together
#print axioms bounded
#print axioms stores_append
#print axioms offsets
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Typed Dce

abbrev History := Nat → Option (List Nat)
variable {w : Nat → Nat} {s : Frame w} {h : History}

def Valid (h : History) (s : Frame w) : Prop :=
  ∀ d rs, h d = some rs → val s d = low (w d) (concat (operands s rs))

def retain (h : History) (i : Instruction w) (d : Nat) := do
  let rs ← h d
  if (info i).readsAll || (d::rs).any (fun r => (info i).dst == some r)
    then none else some rs

theorem retained (ok : Valid h s) (m : Sccp.Mode) (i : Instruction w) :
    Valid (retain h i) (execute m.four m.signed i s).2.1 := by
  intro d rs found
  obtain ⟨xs,hit,rest⟩ := Option.bind_eq_some_iff.mp found
  split at rest
  · contradiction
  · next safe =>
    cases rest
    simp [List.any_eq_true] at safe
    obtain ⟨plain,reg,args⟩ := safe
    rw [keeps _ _ _ _ plain reg,ok d rs hit]
    congr 2
    exact List.map_congr_left fun r hr => (keeps m.four m.signed s i plain (args r hr)).symm

def record : Line w → Nat → Option (List Nat)
  | .expr r (.concat args) _, d => if r = d ∧ d ∉ args then some args else none
  | _, _ => none

theorem recorded (s : Frame w) (m : Sccp.Mode) (l : Line w) :
    Valid (record l) (execute m.four m.signed (l.inst m) s).2.1 := by
  intro d rs found
  cases l with
  | other => contradiction
  | expr r e fits =>
    cases e <;> try contradiction
    rename_i xs
    rw [record] at found
    split at found
    · next ok =>
      cases found
      obtain ⟨rfl,absent⟩ := ok
      rw [Line.inst,Line.row,Expr.execute_eq]
      let t := write id s r (Sccp.packWord (w r) (operands s rs))
      have args : operands t rs = operands s rs := by
        apply List.map_congr_left
        intro x hx
        have ne : r ≠ x := fun e => absent (e.symm ▸ hx)
        simp [t,write,ne]
      change val t r = low (w r) (concat (operands t rs))
      rw [args]
      simp [val,t,write,Sccp.packWord,low]
    · contradiction

def update (m : Sccp.Mode) (h : History) (l : Line w) (r : Nat) :=
  (record l r).or (retain h (l.inst m) r)

theorem updated (ok : Valid h s) (m : Sccp.Mode) (l : Line w) :
    Valid (update m h l) (execute m.four m.signed (l.inst m) s).2.1 := by
  intro d xs hit
  unfold update at hit
  cases seen : record l d with
  | none =>
    rw [seen] at hit
    exact retained ok m _ d xs hit
  | some rs =>
    rw [seen] at hit
    cases hit
    exact recorded s m l d _ seen

#print axioms retained
#print axioms recorded
#print axioms updated
end Optimizer.Sir.Execution.SplitStore

namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Projected Typed
variable {w : Nat → Nat} {s : Frame w} {h : History}

structure Config where
  limit : Nat
  cap : Nat

def candidate (c : Config) (h : History) (w : Nat → Nat) (a k n d : Nat) :
    Option (List (Slot w)) := do
  let rs ← h d
  if splitTarget n rs.length true true && decide (k + n ≤ c.limit) && decide (w d = n) then
    let xs ← lanes w (splitToLow rs)
    if splitSize (total xs) n then some (pieces a k (chunks c.cap xs)) else none
  else none

theorem candidate_ok (m : Sccp.Mode) (c : Config) (ok : Valid h s)
    {a k n d : Nat} {ys : List (Slot w)} (fit : n ≤ w d)
    (hit : candidate c h w a k n d = some ys) :
    body m.four m.signed (scalar m ys) s =
      execute m.four m.signed (.store a k n d fit) s := by
  obtain ⟨rs,seen,rest⟩ := Option.bind_eq_some_iff.mp hit
  split at rest
  · next test =>
    obtain ⟨xs,built,done⟩ := Option.bind_eq_some_iff.mp rest
    split at done
    · next right =>
      cases done
      have size := of_decide_eq_true (Bool.and_eq_true_iff.mp test).2
      rw [split_size] at right
      have amount := of_decide_eq_true right
      rw [split_lo] at built
      obtain ⟨args,full,_⟩ := decode built
      have value : s.regs d = Sccp.packWord (w d) (operands s rs) :=
        eq_of_heq (Value.mk.inj (ok d rs seen)).2
      rw [offsets,together,store_run,execute,combined args full (amount.trans size.symm) value,amount]
    · contradiction
  · contradiction

def replace (c : Config) (h : History) : Line w → List (Slot w)
  | .other (.store a k n d fit) =>
    (candidate c h w a k n d).getD [.original (.other (.store a k n d fit))]
  | l => [.original l]

theorem singleton (m : Sccp.Mode) (i : Instruction w) (s : Frame w) :
    body m.four m.signed [i] s = execute m.four m.signed i s := by
  simp only [body]
  cases execute m.four m.signed i s with
  | mk es p => rcases p with ⟨t,_|n⟩ <;> simp

theorem replace_ok (m : Sccp.Mode) (c : Config) (ok : Valid h s) (l : Line w) :
    body m.four m.signed (scalar m (replace c h l)) s =
      execute m.four m.signed (l.inst m) s := by
  cases l with
  | expr => exact singleton m _ s
  | other i =>
    cases i <;> try exact singleton m _ s
    rename_i a k n d fit
    rw [replace,Line.other_inst]
    cases found : candidate c h w a k n d with
    | none => simpa [scalar,Slot.scalar] using singleton m (.store a k n d fit) s
    | some ys => exact candidate_ok m c ok fit found

def expand (m : Sccp.Mode) (c : Config) : History → List (Line w) → List (Slot w)
  | _, [] => []
  | h, l::ls => replace c h l ++ expand m c (update m h l) ls

theorem expand_ok (m : Sccp.Mode) (c : Config) (ok : Valid h s) (ls : List (Line w)) :
    body m.four m.signed (scalar m (expand m c h ls)) s =
      body m.four m.signed (ls.map (Line.inst m)) s := by
  induction ls generalizing h s with
  | nil => rfl
  | cons l ls ih =>
    have add (xs ys : List (Slot w)) : scalar m (xs ++ ys) = scalar m xs ++ scalar m ys :=
      List.flatMap_append
    rw [expand,add,body_append]
    simp only [replace_ok m c ok l,List.map_cons,body,ih (updated ok m l)]

#print axioms candidate_ok
#print axioms replace_ok
#print axioms expand_ok
end Optimizer.Sir.Execution.SplitStore

/- Scalar stores stand for the bits of a future chunk until temporary
   registers have been assigned. A chunk can only move as a unit. -/
namespace Optimizer.Sir.Execution.SplitStore
open Coalesce Typed Dce Schedule Projected
variable {w : Nat → Nat} {m : Sccp.Mode} {xs ys zs : Code w}

def Same (m : Sccp.Mode) (xs ys : Code w) :=
  ∀ s, body m.four m.signed xs s = body m.four m.signed ys s

theorem Same.pre (h : Same m xs ys) (as : Code w) : Same m (as ++ xs) (as ++ ys) := by
  intro s
  unfold Same at h
  simp only [body_append,h]

theorem Same.post (h : Same m xs ys) (bs : Code w) : Same m (xs ++ bs) (ys ++ bs) := by
  intro s
  unfold Same at h
  simp only [body_append,h]

theorem Same.then (f : Same m xs ys) (g : Same m ys zs) : Same m xs zs :=
  fun s => (f s).trans (g s)

theorem move_many {f : Instruction w → Bool}
    (test : ∀ i, f i → Same m ([i] ++ ys) (ys ++ [i])) (ok : xs.all f) :
    Same m (xs ++ ys) (ys ++ xs) := by
  induction xs with
  | nil => simp [Same]
  | cons i xs ih =>
    obtain ⟨hit,rest⟩ := Bool.and_eq_true_iff.mp (List.all_cons ▸ ok)
    have swap := ((ih rest).pre [i]).then (by
      simpa only [List.append_assoc] using (test i hit).post xs)
    simpa using swap

theorem move_store {i : Instruction w} (ok : ys.all (independent i)) :
    Same m ([i] ++ ys) (ys ++ [i]) := by
  induction ys with
  | nil => exact fun _ => rfl
  | cons y ys ih =>
    obtain ⟨hit,rest⟩ := Bool.and_eq_true_iff.mp (List.all_cons ▸ ok)
    have first : Same m [i,y] [y,i] := commute hit
    exact (first.post ys).then ((ih rest).pre [y])

theorem expr_world (m : Sccp.Mode) (d : Nat) (e : Expr) (s : Frame w) (mem : Memory) :
    e.eval m d {s with world := mem} = e.eval m d s := by
  cases e <;> rfl

theorem over_expr (m : Sccp.Mode) (d : Nat) (e : Expr) (fit : e.Fits w d)
    (a k : Nat) (xs : List (Lane w)) (clear : ∀ x ∈ xs, d ≠ x.src) :
    Same m ([(Line.expr d e fit).inst m] ++ stores a k xs)
      (stores a k xs ++ [(Line.expr d e fit).inst m]) := by
  intro s
  have data : merged xs (write id s d (e.eval m d s)) = merged xs s := by
    unfold merged inputs operands
    congr 2
    apply List.map_congr_left
    intro r mem
    obtain ⟨x,h,rfl⟩ := List.mem_map.mp mem
    simp [write,clear _ (List.mem_reverse.mp h)]
  simp only [body_append,singleton,Line.inst,Line.row,Expr.execute_eq,store_run]
  rw [data,expr_world]
  rfl

#print axioms Same.pre
#print axioms Same.post
#print axioms Same.then
#print axioms move_many
#print axioms move_store
#print axioms expr_world
#print axioms over_expr
end Optimizer.Sir.Execution.SplitStore
