import SirCached

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

/-- The only instructions a store can overtake in the reverse scan.
    A plain publication on a different object is allowed even though
    ordinary interleaving treats all commits as barriers. -/
inductive Cross (a : Nat) : Instruction w → Prop where
  | pure {i : Instruction w} (can : Schedule.movable i) (reads : Visibility.reads i = .none)
      (result : (info i).dst.isSome) : Cross a i
  | load (d b off : Nat) (different : a ≠ b) : Cross a (.load d b off)
  | store (b off size y valid) (different : a ≠ b) : Cross a (.store b off size y valid)
  | publish (src dst off bits) (left : a ≠ src) (right : a ≠ dst) :
      Cross a (.commit src dst off bits [])

theorem swap {i j : Instruction w} (noWrite : (info i).dst = none)
    (equal : ∀ s, body four sg [i,j] s = body four sg [j,i] s) :
    Change four sg [i,j] [j,i] := by
  refine ⟨equal,(List.Perm.swap ..).filterMap _,?_⟩
  intro t init rest ok
  simp only [List.cons_append,List.nil_append,defined,noWrite,reduceCtorEq,or_false] at ok ⊢
  exact ⟨ok.2.1,fun r m => .inl (ok.1 r m),ok.2.2⟩

theorem store_zero (m : Memory) (k : Nat) (v : Nat → Cell) :
    store m a k 0 v = m := by
  funext b offset
  simp only [store]
  split
  · omega
  · rfl

theorem zero (fit : 0 ≤ w x) (j : Instruction w) (s : Frame w) :
    body four sg [.store a k 0 x fit,j] s = body four sg [j,.store a k 0 x fit] s := by
  simp only [body,execute,store_zero,List.nil_append]

theorem unrelated {src dst off size : Nat} (left : a ≠ src) (right : a ≠ dst)
    (s : Frame w) :
    body four sg [.store a k n x fit,.commit src dst off size []] s =
    body four sg [.commit src dst off size [],.store a k n x fit] s := by
  have dis : Schedule.apart a k n dst off size := by simp [Schedule.apart,right]
  have eq : (fun j => store s.world a k n (unpack (s.regs x)) src (off+j)) =
      (fun j => s.world src (off+j)) := by simp [store,Ne.symm left]
  simp only [body,execute,eq,Schedule.stores_commute _ _ _ dis]
  rfl
#print axioms swap
#print axioms store_zero
#print axioms zero
#print axioms unrelated
end Optimizer.Sir.Execution.Pending

namespace Optimizer.Sir.Execution.Pending
open Dce SSA
variable {w : Nat → Nat} {four : Bool} {sg : Nat → Bool}
variable {a k n x : Nat} {fit : n ≤ w x} {i j : Instruction w}

theorem independent {s : Instruction w}
    (pure : Visibility.reads s = .none) (dst : (info s).dst.isSome) :
    Schedule.memory (.store a k n x fit) s = true := by
  cases s with
  | store => contradiction
  | _ => simp only [Schedule.memory,pure]

theorem exchange (cross : Cross a j) (earlier : Schedule.Before (.store a k n x fit) j) :
    Change four sg [.store a k n x fit,j] [j,.store a k n x fit] := by
  apply swap (by rfl)
  intro s
  cases n with
  | zero => exact zero fit j s
  | succ n =>
    have mov : Schedule.movable (.store a k (n+1) x fit : Instruction w) := by
      simp [Schedule.movable]
    cases cross with
    | pure can reads result =>
      have dis := independent (a := a) (k := k) (fit := fit) reads result
      cases Schedule.shape can with
      | store => contradiction
      | assign defn => exact (Schedule.assign_store defn (earlier mov) dis s).symm
    | load d b off ne =>
      have dis : Schedule.memory (.store a k (n+1) x fit) (.load d b off : Instruction w) := by
        simp [Schedule.memory,Visibility.reads,Schedule.apart,ne]
      have can : Schedule.movable (.load d b off : Instruction w) := rfl
      cases Schedule.shape can with
      | assign defn => exact (Schedule.assign_store defn (earlier mov) dis s).symm
    | store b off sz y valid ne =>
      have dis : Schedule.apart a k (n+1) b off sz := by simp [Schedule.apart,ne]
      simp only [body,execute,Schedule.stores_commute _ _ _ dis]
    | publish src dst off sz left right => exact unrelated left right s

theorem delay {l r : Code w}
    (can : ∀ j ∈ l, Cross a j ∧ Schedule.Before (.store a k n x fit) j) :
    Change four sg (.store a k n x fit :: (l ++ r)) (l ++ .store a k n x fit :: r) := by
  induction l with
  | nil => exact .refl _
  | cons j l ih =>
    obtain ⟨cross,earlier⟩ := can j List.mem_cons_self
    exact ((exchange cross earlier).append (l ++ r)).trans
      ((ih (fun z hz => can _ (List.mem_cons_of_mem _ hz))).cons j)
#print axioms independent
#print axioms exchange
#print axioms delay
end Optimizer.Sir.Execution.Pending
