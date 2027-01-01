import MirAliases
import MirBranchPipeline
import Projected
import Worklist

/- The two walks used by copy propagation. An AArch64 lookup leaves the
   map intact. The x86-64 pass temporarily clears edges and then updates
   every key on the path to point directly at the surviving source. -/
namespace Optimizer.Mir.Aliases
open MirDce
variable {a : Table} {ids path : List Reg} {d r x : Reg} {f : Reg → Reg}

def clear (a : Table) (keys : List Reg) : Table :=
  fun k => if k ∈ keys then none else a k

def take : Nat → Table → Reg → List Reg × Reg × Table
  | 0, a, v => ([], v, a)
  | n+1, a, v =>
    match a v with
    | none => ([], v, a)
    | some x =>
      let (xs, root, rest) := take n (clear a [v]) x
      (v :: xs, root, rest)

theorem take_eq (a : Table) (seen : List Reg) (fuel : Nat) (v : Reg) :
    take fuel (clear a seen) v =
      let (xs, root) := follow a fuel seen v
      (xs, root, clear a (xs ++ seen)) := by
  induction fuel generalizing seen v with
  | zero => rfl
  | succ n ih =>
    rw [take, follow]
    by_cases old : v ∈ seen
    · simp [clear, old]
    · rw [if_neg old, show clear a seen v = a v by simp [clear, old]]
      cases h : a v with
      | none => rfl
      | some x =>
        have eq : clear (clear a seen) [v] = clear a (v :: seen) := by
          funext k
          by_cases hk : k = v <;> simp [clear, hk]
        simp only [eq, ih]
        cases follow a n (v :: seen) x with
        | mk ys y =>
          dsimp only
          congr 2
          funext k
          simp [clear, or_comm, or_assoc]

def fill (root : Reg) (a : Table) (key : Reg) : Table :=
  if Projected.compressKey key root then fun v => if v = key then some root else a v else a

theorem drain (xs : List Reg) (r : Reg) (a : Table) (v : Reg) :
    xs.foldl (fill r) a v = if v ∈ xs ∧ v ≠ r then some r else a v := by
  induction xs generalizing a with
  | nil => simp
  | cons x xs ih =>
    rw [List.foldl_cons, ih]
    by_cases eq : v = x
    · subst v; by_cases endAt : x = r <;> simp [fill, Projected.compress_key, endAt]
    · by_cases endAt : x = r
      · subst x; simp [fill, Projected.compress_key, eq]
      · simp [fill, Projected.compress_key, endAt, eq]

def compress (ids : List Reg) (a : Table) (v : Reg) : Table :=
  match a v with
  | none => a
  | some x =>
    if (a x).isNone then a
    else
      let (path, root, rest) := take ids.length a v
      path.foldl (fill root) rest

theorem compress_eq (cover : Covers ids a) (h : Route a d path r) (v : Reg) :
    compress ids a d v = if v ∈ path then some r else a v := by
  have takePath : take ids.length a d = (path, r, clear a path) := by
    have t := take_eq a [] ids.length d
    rw [walk cover h] at t
    simpa [show clear a [] = a by funext; simp [clear]] using t
  cases h with
  | stop endAt => simp [compress, endAt]
  | @step d x path r edge tail =>
    rw [compress, edge]
    cases tail with
    | stop endAt =>
      by_cases hit : v = d <;> simp [endAt, hit, edge]
    | @step x y ys r next rest =>
      simp only [next, Option.isNone_some, Bool.false_eq_true, ↓reduceIte, takePath, drain]
      by_cases m : v ∈ d :: x :: ys
      · have ne : v ≠ r := by
          intro eq
          subst v
          exact ((Route.step edge (.step next rest)).member m).1 rest.terminal
        simp [m, ne]
      · simp only [clear, m, false_and, ↓reduceIte]

#print axioms take_eq
#print axioms drain
#print axioms compress_eq
end Optimizer.Mir.Aliases

namespace Optimizer.Mir.Aliases
open MirDce
variable {a b c : Table} {ids path : List Reg} {d r x : Reg} {f : Reg → Reg}

/-- A slot may keep its old edge or shortcut it to the original root.
    It must keep its membership even if other slots are shortcut. -/
def Shortcut (a b : Table) (f : Reg → Reg) :=
  ∀ v, b v = a v ∨ (a v ≠ none ∧ b v = some (f v))

def Direct (a : Table) (f : Reg → Reg) (v : Reg) :=
  (a v).getD v = f v

namespace Shortcut

theorem slot (h : Shortcut a b f) (v : Reg) : b v = none ↔ a v = none := by
  rcases h v with eq | ⟨ne, eq⟩ <;> simp_all

theorem trans (h : Shortcut a b f) (k : Shortcut b c f) : Shortcut a c f := by
  intro v
  rcases k v with eq | ⟨ne, eq⟩
  · rw [eq]; exact h v
  · exact .inr ⟨mt (h.slot v).mpr ne, eq⟩

theorem direct (h : Shortcut a b f) (ok : Direct a f x) : Direct b f x := by
  unfold Direct
  rcases h x with eq | ⟨_, eq⟩
  · rw [eq]; exact ok
  · rw [eq]; rfl

theorem covers (h : Shortcut a b f) (cover : Covers ids a) : Covers ids b :=
  fun v ne => cover v (mt (h.slot v).mpr ne)

theorem resolves (h : Shortcut a b f) (via : Resolves a f) : Resolves b f := by
  have any {v ys t} (route : Route a v ys t) : ∃ zs, Route b v zs t := by
    induction route with
    | stop endAt => exact ⟨_, .stop ((h.slot _).mpr endAt)⟩
    | @step v y ys t edge tail ih =>
      obtain ⟨zs, rest⟩ := ih
      rcases h v with eq | ⟨_, eq⟩
      · exact ⟨_, .step (eq.trans edge) rest⟩
      · obtain ⟨_, other⟩ := via v
        rw [(other.unique (.step edge tail)).2] at eq
        exact ⟨_, .step eq (.stop ((h.slot _).mpr tail.terminal))⟩
  intro v
  obtain ⟨_, route⟩ := via v
  exact any route

end Shortcut

theorem compressed (cover : Covers ids a) (via : Resolves a f) (d : Reg) :
    Shortcut a (compress ids a d) f ∧ Direct (compress ids a d) f d := by
  obtain ⟨path, route⟩ := via d
  constructor
  · intro v
    rw [compress_eq cover route]
    split
    · rename_i hv
      obtain ⟨ne, _, seen, _⟩ := route.member hv
      obtain ⟨_, other⟩ := via v
      exact .inr ⟨ne, congrArg some (seen.unique other).2⟩
    · exact .inl rfl
  · unfold Direct
    rw [compress_eq cover route]
    generalize f d = y at route ⊢
    cases route with
    | stop endAt => simp [endAt]
    | step => simp

def collapse (ids : List Reg) (a : Table) : Table := ids.foldl (compress ids) a

theorem fold (cover : Covers ids a) (via : Resolves a f) (keys : List Reg) :
    Shortcut a (keys.foldl (compress ids) a) f ∧
    ∀ v ∈ keys, Direct (keys.foldl (compress ids) a) f v := by
  induction keys generalizing a with
  | nil => exact ⟨fun v => .inl rfl, by simp⟩
  | cons d keys ih =>
    obtain ⟨first, done⟩ := compressed cover via d
    obtain ⟨tail, later⟩ := ih (first.covers cover) (first.resolves via)
    refine ⟨first.trans tail, fun v m => ?_⟩
    rcases List.mem_cons.mp m with rfl | hv
    · exact tail.direct done
    · exact later v hv

/-- This includes the one-hop lookup in phi nodes, duplicated operands
    and arbitrary traversal order of the dense register vector. -/
theorem collapse_ok (cover : Covers ids a) (via : Resolves a f) (v : Reg) :
    (collapse ids a v = none ↔ a v = none) ∧ (collapse ids a v).getD v = f v := by
  obtain ⟨sub, ok⟩ := fold cover via ids
  refine ⟨sub.slot v, ?_⟩
  by_cases hv : v ∈ ids
  · exact ok v hv
  · have none : a v = none := by
      by_cases eq : a v = none
      · exact eq
      · exact False.elim (hv (cover v eq))
    exact sub.direct (x := v) (by simp [Direct, none, via.fixed none])

#print axioms Shortcut.resolves
#print axioms compressed
#print axioms fold
#print axioms collapse_ok
end Optimizer.Mir.Aliases

/- The Rust scalar DCE loop looks up one definition per register. Connect
   its overwriting table to the dependency graph, including cycles and
   unknown registers, and preserve the required uniqueness invariant. -/
namespace Optimizer.Mir
open MirDce Uses
variable {E : Type}

def definitions (p : MirDce.Program E) := writes p.flatten

theorem definitions_map {α : Type} (p : List α) (f g : α → List (Op E))
    (sub : ∀ b ∈ p, (writes (f b)).Sublist (writes (g b))) :
    (definitions (p.map f)).Sublist (definitions (p.map g)) := by
  induction p with
  | nil => exact .refl _
  | cons b p ih =>
    have rest := ih (fun a h => sub a (List.mem_cons_of_mem _ h))
    simp only [definitions, writes, List.map_cons, List.flatten_cons, List.filterMap_append]
    exact (sub b List.mem_cons_self).append rest

theorem graph_sub (ops : List (Op E)) :
    ((graph ops).map Prod.fst).Sublist (writes ops) := by
  induction ops with
  | nil => exact .refl _
  | cons i ops ih =>
    cases i with
    | defn => exact ih.cons_cons _
    | effect d => cases d with
      | none => exact ih
      | some r => exact ih.cons r

theorem Branch.run_defs (stage : Stage) (p : CFG E) :
    (definitions (source (run stage p))).Sublist (definitions (source p)) := by
  have same : (p.map mark).map before = source p := by
    simp [List.map_map, Function.comp_def, mark_eq, source]
  rw [run_eq, ← same]
  apply definitions_map
  intro b _
  cases b with
  | unchanged => exact .refl _
  | candidate a =>
    simp only [plan, rewrite, before]
    split
    · simp [writes, Candidate.after, Candidate.before, Candidate.original, Candidate.producer,
        Candidate.fused, destination]
    · exact .refl _

namespace Index

/-- Each pop reads only the entry in the destination table. -/
inductive Drains (table : Reg → Option (List Reg)) : Bitmap.State → Bitmap.Bits → Prop where
  | empty (bits : Bitmap.Bits) : Drains table ⟨bits, []⟩ bits
  | pop {bits x tail result}
      (next : Drains table (Bitmap.pushAll ⟨bits, tail⟩ ((table x).getD [])) result) :
      Drains table ⟨bits, x :: tail⟩ result

theorem drains_iff {g : Worklist.Graph Reg} (unique : (g.map Prod.fst).Nodup)
    {s : Bitmap.State} {bits : Bitmap.Bits} :
    Drains (Worklist.table g) s bits ↔ Bitmap.Drains g s bits := by
  constructor
  · intro h
    induction h with
    | empty => exact .empty _
    | @pop _ x _ _ _ ih =>
      rw [Worklist.lookup_eq g unique x] at ih
      exact .pop ih
  · intro h
    induction h with
    | empty => exact .empty _
    | @pop _ x _ _ _ ih =>
      rw [← Worklist.lookup_eq g unique x] at ih
      exact .pop ih

def Marks (remove : Bool) (p : MirDce.Program E) :=
  Drains (Worklist.table (TargetPass.edges p.flatten))
    (Bitmap.start (phiRoots remove p.flatten ++ TargetPass.roots p.flatten))

theorem exact_marks (p : MirDce.Program E) (unique : (definitions p).Nodup) (remove : Bool)
    (bits : Bitmap.Bits) :
    Marks remove p bits ↔ bits = (live remove p.flatten).contains := by
  unfold Marks
  rw [(TargetPass.classify _).1, (TargetPass.classify _).2,
      drains_iff (unique.sublist (graph_sub p.flatten))]
  exact ⟨fun h => h.unique (Bitmap.terminates _ _), fun h => h.symm ▸ Bitmap.terminates _ _⟩

theorem sound (p : MirDce.Program E) (unique : (definitions p).Nodup) (allocated : Bool) :
    let remove := Projected.removePhis allocated
    (∃ bits, Marks remove p bits) ∧ ∀ bits, Marks remove p bits → ∀ pc : E → Nat,
      trace pc (TargetPass.x86Sweep remove bits p) = trace pc p := by
  refine ⟨⟨_, (exact_marks p unique _ _).mpr rfl⟩, ?_⟩
  intro bits done pc
  rw [(exact_marks p unique _ _).mp done]
  exact (TargetPass.x86_sound allocated _).2 _ (Bitmap.terminates _ _) pc

#print axioms definitions_map
#print axioms graph_sub
#print axioms Branch.run_defs
#print axioms drains_iff
#print axioms exact_marks
#print axioms sound
end Index
end Optimizer.Mir

/- Global MIR dominance without a prescribed block order. A visit records
   the set of register IDs defined on one finite path before a block. The
   intersection over visits is the set of available incoming values. -/
namespace Optimizer.Mir.Flow
open MirDce Uses

abbrev Scope := Reg → Prop
structure Graph where
  entry : Nat
  inputs : Scope
  edge : Nat → Nat → Prop

variable {E : Type} {p : MirDce.Program E} {g : Graph}
  {b q : Nat} {a : Scope} {d : Reg} {xs : List (Op E)}

def block (p : MirDce.Program E) (b : Nat) := p[b]?.getD []

def add (a : Scope) (op : Op E) : Scope := fun d => a d ∨ destination op = some d

def after (a : Scope) (xs : List (Op E)) : Scope := fun d => a d ∨ d ∈ writes xs

theorem after_cons (a : Scope) (i : Op E) (xs : List (Op E)) :
    after a (i :: xs) = after (add a i) xs := by
  funext d; apply propext
  simp [after, writes, List.mem_filterMap, add, or_assoc]

def Defined : Scope → List (Op E) → Prop
  | _, [] => True
  | a, i :: xs => (∀ r ∈ ordinary i, a r) ∧ Defined (add a i) xs

inductive Visit (g : Graph) (p : MirDce.Program E) : Nat → Scope → Prop where
  | first : Visit g p g.entry g.inputs
  | step {b q : Nat} {a : Scope} (pre : Visit g p b a) (edge : g.edge b q) :
      Visit g p q (after a (block p b))

def incoming (g : Graph) (p : MirDce.Program E) (b : Nat) : Scope :=
  fun d => ∀ a, Visit g p b a → a d

def outgoing (g : Graph) (p : MirDce.Program E) (b : Nat) :=
  after (incoming g p b) (block p b)

structure SSA (g : Graph) (p : MirDce.Program E) : Prop where
  inputs : ∀ d ∈ definitions p, ¬g.inputs d
  unique : (definitions p).Nodup
  reachable : ∀ b, b < p.length → ∃ a, Visit g p b a
  uses : ∀ b, Defined (incoming g p b) (block p b)

theorem block_mem (h : b < p.length) : block p b ∈ p := by
  rw [block, List.getElem?_eq_getElem h]; exact List.getElem_mem h

theorem global (m : d ∈ writes (block p b)) : d ∈ definitions p := by
  by_cases h : b < p.length
  · obtain ⟨i, hi, eq⟩ := List.mem_filterMap.mp m
    exact List.mem_filterMap.mpr ⟨_, List.mem_flatten.mpr ⟨_, block_mem h, hi⟩, eq⟩
  · simp [block, List.getElem?_eq_none (by omega : p.length ≤ b), writes] at m

theorem disjoint (u : (definitions p).Nodup) (lt : b < q)
    (here : d ∈ writes (block p b)) (there : d ∈ writes (block p q)) : False := by
  by_cases last : q < p.length
  · have pw : (p.map writes).flatten.Nodup := by
      simpa only [definitions, writes, List.filterMap_flatten] using u
    have diff := List.pairwise_iff_getElem.mp (List.pairwise_flatten.mp pw).2 b q
      (by simp; omega) (by simp; omega) lt
    have valid : b < p.length := by omega
    simp only [List.getElem_map] at diff
    rw [block, List.getElem?_eq_getElem valid] at here
    rw [block, List.getElem?_eq_getElem last] at there
    exact diff _ here _ there rfl
  · simp [block, List.getElem?_eq_none (by omega : p.length ≤ q), writes] at there

theorem SSA.owner (h : SSA g p) (here : d ∈ writes (block p b))
    (there : d ∈ writes (block p q)) : b = q := by
  rcases Nat.lt_trichotomy b q with lt | eq | gt
  · exact False.elim (disjoint h.unique lt here there)
  · exact eq
  · exact False.elim (disjoint h.unique gt there here)

/-- A loop back to a definition cannot make it available on first entry. -/
theorem SSA.fresh (h : SSA g p) (m : d ∈ writes (block p b)) : ¬ incoming g p b d := by
  intro present
  have prior {j s} (v : Visit g p j s) : ¬ s d := by
    induction v with
    | first => exact h.inputs _ (global m)
    | @step k q t pre edge ih =>
      rintro (old | here)
      · exact ih old
      · have eq := h.owner here m
        subst k
        exact ih (present t pre)
  by_cases hb : b < p.length
  · obtain ⟨s, v⟩ := h.reachable b hb
    exact prior v (present s v)
  · simp [block, List.getElem?_eq_none (by omega : p.length ≤ b), writes] at m

theorem flow (e : g.edge b q) (h : incoming g p q d) : outgoing g p b d := by
  by_cases m : d ∈ writes (block p b)
  · exact .inr m
  · exact .inl fun a v => (h _ (.step v e)).resolve_right m

theorem fresh_cons {i : Op E} (nodup : (writes (i :: xs)).Nodup)
    (fresh : ∀ r ∈ writes (i :: xs), ¬ a r) :
    (∀ r, destination i = some r → ¬a r) ∧ (writes xs).Nodup ∧
    ∀ r ∈ writes xs, ¬ add a i r := by
  constructor
  · exact fun r eq => fresh r (List.mem_filterMap.mpr ⟨_, List.mem_cons_self, eq⟩)
  · constructor
    · exact nodup.sublist ((List.Sublist.cons i (.refl xs)).filterMap _)
    · intro r m
      rintro (old | eq)
      · exact fresh r (writes_mono (List.subset_cons_of_subset i (List.Subset.refl _)) m) old
      · simp only [writes, List.filterMap_cons, eq] at nodup
        exact (List.nodup_cons.mp nodup).1 m

theorem SSA.distinct (h : SSA g p) (b : Nat) : (writes (block p b)).Nodup := by
  by_cases hb : b < p.length
  · have pw : (p.map writes).flatten.Nodup := by
      simpa only [definitions, writes, List.filterMap_flatten] using h.unique
    exact (List.pairwise_flatten.mp pw).1 _ (List.mem_map_of_mem (block_mem hb))
  · simp [block, List.getElem?_eq_none (by omega : p.length ≤ b), writes]

#print axioms after_cons
#print axioms global
#print axioms SSA.owner
#print axioms SSA.fresh
#print axioms flow
#print axioms fresh_cons
#print axioms SSA.distinct
end Optimizer.Mir.Flow

/- Every link is an ordinary use of a copy's source. Prove the absence
   of cyclic copy chains from the same dominance conditions as execution. -/
namespace Optimizer.Mir.Flow
open MirDce Uses Aliases

variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {b : Nat} {s t : Scope} {d r : Reg} {xs : List (Op E)} {f : Reg → Reg}

structure Tracks (p : MirDce.Program E) (a : Table) : Prop where
  covered : Covers (definitions p) a
  source : ∀ i ∈ p.flatten, ∀ d x, destination i = some d → a d = some x → x ∈ ordinary i

structure Built (a : Table) (s : Scope) : Prop where
  closed : ∀ d, s d → ∀ x, a d = some x → s x
  rooted : ∀ d, s d → ∃ path r, Route a d path r

theorem Built.ends (built : Built a s) (via : Resolves a f) (m : s d) : s (f d) := by
  have aux {v r path} (h : Route a v path r) (hv : s v) : s r := by
    induction h with
    | stop => exact hv
    | step edge _ ih => exact ih (built.closed _ hv _ edge)
  obtain ⟨_, route⟩ := via d
  exact aux route m

theorem Tracks.start (track : Tracks p a) (h : SSA g p) : Built a g.inputs := by
  have free (r) (m : g.inputs r) : a r = none := by
    by_cases eq : a r = none
    · exact eq
    · exact False.elim (h.inputs _ (track.covered _ eq) m)
  exact ⟨fun r m x e => by rw [free r m] at e; contradiction,
    fun r m => ⟨_, _, .stop (free r m)⟩⟩

theorem Tracks.extend (track : Tracks p a) (built : Built a s) {i : Op E}
    (mem : i ∈ p.flatten) (ok : ∀ x ∈ ordinary i, s x) : Built a (add s i) := by
  constructor
  · rintro d (old | eq) x edge
    · exact .inl (built.closed _ old _ edge)
    · exact .inl (ok _ (track.source _ mem _ _ eq edge))
  · rintro d (old | eq)
    · exact built.rooted _ old
    · cases e : a d with
      | none => exact ⟨_, _, .stop e⟩
      | some x =>
        obtain ⟨_, _, tail⟩ := built.rooted x (ok _ (track.source _ mem _ _ eq e))
        exact ⟨_, _, .step e tail⟩

theorem Tracks.body (track : Tracks p a) (built : Built a s) (sub : xs ⊆ p.flatten)
    (valid : Defined t xs) (inScope : ∀ r, t r → s r) : Built a (after s xs) := by
  induction xs generalizing s t with
  | nil =>
    rw [show after s ([] : List (Op E)) = s by funext; simp [after, writes]]
    exact built
  | cons i xs ih =>
    rw [after_cons]
    exact ih (track.extend built (sub List.mem_cons_self) (fun r m => inScope r (valid.1 r m)))
      (fun _ m => sub (List.mem_cons_of_mem _ m)) valid.2
      (fun _ hr => Or.imp_left (inScope _) hr)

theorem subset (p : MirDce.Program E) (b : Nat) : block p b ⊆ p.flatten := by
  intro i m
  by_cases ok : b < p.length
  · exact List.mem_flatten.mpr ⟨_, block_mem ok, m⟩
  · simp [block, List.getElem?_eq_none (by omega : p.length ≤ b)] at m

theorem Tracks.path (track : Tracks p a) (h : SSA g p) (v : Visit g p b s) : Built a s := by
  induction v with
  | first => exact track.start h
  | step pre _ ih => exact track.body ih (subset _ _) (h.uses _) (fun _ m => m _ pre)

theorem Tracks.forest (track : Tracks p a) (h : SSA g p) : Forest a := by
  intro d
  by_cases endAt : a d = none
  · exact ⟨_, _, .stop endAt⟩
  have m := track.covered d endAt
  obtain ⟨i, hi, eq⟩ := List.mem_filterMap.mp m
  obtain ⟨xs, mem, localMem⟩ := List.mem_flatten.mp hi
  obtain ⟨b, bound, rfl⟩ := List.mem_iff_getElem.mp mem
  obtain ⟨s, v⟩ := h.reachable b bound
  have exit := track.body (track.path h v) (subset p b) (h.uses _) (fun _ m => m _ v)
  exact exit.rooted d (.inr (List.mem_filterMap.mpr
    ⟨_, by simpa [block, List.getElem?_eq_getElem bound] using localMem, eq⟩))

theorem Tracks.incoming (track : Tracks p a) (h : SSA g p) (b : Nat) :
    Built a (Flow.incoming g p b) :=
  ⟨fun d hd x edge s v => (track.path h v).closed d (hd s v) x edge, fun d _ => track.forest h d⟩

theorem Tracks.outgoing (track : Tracks p a) (h : SSA g p) (b : Nat) :
    Built a (Flow.outgoing g p b) :=
  track.body (track.incoming h b) (subset p b) (h.uses b) (fun _ => id)

#print axioms Built.ends
#print axioms Tracks.extend
#print axioms Tracks.path
#print axioms Tracks.forest
#print axioms Tracks.incoming
#print axioms Tracks.outgoing
end Optimizer.Mir.Flow
