import MirDce

/- SSA copy chains are directed toward a retained definition. The source
   need not be earlier in register numbering or in block layout. -/
namespace Optimizer.Mir.Aliases
open MirDce

abbrev Links (α : Type) := α → Option α
abbrev Table := Links Reg
variable {α : Type}

inductive Route (a : Links α) : α → List α → α → Prop where
  | stop {r} (endAt : a r = none) : Route a r [] r
  | step {d x path r} (edge : a d = some x) (tail : Route a x path r) :
      Route a d (d :: path) r

variable {a : Links α} {d x r : α} {path : List α}

namespace Route

theorem unique (h : Route a d path r) {ys t} (g : Route a d ys t) :
    path = ys ∧ r = t := by
  induction h generalizing ys t with
  | stop endAt =>
    cases g with
    | stop => exact ⟨rfl, rfl⟩
    | step edge => rw [endAt] at edge; contradiction
  | step edge _ ih =>
    cases g with
    | stop endAt => rw [endAt] at edge; contradiction
    | step next rest =>
      rw [edge] at next
      cases next
      obtain ⟨rfl, rfl⟩ := ih rest
      exact ⟨rfl, rfl⟩

theorem terminal (h : Route a d path r) : a r = none := by
  induction h with
  | stop endAt => exact endAt
  | step _ _ ih => exact ih

theorem member (h : Route a d path r) (m : x ∈ path) :
    a x ≠ none ∧ ∃ ys, Route a x ys r ∧ ys.length ≤ path.length := by
  induction h with
  | stop => contradiction
  | step edge tail ih =>
    rcases List.mem_cons.mp m with rfl | later
    · exact ⟨by simp [edge], _, .step edge tail, Nat.le_refl _⟩
    · obtain ⟨neq, ys, via, bound⟩ := ih later
      exact ⟨neq, ys, via, Nat.le.step bound⟩

theorem nodup (h : Route a d path r) : path.Nodup := by
  induction h with
  | stop => exact .nil
  | step edge tail ih =>
    apply List.nodup_cons.mpr
    refine ⟨fun m => ?_, ih⟩
    obtain ⟨_, _, via, bound⟩ := tail.member m
    rw [(via.unique (.step edge tail)).1] at bound
    simp at bound
    omega

end Route

def Forest (a : Links α) := ∀ d, ∃ path r, Route a d path r

section
variable [DecidableEq α]

/-- The visited set in the AArch64 walk, or equivalently the keys
    temporarily cleared by Option::take during the x86-64 walk. -/
def follow (a : Links α) : Nat → List α → α → List α × α
  | 0, _, v => ([], v)
  | n+1, seen, v =>
    if v ∈ seen then ([], v)
    else match a v with
      | none => ([], v)
      | some next =>
        let (xs, root) := follow a n (v :: seen) next
        (v :: xs, root)

theorem follow_eq (h : Route a d path r) {fuel : Nat} {seen : List α}
    (bound : path.length ≤ fuel) (fresh : ∀ v ∈ path, v ∉ seen) :
    follow a fuel seen d = (path, r) := by
  induction h generalizing fuel seen with
  | stop endAt =>
    cases fuel with
    | zero => rfl
    | succ n => simp [follow, endAt]
  | @step d x path r edge tail ih =>
    have nd := List.nodup_cons.mp (Route.step edge tail).nodup
    cases fuel with
    | zero => simp at bound
    | succ n =>
      have next : ∀ v ∈ path, v ∉ d :: seen := by
        intro v mv hv
        rcases List.mem_cons.mp hv with rfl | old
        · exact nd.1 mv
        · exact fresh _ (List.mem_cons_of_mem _ mv) old
      rw [follow, if_neg (fresh _ List.mem_cons_self), edge]
      simp only [ih (Nat.le_of_succ_le_succ bound) next]

def Covers (ids : List α) (a : Links α) := ∀ v, a v ≠ none → v ∈ ids

def Resolves (a : Links α) (f : α → α) := ∀ d, ∃ path, Route a d path (f d)

def resolve (a : Links α) (ids : List α) (d : α) := (follow a ids.length [] d).2

theorem length_of_subset {xs ys : List α} (nodup : xs.Nodup) (sub : xs ⊆ ys) :
    xs.length ≤ ys.length := by
  induction xs generalizing ys with
  | nil => simp
  | cons d xs ih =>
    obtain ⟨fresh, nd⟩ := List.nodup_cons.mp nodup
    have inside : xs ⊆ ys.erase d := by
      intro x hx
      have ne : x ≠ d := fun e => fresh (e ▸ hx)
      exact (List.mem_erase_of_ne ne).mpr (sub (List.mem_cons_of_mem _ hx))
    have n := ih nd inside
    have m := sub List.mem_cons_self
    have pos := List.length_pos_of_mem m
    rw [List.length_erase_of_mem m] at n
    simp only [List.length_cons]; omega

theorem route_fits {ids : List α} (covered : Covers ids a) (h : Route a d path r) :
    path.length ≤ ids.length :=
  length_of_subset h.nodup (fun v hv => covered v (h.member hv).1)

theorem walk {ids : List α} (covered : Covers ids a) (h : Route a d path r) :
    follow a ids.length [] d = (path, r) := by
  exact follow_eq h (route_fits covered h) (by simp)

theorem resolve_ok {ids : List α} (covered : Covers ids a) (h : Forest a) :
    Resolves a (resolve a ids) := by
  intro v
  obtain ⟨ys, y, hr⟩ := h v
  refine ⟨ys, ?_⟩
  simp only [resolve, walk covered hr]
  exact hr

end

namespace Resolves
variable {f : α → α}

theorem fixed (h : Resolves a f) (endAt : a d = none) : f d = d := by
  obtain ⟨_, via⟩ := h d
  exact (via.unique (.stop endAt)).2

theorem edge (h : Resolves a f) (step : a d = some x) : f d = f x := by
  obtain ⟨_, via⟩ := h d
  obtain ⟨_, rest⟩ := h x
  exact (via.unique (.step step rest)).2

theorem terminal (h : Resolves a f) (v : α) : a (f v) = none := by
  obtain ⟨_, via⟩ := h v
  exact via.terminal

end Resolves

#print axioms Route.unique
#print axioms Route.member
#print axioms Route.nodup
#print axioms follow_eq
#print axioms walk
#print axioms resolve_ok
#print axioms Resolves.edge
end Optimizer.Mir.Aliases
