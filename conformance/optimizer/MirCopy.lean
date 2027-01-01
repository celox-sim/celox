import MirAliasesFlow

/- Uses and predecessor snapshots are rewritten together. A phi may
   choose a different source on every incoming edge, including a back
   edge to its own block. It can inspect only the selected values. -/
namespace Optimizer.Mir.Flow
open MirDce Uses Aliases

variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {b : Nat} {s : Scope} {d : Reg} {xs : List (Op E)} {f : Reg → Reg}

def rename (f : Reg → Reg) : Op E → Op E
  | .defn d entry args eval => .defn d entry (args.map f) eval
  | .effect d args eval => .effect d (args.map f) eval

def renamed (f : Reg → Reg) (p : MirDce.Program E) := p.map (List.map (rename f))

theorem block_renamed (p : MirDce.Program E) (f : Reg → Reg) (b : Nat) :
    block (renamed f p) b = (block p b).map (rename f) := by
  simp only [block, renamed, List.getElem?_map]
  cases p[b]? <;> rfl

theorem rename_reads (f : Reg → Reg) (i : Op E) :
    reads (rename f i) = (reads i).map f := by cases i <;> rfl

theorem rename_dst (f : Reg → Reg) (i : Op E) :
    destination (rename f i) = destination i := by cases i <;> rfl

def Same (s : Scope) (r q : File) := ∀ x, s x → r x = q x

/-- Only the selected predecessor operands must be available in the snapshot.
    There is no requirement on the values of other incoming edges. -/
def PhiReads (s : Scope) (e : E) : Op E → Prop
  | .defn _ true args eval =>
    ∀ r q : File, Same s r q → eval e (args.map r) = eval e (args.map q)
  | _ => True

def Phis (s : Scope) : E → List (Op E) → Prop
  | _, [] => True
  | e, i :: xs => PhiReads s e i ∧ ∀ snap r, Phis s (MirDce.step snap i (e,r)).1 xs

theorem selected {args : List Reg} {d : Reg} {e : E} {k : Nat} {v : Reg}
    (m : args[k]? = some v) (ready : s v) :
    PhiReads s e (.defn d true args (fun _ values => values[k]?.getD 0)) := by
  intro r q agree
  simp [List.getElem?_map, m, agree _ ready]

structure Control (E : Type) where
  pc : E → Nat
  previous : E → Option Nat

def Control.entry (c : Control E) (g : Graph) (e : E) :=
  c.pc e = g.entry ∧ c.previous e = none

def Control.legal (c : Control E) (g : Graph) (e : E) :=
  match c.previous e with
  | none => c.pc e = g.entry
  | some b => g.edge b (c.pc e)

def Control.snapshot (c : Control E) (g : Graph) (p : MirDce.Program E) (e : E) :=
  match c.previous e with
  | none => g.inputs
  | some b => outgoing g p b

/-- The effect encoding the terminator jumps along an edge and records
    this block as predecessor. A PC past the table is a stopped state. -/
structure Realizes (g : Graph) (p : MirDce.Program E) (c : Control E) : Prop where
  select : ∀ e, c.legal g e → Phis (c.snapshot g p e) e (block p (c.pc e))
  jump : ∀ e, c.legal g e → c.pc e < p.length → ∀ r : File,
    let e' := (exec r (block p (c.pc e)) (e,r)).1
    c.pc e' < p.length → c.previous e' = some (c.pc e) ∧ g.edge (c.pc e) (c.pc e')

theorem step_rename {snap r : File} {i : Op E} {e : E} {f : Reg → Reg}
    (phi : PhiReads s e i) (pre : Same s snap (snap ∘ f))
    (now : ∀ x ∈ ordinary i, r x = r (f x)) :
    MirDce.step snap (rename f i) (e,r) = MirDce.step snap i (e,r) := by
  have eq : ((ordinary i).map f).map r = (ordinary i).map r := by
    rw [List.map_map]
    exact List.map_congr_left (fun x hx => (now x hx).symm)
  cases i with
  | effect d args eval =>
    change (args.map f).map r = args.map r at eq
    simp [MirDce.step, exec, rename, eq]
  | defn d entry args eval =>
    cases entry with
    | false =>
      change (args.map f).map r = args.map r at eq
      simp [MirDce.step, exec, rename, eq]
    | true =>
      simp only [MirDce.step, exec, rename, ↓reduceIte, List.map_map, phi _ _ pre]

#print axioms block_renamed
#print axioms rename_reads
#print axioms selected
#print axioms step_rename
end Optimizer.Mir.Flow

/- A local range fact can justify an exact copy, e.g. a Mov32 whose
   source already has zero upper bits. Propagate these facts together
   with equalities along live copy edges, across repeated executions. -/
namespace Optimizer.Mir.Flow
open MirDce Uses Aliases

abbrev Facts := Reg → Word → Prop

def Produces {E : Type} (facts : Facts) (a : Table) (i : Op E) :=
  ∀ d, destination i = some d → ∀ e snap r,
    (∀ x ∈ ordinary i, facts x (r x)) →
    let v := (MirDce.step snap i (e,r)).2 d
    facts d v ∧ ∀ x, a d = some x → v = r x

structure Proven {E : Type} (g : Graph) (p : MirDce.Program E) (facts : Facts) (a : Table)
    : Prop extends Tracks p a where
  inputs : ∀ d, g.inputs d → ∀ w, facts d w
  produces : ∀ i ∈ p.flatten, Produces facts a i

structure Holds (facts : Facts) (a : Table) (s : Scope) (r : File) : Prop where
  value : ∀ d, s d → facts d (r d)
  equal : ∀ d, s d → ∀ x, a d = some x → r d = r x

variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {s t : Scope} {d : Reg} {xs : List (Op E)} {f : Reg → Reg}
  {facts : Facts} {r : File}

theorem Holds.weaken (h : Holds facts a s r) (sub : ∀ d, t d → s d) :
    Holds facts a t r :=
  ⟨fun d hd => h.value d (sub d hd), fun d hd => h.equal d (sub d hd)⟩

theorem Holds.same (h : Holds facts a s r) (built : Built a s) (via : Resolves a f) :
    Same s r (r ∘ f) := by
  have eq {v path w} (route : Route a v path w) (m : s v) : r v = r w := by
    induction route with
    | stop => rfl
    | step edge _ ih => exact (h.equal _ m _ edge).trans (ih (built.closed _ m _ edge))
  intro v m
  obtain ⟨_, route⟩ := via v
  exact eq route m

theorem Proven.start (proof : Proven g p facts a) (h : SSA g p) (r : File) :
    Holds facts a g.inputs r := by
  refine ⟨fun d m => proof.inputs d m _, fun d m x edge => ?_⟩
  exact False.elim (h.inputs d (proof.covered d (by simp [edge])) m)

theorem unchanged {i : Op E} {snap : File} {e : E} (h : destination i ≠ some d) :
    (MirDce.step snap i (e,r)).2 d = r d := by
  cases i <;> simp only [destination] at h <;>
    simp [MirDce.step, exec, MirDce.write, Ne.symm h]

theorem Holds.advance {i : Op E} (h : Holds facts a s r) (built : Built a s)
    (track : Tracks p a) (m : i ∈ p.flatten) (ok : ∀ x ∈ ordinary i, s x)
    (fresh : ∀ d, destination i = some d → ¬s d)
    (valid : Produces facts a i) (e : E) (snap : File) :
    Holds facts a (add s i) (MirDce.step snap i (e,r)).2 := by
  have old (d) (live : s d) : (MirDce.step snap i (e,r)).2 d = r d :=
    unchanged (fun eq => fresh d eq live)
  have used := fun x hx => h.value x (ok x hx)
  constructor
  · rintro d (live | eq)
    · rw [old _ live]; exact h.value _ live
    · exact (valid d eq e snap r used).1
  · rintro d (live | eq) x edge
    · rw [old _ live, old _ (built.closed _ live _ edge)]
      exact h.equal _ live _ edge
    · rw [old _ (ok _ (track.source _ m _ _ eq edge))]
      exact (valid d eq e snap r used).2 x edge

theorem body (proof : Proven g p facts a) (via : Resolves a f)
    (built : Built a s) (valid : Defined s xs) (sub : xs ⊆ p.flatten)
    (unique : (writes xs).Nodup) (fresh : ∀ x ∈ writes xs, ¬s x)
    {e : E} {snap : File} (init : Holds facts a s r)
    (phi : Phis t e xs) (pre : Same t snap (snap ∘ f)) :
    exec snap (xs.map (rename f)) (e,r) = exec snap xs (e,r) ∧
    Holds facts a (after s xs) (exec snap xs (e,r)).2 := by
  induction xs generalizing s r e with
  | nil =>
    rw [show after s ([] : List (Op E)) = s by funext; simp [after, writes]]
    exact ⟨rfl, init⟩
  | cons i xs ih =>
    obtain ⟨now, nd, later⟩ := fresh_cons unique fresh
    have m := sub List.mem_cons_self
    have same := step_rename (r := r) phi.1 pre
      (fun x hx => init.same built via x (valid.1 x hx))
    have next := init.advance built proof.toTracks m valid.1 now (proof.produces _ m) e snap
    rw [List.map_cons, exec_cons, exec_cons snap i, same, after_cons]
    exact ih (proof.toTracks.extend built m valid.1) valid.2
      (fun _ mem => sub (List.mem_cons_of_mem _ mem)) nd later next (phi.2 snap r)

#print axioms Holds.same
#print axioms Proven.start
#print axioms Holds.advance
#print axioms body
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses Aliases
variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {c : Control E} {facts : Facts} {f : Reg → Reg} {e : E} {r : File}

theorem snapshot_built (track : Tracks p a) (h : SSA g p) (c : Control E) (e : E) :
    Built a (c.snapshot g p e) := by
  unfold Control.snapshot
  split
  · exact track.start h
  · exact track.outgoing h _

theorem snapshot_in (p : MirDce.Program E) (ok : c.legal g e) (d : Reg)
    (m : incoming g p (c.pc e) d) : c.snapshot g p e d := by
  unfold Control.legal at ok
  unfold Control.snapshot
  cases hp : c.previous e with
  | none =>
    rw [hp] at ok
    change c.pc e = g.entry at ok
    rw [ok] at m
    exact m _ .first
  | some b =>
    rw [hp] at ok
    exact flow (b := b) ok m

def Good (g : Graph) (p : MirDce.Program E) (c : Control E) (facts : Facts) (a : Table)
    (s : State E) : Prop :=
  c.pc s.1 < p.length → c.legal g s.1 ∧ Holds facts a (c.snapshot g p s.1) s.2

theorem renamed_block (h : SSA g p) (cfg : Realizes g p c)
    (proof : Proven g p facts a) (via : Resolves a f)
    (init : Good g p c facts a (e,r)) :
    let t := exec r (block p (c.pc e)) (e,r)
    exec r (block (renamed f p) (c.pc e)) (e,r) = t ∧ Good g p c facts a t := by
  rw [block_renamed]
  by_cases here : c.pc e < p.length
  · obtain ⟨ok, live⟩ := init here
    have built := snapshot_built proof.toTracks h c e
    obtain ⟨eq, post⟩ := body proof via (proof.toTracks.incoming h (c.pc e))
      (h.uses _) (subset _ _) (h.distinct _) (fun _ m => h.fresh m)
      (live.weaken (snapshot_in _ ok)) (cfg.select _ ok) (live.same built via)
    refine ⟨eq, fun next => ?_⟩
    obtain ⟨prev, edge⟩ := cfg.jump e ok here r next
    simp only [Control.legal, Control.snapshot, prev]
    exact ⟨edge, post⟩
  · have stop : block p (c.pc e) = [] := by
      simp [block, List.getElem?_eq_none (by omega : p.length ≤ c.pc e)]
    rw [stop]
    exact ⟨rfl, init⟩

theorem rename_trace (h : SSA g p) (cfg : Realizes g p c)
    (proof : Proven g p facts a) (via : Resolves a f)
    (start : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (renamed f p) n (e,r) = trace c.pc p n (e,r) := by
  have init : Good g p c facts a (e,r) := by
    intro _
    simp only [Control.legal, Control.snapshot, start.2]
    exact ⟨start.1, proof.start h _⟩
  clear start
  induction n generalizing e r with
  | zero => rfl
  | succ n ih =>
    obtain ⟨same, next⟩ := renamed_block h cfg proof via init
    unfold block at same
    simp only [trace, same]
    exact congrArg (List.cons _) (ih _ next)

#print axioms snapshot_in
#print axioms renamed_block
#print axioms rename_trace
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses Aliases
variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {c : Control E} {facts : Facts} {f : Reg → Reg} {e : E}

def retain (a : Table) : Op E → Bool
  | .defn d .. => (a d).isNone
  | .effect .. => true

def sweep (a : Table) (p : MirDce.Program E) := p.map (List.filter (retain a))

def propagate (a : Table) (f : Reg → Reg) (p : MirDce.Program E) :=
  sweep a (renamed f p)

theorem live_root (via : Resolves a f) {d : Reg} (h : d ∈ used (renamed f p)) :
    a d = none := by
  obtain ⟨i, hi, read⟩ := List.mem_flatMap.mp h
  obtain ⟨_, hb, mem⟩ := List.mem_flatten.mp hi
  obtain ⟨xs, _, rfl⟩ := List.mem_map.mp hb
  obtain ⟨j, _, rfl⟩ := List.mem_map.mp mem
  rw [rename_reads] at read
  obtain ⟨v, _, rfl⟩ := List.mem_map.mp read
  exact via.terminal v

theorem delete (via : Resolves a f) (p : MirDce.Program E) (pc : E → Nat) :
    trace pc (propagate a f p) = trace pc (renamed f p) := by
  let q := renamed f p
  let u := used q
  have inputs (i : Op E) (m : i ∈ q.flatten) : reads i ⊆ u :=
    fun _ hx => List.mem_flatMap.mpr ⟨_, m, hx⟩
  have before : Closed q.flatten u := fun i hi _ _ h => inputs _ hi h
  have post : Closed (sweep a q).flatten u := by
    intro i hi _ d hd
    obtain ⟨_, hb, mem⟩ := List.mem_flatten.mp hi
    obtain ⟨xs, hx, rfl⟩ := List.mem_map.mp hb
    exact inputs i (List.mem_flatten.mpr ⟨xs, hx, (List.mem_filter.mp mem).1⟩) hd
  have eq : prune (sweep a q) u = prune q u := by
    simp only [prune, sweep, List.map_map, Function.comp_def, List.filter_filter]
    have same : (fun i : Op E => keep u i && retain a i) = keep u := by
      funext i
      cases i with
      | effect => rfl
      | defn d entry args eval =>
        by_cases hd : d ∈ u
        · simp [keep, retain, hd, live_root via hd]
        · simp [keep, hd]
    rw [same]
  funext n s
  change trace pc (sweep a q) n s = trace pc q n s
  rw [← prune_sound pc _ u post n s.1 s.2 s.2 (fun _ _ => rfl),
    ← prune_sound pc _ u before n s.1 s.2 s.2 (fun _ _ => rfl), eq]

theorem sound (h : SSA g p) (cfg : Realizes g p c)
    (proof : Proven g p facts a) (via : Resolves a f)
    (start : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (propagate a f p) n (e,r) = trace c.pc p n (e,r) := by
  rw [delete via]
  exact rename_trace h cfg proof via start r n

theorem arm64 (h : SSA g p) (cfg : Realizes g p c) (proof : Proven g p facts a)
    (start : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (propagate a (resolve a (definitions p)) p) n (e,r) =
    trace c.pc p n (e,r) :=
  sound h cfg proof (resolve_ok proof.covered (proof.toTracks.forest h)) start r n

/-- The x86-64 retain loop tests membership in the compressed table.
    Its use and phi loops only perform one lookup. -/
def x86 (ids : List Reg) (a : Table) (p : MirDce.Program E) :=
  let table := collapse ids a
  propagate table (fun d => (table d).getD d) p

theorem x86_eq (ids : List Reg) (cover : Covers ids a) (via : Resolves a f)
    (p : MirDce.Program E) : x86 ids a p = propagate a f p := by
  have lookup := fun d => collapse_ok cover via d
  have same : (fun d => (collapse ids a d).getD d) = f := funext (fun d => (lookup d).2)
  have keep : (retain (collapse ids a) : Op E → Bool) = retain a := by
    funext i
    cases i with
    | effect => rfl
    | defn d => exact Bool.eq_iff_iff.mpr (by simp [retain, (lookup d).1])
  simp only [x86, same, propagate, sweep, keep]

theorem x86_sound (h : SSA g p) (cfg : Realizes g p c) (proof : Proven g p facts a)
    {ids : List Reg} (cover : Covers ids a) (start : c.entry g e) (r : File) (n : Nat) :
    trace c.pc (x86 ids a p) n (e,r) = trace c.pc p n (e,r) := by
  rw [x86_eq ids cover (resolve_ok proof.covered (proof.toTracks.forest h))]
  exact arm64 h cfg proof start r n

#print axioms live_root
#print axioms delete
#print axioms sound
#print axioms arm64
#print axioms x86_eq
#print axioms x86_sound
end Optimizer.Mir.Flow

/- Projection of old scopes into the new CFG. Every available original
   register has an available representative on the same path. -/
namespace Optimizer.Mir.Flow
open MirDce Uses Aliases

variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {s t : Scope} {xs : List (Op E)} {f : Reg → Reg} {b : Nat}

def edit (a : Table) (f : Reg → Reg) (xs : List (Op E)) :=
  (xs.map (rename f)).filter (retain a)

theorem edit_block (a : Table) (f : Reg → Reg) (p : MirDce.Program E) (b : Nat) :
    block (propagate a f p) b = edit a f (block p b) := by
  simp only [block, propagate, sweep, renamed, List.getElem?_map]
  cases p[b]? <;> rfl

def Linked (f : Reg → Reg) (s t : Scope) := ∀ r, s r → t (f r)

theorem initial_link (h : SSA g p) (track : Tracks p a) (via : Resolves a f) :
    Linked f g.inputs g.inputs := by
  intro r m
  have none : a r = none := by
    by_cases eq : a r = none
    · exact eq
    · exact False.elim (h.inputs _ (track.covered r eq) m)
  rwa [via.fixed none]

theorem mapped_uses (f : Reg → Reg) (i : Op E) :
    ordinary (rename f i) = (ordinary i).map f := by
  cases i with
  | effect => rfl
  | defn _ entry => cases entry <;> rfl

theorem removed_alias {i : Op E} (drop : retain a (rename f i) ≠ true)
    {d : Reg} (dst : destination i = some d) : a d ≠ none := by
  cases i with
  | effect => exact False.elim (drop rfl)
  | defn k =>
    cases dst
    simpa [retain, rename] using drop

theorem edits (track : Tracks p a) (via : Resolves a f) (valid : Defined s xs)
    (sub : xs ⊆ p.flatten) (link : Linked f s t) :
    Defined t (edit a f xs) ∧ Linked f (after s xs) (after t (edit a f xs)) := by
  induction xs generalizing s t with
  | nil =>
    exact ⟨trivial, fun r hr => .inl (link r (hr.resolve_right (by simp [writes])))⟩
  | cons i xs ih =>
    have tailSub : xs ⊆ p.flatten := fun _ hx => sub (List.mem_cons_of_mem _ hx)
    have src {d x} (dst : destination i = some d) (edge : a d = some x) : t (f d) := by
      rw [via.edge edge]
      exact link _ (valid.1 _ (track.source _ (sub List.mem_cons_self) _ _ dst edge))
    rw [after_cons, show edit a f (i::xs) =
        if retain a (rename f i) then rename f i :: edit a f xs else edit a f xs by
      simp [edit, List.filter_cons]]
    split
    · have grow : Linked f (add s i) (add t (rename f i)) := by
        rintro d (old | dst)
        · exact .inl (link d old)
        · cases edge : a d with
          | none => exact .inr (by rw [rename_dst, via.fixed edge, dst])
          | some x => exact .inl (src dst edge)
      have next := ih valid.2 tailSub grow
      rw [after_cons]
      refine ⟨⟨?_, next.1⟩, next.2⟩
      intro y mem
      rw [mapped_uses] at mem
      obtain ⟨x, hx, rfl⟩ := List.mem_map.mp mem
      exact link x (valid.1 x hx)
    · rename_i drop
      apply ih valid.2 tailSub
      rintro d (old | dst)
      · exact link _ old
      · cases edge : a d with
        | none => exact False.elim (removed_alias drop dst edge)
        | some x => exact src dst edge

theorem Defined.mono (ok : Defined s xs) (sub : ∀ r, s r → t r) : Defined t xs := by
  induction xs generalizing s t with
  | nil => trivial
  | cons i xs ih =>
    exact ⟨fun x m => sub x (ok.1 _ m), ih ok.2 (fun r h => Or.imp_left (sub r) h)⟩

theorem linked_visit (h : SSA g p) (track : Tracks p a) (via : Resolves a f)
    (v : Visit g (propagate a f p) b t) :
    ∃ s, Visit g p b s ∧ Linked f s t := by
  induction v with
  | first => exact ⟨_, .first, initial_link h track via⟩
  | @step b q t pre edge ih =>
    obtain ⟨s, old, link⟩ := ih
    refine ⟨_, .step old edge, ?_⟩
    rw [edit_block]
    exact (edits track via ((h.uses b).mono (fun _ m => m s old)) (subset _ _) link).2

theorem linked_incoming (h : SSA g p) (track : Tracks p a) (via : Resolves a f) (b : Nat) :
    Linked f (incoming g p b) (incoming g (propagate a f p) b) := by
  intro x hx t v
  obtain ⟨s, old, link⟩ := linked_visit h track via v
  exact link _ (hx s old)

theorem linked_outgoing (h : SSA g p) (track : Tracks p a) (via : Resolves a f) (b : Nat) :
    Linked f (outgoing g p b) (outgoing g (propagate a f p) b) := by
  unfold outgoing
  rw [edit_block]
  exact (edits track via (h.uses b) (subset _ _) (linked_incoming h track via b)).2

#print axioms initial_link
#print axioms edits
#print axioms linked_visit
#print axioms linked_incoming
#print axioms linked_outgoing
end Optimizer.Mir.Flow

namespace Optimizer.Mir.Flow
open MirDce Uses Aliases

variable {E : Type} {p : MirDce.Program E} {g : Graph} {a : Table}
  {s t : Scope} {xs : List (Op E)} {f : Reg → Reg} {b : Nat}

theorem fewer (p : MirDce.Program E) (a : Table) (f : Reg → Reg) :
    (definitions (propagate a f p)).Sublist (definitions p) := by
  have eq : definitions (renamed f p) = definitions p := by
    simp [definitions, writes, renamed, List.filterMap_flatten, List.map_map, Function.comp_def,
      List.filterMap_map, rename_dst]
  rw [← eq]
  exact definitions_map (renamed f p) (List.filter (retain a)) id
    (fun _ _ => List.filter_sublist.filterMap destination)
    |>.trans (by simp)

theorem Visit.change {q : MirDce.Program E} (v : Visit g p b s) :
    ∃ t, Visit g q b t := by
  induction v with
  | first => exact ⟨_, .first⟩
  | step _ edge ih =>
    obtain ⟨_, prev⟩ := ih
    exact ⟨_, .step prev edge⟩

/-- No dangling uses or duplicate definitions are introduced. -/
theorem ssa (h : SSA g p) (track : Tracks p a) (via : Resolves a f) :
    SSA g (propagate a f p) := by
  have sub := fewer p a f
  constructor
  · exact fun _ m => h.inputs _ (sub.subset m)
  · exact h.unique.sublist sub
  · intro b hb
    simp only [propagate, sweep, renamed, List.length_map] at hb
    obtain ⟨_, v⟩ := h.reachable b hb
    exact v.change
  · intro b
    rw [edit_block]
    exact (edits track via (h.uses b) (subset _ _) (linked_incoming h track via b)).1

theorem phi (link : Linked f s t) {e : E} {i : Op E}
    (h : PhiReads s e i) : PhiReads t e (rename f i) := by
  cases i with
  | effect => trivial
  | defn d entry args eval =>
    cases entry with
    | false => trivial
    | true =>
      intro r q same
      simp only [List.map_map]
      exact h (r ∘ f) (q ∘ f) (fun x hx => same _ (link x hx))

theorem phis (link : Linked f s t) {e : E}
    (h : Phis s e xs) : Phis t e (edit a f xs) := by
  induction xs generalizing e with
  | nil => trivial
  | cons i xs ih =>
    simp only [edit, List.map_cons, List.filter_cons]
    split
    · refine ⟨phi link h.1, fun snap r => ih ?_⟩
      have eq : (MirDce.step snap (rename f i) (e,r)).1 =
          (MirDce.step (snap ∘ f) i (e,r ∘ f)).1 := by
        cases i <;> simp [MirDce.step, exec, rename]
      rw [eq]
      exact h.2 _ _
    · rename_i drop
      apply ih
      cases i with
      | effect => exact False.elim (drop rfl)
      | defn => exact h.2 (fun _ => 0) (fun _ => 0)

theorem preserves_phi (h : SSA g p) (track : Tracks p a) (via : Resolves a f)
    {c : Control E} (cfg : Realizes g p c) (e : E) (entry : c.legal g e) :
    Phis (c.snapshot g (propagate a f p) e) e (block (propagate a f p) (c.pc e)) := by
  rw [edit_block]
  refine phis ?_ (cfg.select _ entry)
  unfold Control.snapshot
  split
  · exact initial_link h track via
  · exact linked_outgoing h track via _

#print axioms fewer
#print axioms ssa
#print axioms phi
#print axioms phis
#print axioms preserves_phi
end Optimizer.Mir.Flow
