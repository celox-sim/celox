import SirUnified

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

abbrev Words (n : Nat) := Fin n → BitVec 64
abbrev Mark (n : Nat) := Option (Fin n × Fin 64)

def test (xs : Words n) (i : Fin n) (k : Fin 64) := (xs i).getLsbD k

/-- The extra mark indicates presence in the map. A first incoming
    edge must enqueue the successor even if all its words are zero. -/
def has : Option (Words n) → Mark n → Bool
  | none, _ => false
  | some _, none => true
  | some xs, some (i,k) => test xs i k

def Covers (x y : Option (Words n)) := ∀ m, has x m → has y m

theorem Covers.refl (x : Option (Words n)) : Covers x x := fun _ => id

theorem Covers.trans {x y z : Option (Words n)} (p : Covers x y) (q : Covers y z) :
    Covers x z := fun m h => q m (p m h)

theorem ext {x y : Option (Words n)} (eq : ∀ m, has x m = has y m) : x = y := by
  cases x <;> cases y
  · rfl
  · exact False.elim (Bool.noConfusion (eq none))
  · exact False.elim (Bool.noConfusion (eq none))
  · apply congrArg some
    funext i
    exact BitVec.eq_of_getLsbD_eq fun k h => eq (some (i,⟨k,h⟩))

def zeros : Words n := fun _ => Projected.Hazard.initial

def merge (x : Option (Words n)) (y : Words n) : Words n :=
  fun i => Projected.Hazard.union (x.getD zeros i) (y i)

theorem union (x : Option (Words n)) (y : Words n) (m : Mark n) :
    has (some (merge x y)) m = (has x m || has (some y) m) := by
  cases m with
  | none => simp [has]
  | some ik =>
    obtain ⟨i,k⟩ := ik
    cases x <;> simp [has,test,merge,zeros,Projected.Hazard.hazard_union,Projected.Hazard.hazard_initial]

theorem left (x : Option (Words n)) (y : Words n) : Covers x (some (merge x y)) := by
  intro m h
  simp [union,h]

theorem right (x : Option (Words n)) (y : Words n) : Covers (some y) (some (merge x y)) := by
  intro m h
  simp [union,h]
#print axioms Covers.refl
#print axioms Covers.trans
#print axioms ext
#print axioms union
#print axioms left
#print axioms right
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

def diff (before after : Words n) (seen : Bool) (i : Fin n) :=
  Projected.Hazard.accumulate seen (Projected.Hazard.changed (after i) (before i))

def enqueue (old : Option (Words n)) (output : Words n) :=
  (List.finRange n).foldl (diff (old.getD zeros) (merge old output))
    (Projected.Hazard.missing old.isSome)

theorem differences (a b : Words n) (indices : List (Fin n)) (changed : Bool) :
    indices.foldl (diff a b) changed = false ↔
      changed = false ∧ ∀ i ∈ indices, b i = a i := by
  induction indices generalizing changed with
  | nil => simp
  | cons i is ih =>
    rw [List.foldl_cons,ih]
    simp [diff,Projected.Hazard.hazard_accumulate,Projected.Hazard.hazard_changed,and_assoc]

theorem stable (x : Option (Words n)) (y : Words n) :
    enqueue x y = false ↔ some (merge x y) = x := by
  rw [enqueue,differences,Projected.Hazard.hazard_missing]
  cases x with
  | none => simp
  | some xs => simp [funext_iff]

theorem fresh (y : Words n) : enqueue none y = true := by
  simp [← Bool.not_eq_false,stable]

theorem increase (x : Option (Words n)) (y : Words n) (push : enqueue x y) :
    ∃ m, has x m = false ∧ has (some (merge x y)) m := by
  apply Classical.byContradiction
  intro no
  have eq : some (merge x y) = x := by
    apply ext
    intro m
    cases e : has x m
    · exact Bool.eq_false_iff.mpr (fun h => no ⟨m,e,h⟩)
    · exact left x y m e
  have h := (stable x y).mpr eq
  rw [push] at h
  contradiction
#print axioms differences
#print axioms stable
#print axioms fresh
#print axioms increase
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

structure Graph (α β : Type) (n : Nat) where
  nodes : List α
  all : ∀ a, a ∈ nodes
  entry : α
  successors : α → List α
  transfer : α → Words n → Words n × List β

structure State (α β : Type) (n : Nat) where
  table : α → Option (Words n)
  queue : List α
  reported : List β

variable (g : Graph α β n)

def columns (n : Nat) : List (Mark n) :=
  none :: (List.finRange n).flatMap fun i => (List.finRange 64).map (fun k => some (i,k))

theorem complete (m : Mark n) : m ∈ columns n := by
  cases m with
  | none => simp [columns]
  | some ik =>
    obtain ⟨i,k⟩ := ik
    simp [columns]

def cells : List (α × Mark n) := g.nodes.flatMap fun a => (columns n).map (a,·)

theorem listed (a : α) (m : Mark n) : (a,m) ∈ cells g :=
  List.mem_flatMap.mpr ⟨a,g.all a,List.mem_map_of_mem (complete m)⟩

def unseen (s : State α β n) (p : α × Mark n) := !has (s.table p.1) p.2

def mass (s : State α β n) := ((cells g).filter (unseen s)).length

theorem weak {f h : α → Bool} (inc : ∀ x, f x → h x) (xs : List α) :
    (xs.filter f).length ≤ (xs.filter h).length := by
  induction xs with
  | nil => simp
  | cons x xs ih =>
    have := inc x
    cases a : f x <;> cases b : h x <;> simp [a,b] at this ⊢ <;> omega

theorem strict {f h : α → Bool} (inc : ∀ x, f x → h x) {xs : List α} {x : α}
    (m : x ∈ xs) (no : f x = false) (yes : h x) :
    (xs.filter f).length < (xs.filter h).length := by
  induction xs with
  | nil => contradiction
  | cons a xs ih =>
    rcases List.mem_cons.mp m with e | mem
    · subst a
      have := weak inc xs
      simp only [List.filter_cons,no,yes,Bool.false_eq_true,↓reduceIte,List.length_cons]
      omega
    · have := inc a
      have lt := ih mem
      cases hf : f a <;> cases hh : h a <;> simp [hf,hh] at this ⊢ <;> omega
#print axioms complete
#print axioms listed
#print axioms weak
#print axioms strict
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable [DecidableEq α] (g : Graph α β n) (y : Words n) (s : State α β n) (a : α)

def update : State α β n := {s with
  table := fun x => if x = a then some (merge (s.table a) y) else s.table x
  queue := s.queue ++ [a] }

def send := if enqueue (s.table a) y then update y s a else s

theorem sent : (send y s a).table a = some (merge (s.table a) y) := by
  unfold send
  split
  · simp [update]
  · exact ((stable _ _).mp (Bool.eq_false_iff.mpr (by assumption))).symm

theorem grows (x : α) : Covers (s.table x) ((send y s a).table x) := by
  by_cases eq : x = a
  · subst x
    rw [sent]
    exact left _ _
  · unfold send
    split
    · simpa only [update,if_neg eq] using Covers.refl (s.table x)
    · exact .refl _

theorem stays (x : α) (off : x ∉ (send y s a).queue) :
    x ∉ s.queue ∧ (send y s a).table x = s.table x := by
  unfold send at *
  split at off <;> rename_i yes
  · rw [if_pos yes]
    simp [update] at off
    exact ⟨off.1,by simp [update,off.2]⟩
  · rw [if_neg yes]
    exact ⟨off,rfl⟩

theorem progress : send y s a = s ∨ mass g (send y s a) < mass g s := by
  cases flag : enqueue (s.table a) y with
  | false => exact .inl (by simp [send,flag])
  | true =>
    right
    obtain ⟨m,absent,found⟩ := increase _ _ flag
    apply strict _ (listed g a m)
    · simp [unseen,sent,found]
    · simp [unseen,absent]
    · rintro ⟨x,z⟩ h
      simp [unseen] at h ⊢
      exact Bool.eq_false_iff.mpr fun old =>
        Bool.noConfusion ((grows y s a x z old).symm.trans h)

def broadcast (targets : List α) := targets.foldl (send y) s

theorem broadcast_progress (targets : List α) :
    broadcast y s targets = s ∨ mass g (broadcast y s targets) < mass g s := by
  induction targets generalizing s with
  | nil => exact .inl rfl
  | cons t ts ih =>
    change broadcast y (send y s t) ts = s ∨ mass g (broadcast y (send y s t) ts) < mass g s
    rcases progress g y s t with eq | lt
    · rw [eq]
      exact ih s
    · right
      rcases ih (send y s t) with e | l
      · rw [e]
        exact lt
      · exact Nat.lt_trans l lt
#print axioms sent
#print axioms grows
#print axioms stays
#print axioms progress
#print axioms broadcast_progress
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable [DecidableEq α] (g : Graph α β n) (s : State α β n)

def seed : State α β n :=
  ⟨fun a => if a = g.entry then some zeros else none,[g.entry],[]⟩

def input (s : State α β n) (a : α) := (s.table a).getD zeros

def popped (a : α) (rest : List α) : State α β n :=
  { s with queue := rest, reported := (g.transfer a (input s a)).2 ++ s.reported }

def step (a : α) (rest : List α) :=
  broadcast (g.transfer a (input s a)).1 (popped g s a rest) (g.successors a)

/-- A pop either discovers a new table cell, or consumes one queue
    item. The argument allows repeated edges and duplicate queue items.
    In particular it does not bound the number of visits by node count. -/
def drain (s : State α β n) : State α β n :=
  match _q : s.queue with
  | [] => s
  | a :: rest => drain (step g s a rest)
termination_by (mass g s,s.queue.length)
decreasing_by
  rcases broadcast_progress g (g.transfer a (input s a)).1
    (popped g s a rest) (g.successors a) with eq | lt
  · unfold step
    rw [eq]
    apply Prod.Lex.right
    exact (show rest.length < s.queue.length by simp [_q])
  · exact Prod.Lex.left _ _ lt

def solve := drain g (seed g)

theorem done : (drain g s).queue = [] := by
  induction s using drain.induct g with
  | case1 s eq =>
    rw [drain]
    split <;> simp_all
  | case2 s a rest eq ih =>
    rw [drain]
    split <;> simp_all

theorem drained : (solve g).queue = [] := done g _
#print axioms done
#print axioms drained
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable [DecidableEq α] (y : Words n) (s : State α β n) (ts : List α)

theorem delivered (x : α) :
    Covers (s.table x) ((broadcast y s ts).table x) := by
  induction ts generalizing s with
  | nil => exact .refl _
  | cons a ts ih => exact (grows y s a x).trans (ih _)

theorem propagated {a : α} (edge : a ∈ ts) :
    Covers (some y) ((broadcast y s ts).table a) := by
  induction ts generalizing s with
  | nil => contradiction
  | cons t ts ih =>
    rcases List.mem_cons.mp edge with e | m
    · subst t
      have h := delivered y (send y s a) ts a
      rw [sent] at h
      exact (right _ _).trans h
    · exact ih _ m

theorem unchanged (x : α) (off : x ∉ (broadcast y s ts).queue) :
    x ∉ s.queue ∧ (broadcast y s ts).table x = s.table x := by
  induction ts generalizing s with
  | nil => exact ⟨off,rfl⟩
  | cons t ts ih =>
    obtain ⟨prev,eq⟩ := ih (send y s t) off
    have h := stays y s t x prev
    exact ⟨h.1,eq.trans h.2⟩

theorem reports : (broadcast y s ts).reported = s.reported := by
  induction ts generalizing s with
  | nil => rfl
  | cons t ts ih =>
    change (broadcast y (send y s t) ts).reported = s.reported
    rw [ih]
    unfold send
    split <;> rfl

variable (g : Graph α β n)

/-- Every input either awaits processing, or has already contributed
    all its diagnostics and propagated to *all* outgoing edges. -/
def Ready (g : Graph α β n) (s : State α β n) :=
  Covers (some zeros) (s.table g.entry) ∧
    ∀ a xs, s.table a = some xs → a ∉ s.queue →
      (g.transfer a xs).2 ⊆ s.reported ∧
      ∀ z ∈ g.successors a, Covers (some (g.transfer a xs).1) (s.table z)

theorem start : Ready g (seed g) := by
  refine ⟨by simpa [seed] using Covers.refl (some (zeros (n := n))),?_⟩
  intro a xs known off
  simp [seed] at off
  simp [seed,off] at known
#print axioms delivered
#print axioms propagated
#print axioms unchanged
#print axioms reports
#print axioms start
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable [DecidableEq α] (g : Graph α β n) (s : State α β n)

theorem maintain (ok : Ready g s) (a : α) (rest : List α) (eq : s.queue = a :: rest) :
    Ready g (step g s a rest) := by
  let t := popped g s a rest
  let y := (g.transfer a (input s a)).1
  let ts := g.successors a
  have grow (x : α) : Covers (s.table x) ((step g s a rest).table x) :=
    delivered y t ts x
  refine ⟨ok.1.trans (grow _),?_⟩
  intro x xs found away
  obtain ⟨absent,still⟩ := unchanged y t ts x away
  have old : s.table x = some xs := still.symm.trans found
  have report : (step g s a rest).reported =
      (g.transfer a (input s a)).2 ++ s.reported := reports y t ts
  by_cases same : x = a
  · subst x
    have now : input s a = xs := by simp [input,old]
    rw [report,← now]
    exact ⟨List.subset_append_left _ _, fun _ edge => propagated y t ts edge⟩
  · have prior : x ∉ s.queue := by
      rw [eq]
      exact fun m => (List.mem_cons.mp m).elim same absent
    obtain ⟨logged,passed⟩ := ok.2 x xs old prior
    rw [report]
    exact ⟨fun _ h => List.mem_append_right _ (logged h),
      fun z edge => (passed z edge).trans (grow z)⟩

theorem converges (ok : Ready g s) : Ready g (drain g s) := by
  induction s using drain.induct g with
  | case1 s eq =>
    rw [drain]
    split <;> simp_all
  | case2 s a rest eq ih =>
    have ready := ih (maintain g s ok a rest eq)
    rw [drain]
    split <;> simp_all

theorem fixed (a : α) (xs : Words n) (found : (solve g).table a = some xs) :
    (g.transfer a xs).2 ⊆ (solve g).reported ∧
    ∀ z ∈ g.successors a, Covers (some (g.transfer a xs).1) ((solve g).table z) :=
  (converges g _ (start g)).2 a xs found (by change a ∉ (solve g).queue; simp [drained])

theorem entry : Covers (some zeros) ((solve g).table g.entry) :=
  (converges g _ (start g)).1
#print axioms maintain
#print axioms converges
#print axioms fixed
#print axioms entry
end Optimizer.Sir.Execution.Hazards

namespace Optimizer.Sir.Execution.Hazards
variable {n : Nat} {α β : Type}

variable (g : Graph α β n)

/-- A single concrete walk need not join the marks of its peers. -/
inductive Arrival (g : Graph α β n) : α → Words n → Prop where
  | start : Arrival g g.entry zeros
  | edge {a z xs} : Arrival g a xs → z ∈ g.successors a →
      Arrival g z (g.transfer a xs).1

def Monotone (g : Graph α β n) := ∀ a x y, Covers (some x) (some y) →
  Covers (some (g.transfer a x).1) (some (g.transfer a y).1) ∧
  (g.transfer a x).2 ⊆ (g.transfer a y).2

variable [DecidableEq α] (mono : Monotone g)

theorem reached {s : Option (Words n)} {x : Words n} (h : Covers (some x) s) :
    ∃ y, s = some y ∧ Covers (some x) (some y) := by
  cases s with
  | none => exact False.elim (Bool.noConfusion (h none rfl))
  | some y => exact ⟨y,rfl,h⟩

include mono

theorem walk {a x} (path : Arrival g a x) : Covers (some x) ((solve g).table a) := by
  induction path with
  | start => exact entry g
  | @edge a z xs prev branch ih =>
    obtain ⟨y,found,bigger⟩ := reached ih
    exact (mono a xs y bigger).1.trans ((fixed g a y found).2 z branch)

theorem reports_all {a x} (path : Arrival g a x) :
    (g.transfer a x).2 ⊆ (solve g).reported := by
  obtain ⟨y,found,bigger⟩ := reached (walk g mono path)
  exact fun _ m => (fixed g a y found).1 ((mono a x y bigger).2 m)
#print axioms reached
#print axioms walk
#print axioms reports_all
end Optimizer.Sir.Execution.Hazards
