import SirOptimization
import VectorQueue

/- A bit with no potential influence on a queried set of nodes can be
   ignored. This permits the implementation to skip updates to ordinary
   read keys wherever an unknown read forces all stores to be retained. -/
namespace Optimizer.BooleanFlow

abbrev Slice := Nat → Bool

def restrict (keep : Slice) (init : Bool) (s : Bits) : Bits :=
  fun k => if keep k then s k else init

def localize (keep : Slice) (init : Bool) (f : Transfer) : Transfer :=
  fun s => restrict keep init (f s)

def Local (keep : Slice) (f : Transfer) :=
  ∀ s t : Bits, (∀ j, keep j → s j = t j) → ∀ i, keep i → f s i = f t i

variable {keep : Slice} {init : Bool} {f : Transfer} {s : Bits} {k : Nat}

theorem localize_mono (keep : Slice) (init : Bool) (h : Monotone f) :
    Monotone (localize keep init f) := by
  intro s t le k
  simp only [localize, restrict]
  split
  · exact h s t le k
  · exact id

theorem update_restrict (h : Local keep f) (init : Bool) (s : Bits) (b : Nat) :
    update (localize keep init f) (restrict keep init s) b =
      restrict keep init (update f s b) := by
  funext k
  by_cases eq : k = b
  · subst k
    by_cases inside : keep b
    · have ok := h (restrict keep init s) s (fun j m => by simp [restrict, m]) b inside
      simp only [update, localize, ↓reduceIte, restrict, inside, ok]
    · simp [update, localize, restrict, inside]
  · simp [update, restrict, eq]

theorem localize_depends {pred} (h : Local keep f) (init : Bool) (d : Depends f pred) :
    Depends (localize keep init f) pred := by
  intro s b k absent
  by_cases inside : keep k
  · simp only [localize, restrict, inside, ↓reduceIte]
    refine Eq.trans (b := f (update f s b) k) (h _ _ ?_ k inside) (d s b k absent)
    intro j known
    by_cases eq : j = b
    · subst j; simp [update, localize, restrict, known]
    · simp [update, eq]
  · simp [localize, restrict, inside]

theorem localize_solve (keys : List Nat) (init : Bool) (h : Local keep f) (inside : keep k) :
    solve keys init (localize keep init f) k = solve keys init f k := by
  suffices ∀ n j, keep j → iter keys init (localize keep init f) n j = iter keys init f n j from
    this _ k inside
  intro n
  induction n with
  | zero => exact fun _ _ => rfl
  | succ n ih =>
    intro j ok
    simp only [iter, step, localize, restrict, ok, ↓reduceIte]
    split
    · exact h _ _ ih j ok
    · rfl

#print axioms localize_mono
#print axioms update_restrict
#print axioms localize_depends
#print axioms localize_solve
end Optimizer.BooleanFlow

/- Rust skips the covered-read loop while unknown is set. The ordinary
   keys in this situation may differ from the column solver. Establish
   that both scans retain exactly the same instructions. -/
namespace Optimizer.Sir.Execution.Working.Universe

variable {w : Nat → Nat} {u : Universe} {x y : LiveIn} {i : Instruction w}

def rawStep (u : Universe) (i : Instruction w) (x : LiveIn) : LiveIn :=
  if x none then fun q => u.gen i q || x q else u.step i x

def rawBefore (u : Universe) (xs : List (Instruction w)) (x : LiveIn) :=
  xs.foldr u.rawStep x

def Alike (x y : LiveIn) := x none = y none ∧ (¬x none → x = y)

theorem Alike.refl (x : LiveIn) : Alike x x := ⟨rfl, fun _ => rfl⟩

theorem raw_none (u : Universe) (i : Instruction w) (x : LiveIn) :
    u.rawStep i x none = (u.gen i none || x none) := by
  unfold rawStep
  split
  · rfl
  · cases hw : writer u.toConfig i <;> simp [step, hw]

theorem Alike.step (h : Alike x y) (u : Universe) (i : Instruction w) :
    Alike (u.rawStep i x) (u.step i y) := by
  constructor
  · cases hw : writer u.toConfig i <;> simp [raw_none, Universe.step, hw, h.1]
  · intro known
    have clear : ¬ x none := by
      intro unk
      exact known (by simp [raw_none, unk])
    rw [rawStep, if_neg clear, h.2 clear]

theorem Alike.keep (h : Alike x y) (u : Universe) (i : Instruction w) :
    u.keep i x = u.keep i y := by
  by_cases unk : x none
  · cases hw : writer u.toConfig i <;>
      simp [Universe.keep, hw, Projected.working_keep, ← h.1, unk]
  · rw [h.2 unk]

theorem raw_alike (u : Universe) (xs : List (Instruction w)) (h : Alike x y) :
    Alike (u.rawBefore xs x) (u.before xs y) := by
  induction xs with
  | nil => exact h
  | cons i xs ih => exact ih.step u i

theorem propagate (u : Universe) (xs : List (Instruction w)) (h : x none) :
    u.before xs x none := by
  induction xs with
  | nil => exact h
  | cons i xs ih =>
    change u.step i (u.before xs x) none
    simp [Universe.step, ih]

def scan (u : Universe) (xs : List (Instruction w)) (x : LiveIn) :=
  xs.foldr (fun i (p : LiveIn × List (Instruction w)) =>
    (u.rawStep i p.1, if u.keep i p.1 then i :: p.2 else p.2)) (x, [])

theorem same_scan (u : Universe) (xs : List (Instruction w)) (h : Alike x y) :
    Alike (u.scan xs x).1 (u.before xs y) ∧ (u.scan xs x).2 = u.rewrite xs y := by
  induction xs with
  | nil => exact ⟨h, rfl⟩
  | cons i xs ih =>
    change Alike (u.rawStep i (u.scan xs x).1) (u.step i (u.before xs y)) ∧
      (if u.keep i (u.scan xs x).1 then i :: (u.scan xs x).2 else (u.scan xs x).2) =
        u.rewrite (i :: xs) y
    exact ⟨ih.1.step _ _, by rw [ih.1.keep u i, ih.2, rewrite]⟩

#print axioms raw_alike
#print axioms propagate
#print axioms same_scan
end Optimizer.Sir.Execution.Working.Universe

namespace Optimizer.Sir.Execution.Working
open BooleanFlow VectorQueue

theorem join_eq {s t : Bits} {term : Terminator} (exit : Bool)
    (h : ∀ e ∈ successors term, s e.target = t e.target) :
    joinBit exit term s = joinBit exit term t := by
  unfold joinBit
  split
  · rfl
  · apply Bool.eq_iff_iff.mpr
    simp only [List.any_eq_true]
    constructor
    · rintro ⟨e, m, hit⟩
      exact ⟨_, m, h e m ▸ hit⟩
    · rintro ⟨e, m, hit⟩
      exact ⟨_, m, (h e m).symm ▸ hit⟩

namespace Universe
variable {u : Universe} {v : FiniteUnit} {k : Nat} {b : Block v.code.width}
  {s t : Table LiveIn} {q : Option Key}

def known (u : Universe) (v : FiniteUnit) : Slice :=
  fun j => !u.live v j none

theorem closed (hb : v.code.blocks k = some b) (h : u.known v k)
    (e : Edge) (m : e ∈ successors b.term) : u.known v e.target := by
  simp only [known, Bool.not_eq_eq_eq_not, Bool.not_true] at h ⊢
  rw [u.live_eq hb] at h
  apply Classical.byContradiction
  intro live
  have hit : u.out v b.term none := inherited (s := fun j => u.live v j none) _ m
    (by simpa using live)
  exact Bool.false_ne_true (h.symm.trans (u.propagate b.instructions hit))

theorem local_column (u : Universe) (v : FiniteUnit) (q : Option Key) :
    BooleanFlow.Local (u.known v) (u.transfer v q) := by
  intro s t agree k clear
  unfold transfer
  cases hb : v.code.blocks k with
  | none => rfl
  | some b =>
    apply u.before_eq
    exact join_eq _ (fun e m => agree _ (closed hb clear e m))

def combine (u : Universe) (s : Table LiveIn) (term : Terminator) : LiveIn :=
  fun q => joinBit (u.exit q) term (fun j => s j q)

def compute (u : Universe) (v : FiniteUnit) : Rules LiveIn := fun s j =>
  match v.code.blocks j with
  | none => u.exit
  | some b => u.rawBefore b.instructions (u.combine s b.term)

def col (q : Option Key) (s : Table LiveIn) : Bits := fun k => s k q

theorem alike_column (u : Universe) (v : FiniteUnit) (s : Table LiveIn) (j : Nat) :
    Alike (u.compute v s j) (fun q => u.transfer v q (col q s) j) := by
  unfold compute transfer
  cases hb : v.code.blocks j with
  | none => exact Alike.refl _
  | some b =>
    have eq : (fun q => u.before b.instructions (fun _ => joinBit (u.exit q) b.term (col q s)) q) =
        u.before b.instructions (u.combine s b.term) :=
      funext fun _ => u.before_eq _ rfl
    simpa only [eq] using u.raw_alike b.instructions (Alike.refl (u.combine s b.term))

def Within (u : Universe) (v : FiniteUnit) (s : Table LiveIn) :=
  ∀ j, s j none → u.live v j none

theorem within_step (h : u.Within v s) (j : Nat) :
    u.compute v s j none → u.live v j none := by
  by_cases m : j ∈ v.keys
  · rw [(u.alike_column v s j).1, live, value (u.monotone v none) _ m]
    exact u.monotone v none _ _ h j
  · cases hb : v.code.blocks j with
    | none => simp [compute, hb, exit]
    | some b => exact False.elim (m (v.covers _ _ hb))

#print axioms closed
#print axioms local_column
#print axioms alike_column
#print axioms within_step
end Universe
end Optimizer.Sir.Execution.Working

/- Exact retention decisions after any drained vector worklist, with
   unknown suppressing kills as in transfer_block and the retain loop. -/
namespace Optimizer.Sir.Execution.Working.Universe
open BooleanFlow VectorQueue
variable {u : Universe} {v : FiniteUnit} {todo : List Nat} {s : Table LiveIn}

abbrev Done (u : Universe) (v : FiniteUnit) (todo : List Nat) (s : Table LiveIn) :=
  Run v.keys (predecessors v) (u.compute v) (fun _ => u.exit) todo s

theorem unknown_done (all : v.keys ⊆ todo) (run : u.Done v todo s) :
    ∀ j, s j none = u.live v j none := by
  apply u.queue all
  apply VectorQueue.project run (col none) (u.transfer v none) (fun _ => True) trivial (by simp)
  intro x b _
  funext j
  by_cases eq : j = b
  · subst j
    simpa only [col, put, update, ↓reduceIte] using (u.alike_column v x b).1
  · simp [col, put, update, eq]

def sliced (u : Universe) (v : FiniteUnit) (q : Option Key) (s : Table LiveIn) :=
  restrict (u.known v) (u.exit q) (col q s)

theorem within_put (x : Table LiveIn) (b : Nat) (h : u.Within v x) :
    u.Within v (put (u.compute v) x b) := by
  intro j
  by_cases eq : j = b
  · subst j
    simpa [put] using within_step h b
  · simpa [put, eq] using h j

theorem sliced_update (q : Option Key) (x : Table LiveIn) (b : Nat) (h : u.Within v x) :
    u.sliced v q (put (u.compute v) x b) =
    update (localize (u.known v) (u.exit q) (u.transfer v q)) (u.sliced v q x) b := by
  unfold sliced
  rw [update_restrict (u.local_column v q)]
  funext j
  by_cases eq : j = b
  · subst j
    by_cases inside : u.known v b
    · have clear : ¬ u.compute v x b none := by
        intro active
        simp [known, within_step h b active] at inside
      have same := congrFun ((u.alike_column v x b).2 clear) q
      simpa only [restrict, inside, col, put, update, ↓reduceIte] using same
    · simp [restrict, inside]
  · simp only [restrict, col, put, update, if_neg eq]

theorem alike_done (all : v.keys ⊆ todo) (run : u.Done v todo s) (j : Nat) :
    Alike (s j) (u.live v j) := by
  refine ⟨unknown_done all run j, ?_⟩
  intro clear
  have inside : u.known v j := by simp [known, ← unknown_done all run j, clear]
  funext q
  have raw := VectorQueue.project run (u.sliced v q)
    (localize (u.known v) (u.exit q) (u.transfer v q)) (u.Within v)
    (by simp [Within, exit]) within_put (sliced_update q)
  have init : u.sliced v q (fun _ => u.exit) = fun _ => u.exit q := by
    funext k; simp [sliced, restrict, col]
  rw [init] at raw
  have h := drained (localize_mono _ _ (u.monotone v q))
    (localize_depends (u.local_column v q) _ (u.depends v q)) raw (start all)
  have bit := congrFun h j
  rw [localize_solve _ _ (u.local_column v q) inside] at bit
  simpa only [sliced, restrict, col, inside, ↓reduceIte, live] using bit

theorem combined_done (all : v.keys ⊆ todo) (run : u.Done v todo s) (term : Terminator) :
    Alike (u.combine s term) (u.out v term) := by
  refine ⟨join_eq _ (fun _ _ => unknown_done all run _), ?_⟩
  intro clear
  funext q
  apply join_eq
  intro e m
  have known : ¬ s e.target none :=
    fun h => clear (inherited (s := fun j => s j none) _ m h)
  exact congrFun ((alike_done all run e.target).2 known) q

theorem same_decisions (all : v.keys ⊆ todo) (run : u.Done v todo s) (b : Block v.code.width) :
    (u.scan b.instructions (u.combine s b.term)).2 =
      u.rewrite b.instructions (u.out v b.term) :=
  (u.same_scan _ (combined_done all run _)).2

#print axioms unknown_done
#print axioms sliced_update
#print axioms alike_done
#print axioms combined_done
#print axioms same_decisions
end Optimizer.Sir.Execution.Working.Universe

namespace Optimizer.Sir.Execution.Working.Universe
open VectorQueue
variable {u : Universe} {w : Nat → Nat} {x y : LiveIn} {i : Instruction w}
  {q : Option Key}

def safe (u : Universe) (x : LiveIn) := u.external → ¬x none

def columns (u : Universe) : List (Option Key) := none :: u.keys.map some

def finite (u : Universe) (x : LiveIn) := ∀ q, q ∉ u.columns → x q = false

theorem zero_none (u : Universe) (i : Instruction w) (ext : u.external) : u.gen i none = false := by
  unfold gen
  cases need u.toConfig (Visibility.reads i) with
  | ignore => cases i <;> rfl
  | range => rfl
  | unknown => simp [unknown, ext, exit]

theorem safe_step (i : Instruction w) (h : u.safe x) : u.safe (u.rawStep i x) := by
  intro ext
  simp [raw_none, h ext, zero_none _ _ ext]

theorem zero_exit (q : Option Key) (out : q ∉ u.columns) : u.exit q = false := by
  cases q with
  | none => rfl
  | some k =>
    have absent : k ∉ u.stores := fun m => out (by simp [columns, keys, m])
    simp [exit, absent]

theorem zero_gen (h : u.indexed i) (out : q ∉ u.columns) : u.gen i q = false := by
  unfold gen
  cases get : need u.toConfig (Visibility.reads i) with
  | ignore => cases i <;> first | rfl | exact zero_exit q out
  | range r =>
    have key : r ∈ u.loads := h.2 _ (by simp [reader, get])
    have diff : q ≠ some r := by
      rintro rfl
      exact out (by simp [columns, keys, key])
    simp [diff]
  | unknown =>
    have notNone : ¬q.isNone := by cases q <;> simp_all [columns]
    simp [unknown, zero_exit q out, notNone]

theorem finite_step (h : u.indexed i) (old : u.finite x) : u.finite (u.rawStep i x) := by
  intro q out
  have empty := old q out
  have absent := zero_gen h out
  unfold rawStep
  split
  · simp [empty, absent]
  · cases hit : writer u.toConfig i <;> cases q <;> simp [step, hit, empty, absent]

theorem moves_step (i : Instruction w) (a : u.safe x) (b : u.safe y) (inc : Moves u.exit x y) :
    Moves u.exit (u.rawStep i x) (u.rawStep i y) := by
  intro q old
  by_cases ext : u.external
  · rw [rawStep, if_neg (a ext)] at old
    rw [rawStep, if_neg (b ext)]
    by_cases eq : y q = x q
    · cases hit : writer u.toConfig i <;> cases q <;> simp_all [step]
    · have untouched : x q = u.exit q := Classical.byContradiction fun ne => eq (inc.equal q ne)
      have changed : y q ≠ u.exit q := fun on => eq (on.trans untouched.symm)
      cases hit : writer u.toConfig i <;> cases q <;>
        simp only [step, hit] at old ⊢ <;> grind
  · have low (r : Option Key) : u.exit r = false := by cases r <;> simp [exit, ext]
    have moves (r : Option Key) : x r → y r := by simpa [low] using inc r
    simp only [low, Bool.not_eq_false] at old ⊢
    by_cases active : x none
    · simp only [rawStep, active, moves _ active, ↓reduceIte, Bool.or_eq_true] at old ⊢
      exact old.imp_right (moves _)
    · by_cases on : y none <;> cases hit : writer u.toConfig i <;> cases q <;>
        simp [rawStep, active, on, step, hit] at old ⊢ <;> grind

#print axioms safe_step
#print axioms zero_gen
#print axioms finite_step
#print axioms moves_step
end Optimizer.Sir.Execution.Working.Universe

namespace Optimizer.Sir.Execution.Working
open VectorQueue

theorem no_join {s : BooleanFlow.Bits} (empty : ∀ j, s j = false) (term : Terminator) :
    joinBit false term s = false := by
  simp [joinBit, empty]

theorem pred_subset (v : FiniteUnit) (k : Nat) : predecessors v k ⊆ v.keys := by
  intro j m
  obtain ⟨pc, inside, belongs⟩ := List.mem_flatMap.mp m
  cases hb : v.code.blocks pc with
  | none => simp [hb] at belongs
  | some b =>
    simp only [hb, Option.map_some, Option.getD_some] at belongs
    split at belongs
    · simpa [List.mem_singleton.mp belongs] using inside
    · contradiction

namespace Universe
variable {u : Universe} {w : Nat → Nat} {x y : LiveIn}
  {s t : Table LiveIn} {v : FiniteUnit}

theorem safe_before (xs : List (Instruction w)) (h : u.safe x) : u.safe (u.rawBefore xs x) := by
  induction xs with
  | nil => exact h
  | cons i xs ih => exact safe_step i ih

theorem moves_before (xs : List (Instruction w)) (a : u.safe x) (b : u.safe y)
    (inc : Moves u.exit x y) : Moves u.exit (u.rawBefore xs x) (u.rawBefore xs y) := by
  induction xs with
  | nil => exact inc
  | cons i xs ih => exact moves_step i (safe_before xs a) (safe_before xs b) ih

theorem finite_before {xs : List (Instruction w)} (h : ∀ i ∈ xs, u.indexed i) (old : u.finite x) :
    u.finite (u.rawBefore xs x) := by
  induction xs with
  | nil => exact old
  | cons i xs ih =>
    exact finite_step (h i List.mem_cons_self) (ih (fun j m => h j (List.mem_cons_of_mem _ m)))

theorem safe_combine (h : ∀ j, u.safe (s j)) (term : Terminator) :
    u.safe (u.combine s term) := by
  intro ext
  have empty : ∀ j, s j none = false := fun j => by simpa using h j ext
  simp [combine, exit, no_join empty]

theorem finite_combine (h : Bounded u.columns s u.exit) (term : Terminator) :
    u.finite (u.combine s term) := by
  intro q outside
  have empty : ∀ j, s j q = false := fun j => (h j _ outside).trans (zero_exit _ outside)
  simp only [combine, zero_exit q outside, no_join empty]

theorem moves_combine (h : Increasing u.exit s t) (term : Terminator) :
    Moves u.exit (u.combine s term) (u.combine t term) := by
  intro q
  simp only [combine, joinBit]
  split
  · exact id
  · cases init : u.exit q with
    | false =>
      simp only [Bool.not_eq_false, List.any_eq_true]
      rintro ⟨e, m, hit⟩
      exact ⟨_, m, by simpa [init] using h e.target q (by simpa [init] using hit)⟩
    | true =>
      intro old hit
      obtain ⟨e, m, live⟩ := List.any_eq_true.mp hit
      have off : s e.target q ≠ u.exit q := by
        rw [init]
        exact fun active => old (List.any_eq_true.mpr ⟨e, m, active⟩)
      exact h e.target q off (live.trans init.symm)

theorem finite_flow (c : Config) (v : FiniteUnit) :
    let u := inventory c v
    VectorQueue.Finite (u.compute v) u.exit u.columns u.safe := by
  let u := inventory c v
  constructor
  · exact fun _ => by simp [exit]
  · intro x h k
    unfold compute
    cases hb : v.code.blocks k with
    | none => exact fun _ => by simp [exit]
    | some b => exact safe_before _ (safe_combine h _)
  · intro x h k q outside
    unfold compute
    cases hb : v.code.blocks k with
    | none => rfl
    | some b =>
      rw [zero_exit q outside]
      exact finite_before (included c hb) (finite_combine h b.term) q outside
  · intro x y a b inc k
    unfold compute
    cases hb : v.code.blocks k with
    | none => exact Moves.refl _ _
    | some block => exact moves_before _ (safe_combine a _) (safe_combine b _) (moves_combine inc _)

theorem converges (c : Config) (v : FiniteUnit) (p : Policy) (todo : List Nat)
    (inside : todo ⊆ v.keys) (all : v.keys ⊆ todo) :
    let u := inventory c v
    ∃ s, Follows p v.keys (predecessors v) (u.compute v) (fun _ => u.exit) todo s ∧
      ∀ b : Block v.code.width,
      (u.scan b.instructions (u.combine s b.term)).2 = u.rewrite b.instructions (u.out v b.term) := by
  have h := finite_flow c v
  obtain ⟨s, run⟩ := VectorQueue.finish p h (pred_subset v) _ todo (Ready.start h) inside
  exact ⟨s, run, same_decisions all run.run⟩

#print axioms finite_flow
#print axioms converges
end Universe
end Optimizer.Sir.Execution.Working

namespace Optimizer.Sir.Execution.Working.Examples

private def cfg (external : Bool) : Config := ⟨fun a => a == 1, 255, external⟩
private def w (_ : Nat) := 8
private abbrev Code := List (Instruction w)
private def set : Instruction w := .store 1 0 8 0 (by decide)
private def low : Instruction w := .store 1 0 4 1 (by decide)
private def see : Instruction w := .commit 1 2 0 8 []
private def check : Instruction w := .observedStore 1 0 1 0 (by decide) [] [7]

private def branch : Terminator := .branch 0 ⟨1, []⟩ ⟨2, []⟩

private def fork (head yes no : Code) (loop : Bool := false) : FiniteUnit where
  code := ⟨w, fun _ => false, 0, fun pc =>
    match pc with
    | 0 => some ⟨[], head, branch⟩
    | 1 => some ⟨[], yes, .ret⟩
    | 2 => some ⟨[], no, if loop then .jump ⟨2, []⟩ else .ret⟩
    | _ => none⟩
  keys := [2, 0, 1]
  covers := by
    rintro (_ | _ | _ | pc) b hb <;> first | contradiction | simp
  valid := by
    refine ⟨⟨_, branch, rfl⟩, ?_⟩
    rintro (_ | _ | _ | pc) ps t h
    · simp [layout] at h
      rw [← h.2]
      intro e he
      simp [branch, successors] at he
      rcases he with rfl | rfl <;> exact ⟨[], _, rfl, rfl⟩
    · simp [layout] at h
      rw [← h.2]
      simp [successors]
    · cases loop <;> simp [layout] at h <;> rw [← h.2] <;> simp [successors]
      exact ⟨_, rfl⟩
    · contradiction

private def atHead (external : Bool) (xs left right : Code) (loop : Bool := false) :=
  edit (cfg external) (fork xs left right loop) 0 xs

theorem both_paths :
    atHead true [set] [set] [set] = [] ∧
    atHead true [set] [set] [low] = [set] ∧
    atHead true [set] [set] [] true = [set] ∧
    atHead false [set] [set] [] true = [] := by
  exact ⟨rfl, rfl, rfl, rfl⟩

theorem reads :
    atHead false [set] [low, see] [] = [set] ∧
    atHead false [set] [set, see] [] = [] ∧
    atHead false [set] [check] [] = [set] ∧
    atHead false [set] [set, check] [] = [set] := by
  exact ⟨rfl, rfl, rfl, rfl⟩

theorem overflow :
    let wide : Instruction w := .store 1 255 1 0 (by decide)
    atHead false [wide] [] [] = [wide] ∧
    atHead false [set] [.commit 1 2 255 1 []] [] = [set] := ⟨rfl, rfl⟩

#guard accepts (cfg false) (fork [set] [see] [])
#guard !(accepts (cfg false) (fork [low] [see] []))
#guard accepts (cfg true) (fork [] [see] [])

#print axioms both_paths
#print axioms reads
#print axioms overflow
end Optimizer.Sir.Execution.Working.Examples
