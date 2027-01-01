import MirNamed

namespace Optimizer.Mir.Named
open MirDce Threading

variable {E : Type} {p : Graph E} {d t : Nat} {b : Block E}

def predecessors (p : Graph E) : List Nat :=
  p.flatMap (fun b => b.phis.flatMap (fun phi => phi.sources.map Prod.fst))

def jump (p : Graph E) (d : Nat) : Option Nat := do
  let b ← lookup p d
  if Projected.cfgEligible d (entry p) ((predecessors p).contains d)
      b.phis.isEmpty (b.body.length + 1) then
    match b.exit with
    | .jump q => some q
    | _ => none
  else none

theorem jumps (h : jump p d = some t) :
    entry p ≠ some d ∧ d ∉ predecessors p ∧
    lookup p d = some ⟨d, [], [], .jump t⟩ := by
  unfold jump at h
  cases m : lookup p d with
  | none => rw [m] at h; contradiction
  | some b =>
    have eq : b.id = d := by simpa using (List.find?_some m)
    rcases b with ⟨i, phis, ops, exit⟩
    change i = d at eq
    subst i
    simp only [m, Option.bind, bind, Projected.cfg_eligible] at h
    split at h
    next hm =>
      simp at hm
      obtain ⟨⟨⟨ne, unused⟩, rfl⟩, rfl⟩ := hm
      cases exit <;> cases h
      exact ⟨Ne.symm ne, unused, rfl⟩
    next => contradiction

def targets (p : Graph E) := (labels p).filterMap (jump p)

theorem complete (p : Graph E) : Complete (jump p) (targets p) := by
  intro x y h
  exact List.mem_filterMap.mpr ⟨x, (exists_iff p x).mpr ⟨_, (jumps h).2.2⟩, h⟩

def dst (p : Graph E) := resolve (jump p) (targets p)
def resolved (p : Graph E) (i : Nat) := Projected.cfgInsert i (dst p i)
def keep (p : Graph E) (i : Nat) := Projected.cfgRetain i (entry p) (resolved p i)
def rewrite (p : Graph E) (i : Nat) := (resolved p i).getD i

theorem rewrite_eq (p : Graph E) : rewrite p = dst p := by
  funext i; unfold rewrite resolved
  rw [Projected.cfg_insert]
  by_cases eq : dst p i = i <;> simp [eq]

theorem entry_fixed (e : entry p = some d) : dst p d = d := by
  apply unchanged
  cases h : jump p d with
  | none => rfl
  | some x => exact False.elim ((jumps h).1 e)

theorem kept : keep p d = true ↔ dst p d = d := by
  unfold keep resolved
  rw [Projected.cfg_retain, Projected.cfg_insert]
  by_cases eq : dst p d = d
  · simp [eq]
  · have ne : some d ≠ entry p := fun h => eq (entry_fixed h.symm)
    simp [eq, ne]

theorem kept_dst (p : Graph E) (d : Nat) : keep p (dst p d) = true :=
  kept.mpr (fixed (complete p) d)

def update (p : Graph E) (b : Block E) : Block E :=
  { b with exit := (b.exit.redirect (rewrite p)).simplify }

def simplify (p : Graph E) : Graph E :=
  (p.filter (keep p ∘ Block.id)).map (update p)

theorem entry_eq (p : Graph E) : entry (simplify p) = entry p := by
  cases p with
  | nil => rfl
  | cons b bs =>
    have e : keep (b :: bs) b.id = true := kept.mpr (entry_fixed rfl)
    rw [simplify, List.filter_cons_of_pos (show (keep _ ∘ Block.id) b from e)]
    rfl

theorem lookup_eq (h : keep p d = true) :
    lookup (simplify p) d = (lookup p d).map (update p) := by
  unfold simplify lookup
  rw [List.find?_map, List.find?_filter]
  have eq : (fun b : Block E =>
      decide ((keep p ∘ Block.id) b = true ∧ ((fun z => z.id == d) ∘ update p) b = true)) =
      (fun b => b.id == d) := by
    funext b
    by_cases m : b.id = d <;> simp [update, m, h]
  rw [eq]

#print axioms jumps
#print axioms complete
#print axioms rewrite_eq
#print axioms kept
#print axioms kept_dst
#print axioms entry_eq
#print axioms lookup_eq
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce Threading
variable {E : Type} {p : Graph E} {i d t : Nat} {b : Block E} {xs : List Nat}

def Edge (p : Graph E) (i d : Nat) := ∃ b, lookup p i = some b ∧ d ∈ b.exit.edges

inductive Reach (p : Graph E) : Nat → Prop where
  | start {i : Nat} (first : entry p = some i) : Reach p i
  | step {i d : Nat} (before : Reach p i) (edge : Edge p i d) : Reach p d

structure Valid (p : Graph E) : Prop where
  unique : (labels p).Nodup
  init : ∀ i, entry p = some i → (∀ s, ¬Edge p s i) ∧ ∀ b, lookup p i = some b → b.phis = []
  reachable : ∀ d ∈ labels p, Reach p d
  closed : ∀ {i d}, Edge p i d → d ∈ labels p
  sources : ∀ {d b}, lookup p d = some b → ∀ phi ∈ b.phis,
    (phi.sources.map Prod.fst).Nodup ∧ ∀ s, s ∈ phi.sources.map Prod.fst ↔ Edge p s d

theorem found (h : lookup p d = some b) : b.id = d ∧ b ∈ p :=
  ⟨by simpa using (List.find?_some h), List.mem_of_find?_eq_some h⟩

theorem only_edge (h : jump p i = some d) (t : Nat) : Edge p i t ↔ t = d := by
  simp [Edge, (jumps h).2.2, Exit.edges]

theorem edge_eq : Edge (simplify p) i d ↔
    keep p i = true ∧ ∃ x, Edge p i x ∧ dst p x = d := by
  have retained : Edge (simplify p) i d → keep p i = true := by
    rintro ⟨u, look, _⟩
    obtain ⟨eq, m⟩ := found look
    obtain ⟨b, mb, rfl⟩ := List.mem_map.mp m
    subst i
    exact (List.mem_filter.mp mb).2
  constructor
  · intro e
    have k := retained e
    obtain ⟨u, look, out⟩ := e
    rw [lookup_eq k] at look
    obtain ⟨b, m, rfl⟩ := Option.map_eq_some_iff.mp look
    obtain ⟨x, edge, eq⟩ := (Exit.edge_edit _ _ _).mp out
    exact ⟨k, x, ⟨b, m, edge⟩, (congrFun (rewrite_eq p).symm _).trans eq⟩
  · rintro ⟨k, x, ⟨b, m, out⟩, rfl⟩
    exact ⟨_, by rw [lookup_eq k, m]; rfl,
      (Exit.edge_edit _ _ _).mpr ⟨x, out, congrFun (rewrite_eq _) _⟩⟩

theorem closed_to (ok : Valid p) (path : Chain (jump p) i xs d) (m : i ∈ labels p) :
    d ∈ labels p := by
  induction path with
  | nil => exact m
  | step edge _ ih => exact ih (ok.closed ((only_edge edge _).mpr rfl))

theorem last_edge (path : Chain (jump p) i xs d) :
    i = d ∨ ∃ s, jump p s = some d := by
  induction path with
  | nil => exact .inl rfl
  | step h _ ih =>
    rcases ih with rfl | rest
    · exact .inr ⟨_, h⟩
    · exact .inr rest

theorem private_dest (ok : Valid p) (h : jump p i = some d)
    (look : lookup p d = some b) : b.phis = [] := by
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro phi m
  have used := ((ok.sources look _ m).2 i).mpr ((only_edge h d).mpr rfl)
  exact (jumps h).2.1 (List.mem_flatMap.mpr ⟨_, (found look).2, List.mem_flatMap.mpr ⟨_, m, used⟩⟩)

/-- On the tail of a chain, the same walk can omit the first insertion.
    The exception is a cycle closed by exactly that target. -/
theorem shortcut (h : jump p i = some d) :
    dst p i = dst p d ∨ jump p (dst p i) = some d := by
  obtain ⟨ys, path, nd, stop⟩ := Threading.resolved (complete p) i
  change Chain (jump p) i ys (dst p i) at path
  change Stop (jump p) (dst p i) ys at stop
  cases ys with
  | nil =>
    have empty {i d : Nat} (h : Chain (jump p) i [] d) : i = d := by cases h; rfl
    rw [← empty path] at stop
    exact False.elim (List.not_mem_nil (stop d h))
  | cons x xs =>
    cases path with
    | step edge rest =>
      rw [h] at edge
      cases edge
      by_cases close : jump p (dst p i) = some d
      · exact .inr close
      have final : Stop (jump p) (dst p i) xs := by
        intro v e
        rcases List.mem_cons.mp (stop _ e) with rfl | m
        · contradiction
        · exact m
      have simple := (List.nodup_cons.mp nd).2
      exact .inl (replay (seen := []) rest simple final
        (Aliases.length_of_subset simple (rest.covered (complete p)))).symm

theorem Reach.new (h : Reach p i) : Reach (simplify p) (dst p i) := by
  induction h with
  | start first => rw [entry_fixed first]; exact .start ((entry_eq _).trans first)
  | @step i d _ edge ih =>
    cases e : jump p i with
    | none =>
      have eq : dst p i = i := unchanged _ e
      rw [eq] at ih
      exact .step ih (edge_eq.mpr ⟨kept.mpr eq, _, edge, rfl⟩)
    | some x =>
      have eq := (only_edge e _).mp edge
      subst x
      rcases shortcut e with same | back
      · exact same ▸ ih
      · exact .step ih (edge_eq.mpr ⟨kept_dst _ _, _, (only_edge back _).mpr rfl, rfl⟩)

#print axioms edge_eq
#print axioms closed_to
#print axioms private_dest
#print axioms shortcut
#print axioms Reach.new
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open Threading
variable {E : Type} {p : Graph E} {i d : Nat} {b : Block E}

theorem ids (p : Graph E) : labels (simplify p) = (labels p).filter (keep p) := by
  simp only [simplify, labels, List.map_map, List.filter_map]
  rfl

theorem src (h : lookup (simplify p) d = some b) :
    keep p d = true ∧ ∃ a, lookup p d = some a ∧ update p a = b := by
  have m := (exists_iff _ _).mpr ⟨_, h⟩
  rw [ids] at m
  have k := (List.mem_filter.mp m).2
  rw [lookup_eq k] at h
  exact ⟨k, Option.map_eq_some_iff.mp h⟩

theorem routed (h : dst p i = d) : i = d ∨ ∃ a, jump p a = some d := by
  obtain ⟨_, path, _⟩ := Threading.resolved (complete p) i
  subst d
  exact last_edge path

/-- Incoming edges of retained phi blocks are unchanged in both directions,
    so no previous label has to be updated in any phi source vector. -/
theorem same_pred (ok : Valid p) (h : lookup p d = some b) (nonempty : b.phis ≠ []) :
    Edge (simplify p) i d ↔ Edge p i d := by
  rw [edge_eq]
  constructor
  · rintro ⟨_, x, edge, toD⟩
    rcases routed toD with rfl | ⟨a, e⟩
    · exact edge
    · exact False.elim (nonempty (private_dest ok e h))
  · intro e
    have keep_src : jump p i = none := by
      cases a : jump p i with
      | none => rfl
      | some q =>
        have eq := (only_edge a d).mp e
        subst q
        exact False.elim (nonempty (private_dest ok a h))
    have keep_dest : jump p d = none := by
      cases a : jump p d with
      | none => rfl
      | some q =>
        rw [(jumps a).2.2] at h
        cases h
        exact False.elim (nonempty rfl)
    exact ⟨kept.mpr (unchanged _ keep_src), _, e, unchanged _ keep_dest⟩

theorem Valid.preserved (ok : Valid p) : Valid (simplify p) where
  unique := by rw [ids]; exact ok.unique.sublist List.filter_sublist
  init := by
    intro d e
    rw [entry_eq] at e
    constructor
    · intro s edge
      obtain ⟨_, x, before, toD⟩ := edge_eq.mp edge
      rcases routed toD with rfl | ⟨a, jump⟩
      · exact (ok.init _ e).1 _ before
      · exact (ok.init _ e).1 _ ((only_edge jump _).mpr rfl)
    · intro b m
      obtain ⟨_, a, look, rfl⟩ := src m
      exact (ok.init _ e).2 a look
  reachable := by
    intro d m
    rw [ids] at m
    obtain ⟨old, k⟩ := List.mem_filter.mp m
    exact (kept.mp k) ▸ (ok.reachable _ old).new
  closed := by
    intro s d edge
    obtain ⟨_, x, old, rfl⟩ := edge_eq.mp edge
    obtain ⟨_, path, _⟩ := Threading.resolved (complete p) x
    rw [ids]
    exact List.mem_filter.mpr ⟨closed_to ok path (ok.closed old), kept_dst _ _⟩
  sources := by
    intro d b h phi m
    obtain ⟨_, a, lookup, rfl⟩ := src h
    have ne : a.phis ≠ [] := List.ne_nil_of_mem m
    obtain ⟨unique, incoming⟩ := ok.sources lookup phi m
    exact ⟨unique, fun i => (incoming i).trans (same_pred ok lookup ne).symm⟩

#print axioms ids
#print axioms same_pred
#print axioms Valid.preserved
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce
variable {E : Type}

def move (f : Nat → Nat) (s : MachineState E) : MachineState E :=
  ({ s.1 with dest := s.1.dest.map f }, s.2)

theorem leave (t : Exit E) (i : Nat) (snap r : File) (e : Frame E) :
    exec snap [transfer i t] (e,r) =
    (⟨t.eval e.world (t.args.map r), some i, e.world, e.log⟩, r) := by
  have eq : write r none 0 = r := by funext d; simp [write]
  simp only [exec, transfer, eq]

theorem edit (p : Graph E) (b : Block E) (snap : File) (s : MachineState E) :
    exec snap (update p b).code s = move (dst p) (exec snap b.code s) := by
  simp only [Block.code, update, exec_append]
  generalize exec snap (b.body.map record) _ = after
  rcases after with ⟨z, r⟩
  rw [leave, leave, Exit.eval_simplify, Exit.eval_redirect, rewrite_eq]
  rfl

theorem no_phi (b : Block E) (empty : b.phis = []) (e : Frame E) (a : Option Nat) (r snap : File) :
    exec snap b.code ({ e with prev := a }, r) = exec snap b.code (e,r) := by
  simp only [Block.code, empty, List.map_nil, List.nil_append]
  induction b.body generalizing e r with
  | nil =>
    simp only [List.map_nil, List.nil_append, leave]
  | cons i xs ih =>
    cases i with
    | defn d entry args f => exact ih e _
    | effect d args act =>
      exact ih { e with world := (act e.world (args.map r)).1,
                        log := e.log ++ [(act e.world (args.map r)).1] } _

theorem skipping (p : Graph E) {i d : Nat} (jumpTo : jump p i = some d)
    (a : Option Nat) (e : E) (log : List E) (r : File) :
    run p (⟨.go i, a, e, log⟩, r) = .more [] (⟨.go d, some i, e, log⟩, r) := by
  rw [running, (jumps jumpTo).2.2]
  simp [emit, Block.code, leave, Exit.eval]

#print axioms leave
#print axioms edit
#print axioms no_phi
#print axioms skipping
end Optimizer.Mir.Named

namespace Optimizer.Mir.Named
open MirDce Threading Sir.Trace
variable {E : Type} {p : Graph E}

def Same (p : Graph E) (s t : MachineState E) := t = move (dst p) s

theorem align_chain (ok : Valid p) {i d : Nat} {xs : List Nat}
    (path : Chain (jump p) i xs d) (k : keep p d = true) (prev orig : Option Nat)
    (agrees : prev = orig ∨ ∀ b, lookup p i = some b → b.phis = [])
    (e : E) (log : List E) (r : File) :
    Align (run p) (run (simplify p)) (Same p)
      (⟨.go i, prev, e, log⟩, r) (⟨.go d, orig, e, log⟩, r) := by
  induction path generalizing prev with
  | nil d =>
    apply Align.now
    rw [running, running, lookup_eq k]
    cases h : lookup p d with
    | none => exact .stop _
    | some b =>
      have same :
          exec r b.code (⟨.go d, orig, e, log⟩, r) =
          exec r b.code (⟨.go d, prev, e, log⟩, r) := by
        rcases agrees with rfl | empty
        · rfl
        · exact no_phi b (empty _ h) ⟨.go d, prev, e, log⟩ orig r r
      simp only [Option.map_some, edit, same]
      exact .more _ rfl
  | step edge _ ih =>
    exact .left (skipping _ edge prev e log r)
      (ih k _ (.inr (fun _ m => private_dest ok edge m)))

theorem aligned (ok : Valid p) (s t : MachineState E) (h : Same p s t) :
    Align (run p) (run (simplify p)) (Same p) s t := by
  rcases s with ⟨⟨dest, prev, e, log⟩, r⟩
  rw [show t = _ from h]
  cases dest with
  | stop => exact .now (.stop _)
  | go i =>
    obtain ⟨xs, path, _⟩ := Threading.resolved (complete p) i
    exact align_chain ok path (kept_dst p i) prev prev (.inl rfl) e log r

theorem first (p : Graph E) (e : E) (r : File) : Same p (start p e r) (start (simplify p) e r) := by
  unfold Same start
  rw [entry_eq]
  cases first : entry p with
  | none => rfl
  | some i => simp [move, Decision.map, entry_fixed first]

/-- For arbitrary valid input graphs, memory, incoming values and call
    semantics. Covers cycles, normal returns, error returns and divergence. -/
theorem all_inputs (p : Graph E) (ok : Valid p) : Valid (simplify p) ∧
    ∀ e r, observe (run (simplify p)) (start (simplify p) e r) =
      observe (run p) (start p e r) :=
  ⟨ok.preserved, fun e r => (stutter_sound (aligned ok) (first p e r)).symm⟩

theorem divergence (ok : Valid p) (e : E) (r : File) :
    diverges (run (simplify p)) (start (simplify p) e r) ↔ diverges (run p) (start p e r) := by
  simp only [diverges, (all_inputs p ok).2 e r]

#print axioms align_chain
#print axioms aligned
#print axioms all_inputs
#print axioms divergence
end Optimizer.Mir.Named
